//! The desktop's link against a real daemon: opening a project, starting an
//! agent and seeing what it prints, and reading through the daemon. Nothing
//! here waits but connecting.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use weft_core::harness::{Harness, Harnesses};
use weft_core::turns::Turn;
use weft_desktop::daemon::{Again, Answered, ProjectClient, Then};
use weft_proto::SessionVerb;

/// A harness of this name that runs `command`, from a fixture profile.
fn harness(name: &str, command: &str) -> Harness {
    let mut p = weft_core::harness::fixture::file("codex");
    let mut words = command.split_whitespace();
    p["program"] = words.next().unwrap_or_default().into();
    p["args"] = words.collect::<Vec<_>>().into();
    // It runs `command` alone, not Codex: none of Codex's own pane flags.
    p["pane"] = serde_json::Value::Null;
    p["headless"] = serde_json::Value::Null;
    Harness::of(name, &p).expect("a harness")
}

/// A daemon on its own socket, serving a project with one harness that runs `cat`.
fn daemon(name: &str) -> (PathBuf, PathBuf) {
    daemon_with(name, harness("cat", "cat"))
}

fn daemon_with(name: &str, h: Harness) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("weft-desktop-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("root");
    let socket = weft_proto::private_socket(&format!("weft-desktop-{name}"));
    let _ = std::fs::remove_file(&socket);
    let listening = socket.clone();
    std::thread::spawn(move || {
        let config = listening.with_extension("no-config.toml");
        let harnesses = Harnesses(vec![h]);
        let _ = weftd::server::Session::serve_with(&listening, &config, Some(harnesses));
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !weft_proto::is_live(&socket) {
        assert!(Instant::now() < deadline, "the daemon never listened");
        std::thread::sleep(Duration::from_millis(10));
    }
    (socket, root)
}

/// Pump until `done` says yes of what came; what was answered on the way.
#[track_caller]
fn until(
    c: &mut ProjectClient,
    done: impl Fn(&ProjectClient, &[Answered]) -> bool,
) -> Vec<Answered> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut answered = Vec::new();
    loop {
        answered.extend(c.pump().answered);
        if done(c, &answered) {
            return answered;
        }
        assert!(Instant::now() < deadline, "nothing came: {answered:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn shutdown(socket: &Path, root: &Path) {
    let _ = weft_proto::stop(socket);
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn an_agent_started_through_the_link_prints_into_its_pane() {
    let (socket, root) = daemon("start");
    let mut c = ProjectClient::connect(&socket, &root, 24, 80).expect("connected");
    assert!(c.is_connected());
    assert_eq!(c.harnesses.find("cat").map(|h| h.program.as_str()), Some("cat"));

    let spec = c.harnesses.find("cat").unwrap().spec();
    c.spawn("cat", &spec, None).expect("asked");
    let answered = until(&mut c, |_, a| !a.is_empty());
    let Answered { then, answer, .. } = &answered[0];
    assert_eq!(*then, Then::Started { harness: "cat".into(), session: None });
    let pane = answer.as_ref().expect("started")["pane"].as_u64().expect("its pane") as u32;
    until(&mut c, |c, _| c.view(pane).is_some());

    c.input(pane, b"hello from the desktop\r").expect("typed");
    until(&mut c, |c, _| {
        c.view(pane).is_some_and(|v| v.contents().contains("hello from the desktop"))
    });
    let shown: String =
        c.view(pane).unwrap().screen()[0].iter().map(|cell| cell.text.as_str()).collect();
    assert!(shown.starts_with("hello from the desktop"), "{shown:?}");
    assert!(!c.owes_any(|_| true), "every answer taken");
    shutdown(&socket, &root);
}

#[test]
fn a_read_is_answered_into_the_project_and_a_refusal_is_handed_back() {
    let (socket, root) = daemon("read");
    let mut c = ProjectClient::connect(&socket, &root, 24, 80).expect("connected");
    // Nothing on record: the daemon refuses, and nothing is kept as read.
    c.read("judges", "evl_1", None, Then::Judges { eval: "evl_1".into() }).expect("asked");
    until(&mut c, |c, _| !c.owes_any(|_| true));
    assert!(c.read.is_empty());
    // Its reason is kept, to be said where the record would be.
    assert!(c.refused.contains_key(&Then::Judges { eval: "evl_1".into() }));
    c.act("eval", None, None, None).expect("asked");
    let answered = until(&mut c, |_, a| !a.is_empty());
    assert_eq!(answered[0].then, Then::Refusal);
    assert!(answered[0].answer.is_err(), "no agent, no Eval: {answered:?}");
    shutdown(&socket, &root);
}

/// A daemon of another protocol at a socket of its own: it refuses every hello.
fn other_version(name: &str) -> PathBuf {
    use std::io::{BufRead, BufReader, Write};
    let socket = weft_proto::private_socket(name);
    let _ = std::fs::remove_file(&socket);
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut writer = stream.try_clone().unwrap();
            for line in BufReader::new(stream).lines() {
                let Ok(line) = line else { break };
                let m: serde_json::Value = serde_json::from_str(&line).unwrap();
                let no = serde_json::json!({"id": m["id"], "error": {"code": "protocol",
                    "message": "this daemon speaks protocol 2, not 3"}});
                writeln!(writer, "{no}").unwrap();
            }
        }
    });
    socket
}

/// A window that finds another version of Weft running says so, and how to
/// end it, rather than a bare protocol number.
#[test]
fn a_window_refused_by_another_version_says_how_to_end_it() {
    let socket = other_version("weft-desktop-other-version");
    let refused =
        ProjectClient::connect(&socket, Path::new("."), 24, 80).err().expect("refused").to_string();
    assert_eq!(
        refused,
        "Another version of Weft is running (this daemon speaks protocol 2, not 3). \
         `weft stop` ends it and its agents."
    );
}

/// A project whose daemon went is opened again only on one that listens: a
/// window never starts the daemon the person stopped. One of another
/// protocol is a newer Weft, which the window starts again as.
#[test]
fn a_lost_project_comes_back_only_to_a_daemon_that_listens() {
    let gone = weft_proto::private_socket("weft-desktop-gone");
    assert!(matches!(ProjectClient::again(&gone, Path::new("."), 24, 80), Again::Waiting));
    assert!(!gone.exists(), "no daemon was started");

    let newer = other_version("weft-desktop-newer");
    assert!(matches!(ProjectClient::again(&newer, Path::new("."), 24, 80), Again::Newer(_)));

    let (socket, root) = daemon("again");
    match ProjectClient::again(&socket, &root, 24, 80) {
        Again::Back(c) => assert!(c.is_connected()),
        _ => panic!("the daemon listens"),
    }
    shutdown(&socket, &root);
}

/// An app that speaks ACP with `headless` as its first word, and is else a
/// terminal that says so.
const APP: &str = r#"
if [ "$1" != headless ]; then echo "the app's own screen"; read -r _; exit; fi
while read -r line; do
  id=$(echo "$line" | sed 's/.*"id":\([0-9]*\).*/\1/')
  case "$line" in
    *'"initialize"'*) echo "{\"id\":$id,\"result\":{\"agentCapabilities\":{}}}" ;;
    *'"session/new"'*) echo "{\"id\":$id,\"result\":{\"sessionId\":\"s1\"}}" ;;
    *'"session/load"'*) echo "{\"id\":$id,\"result\":{}}" ;;
    *'"q1"'*) echo "{\"id\":$(cat prompt),\"result\":{\"stopReason\":\"end_turn\"}}" ;;
    *'"session/prompt"'*) echo "$id" > prompt
      echo '{"id":"q1","method":"session/request_permission","params":{"sessionId":"s1","toolCall":{"title":"rm","rawInput":{"command":"rm it"}},"options":[{"optionId":"y","kind":"allow_once"},{"optionId":"n","kind":"reject_once"}]}}' ;;
  esac
done
"#;

#[test]
fn an_agent_with_no_terminal_is_talked_with_through_the_link() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app.sh"), APP).unwrap();
    let mut p = weft_core::harness::fixture::file("grok");
    p["program"] = "/bin/sh".into();
    p["args"] = serde_json::json!([dir.path().join("app.sh")]);
    p["headless"]["command"] = serde_json::json!(["headless"]);
    let h = Harness::of("app", &p).expect("a harness");
    // SAFETY: nextest runs each test in a process of its own.
    unsafe { std::env::set_var(h.config_env.as_ref().unwrap(), dir.path()) };
    let root = std::env::temp_dir().join(format!("weft-desktop-talk-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("root");
    let trusted =
        format!("[folders.\"{}\"]\ntrusted = true\n", root.canonicalize().unwrap().display());
    std::fs::write(dir.path().join("trusted_folders.toml"), trusted).unwrap();
    let (socket, root) = daemon_with("talk", h);

    let mut c = ProjectClient::connect(&socket, &root, 24, 80).expect("connected");
    c.spawn("app", "unused", None).expect("asked");
    let rests = |c: &ProjectClient, _: &[Answered]| c.agent(0).is_some_and(|a| a.may_open());
    until(&mut c, rests);
    assert_eq!(c.view(0).unwrap().turn, Some(Turn::Ready));

    c.say(0, "remove it").expect("said");
    until(&mut c, |c, _| c.agent(0).is_some_and(|a| !a.asks.is_empty()));
    assert_eq!(c.view(0).unwrap().turn, Some(Turn::Waiting));
    let ask = c.agent(0).unwrap().asks[0].id;
    let yes = SessionVerb::Answer { ask, allow: true, for_session: false, picked: Vec::new() };
    c.session_act(0, yes).expect("answered");
    until(&mut c, rests);
    assert_eq!(c.view(0).unwrap().landed[0].text, "remove it", "shown until its record has it");

    // Its own terminal is a screen of its own, new each time it opens.
    c.session_act(0, SessionVerb::Terminal { rows: 24, cols: 80, light: false }).expect("opened");
    until(&mut c, |c, _| c.view(0).unwrap().contents().contains("the app's own screen"));
    c.session_act(0, SessionVerb::Back).expect("closed");
    until(&mut c, rests);
    assert_eq!(c.agent(0).unwrap().session.as_deref(), Some("s1"), "the same session");

    // A window opened later is told of it as it stands.
    let mut later = ProjectClient::connect(&socket, &root, 24, 80).expect("connected");
    until(&mut later, |c, _| c.agent(0).is_some());
    c.session_act(0, SessionVerb::End).expect("ended");
    until(&mut c, |c, _| c.agent(0).is_some_and(|a| !a.here()));
    assert!(!c.view(0).unwrap().running, "an ended one stays, to be gone on with");
    shutdown(&socket, &root);
}
