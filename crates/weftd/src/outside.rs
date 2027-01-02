//! Everything the daemon asks of the machine it runs on: the programs it runs
//! (a harness's plugin listing, a setup step), whether a
//! harness's program is here, what the latest release is, and whether a
//! program the person pointed at starts.
//!
//! One seam, so that Weft's own behaviour can be tested without the machine's:
//! the daemon is given an `Outside`, which is [`Machine`] when Weft runs and a
//! [`Fixed`] world in a test, where each test says which programs exist and
//! what they answer. What a real harness does is not a unit test's question.

use std::collections::BTreeMap;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output};
use std::sync::Arc;
use std::time::{Duration, Instant};

use weft_core::accounts::Who;

use crate::harness::runnable;

/// How long a program has to answer a question (its `--version`, its
/// plugins) before it counts as not answering. Generous: a harness's first
/// plugin listing in a new home can take about 40 s, and one stopped early
/// starts cold again on the next ask.
pub const ANSWERS_WITHIN: Duration = Duration::from_secs(120);

/// How long a setup step (a plugin's install, a download with its
/// retries) may take.
pub const SETS_UP_WITHIN: Duration = Duration::from_secs(30 * 60);

pub trait Outside: Send + Sync {
    /// Run a program to its end, or stop it at `within`, and hand back what
    /// it said.
    fn run(
        &self,
        program: &str,
        args: &[&str],
        cwd: Option<&Path>,
        within: Duration,
    ) -> std::io::Result<Output> {
        self.run_as(None, program, args, cwd, within)
    }
    /// The same with one variable set: the account an app runs as.
    fn run_as(
        &self,
        account: Option<(&str, &str)>,
        program: &str,
        args: &[&str],
        cwd: Option<&Path>,
        within: Duration,
    ) -> std::io::Result<Output>;
    /// Run a program with `input` on its stdin, to its end.
    fn run_input(&self, program: &str, args: &[&str], input: &[u8]) -> std::io::Result<Output>;
    /// Whether the person is signed in to it, by its own answer, and who that
    /// is; none of each when it does not say.
    fn signed_in(&self, h: &crate::harness::Harness) -> (Option<bool>, Option<Who>);
    /// Sign out of the account it runs as; whether it did.
    fn sign_out(&self, h: &crate::harness::Harness) -> bool;
    /// The models `h` offers, asked of it in `folder` with no session opened,
    /// its processes kept under `kept`; none when it does not say.
    fn offers(
        &self,
        h: &crate::harness::Harness,
        folder: &Path,
        kept: &Path,
    ) -> Option<weft_core::models::Offers>;
    /// What is left of the person's plan, asked of `h` in `folder` with no
    /// session and no model; none when it could not tell.
    fn limits(
        &self,
        h: &crate::harness::Harness,
        folder: &Path,
    ) -> Option<Vec<weft_core::limits::Limit>>;
    /// Whether a harness's program is on this machine: on `PATH`, or where
    /// the person said it is (an absolute path).
    fn on_path(&self, program: &str) -> bool;
    /// What RingFrame says of its latest configuration release, or why it
    /// could not tell; `fresh` asks again rather than reading a kept answer.
    fn release(&self, fresh: bool) -> Result<serde_json::Value, String>;
    /// Install RingFrame's latest configuration, or say why it was not,
    /// telling `told` each step as it starts.
    fn sync(&self, told: &dyn Fn(ringframe::api::SyncStep)) -> Result<(), String>;
    /// The latest Weft release, by version, or nothing when it cannot be
    /// reached; kept like `release`.
    fn weft_release(&self, fresh: bool) -> Option<String>;
    /// The program the person pointed at, if it is one that starts.
    fn check_program(&self, path: &str) -> Result<String, String>;
    /// The text of the newest file at `pattern`, where a `*` folder stands
    /// for any one folder: a harness's installed `plugin.json`.
    fn newest(&self, pattern: &Path) -> Option<String>;
    /// Download `url` to `to`, telling how much came, until `stop` is set.
    fn fetch(
        &self,
        url: &str,
        to: &Path,
        told: &dyn Fn(u64),
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String>;
    /// Where the languages of Voice come from, and which there are.
    fn voices(&self) -> crate::voice::packs::Source {
        Default::default()
    }
    /// What reads speech, with the languages in `dir`.
    fn reads(&self, dir: &Path) -> Arc<dyn crate::voice::Reads> {
        Arc::new(crate::voice::local::Local::new(dir.into(), self.voices()))
    }
    /// Run `weft remote` until it ends (remote.md D10).
    fn remote(&self) -> std::io::Result<ExitStatus>;
    /// Weft's own service on this machine, "Start at login",
    /// where Weft has one.
    fn service(&self) -> Option<crate::service::Service>;
}

pub type Shared = Arc<dyn Outside>;

/// The machine Weft runs on.
#[derive(Default)]
pub struct Machine {
    reads: Option<Arc<dyn crate::voice::Reads>>,
    /// This program is a test: it starts itself as nothing else.
    test: bool,
}

pub fn machine() -> Shared {
    let _ = started_as();
    Arc::new(Machine::default())
}

/// This machine for a test, with speech read by `reads`: a test has no
/// language. It never starts `weft remote` or `weft hear`: this program is the
/// test itself, which would run its tests again, each starting more.
pub fn machine_in_a_test(reads: Option<Arc<dyn crate::voice::Reads>>) -> Shared {
    let _ = started_as();
    Arc::new(Machine { reads, test: true })
}

/// This program's real path, links followed, as it was the first time this
/// was asked: when the daemon started.
pub fn started_as() -> std::io::Result<std::path::PathBuf> {
    static AT: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    AT.get_or_init(|| std::env::current_exe().and_then(|e| e.canonicalize()).ok())
        .clone()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "this program's path"))
}

/// What `command` printed, fed `input`, once it ends; an error when it does not
/// within the time given, and then it ends with all it started. Its output is
/// read as it comes, so a full pipe never holds it up.
pub fn finished(command: &mut Command, input: &[u8], within: Duration) -> std::io::Result<Output> {
    use std::io::{Read, Write as _};
    use std::os::unix::process::CommandExt as _;
    use std::process::Stdio;
    fn drain(mut from: impl Read + Send + 'static) -> std::sync::mpsc::Receiver<Vec<u8>> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut said = Vec::new();
            let _ = from.read_to_end(&mut said);
            let _ = tx.send(said);
        });
        rx
    }
    command.stdin(if input.is_empty() { Stdio::null() } else { Stdio::piped() });
    // Its own group, so stopping it stops whatever it started too.
    command.stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    let mut child = command.spawn()?;
    let _waited = crate::process::waits_for(child.id());
    let stdout = drain(child.stdout.take().expect("piped"));
    let stderr = drain(child.stderr.take().expect("piped"));
    if let Some(mut stdin) = child.stdin.take() {
        let input = input.to_vec();
        std::thread::spawn(move || stdin.write_all(&input));
    }
    let until = Instant::now() + within;
    let late = |child: &mut std::process::Child| {
        crate::process::end_group(child.id());
        let _ = child.wait();
        let program = command.get_program().to_string_lossy();
        let why = format!("{program} did not finish within {} s", within.as_secs());
        std::io::Error::new(std::io::ErrorKind::TimedOut, why)
    };
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= until {
            return Err(late(&mut child));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    // What it left running may hold its output open.
    let left = || until.saturating_duration_since(Instant::now()).max(Duration::from_secs(1));
    match (stdout.recv_timeout(left()), stderr.recv_timeout(left())) {
        (Ok(stdout), Ok(stderr)) => Ok(Output { status, stdout, stderr }),
        _ => Err(late(&mut child)),
    }
}

impl Outside for Machine {
    fn run_as(
        &self,
        account: Option<(&str, &str)>,
        program: &str,
        args: &[&str],
        cwd: Option<&Path>,
        within: Duration,
    ) -> std::io::Result<Output> {
        let mut command = Command::new(program);
        command.args(args).envs(account);
        if let Some(dir) = cwd {
            command.current_dir(dir);
        }
        finished(&mut command, b"", within)
    }

    fn run_input(&self, program: &str, args: &[&str], input: &[u8]) -> std::io::Result<Output> {
        use std::io::Write as _;
        use std::process::Stdio;
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stdin = child.stdin.take().expect("piped");
        let written = stdin.write_all(input);
        drop(stdin);
        let out = child.wait_with_output()?;
        written.map(|_| out)
    }

    fn signed_in(&self, h: &crate::harness::Harness) -> (Option<bool>, Option<Who>) {
        crate::agent::signed_in(h)
    }

    fn sign_out(&self, h: &crate::harness::Harness) -> bool {
        crate::agent::sign_out(h)
    }

    fn offers(
        &self,
        h: &crate::harness::Harness,
        folder: &Path,
        kept: &Path,
    ) -> Option<weft_core::models::Offers> {
        crate::agent::offers(h, folder, &format!("models-{}-{}", h.name, std::process::id()), kept)
    }

    fn limits(
        &self,
        h: &crate::harness::Harness,
        folder: &Path,
    ) -> Option<Vec<weft_core::limits::Limit>> {
        crate::agent::limits(h, folder)
    }

    fn on_path(&self, program: &str) -> bool {
        if program.contains('/') {
            return runnable(Path::new(program));
        }
        std::env::var_os("PATH").is_some_and(|paths| {
            std::env::split_paths(&paths).any(|dir| dir.join(program).is_file())
        })
    }

    fn release(&self, fresh: bool) -> Result<serde_json::Value, String> {
        crate::onboarding::check(fresh)
    }

    fn sync(&self, told: &dyn Fn(ringframe::api::SyncStep)) -> Result<(), String> {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        crate::fab7::sync(&home, told).map(|_| ()).map_err(|e| e.to_string())
    }

    fn weft_release(&self, fresh: bool) -> Option<String> {
        crate::onboarding::weft_latest(fresh)
    }

    fn check_program(&self, path: &str) -> Result<String, String> {
        crate::onboarding::check_program(path)
    }

    fn newest(&self, pattern: &Path) -> Option<String> {
        let mut found = vec![std::path::PathBuf::new()];
        for part in pattern.components() {
            let part = part.as_os_str();
            found = if part == "*" {
                found
                    .iter()
                    .filter_map(|dir| std::fs::read_dir(dir).ok())
                    .flatten()
                    .flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                    .map(|e| e.path())
                    .collect()
            } else {
                found.into_iter().map(|dir| dir.join(part)).collect()
            };
        }
        let modified =
            |p: &std::path::PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let newest = found.into_iter().filter(|p| p.is_file()).max_by_key(modified)?;
        std::fs::read_to_string(newest).ok()
    }

    fn fetch(
        &self,
        url: &str,
        to: &Path,
        told: &dyn Fn(u64),
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        use std::os::unix::process::CommandExt as _;
        use std::process::Stdio;
        let mut child = Command::new("curl")
            .args(["-fsSL", "--proto", "=https", "--connect-timeout", "20"])
            // Given up on after a minute with nothing.
            .args(["--speed-limit", "1", "--speed-time", "60", "-o"])
            .arg(to)
            .arg("--")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(|e| e.to_string())?;
        let _waited = crate::process::waits_for(child.id());
        loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                return status.success().then_some(()).ok_or(format!("curl ended with {status}"));
            }
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                crate::process::end_group(child.id());
                let _ = child.wait();
                return Err("stopped".into());
            }
            told(std::fs::metadata(to).map_or(0, |m| m.len()));
            std::thread::sleep(Duration::from_millis(400));
        }
    }

    /// Apart, by this same program, as [`Machine::remote`] says of it.
    fn reads(&self, dir: &Path) -> Arc<dyn crate::voice::Reads> {
        match (&self.reads, started_as()) {
            (Some(reads), _) => reads.clone(),
            (None, Ok(program)) if !self.test => {
                Arc::new(crate::voice::apart::Apart::new(program, dir.into()))
            }
            _ => Arc::new(crate::voice::local::Local::new(dir.into(), self.voices())),
        }
    }

    /// This same program, as `weft remote`: the daemon is `weft --serve`.
    /// Its own version's file, as it was when the daemon started, so a
    /// `weft` pointed at a newer version since is not it.
    fn remote(&self) -> std::io::Result<ExitStatus> {
        if self.test {
            return Err(std::io::ErrorKind::Unsupported.into());
        }
        Command::new(started_as()?)
            .arg("remote")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .status()
    }

    fn service(&self) -> Option<crate::service::Service> {
        crate::service::Service::here()
    }
}

/// Who is signed in to each account of a described world.
pub type People = Arc<std::sync::Mutex<std::collections::HashMap<Option<PathBuf>, Who>>>;

/// What each harness says is left of the plan, by its name.
pub type LimitsOf = std::collections::BTreeMap<String, Vec<weft_core::limits::Limit>>;

/// A world a test describes: the programs in it and what each answers.
/// Nothing else exists, so nothing from the machine running the test reaches
/// the daemon.
#[derive(Clone)]
pub struct Fixed {
    programs: BTreeMap<String, Vec<(Vec<String>, i32, String)>>,
    release: Result<serde_json::Value, String>,
    /// What syncing RingFrame's configuration says.
    sync: Result<(), String>,
    /// The latest Weft release.
    weft: Option<String>,
    files: Vec<(std::path::PathBuf, String)>,
    /// When `weft remote` was started. Each run ends at once, failing.
    remote_runs: Arc<std::sync::Mutex<Vec<std::time::Instant>>>,
    /// Its service, when it has one: a scratch home's.
    service: Option<crate::service::Service>,
    /// What a sync that succeeds installs: each file and its text.
    installs: Vec<(std::path::PathBuf, String)>,
    /// Calls that change what a program answers after them (`becomes`).
    changes: Vec<Change>,
    /// The programs nobody is signed in to, when this world says it.
    signed_out: Option<Arc<std::sync::Mutex<Vec<String>>>>,
    /// Who is signed in to each account, by its folder, when this world says
    /// it: none is an app's own.
    people: Option<People>,
    /// What the harnesses that say it offer to run on.
    offers: Arc<std::sync::Mutex<weft_core::models::Models>>,
    limits: Arc<std::sync::Mutex<LimitsOf>>,
    silent: Vec<String>,
    /// The folder downloads come from, and the languages there.
    voices: crate::voice::packs::Source,
    /// Held while a download waits half way.
    slow: Option<Arc<std::sync::Mutex<()>>>,
    reads: Option<Arc<dyn crate::voice::Reads>>,
    /// Every call made in this world, as `program word word…`.
    calls: Arc<std::sync::Mutex<Vec<String>>>,
}

/// Once a call of `program` holding `after` has run, which takes `taking`,
/// a call holding `asked` answers `stdout`.
#[derive(Clone)]
struct Change {
    program: String,
    after: Vec<String>,
    taking: Duration,
    asked: Vec<String>,
    stdout: String,
    done: Arc<std::sync::atomic::AtomicBool>,
}

impl Default for Fixed {
    fn default() -> Self {
        Fixed {
            programs: BTreeMap::new(),
            release: Err("no release check in this world".into()),
            sync: Err("no sync in this world".into()),
            weft: None,
            files: Vec::new(),
            remote_runs: Arc::default(),
            service: None,
            installs: Vec::new(),
            changes: Vec::new(),
            signed_out: None,
            people: None,
            offers: Arc::default(),
            limits: Arc::default(),
            silent: Vec::new(),
            voices: crate::voice::packs::Source { first: None, ..Default::default() },
            slow: None,
            reads: None,
            calls: Arc::default(),
        }
    }
}

impl Fixed {
    /// A world with no programs at all: no harness, no RingFrame.
    pub fn new() -> Self {
        Self::default()
    }

    /// `program` exists, and answers a call whose arguments hold `words`, in
    /// order, with `status` and `stdout`. A call it has no answer for fails.
    /// The first matching answer wins, so the more specific goes first.
    pub fn answers(mut self, program: &str, words: &[&str], status: i32, stdout: &str) -> Self {
        self.programs.entry(program.to_string()).or_default().push((
            words.iter().map(|w| w.to_string()).collect(),
            status,
            stdout.to_string(),
        ));
        self
    }

    /// Once a call of `program` holding `after` has run, taking `taking`, one
    /// holding `asked` answers `stdout` with success: an install, and what the
    /// program says it has from then on.
    pub fn becomes(
        mut self,
        program: &str,
        (after, taking): (&[&str], Duration),
        asked: &[&str],
        stdout: &str,
    ) -> Self {
        let words = |w: &[&str]| w.iter().map(|w| w.to_string()).collect();
        self.programs.entry(program.to_string()).or_default();
        self.changes.push(Change {
            program: program.into(),
            after: words(after),
            taking,
            asked: words(asked),
            stdout: stdout.into(),
            done: Arc::default(),
        });
        self
    }

    /// Every call made in this world, in order, as `program word word…`.
    pub fn calls(&self) -> Arc<std::sync::Mutex<Vec<String>>> {
        Arc::clone(&self.calls)
    }

    /// `program` exists and every call to it fails: installed, and nothing more.
    pub fn exists(mut self, program: &str) -> Self {
        self.programs.entry(program.to_string()).or_default();
        self
    }

    /// A harness that is asked what it offers and does not answer in time.
    pub fn silent(mut self, harness: &str) -> Self {
        self.silent.push(harness.into());
        self
    }

    /// What each harness offers to run on, by its name, as it stands when asked.
    pub fn with_offers(mut self, offers: Arc<std::sync::Mutex<weft_core::models::Models>>) -> Self {
        self.offers = offers;
        self
    }

    /// What each harness says is left of the plan, by its name, as it stands
    /// when asked.
    pub fn with_limits(mut self, limits: Arc<std::sync::Mutex<LimitsOf>>) -> Self {
        self.limits = limits;
        self
    }

    /// Nobody is signed in to these, until they are taken out of `out`.
    pub fn with_signed_out(mut self, out: Arc<std::sync::Mutex<Vec<String>>>) -> Self {
        self.signed_out = Some(out);
        self
    }

    pub fn with_release(mut self, release: Result<serde_json::Value, String>) -> Self {
        self.release = release;
        self
    }

    pub fn with_sync(mut self, sync: Result<(), String>) -> Self {
        self.sync = sync;
        self
    }

    /// A sync that succeeds writes `text` to `path`, as a release installs its files.
    pub fn sync_installs(mut self, path: &Path, text: &str) -> Self {
        self.installs.push((path.to_path_buf(), text.to_string()));
        self
    }

    /// Languages from a folder, each download waiting half way while `slow`
    /// is held; and what reads speech.
    pub fn with_voice(
        mut self,
        voices: crate::voice::packs::Source,
        slow: Arc<std::sync::Mutex<()>>,
        reads: Arc<dyn crate::voice::Reads>,
    ) -> Self {
        (self.voices, self.slow, self.reads) = (voices, Some(slow), Some(reads));
        self
    }

    /// A file at `path`, under whatever home asks for it, holding `text`.
    /// The last one given that a pattern matches is its newest.
    pub fn file(mut self, path: &str, text: &str) -> Self {
        self.files.push((path.into(), text.to_string()));
        self
    }

    /// When `weft remote` was started in this world, as it runs.
    pub fn remote_runs(&self) -> Arc<std::sync::Mutex<Vec<std::time::Instant>>> {
        Arc::clone(&self.remote_runs)
    }

    /// Who is signed in to each account here, from now on.
    pub fn with_people(mut self, people: People) -> Self {
        self.people = Some(people);
        self
    }

    /// This world's "Start at login" service.
    pub fn with_service(mut self, service: crate::service::Service) -> Self {
        self.service = Some(service);
        self
    }

    pub fn shared(self) -> Shared {
        Arc::new(self)
    }
}

/// Whether `words` appear in `args`, in order.
fn holds(args: &[&str], words: &[String]) -> bool {
    let mut at = args.iter();
    words.iter().all(|w| at.any(|a| a == w))
}

impl Outside for Fixed {
    fn run_as(
        &self,
        account: Option<(&str, &str)>,
        program: &str,
        args: &[&str],
        _cwd: Option<&Path>,
        _within: Duration,
    ) -> std::io::Result<Output> {
        let Some(answers) = self.programs.get(program) else {
            return Err(std::io::Error::new(std::io::ErrorKind::NotFound, program.to_string()));
        };
        if let Ok(mut calls) = self.calls.lock() {
            let set = account.map(|(name, value)| format!("{name}={value}"));
            let said = set.as_deref().into_iter().chain([program]).chain(args.iter().copied());
            calls.push(said.collect::<Vec<_>>().join(" "));
        }
        let ok = |stdout: String| Output {
            status: ExitStatus::from_raw(0),
            stdout: stdout.into_bytes(),
            stderr: Vec::new(),
        };
        use std::sync::atomic::Ordering;
        for c in self.changes.iter().filter(|c| c.program == program) {
            if holds(args, &c.after) {
                std::thread::sleep(c.taking);
                c.done.store(true, Ordering::SeqCst);
                return Ok(ok(String::new()));
            }
            if c.done.load(Ordering::SeqCst) && holds(args, &c.asked) {
                return Ok(ok(c.stdout.clone()));
            }
        }
        let (status, stdout) = answers
            .iter()
            .find(|(words, _, _)| holds(args, words))
            .map_or((1, String::new()), |(_, s, o)| (*s, o.clone()));
        Ok(Output {
            status: ExitStatus::from_raw(status << 8),
            stdout: stdout.into_bytes(),
            stderr: Vec::new(),
        })
    }

    fn run_input(&self, program: &str, args: &[&str], _input: &[u8]) -> std::io::Result<Output> {
        self.run(program, args, None, ANSWERS_WITHIN)
    }

    fn signed_in(&self, h: &crate::harness::Harness) -> (Option<bool>, Option<Who>) {
        if let Some(people) = &self.people {
            let who = people.lock().expect("people").get(&h.home).cloned();
            return (Some(who.is_some()), who);
        }
        let out = self.signed_out.as_ref().map(|out| out.lock().expect("signed out"));
        (out.map(|out| !out.contains(&h.program)), None)
    }

    fn sign_out(&self, h: &crate::harness::Harness) -> bool {
        let people = self.people.as_ref();
        people.is_some_and(|p| p.lock().expect("people").remove(&h.home).is_some())
    }

    fn offers(
        &self,
        h: &crate::harness::Harness,
        _folder: &Path,
        _kept: &Path,
    ) -> Option<weft_core::models::Offers> {
        if self.silent.contains(&h.name) {
            std::thread::sleep(Duration::from_secs(60));
        }
        self.offers.lock().expect("offers").get(&h.name).cloned()
    }

    fn limits(
        &self,
        h: &crate::harness::Harness,
        _folder: &Path,
    ) -> Option<Vec<weft_core::limits::Limit>> {
        self.limits.lock().expect("limits").get(&h.name).cloned()
    }

    fn on_path(&self, program: &str) -> bool {
        self.programs.contains_key(program)
    }

    fn release(&self, _fresh: bool) -> Result<serde_json::Value, String> {
        self.release.clone()
    }

    fn sync(&self, told: &dyn Fn(ringframe::api::SyncStep)) -> Result<(), String> {
        use ringframe::api::SyncStep;
        // This world's release is found at once; its download is what fails.
        told(SyncStep::Finding);
        told(SyncStep::Downloading);
        if self.sync.is_ok() {
            told(SyncStep::Installing);
            for (path, text) in &self.installs {
                std::fs::write(path, text).map_err(|e| e.to_string())?;
            }
        }
        self.sync.clone()
    }

    fn weft_release(&self, _fresh: bool) -> Option<String> {
        self.weft.clone()
    }

    fn check_program(&self, path: &str) -> Result<String, String> {
        if self.programs.contains_key(path) {
            Ok(path.to_string())
        } else {
            Err(format!("{path} is not a program that can run"))
        }
    }

    fn newest(&self, pattern: &Path) -> Option<String> {
        let asked: Vec<_> = pattern.components().map(|c| c.as_os_str().to_owned()).collect();
        self.files.iter().rev().find_map(|(path, text)| {
            let have: Vec<_> = path.components().map(|c| c.as_os_str().to_owned()).collect();
            let tail = asked.get(asked.len().checked_sub(have.len())?..)?;
            tail.iter().zip(&have).all(|(a, h)| a == "*" || a == h).then(|| text.clone())
        })
    }

    fn fetch(
        &self,
        url: &str,
        to: &Path,
        told: &dyn Fn(u64),
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        let all = std::fs::read(url).map_err(|e| e.to_string())?;
        told(all.len() as u64 / 2);
        if let Some(slow) = &self.slow {
            while slow.try_lock().is_err() && !stop.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("stopped".into());
        }
        std::fs::write(to, all).map_err(|e| e.to_string())
    }

    fn voices(&self) -> crate::voice::packs::Source {
        self.voices.clone()
    }

    fn reads(&self, dir: &Path) -> Arc<dyn crate::voice::Reads> {
        let here = || Arc::new(crate::voice::local::Local::new(dir.into(), self.voices()));
        self.reads.clone().unwrap_or_else(|| here())
    }

    fn remote(&self) -> std::io::Result<ExitStatus> {
        self.remote_runs.lock().expect("runs").push(std::time::Instant::now());
        Ok(ExitStatus::from_raw(1 << 8))
    }

    fn service(&self) -> Option<crate::service::Service> {
        self.service.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_has_its_time_and_no_more_however_much_it_prints() {
        let sh = |script: &str, within| {
            finished(Command::new("/bin/sh").args(["-c", script]), b"in", within)
        };
        let much = sh("cat; yes | head -c 300000", Duration::from_secs(20)).unwrap();
        assert_eq!((much.stdout.len(), much.status.success()), (300_002, true));
        // One that hangs, and one that leaves another holding its output.
        for script in ["sleep 60", "sleep 60 & exit 0"] {
            let from = Instant::now();
            let late = sh(script, Duration::from_millis(300)).unwrap_err();
            assert_eq!(late.kind(), std::io::ErrorKind::TimedOut, "{script}");
            assert!(from.elapsed() < Duration::from_secs(20), "{script}");
        }
    }

    #[test]
    fn a_fixed_world_has_only_the_programs_it_names() {
        let w = Fixed::new()
            .answers("ringframe", &["ledger", "verify"], 0, "{\"clean\":true}")
            .exists("codex");
        assert!(w.on_path("codex") && w.on_path("ringframe") && !w.on_path("claude"));
        let said = w.run(
            "ringframe",
            &["--workspace", "/p", "ledger", "verify", "--json"],
            None,
            ANSWERS_WITHIN,
        );
        let said = said.unwrap();
        assert!(said.status.success());
        assert_eq!(said.stdout, b"{\"clean\":true}");
        assert!(
            !w.run("ringframe", &["ask", "list"], None, ANSWERS_WITHIN).unwrap().status.success()
        );
        assert!(w.run("claude", &["--version"], None, ANSWERS_WITHIN).is_err(), "no such program");
        assert!(
            !w.run("codex", &["plugin", "list"], None, ANSWERS_WITHIN).unwrap().status.success()
        );
    }

    /// A program that never ends, or leaves a child holding its output, is
    /// stopped at its limit rather than waited on.
    #[test]
    fn a_program_that_never_ends_is_stopped_at_its_limit() {
        let started = std::time::Instant::now();
        let limit = std::time::Duration::from_millis(300);
        let said = Machine::default().run("/bin/sh", &["-c", "sleep 30"], None, limit);
        assert_eq!(said.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
        let within = std::time::Duration::from_secs(5);
        let said = Machine::default().run(
            "/bin/sh",
            &["-c", "echo hi; echo no >&2; exit 3"],
            None,
            within,
        );
        let said = said.unwrap();
        assert_eq!(
            (said.status.code(), &said.stdout[..], &said.stderr[..]),
            (Some(3), &b"hi\n"[..], &b"no\n"[..])
        );
    }

    /// On the machine, a `*` folder is any one folder, and the most recently
    /// written match is the one read.
    #[test]
    fn the_newest_file_a_pattern_matches_is_read() {
        let root = std::env::temp_dir().join(format!("weft-newest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (dir, text) in [("aaa", "old"), ("bbb", "new")] {
            let at = root.join("rf").join(dir);
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join("plugin.json"), text).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::fs::write(root.join("rf/stray.json"), "not a folder").unwrap();
        assert_eq!(
            Machine::default().newest(&root.join("rf/*/plugin.json")).as_deref(),
            Some("new")
        );
        assert_eq!(
            Machine::default().newest(&root.join("rf/aaa/plugin.json")).as_deref(),
            Some("old")
        );
        assert_eq!(Machine::default().newest(&root.join("rf/*/missing.json")), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
