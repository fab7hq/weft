//! A client can leave and come back, and the agents keep working while it is
//! gone.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use weft::protocol;
use weft::protocol::{Call, Event, Line, Lines, PROTOCOL, SessionVerb};
use weft::server;

mod support;

/// A daemon listening at `socket`, its config `config`, with `codex` and
/// `claude-code` running their sessions on the stand-in.
fn serve(socket: &Path, config: &Path) {
    let (listening, config) = (socket.to_path_buf(), config.to_path_buf());
    let agents = support::agents_dir(socket);
    let harnesses = support::headless_harnesses(&agents, &["codex", "claude-code"]);
    std::thread::spawn(move || {
        let _ = server::Session::serve_with(&listening, &config, Some(harnesses));
    });
}

/// A session of `harness` started with no terminal, in the project.
fn start(harness: &str) -> Call {
    Call::StartSession { harness: harness.into(), session: None, folder: None, account: None }
}

/// A prompt the person sends the agent in `pane`.
fn say(pane: u32, text: &str) -> Call {
    Call::Session {
        pane,
        verb: SessionVerb::Prompt { text: text.into(), step: None, files: vec![] },
    }
}

/// What the agent in `pane` was sent, once it holds `needle`.
fn typed(socket: &Path, pane: u32, needle: &str) -> String {
    let file = support::agents_dir(socket).join(format!("typed-{pane}"));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        if text.contains(needle) {
            return text;
        }
        assert!(Instant::now() < deadline, "the agent was never sent {needle:?}: {text:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

struct Client {
    next: u64,
    /// What `project.open` answered: this project's agents and board.
    opened: serde_json::Value,
    stream: UnixStream,
    frames: Lines<UnixStream>,
}

impl Client {
    fn attach(socket: &PathBuf, project: &Path) -> Self {
        Self::attach_at(socket, project, 24, 80)
    }

    /// Attach from a window of this size.
    fn attach_at(socket: &PathBuf, project: &Path, rows: u16, cols: u16) -> Self {
        Self::attach_as(socket, project, rows, cols, "test")
    }

    /// Attach as a client that calls itself `name` in its hello.
    fn attach_as(socket: &PathBuf, project: &Path, rows: u16, cols: u16, name: &str) -> Self {
        let deadline = Instant::now() + Duration::from_secs(5);
        let stream = loop {
            if let Ok(s) = UnixStream::connect(socket) {
                break s;
            }
            assert!(Instant::now() < deadline, "the server never came up");
            std::thread::sleep(Duration::from_millis(20));
        };
        let frames = Lines::new(stream.try_clone().expect("clone"));
        let mut c = Client { stream, frames, next: 1, opened: serde_json::json!({}) };
        c.answer(Call::Hello { client: name.into(), protocol: PROTOCOL }).expect("hello");
        c.opened = c
            .answer(Call::Open {
                rows,
                cols,
                path: project.to_string_lossy().into_owned(),
                raw: true,
            })
            .expect("project.open");
        c
    }

    fn send(&mut self, call: Call) {
        self.call(call);
    }

    fn call(&mut self, call: Call) {
        let id = self.next;
        self.next += 1;
        self.stream.write_all(&Line::Call { id, call }.encode()).expect("write");
        self.stream.flush().expect("flush");
    }

    /// Make a call and wait for its answer: the result, or the error code.
    fn answer(&mut self, call: Call) -> Result<serde_json::Value, String> {
        let id = self.next;
        self.call(call);
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            // A connection the daemon has shut refuses a timeout on some
            // systems; its lines are still read to their end.
            let _ = self.stream.set_read_timeout(Some(Duration::from_millis(100)));
            match self.frames.next() {
                Ok(Some(Line::Result { id: got, result })) if got == id => return Ok(result),
                Ok(Some(Line::Error { id: got, code, .. })) if got == id => return Err(code),
                Ok(None) => break,
                _ => continue,
            }
        }
        panic!("no answer to call {id}");
    }

    /// The next event, or nothing within the budget.
    fn next_event(&mut self, within: Duration) -> Option<Event> {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            self.stream.set_read_timeout(Some(Duration::from_millis(100))).expect("timeout");
            match self.frames.next() {
                Ok(Some(Line::Event(e))) => return Some(e),
                Ok(Some(_)) => continue,
                Ok(None) => return None,
                Err(_) => continue, // a read timeout, not a failure
            }
        }
        None
    }

    /// Events until one of them is what is being waited for.
    fn wait_until<T>(&mut self, mut pick: impl FnMut(Event) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(found) = self.next_event(Duration::from_millis(250)).and_then(&mut pick) {
                return found;
            }
        }
        panic!("nothing arrived");
    }

    /// The state of the agent in `pane`, once it says it runs with no
    /// terminal and no turn.
    fn wait_ready(&mut self, pane: u32) -> serde_json::Value {
        self.wait_until(|e| match e {
            Event::Session { state }
                if state["pane"] == pane
                    && state["runs"] == "headless"
                    && state["turn"] == false =>
            {
                Some(state)
            }
            _ => None,
        })
    }

    fn wait_for_pending(&mut self) -> (String, String) {
        self.wait_until(|e| match e {
            Event::Pending { id, what, .. } => Some((id, what)),
            _ => None,
        })
    }

    fn wait_for_resolved(&mut self) -> (String, bool) {
        self.wait_until(|e| match e {
            Event::Resolved { id, yes } => Some((id, yes)),
            _ => None,
        })
    }

    /// The agents this project had when it was opened, from the answer.
    fn sessions(&self) -> Vec<serde_json::Value> {
        self.opened["sessions"].as_array().cloned().unwrap_or_default()
    }

    /// Whether nothing is heard of an agent of `harness` for this long.
    fn hears_none_of(&mut self, harness: &str, how_long: Duration) -> bool {
        let deadline = Instant::now() + how_long;
        while Instant::now() < deadline {
            if let Some(Event::Session { state }) = self.next_event(Duration::from_millis(50))
                && state["harness"] == harness
            {
                return false;
            }
        }
        true
    }
}

fn session(name: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("weft-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("root");
    let socket = protocol::private_socket("weft-detach");
    let _ = std::fs::remove_file(&socket);
    serve(&socket, &socket.with_extension("no-config.toml"));
    (root, socket)
}

#[test]
fn an_agent_keeps_working_while_no_client_is_attached() {
    let (root, socket) = session("detach");

    // A client starts an agent and gives it something to do.
    let mut first = Client::attach(&socket, &root);
    first.send(start("codex"));
    first.wait_ready(0);
    first.send(say(0, "before the client left"));
    typed(&socket, 0, "before the client left");

    // It leaves. Nothing is stopped.
    first.send(Call::Detach);
    drop(first);
    std::thread::sleep(Duration::from_millis(400));

    // A new client arrives and finds the agent still there.
    let mut second = Client::attach(&socket, &root);
    let sessions = second.sessions();
    assert_eq!(sessions.len(), 1, "the agent outlived the client");
    assert_eq!(sessions[0]["runs"], "headless", "and its process is still alive");

    // And it is a live agent, not a recording.
    second.send(say(0, "after the client returned"));
    typed(&socket, 0, "after the client returned");

    second.send(Call::Shutdown);
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn a_project_closes_when_its_last_client_leaves_and_no_agent_runs() {
    let root = std::env::temp_dir().join(format!("weft-closes-{}", std::process::id()));
    let (busy, idle) = (root.join("busy"), root.join("idle"));
    for p in [&busy, &idle] {
        std::fs::create_dir_all(p).expect("project");
    }
    // What an earlier daemon left listed is not open in this one.
    std::fs::create_dir_all(&root).expect("root");
    std::fs::write(
        root.join("projects.json"),
        r#"{"projects":[{"path":"/gone/before","opened":1}]}"#,
    )
    .expect("left over");
    let socket = protocol::private_socket("weft-detach");
    serve(&socket, &root.join("config.toml"));
    let listed = || {
        let text = std::fs::read_to_string(root.join("projects.json")).unwrap_or_default();
        (text.contains("/busy\""), text.contains("/idle\""))
    };

    // A window in each project; an agent runs in one.
    let mut a = Client::attach(&socket, &busy);
    let left_over = std::fs::read_to_string(root.join("projects.json")).unwrap_or_default();
    assert!(
        !left_over.contains("/gone/before"),
        "a new daemon starts with none listed: {left_over}"
    );
    a.send(start("codex"));
    a.wait_ready(0);
    let mut b = Client::attach(&socket, &idle);
    // `weft remote` opens every listed project; it keeps none open.
    let mut remote = Client::attach_as(&socket, &idle, 24, 80, "weft-remote/0.2.0");
    let _remote_busy = Client::attach_as(&socket, &busy, 24, 80, "weft-remote/0.2.0");
    assert_eq!(listed(), (true, true));

    // Both windows leave.
    a.send(Call::Detach);
    drop(a);
    b.send(Call::Detach);
    drop(b);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        listed(),
        (true, false),
        "the project with an agent running stays; the other closes"
    );
    // Already shut, on some systems setting a timeout on it is refused.
    let _ = remote.stream.set_read_timeout(Some(Duration::from_secs(5)));
    let ended = loop {
        match remote.frames.next() {
            Ok(Some(_)) => continue,
            Ok(None) => break true,
            Err(_) => break false,
        }
    };
    assert!(ended, "weft remote's connection to the closed project ends");

    // The next window to open it opens it again.
    let mut c = Client::attach(&socket, &idle);
    assert!(c.sessions().is_empty());
    assert_eq!(listed(), (true, true));
    c.send(Call::Shutdown);
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn a_window_that_stops_its_agents_stops_only_its_own() {
    let root = std::env::temp_dir().join(format!("weft-stops-own-{}", std::process::id()));
    let (mine, theirs) = (root.join("mine"), root.join("theirs"));
    for p in [&mine, &theirs] {
        std::fs::create_dir_all(p).expect("project");
    }
    let socket = protocol::private_socket("weft-detach");
    serve(&socket, &root.join("config.toml"));
    let mut a = Client::attach(&socket, &mine);
    a.send(start("codex"));
    a.wait_ready(0);
    let mut b = Client::attach(&socket, &theirs);
    b.send(start("codex"));
    b.wait_ready(0);

    // Quit and stop the agents, as the desktop app does: its own, then leave.
    a.send(Call::CloseAgent { pane: 0 });
    a.send(Call::Detach);
    drop(a);
    std::thread::sleep(Duration::from_millis(400));

    let mut again = Client::attach(&socket, &theirs);
    let sessions = again.sessions();
    assert_eq!(sessions.len(), 1, "the other project's agent is still there");
    assert_eq!(sessions[0]["runs"], "headless", "and still running");
    let listed = || std::fs::read_to_string(root.join("projects.json")).unwrap_or_default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while listed().contains("/mine\"") {
        assert!(Instant::now() < deadline, "the stopped project closed: {}", listed());
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(b);
    again.send(Call::Shutdown);
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn two_clients_see_the_same_session_at_once() {
    let (root, socket) = session("two");

    let mut a = Client::attach(&socket, &root);
    a.send(start("codex"));
    a.wait_ready(0);

    let mut b = Client::attach(&socket, &root);
    assert_eq!(b.sessions().len(), 1, "the second client sees the first's agent");

    // What it says to one is heard by both.
    a.send(say(0, "shared"));
    let said = |c: &mut Client| {
        c.wait_until(|e| match e {
            Event::Said { pane: 0, .. } => Some(()),
            _ => None,
        })
    };
    said(&mut a);
    said(&mut b);

    a.send(Call::Shutdown);
    std::fs::remove_dir_all(&root).ok();
}

/// A window that stops reading is let go, not waited on: the daemon is one
/// loop, and every other window would wait with it.
#[test]
fn a_client_that_stops_reading_is_dropped_and_the_rest_still_hear() {
    let (root, socket) = session("stalled");
    let mut stuck = Client::attach(&socket, &root);
    let mut live = Client::attach(&socket, &root);
    // Far more than a socket holds for a reader that never reads: each
    // staged prompt is put in front of every window.
    for _ in 0..8 {
        let staged = live.answer(Call::Stage {
            pane: 0,
            bytes: vec![b'x'; 100_000],
            what: "flood".into(),
            why: String::new(),
        });
        assert!(staged.is_ok(), "{staged:?}");
    }
    live.answer(Call::Hello { client: "test".into(), protocol: PROTOCOL }).expect("answered");
    // A connection the daemon has shut refuses a timeout on some systems.
    let _ = stuck.stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut rest = Vec::new();
    use std::io::Read as _;
    let _ = stuck.stream.read_to_end(&mut rest);
    assert!(rest.len() < 400_000, "the stuck window was let go, its connection ended");
}

#[test]
fn a_socket_left_behind_by_a_dead_server_does_not_block_a_new_one() {
    let root = std::env::temp_dir().join(format!("weft-stale-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("root");
    let socket = protocol::private_socket("weft-detach");
    std::fs::create_dir_all(socket.parent().unwrap()).expect("dir");
    std::fs::write(&socket, b"not a server").expect("stale file");

    assert!(!protocol::is_live(&socket), "a leftover file is not a session");
    protocol::clear_dead(&socket);

    let listening = socket.clone();
    std::thread::spawn(move || {
        let _ = server::Session::serve(&listening, &listening.with_extension("no-config.toml"));
    });
    let mut c = Client::attach(&socket, &root);
    assert!(c.sessions().is_empty(), "a fresh daemon starts with no agents");

    c.send(Call::Shutdown);
    std::fs::remove_dir_all(&root).ok();
}

/// One daemon, many projects. Two clients on two projects see only their own
/// agents, each numbered from one. Nothing crosses.
#[test]
fn two_projects_share_a_daemon_and_see_none_of_each_others_agents() {
    let socket = protocol::private_socket("weft-two-projects");
    let a = project("two-a");
    let b = project("two-b");
    serve(&socket, &socket.with_extension("no-config.toml"));

    let mut one = Client::attach(&socket, &a);
    let mut two = Client::attach(&socket, &b);
    one.send(start("codex"));
    two.send(start("claude-code"));

    // Each is told about its own, numbered from one within its project.
    let ready_a = one.wait_ready(0);
    let ready_b = two.wait_ready(0);
    assert_eq!(ready_a["harness"], "codex");
    assert_eq!(ready_b["harness"], "claude-code");

    // And neither hears the other's.
    assert!(one.hears_none_of("claude-code", Duration::from_millis(400)), "a heard b");
    assert!(two.hears_none_of("codex", Duration::from_millis(400)), "b heard a");

    let mut stop = Client::attach(&socket, &a);
    stop.send(Call::Shutdown);
    std::fs::remove_dir_all(&a).ok();
    std::fs::remove_dir_all(&b).ok();
}

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("weft-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("project dir");
    dir
}

/// The pending queue is the daemon's. Two clients on one project both see a
/// staged prompt, and only the first answer lands.
#[test]
fn a_staged_prompt_reaches_every_client_and_is_answered_once() {
    let socket = protocol::private_socket("weft-pending");
    let root = project("pending");
    serve(&socket, &socket.with_extension("no-config.toml"));

    let mut one = Client::attach(&socket, &root);
    let mut two = Client::attach(&socket, &root);
    one.send(start("codex"));
    one.wait_ready(0);
    two.wait_ready(0);

    one.send(Call::Stage {
        pane: 0,
        bytes: b"ship the endpoint".to_vec(),
        what: "Ready to send to codex".into(),
        why: "This is the exact wording.".into(),
    });

    // Both are asked, with the same id.
    let (id_one, what) = one.wait_for_pending();
    let (id_two, _) = two.wait_for_pending();
    assert_eq!(id_one, id_two, "one question, not one each");
    assert_eq!(what, "Ready to send to codex");

    // The second client answers. The first is told.
    two.send(Call::Resolve { pending: id_two, yes: true });
    assert_eq!(one.wait_for_resolved(), (id_one.clone(), true));
    typed(&socket, 0, "ship the endpoint");

    // And the first client's own answer finds nothing left to answer, rather
    // than sending the prompt a second time.
    assert_eq!(one.answer(Call::Resolve { pending: id_one, yes: true }), Err("gone".to_string()));
    std::thread::sleep(Duration::from_millis(300));
    let sent = typed(&socket, 0, "ship the endpoint");
    assert_eq!(sent.matches("ship the endpoint").count(), 1, "sent once: {sent}");

    let mut stop = Client::attach(&socket, &root);
    stop.send(Call::Shutdown);
    std::fs::remove_dir_all(&root).ok();
}

/// Weft's machine data: the projects open in the daemon, beside its
/// `config.toml`, for a second window's picker to offer.
#[test]
fn a_second_window_is_offered_the_projects_the_first_opened() {
    let home = project("machine");
    let config = home.join("config.toml");
    let socket = protocol::private_socket("weft-projects");
    let listening = socket.clone();
    let serving = config;
    std::thread::spawn(move || {
        let _ = server::Session::serve(&listening, &serving);
    });
    let (one, two) = (project("opened-one"), project("opened-two"));
    let _a = Client::attach(&socket, &one);
    let mut b = Client::attach(&socket, &two);

    let text = std::fs::read_to_string(home.join("projects.json")).expect("the list");
    let offered: Vec<PathBuf> = weft::projects::read(&text).into_iter().map(|p| p.path).collect();
    assert_eq!(offered, [one.clone(), two.clone()], "{text}");
    assert!(weft::projects::read(&text).iter().all(|p| p.opened > 0), "{text}");

    b.send(Call::Shutdown);
    for dir in [home, one, two] {
        std::fs::remove_dir_all(dir).ok();
    }
}

/// Agents are told when they change, and only then: two sessions and no new
/// receipt send nothing more.
#[test]
fn agents_are_sent_once_until_a_receipt_moves() {
    let (root, socket) = session("agents-once");
    let mut c = Client::attach(&socket, &root);
    // Two sessions no pane holds, as a harness run elsewhere signals them.
    for (harness, id) in [("codex", "s1"), ("claude-code", "s2")] {
        support::signal(
            &socket,
            weft_core::signal::Sent {
                harness: harness.into(),
                hook: "Hook".into(),
                session: id.into(),
                workspace: Some(root.to_string_lossy().into_owned()),
                state: Some("turn_ended".into()),
                ..Default::default()
            },
        );
    }
    let mut rows: Vec<weft_core::sessions::Row> =
        serde_json::from_value(c.opened["agents"]["sessions"].clone()).unwrap();
    c.wait_until(|e| match e {
        Event::Agents { changed, gone, .. } => {
            weft_core::sessions::apply(&mut rows, &changed, &gone);
            (rows.len() == 2).then_some(())
        }
        _ => None,
    });
    c.send(start("codex"));
    let mut ready = false;
    c.wait_until(|e| {
        match e {
            Event::Agents { changed, gone, .. } => {
                weft_core::sessions::apply(&mut rows, &changed, &gone)
            }
            Event::Session { state } => {
                ready = state["runs"] == "headless" && state["turn"] == false;
            }
            _ => {}
        }
        (ready && rows.iter().any(|r| r.pane == Some(0))).then_some(())
    });
    let deadline = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < deadline {
        let again = c.next_event(Duration::from_millis(100));
        assert!(!matches!(again, Some(Event::Agents { .. })), "sent again: {again:?}");
    }
    c.send(Call::Shutdown);
    std::fs::remove_dir_all(&root).ok();
}

/// The person turns turbo mode on and off from Weft. It starts as
/// `config.toml` says, and stays as last switched.
#[test]
fn turbo_can_be_switched_and_stays_as_last_switched() {
    let root = project("turbo-switch");
    let socket = protocol::private_socket("weft-turbo-switch");
    serve(&socket, &socket.with_extension("no-config.toml"));
    let mut c = Client::attach(&socket, &root.canonicalize().unwrap());
    assert_eq!(c.opened.get("turbo"), Some(&serde_json::json!(false)), "off unless configured");
    let answer = c.answer(Call::Turbo { on: true }).expect("switched on");
    assert_eq!(answer.get("turbo"), Some(&serde_json::json!(true)));
    c.answer(Call::Turbo { on: false }).expect("switched off");
    let mut look = Client::attach(&socket, &root.canonicalize().unwrap());
    assert_eq!(look.opened.get("turbo"), Some(&serde_json::json!(false)), "as last switched");

    look.send(Call::Shutdown);
    std::fs::remove_dir_all(&root).ok();
}

// --- an unclean end --------------------------------------------------------

/// `weft --serve`, the real program, in a home and a runtime folder of its
/// own: its socket, and the process to kill.
fn real_daemon(home: &Path) -> (std::process::Child, PathBuf) {
    with_a_release(home);
    let runtime = home.join("run");
    std::fs::create_dir_all(&runtime).unwrap();
    let child = std::process::Command::new(env!("CARGO_BIN_EXE_weft"))
        .arg("--serve")
        .env("HOME", home)
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("PATH", "/usr/bin:/bin")
        .env_remove(weftd::service::MANAGED)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("weft --serve");
    let socket = runtime.join("weft").join("weft.sock");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !protocol::is_live(&socket) {
        assert!(Instant::now() < deadline, "the daemon never came up");
        std::thread::sleep(Duration::from_millis(20));
    }
    (child, socket)
}

/// A home already holding a fab7 release this Weft runs with (`local`, as a
/// checkout installs), so its daemon starts without reaching the network.
fn with_a_release(home: &Path) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("crates");
    let config = home.join(".fab7/rf/config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join(".revision"), "local\n").unwrap();
    // The first language of Voice came before.
    std::fs::create_dir_all(home.join(".fab7/weft/voice")).unwrap();
    std::fs::write(home.join(".fab7/weft/voice/given"), "").unwrap();
    // Each of Weft's parts from the same checkout, of the schema it reads.
    for part in weftd::fab7::parts(home) {
        std::fs::create_dir_all(&part.to).unwrap();
        std::fs::write(part.to.join(".revision"), "local\n").unwrap();
        std::fs::write(part.to.join(".schema"), format!("{}\n", part.schema)).unwrap();
    }
    let harnesses = home.join(".fab7/weft/harnesses");
    for entry in std::fs::read_dir(fixtures.join("weft-core/tests/fixtures/harnesses")).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), harnesses.join(entry.file_name())).unwrap();
    }
    // Codex runs its sessions on the stand-in.
    let codex = support::headless_file(&home.join("agents"));
    std::fs::write(harnesses.join("codex.toml"), codex).unwrap();
    assert!(weftd::fab7::runs_with(home), "a home this Weft runs with, so no download");
}

fn listed(home: &Path) -> Vec<PathBuf> {
    let text = std::fs::read_to_string(home.join(".fab7/weft/projects.json")).unwrap_or_default();
    weft::projects::read(&text).into_iter().map(|p| p.path).collect()
}

/// A daemon killed with two projects open starts again with both, each
/// reopened, with no agent running; a `weft stop` starts again with none.
#[test]
fn a_daemon_killed_with_two_projects_open_reopens_both() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path().canonicalize().unwrap();
    let (one, two) = (home.join("one"), home.join("two"));
    for p in [&one, &two] {
        std::fs::create_dir_all(p).unwrap();
    }
    let (mut daemon, socket) = real_daemon(&home);
    let mut a = Client::attach(&socket, &one);
    let b = Client::attach(&socket, &two);
    assert_eq!(a.opened["reopened"], serde_json::Value::Null, "opened by a window");
    a.send(start("codex"));
    a.wait_ready(0);

    // Killed: no `weft stop`, as a crash or a restart of the machine.
    daemon.kill().unwrap();
    daemon.wait().unwrap();
    drop((a, b));
    assert_eq!(listed(&home), [one.clone(), two.clone()], "the list outlives it");

    let started = weftd::turns::now_millis();
    let (mut daemon, socket) = real_daemon(&home);
    assert_eq!(listed(&home), [one.clone(), two], "both open again");
    let remote = Client::attach_as(&socket, &one, 24, 80, "weft-remote/0.2.0");
    let since = remote.opened["reopened"].as_i64().expect("reopened, with when");
    assert!(since >= started, "{since} is when this daemon started");
    assert_eq!(remote.sessions().len(), 0, "no agent runs in it");

    // `weft stop`: the next daemon opens nothing.
    protocol::stop(&socket).unwrap();
    daemon.wait().unwrap();
    assert!(listed(&home).is_empty(), "a stop empties the list");
    let (mut daemon, socket) = real_daemon(&home);
    assert!(listed(&home).is_empty(), "and nothing is reopened");
    protocol::stop(&socket).unwrap();
    daemon.wait().unwrap();
}

/// A daemon that finds a project listed (the one before it ended without a
/// stop) reopens it with its sessions ended, each resumable by its id.
#[test]
fn a_reopened_project_shows_its_sessions_ended_and_resumable() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join("config.toml");
    let root = home.path().join("gl");
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let agents = home.path().join("agents");
    let harnesses = support::headless_harnesses(&agents, &["codex"]);
    let serve = |socket: &PathBuf| {
        let (listening, config, harnesses) = (socket.clone(), config.clone(), harnesses.clone());
        std::thread::spawn(move || {
            let _ = server::Session::serve_with(&listening, &config, Some(harnesses));
        });
    };

    // The first daemon: a session of this project, its process now gone.
    let first = protocol::private_socket("weft-reopen-a");
    serve(&first);
    let mut c = Client::attach(&first, &root);
    let gone = std::process::Command::new("true").spawn().unwrap();
    let pid = gone.id();
    let start = weftd::process::info(pid).map(|i| i.start).or(Some("0.000001".into()));
    support::signal(
        &first,
        weft_core::signal::Sent {
            harness: "codex".into(),
            hook: "Hook".into(),
            session: "s_old".into(),
            workspace: Some(root.to_string_lossy().into_owned()),
            state: Some("turn_ended".into()),
            pid: Some(pid),
            pid_start: start,
            ..Default::default()
        },
    );
    let mut gone = gone;
    gone.wait().unwrap();
    c.wait_until(|e| match e {
        Event::Agents { changed, .. } if changed.iter().any(|r| r.id == "s_old") => Some(()),
        _ => None,
    });

    // The next daemon finds it listed, as one would after a crash.
    let second = protocol::private_socket("weft-reopen-b");
    serve(&second);
    let mut d = Client::attach_as(&second, &root, 24, 80, "weft-remote/0.2.0");
    assert!(d.opened["reopened"].is_i64(), "{}", d.opened["reopened"]);
    let rows = &d.opened["agents"]["sessions"];
    let old = rows.as_array().unwrap().iter().find(|r| r["id"] == "s_old").expect("listed");
    assert_eq!(old["state"], "ended", "{old}");

    // Resumed by its own id: no longer only reopened.
    d.send(Call::StartSession {
        harness: "codex".into(),
        session: Some("s_old".into()),
        folder: None,
        account: None,
    });
    let cleared = d.wait_until(|e| match e {
        Event::Reopened { since } => Some(since),
        _ => None,
    });
    assert_eq!(cleared, None, "a device resumed something in it");
    d.wait_ready(0);
    let loaded = std::fs::read_to_string(agents.join("loaded-0")).unwrap_or_default();
    assert_eq!(loaded.trim(), "s_old", "resumed by its own id");
    d.send(Call::Shutdown);
    c.send(Call::Shutdown);
}

/// A reopened project with no window is kept while nothing has been done in
/// it; a window's visit then closes it by the 2026-10-07 rule, and Dismiss
/// closes one at once.
#[test]
fn a_reopened_project_is_kept_until_someone_acts_in_it() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path().canonicalize().unwrap();
    let (kept, dismissed) = (home.join("kept"), home.join("dismissed"));
    for p in [&kept, &dismissed] {
        std::fs::create_dir_all(p).unwrap();
    }
    let list = weft::projects::write(&[
        weft::projects::Opened { path: kept.clone(), opened: 1 },
        weft::projects::Opened { path: dismissed.clone(), opened: 2 },
        weft::projects::Opened { path: "/gone/before".into(), opened: 3 },
    ]);
    std::fs::write(home.join("projects.json"), list).unwrap();
    let socket = protocol::private_socket("weft-reopen-kept");
    let (listening, config) = (socket.clone(), home.join("config.toml"));
    std::thread::spawn(move || {
        let _ = server::Session::serve(&listening, &config);
    });
    let now = || {
        let text = std::fs::read_to_string(home.join("projects.json")).unwrap_or_default();
        weft::projects::read(&text).into_iter().map(|p| p.path).collect::<Vec<_>>()
    };
    let mut remote = Client::attach_as(&socket, &kept, 24, 80, "weft-remote/0.2.0");
    assert_eq!(now(), [kept.clone(), dismissed.clone()], "a folder that is gone is not");

    // `weft remote` comes and goes: it holds nothing open, and nothing closes.
    remote.send(Call::Detach);
    drop(remote);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(now(), [kept.clone(), dismissed.clone()], "kept while nobody acted");

    // A window opens it, which is someone in it; when it leaves with no
    // agent running, it closes as any project would.
    let mut w = Client::attach(&socket, &kept);
    assert_eq!(w.opened["reopened"], serde_json::Value::Null, "a window holds it now");
    w.send(Call::Detach);
    drop(w);
    let until = |want: &[PathBuf]| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while now() != want {
            assert!(Instant::now() < deadline, "listed: {:?}, not {want:?}", now());
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    until(std::slice::from_ref(&dismissed));

    // Dismissed from a device: closed at once.
    let mut device = Client::attach_as(&socket, &dismissed, 24, 80, "weft-remote/0.2.0");
    assert_eq!(device.answer(Call::Dismiss), Ok(serde_json::json!({})));
    until(&[]);
    let mut stop = Client::attach(&socket, &home);
    stop.send(Call::Shutdown);
}
