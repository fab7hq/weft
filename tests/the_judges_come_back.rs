//! Weft started again finishes an open Eval: the judges it ran went with the
//! old daemon, so the new one hands their tasks out again and starts judges
//! of its own once the project is open. A judge's session names its Eval, so
//! a window lists it under that Eval.
//!
//! The test is each judge's model, as in `the_judges_are_sessions`. Its own
//! test binary because it sets `HOME`.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ringframe::api;
use serde_json::{Value, json};
use weft::protocol::{self, Call, Event, Line, Lines, PROTOCOL, SessionVerb};
use weft::server;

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

/// The harness `sh`: Grok Build's file with a stand-in's record, run as [`APP`] in `dir`, its home
/// `home`, which trusts `root`.
fn harness(dir: &Path, home: &Path, root: &Path) -> weft_core::harness::Harnesses {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("app.sh"), APP).unwrap();
    let mut table = weft_core::harness::fixture::file("grok");
    table["program"] = json!("/bin/sh");
    table["args"] = json!([dir.join("app.sh")]);
    table["headless"]["command"] = json!(["headless"]);
    table["headless"].as_object_mut().unwrap().remove("replay");
    table["conversation"] = weft_core::harness::fixture::record();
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

struct Client {
    stream: UnixStream,
    lines: Lines<UnixStream>,
    id: u64,
    /// Each session's last state, by its pane.
    states: BTreeMap<u64, Value>,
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
        let lines = Lines::new(stream.try_clone().expect("clone"));
        Client { stream, lines, id: 0, states: BTreeMap::new() }
    }

    /// What an event tells of a session, noted.
    fn note(&mut self, line: &Line) {
        if let Line::Event(Event::Session { state }) = line
            && let Some(pane) = state["pane"].as_u64()
        {
            self.states.insert(pane, state.clone());
        }
    }

    fn call(&mut self, call: Call) -> u64 {
        self.id += 1;
        self.stream.write_all(&Line::Call { id: self.id, call }.encode()).expect("write");
        self.id
    }

    /// A call's answer.
    fn ask(&mut self, call: Call) -> Value {
        let id = self.call(call);
        self.stream.set_read_timeout(Some(Duration::from_secs(10))).expect("timeout");
        loop {
            let line = self.lines.next().expect("a line").expect("the daemon");
            self.note(&line);
            match line {
                Line::Result { id: got, result } if got == id => return result,
                Line::Error { id: got, code, .. } if got == id => panic!("refused: {code}"),
                _ => {}
            }
        }
    }

    /// Every line that arrives within `within`.
    fn pump(&mut self, within: Duration) -> Vec<Line> {
        let deadline = Instant::now() + within;
        let mut got = Vec::new();
        while Instant::now() < deadline {
            self.stream.set_read_timeout(Some(Duration::from_millis(20))).expect("timeout");
            if let Ok(Some(line)) = self.lines.next() {
                self.note(&line);
                got.push(line);
            }
        }
        got
    }

    /// The panes whose session judges an Eval and still runs.
    fn judges(&self) -> BTreeSet<u32> {
        let runs = |s: &Value| s["judge"].is_string() && s["runs"] != "closed";
        self.states.iter().filter(|(_, s)| runs(s)).map(|(p, _)| *p as u32).collect()
    }

    /// Hear until `holds`, within ten seconds.
    fn until(&mut self, what: &str, holds: impl Fn(&Client) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !holds(self) {
            assert!(Instant::now() < deadline, "never {what}");
            self.pump(Duration::from_millis(50));
        }
    }
}

/// The work's own session in `pane` is asked for the uptime export and
/// writes `files`: its work, as an Eval names it.
fn works(
    c: &mut Client,
    (dir, home, root): (&Path, &Path, &Path),
    pane: u32,
    files: &[(&str, String)],
) -> String {
    let words = "Add the uptime export to src/uptime.js with a test.";
    let kept = home.join(format!("sessions/p/s-{pane}"));
    std::fs::create_dir_all(&kept).unwrap();
    let said = json!({"at": "2026-01-01T00:00:00Z", "by": "person", "text": words});
    let mut transcript =
        std::fs::OpenOptions::new().create(true).append(true).open(kept.join("record.jsonl"));
    writeln!(transcript.as_mut().unwrap(), "{said}").unwrap();
    let asked = beside(dir, "typed", pane).lines().count();
    c.call(Call::Session {
        pane,
        verb: SessionVerb::Prompt { text: words.into(), step: None, files: vec![] },
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while beside(dir, "typed", pane).lines().count() == asked {
        assert!(Instant::now() < deadline, "the work was never sent");
        c.pump(Duration::from_millis(50));
    }
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    go(dir, pane);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let read = c.ask(Call::Read {
            what: "review".into(),
            unit: String::new(),
            pane: Some(pane),
            before: None,
            after: None,
            q: None,
        });
        let done = c.states.get(&u64::from(pane)).is_some_and(|s| s["turn"] == false);
        if done && read["review"]["files"].as_array().is_some_and(|f| !f.is_empty()) {
            return format!("session:{}", read["unit"].as_str().expect("its unit"));
        }
        assert!(Instant::now() < deadline, "the work was never done: {read}");
        c.pump(Duration::from_millis(50));
    }
}

/// The ledger's events of `kind`.
fn events(root: &Path, kind: &str) -> Vec<Value> {
    std::fs::read_to_string(root.join(".fab7/rf/ledger.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|e| e["type"] == kind)
        .collect()
}

/// The tasks sent to the judge in `pane`, and where each answer goes.
fn tasks(dir: &Path, pane: u32) -> Vec<(String, PathBuf)> {
    let typed = beside(dir, "typed", pane);
    support::task_lines(&typed).into_iter().map(|(task, _, out)| (task, out)).collect()
}

/// A daemon on its own socket, with the harness `sh` and one judge at a
/// time: its socket, and the folder its app writes in.
fn daemon(name: &str, home: &Path, root: &Path) -> (PathBuf, PathBuf) {
    let socket = protocol::private_socket(name);
    let dir = support::agents_dir(&socket);
    let harnesses = harness(&dir, home, root);
    let config = socket.with_file_name("config.toml");
    std::fs::write(&config, "[eval.debate]\njudges = 1\n").expect("config");
    let listening = socket.clone();
    std::thread::spawn(move || {
        let _ = server::Session::serve_with(&listening, &config, Some(harnesses));
    });
    (socket, dir)
}

/// A client of the daemon at `socket`, with `root` open.
fn opened(socket: &Path, root: &Path) -> Client {
    let mut c = Client::connect(socket);
    c.ask(Call::Hello { client: "test".into(), protocol: PROTOCOL });
    let path = root.to_string_lossy().into_owned();
    c.ask(Call::Open { rows: 24, cols: 80, path, raw: true });
    c
}

/// Answer each task the judge in `pane` was sent and is not yet answered,
/// as its reader would: the tasks answered now.
fn answer(dir: &Path, ws: &api::Workspace, pane: u32, done: usize) -> Vec<String> {
    let mut answered = Vec::new();
    for (task, out) in tasks(dir, pane).into_iter().skip(done) {
        let file = out.to_string_lossy().replace("/out/", "/tasks/");
        let file: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        std::fs::write(&out, support::answer(support::kind_of(&task), &file).to_string()).unwrap();
        let said = api::eval_submit(ws, &task, &out).expect("submitted");
        assert_eq!(said.outcome, api::Outcome::Accepted, "{task}: {:?}", said.errors);
        go(dir, pane);
        answered.push(task);
    }
    answered
}

#[test]
fn a_restarted_weft_finishes_an_open_eval() {
    let tmp = std::env::temp_dir().join(format!("weft-judges-back-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let (root, home) = (tmp.join("project"), tmp.join("home"));
    // SAFETY: this binary holds exactly one test.
    unsafe {
        std::env::set_var("HOME", &home);
    }
    support::set_up(&root, &home);
    let app_home = tmp.join("app-home");

    // The first daemon opens the Eval; its judge takes a task and is never
    // answered.
    let (socket, dir) = daemon("weft-judges-back-1", &app_home, &root);
    let mut c = opened(&socket, &root);
    let start =
        Call::StartSession { harness: "sh".into(), session: None, folder: None, account: None };
    let work = c.ask(start)["pane"].as_u64().unwrap() as u32;
    c.until("the work's session is ready", |c| {
        c.states
            .get(&u64::from(work))
            .is_some_and(|s| s["runs"] == "headless" && s["turn"] == false)
    });
    let files = [("src/uptime.js", "export const uptime = () => 1;\n".to_string())];
    let unit = works(&mut c, (&dir, &app_home, &root), work, &files);
    c.call(support::eval_open(&unit, "r1"));
    c.until("a judge takes a task", |c| c.judges().iter().any(|p| !tasks(&dir, *p).is_empty()));
    let judge = *c.judges().iter().next().unwrap();
    let held = tasks(&dir, judge)[0].0.clone();
    let eval = events(&root, "eval.opened")[0]["id"].as_str().unwrap().to_string();
    assert_eq!(c.states[&u64::from(judge)]["judge"], eval.as_str(), "a judge names its Eval");
    assert_eq!(c.states[&u64::from(work)]["judge"], Value::Null, "the work is the person's");
    c.call(Call::Shutdown);
    let deadline = Instant::now() + Duration::from_secs(10);
    while UnixStream::connect(&socket).is_ok() {
        assert!(Instant::now() < deadline, "the first daemon did not end");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(events(&root, "eval.completed").is_empty(), "the Eval is still open");

    // A second daemon: opening the project starts the Eval's judges again,
    // with nothing asked of the person, and they finish it.
    let (socket, dir) = daemon("weft-judges-back-2", &app_home, &root);
    let mut c = opened(&socket, &root);
    let ws = api::workspace(&root).expect("the workspace");
    let (mut answered, mut done) = (Vec::new(), BTreeMap::<u32, usize>::new());
    let mut judged = BTreeSet::new();
    let deadline = Instant::now() + Duration::from_secs(60);
    while events(&root, "eval.completed").is_empty() {
        assert!(
            Instant::now() < deadline,
            "the Eval did not settle: {answered:?}, {}",
            std::fs::read_to_string(root.join(".fab7/weft/judges.json")).unwrap_or_default()
        );
        c.pump(Duration::from_millis(100));
        for pane in c.judges() {
            assert_eq!(c.states[&u64::from(pane)]["judge"], eval.as_str());
            judged.insert(pane);
            let n = done.entry(pane).or_default();
            let now = answer(&dir, &ws, pane, *n);
            *n += now.len();
            answered.extend(now);
        }
    }
    assert!(!judged.is_empty(), "the new daemon started judges");
    assert!(
        answered.contains(&held),
        "the task out when Weft stopped went out again: {answered:?}"
    );
    assert_eq!(events(&root, "eval.completed")[0]["id"], eval.as_str());
    c.call(Call::Shutdown);
    std::fs::remove_dir_all(&tmp).ok();
}
