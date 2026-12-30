//! A running agent session: the harness's process with its protocol on its
//! standard input and output, and everything it started ended with it.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use serde_json::Value;
use weft_core::models::Model;
use weft_core::session::last_printed;

use super::left::{MARK, Seen};
use super::past::Past;
use super::{Answer, Ask, Event, Pick, Picture, Print, Protocol, Start, protocol};
use crate::harness::{Harness, OnThisMachine};

/// How long a harness has to end by itself once its input is closed.
const GRACE: Duration = Duration::from_secs(5);
/// How often the sessions its commands opened are looked at.
const LOOK: Duration = Duration::from_secs(1);

/// To the thread that writes to the harness, so that one that does not read
/// keeps nobody waiting. None once the session is being ended: its input is
/// closed then.
pub(super) type Out = Arc<Mutex<Option<Sender<Value>>>>;

/// Where what it says goes. None once it is gone: a process it left behind
/// still holds its output, and speaks for nobody.
type Events = Arc<Mutex<Option<Sender<Event>>>>;

pub struct Session {
    child: Child,
    protocol: Arc<Mutex<Box<dyn Protocol>>>,
    out: Out,
    seen: Arc<Mutex<Seen>>,
}

impl Session {
    /// Start `h` in `start.folder`, its processes marked `mark` and kept under
    /// `kept` for [`end_all`](super::end_all). What it says comes out of the
    /// receiver, [`Event::Gone`] last.
    pub fn start(
        h: &Harness,
        start: Start,
        mark: &str,
        kept: &Path,
    ) -> std::io::Result<(Session, Receiver<Event>)> {
        let how = &h.headless;
        let mut command = Command::new(&h.program);
        command
            .args(&h.args)
            .args(how.argv(start.resume.as_deref()).ok_or_else(not_an_id)?)
            .args(&start.words)
            .current_dir(&start.folder)
            .envs(start.env.iter().map(|(name, value)| (name, value)))
            .env(MARK, mark)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for name in &h.unset_env {
            command.env_remove(name);
        }
        // SAFETY: `setsid` is async-signal-safe and touches no memory: the
        // harness leads a process session of its own.
        unsafe {
            command.pre_exec(|| match libc::setsid() {
                -1 => Err(std::io::Error::last_os_error()),
                _ => Ok(()),
            });
        }
        let mut child = command.spawn()?;
        let mut protocol = protocol(how, start, own_model(h));
        let (sender, outgoing) = channel();
        for message in protocol.open() {
            let _ = sender.send(message);
        }
        let out: Out = Arc::new(Mutex::new(Some(sender)));
        let protocol = Arc::new(Mutex::new(protocol));
        let seen = Arc::new(Mutex::new(Seen::new(child.id(), mark, kept)));
        let (events, heard) = channel();
        let stdin = child.stdin.take().expect("piped");
        let stdout = child.stdout.take().expect("piped");
        let stderr = child.stderr.take().expect("piped");
        std::thread::spawn(move || write(stdin, outgoing));
        let events: Events = Arc::new(Mutex::new(Some(events)));
        let errors = Arc::new(Mutex::new(Vec::new()));
        let (read, all_read) = channel();
        let (kept, ended) = (errors.clone(), read.clone());
        std::thread::spawn(move || {
            keep_last(stderr, &kept);
            drop(ended);
        });
        let (hearing, replies, told) = (protocol.clone(), out.clone(), events.clone());
        std::thread::spawn(move || {
            hear(stdout, &hearing, &replies, &told);
            drop(read);
        });
        let pid = child.id();
        follow(Arc::downgrade(&protocol), Arc::downgrade(&events));
        std::thread::spawn(move || gone(pid, &all_read, &errors, &events));
        watch(Arc::downgrade(&seen));
        Ok((Session { child, protocol, out, seen }, heard))
    }

    /// The harness's process, which leads a session and a group of its own.
    pub fn leader(&self) -> u32 {
        self.child.id()
    }

    /// Hand a prompt over, also during a turn. `id` is a UUID of Weft's own.
    /// `works`: not one to plan, so a session that plans is taken out first.
    pub fn prompt(&self, id: &str, text: &str, pictures: &[Picture], works: bool) {
        let mut protocol = self.protocol.lock().expect("protocol");
        let mut messages = if works { protocol.leave_plan() } else { Vec::new() };
        messages.extend(protocol.prompt(id, text, pictures));
        self.send(messages);
    }

    /// Whether pictures can go with this text.
    pub fn takes_pictures(&self, text: &str) -> bool {
        self.protocol.lock().expect("protocol").takes_pictures(text)
    }

    /// Whether the harness names a prompt as it takes it.
    pub fn signs_at_once(&self) -> bool {
        self.protocol.lock().expect("protocol").signs_at_once()
    }

    /// End the turn that runs, whoever began it.
    pub fn cancel(&self) {
        let messages = self.protocol.lock().expect("protocol").cancel();
        self.send(messages);
    }

    pub fn answer(&self, ask: &Ask, answer: &Answer) {
        let message = self.protocol.lock().expect("protocol").answer(ask, answer);
        self.send([message]);
    }

    /// Stop one thing that runs beside the turn.
    pub fn stop(&self, id: &str) {
        let messages = self.protocol.lock().expect("protocol").stop(id);
        self.send(messages);
    }

    /// End the session: its input closes, and the harness is killed if it is
    /// still there after [`GRACE`]. What it started ends with it. Its
    /// conversation stays the harness's, to go on with by its id.
    pub fn end(&mut self) {
        self.seen.lock().expect("seen").look();
        *self.out.lock().expect("out") = None;
        let asked = Instant::now();
        while asked.elapsed() < GRACE && matches!(self.child.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.seen.lock().expect("seen").end();
    }

    /// Change the model or its effort, for this session alone.
    pub fn pick(&self, pick: &Pick) {
        let messages = self.protocol.lock().expect("protocol").pick(pick);
        self.send(messages);
    }

    /// Every model with its efforts, once [`Event::Models`] came, where the
    /// harness lists them so.
    pub fn able(&self) -> Option<Vec<Model>> {
        self.protocol.lock().expect("protocol").able()
    }

    /// Its past, to be asked for beside whatever it does.
    pub fn past(&self) -> Past {
        Past::new(self.protocol.clone(), self.out.clone())
    }

    fn send(&self, messages: impl IntoIterator<Item = Value>) {
        send(&self.out, messages);
    }
}

/// A session nobody holds any more is ended.
impl Drop for Session {
    fn drop(&mut self) {
        self.end();
    }
}

/// The model the person's settings name, where the harness does not start on
/// it by itself.
pub(super) fn own_model(h: &Harness) -> Option<String> {
    let named = h.headless.own_model.as_ref()?;
    let settings = crate::trust::table(&h.config_home().join(&named.file));
    settings[&named.key].as_str().map(str::to_string)
}

fn not_an_id() -> std::io::Error {
    std::io::Error::other("the session's id is not one")
}

pub(super) fn send(out: &Out, messages: impl IntoIterator<Item = Value>) {
    if let Some(out) = out.lock().expect("out").as_ref() {
        for message in messages {
            let _ = out.send(message);
        }
    }
}

/// Every message on its own line, until the session is ended or the harness
/// is gone.
fn write(mut stdin: ChildStdin, messages: Receiver<Value>) {
    for message in messages {
        if writeln!(stdin, "{message}").and_then(|()| stdin.flush()).is_err() {
            return;
        }
    }
}

/// What the harness says, until its output closes. A line that is no message
/// is passed over.
fn hear(stdout: ChildStdout, protocol: &Mutex<Box<dyn Protocol>>, replies: &Out, events: &Events) {
    for line in BufReader::new(stdout).split(b'\n') {
        let Ok(line) = line else { return };
        let Ok(message) = serde_json::from_slice(&line) else { continue };
        let heard = protocol.lock().expect("protocol").hear(&message);
        send(replies, heard.send);
        if let Some(events) = events.lock().expect("events").as_ref() {
            for event in heard.events {
                let _ = events.send(event);
            }
        }
    }
}

/// Keep the end of what the harness writes as errors.
fn keep_last(mut stderr: impl Read, kept: &Mutex<Vec<u8>>) {
    const KEPT: usize = 2000;
    let mut part = [0; 4096];
    while let Ok(n @ 1..) = stderr.read(&mut part) {
        let mut kept = kept.lock().expect("errors");
        kept.extend_from_slice(&part[..n]);
        let over = kept.len().saturating_sub(KEPT);
        kept.drain(..over);
    }
}

/// Wait for the harness's own end, then for what it said to be read, and say
/// that it is gone. Its output alone does not tell: a command it left behind
/// keeps that open.
fn gone(pid: u32, all_read: &Receiver<()>, errors: &Mutex<Vec<u8>>, events: &Events) {
    // SAFETY: `info` is a zeroed `siginfo_t` the kernel fills in. `WNOWAIT`
    // leaves the process to be waited for by its `Child`.
    while unsafe {
        let mut info: libc::siginfo_t = std::mem::zeroed();
        libc::waitid(libc::P_PID, pid, &mut info, libc::WEXITED | libc::WNOWAIT)
    } == -1
        && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
    {}
    let _ = all_read.recv_timeout(Duration::from_millis(500));
    if let Some(events) = events.lock().expect("events").take() {
        let said = String::from_utf8_lossy(&errors.lock().expect("errors")).trim().to_string();
        let _ = events.send(Event::Gone(said));
    }
}

/// Look at what runs under the harness now and then, for as long as the
/// session is held: once the harness is gone, nobody can tell any more.
pub(super) fn watch(seen: Weak<Mutex<Seen>>) {
    std::thread::spawn(move || {
        while let Some(seen) = seen.upgrade() {
            seen.lock().expect("seen").look();
            drop(seen);
            std::thread::sleep(LOOK);
        }
    });
}

/// Tell what the commands left running printed last, each time it is another
/// line, for as long as the harness runs.
fn follow(protocol: Weak<Mutex<Box<dyn Protocol>>>, events: Weak<Mutex<Option<Sender<Event>>>>) {
    std::thread::spawn(move || {
        let mut told: HashMap<String, String> = HashMap::new();
        loop {
            std::thread::sleep(LOOK);
            let (Some(protocol), Some(events)) = (protocol.upgrade(), events.upgrade()) else {
                return;
            };
            let printed = protocol.lock().expect("protocol").printed();
            told.retain(|id, _| printed.iter().any(|(of, _)| of == id));
            for (id, print) in printed {
                let line = last_printed(&match print {
                    Print::Said(text) => text,
                    Print::File(path) => end_of(&path).unwrap_or_default(),
                });
                if line.is_empty() || told.get(&id) == Some(&line) {
                    continue;
                }
                told.insert(id.clone(), line.clone());
                match events.lock().expect("events").as_ref() {
                    Some(events) => drop(events.send(Event::Printed(id, line))),
                    None => return,
                }
            }
        }
    });
}

/// The end of a file that may be long and still grow.
fn end_of(path: &Path) -> std::io::Result<String> {
    const KEPT: u64 = 4096;
    let mut file = std::fs::File::open(path)?;
    let from = file.metadata()?.len().saturating_sub(KEPT);
    file.seek(SeekFrom::Start(from))?;
    let mut end = Vec::new();
    file.take(KEPT).read_to_end(&mut end)?;
    Ok(String::from_utf8_lossy(&end).into_owned())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::agent::End;

    /// A stand-in that speaks ACP: it opens, then runs `turn` for a prompt.
    fn stand_in(dir: &std::path::Path, turn: &str) -> Harness {
        let script = format!(
            r#"read -r _; echo '{{"id":1,"result":{{}}}}'
read -r _; echo '{{"id":2,"result":{{"sessionId":"s1"}}}}'
read -r _
{turn}"#
        );
        std::fs::write(dir.join("agent.sh"), script).unwrap();
        let mut table = weft_core::harness::fixture::file("grok");
        table["program"] = json!("/bin/sh");
        table["args"] = json!([dir.join("agent.sh")]);
        table["headless"]["command"] = json!([]);
        Harness::of("stand-in", &table).unwrap()
    }

    fn started(turn: &str, mark: &str) -> (Session, Receiver<Event>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let h = stand_in(dir.path(), turn);
        let start = Start {
            folder: dir.path().into(),
            resume: None,
            env: Vec::new(),
            words: Vec::new(),
            only_lists: false,
        };
        let (session, events) =
            Session::start(&h, start, mark, &dir.path().join("agents")).unwrap();
        assert_eq!(next(&events), Event::Session("s1".into()));
        assert_eq!(next(&events), Event::Ready);
        (session, events, dir)
    }

    fn next(events: &Receiver<Event>) -> Event {
        events.recv_timeout(Duration::from_secs(20)).expect("an event")
    }

    fn running(pid: u32) -> bool {
        crate::process::info(pid).is_some_and(|i| !i.zombie)
    }

    #[test]
    fn a_prompt_is_answered_and_the_turn_ends() {
        let turn = r#"echo not a message
echo '{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"text":"hi"}}}}'
echo '{"id":3,"result":{"stopReason":"end_turn"}}'
echo 'out of luck' >&2"#;
        let (session, events, _dir) = started(turn, "talks");
        session.prompt("p1", "hello", &[], false);
        assert_eq!(next(&events), Event::Words { text: "hi".into(), child: None });
        assert_eq!(next(&events), Event::Arrived("p1".into()), "by its answer");
        assert_eq!(next(&events), Event::Ended(End::Done));
        assert_eq!(next(&events), Event::Gone("out of luck".into()));
    }

    /// The commands are the system's own, whose mark macOS does not show. One
    /// leaves the harness's process session and does not hang up when told.
    const COMMANDS: &str = r#"/bin/sleep 600 & a=$!
/usr/bin/perl -MPOSIX -e 'POSIX::setsid(); $SIG{HUP} = "IGNORE"; exec "/bin/sleep", "600"' & b=$!
echo "{\"method\":\"session/update\",\"params\":{\"sessionId\":\"s1\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"text\":\"$a $b\"}}}}"
wait"#;

    /// Start [`COMMANDS`], and stay until weftd has looked.
    fn its_commands(session: &Session, events: &Receiver<Event>) -> Vec<u32> {
        session.prompt("p1", "run them", &[], false);
        let Event::Words { text: said, .. } = next(events) else { panic!("no pids") };
        std::thread::sleep(LOOK * 2);
        said.split(' ').map(|p| p.parse().unwrap()).collect()
    }

    /// As after a crash: the session is not ended, its harness is killed, and
    /// all that is left is what was kept.
    #[test]
    fn what_a_weftd_that_crashed_left_running_is_ended_by_the_next() {
        let (mut session, events, dir) = started(COMMANDS, "crashed");
        let pids = its_commands(&session, &events);
        session.child.kill().unwrap();
        session.child.wait().unwrap();
        std::mem::forget(session);
        let kept = dir.path().join("agents");
        // The number of a process that is gone, now somebody else's.
        let mut other = Command::new("/bin/sleep").arg("600").spawn().unwrap();
        let reused = json!([{"pid": other.id(), "start": "1.000000"}]);
        std::fs::write(kept.join("long-gone.json"), reused.to_string()).unwrap();
        crate::agent::end_all(&kept);
        assert!(!pids.iter().any(|p| running(*p)), "{pids:?} still run");
        assert!(running(other.id()), "a process of nobody's agent was ended");
        other.kill().unwrap();
        other.wait().unwrap();
        assert_eq!(std::fs::read_dir(&kept).unwrap().count(), 0, "they are forgotten");
    }

    #[test]
    fn what_a_killed_harness_started_is_ended_with_its_session() {
        let (mut session, events, _dir) = started(COMMANDS, "orphans");
        let pids = its_commands(&session, &events);
        session.child.kill().unwrap();
        assert_eq!(next(&events), Event::Gone(String::new()));
        assert!(pids.iter().all(|p| running(*p)), "the harness alone was killed");
        session.end();
        assert!(!pids.iter().any(|p| running(*p)), "{pids:?} still run");
    }

    #[test]
    fn a_harness_that_does_not_read_keeps_nobody_waiting() {
        let (session, _events, _dir) = started("sleep 600", "deaf");
        let from = Instant::now();
        session.prompt("p1", &"x".repeat(1 << 20), &[], false);
        session.prompt("p2", "and this", &[], false);
        assert!(from.elapsed() < Duration::from_secs(1));
    }

    /// Of a file, only the end is read, however long it is.
    #[test]
    fn the_end_of_what_a_command_wrote_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("out");
        std::fs::write(&file, "a long line of output\n".repeat(5000) + "the last\n").unwrap();
        let end = end_of(&file).unwrap();
        assert!(end.len() <= 4096);
        assert_eq!(last_printed(&end), "the last");
        assert!(end_of(&dir.path().join("none")).is_err());
    }

    #[test]
    fn a_command_left_running_tells_its_last_line_as_it_changes() {
        let turn = r#"echo '{"method":"_x.ai/task_backgrounded","params":{"sessionId":"s1","update":{"task_id":"t1","command":"cargo test"}}}'
for n in 1 2; do
  echo '{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call_update","toolCallId":"t1","rawOutput":{"output_for_prompt":"line '$n'\\n"}}}}'
  sleep 1.5
done
sleep 5"#;
        let (session, events, _dir) = started(turn, "printed");
        session.prompt("p1", "go", &[], false);
        let until = Instant::now() + Duration::from_secs(10);
        let mut lines = Vec::new();
        while lines.len() < 2 && Instant::now() < until {
            if let Ok(Event::Printed(id, line)) = events.recv_timeout(Duration::from_secs(5)) {
                lines.push((id, line));
            }
        }
        let line = |n: u8| ("t1".to_string(), format!("line {n}"));
        assert_eq!(lines, [line(1), line(2)]);
    }
}
