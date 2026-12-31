//! weftd takes the signals: its socket is the
//! user's alone, a harness it starts is told its pane, its token and its
//! socket, a signal is its agent's only with the token it carries, one with
//! no pane is a session no agent holds, a wrong token records nothing, and
//! the receipts outlive the daemon.

mod support;

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use weft::protocol::{self, Call, Event, Line, Lines, PROTOCOL};
use weft::server;
use weft::turns::Turn;
use weft_core::signal::Sent;

struct Client {
    next: u64,
    stream: UnixStream,
    lines: Lines<UnixStream>,
    /// The sessions carried, as the open answer and every `agents` event
    /// since have told them.
    rows: Vec<weft_core::sessions::Row>,
}

impl Client {
    fn attach(socket: &Path, root: &Path) -> Self {
        let deadline = Instant::now() + Duration::from_secs(5);
        let stream = loop {
            if let Ok(s) = UnixStream::connect(socket) {
                break s;
            }
            assert!(Instant::now() < deadline, "the daemon never came up");
            std::thread::sleep(Duration::from_millis(20));
        };
        let lines = Lines::new(stream.try_clone().expect("clone"));
        let mut c = Client { next: 1, stream, lines, rows: Vec::new() };
        c.answer(Call::Hello { client: "test".into(), protocol: PROTOCOL });
        let path = root.to_string_lossy().into_owned();
        let opened = c.answer(Call::Open { path, rows: 24, cols: 80, raw: false });
        c.rows = serde_json::from_value(opened["agents"]["sessions"].clone()).unwrap();
        c
    }

    /// What an `agents` event moved, taken.
    fn take(&mut self, line: &Line) -> bool {
        let Line::Event(Event::Agents { changed, gone, .. }) = line else { return false };
        weft_core::sessions::apply(&mut self.rows, changed, gone);
        true
    }

    fn send(&mut self, call: Call) -> u64 {
        let id = self.next;
        self.next += 1;
        protocol::send(&mut self.stream, &Line::Call { id, call }.encode()).expect("send");
        id
    }

    fn answer(&mut self, call: Call) -> serde_json::Value {
        let id = self.send(call);
        loop {
            match self.lines.next().expect("read").expect("a line") {
                Line::Result { id: got, result } if got == id => return result,
                Line::Error { id: got, message, .. } if got == id => panic!("{message}"),
                other => {
                    self.take(&other);
                }
            }
        }
    }

    /// Until the sessions, as told, are what `pick` says yes to.
    fn agents_until(&mut self, pick: impl Fn(&[weft_core::sessions::Row]) -> bool) {
        self.stream.set_read_timeout(Some(Duration::from_secs(5))).expect("timeout");
        while !pick(&self.rows) {
            match self.lines.next() {
                Ok(Some(line)) => {
                    self.take(&line);
                }
                other => panic!("the agents never said so: {other:?}"),
            }
        }
    }
}

/// The daemon, with one harness, `codex`, whose sessions run on the
/// stand-in in the socket's agents folder.
fn serve(socket: &Path, config: &Path) {
    let (listening, config) = (socket.to_path_buf(), config.to_path_buf());
    let harnesses = support::headless_harnesses(&support::agents_dir(socket), &["codex"]);
    std::thread::spawn(move || {
        let _ = server::Session::serve_with(&listening, &config, Some(harnesses));
    });
}

/// A session of `codex` started with no terminal, in the project.
fn start() -> Call {
    Call::StartSession { harness: "codex".into(), session: None, folder: None, account: None }
}

fn receipt(config: &Path, root: &Path, session: &str) -> PathBuf {
    weft::receipts::project_dir(&weft::receipts::base_of(config), root)
        .join("codex")
        .join(format!("{session}.jsonl"))
}

fn state(event: &str, session: &str, root: &Path) -> Sent {
    Sent {
        harness: "codex".into(),
        hook: "Hook".into(),
        session: session.into(),
        workspace: Some(root.to_string_lossy().into_owned()),
        state: Some(event.into()),
        ..Sent::default()
    }
}

#[test]
fn the_socket_is_the_users_alone() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let socket = protocol::private_socket("weft-private");
    serve(&socket, &home.path().join("config.toml"));
    let root = home.path().join("project");
    std::fs::create_dir_all(&root).unwrap();
    let mut c = Client::attach(&socket, &root);
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&socket), 0o600, "the socket");
    assert_eq!(mode(socket.parent().unwrap()), 0o700, "its folder");
    c.send(Call::Shutdown);
}

#[test]
fn a_signal_is_its_agents_only_with_its_token_and_outlives_the_daemon() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join("config.toml");
    let root = home.path().join("project");
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let socket = protocol::private_socket("weft-signals");
    let agents = support::agents_dir(&socket);
    serve(&socket, &config);
    let mut c = Client::attach(&socket, &root);
    c.answer(start());

    // The harness is told its pane, its token and the daemon's socket.
    let env = support::pane_env(&agents, 0);
    let var = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap();
    assert_eq!(var("WEFT_PANE"), "0");
    assert_eq!(var("WEFT_PANE_TOKEN").len(), 32, "128 bits, as hex");
    assert_eq!(var("WEFT_SOCKET"), socket.to_string_lossy());

    // A wrong token, or a pane that is not there, records nothing.
    let mut forged = state("waiting", "s1", &root);
    forged.pane = Some(0);
    forged.token = Some("0".repeat(32));
    support::signal(&socket, forged.clone());
    forged.pane = Some(9);
    forged.token = Some(var("WEFT_PANE_TOKEN"));
    support::signal(&socket, forged);

    // The agent's own signal, with its token, is recorded once.
    support::pane_says(&socket, &agents, &root, "codex", 0, "s1", "working");
    let receipt_of = |session: &str| {
        let file = receipt(&config, &root, session);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !file.exists() {
            assert!(Instant::now() < deadline, "no receipt of {session}");
            std::thread::sleep(Duration::from_millis(20));
        }
        std::fs::read_to_string(file).unwrap()
    };
    let lines = receipt_of("s1");
    assert_eq!(lines.lines().count(), 1, "the forged events left no line: {lines}");

    // A session no agent holds is recorded.
    support::signal(&socket, state("waiting", "t9", &root));
    c.agents_until(|sessions| {
        sessions.iter().any(|s| s.id == "t9" && s.turn == Some(Turn::Waiting))
    });
    support::pane_says(&socket, &agents, &root, "codex", 0, "s1", "waiting");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !receipt_of("s1").contains("waiting") {
        assert!(Instant::now() < deadline, "the agent's own signal was not recorded");
        std::thread::sleep(Duration::from_millis(20));
    }

    // A session another harness runs inside the agent (it inherits the
    // token) is that harness's.
    let mut nested = state("turn_ended", "n1", &root);
    nested.harness = "claude-code".into();
    nested.pane = Some(0);
    nested.token = Some(var("WEFT_PANE_TOKEN"));
    support::signal(&socket, nested);
    c.agents_until(|sessions| sessions.iter().any(|s| s.id == "n1"));

    // A session or harness that is not only an id names no file anywhere.
    let mut escape = state("waiting", "../../escape", &root);
    escape.harness = "../codex".into();
    support::signal(&socket, escape);
    // A folder under one that holds `.fab7/` but no record is its own project.
    let outer = home.path().join("outer");
    let inner = outer.join("inner");
    std::fs::create_dir_all(outer.join(".fab7/weft")).unwrap();
    std::fs::create_dir_all(&inner).unwrap();
    let inner = inner.canonicalize().unwrap();
    support::signal(&socket, state("working", "i1", &inner));
    let mine = receipt(&config, &inner, "i1");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !mine.exists() {
        assert!(Instant::now() < deadline, "the inner project's receipt never came");
        std::thread::sleep(Duration::from_millis(20));
    }
    let base = weft::receipts::base_of(&config);
    let walked = std::process::Command::new("find").arg(&base).output().unwrap();
    let walked = String::from_utf8_lossy(&walked.stdout);
    assert!(!walked.contains("escape"), "{walked}");
    assert!(!home.path().join("escape").exists() && !base.join("escape").exists());
    c.send(Call::Shutdown);

    // Started again, the daemon reads every session's state from its receipts.
    let deadline = Instant::now() + Duration::from_secs(5);
    while protocol::is_live(&socket) {
        assert!(Instant::now() < deadline, "the daemon never stopped");
        std::thread::sleep(Duration::from_millis(20));
    }
    serve(&socket, &config);
    let mut again = Client::attach(&socket, &root);
    again.agents_until(|sessions| {
        let of = |id: &str| sessions.iter().find(|s| s.id == id).and_then(|s| s.turn);
        of("s1") == Some(Turn::Waiting) && of("t9") == Some(Turn::Waiting)
    });
    again.send(Call::Shutdown);
}

/// A reply that ends in a question is a turn that ended: only a request the
/// harness makes needs the person. So is one that Weft 0.8 recorded as
/// asking.
#[test]
fn a_reply_that_asks_is_a_turn_that_ended() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join("config.toml");
    let root = home.path().join("project");
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let old = receipt(&config, &root, "old");
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    let now = weft_core::turns::stamp(weftd::turns::now_millis());
    let line = serde_json::json!({"event": "turn_ended", "session": "old", "time": now,
                                  "harness": "codex", "asked": true});
    std::fs::write(&old, format!("{line}\n")).unwrap();
    let socket = protocol::private_socket("weft-asked");
    let agents = support::agents_dir(&socket);
    serve(&socket, &config);
    let mut c = Client::attach(&socket, &root);
    c.answer(start());
    support::pane_says(&socket, &agents, &root, "codex", 0, "s1", "working");
    let ended = Sent {
        said: Some("Should I also update the docs? Please confirm before I continue.".into()),
        pane: Some(0),
        token: Some(support::token_of(&agents, 0)),
        ..state("turn_ended", "s1", &root)
    };
    support::signal(&socket, ended);
    c.agents_until(|sessions| {
        let turn = |id: &str| sessions.iter().find(|s| s.id == id).and_then(|s| s.turn);
        let all = [turn("s1"), turn("old")];
        assert!(!all.contains(&Some(Turn::Waiting)), "{all:?}");
        all == [Some(Turn::TurnEnded); 2]
    });
    let lines = std::fs::read_to_string(receipt(&config, &root, "s1")).unwrap();
    assert!(!lines.contains("ask"), "{lines}");
    c.send(Call::Shutdown);
}
