//! A running agent session: the harness's process with its protocol on its
//! standard input and output, and everything it started ended with it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use serde_json::Value;
use weft_core::models::Model;
use weft_core::session::last_printed;

use super::left::{Left, MARK, Seen};
use super::past::Past;
use super::{
    Answer, Ask, Event, How, Kind, Pick, Picture, Print, Protocol, Running, Start, protocol,
};
use crate::harness::{Harness, OnThisMachine};
use crate::turns::now_millis;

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
            .envs(h.env())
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
        let told = Arc::downgrade(&events);
        std::thread::spawn(move || gone(pid, &all_read, &errors, &events));
        watch(Arc::downgrade(&seen), None, move |event| {
            let Some(events) = told.upgrade() else { return };
            if let Some(events) = events.lock().expect("events").as_ref() {
                let _ = events.send(event);
            }
        });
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

    /// Stop one thing that runs beside the turn: what no harness knows of, and
    /// a command its harness cannot stop alone, by its processes.
    pub fn stop(&self, id: &str) {
        if let Some(of) = left_as(id) {
            return stop_left(&self.seen, of);
        }
        let mut protocol = self.protocol.lock().expect("protocol");
        let messages = protocol.stop(id);
        let runs = if messages.is_empty() { protocol.runs() } else { Vec::new() };
        drop(protocol);
        self.send(messages);
        if !runs.iter().any(|(of, _)| of == id) {
            return;
        }
        let mut seen = self.seen.lock().expect("seen");
        seen.look();
        let of = seen.runs(id, &runs);
        drop(seen);
        if let Some(of) = of {
            stop_left(&self.seen, of);
        }
    }

    /// Its harness's hook says that no turn runs: the end of one it began by
    /// itself, where nothing else tells that.
    pub fn rests(&self) -> Vec<Event> {
        self.protocol.lock().expect("protocol").rests()
    }

    /// What a hook of its harness tells that the protocol does not.
    pub fn hooked(&self, sent: &weft_core::signal::Sent) -> Vec<Event> {
        self.protocol.lock().expect("protocol").hooked(sent)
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

    /// Ask it what is left of the person's plan; whether its protocol can.
    /// [`Event::Limits`] is the answer.
    pub fn asks_limits(&self) -> bool {
        let messages = self.protocol.lock().expect("protocol").limits();
        let asked = !messages.is_empty();
        self.send(messages);
        asked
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
    crate::process::until_ended(pid);
    let _ = all_read.recv_timeout(Duration::from_millis(500));
    let events = events.lock().expect("events").take();
    if let Some(events) = events {
        let said = String::from_utf8_lossy(&errors.lock().expect("errors")).trim().to_string();
        let _ = events.send(Event::Gone(said));
    }
}

/// The id of what runs in a process session, as it is told.
const LEFT: &str = "process ";

fn left_as(id: &str) -> Option<u32> {
    id.strip_prefix(LEFT)?.parse().ok()
}

/// End what runs in a process session, off the caller's thread.
fn stop_left(seen: &Arc<Mutex<Seen>>, of: u32) {
    let seen = seen.clone();
    std::thread::spawn(move || {
        let pids = seen.lock().expect("seen").stops(of);
        crate::pane::end_now(&pids);
    });
}

/// Stop what [`watch`] told of by `id`.
pub(super) fn stop(seen: &Arc<Mutex<Seen>>, id: &str) {
    if let Some(of) = left_as(id) {
        stop_left(seen, of);
    }
}

/// Look at what runs under the harness now and then, for as long as the
/// session is held: once the harness is gone, nobody can tell any more. A
/// command that outlived the shell it was run in is told of, and its end. A
/// harness in its own terminal tells of none: there each is told of that began
/// since its first turn did (`first`). What ran before that is its own.
pub(super) fn watch(
    seen: Weak<Mutex<Seen>>,
    first: Option<Arc<OnceLock<i64>>>,
    tell: impl Fn(Event) + Send + 'static,
) {
    std::thread::spawn(move || {
        let (mut before, mut told) = (BTreeMap::<u32, i64>::new(), BTreeSet::new());
        while let Some(held) = seen.upgrade() {
            let mut now = held.lock().expect("seen");
            now.look();
            let all = now.left();
            let known = |of: u32| before.get(&of).copied().unwrap_or_else(now_millis);
            before = all.iter().map(|l| (l.session, known(l.session))).collect();
            let told_of = |l: &Left| match &first {
                None => l.alone,
                // By when it began: it may be seen a look later than that.
                Some(first) => first.get().is_some_and(|first| l.began >= Some(*first)),
            };
            let left: Vec<_> = all.into_iter().filter(told_of).collect();
            let part = |l: &Left| l.under.is_some_and(|up| left.iter().any(|l| l.session == up));
            let left: Vec<_> = left.iter().filter(|l| !part(l)).cloned().collect();
            let over: Vec<u32> =
                told.iter().copied().filter(|t| !left.iter().any(|l| l.session == *t)).collect();
            for of in over {
                told.remove(&of);
                let how = now.was_stopped(of).then_some(How::Stopped);
                tell(Event::Over(format!("{LEFT}{of}"), how));
            }
            drop(now);
            drop(held);
            for l in &left {
                let since = before[&l.session];
                // One that ends with its shell is there a moment longer.
                if now_millis() - since >= 900 && told.insert(l.session) {
                    let id = format!("{LEFT}{}", l.session);
                    let command = Running::new(id, Kind::Command, l.name.clone(), since);
                    tell(Event::Began(Running { stops: true, ..command }));
                }
            }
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
        // Nor does anything of it look again.
        let seen = session.seen.clone();
        let _gone = seen.lock().unwrap();
        #[expect(clippy::mem_forget, reason = "as after a crash: nothing is dropped")]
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
        let (mut session, events, dir) = started(COMMANDS, "orphans");
        let pids = its_commands(&session, &events);
        session.child.kill().unwrap();
        assert_eq!(next(&events), Event::Gone(String::new()));
        assert!(pids.iter().all(|p| running(*p)), "the harness alone was killed");
        session.end();
        assert!(!pids.iter().any(|p| running(*p)), "{pids:?} still run");
        // Weft looks once more, and finds nothing to keep.
        std::thread::sleep(LOOK * 2);
        assert_eq!(std::fs::read_dir(dir.path().join("agents")).unwrap().count(), 0);
    }

    /// As harnesses run a command: a shell in a process session of its own. One
    /// goes at once and leaves a command behind; the other is a helper that
    /// stays, and is nobody's command.
    const SHELLS: &str = r#"own() { /usr/bin/perl -MPOSIX -e 'POSIX::setsid(); exec @ARGV' "$@"; }
own /bin/sh -c 'exec /bin/sleep 601' &
own /bin/sh -c '/bin/sleep 600 & echo $! > left'
wait"#;

    #[test]
    fn a_command_that_outlived_its_shell_is_told_of_and_stopped_alone() {
        let (session, events, dir) = started(SHELLS, "alone");
        session.prompt("p1", "leave it", &[], false);
        let Event::Began(one) = next(&events) else { panic!("not told") };
        assert_eq!((one.name.as_str(), one.kind, one.stops), ("sleep 600", Kind::Command, true));
        let pid = std::fs::read_to_string(dir.path().join("left")).unwrap().trim().parse().unwrap();
        assert!(running(pid));
        session.stop(&one.id);
        assert_eq!(next(&events), Event::Over(one.id, Some(How::Stopped)));
        assert!(!running(pid));
        assert!(session.seen.lock().unwrap().left().iter().any(|l| l.name == "sleep 601"));
        assert!(events.recv_timeout(LOOK * 3).is_err(), "nothing else is told of");
    }

    /// Weft looks now and then: what the harness's terminal started just before
    /// its first turn may be seen only after that.
    #[test]
    fn in_a_terminal_what_began_before_the_first_turn_is_the_harness_s_own() {
        let dir = tempfile::tempdir().unwrap();
        let script = r#"own() { /usr/bin/perl -MPOSIX -e 'POSIX::setsid(); exec @ARGV' "$@"; }
while [ ! -e helper ]; do sleep 0.02; done; own /bin/sleep 606 &
while [ ! -e command ]; do sleep 0.02; done; own /bin/sleep 607 &
sleep 608"#;
        let mut harness =
            Command::new("/bin/sh").args(["-c", script]).current_dir(dir.path()).spawn().unwrap();
        let seen = Arc::new(Mutex::new(Seen::new(harness.id(), "helper", dir.path())));
        let (tell, events) = std::sync::mpsc::channel();
        let first = Arc::new(OnceLock::new());
        let tell = move |event| {
            let _ = tell.send(event);
        };
        // Its first look is over, and the next is a while away.
        watch(Arc::downgrade(&seen), Some(first.clone()), tell);
        std::thread::sleep(LOOK / 5);
        std::fs::write(dir.path().join("helper"), "").unwrap();
        std::thread::sleep(LOOK / 5);
        first.set(now_millis()).unwrap();
        std::thread::sleep(LOOK / 5);
        std::fs::write(dir.path().join("command"), "").unwrap();
        let Event::Began(one) = next(&events) else { panic!("not told") };
        assert_eq!(one.name, "sleep 607");
        assert!(events.recv_timeout(LOOK * 3).is_err(), "nothing else is told of");
        seen.lock().unwrap().end();
        harness.wait().unwrap();
    }

    /// `setsid server &`: it leads a process session itself, and the shell that
    /// started it is gone.
    #[test]
    fn a_command_that_took_a_session_of_its_own_is_told_of_too() {
        let script = r#"/bin/sh -c '/usr/bin/perl -MPOSIX -e "POSIX::setsid(); exec @ARGV" /bin/sleep 609 &
  sleep 2'
sleep 600"#;
        let (session, events, _dir) = started(script, "detached");
        session.prompt("p1", "leave it", &[], false);
        let Event::Began(one) = next(&events) else { panic!("not told") };
        assert_eq!((one.name.as_str(), one.stops), ("sleep 609", true));
        session.stop(&one.id);
        assert_eq!(next(&events), Event::Over(one.id, Some(How::Stopped)));
    }

    /// Its harness has no call that stops one command: its processes are ended.
    #[test]
    fn a_command_its_harness_cannot_stop_alone_is_stopped_by_its_processes() {
        let dir = tempfile::tempdir().unwrap();
        let mut table = weft_core::harness::fixture::file("antigravity");
        // Its shell becomes the command itself.
        let command = "/bin/sleep 602";
        let call = json!({"method": "session/update", "params": {"sessionId": "s1", "update": {
            "sessionUpdate": "tool_call", "toolCallId": "t1", "name": "run_command",
            "rawInput": {"CommandLine": command}}}});
        let script = format!(
            r#"read -r _; echo '{{"id":1,"result":{{}}}}'
read -r _; echo '{{"id":2,"result":{{"sessionId":"s1"}}}}'
read -r _; echo '{call}'
/usr/bin/perl -MPOSIX -e 'POSIX::setsid(); exec @ARGV' /bin/sh -c '{command}' &
echo '{{"id":3,"result":{{"stopReason":"end_turn"}}}}'
wait; sleep 600"#
        );
        std::fs::write(dir.path().join("agent.sh"), script).unwrap();
        table["program"] = json!("/bin/sh");
        table["args"] = json!([dir.path().join("agent.sh")]);
        table["headless"]["command"] = json!([]);
        let h = Harness::of("stand-in", &table).unwrap();
        let start = Start {
            folder: dir.path().into(),
            resume: None,
            env: Vec::new(),
            words: Vec::new(),
            only_lists: false,
        };
        let (session, events) =
            Session::start(&h, start, "by-process", &dir.path().join("agents")).unwrap();
        while next(&events) != Event::Ready {}
        session.prompt("p1", "leave it", &[], false);
        let one = loop {
            if let Event::Began(one) = next(&events) {
                break one;
            }
        };
        assert_eq!((one.name.as_str(), one.stops), (command, true));
        std::thread::sleep(LOOK * 2);
        let all = [(one.id.clone(), command.to_string())];
        let runs = || session.seen.lock().unwrap().runs(&one.id, &all);
        assert!(runs().is_some());
        session.stop(&one.id);
        std::thread::sleep(LOOK * 2);
        assert_eq!(runs(), None);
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
