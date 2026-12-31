//! An Eval's judges are sessions Weft starts: at most the debate's `judges`
//! at once, in the project's folder, each sent one task at a time and
//! nothing else. A judge whose answer is refused is given the same task
//! again; one that exits has its task handed to another; a re-read never
//! goes to a session that read before; no judge shows as an agent; and
//! nothing is sent to the work's own session. Stop voids an Eval and closes
//! its judges.
//!
//! The test is each judge's model: it reads the task its judge was sent,
//! writes the answer and submits it through the crate, as the judge's
//! `ringframe eval submit` would.
//!
//! Its own test binary because it sets `HOME`, which is global: one test, one
//! process.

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
    /// Every session an `agents` event told of, by its pane.
    told: BTreeSet<Option<u32>>,
    /// Each session's last state, by its pane.
    states: BTreeMap<u64, Value>,
    /// The Evals this window was last told of, and whether each still reads.
    evals: BTreeMap<String, bool>,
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
        Client {
            stream,
            lines,
            id: 0,
            told: BTreeSet::new(),
            states: BTreeMap::new(),
            evals: BTreeMap::new(),
        }
    }

    /// What an event tells of the sessions, noted.
    fn note(&mut self, line: &Line) {
        match line {
            Line::Event(Event::Agents { changed, .. }) => {
                self.told.extend(changed.iter().map(|s| s.pane));
            }
            Line::Event(Event::Session { state }) => {
                if let Some(pane) = state["pane"].as_u64() {
                    self.states.insert(pane, state.clone());
                }
            }
            Line::Event(Event::Units { work, .. }) => {
                let evals = work.record.evals.iter();
                self.evals = evals.map(|e| (e.id.clone(), e.open())).collect();
            }
            _ => {}
        }
    }

    /// History is read, as a window does each time something moved.
    fn read_past(&mut self) {
        self.ask(Call::Read {
            what: "past".into(),
            unit: String::new(),
            pane: None,
            before: None,
            after: None,
            q: None,
        });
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
        let runs =
            |s: &Value| s["judge"].is_string() && s["runs"] != "ended" && s["runs"] != "closed";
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

    /// Stop this Eval, and say yes to its dialog: its title.
    fn stop(&mut self, eval: &str) -> String {
        self.call(Call::Act {
            act: "stop".into(),
            unit: None,
            text: None,
            eval: Some(eval.into()),
            draft: None,
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        let (pending, what) = 'asked: loop {
            assert!(Instant::now() < deadline, "no dialog");
            for line in self.pump(Duration::from_millis(50)) {
                if let Line::Event(Event::Pending { id, what, .. }) = line {
                    break 'asked (id, what);
                }
            }
        };
        self.call(Call::Resolve { pending, yes: true });
        what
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

/// A file of about `kb` kilobytes of distinct lines.
fn big(name: &str, kb: usize) -> String {
    (0..kb * 1024 / 40).map(|i| format!("export const {name}{i} = () => {i}; // ok\n")).collect()
}

#[test]
fn the_judges_of_an_eval_are_sessions_weft_starts() {
    let tmp = std::env::temp_dir().join(format!("weft-judges-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let (root, home) = (tmp.join("project"), tmp.join("home"));
    // SAFETY: this binary holds exactly one test.
    unsafe {
        std::env::set_var("HOME", &home);
    }
    // Two files of 60 KB: still one whole reading, whatever its size.
    let files = [("src/uptime.js", big("uptime", 60)), ("src/export.js", big("export", 60))];
    support::set_up(&root, &home);

    let socket = protocol::private_socket("weft-judges");
    let dir = support::agents_dir(&socket);
    let app_home = tmp.join("app-home");
    let harnesses = harness(&dir, &app_home, &root);
    let config = socket.with_file_name("config.toml");
    std::fs::write(&config, "[eval.debate]\njudges = 2\n").expect("config");
    let listening = socket.clone();
    std::thread::spawn(move || {
        let _ = server::Session::serve_with(&listening, &config, Some(harnesses));
    });
    let mut c = Client::connect(&socket);
    c.ask(Call::Hello { client: "test".into(), protocol: PROTOCOL });
    let path = root.to_string_lossy().into_owned();
    c.ask(Call::Open { rows: 24, cols: 80, path: path.clone(), raw: true });

    // The work's own session, which nothing of the Eval's must be sent to.
    let start =
        Call::StartSession { harness: "sh".into(), session: None, folder: None, account: None };
    let work = c.ask(start)["pane"].as_u64().unwrap() as u32;
    c.until("the work's session is ready", |c| {
        c.states
            .get(&u64::from(work))
            .is_some_and(|s| s["runs"] == "headless" && s["turn"] == false)
    });
    let at = (dir.as_path(), app_home.as_path(), root.as_path());
    let unit = works(&mut c, at, work, &files);
    c.call(support::eval_open(&unit, "r1"));
    c.until("a judge starts", |c| !c.judges().is_empty());
    // No answer is in yet: the window knows of it from its opening alone.
    c.until("the window is told that the Eval reads", |c| c.evals.values().any(|reads| *reads));
    // While it starts, Weft goes on: another window is answered.
    let began = Instant::now();
    let mut other = Client::connect(&socket);
    other.ask(Call::Hello { client: "other".into(), protocol: PROTOCOL });
    assert!(began.elapsed() < Duration::from_secs(3), "another window waited");
    other.ask(Call::Open { rows: 24, cols: 80, path, raw: false });

    let ws = api::workspace(&root).expect("the workspace");
    let mut answered: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    let (mut judged, mut named) = (BTreeSet::new(), BTreeSet::new());
    let (mut most, mut refused, mut exited) = (0, None::<String>, None::<String>);
    let deadline = Instant::now() + Duration::from_secs(120);
    let eval = loop {
        if Instant::now() >= deadline {
            for (pane, tasks) in &answered {
                eprintln!("pane {pane} tasks {tasks:?}");
            }
            for e in events(&root, "eval.task") {
                eprintln!("{} {}", e["data"]["task_id"], e["data"]["outcome"]);
            }
            panic!("the Eval did not settle");
        }
        c.pump(Duration::from_millis(100));
        let alive = c.judges();
        most = most.max(alive.len());
        judged.extend(&alive);
        named.extend(alive.iter().map(|p| c.states[&u64::from(*p)]["judge"].to_string()));
        for &pane in &alive {
            let j = answered.entry(pane).or_default();
            for (task, out) in tasks(&dir, pane).into_iter().skip(j.len()) {
                if support::is_reread(&task) {
                    assert!(
                        !j.iter().any(|t| support::kind_of(t) == "read"),
                        "the re-read {task} went to pane {pane}, which read before: {j:?}"
                    );
                }
                j.push(task.clone());
                let reading = task.ends_with("~rd1");
                // The reading's first answer is refused; its judge is given
                // the task again.
                if reading && refused.is_none() {
                    std::fs::write(&out, r#"{"not": "an answer"}"#).unwrap();
                    let said = api::eval_submit(&ws, &task, &out).expect("submitted");
                    assert_eq!(said.outcome, api::Outcome::Refused);
                    refused = Some(task.clone());
                    go(&dir, pane);
                    continue;
                }
                // The first re-read's judge exits mid-task.
                if support::is_reread(&task) && exited.is_none() {
                    let env = beside(&dir, "pane", pane);
                    let pid = env.lines().find_map(|l| l.strip_prefix("PID=")).expect("a pid");
                    std::process::Command::new("kill").arg(pid).status().unwrap();
                    exited = Some(task.clone());
                    continue;
                }
                let file = out.to_string_lossy().replace("/out/", "/tasks/");
                let file: Value =
                    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
                let kind = support::kind_of(&task);
                std::fs::write(&out, support::answer(kind, &file).to_string()).unwrap();
                let said = api::eval_submit(&ws, &task, &out).expect("submitted");
                assert_eq!(said.outcome, api::Outcome::Accepted, "{task}: {:?}", said.errors);
                go(&dir, pane);
            }
        }
        // What one asks to read is no reason for the others not to be told.
        c.read_past();
        if let Some(done) = events(&root, "eval.completed").first() {
            break done["id"].as_str().expect("an Eval id").to_string();
        }
    };

    assert_eq!(most, 2, "two judges at once, and no more");
    let refused = refused.expect("an answer was refused");
    let again = answered.values().find(|j| j.iter().filter(|t| **t == refused).count() == 2);
    assert!(again.is_some(), "the refused task went to its judge again");
    let exited = exited.expect("a judge exited");
    let held = answered.values().filter(|j| j.contains(&exited)).count();
    assert_eq!(held, 2, "the task of the judge that exited went to another");
    let rereads = answered.values().flatten().filter(|t| support::is_reread(t)).count();
    assert!(rereads > 0, "a second reading ran");
    assert_eq!(named, BTreeSet::from([json!(eval).to_string()]), "each judge names its Eval");

    // No judge is an agent; the work's own session is.
    assert!(c.told.contains(&Some(work)), "{:?}", c.told);
    assert!(c.told.iter().flatten().all(|p| !judged.contains(p)), "{:?}", c.told);
    let kept: Value = serde_json::from_str(
        &std::fs::read_to_string(root.join(".fab7/weft/judges.json")).expect("judges.json"),
    )
    .unwrap();
    assert!(kept["sessions"].as_array().is_some_and(|s| s.len() >= 3), "{kept}");

    // The Eval settled: every judge closes.
    c.until("every judge closes", |c| c.judges().is_empty());
    c.until("the window is told that it is done", |c| c.evals.get(&eval) == Some(&false));

    // Each judge started in the project's folder, and nothing of the Eval
    // was sent to the work's own session.
    let real = root.canonicalize().unwrap();
    for pane in &judged {
        assert_eq!(Path::new(beside(&dir, "cwd", *pane).trim()), real, "pane {pane}");
    }
    let sent = beside(&dir, "typed", work);
    assert!(!sent.contains("Eval task") && !sent.contains("/rf:eval"), "{sent}");

    // Stop: more work, a second Eval, and Stop while its first judge works.
    let unit = works(&mut c, at, work, &[("src/uptime.js", big("later", 4))]);
    c.call(support::eval_open(&unit, "r2"));
    c.until("a judge of the second Eval starts", |c| !c.judges().is_empty());
    let judge = *c.judges().iter().next().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let second = loop {
        let opened = events(&root, "eval.opened");
        if opened.len() == 2 {
            break opened[1]["id"].as_str().unwrap().to_string();
        }
        assert!(Instant::now() < deadline, "no second Eval");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(c.stop(&second), "Stop this Eval?");
    c.until("the Eval is stopped and its judge closed", |c| {
        !events(&root, "eval.voided").is_empty() && !c.judges().contains(&judge)
    });
    assert_eq!(events(&root, "eval.voided")[0]["id"], second.as_str());

    c.call(Call::Shutdown);
    std::fs::remove_dir_all(&tmp).ok();
}
