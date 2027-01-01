//! A pane: a real terminal running a harness.
//!
//! Weft launches the harness with the person's own environment and never
//! sandboxes it or alters its permissions.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

use weft_term::Term;

/// A terminal's answers to the questions in a chunk, until they are written.
type Answers = Arc<Mutex<Vec<Vec<u8>>>>;

/// Where a pane's chunks go, each with its number.
type Prints = Sender<(u64, Vec<u8>)>;

/// Feed a chunk to the terminal and number it, then write its answers to
/// any questions in it once the terminal is let go: a harness that is not
/// reading its input makes the write wait, and the screen must not be held
/// locked meanwhile. Gives the chunk's number, 0 if the terminal is gone.
fn take_chunk(
    term: &Mutex<Term>,
    answers: &Mutex<Vec<Vec<u8>>>,
    seq: &AtomicU64,
    bytes: &[u8],
    mut answer: impl FnMut(&[u8]),
) -> u64 {
    let mut number = 0;
    if let Ok(mut t) = term.lock() {
        t.feed(bytes);
        number = seq.fetch_add(1, Ordering::SeqCst) + 1;
    }
    let replies = answers.lock().map(|mut a| std::mem::take(&mut *a)).unwrap_or_default();
    for reply in replies {
        answer(&reply);
    }
    number
}

pub struct Pane {
    pub title: String,
    term: Arc<Mutex<Term>>,
    /// The number of the last chunk the terminal took, moved only while its
    /// lock is held: a screen read under that lock holds every chunk up to
    /// this number and none after (remote.md D1).
    seq: Arc<AtomicU64>,
    /// What it prints, from its first byte, until someone streams it.
    printed: Option<Receiver<(u64, Vec<u8>)>>,
    master: Box<dyn MasterPty + Send>,
    /// Shared with the terminal, which answers what the harness asks about
    /// it (where the cursor is, what it is, its colours) as a terminal would.
    /// What is typed: written by a thread, since a program that does not read
    /// holds up who writes.
    typed: Sender<Vec<u8>>,
    child: Box<dyn Child + Send + Sync>,
}

impl Pane {
    pub fn spawn(
        title: impl Into<String>,
        program: &str,
        cwd: &str,
        rows: u16,
        cols: u16,
    ) -> Result<Self> {
        Self::spawn_args(title, program, &[], cwd, &[], (rows, cols), false)
    }

    pub fn spawn_args(
        title: impl Into<String>,
        program: &str,
        args: &[&str],
        cwd: &str,
        env: &[(&str, Option<String>)],
        (rows, cols): (u16, u16),
        light: bool,
    ) -> Result<Self> {
        let pair =
            native_pty_system().openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })?;

        let mut cmd = CommandBuilder::new(program);
        cmd.args(args);
        cmd.cwd(cwd);
        // `None` keeps a variable the daemon inherited out of the pane.
        for (k, v) in env {
            match v {
                Some(v) => cmd.env(k, v),
                None => cmd.env_remove(k),
            }
        }
        let child = pair.slave.spawn_command(cmd)?;
        drop(pair.slave);

        let mut writer = pair.master.take_writer()?;
        let (typed, to_write) = channel::<Vec<u8>>();
        std::thread::spawn(move || {
            while let Ok(bytes) = to_write.recv() {
                if writer.write_all(&bytes).and_then(|()| writer.flush()).is_err() {
                    return;
                }
            }
        });
        // A harness that asks about its terminal waits for the answer, and
        // some give up and quit without it. The terminal only collects its
        // answers; the reader writes them (`take_chunk`).
        let answers: Answers = Arc::new(Mutex::new(Vec::new()));
        let asked = Arc::clone(&answers);
        let term = Term::new(rows, cols, 10_000, move |reply| {
            if let Ok(mut a) = asked.lock() {
                a.push(reply.to_vec());
            }
        });
        let term = Arc::new(Mutex::new(term.on_light(light)));
        let answer = typed.clone();
        let seq = Arc::new(AtomicU64::new(0));
        let (prints, printed) = channel();
        let prints = Arc::new(Mutex::new(Some(prints)));
        let (read, all_read) = channel();
        if let Some(pid) = child.process_id() {
            let prints = Arc::clone(&prints);
            std::thread::spawn(move || over(pid, &all_read, &prints));
        }
        let mut reader = pair.master.try_clone_reader()?;
        let sink = Arc::clone(&term);
        let numbering = Arc::clone(&seq);
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let bytes = buf[..n].to_vec();
                let number = take_chunk(&sink, &answers, &numbering, &bytes, |reply| {
                    let _ = answer.send(reply.to_vec());
                });
                // The same bytes go to whoever is streaming this pane, so a
                // client rebuilds the screen from the harness's own output.
                if let Some(prints) = prints.lock().expect("prints").as_ref() {
                    let _ = prints.send((number, bytes));
                }
            }
            let _ = read.send(());
        });

        Ok(Self {
            title: title.into(),
            term,
            seq,
            printed: Some(printed),
            master: pair.master,
            typed,
            child,
        })
    }

    /// Every byte this pane prints, from its first, each chunk with its
    /// number, until its program has ended. For its one listener.
    pub fn stream_output(&mut self) -> Receiver<(u64, Vec<u8>)> {
        self.printed.take().expect("a pane has one listener")
    }

    /// End its program and every process it started, in its own process
    /// group or not: a command it runs, a server it put in the background.
    /// Its program hangs up as on a closed terminal and is killed if it
    /// stays; what it started is told the same, and killed a moment later
    /// if it stays.
    pub fn stop(&mut self) {
        let started = self.child.process_id().map(under).unwrap_or_default();
        if self.running() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        end(started);
    }

    /// Its program's process, while it runs.
    pub fn id(&self) -> Option<u32> {
        self.child.process_id()
    }

    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// The terminal, for reading. Held briefly; the reader thread is writing.
    pub fn with_term<T>(&self, f: impl FnOnce(&Term) -> T) -> T {
        let term = self.term.lock().expect("pane terminal");
        f(&term)
    }

    /// The screen as escape codes that redraw it on a fresh terminal of its
    /// size, with up to `history` lines behind it, the number of the last
    /// chunk in it and that size, read under one lock.
    pub fn screen_at(&self, history: usize) -> (Vec<u8>, u64, (u16, u16)) {
        let term = self.term.lock().expect("pane terminal");
        (term.formatted(history), self.seq.load(Ordering::SeqCst), term.size())
    }

    pub fn resize(&mut self, rows: u16, cols: u16) -> Result<()> {
        self.master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })?;
        self.term.lock().expect("pane terminal").resize(rows, cols);
        Ok(())
    }

    /// A keystroke the person typed while focused on this pane. Passed through
    /// untouched — Weft reserves only its toggle key.
    pub fn send(&mut self, bytes: &[u8]) -> Result<()> {
        Ok(self.typed.send(bytes.to_vec())?)
    }
}

/// Close what a pane prints once its program `pid` has ended and what it
/// printed is read. The terminal alone does not tell: on Linux what the program
/// left behind keeps it open.
fn over(pid: u32, all_read: &Receiver<()>, prints: &Mutex<Option<Prints>>) {
    crate::process::until_ended(pid);
    let _ = all_read.recv_timeout(std::time::Duration::from_millis(500));
    prints.lock().expect("prints").take();
}

/// How long what an agent started has, once told to hang up, before it is
/// killed.
const GRACE: std::time::Duration = std::time::Duration::from_secs(1);

/// Every process under `pid`, its children's children too, as `ps` lists
/// them now, before the agent ends and they are handed to the system.
fn under(pid: u32) -> Vec<u32> {
    let Ok(out) = std::process::Command::new("/bin/ps").args(["-axo", "pid=,ppid="]).output()
    else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let rows: Vec<(u32, u32)> = text
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((words.next()?.parse().ok()?, words.next()?.parse().ok()?))
        })
        .collect();
    let mut found = Vec::new();
    let mut next = vec![pid];
    while let Some(parent) = next.pop() {
        for &(p, _) in rows.iter().filter(|(p, of)| *of == parent && *p != pid) {
            if !found.contains(&p) {
                found.push(p);
                next.push(p);
            }
        }
    }
    found
}

/// [`end_now`], off the caller's thread.
fn end(pids: Vec<u32>) {
    if !pids.is_empty() {
        std::thread::spawn(move || end_now(&pids));
    }
}

/// Tell each process to hang up, then kill those still there after
/// [`GRACE`]. Back once they are gone.
pub(crate) fn end_now(pids: &[u32]) {
    let signal = |p: u32, signal| {
        // SAFETY: a signal to a process id; no memory is touched. Signal 0
        // only asks whether it is there.
        unsafe { libc::kill(p as libc::pid_t, signal) == 0 }
    };
    for with in [libc::SIGHUP, libc::SIGKILL] {
        for &p in pids {
            signal(p, with);
        }
        let told = std::time::Instant::now();
        while told.elapsed() < GRACE && pids.iter().any(|&p| signal(p, 0)) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Pane {
        let mut p = Pane::spawn("test", "/bin/sh", "/tmp", 24, 80).expect("spawn");
        p.send(format!("{script}\n").as_bytes()).expect("send");
        std::thread::sleep(std::time::Duration::from_millis(400));
        p
    }

    /// A harness that is not reading its input makes the answer's write
    /// wait: the screen is not held locked meanwhile.
    #[test]
    fn a_question_is_answered_with_the_terminal_let_go() {
        let answers = Arc::new(Mutex::new(Vec::new()));
        let asked = Arc::clone(&answers);
        let term = Mutex::new(Term::new(24, 80, 100, move |reply: &[u8]| {
            asked.lock().expect("answers").push(reply.to_vec());
        }));
        let mut written = Vec::new();
        let n = take_chunk(&term, &answers, &AtomicU64::new(0), b"\x1b[c", |reply| {
            assert!(term.try_lock().is_ok(), "the terminal is held while its answer is written");
            written.extend_from_slice(reply);
        });
        assert_eq!(n, 1);
        assert!(written.starts_with(b"\x1b[?"), "the identity answer: {written:?}");
    }

    /// More is typed than its program reads: who types does not wait for it.
    #[test]
    fn typing_into_a_program_that_reads_nothing_holds_nobody_up() {
        let mut pane = sh("stty raw; sleep 300");
        let from = std::time::Instant::now();
        pane.send(&vec![b'x'; 1024 * 1024]).unwrap();
        pane.send(b"y").unwrap();
        assert!(from.elapsed() < std::time::Duration::from_secs(1), "{:?}", from.elapsed());
        pane.stop();
    }

    /// Stopping a pane ends what it started too: a process in a group of
    /// its own, and one that ignores the hang-up.
    #[test]
    fn stopping_a_pane_ends_everything_it_started() {
        let dir = std::env::temp_dir().join(format!("weft-tree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let d = dir.display();
        // Job control puts each background job in a process group of its own.
        let mut pane = sh(&format!(
            "set -m; sleep 300 & echo $! > {d}/own; \
             sh -c 'trap \"\" HUP; sleep 300; :' & echo $! > {d}/deaf"
        ));
        let pid = |name: &str| -> i32 {
            std::fs::read_to_string(dir.join(name)).unwrap().trim().parse().unwrap()
        };
        // SAFETY: signal 0 is sent to nobody; it only asks.
        let alive = |p: i32| unsafe { libc::kill(p, 0) == 0 };
        let (own, deaf) = (pid("own"), pid("deaf"));
        assert!(alive(own) && alive(deaf), "both started");

        pane.stop();
        let deadline = std::time::Instant::now() + GRACE * 3;
        while (alive(own) || alive(deaf)) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let (own_left, deaf_left) = (alive(own), alive(deaf));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!own_left, "a process in its own group ends");
        assert!(!deaf_left, "one that ignores the hang-up is killed");
    }

    #[test]
    fn a_pane_runs_a_real_process_and_renders_its_output() {
        let pane = sh("printf 'hello from a pane'");
        let text = pane.with_term(|t| t.contents());
        assert!(text.contains("hello from a pane"), "screen was: {text:?}");
    }

    /// A harness that asks where the cursor is gets the answer a terminal
    /// gives, from the pane's own screen; without it, one quits ("The cursor
    /// position could not be read within a normal duration").
    #[test]
    fn a_pane_answers_a_harness_that_asks_where_the_cursor_is() {
        let script =
            "printf 'abc\\033[6n'; IFS= read -r -t 3 -d R reply; printf ' got=%s;' \"${reply#*[}\"";
        let mut pane =
            Pane::spawn_args("test", "bash", &["-c", script], "/tmp", &[], (24, 80), false)
                .expect("spawn");
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let text = pane.with_term(|t| t.contents());
        assert!(text.contains("got=1;4;"), "the cursor sat after `abc`, row 1 column 4: {text:?}");
        pane.stop();
    }

    #[test]
    fn a_pane_does_not_inherit_a_variable_given_as_none() {
        let script = "printf 'home=%s pane=%s;' \"${HOME-unset}\" \"$WEFT_PANE\"";
        let env = [("HOME", None), ("WEFT_PANE", Some("7".to_string()))];
        let mut pane =
            Pane::spawn_args("test", "bash", &["-c", script], "/tmp", &env, (24, 80), false)
                .expect("spawn");
        std::thread::sleep(std::time::Duration::from_millis(500));
        let text = pane.with_term(|t| t.contents());
        assert!(text.contains("home=unset pane=7;"), "screen was: {text:?}");
        pane.stop();
    }

    /// A harness asking what its terminal is (DA1) and what its background
    /// is (OSC 11) gets one answer to each, and nothing more.
    #[test]
    fn a_pane_answers_what_it_is_and_its_background_once() {
        let script = "stty -echo; printf '\\033[c'; IFS= read -r -t 3 -d c da; \
             printf '\\033]11;?\\007'; IFS= read -r -t 3 -d $'\\a' bg; \
             IFS= read -r -t 1 -n 1 more; \
             printf ' da=%s; bg=%s; more=%d;' \"${da#*[}\" \"${bg#*;}\" \"${#more}\"";
        let mut pane =
            Pane::spawn_args("test", "bash", &["-c", script], "/tmp", &[], (24, 200), false)
                .expect("spawn");
        std::thread::sleep(std::time::Duration::from_millis(2500));
        let text = pane.with_term(|t| t.contents());
        assert!(text.contains("da=?6;"), "a VT102's identity: {text:?}");
        assert!(text.contains("bg=rgb:0505/0808/0f0f;"), "the Atlas background: {text:?}");
        assert!(text.contains("more=0;"), "one answer each: {text:?}");
        pane.stop();
    }

    /// Drawn on the light sheet, a pane says its background is light.
    #[test]
    fn a_pane_on_the_light_sheet_says_its_background_is_light() {
        let script = "stty -echo; printf '\\033]11;?\\007'; IFS= read -r -t 3 -d $'\\a' bg; \
             printf ' bg=%s;' \"${bg#*;}\"";
        let args = ["-c", script];
        let mut pane =
            Pane::spawn_args("test", "bash", &args, "/tmp", &[], (24, 200), true).expect("spawn");
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let text = pane.with_term(|t| t.contents());
        assert!(text.contains("bg=rgb:ffff/ffff/ffff;"), "white: {text:?}");
        pane.stop();
    }

    /// What it left behind has its terminal open still.
    #[test]
    fn a_pane_is_over_when_its_program_has_ended() {
        let script = "perl -MPOSIX -e 'POSIX::setsid(); open F, \">$ARGV[0]\"; print F $$; close F; \
             exec \"sleep\", \"300\"' \"$0\" & while [ ! -e \"$0\" ]; do sleep 0.02; done; echo last";
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("left").display().to_string();
        let args = ["-c", script, &file];
        let mut pane =
            Pane::spawn_args("test", "bash", &args, "/tmp", &[], (24, 80), false).unwrap();
        let (printed, mut said) = (pane.stream_output(), Vec::new());
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let closed = loop {
            match printed.recv_timeout(until.saturating_duration_since(std::time::Instant::now())) {
                Ok((_, bytes)) => said.extend(bytes),
                Err(e) => break e == std::sync::mpsc::RecvTimeoutError::Disconnected,
            }
        };
        end_now(&[std::fs::read_to_string(&file).unwrap().parse().unwrap()]);
        assert!(closed, "still open: {:?}", String::from_utf8_lossy(&said));
        assert!(String::from_utf8_lossy(&said).contains("last"), "all it printed");
        pane.stop();
    }

    #[test]
    fn closing_a_pane_ends_its_process() {
        let mut pane = sh("sleep 30");
        assert!(pane.running());
        pane.stop();
        assert!(!pane.running(), "nothing is left running behind a closed pane");
    }

    #[test]
    fn a_pane_reports_when_its_process_is_gone() {
        let mut pane = sh("exit 0");
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!pane.running());
    }

    #[test]
    fn a_pane_streams_its_output_to_a_listener() {
        let mut pane = Pane::spawn("test", "/bin/sh", "/tmp", 24, 80).expect("spawn");
        let stream = pane.stream_output();
        pane.send(b"printf 'streamed-to-the-server'\n").expect("send");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut seen = Vec::new();
        while std::time::Instant::now() < deadline {
            if let Ok((_, chunk)) = stream.recv_timeout(std::time::Duration::from_millis(200)) {
                seen.extend_from_slice(&chunk);
                if String::from_utf8_lossy(&seen).contains("streamed-to-the-server") {
                    break;
                }
            }
        }
        assert!(
            String::from_utf8_lossy(&seen).contains("streamed-to-the-server"),
            "the listener sees what the pane printed"
        );
        // And the pane's own screen still has it: the tap is a copy, not a move.
        assert!(pane.with_term(|t| t.contents()).contains("streamed-to-the-server"));
    }

    /// An app that prints at once, and ends, before anyone streams it.
    #[test]
    fn what_a_pane_printed_before_it_was_streamed_is_streamed_too() {
        let args = ["-c", "echo first; echo last"];
        let mut pane =
            Pane::spawn_args("test", "/bin/sh", &args, "/tmp", &[], (24, 80), false).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !pane.with_term(|t| t.contents()).contains("last") {
            assert!(std::time::Instant::now() < deadline, "it printed nothing");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let printed: Vec<u8> = pane.stream_output().into_iter().flat_map(|(_, b)| b).collect();
        assert!(String::from_utf8_lossy(&printed).contains("first"));
    }

    /// Each chunk is numbered as the terminal takes it, so a screen taken at
    /// one number holds every chunk up to it and none after (remote.md D1).
    #[test]
    fn each_chunk_a_pane_prints_is_numbered_in_order() {
        let mut pane = Pane::spawn("test", "/bin/sh", "/tmp", 24, 80).expect("spawn");
        let stream = pane.stream_output();
        pane.send(b"for i in $(seq 1 200); do echo numbered-$i; done\n").expect("send");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let (mut seqs, mut seen) = (Vec::new(), Vec::new());
        while std::time::Instant::now() < deadline
            && !String::from_utf8_lossy(&seen).contains("numbered-200")
        {
            if let Ok((seq, chunk)) = stream.recv_timeout(std::time::Duration::from_millis(200)) {
                seqs.push(seq);
                seen.extend_from_slice(&chunk);
            }
        }
        assert!(seqs.len() > 1, "more than one chunk: {seqs:?}");
        assert!(seqs.windows(2).all(|w| w[0] < w[1]), "strictly increasing: {seqs:?}");
        let (_, at, _) = pane.screen_at(0);
        // The shell's prompt may follow as one more chunk, so at least.
        assert!(at >= *seqs.last().unwrap(), "the screen has taken every chunk sent: {at}");
        pane.stop();
    }

    #[test]
    fn a_pane_resizes_without_losing_its_screen() {
        let mut pane = sh("printf 'resize me'");
        pane.resize(30, 100).expect("resize");
        assert!(pane.with_term(|t| t.contents()).contains("resize me"));
        assert_eq!(pane.with_term(|t| t.size()), (30, 100));
    }
}
