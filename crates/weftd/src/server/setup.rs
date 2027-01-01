//! What a project and the machine need to be ready, and Weft's own update.

use weft_core::onboarding::{State, View};

use super::*;
use crate::onboarding::{self, WeftCheck};

/// RingFrame's latest release, or why it is not known.
type Release = Result<serde_json::Value, String>;

/// What this project routes, by act.
pub(super) fn routing_json(routing: &weft_core::routing::Routing) -> serde_json::Value {
    serde_json::json!({
        "acts": routing
            .each()
            .into_iter()
            .map(|(a, h)| (a.to_string(), serde_json::json!(h)))
            .collect::<serde_json::Map<_, _>>(),
        "unknown": routing.unknown,
        "ignored": routing.ignored,
        "leftover": routing.leftover,
        "eval_stages": routing.eval_stages,
    })
}

/// Readiness as a client reads it: one word per harness.
pub(super) fn readiness_json(
    states: &HashMap<String, weft_core::readiness::Readiness>,
) -> serde_json::Value {
    use weft_core::readiness::{Gap, Readiness};
    serde_json::Value::Object(
        states
            .iter()
            .map(|(k, v)| {
                let word = match v {
                    Readiness::Ready => "ready",
                    Readiness::Missing(Gap::Marketplace) => "no_marketplace",
                    Readiness::Missing(Gap::Plugin) => "no_plugin",
                    Readiness::Unknown => "unknown",
                };
                (k.clone(), serde_json::json!(word))
            })
            .collect(),
    )
}

/// The harnesses Weft has a file for beside `config`, or those a test handed over, each at
/// the program the person said it is; and the files that could not be read.
pub(super) fn harness_files_at(
    config: &Path,
    given: Option<&weft_core::harness::Harnesses>,
) -> (weft_core::harness::Harnesses, Vec<String>) {
    let (harnesses, unread) = match given {
        Some(h) => (h.clone(), Vec::new()),
        None => crate::harness::installed(&config.with_file_name("harnesses")),
    };
    let read = crate::routing::read_at(config, &harnesses);
    (harnesses.with_programs(|n| read.program(n).map(str::to_string)), unread)
}

impl Session {
    /// The RINGFRAME view: `look` at RingFrame's configuration and every
    /// harness file, `locate` one's program at `path`, `run` one's setup or
    /// update, or run `all` of Weft's own that is behind: RingFrame's
    /// configuration. Off the run loop: asking a harness costs processes, and
    /// its commands can take a minute. Every change goes to the clients as
    /// `Event::Setup`, and each harness's readiness is told as it is asked.
    /// A client's call is answered once it is all done, so the client knows
    /// while it runs; one Weft asks of itself is answered by no one.
    pub(super) fn setup(
        &mut self,
        to: Viewer,
        (act, harness, account, path): (&str, &str, &str, &str),
        asked: Option<(u64, u64)>,
    ) -> Answer {
        let harnesses = match to {
            Viewer::Project(at) => self.projects[at].known.harnesses.clone(),
            Viewer::Client(_) => self.harness_files(),
        };
        if !matches!(act, "look" | "locate" | "run" | "all") {
            return Answer::No("unknown_act", format!("the RingFrame view has no {act}"));
        }
        // RingFrame is Weft's own row; Weft's has no act.
        if (act == "locate" || act == "run")
            && !(act == "run" && harness == "ringframe")
            && harnesses.find(harness).is_none()
        {
            return Answer::No(
                "unknown_harness",
                format!("Weft has no harness file for {harness}"),
            );
        }
        let account = match account {
            "" => self.accounts.all.meant(harness).unwrap_or_else(|| OWN.into()),
            id => id.to_string(),
        };
        let setting = SettingUp {
            to,
            asked,
            act: act.into(),
            harness: harness.into(),
            account,
            path: path.into(),
            harnesses,
            given: self.harnesses.clone(),
            accounts: self.accounts.clone(),
            config: self.config.clone(),
            waits: self.update.as_ref().map(|u| u.version.clone()),
            out: self.outside.clone(),
            jobs: self.jobs.clone(),
            tx: self.tx.clone(),
            failed: None,
            note: None,
        };
        let changing = Arc::clone(&self.changing);
        std::thread::spawn(move || setting.go(&changing));
        if asked.is_some() { Answer::Later } else { Answer::nothing() }
    }

    pub(super) fn tell_readiness(&mut self, at: usize) {
        let states = readiness_json(&self.projects[at].known.readiness);
        self.clients.broadcast(at, &Out::Readiness { states });
    }

    /// While RingFrame is not set up in a project, ask it again every few
    /// seconds, off the run loop, so each line of the checklist turns as the
    /// person fixes it, and the project is set up as soon as they all hold.
    pub(super) fn recheck(&mut self, at: usize) {
        let p = &mut self.projects[at];
        if p.setup.needs.is_none() || p.setup.asking || p.setup.asked.elapsed() < RECHECK_EVERY {
            return;
        }
        self.ask_set_up(at);
    }

    /// Ask RingFrame, off the run loop, to set a project up, and why an Ask
    /// could not finish there.
    pub(super) fn ask_set_up(&mut self, at: usize) {
        let p = &mut self.projects[at];
        p.setup.asking = true;
        let (tx, root) = (self.tx.clone(), p.root.clone());
        std::thread::spawn(move || {
            let setup = prepare::set_up(&root, None);
            let _ = tx.send(Wake::Workspace { project: at, setup });
        });
    }

    /// The person's pick of a folder: made ready off the run loop when it
    /// has no Git, told on its job, then asked again what it needs. Once
    /// at a time.
    pub(super) fn prepare(&mut self, at: usize) {
        let p = &mut self.projects[at];
        if std::mem::replace(&mut p.setup.preparing, true) {
            return;
        }
        let (tx, root, jobs) = (self.tx.clone(), p.root.clone(), self.jobs.clone());
        std::thread::spawn(move || {
            let setup = prepare::set_up(&root, Some((&jobs, at)));
            let _ = tx.send(Wake::Workspace { project: at, setup });
        });
    }

    /// What RingFrame said when it was asked again: told to the project's
    /// clients when it moved.
    pub(super) fn set_up(&mut self, at: usize, setup: Option<weft_core::workspace::Needs>) {
        let Some(p) = self.projects.get_mut(at) else { return };
        (p.setup.asking, p.setup.asked, p.setup.preparing) =
            (false, std::time::Instant::now(), false);
        if p.setup.needs == setup {
            return;
        }
        p.setup.needs = setup;
        self.clients.broadcast(at, &Out::Workspace { setup });
    }

    /// Open again the projects `projects.json` (or `state.json` when absent) lists, as an
    /// earlier daemon left it: each reopened now, with no agent running in it.
    pub(super) fn reopen(&mut self, mark: bool) {
        let weft_dir = self.config.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
        let proj_file = weft_dir.join("projects.json");
        let paths: Vec<PathBuf> = if proj_file.exists() {
            let text = std::fs::read_to_string(&proj_file).unwrap_or_default();
            weft_core::projects::read(&text)
                .into_iter()
                .map(|o| weft_core::state::normalize_project_path(&o.path))
                .collect()
        } else {
            crate::state::load(&weft_dir).open_projects
        };
        let now = crate::turns::now_millis();
        self.reopening = true;
        for path in paths {
            if path.is_dir() && self.projects.iter().all(|p| p.root != path) {
                let at = self.project_at(path);
                self.projects[at].reopened = mark.then_some(now);
                self.ask_set_up(at);
            }
        }
        self.reopening = false;
        self.write_projects();
    }

    /// `update {version, program}`: a newer Weft is installed at `program`;
    /// start on it once nothing is at work. Every client is told it waits. One
    /// that is not newer than this daemon, or than the one waiting, changes
    /// nothing.
    pub(super) fn update_to(&mut self, version: String, program: String) -> Answer {
        use std::os::unix::fs::MetadataExt as _;
        // The real file, this user's and writable by no one else: what is
        // checked is what starts.
        let path = PathBuf::from(&program);
        let real = path.is_absolute().then(|| path.canonicalize().ok()).flatten();
        // SAFETY: geteuid has no preconditions and cannot fail.
        let own = |m: &std::fs::Metadata| m.uid() == unsafe { libc::geteuid() };
        let safe = real
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .is_some_and(|m| m.is_file() && own(&m) && m.mode() & 0o022 == 0);
        let Some(path) = real.filter(|_| safe) else {
            return Answer::No(
                "no_version",
                format!("Weft {version} is not installed at {program}"),
            );
        };
        let waiting = self.update.as_ref().map_or(env!("CARGO_PKG_VERSION"), |u| &u.version);
        if !weft_core::sync::older(waiting, &version) {
            return Answer::Ok(serde_json::json!({"update": version}));
        }
        self.update = Some(Newer { version: version.clone(), program: path });
        self.clients.broadcast_all(&Out::Update { version: Some(version.clone()) });
        Answer::Ok(serde_json::json!({"update": version}))
    }

    /// Whether what this process does now would be cut off by its end: an
    /// agent, an Eval or a Seal, a folder made ready, a download, speech being
    /// read, or a person signing in.
    fn at_work(&self) -> bool {
        self.projects.iter().any(|p| (!p.closed && p.runs_agents()) || p.setup.preparing)
            || self.jobs.working()
            || self.voice.downloads()
            || self.voice.reads()
            || self.sign_ins.now.is_some()
    }

    /// With an update waiting and nothing at work, become the new version: the same process, so a service that runs it keeps
    /// it; windows and `weft remote` lose their connections and come back.
    pub(super) fn update_when_idle(&mut self) {
        let Some(Newer { program, .. }) = self.update.clone() else { return };
        if self.at_work() {
            return;
        }
        use std::os::unix::process::CommandExt as _;
        crate::process::asks_no_more(true);
        let failed = std::process::Command::new(&program).arg("--serve").env(UPDATED, "1").exec();
        // Only reached when it could not start: stay on this version, and say so.
        eprintln!("weft: could not start {}: {failed}", program.display());
        crate::process::asks_no_more(false);
        self.update = None;
        self.clients.broadcast_all(&Out::Update { version: None });
    }

    /// The harnesses Weft has a file for, each at the program the person
    /// said it is, when not on PATH; and the files that could not be read.
    pub(super) fn harness_files_read(&self) -> (weft_core::harness::Harnesses, Vec<String>) {
        harness_files_at(&self.config, self.harnesses.as_ref())
    }

    pub(super) fn harness_files(&self) -> weft_core::harness::Harnesses {
        self.harness_files_read().0
    }
}

/// One act of Agent apps, off the run loop.
struct SettingUp {
    to: Viewer,
    asked: Option<(u64, u64)>,
    act: String,
    harness: String,
    account: String,
    path: String,
    harnesses: weft_core::harness::Harnesses,
    given: Option<weft_core::harness::Harnesses>,
    accounts: crate::accounts::Kept,
    config: PathBuf,
    /// The version of Weft that waits to run.
    waits: Option<String>,
    out: crate::outside::Shared,
    jobs: jobs::Jobs,
    tx: Sender<Wake>,
    /// The app whose step failed, and how: it stays on its row until the next
    /// look.
    failed: Option<(String, State)>,
    note: Option<String>,
}

impl SettingUp {
    fn show(&self, v: &View) {
        let view = serde_json::to_value(v).unwrap_or_default();
        let _ = self.tx.send(Wake::Setup { to: self.to, view });
    }

    fn looks(&self) -> bool {
        self.act == "look"
    }

    /// Do it, and look again. An act that changes the machine waits for one
    /// already `changing` it; what it does is decided from a look taken once
    /// it is its turn.
    fn go(mut self, changing: &std::sync::Mutex<()>) {
        // Opening the view draws it at once: each harness found reads as
        // being asked, and the release as pending, until they answer.
        if self.looks() {
            self.show(&onboarding::pending(self.out.as_ref(), (&self.harnesses, &self.accounts)));
        }
        let (mut check, weft) = self.releases();
        let _turn = (!self.looks()).then(|| changing.lock().unwrap_or_else(|e| e.into_inner()));
        match self.act.as_str() {
            "locate" => self.locate(),
            "run" | "all" => {
                self.sync(&mut check, &weft);
                self.install(&check, &weft);
            }
            _ => {}
        }
        self.look_again(&check, &weft);
    }

    /// RingFrame's release and Weft's. Opening the view asks for both again, at
    /// once; the other acts read the kept answers.
    fn releases(&self) -> (Release, WeftCheck) {
        let (out, fresh) = (self.out.as_ref(), self.looks());
        std::thread::scope(|scope| {
            let release = scope.spawn(|| out.release(fresh));
            let weft = scope.spawn(|| onboarding::weft_check(out, fresh, self.waits.as_deref()));
            (
                release.join().unwrap_or_else(|_| Err("the check did not finish".into())),
                weft.join().unwrap_or_default(),
            )
        })
    }

    /// The person said where an app's program is.
    fn locate(&mut self) {
        let found = self.out.check_program(&self.path).and_then(|p| {
            onboarding::save(&self.config, &self.harness, "program", p.clone().into()).map(|()| p)
        });
        match found {
            Ok(program) => {
                let harness = self.harness.clone();
                let all = std::mem::take(&mut self.harnesses);
                self.harnesses = all.with_programs(|n| (n == harness).then(|| program.clone()));
                let _ = self.tx.send(Wake::Program { harness, program });
            }
            Err(e) => self.note = Some(e),
        }
    }

    fn view(&self, check: &Release, weft: &WeftCheck) -> View {
        onboarding::look(self.out.as_ref(), (&self.harnesses, &self.accounts), check, weft).view
    }

    /// Bring RingFrame's configuration up to date, where it is behind and that
    /// was asked for. Weft is the person's to update, as they installed it.
    fn sync(&mut self, check: &mut Release, weft: &WeftCheck) {
        let all = self.act == "all" && self.view(check, weft).configuration_behind;
        if !(all || self.act == "run" && self.harness == "ringframe") {
            return;
        }
        let steps = ["step.finding_release", "step.downloading", "step.installing"];
        let steps = steps.map(|s| jobs::step(s, &[], None));
        let job = update_job(&self.jobs, self.asked, ("ringframe", None), &steps);
        let synced = self.out.sync(&|step| {
            use ringframe::api::SyncStep;
            job.now(match step {
                SyncStep::Finding => 0,
                SyncStep::Downloading => 1,
                SyncStep::Installing => 2,
            })
        });
        match &synced {
            // The release's harness files run from now on.
            Ok(()) => {
                self.harnesses = harness_files_at(&self.config, self.given.as_ref()).0;
                let _ = self.tx.send(Wake::HarnessFiles);
            }
            Err(said) => self.note = Some(format!("ringframe sync failed: {said}")),
        }
        job.end(synced);
        *check = self.out.release(true);
    }

    /// Set an app up, or update its plugin, from its own row in Agent apps:
    /// Update all is Weft's versions.
    fn install(&mut self, check: &Release, weft: &WeftCheck) {
        let base = self.view(check, weft);
        if self.act != "run" || base.row(&self.harness).is_none() {
            return;
        }
        let name = self.harness.clone();
        let h = self.harnesses.find(&name).expect("a row is a harness");
        let h = self.accounts.run(h, &self.account);
        let step = jobs::step("step.running", &[("command", "")], Some("steps"));
        let of = h.has_accounts().then_some(self.account.as_str());
        let job = update_job(&self.jobs, self.asked, (&name, of), &[step]);
        let (latest, release) = (base.plugin.as_deref(), base.latest.as_deref());
        let ran = onboarding::run(self.out.as_ref(), &h, latest, release, |state, (i, n)| {
            if let State::Running(line) = &state {
                job.now(0);
                job.arg("command", line.clone());
                job.count(i as u64, Some(n as u64));
            }
            self.show(&onboarding::with(base.clone(), (&name, &self.account), state));
        });
        let Some(state) = ran else { return job.end(Ok(())) };
        job.end(Err(match &state {
            State::Failed { said, .. } => said.clone(),
            _ => String::new(),
        }));
        self.failed = Some((name, state));
    }

    /// Look again, whatever was done: the tick is the harness's answer now,
    /// never a command's exit code.
    fn look_again(mut self, check: &Release, weft: &WeftCheck) {
        let apps = (&self.harnesses, &self.accounts);
        let looked = onboarding::look_as_they_answer(self.out.as_ref(), apps, check, weft, |v| {
            let mut v = v.clone();
            v.note = self.note.clone();
            self.show(&v);
        });
        let mut v = looked.view;
        v.note = self.note.take();
        // A failed step stays on its row, unless the app says it is ready now.
        let stands = |v: &View, name: &str| {
            let r = v.row(name)?;
            let of = r.accounts.iter().flatten().find(|a| a.id == self.account);
            Some(of.map_or(&r.state, |a| &a.state).clone())
        };
        if let Some((name, state)) = self.failed.take()
            && !matches!(stands(&v, &name), Some(State::Ready { .. }))
        {
            v = onboarding::with(v, (&name, &self.account), state);
        }
        for (harness, state) in looked.states {
            let _ = self.tx.send(Wake::Readiness { project: None, harness, state });
        }
        self.show(&v);
        // After the view: an account it finds is told with it.
        let _ = self.tx.send(Wake::Says(looked.says));
        if let Some((client, call_id)) = self.asked {
            let _ = self.tx.send(Wake::Answer { client, call_id, answer: Answer::nothing() });
            let changed = !self.looks();
            let _ = self.tx.send(Wake::Models(models::Did::Looked { changed }));
        }
    }
}
