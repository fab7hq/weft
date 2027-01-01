//! Versions side by side, and an update that finishes when no agent runs,
//! with the real program: two versions of it in a scratch home, and `weft` a
//! link to the newest, as `install.sh` lays them out.

use std::io::Write as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use weft::protocol::{self, Call, Event, Line, Lines, PROTOCOL};

mod support;

struct Machine {
    _home: tempfile::TempDir,
    home: PathBuf,
    bin: PathBuf,
    versions: PathBuf,
    socket: PathBuf,
}

impl Machine {
    /// Version `a` installed, and `weft` naming it.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let (bin, versions) = (home.join("bin"), home.join(".fab7/weft/versions"));
        std::fs::create_dir_all(&bin).unwrap();
        let m =
            Machine { _home: dir, socket: home.join("run/weft/weft.sock"), home, bin, versions };
        m.install("a");
        with_a_release(&m.home);
        m
    }

    /// Version `v` beside the others and `weft` naming it, as `install.sh`
    /// leaves them.
    fn install(&self, v: &str) {
        std::fs::create_dir_all(self.versions.join(v)).unwrap();
        std::fs::copy(env!("CARGO_BIN_EXE_weft"), self.versions.join(v).join("weft")).unwrap();
        let link = self.bin.join("weft");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(self.versions.join(v).join("weft"), link).unwrap();
    }

    /// `weft --serve`, through the link, detached as a service would run it.
    fn serve(&self) -> u32 {
        std::fs::create_dir_all(self.home.join("run")).unwrap();
        let mut child = std::process::Command::new(self.bin.join("weft"))
            .arg("--serve")
            .env("HOME", &self.home)
            .env("XDG_RUNTIME_DIR", self.home.join("run"))
            .env("PATH", format!("{}:/usr/bin:/bin", self.bin.display()))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        self.wait_live();
        let pid = child.id();
        // It runs until the test stops it; its exit is collected on the way.
        std::thread::spawn(move || child.wait());
        pid
    }

    fn wait_live(&self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !protocol::is_live(&self.socket) {
            assert!(Instant::now() < deadline, "the daemon never listened");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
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

/// What a process runs, as `ps` says it: its arguments.
fn args_of(pid: u32) -> String {
    let out = std::process::Command::new("ps")
        .args(["-o", "args=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Every process whose arguments hold `needle`.
fn running(needle: &str) -> Vec<String> {
    let out = std::process::Command::new("ps").args(["-axo", "args="]).output().unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.contains(needle))
        .map(str::to_string)
        .collect()
}

struct Client {
    next: u64,
    stream: UnixStream,
    lines: Lines<UnixStream>,
    heard: Vec<Event>,
    opened: serde_json::Value,
}

impl Client {
    fn open(socket: &Path, project: &Path) -> Self {
        let stream = UnixStream::connect(socket).expect("the daemon");
        let lines = Lines::new(stream.try_clone().unwrap());
        let mut c =
            Client { next: 1, stream, lines, heard: Vec::new(), opened: Default::default() };
        c.answer(Call::Hello { client: "test".into(), protocol: PROTOCOL }).expect("hello");
        let path = project.to_string_lossy().into_owned();
        c.opened = c.answer(Call::Open { path, rows: 24, cols: 80, raw: false }).expect("open");
        c
    }

    fn answer(&mut self, call: Call) -> Result<serde_json::Value, String> {
        let id = self.next;
        self.next += 1;
        self.stream.write_all(&Line::Call { id, call }.encode()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let _ = self.stream.set_read_timeout(Some(Duration::from_millis(100)));
            match self.lines.next() {
                Ok(Some(Line::Result { id: got, result })) if got == id => return Ok(result),
                Ok(Some(Line::Error { id: got, code, .. })) if got == id => return Err(code),
                Ok(Some(Line::Event(e))) => self.heard.push(e),
                Ok(None) => return Err("closed".into()),
                _ => continue,
            }
        }
        panic!("no answer to call {id}");
    }

    /// Whether the daemon closed this connection within `within`.
    fn closed_within(&mut self, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            let _ = self.stream.set_read_timeout(Some(Duration::from_millis(100)));
            match self.lines.next() {
                Ok(None) => return true,
                Ok(Some(Line::Event(e))) => self.heard.push(e),
                _ => {}
            }
        }
        false
    }
}

/// What Weft does by itself, with no agent, is finished first: here the first
/// commit of a folder, held by a hook of the person's.
#[test]
fn an_update_waits_for_what_weft_is_doing() {
    let m = Machine::new();
    let project = m.home.join("p");
    std::fs::create_dir_all(&project).unwrap();
    let (hooks, go) = (m.home.join("hooks"), m.home.join("go"));
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = format!("#!/bin/sh\nwhile [ ! -e '{}' ]; do sleep 0.05; done\n", go.display());
    std::fs::write(hooks.join("pre-commit"), hook).unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(hooks.join("pre-commit"), mode).unwrap();
    let git =
        format!("[user]\n\tname = t\n\temail = t@t\n[core]\n\thooksPath = {}\n", hooks.display());
    std::fs::write(m.home.join(".gitconfig"), git).unwrap();

    m.serve();
    let mut c = Client::open(&m.socket, &project);
    c.answer(Call::Prepare).unwrap();
    m.install("b");
    let program = m.versions.join("b/weft").to_string_lossy().into_owned();
    c.answer(Call::Update { version: "99.0.0".into(), program }).unwrap();
    assert!(!c.closed_within(Duration::from_millis(1500)), "it is at work: it waits");
    std::fs::write(&go, "").unwrap();
    assert!(c.closed_within(Duration::from_secs(10)), "it did not start again");
    m.wait_live();
    let log = std::process::Command::new("git")
        .args(["log", "--format=%s"])
        .current_dir(&project)
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&log.stdout), "init\n", "it was finished");
    let _ = Client::open(&m.socket, &project).answer(Call::Shutdown);
}

#[test]
fn an_update_waits_for_the_last_agent_and_the_daemon_becomes_the_new_version() {
    let m = Machine::new();
    let project = m.home.join("p");
    std::fs::create_dir_all(&project).unwrap();
    let pid = m.serve();
    let (a, b) = (m.versions.join("a/weft"), m.versions.join("b/weft"));

    let mut c = Client::open(&m.socket, &project);
    let start =
        Call::StartSession { harness: "codex".into(), session: None, folder: None, account: None };
    let pane = c.answer(start);
    assert!(pane.is_ok(), "{pane:?}");

    // `install.sh` put b beside a and pointed `weft` at it. `weft remote`,
    // started after that, is still the daemon's own version.
    m.install("b");
    c.answer(Call::Remote { act: serde_json::json!({"act": "on"}) }).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let remote = loop {
        let found = running(" remote");
        if let Some(r) = found.iter().find(|r| r.contains(m.home.to_str().unwrap())) {
            break r.clone();
        }
        assert!(Instant::now() < deadline, "weft remote never started: {found:?}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(remote.starts_with(a.to_str().unwrap()), "{remote} is not version a's");
    c.answer(Call::Remote { act: serde_json::json!({"act": "off"}) }).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while running(&format!("{} remote", a.display())).iter().any(|_| true) {
        assert!(Instant::now() < deadline, "weft remote did not stop");
        std::thread::sleep(Duration::from_millis(50));
    }

    // A newer window tells it where its Weft is, wherever that was
    // installed; it waits while the agent runs.
    let brew = m.home.join("Applications/Weft.app/Contents/MacOS/weft");
    std::fs::create_dir_all(brew.parent().unwrap()).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_weft"), &brew).unwrap();
    let tell = |c: &mut Client, version: &str, program: &Path| {
        let program = program.to_string_lossy().into_owned();
        c.answer(Call::Update { version: version.into(), program })
    };
    assert_eq!(tell(&mut c, "98.0.0", &brew), Ok(serde_json::json!({"update": "98.0.0"})));
    assert!(c.heard.contains(&Event::Update { version: Some("98.0.0".into()) }), "{:?}", c.heard);
    assert_eq!(tell(&mut c, "99.0.0", &b), Ok(serde_json::json!({"update": "99.0.0"})));
    assert!(c.heard.contains(&Event::Update { version: Some("99.0.0".into()) }), "{:?}", c.heard);
    // Not newer than the one waiting, or nowhere: nothing changes.
    let heard = c.heard.len();
    assert!(tell(&mut c, "98.5.0", &brew).is_ok());
    assert_eq!(c.heard.len(), heard, "an older one is not waited for");
    assert_eq!(tell(&mut c, "100.0.0", Path::new("weft")), Err("no_version".into()));
    assert_eq!(tell(&mut c, "100.0.0", &m.home.join("none/weft")), Err("no_version".into()));
    // One anyone could have written is not started.
    let open = m.home.join("open/weft");
    std::fs::create_dir_all(open.parent().unwrap()).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_weft"), &open).unwrap();
    std::fs::set_permissions(&open, std::os::unix::fs::PermissionsExt::from_mode(0o777)).unwrap();
    assert_eq!(tell(&mut c, "100.0.0", &open), Err("no_version".into()));
    assert!(!c.closed_within(Duration::from_millis(1500)), "an agent runs: it waits");
    assert!(args_of(pid).contains("--serve"));

    // The last agent ends: the same process starts again as b, and the
    // connection with it.
    c.answer(Call::CloseAgent { pane: 0 }).ok();
    assert!(c.closed_within(Duration::from_secs(10)), "it did not start again");
    m.wait_live();
    let mut again = Client::open(&m.socket, &project);
    assert_eq!(args_of(pid), format!("{} --serve", b.display()), "the same process, as b");
    assert_eq!(again.opened["reopened"], serde_json::Value::Null, "an update ends nothing");
    assert_eq!(again.opened["update"], serde_json::Value::Null);

    // Nothing runs a any more: its folder is gone; b's stays.
    assert!(!a.exists(), "the old version was removed");
    assert!(b.exists());
    let _ = again.answer(Call::Shutdown);
}
