//! What the daemon tests share: an app that runs a session with no terminal
//! and tells the test which pane it runs in, and the hooks such an agent
//! would signal.

#![allow(dead_code)]

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use weft::protocol::{Call, Event, Line};
use weft_core::signal::Sent;

/// An app that runs a session with no terminal, speaking ACP. It writes the
/// pane variables weftd gave it to `<dir>/pane-<id>`, one `NAME=value` a line;
/// its session is what `<dir>/session-<id>` holds, else `s<id>`, and one it
/// loads is added to `<dir>/loaded-<id>`. Each prompt's words go to
/// `<dir>/typed-<id>`, and its turn says `hi` and ends at once.
const STAND_IN: &str = r#"#!/bin/sh
d=$(dirname "$0"); me=$WEFT_PANE
printf 'WEFT_PANE=%s\nWEFT_PANE_TOKEN=%s\nWEFT_SOCKET=%s\nPID=%s\nARGS=%s\n' \
  "$WEFT_PANE" "$WEFT_PANE_TOKEN" "$WEFT_SOCKET" "$$" "$*" > "$d/pane-$me.tmp"
mv "$d/pane-$me.tmp" "$d/pane-$me"
sid=$(cat "$d/session-$me" 2>/dev/null || echo "s$me")
while read -r line; do
  id=$(printf '%s\n' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"agentCapabilities\":{\"loadSession\":true}}}" ;;
    *'"session/new"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"sessionId\":\"$sid\"}}" ;;
    *'"session/load"'*) sid=$(printf '%s\n' "$line" | sed 's/.*"sessionId":"\([^"]*\)".*/\1/')
      echo "$sid" >> "$d/loaded-$me"
      echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}" ;;
    *'"session/prompt"'*)
      printf '%s\n' "$line" | sed 's/.*"text":"\(.*\)","type":"text"}\].*/\1/' >> "$d/typed-$me"
      echo "{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"sessionId\":\"$sid\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"hi\"}}}}"
      echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}" ;;
    *'"session/'*) [ -n "$id" ] && echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}" ;;
  esac
done
"#;

/// The text of a harness file whose sessions run with no terminal on
/// [`STAND_IN`], written to `<dir>/app.sh`: Grok Build's fixture, its
/// configuration in `<dir>/home`, where the person turned asking about
/// folders off.
pub(crate) fn headless_file(dir: &Path) -> String {
    let home = dir.join("home");
    std::fs::create_dir_all(&home).expect("its home");
    std::fs::write(home.join("config.toml"), "[folder_trust]\nenabled = false\n").expect("trust");
    let script = dir.join("app.sh");
    std::fs::write(&script, STAND_IN).expect("the stand-in");
    let mut table: toml::Table = weft_core::harness::fixture::text("grok").parse().expect("toml");
    table.insert("program".into(), "/bin/sh".into());
    let args = toml::Value::Array(vec![script.to_string_lossy().into_owned().into()]);
    table.insert("args".into(), args);
    let headless = table["headless"].as_table_mut().expect("headless");
    headless.insert("command".into(), toml::Value::Array(Vec::new()));
    headless.remove("replay");
    let record = weft_core::harness::fixture::RECORD.parse::<toml::Table>().expect("toml");
    table.insert("conversation".into(), record.into());
    let mut config = toml::Table::new();
    config.insert("default".into(), home.to_string_lossy().into_owned().into());
    table.insert("config".into(), toml::Value::Table(config));
    table.to_string()
}

/// Harnesses named `names`, each as [`headless_file`] in `dir`.
pub(crate) fn headless_harnesses(dir: &Path, names: &[&str]) -> weft_core::harness::Harnesses {
    let files = names.iter().map(|n| (n.to_string(), headless_file(dir))).collect();
    let (read, unread) = weft_core::harness::Harnesses::read(files);
    assert!(unread.is_empty(), "the stand-in's harness files read: {unread:?}");
    read
}

/// The variables the agent in `pane` was started with, once it has said.
pub(crate) fn pane_env(dir: &Path, pane: u32) -> Vec<(String, String)> {
    let path = dir.join(format!("pane-{pane}"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !path.exists() {
        assert!(Instant::now() < deadline, "the agent in pane {pane} never said where it is");
        std::thread::sleep(Duration::from_millis(10));
    }
    std::fs::read_to_string(path)
        .expect("pane file")
        .lines()
        .filter_map(|l| l.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
        .collect()
}

pub(crate) fn token_of(dir: &Path, pane: u32) -> String {
    pane_env(dir, pane).into_iter().find(|(k, _)| k == "WEFT_PANE_TOKEN").expect("token").1
}

/// One `signal` line to the daemon, as `weft signal` sends it.
pub(crate) fn signal(socket: &Path, sent: Sent) {
    let mut s = UnixStream::connect(socket).expect("the daemon");
    s.write_all(&Line::Event(Event::Signal(Box::new(sent))).encode()).expect("sent");
}

/// What the agent in `pane` (started from [`agent`] in `dir`) signals:
/// `event`, of `session`, in `root`.
pub(crate) fn pane_says(
    socket: &Path,
    dir: &Path,
    root: &Path,
    harness: &str,
    pane: u32,
    session: &str,
    event: &str,
) {
    // A turn that ends began: said on one connection, so in that order.
    let events = if event == "turn_ended" { vec!["working", event] } else { vec![event] };
    let mut to = UnixStream::connect(socket).expect("the daemon");
    for event in events {
        let sent = Sent {
            harness: harness.into(),
            hook: "Hook".into(),
            session: session.into(),
            workspace: Some(root.to_string_lossy().into_owned()),
            state: Some(event.into()),
            pane: Some(pane),
            token: Some(token_of(dir, pane)),
            ..Sent::default()
        };
        to.write_all(&Line::Event(Event::Signal(Box::new(sent))).encode()).expect("sent");
    }
}

/// Where a test's agents tell it which pane they are in.
pub(crate) fn agents_dir(socket: &Path) -> PathBuf {
    socket.with_extension("agents")
}

/// A Git repository at `root` with one empty commit, and how to run Git in it.
pub(crate) fn git_repo(root: &Path) -> impl Fn(&[&str]) + '_ {
    std::fs::create_dir_all(root).unwrap();
    let git = move |args: &[&str]| {
        let ok = std::process::Command::new("/usr/bin/git")
            .arg("-C")
            .arg(root)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .status()
            .unwrap();
        assert!(ok.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    git(&["commit", "-q", "--allow-empty", "-m", "init"]);
    git
}

/// A project at `root` that RingFrame is set up in, with its test
/// configuration in `home`. `HOME` must already be `home`.
pub(crate) fn set_up(root: &Path, home: &Path) {
    let _ = git_repo(root);
    assert_eq!(std::env::var_os("HOME").as_deref(), Some(home.as_os_str()));
    let config =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/ringframe/tests/fixtures/config");
    ringframe::workspace::install_config(Some(&config)).unwrap();
    ringframe::api::workspace(root).unwrap().ensure().unwrap();
}

/// Open an Eval of this work, as `request`.
pub(crate) fn eval_open(unit: &str, request: &str) -> Call {
    Call::EvalOpen {
        unit: unit.into(),
        request: request.into(),
        harness: None,
        model: None,
        effort: None,
    }
}

/// A project at `root` as Weft 0.8.5 left it, with its Asks (some still open),
/// Evals and a Seal on record, and RingFrame's test configuration in `home`.
/// `HOME` must already be `home`. Returns its Seal's id.
pub(crate) fn recorded(root: &Path, home: &Path) -> String {
    let archive = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("crates/weftd/tests/fixtures/baseline/state/v0.8.5/settled/state.tar.gz");
    let dir = tempfile::tempdir_in(root.parent().unwrap()).unwrap();
    let ok = std::process::Command::new("tar")
        .arg("-xzf")
        .arg(archive)
        .arg("-C")
        .arg(dir.path())
        .status()
        .unwrap();
    assert!(ok.success());
    std::fs::rename(dir.path().join("ws"), root).unwrap();
    set_up(root, home);
    let events = ringframe::api::events(&ringframe::api::workspace(root).unwrap()).unwrap();
    let sealed = events.iter().find(|e| e["type"] == "seal.created").expect("a Seal");
    sealed["id"].as_str().unwrap().to_string()
}

/// The task lines typed into a judge, in order: each task, and where its
/// answer goes.
pub(crate) fn task_lines(typed: &str) -> Vec<(String, PathBuf, PathBuf)> {
    typed
        .match_indices("Eval task ")
        .filter_map(|(i, _)| {
            let rest = &typed[i + "Eval task ".len()..];
            let (task, rest) = rest.split_once(": read ")?;
            let (brief, rest) = rest.split_once("; answer with ringframe ")?;
            let (_, rest) = rest.split_once("eval submit --task ")?;
            let (_, rest) = rest.split_once(" --file ")?;
            let end = rest.find(".json")? + ".json".len();
            Some((task.to_string(), brief.into(), rest[..end].into()))
        })
        .collect()
}

/// A question reader's answer, from its brief: each item in a question of
/// its own, of the first kind it allows; a `what_did_you_mean` quotes the
/// start of the first Ask.
pub(crate) fn questions_for(brief: &str) -> Value {
    let words: String = brief
        .split("## The requests\n\n=== ")
        .nth(1)
        .and_then(|r| r.lines().nth(1))
        .unwrap_or_default()
        .chars()
        .take(20)
        .collect();
    let questions: Vec<Value> = brief
        .lines()
        .filter_map(|l| l.strip_prefix("### `"))
        .filter_map(|l| {
            let (key, rest) = l.split_once("` (allows ")?;
            let kind = rest.trim_end_matches(')').split(", ").next()?.to_string();
            Some((key.to_string(), kind))
        })
        .enumerate()
        .map(|(n, (key, kind))| {
            let mut q = json!({"ask": kind, "behaviour": format!("Behaviour number {n} changed."),
                               "why": format!("Reason number {n} for asking."), "items": [key]});
            if kind == "what_did_you_mean" {
                q["quote"] = json!(words);
                q["readings"] = json!(["one way", "another way"]);
            }
            q
        })
        .collect();
    json!({"questions": questions})
}

/// What a task asks for, by its id: the person's requirements, or a reading
/// of the change.
pub(crate) fn kind_of(task: &str) -> &'static str {
    match task.rsplit('~').next().unwrap_or_default() {
        l if l.starts_with('q') => "requirements",
        _ => "read",
    }
}

/// Whether a task reads again what an earlier reading left open.
pub(crate) fn is_reread(task: &str) -> bool {
    task.rsplit('~').next().is_some_and(|l| l.starts_with("rr"))
}

/// A reader's answer to its task file: the requirements quoting the Ask's
/// words; every unit serving the first requirement; every requirement
/// unknown, with what would settle it, so each is read once more.
pub(crate) fn answer(kind: &str, file: &Value) -> Value {
    let list = |key: &str| file[key].as_array().cloned().unwrap_or_default();
    if file["kind"] == "question" {
        let out = file["output"].as_str().unwrap_or_default();
        let brief = out.replace("/out/", "/tasks/").replace(".json", ".brief.md");
        return questions_for(&std::fs::read_to_string(brief).unwrap_or_default());
    }
    if kind == "requirements" {
        return json!({"requirements": list("asks").iter().map(|a| {
            json!({"ask": a["id"], "kind": "local", "text": "the uptime export",
                   "quote": a["text"].as_str().unwrap().trim()})
        }).collect::<Vec<_>>()});
    }
    let items: Vec<String> =
        list("items").iter().filter_map(|i| i.as_str().map(str::to_string)).collect();
    let of = |q: &str| -> Vec<String> {
        items.iter().filter_map(|i| i.strip_prefix(q).map(str::to_string)).collect()
    };
    let reqs = of("r|");
    json!({
        "windows": of("w|").iter().map(|w| json!({"id": w, "answer": "serves", "serves": [reqs[0]]}))
            .collect::<Vec<_>>(),
        "requirements": reqs.iter().map(|r| json!({"id": r, "vote": "unknown",
            "reason": format!("{r} is not shown either way"),
            "missing": format!("a test showing {r}")})).collect::<Vec<_>>(),
    })
}
