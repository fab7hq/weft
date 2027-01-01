//! Setting up a harness from Weft: what only the machine can answer. What a
//! row means lives in [`weft_core::onboarding`].

use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use weft_core::accounts::Who;
use weft_core::onboarding::{Account, Row, State, View, checking, row, steps};
use weft_core::readiness::Readiness;
use weft_core::sync::{Mark, Step};

use crate::accounts::Kept;
use crate::harness::{Harness, Harnesses};
use crate::outside::Outside;

/// How long an answer about the latest release is kept. The daemon asks when
/// it starts and again this often (version checking
/// should not be frequent); the view's looks, opening it, a row and Proceed read the
/// kept answer, and only a configuration sync asks again at once.
pub const CHECK_EVERY: Duration = Duration::from_secs(12 * 60 * 60);

static CHECKED: std::sync::Mutex<Option<(Instant, Result<serde_json::Value, String>)>> =
    std::sync::Mutex::new(None);

/// What RingFrame says of its latest configuration release, or why it could
/// not tell, kept for [`CHECK_EVERY`]; `fresh` asks again, as the daemon's own
/// job and a configuration sync do.
pub fn check(fresh: bool) -> Result<serde_json::Value, String> {
    let mut kept = CHECKED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, answer)) = kept.as_ref()
        && !fresh
        && at.elapsed() < CHECK_EVERY
    {
        return answer.clone();
    }
    let answer = ask_check();
    *kept = Some((Instant::now(), answer.clone()));
    answer
}

static WEFT_CHECKED: std::sync::Mutex<Option<(Instant, Option<String>)>> =
    std::sync::Mutex::new(None);

/// The latest Weft release's version, or nothing when GitHub cannot be
/// reached, kept for [`CHECK_EVERY`] like `check`; `fresh` asks again.
pub fn weft_latest(fresh: bool) -> Option<String> {
    let mut kept = WEFT_CHECKED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, answer)) = kept.as_ref()
        && !fresh
        && at.elapsed() < CHECK_EVERY
    {
        return answer.clone();
    }
    let answer = ask_weft_release();
    *kept = Some((Instant::now(), answer.clone()));
    answer
}

fn ask_weft_release() -> Option<String> {
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", "10"])
        .arg(format!("https://api.github.com/repos/{}/releases/latest", weft_core::sync::WEFT_REPO))
        .output()
        .ok()?;
    let release: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let tag = release["tag_name"].as_str()?;
    weft_core::sync::release_version(tag).map(str::to_string)
}

fn ask_check() -> Result<serde_json::Value, String> {
    // RingFrame says why, in its own words: the reason is the person's to read.
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    let mut check =
        ringframe::api::config_check(&crate::fab7::parts(&home)).map_err(|e| match e {
            ringframe::api::Error::Refused { detail, .. } => detail,
            other => other.to_string(),
        })?;
    // Weft's files from another release than the configuration are behind too: Update
    // installs the release whole.
    if crate::fab7::apart(&home) {
        check["behind"] = serde_json::Value::Bool(true);
    }
    Ok(check)
}

/// What the machine says of Weft's own releases: the latest, and whether a
/// Weft at least that new waits for no agent to be running.
#[derive(Clone, Default)]
pub struct WeftCheck {
    pub latest: Option<String>,
    pub waiting: bool,
}

/// Ask for [`WeftCheck`], with the version the daemon was told waits, if
/// any; the latest is the kept answer, as `check`'s is, unless `fresh` asks
/// again.
pub fn weft_check(out: &dyn Outside, fresh: bool, waits: Option<&str>) -> WeftCheck {
    let latest = out.weft_release(fresh);
    let waiting = matches!((&latest, waits), (Some(l), Some(w)) if !weft_core::sync::older(w, l));
    WeftCheck { latest, waiting }
}

/// Who one account of an app says is signed in to it: the app, the account,
/// whether anyone is, and who.
pub type Says = (String, String, Option<bool>, Option<Who>);

/// What a look at the machine came to: the view; each harness's readiness,
/// for the clients; and who is signed in to each account.
#[derive(Default)]
pub struct Looked {
    pub view: View,
    pub states: Vec<(String, Readiness)>,
    pub says: Vec<Says>,
}

/// The view: RingFrame's configuration against the latest release (`check`),
/// and every harness file's row, found or not, current or behind.
pub fn look(
    out: &dyn Outside,
    apps: (&Harnesses, &Kept),
    check: &Result<serde_json::Value, String>,
    weft: &WeftCheck,
) -> Looked {
    look_as_they_answer(out, apps, check, weft, |_| {})
}

/// The view before anything has answered: every harness found on this machine
/// being asked, the others not found, and the latest release still pending.
/// Finding a program is a look at `PATH`, so this costs no process.
pub fn pending(out: &dyn Outside, (harnesses, accounts): (&Harnesses, &Kept)) -> View {
    let rows = harnesses.iter().map(|h| unanswered(out, h, accounts)).collect();
    View { pending_release: true, rows, ..View::default() }
}

/// A harness's row before it answers.
fn unanswered(out: &dyn Outside, h: &Harness, accounts: &Kept) -> Row {
    if !out.on_path(&h.program) {
        return row(h, None, None);
    }
    if !h.has_accounts() {
        return checking(h);
    }
    let all = accounts.each(h).into_iter().map(|(a, _)| Account::new(&a, State::Checking));
    checking(h).over(all.collect())
}

/// [`look`], asking every harness found, in each of its accounts, at once
/// rather than one after another, and handing `shown` the view again as each
/// one answers: a slow harness keeps only its own row waiting.
pub fn look_as_they_answer(
    out: &dyn Outside,
    (harnesses, accounts): (&Harnesses, &Kept),
    check: &Result<serde_json::Value, String>,
    weft: &WeftCheck,
    mut shown: impl FnMut(&View),
) -> Looked {
    let known = check.as_ref().ok();
    let text = |k: &str| known.and_then(|c| c[k].as_str()).map(str::to_string);
    let (latest, plugin) = (text("latest"), text("plugin"));
    let (mut configuration, step) = weft_core::sync::configuration(known);
    if let Err(why) = check {
        configuration = format!("{configuration}: {why}");
    }
    let mut view = View {
        latest,
        configuration,
        configuration_behind: step.is_some(),
        rows: harnesses.iter().map(|h| unanswered(out, h, accounts)).collect(),
        plugin,
        ..View::default()
    };
    let (line, behind) =
        weft_core::sync::weft(env!("CARGO_PKG_VERSION"), weft.latest.as_deref(), weft.waiting);
    (view.weft, view.weft_behind, view.weft_latest) = (line, behind, weft.latest.clone());
    view.weft_waiting = weft.waiting
        && weft
            .latest
            .as_deref()
            .is_some_and(|l| weft_core::sync::older(env!("CARGO_PKG_VERSION"), l));
    let (mut states, mut says) = (HashMap::<usize, Readiness>::new(), Vec::new());
    enum Told {
        Version(Option<String>),
        Account(usize, (Readiness, Option<String>), (Option<bool>, Option<Who>)),
    }
    std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::channel();
        let found = |at: &usize| view.rows[*at].state != State::NotFound;
        for (at, h) in harnesses.iter().enumerate().filter(|(at, _)| found(at)) {
            let told = tx.clone();
            scope.spawn(move || told.send((at, Told::Version(version(out, h)))));
            for (n, (_, h)) in accounts.each(h).into_iter().enumerate() {
                let told = tx.clone();
                scope.spawn(move || {
                    let answer = crate::readiness::look(out, &h);
                    told.send((at, Told::Account(n, answer, out.signed_in(&h))))
                });
            }
        }
        drop(tx);
        for (at, told) in rx {
            let h = &harnesses.0[at];
            let (n, answer, (is, who)) = match told {
                Told::Version(version) => {
                    view.rows[at].version = version;
                    continue;
                }
                Told::Account(n, answer, signed_in) => (n, answer, signed_in),
            };
            // One that is ready makes its app so, whichever answered first.
            let best = states.entry(at).or_insert(answer.0);
            if answer.0.is_ready() {
                *best = answer.0;
            }
            let said = row(h, Some(answer), view.plugin.as_deref()).signed_in(is);
            let before = view.rows[at].clone();
            view.rows[at] = match before.accounts {
                None => Row { version: before.version, ..said },
                Some(mut all) => {
                    let a = &mut all[n];
                    a.state = said.state;
                    if let Some(who) = &who {
                        a.email.clone_from(&who.email);
                    }
                    says.push((h.name.clone(), a.id.clone(), is, who));
                    Row { version: before.version, ..checking(h) }.over(all)
                }
            };
            shown(&view);
        }
    });
    // By the harnesses' order, as the rows are, whatever order they answered in.
    let named = harnesses.iter().enumerate();
    let states = named.filter_map(|(at, h)| Some((h.name.clone(), *states.get(&at)?))).collect();
    Looked { view, states, says }
}

/// The program's own version, as its `--version` says it.
pub fn version(out: &dyn Outside, h: &Harness) -> Option<String> {
    let said = out.run(&h.program, &["--version"], None, crate::outside::ANSWERS_WITHIN).ok()?;
    let text = String::from_utf8_lossy(&said.stdout);
    said.status.success().then(|| weft_core::onboarding::program_version(&text))?
}

/// The program the person pointed at, if it is one that starts: an absolute
/// path (or `~/…`) to an executable file that answers `--version`.
pub fn check_program(path: &str) -> Result<String, String> {
    let path = match path.trim().strip_prefix("~/") {
        Some(rest) => std::env::var_os("HOME")
            .map(|h| Path::new(&h).join(rest).to_string_lossy().to_string())
            .unwrap_or_default(),
        None => path.trim().to_string(),
    };
    if !Path::new(&path).is_absolute() {
        return Err("give the program's whole path, starting with / or ~/".into());
    }
    if !crate::harness::runnable(Path::new(&path)) {
        return Err(format!("{path} is not a program that can run"));
    }
    let mut child = Command::new(&path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{path} would not start: {e}"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => return Ok(path),
            Ok(Some(_)) => return Err(format!("{path} --version did not succeed")),
            Ok(None) if started.elapsed() > crate::outside::ANSWERS_WITHIN => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{path} --version did not answer"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(format!("{path}: {e}")),
        }
    }
}

/// Set one key of `[harnesses.<name>]` in `config.toml`, keeping the rest of
/// the file as the person wrote it.
pub fn save(config: &Path, name: &str, key: &str, value: serde_json::Value) -> Result<(), String> {
    crate::routing::change(config, |text| weft_core::config::set_harness(text, name, key, &value))
}

/// Run this harness's setup commands in order (`release`: fab7's release a pinned
/// marketplace is added at), showing its row at every step, and stop at the first that fails. The row that comes back is the
/// harness's own answer afterwards, or the failed step.
pub fn run(
    out: &dyn Outside,
    h: &Harness,
    latest: Option<&str>,
    release: Option<&str>,
    show: impl FnMut(State, (usize, usize)),
) -> Option<State> {
    let (state, have) = crate::readiness::look(out, h);
    proceed(out, steps(h, state, have.as_deref(), latest, release), show)
}

/// Run these steps in order, showing each as it starts with which it is (from
/// one) of how many, and stop at the first that fails; that one comes back.
pub fn proceed(
    out: &dyn Outside,
    steps: Vec<Step>,
    mut show: impl FnMut(State, (usize, usize)),
) -> Option<State> {
    let mut steps = steps;
    crate::sync::proceed(out, &mut steps, |steps| {
        if let Some(i) = steps.iter().position(|s| s.mark == Mark::Running) {
            show(State::Running(steps[i].line()), (i + 1, steps.len()));
        }
    });
    steps
        .iter()
        .find(|s| s.mark == Mark::Failed)
        .map(|s| State::Failed { step: s.line(), said: s.said.clone() })
}

/// A view with the state of one row set, or that of one of its accounts.
pub fn with(mut view: View, (name, account): (&str, &str), state: State) -> View {
    if let Some(r) = view.rows.iter_mut().find(|r: &&mut Row| r.name == name) {
        match r.accounts.take() {
            None => r.state = state,
            Some(mut all) => {
                all.iter_mut().filter(|a| a.id == account).for_each(|a| a.state = state.clone());
                *r = r.clone().over(all);
            }
        }
    }
    view
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outside::Machine;

    #[test]
    fn a_program_the_person_names_must_be_a_whole_path_that_starts() {
        assert!(check_program("claude").unwrap_err().contains("whole path"));
        assert!(check_program("/definitely/not/here").unwrap_err().contains("not a program"));
        assert_eq!(check_program("/bin/echo").as_deref(), Ok("/bin/echo"));
        assert!(check_program("/usr/bin/false").unwrap_err().contains("did not succeed"));
    }

    /// Two harnesses are asked at once: each says it has `rf` only once it has
    /// seen the other one being asked too, so asked one after another, the
    /// first would give up and read as not set up. Each answer is shown as it
    /// comes, and the view opens before either has answered.
    #[test]
    fn the_harnesses_are_asked_at_once_and_shown_as_they_answer() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("weft-setup-at-once-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut files = Vec::new();
        for (name, other) in [("slowa", "slowb"), ("slowb", "slowa")] {
            let program = dir.join(name);
            let (mine, theirs) =
                (dir.join(format!("{name}.asked")), dir.join(format!("{other}.asked")));
            std::fs::write(
                &program,
                format!(
                    "#!/bin/sh\ntouch {mine}\ni=0\nwhile [ ! -f {theirs} ] && [ $i -lt 100 ]; do sleep 0.05; i=$((i+1)); done\n\
                     if [ -f {theirs} ]; then echo '{{\"installed\":[{{\"name\":\"rf\"}}]}}'; else echo '{{\"installed\":[]}}'; fi\n",
                    mine = mine.display(),
                    theirs = theirs.display()
                ),
            )
            .unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            files.push((
                name.to_string(),
                format!(
                    "title = \"{name}\"\nprogram = \"{}\"\nresume = []\n\n[config]\ndefault = \".x\"\n\n\
                     [plugin]\nlist = [\"list\"]\n\n[plugin.listing]\ninstalled = [\"installed\"]\n\
                     available = []\nname = \"name\"\n\n[headless]\nspeaks = \"stream-json\"\n\
                     command = []\n",
                    program.display()
                ),
            ));
        }
        let (harnesses, unread) = Harnesses::read(files);
        assert!(unread.is_empty(), "{unread:?}");
        let opened = pending(&Machine::default(), (&harnesses, &Kept::default()));
        assert!(opened.pending_release);
        assert!(opened.rows.iter().all(|r| r.state == State::Checking), "{:?}", opened.rows);

        let mut seen = Vec::new();
        let Looked { view, states, .. } = look_as_they_answer(
            &Machine::default(),
            (&harnesses, &Kept::default()),
            &Ok(serde_json::json!({})),
            &WeftCheck::default(),
            |v| {
                seen.push(v.rows.iter().filter(|r| r.state == State::Checking).count());
            },
        );
        assert_eq!(seen, [1, 0], "each answer shown as it came, the other still being asked");
        assert!(!view.pending_release);
        assert!(
            view.rows.iter().all(|r| matches!(r.state, State::Ready { .. })),
            "asked one after another, the first gave up: {:?}",
            view.rows
        );
        assert_eq!(states.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A harness whose program is a script: it lists no `rf` until its
    /// install has run.
    fn stub(dir: &Path) -> Harness {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(dir).unwrap();
        let program = dir.join("stubh");
        let marker = dir.join("installed");
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\ncase \"$1\" in\n  list) if [ -f {m} ]; then echo '{{\"installed\":[{{\"name\":\"rf\"}}]}}'; else echo '{{\"installed\":[]}}'; fi ;;\n  install) touch {m} ;;\n  --version) echo 'stubh 3.2.1 (stub)' ;;\nesac\n",
                m = marker.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        // A harness file, as fab7 ships one, read the way the daemon reads one.
        let file = format!(
            "title = \"Stub\"\nprogram = \"{}\"\nresume = []\n\n[config]\ndefault = \".stub\"\n\n\
             [plugin]\nlist = [\"list\"]\ninstall = [\"install\"]\n\n\
             [plugin.listing]\ninstalled = [\"installed\"]\navailable = []\nname = \"name\"\n\n\
             [headless]\nspeaks = \"stream-json\"\ncommand = []\n",
            program.display()
        );
        let (read, unread) = Harnesses::read(vec![("stub".into(), file)]);
        assert!(unread.is_empty(), "{unread:?}");
        read.find("stub").cloned().expect("the stub harness file reads")
    }

    /// Each harness found says its own version, as its `--version` does.
    #[test]
    fn the_look_says_each_harness_s_own_version() {
        let dir = std::env::temp_dir().join(format!("weft-setup-version-{}", std::process::id()));
        let harnesses = Harnesses(vec![stub(&dir)]);
        let Looked { view, .. } = look(
            &Machine::default(),
            (&harnesses, &Kept::default()),
            &Ok(serde_json::json!({})),
            &WeftCheck::default(),
        );
        assert_eq!(view.rows[0].version.as_deref(), Some("3.2.1"), "{:?}", view.rows);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn setting_a_harness_up_runs_its_commands_and_the_tick_is_its_answer_afterwards() {
        let dir = std::env::temp_dir().join(format!("weft-setup-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let h = stub(&dir);
        let harnesses = Harnesses(vec![h.clone()]);
        let Looked { view: v, .. } = look(
            &Machine::default(),
            (&harnesses, &Kept::default()),
            &Err("offline".into()),
            &WeftCheck::default(),
        );
        assert_eq!(v.rows[0].state, State::NotSetUp);
        let mut seen = Vec::new();
        assert_eq!(
            run(&Machine::default(), &h, None, None, |s, of| seen.push((s, of))),
            None,
            "no step failed"
        );
        assert_eq!(seen, [(State::Running(format!("{} install", h.program)), (1, 1))]);
        let Looked { view: v, states, .. } = look(
            &Machine::default(),
            (&harnesses, &Kept::default()),
            &Err("offline".into()),
            &WeftCheck::default(),
        );
        assert_eq!(v.rows[0].state, State::Ready { version: None });
        assert_eq!(states, [("stub".to_string(), weft_core::readiness::Readiness::Ready)]);
        let mut gone = h;
        gone.program = dir.join("nothing-here").display().to_string();
        let Looked { view: v, .. } = look(
            &Machine::default(),
            (&Harnesses(vec![gone]), &Kept::default()),
            &Err("offline".into()),
            &WeftCheck::default(),
        );
        assert_eq!(v.rows[0].state, State::NotFound);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_choice_is_saved_into_config_toml_and_read_back() {
        let dir = std::env::temp_dir().join(format!("weft-setup-save-{}", std::process::id()));
        let path = dir.join("config.toml");
        let _ = std::fs::remove_dir_all(&dir);
        save(&path, "codex", "program", serde_json::json!("/opt/codex")).unwrap();
        let known = weft_core::harness::fixture::harnesses();
        let c = weft_core::config::read(&std::fs::read_to_string(&path).unwrap(), &known);
        assert_eq!(c.program("codex"), Some("/opt/codex"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Weft's own line: behind, installed and waiting, or the latest.
    #[test]
    fn the_view_says_where_weft_stands() {
        use crate::outside::Fixed;
        let out = Fixed::new().shared();
        let look = |latest: Option<&str>, waiting: bool| {
            let weft = WeftCheck { latest: latest.map(str::to_string), waiting };
            let check = Ok(serde_json::json!({}));
            look(out.as_ref(), (&Harnesses::default(), &Kept::default()), &check, &weft).view
        };
        let now = env!("CARGO_PKG_VERSION");
        let behind = look(Some("99.0.0"), false);
        assert_eq!(behind.weft, format!("{now} → 99.0.0"));
        // Updating Weft is the person's: it marks Updates, and Proceed runs nothing for it.
        assert!(behind.weft_behind && !behind.proceeds());
        assert_eq!(behind.weft_latest.as_deref(), Some("99.0.0"));
        let waiting = look(Some("99.0.0"), true);
        assert_eq!(waiting.weft, "99.0.0 is installed: it starts when no agent is running");
        assert!(!waiting.weft_behind);
        assert_eq!(look(Some(now), false).weft, format!("{now} is the latest"));
        assert_eq!(look(None, false).weft, "could not reach the latest release");
    }

    /// Who is signed in is each app's own answer, beside what is installed: one
    /// ready but signed out cannot be used, and signs in.
    #[test]
    fn an_app_set_up_that_nobody_is_signed_in_to_says_so() {
        let harnesses = weft_core::harness::fixture::harnesses();
        let installed = r#"{"installed": [{"id": "rf@fab7", "enabled": true}], "available": []}"#;
        let out = std::sync::Arc::new(std::sync::Mutex::new(vec!["claude".to_string()]));
        let world = crate::outside::Fixed::new()
            .answers("claude", &["plugin", "list"], 0, installed)
            .with_signed_out(out.clone());
        let state = || {
            let Looked { view, .. } = look(
                &world,
                (&harnesses, &Kept::default()),
                &Ok(serde_json::json!({})),
                &WeftCheck { latest: None, waiting: false },
            );
            view.rows.into_iter().find(|r| r.name == "claude-code").unwrap().state
        };
        assert_eq!(state(), State::SignedOut);
        assert_eq!(state().next(), Some(weft_core::onboarding::Next::SignIn));
        assert_eq!(state().not_ready(), Some("settings.apps.signed_out"));
        out.lock().unwrap().clear();
        assert!(matches!(state(), State::Ready { .. }), "{:?}", state());
    }

    /// Each account of an app is asked for itself, and the app can be used as
    /// soon as one of them can.
    #[test]
    fn each_account_stands_for_itself() {
        use weft_core::accounts::OWN;
        let tmp = tempfile::tempdir().unwrap();
        let mut accounts = Kept::read(&tmp.path().join("config.toml"));
        accounts.change(|a| a.signed_in("claude-code", OWN, None));
        accounts.change(|a| a.joined("claude-code", "x", "Work", Who::default()));
        let harnesses = weft_core::harness::fixture::harnesses();
        let ada = Who { email: Some("ada@home.com".into()), org: None };
        let people = crate::outside::People::default();
        people.lock().unwrap().insert(None, ada.clone());
        let installed = r#"{"installed": [{"id": "rf@fab7", "enabled": true}], "available": []}"#;
        let world = crate::outside::Fixed::new()
            .answers("claude", &["plugin", "list"], 0, installed)
            .with_people(people);
        let check = Ok(serde_json::json!({}));
        let looked =
            |accounts: &Kept| look(&world, (&harnesses, accounts), &check, &WeftCheck::default());
        let Looked { view, says, .. } = looked(&accounts);
        let row = view.row("claude-code").unwrap();
        assert!(matches!(row.state, State::Ready { .. }), "one of them is: {row:?}");
        let all = row.accounts.as_ref().unwrap();
        let stands: Vec<_> =
            all.iter().map(|a| (a.name.as_str(), a.email.as_deref(), a.state.code())).collect();
        let ready = ("Personal", Some("ada@home.com"), "ready".to_string());
        assert_eq!(stands, [ready, ("Work", None, "signed_out".to_string())]);
        assert!(says.contains(&("claude-code".into(), OWN.into(), Some(true), Some(ada))));
        let home = tmp.path().join("accounts/claude-code/x").display().to_string();
        let asked = world.calls().lock().unwrap().clone();
        let listed = |c: &&String| c.ends_with(" --json");
        let listed: Vec<_> = asked.iter().filter(listed).collect();
        assert_eq!(listed.len(), 2, "{asked:?}");
        let theirs = format!("CLAUDE_CONFIG_DIR={home} claude ");
        assert_eq!(listed.iter().filter(|c| c.starts_with(&theirs)).count(), 1, "{asked:?}");

        // Its commands run as the account that is set up.
        let work = accounts.run(harnesses.find("claude-code").unwrap(), "x");
        run(&world, &work, Some("99.0.0"), None, |_, _| {});
        let asked = world.calls().lock().unwrap().split_off(asked.len());
        assert!(!asked.is_empty() && asked.iter().all(|c| c.starts_with(&theirs)), "{asked:?}");

        // With none left, the app is not ready, and says what is missing.
        accounts.change(|a| (a.remove("claude-code", OWN), a.remove("claude-code", "x")));
        let view = looked(&accounts).view;
        assert_eq!(view.row("claude-code").unwrap().state, State::NoAccount);
        assert_eq!(view.not_ready("claude-code"), Some("settings.apps.no_account"));
    }
}
