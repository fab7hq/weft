//! A slow RingFrame holds up only what waits on it: while the crate's set-up,
//! Eval open and Seal check wait on a slow Git, the daemon goes on
//! answering every other call. What waits is told as a job once it has run a
//! moment, with its call to the window that asked.
//!
//! Its own test binary because it puts a stand-in first on PATH and sets
//! `HOME`, which are global: one test, one process.

mod support;

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::json;
use weft::protocol::{self, Call, Event, Line, Lines, PROTOCOL, SessionVerb};
use weft::server;

/// How long the stand-in takes over what it is slow at, unless told otherwise.
const SLOW: &str = "2";

/// A `git` that takes its time over what the crate's set-up and Seal check
/// (`--show-prefix`) and an Eval's open (`--no-index`) each ask: as many
/// seconds as the file `slow` beside it says. While a file `fail` is there, it fails it.
fn stand_in(dir: &Path) {
    let d = dir.display();
    let git = format!(
        "#!/bin/sh\ncase \"$*\" in *--show-prefix*|*--no-index*) [ -e {d}/fail ] && exit 128; sleep $(cat {d}/slow) ;; esac\nexec /usr/bin/git \"$@\"\n"
    );
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("git");
    std::fs::write(&path, git).expect("stand-in");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    slow(dir, SLOW);
}

/// How many seconds the stand-in takes from now on.
fn slow(dir: &Path, seconds: &str) {
    std::fs::write(dir.join("slow"), seconds).expect("slow");
}

/// A harness's program that speaks ACP: it writes the pane variables weftd
/// gave it to `pane-<pane>` beside it, where it started to `cwd-<pane>`, and
/// each prompt to `typed-<pane>`. A turn ends once the test writes
/// `go-<pane>`; one that is no Eval's task runs a tool meanwhile, which made
/// what the test wrote.
const APP: &str = r#"#!/bin/sh
d=$(cd "$(dirname "$0")" && pwd); me=$WEFT_PANE
[ "$1" = headless ] || exit 0
printf 'WEFT_PANE=%s\nWEFT_PANE_TOKEN=%s\nPID=%s\nARGS=%s\n' "$me" "$WEFT_PANE_TOKEN" "$$" "$*" > "$d/pane-$me.tmp"
mv "$d/pane-$me.tmp" "$d/pane-$me"
pwd > "$d/cwd-$me"
main=$$
while read -r line; do
  id=$(printf '%s\n' "$line" | sed -n 's/^{[^{]*"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"agentCapabilities\":{}}}" ;;
    *'"method":"session/new"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"sessionId\":\"s-$me\"}}" ;;
    *'"method":"session/prompt"'*) printf '%s\n' "$line" >> "$d/typed-$me"
      tool() { echo "{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"sessionId\":\"s-$me\",\"update\":$1}}"; }
      case "$line" in *'Eval task'*) work= ;; *) work=1
        tool "{\"sessionUpdate\":\"tool_call\",\"toolCallId\":\"t$id\",\"title\":\"run\",\"rawInput\":{\"command\":\"edit\"}}" ;; esac
      ( while [ ! -e "$d/go-$me" ]; do kill -0 $main 2> /dev/null || exit; sleep 0.02; done
        rm -f "$d/go-$me"
        [ -n "$work" ] && tool "{\"sessionUpdate\":\"tool_call_update\",\"toolCallId\":\"t$id\",\"status\":\"completed\"}"
        echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}" ) & ;;
    *'"method":"session/cancel"'*) ;;
    *) [ -n "$id" ] && echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}" ;;
  esac
done
"#;

/// The harness `sh`: Grok Build's file, run as [`APP`] in `dir`, its home
/// `home`, which trusts `root`.
fn harness(dir: &Path, home: &Path, root: &Path) -> weft_core::harness::Harnesses {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("app.sh"), APP).unwrap();
    let mut table = weft_core::harness::fixture::file("grok");
    table["program"] = json!("/bin/sh");
    table["args"] = json!([dir.join("app.sh")]);
    table["headless"]["command"] = json!(["headless"]);
    let h = weft_core::harness::Harness::of("sh", &table).unwrap();
    std::fs::create_dir_all(home).unwrap();
    // SAFETY: this binary holds exactly one test.
    unsafe { std::env::set_var(h.config_env.as_ref().unwrap(), home) };
    let real = root.canonicalize().unwrap();
    // One entry where the two are one path: a file with a table twice is not read.
    let trusted: String = std::collections::BTreeSet::from([root, real.as_path()])
        .iter()
        .map(|r| format!("[folders.\"{}\"]\ntrusted = true\n", r.display()))
        .collect();
    std::fs::write(home.join("trusted_folders.toml"), trusted).unwrap();
    weft_core::harness::Harnesses(vec![h])
}

/// What `name-<pane>` beside the app holds.
fn beside(dir: &Path, name: &str, pane: u32) -> String {
    std::fs::read_to_string(dir.join(format!("{name}-{pane}"))).unwrap_or_default()
}

/// End the turn the app in `pane` is in, once it has taken that.
fn go(dir: &Path, pane: u32) {
    let file = dir.join(format!("go-{pane}"));
    std::fs::write(&file, "").unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while file.exists() {
        assert!(Instant::now() < deadline, "pane {pane} never ended its turn");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A job of `kind`, as `progress` says it.
fn job_of(kind: &'static str) -> impl FnMut(Event) -> Option<weft::protocol::Job> {
    move |e| match e {
        Event::Progress { job } if job.kind == kind => Some(job),
        _ => None,
    }
}

/// A window. As the apps do, it always reads: the daemon lets go of one that
/// leaves its socket full.
struct Client {
    stream: UnixStream,
    lines: std::sync::mpsc::Receiver<Line>,
    id: u64,
    /// The events read while waiting for an answer.
    seen: Vec<Event>,
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

impl Client {
    fn connect(socket: &Path) -> Client {
        let deadline = Instant::now() + Duration::from_secs(5);
        let stream = loop {
            if let Ok(s) = UnixStream::connect(socket) {
                break s;
            }
            assert!(Instant::now() < deadline, "no daemon");
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut reading = Lines::new(stream.try_clone().expect("clone"));
        let (tx, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(Some(line)) = reading.next() {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Client { stream, lines, id: 0, seen: Vec::new() }
    }

    fn call(&mut self, call: Call) -> u64 {
        self.id += 1;
        self.stream.write_all(&Line::Call { id: self.id, call }.encode()).expect("write");
        self.id
    }

    /// The answer to call `id`; the events before it are kept in `seen`.
    fn answer(&mut self, id: u64, within: Duration) -> serde_json::Value {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            match self.lines.recv_timeout(Duration::from_millis(100)) {
                Ok(Line::Result { id: got, result }) if got == id => return result,
                Ok(Line::Error { id: got, message, .. }) if got == id => {
                    panic!("call {id} refused: {message}")
                }
                Ok(Line::Event(e)) => self.seen.push(e),
                _ => {}
            }
        }
        panic!("no answer to call {id} in {within:?}");
    }

    /// A call's answer, or its refusal's code.
    fn reply(&mut self, id: u64, within: Duration) -> Result<serde_json::Value, String> {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            match self.lines.recv_timeout(Duration::from_millis(100)) {
                Ok(Line::Result { id: got, result }) if got == id => return Ok(result),
                Ok(Line::Error { id: got, code, .. }) if got == id => return Err(code),
                Ok(Line::Event(e)) => self.seen.push(e),
                _ => {}
            }
        }
        panic!("no answer to call {id} in {within:?}");
    }

    /// What `pick` finds in the events read so far, or else in those still to come.
    #[track_caller]
    fn seen_or_wait<T>(&mut self, mut pick: impl FnMut(Event) -> Option<T>) -> T {
        match std::mem::take(&mut self.seen).into_iter().find_map(&mut pick) {
            Some(found) => found,
            None => self.wait(pick),
        }
    }

    #[track_caller]
    fn wait<T>(&mut self, mut pick: impl FnMut(Event) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if let Ok(Line::Event(e)) = self.lines.recv_timeout(Duration::from_millis(100))
                && let Some(found) = pick(e)
            {
                return found;
            }
        }
        panic!("nothing arrived");
    }
}

/// The session in `pane` is asked for more and writes `work.txt`: its work,
/// as an Eval names it.
fn works(c: &mut Client, dir: &Path, root: &Path, pane: u32) -> String {
    let verb = SessionVerb::Prompt { text: "Ship it.".into(), step: None, files: vec![] };
    let asked = c.call(Call::Session { pane, verb });
    c.answer(asked, Duration::from_secs(10));
    let deadline = Instant::now() + Duration::from_secs(10);
    while beside(dir, "typed", pane).is_empty() {
        assert!(Instant::now() < deadline, "the work was never sent");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::fs::write(root.join("work.txt"), "more\n").unwrap();
    go(dir, pane);
    loop {
        let read = c.call(Call::Read {
            what: "review".into(),
            unit: String::new(),
            pane: Some(pane),
            before: None,
            after: None,
            q: None,
        });
        let read = c.answer(read, Duration::from_secs(10));
        if read["review"]["files"].as_array().is_some_and(|f| !f.is_empty()) {
            return format!("session:{}", read["unit"].as_str().expect("its unit"));
        }
        assert!(Instant::now() < deadline, "the work was never done: {read}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// How long the daemon takes to answer a new client's hello.
fn probe(socket: &Path) -> Duration {
    let mut c = Client::connect(socket);
    let asked = Instant::now();
    let id = c.call(Call::Hello { client: "probe".into(), protocol: PROTOCOL });
    c.answer(id, Duration::from_secs(10));
    asked.elapsed()
}

#[test]
fn a_slow_ringframe_holds_up_only_what_waits_on_it() {
    let tmp = std::env::temp_dir().join(format!("weft-slow-rf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let (bin, fresh, root) = (tmp.join("bin"), tmp.join("fresh"), tmp.join("project"));
    let home = tmp.join("home");
    std::fs::create_dir_all(&bin).expect("bin");
    std::fs::create_dir_all(&fresh).expect("fresh");
    // SAFETY: this binary holds exactly one test.
    unsafe {
        std::env::set_var("HOME", &home);
    }
    std::fs::create_dir_all(&home).expect("home");
    let sealed = support::recorded(&root, &home);
    let _ = support::git_repo(&fresh);
    stand_in(&bin);
    // SAFETY: as above.
    unsafe {
        std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
    }

    let socket = protocol::private_socket("weft-slow-rf");
    let dir = support::agents_dir(&socket);
    let harnesses = harness(&dir, &tmp.join("app-home"), &root);
    let listening = socket.clone();
    std::thread::spawn(move || {
        let config = listening.with_extension("no-config.toml");
        let _ = server::Session::serve_with(&listening, &config, Some(harnesses));
    });
    let mut a = Client::connect(&socket);
    let hello = a.call(Call::Hello { client: "test".into(), protocol: PROTOCOL });
    a.answer(hello, Duration::from_secs(5));
    let open = |a: &mut Client, path: &Path| {
        a.call(Call::Open { rows: 24, cols: 80, path: path.to_string_lossy().into(), raw: true })
    };
    let quick = Duration::from_millis(500);

    // Opening a project RingFrame is not set up in: its set-up.
    let opening = open(&mut a, &fresh);
    std::thread::sleep(Duration::from_millis(300));
    let took = probe(&socket);
    assert!(took < quick, "a hello waited {took:?} on init");
    let opened = a.answer(opening, Duration::from_secs(10));
    assert_eq!(opened["setup"], serde_json::Value::Null, "set up by its init: {opened}");

    // Its set-up again, its records gone. A window already in it stages a
    // send meanwhile: the opening window gets it in its answer, and not as an
    // event before the answer too.
    let mut b = Client::connect(&socket);
    let hello = b.call(Call::Hello { client: "test".into(), protocol: PROTOCOL });
    b.answer(hello, Duration::from_secs(5));
    let opening = open(&mut b, &fresh);
    b.answer(opening, Duration::from_secs(10));
    std::fs::remove_dir_all(fresh.join(".fab7/rf")).expect("its records");
    let opening = open(&mut a, &fresh);
    std::thread::sleep(Duration::from_millis(300));
    let took = probe(&socket);
    assert!(took < quick, "a hello waited {took:?} on the second set-up");
    let staged = b.call(Call::Stage {
        pane: 0,
        bytes: b"hello".to_vec(),
        what: "a send".into(),
        why: String::new(),
    });
    b.answer(staged, Duration::from_secs(5));
    a.seen.clear();
    let opened = a.answer(opening, Duration::from_secs(10));
    assert_eq!(opened["pendings"].as_array().map(Vec::len), Some(1), "{opened}");
    assert!(
        !a.seen.iter().any(|e| matches!(e, Event::Pending { .. })),
        "the send came before the answer too: {:?}",
        a.seen
    );
    for c in [&mut a, &mut b] {
        let opening = open(c, &root);
        c.answer(opening, Duration::from_secs(10));
    }

    // An Eval of what the agent here did.
    let start = a.call(Call::StartSession {
        harness: "sh".into(),
        session: None,
        folder: None,
        account: None,
    });
    let pane = a.answer(start, Duration::from_secs(10))["pane"].as_u64().unwrap() as u32;
    a.seen_or_wait(|e| match e {
        Event::Session { state } if state["pane"] == pane && state["turn"] == false => Some(()),
        _ => None,
    });
    slow(&bin, "0");
    let unit = works(&mut a, &dir, &root, pane);

    // An open that fails at once is told all the same, failed, to every
    // window; the one that asked gets its call with it.
    std::fs::write(bin.join("fail"), "").expect("fail");
    let failed = a.call(support::eval_open(&unit, "r1"));
    let told = b.wait(|e| job_of("eval_open")(e).filter(|j| j.end.is_some()));
    assert_eq!(told.on.work.as_deref(), Some(unit.as_str()));
    assert_eq!((told.call, told.end.map(|e| e.ok)), (None, Some(false)), "a failed open ends");
    a.seen.clear();
    assert!(a.reply(failed, Duration::from_secs(30)).is_err(), "the open failed");
    let own = a.seen.iter().find_map(|e| match e {
        Event::Progress { job } if job.kind == "eval_open" => Some(job.clone()),
        _ => None,
    });
    assert_eq!(own.and_then(|j| j.call), Some(failed), "the asker's copy carries its call");
    std::fs::remove_file(bin.join("fail")).expect("fail");

    slow(&bin, "4");
    let first = a.call(support::eval_open(&unit, "r2"));
    let began = Instant::now();
    std::thread::sleep(Duration::from_millis(300));
    let took = probe(&socket);
    assert!(took < quick, "a hello waited {took:?} on eval open");
    let running = b.wait(job_of("eval_open"));
    assert!(began.elapsed() >= Duration::from_millis(350), "sent only once it has run a moment");
    assert_eq!(
        (running.end.is_none(), running.steps[0].key.as_str()),
        (true, "step.reading_change")
    );
    drop(b);
    // Asked again while it still opens, it opens nothing more.
    let second = a.call(support::eval_open(&unit, "r3"));
    assert_eq!(a.reply(second, Duration::from_secs(5)), Err("opening".to_string()));

    // A window that opens the project meanwhile finds it opening in its answer.
    std::thread::sleep(Duration::from_millis(300));
    slow(&bin, "0");
    let mut c = Client::connect(&socket);
    let hello = c.call(Call::Hello { client: "test".into(), protocol: PROTOCOL });
    c.answer(hello, Duration::from_secs(5));
    let joined = open(&mut c, &root);
    let joined = c.answer(joined, Duration::from_secs(10));
    let jobs = joined["jobs"].as_array().cloned().unwrap_or_default();
    let opening: Vec<_> =
        jobs.iter().filter(|j| j["kind"] == "eval_open" && j["end"].is_null()).collect();
    assert_eq!(opening.len(), 1, "{joined}");
    assert_eq!(opening[0]["on"]["work"], serde_json::json!(unit));
    assert!(
        !jobs.iter().any(|j| j["end"]["ok"] == false),
        "the open that failed went when its Eval was pressed again: {joined}"
    );
    // A window that no longer reads is let go after a while, and the daemon waits on it
    // meanwhile: one that is done here closes.
    drop(c);

    assert!(a.reply(first, Duration::from_secs(30)).is_ok(), "the open succeeded");
    let starting = |j: &weft::protocol::Job| j.steps[3].state == weft::protocol::StepState::Now;
    let opened = a.seen_or_wait(|e| job_of("eval_open")(e).filter(starting));
    assert_eq!(opened.steps[3].key, "step.starting_readers", "RingFrame's part is done");
    slow(&bin, SLOW);

    // A receipt's check.
    let read = a.call(Call::Read {
        what: "seal".into(),
        unit: sealed,
        pane: None,
        before: None,
        after: None,
        q: None,
    });
    std::thread::sleep(Duration::from_millis(300));
    let took = probe(&socket);
    assert!(took < quick, "a hello waited {took:?} on seal check");
    let checked = a.answer(read, Duration::from_secs(10));
    assert_eq!(checked["fresh"], true, "{checked}");

    a.call(Call::Shutdown);
    std::fs::remove_dir_all(&tmp).ok();
}
