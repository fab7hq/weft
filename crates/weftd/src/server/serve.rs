//! The daemon's start and its loop: one thread owns everything, and hears of
//! what happens by a message.

use super::*;

/// What can be started here: each harness set up for RingFrame, fresh. A
/// session is resumed by its id, from its own Details, never
/// offered here as "the latest". A harness whose plugin is not in it is
/// offered by SET UP, not here: an agent started in it would record nothing.
pub(super) fn starts(
    out_there: &dyn crate::outside::Outside,
    harnesses: &weft_core::harness::Harnesses,
    readiness: &HashMap<String, weft_core::readiness::Readiness>,
) -> serde_json::Value {
    let mut out = Vec::new();
    let ready =
        |h: &&weft_core::harness::Harness| readiness.get(&h.name).is_some_and(|r| r.is_ready());
    for h in harnesses.iter().filter(|h| out_there.on_path(&h.program)).filter(ready) {
        out.push(serde_json::json!({
            "harness": h.name,
            "label": h.name,
            "session": serde_json::Value::Null,
        }));
    }
    serde_json::Value::Array(out)
}

/// A folder only this user can reach: made 0700, and refused when another
/// user owns it.
pub(super) fn private_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    // SAFETY: geteuid has no preconditions and cannot fail.
    if std::fs::metadata(dir)?.uid() != unsafe { libc::geteuid() } {
        anyhow::bail!("{} belongs to another user", dir.display());
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

impl Session {
    /// Serve until told to shut down. The socket is removed on the way out.
    /// Serve on `socket`, reading Weft's configuration from `config`. `weft
    /// --serve` passes `~/.fab7/weft/config.toml`; a test passes a path of its
    /// own, so nothing it does depends on the person's file.
    pub fn serve(socket: &Path, config: &Path) -> Result<()> {
        Self::serve_with(socket, config, None)
    }

    /// Serve, preparing the home (`prepare`) once the socket is this
    /// daemon's and before anything is read from it. Whoever started the
    /// daemon sees it listening at once, however long preparing takes (a
    /// fab7 release from the network); a client's first call waits for it.
    pub fn serve_preparing(socket: &Path, config: &Path, prepare: impl FnOnce()) -> Result<()> {
        Self::serve_on(socket, config, None, crate::outside::machine(), false, prepare)
    }

    /// Serve with these harnesses rather than the harness files beside
    /// `config`. For tests; `weft --serve` reads the files.
    pub fn serve_with(
        socket: &Path,
        config: &Path,
        harnesses: Option<weft_core::harness::Harnesses>,
    ) -> Result<()> {
        let assume_ready = harnesses.is_some();
        Self::serve_on(socket, config, harnesses, crate::outside::machine(), assume_ready, || {})
    }

    /// Serve in this world rather than the machine's: a UI test says which
    /// programs exist and what they answer, and nothing else is reached.
    pub fn serve_in(
        socket: &Path,
        config: &Path,
        harnesses: Option<weft_core::harness::Harnesses>,
        outside: crate::outside::Shared,
    ) -> Result<()> {
        Self::serve_on(socket, config, harnesses, outside, false, || {})
    }

    pub(super) fn serve_on(
        socket: &Path,
        config: &Path,
        harnesses: Option<weft_core::harness::Harnesses>,
        outside: crate::outside::Shared,
        assume_ready: bool,
        prepare: impl FnOnce(),
    ) -> Result<()> {
        // Only this user may reach the daemon: its folder is 0700 and theirs,
        // and the socket 0600.
        if let Some(dir) = socket.parent() {
            private_dir(dir)?;
        }
        // Started again by an update, which ended nothing. Read
        // before any thread of this daemon runs, and not passed on.
        let updated = std::env::var_os(UPDATED).is_some();
        if updated {
            // SAFETY: the daemon's first act in a process that `exec` just
            // started; no other thread reads the environment yet.
            unsafe { std::env::remove_var(UPDATED) };
        }
        let Some(listener) = claim(socket)? else { return Ok(()) };
        // The socket is this daemon's: no other starts beside it. Its home is
        // made ready before any thread runs and anything is read from it.
        prepare();
        // What the agents of a daemon that crashed left running.
        crate::agent::end_all(&Session::agents_kept(config));
        crate::process::asks_no_more(false);

        let (tx, rx) = channel();
        let receipts = crate::receipts::base_of(config);
        timers(&tx, &outside, harnesses.is_none(), receipts.clone());
        let accept_tx = tx.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if accept_tx.send(Wake::Client(stream)).is_err() {
                    return;
                }
            }
        });

        let jobs = jobs::Jobs::new(tx.clone());
        let voice = voice::Voice::new(config, &*outside);
        let mut session = Session {
            projects: Vec::new(),
            socket: socket.to_path_buf(),
            receipts,
            heard: Default::default(),
            clients: Clients::default(),
            tx,
            next_pending: 1,
            reopening: false,
            config: config.to_path_buf(),
            harnesses,
            outside,
            assume_ready,
            changing: Arc::default(),
            supervisor: Default::default(),
            dismissed: None,
            update: None,
            models: models::Kept::read(config),
            limits: Default::default(),
            accounts: crate::accounts::Kept::read(config),
            voice,
            looks: Default::default(),
            notices: notices::Notices::read(config),
            sign_ins: Default::default(),
            _held: crate::versions::hold_own(),
            jobs,
            sent_cleared: None,
            board: jobs::Board::default(),
            acts: Default::default(),
            own: own::Own::new(config),
        };
        remove_old_versions(config);
        // The projects an earlier daemon had open when it ended without a
        // stop, reopened with their agents ended; after a stop
        // the list is empty. After an update nothing ended: they are open.
        session.reopen(!updated);
        session.remote_from_config();
        session.ask_models(false);
        // What an earlier Weft kept of what the person sent, for prompt
        // suggestions and for learning, which are gone: nothing reads it.
        for kept in ["suggest", "labels"] {
            let _ = std::fs::remove_dir_all(config.with_file_name(kept));
        }
        let outcome = session.run(rx);
        crate::process::asks_no_more(true);
        let _ = std::fs::remove_file(socket);
        outcome
    }

    pub(super) fn run(&mut self, rx: Receiver<Wake>) -> Result<()> {
        while let Ok(event) = rx.recv() {
            match event {
                Wake::Client(stream) => self.accept(stream),
                Wake::Left(client) => self.left(client),
                Wake::Request { client, call_id, call } => {
                    if self.requested((client, call_id), call) {
                        return Ok(());
                    }
                }
                Wake::Frames => {
                    for send in self.board.due(std::time::Instant::now()) {
                        self.clients.send_job(send);
                    }
                }
                Wake::Progress { id, change } => {
                    if let Some(send) = self.board.apply(&id, change, std::time::Instant::now()) {
                        self.clients.send_job(send);
                    }
                }
                Wake::Tick => {
                    self.voice.rest();
                    self.follow_the_record();
                    self.answered_now();
                    self.overdue();
                    self.update_when_idle();
                }
                Wake::Checked => {
                    let open: Vec<usize> =
                        (0..self.projects.len()).filter(|&at| !self.projects[at].closed).collect();
                    for at in open {
                        self.setup(Viewer::Project(at), ("look", "", "", ""), None);
                    }
                }
                Wake::Readiness { project, harness, state } => {
                    self.readiness_told(project, harness, state)
                }
                Wake::Account(did) => self.account_added(*did),
                Wake::Says(says) => self.accounts_said(says),
                // What the machine's apps have is told to every client.
                Wake::Setup { to: Viewer::Project(_), view } => {
                    let view = self.setup_told(view);
                    self.behind_noticed(&view);
                    self.clients.broadcast_all(&Out::Setup { view })
                }
                Wake::Setup { to: Viewer::Client(id), view } => {
                    let view = self.setup_told(view);
                    self.behind_noticed(&view);
                    self.clients.send_to(id, &Line::Event(Out::Setup { view }))
                }
                Wake::Answer { client, call_id, answer } => self.answer((client, call_id), answer),
                Wake::ConfigChecked { client, call_id, key, value } => {
                    let answer = self.change_config(&key, value.as_ref());
                    self.answer((client, call_id), answer);
                }
                Wake::Opened { client, call_id, project, raw, setup } => {
                    self.set_up(project, setup);
                    let answer = self.opened_for(client, project, raw);
                    self.answer((client, call_id), answer);
                }
                event => self.came(event),
            }
        }
        Ok(())
    }

    /// Answer a call, and say whether it was the last. Every call is answered,
    /// so a client never waits on one the daemon quietly dropped.
    fn requested(&mut self, by: (u64, u64), call: Call) -> bool {
        // An act is met only once its client said hello.
        let met = match self.clients.names.contains_key(&by.0) {
            true => self.meet(by, call),
            false => Ok(call),
        };
        let answer = match met {
            Ok(call) => self.request(by.0, by.1, call),
            Err(answer) => answer,
        };
        let done = matches!(answer, Answer::Done);
        self.answer(by, answer);
        if done {
            // What was told of the units last is written first.
            self.own.watch.ask(|_| ());
            return true;
        }
        if let Some(at) = self.dismissed.take() {
            self.close_if_idle(at);
        }
        false
    }

    /// What came of the work done off the loop.
    fn came(&mut self, event: Wake) {
        match event {
            // Of a project closed since: nobody is to be told.
            Wake::Watched { project, .. }
            | Wake::Judged { project, .. }
            | Wake::ToRead { project, .. }
            | Wake::ItemFiles { project, .. }
                if self.projects[project].closed => {}
            Wake::Watched { project, weave, trigger, output } => {
                self.watch_ran(project, &weave, trigger, output);
            }
            Wake::Judged { project, eval_id, did, seen } => {
                self.judged(project, &eval_id, did, seen);
            }
            Wake::Agent { project, pane, run, did } => {
                self.agent_did(project, pane, run, did);
            }
            Wake::ToRead { project, pane, count, works, files } => {
                self.counted_for_eval((project, pane, count), works, files);
            }
            Wake::ItemFiles { project, item, files } => {
                self.item_files_counted(project, item, files);
            }
            Wake::Spoken { project, of, told, to } => {
                self.spoken_told(of, told);
                let call = to.call;
                let answer = self.conversation_read(project, to, false);
                self.answer(call, answer);
            }
            Wake::Models(did) => self.models_did(did),
            Wake::Limits(said) => self.limits_said(*said),
            Wake::Voice(did) => self.voice_did(did),
            Wake::SignIn { run, did } => self.sign_in_did(run, did),
            Wake::HarnessFiles => {
                let (harnesses, unread) = self.harness_files_read();
                for p in &mut self.projects {
                    (p.known.harnesses, p.known.unread) = (harnesses.clone(), unread.clone());
                }
            }
            Wake::Program { harness, program } => {
                for p in &mut self.projects {
                    p.known.harnesses = std::mem::take(&mut p.known.harnesses)
                        .with_programs(|n| (n == harness).then(|| program.clone()));
                }
            }
            Wake::Workspace { project, setup } => self.set_up(project, setup),
            Wake::SkipOffered { project, lines } => {
                self.projects[project].evals.skip_offered = lines
            }
            Wake::EvalOpened { project, opening, opened } => {
                self.eval_opened(project, *opening, opened)
            }
            Wake::Signal(sent) => self.signal(*sent),
            Wake::Heard { harness, heard } => self.heard(harness, heard),
            Wake::Unheard { harness } => {
                self.heard.streams.remove(&harness);
                self.heard.streamed.retain(|(h, _)| *h != harness);
                for p in &mut self.projects {
                    p.roster.index.stale = true;
                }
            }
            Wake::FirstPrompts { project, reader, titles } => {
                self.first_prompts_read(project, reader, titles)
            }
            Wake::Pruned(removed) => {
                for p in &mut self.projects {
                    p.roster.turns.forget(&removed);
                }
            }
            // The loop's own, taken there.
            Wake::Account(..)
            | Wake::Answer { .. }
            | Wake::Checked
            | Wake::Client(..)
            | Wake::ConfigChecked { .. }
            | Wake::Frames
            | Wake::Left(..)
            | Wake::Opened { .. }
            | Wake::Progress { .. }
            | Wake::Readiness { .. }
            | Wake::Request { .. }
            | Wake::Says(..)
            | Wake::Setup { .. }
            | Wake::Tick => {}
        }
    }

    /// Take what a harness says of its readiness.
    fn readiness_told(
        &mut self,
        project: Option<usize>,
        harness: String,
        state: weft_core::readiness::Readiness,
    ) {
        // Harnesses handed over through `serve_with` are taken as
        // set up for RingFrame: what the real machine answers does
        // not overwrite them. A world of its own answers for itself.
        let fixture = self.assume_ready
            && self.harnesses.as_ref().is_some_and(|h| h.find(&harness).is_some());
        let projects = match project {
            Some(at) => at..at + 1,
            None => 0..self.projects.len(),
        };
        for at in projects {
            if let Some(p) = self.projects.get_mut(at).filter(|_| !fixture) {
                p.known.readiness.insert(harness.clone(), state);
            }
            self.tell_readiness(at);
        }
    }

    /// A project a client opened, once RingFrame said how it stands there.
    fn opened_for(&mut self, client: u64, project: usize, raw: bool) -> Answer {
        if self.clients.watching.get(&client) == Some(&project) {
            // Ended sessions are archived as a project opens, and
            // what moved is told to the windows already open, so
            // the answer holds what they were told.
            self.projects[project].ledger.refresh();
            self.archive_when_due(project);
            self.tell_agents(project);
            self.clients.opening.remove(&client);
            self.opened(project, raw)
        } else {
            Answer::No("superseded", "another project was opened instead".into())
        }
    }

    pub(super) fn accept(&mut self, stream: UnixStream) {
        // Refused on some systems once the other end has closed, as a
        // signal's connection does once it has written: it is read all the same.
        let _ = stream.set_write_timeout(Some(CLIENT_WRITE));
        let Ok(reading) = stream.try_clone() else { return };
        let id = self.clients.add(stream);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let mut lines = Lines::new(reading);
            while let Ok(Some(line)) = lines.next() {
                if let Line::Event(Out::Signal(sent)) = line {
                    let _ = tx.send(Wake::Signal(sent));
                    continue;
                }
                let Line::Call { id: call_id, call } = line else { continue };
                let leaving = call == Call::Detach;
                if tx.send(Wake::Request { client: id, call_id, call }).is_err() || leaving {
                    break;
                }
            }
            let _ = tx.send(Wake::Left(id));
        });
    }
}

/// Take the socket, or nothing where a live daemon has it: this one ends
/// cleanly, so a service started beside it is not restarted over it.
fn claim(socket: &Path) -> Result<Option<UnixListener>> {
    if weft_proto::is_live(socket) {
        // Still the line a starting client waits for: one is listening.
        println!("weft: already listening on {}", socket.display());
        return Ok(None);
    }
    // A socket left by a server that died is not a live server.
    let _ = std::fs::remove_file(socket);
    let listener = UnixListener::bind(socket)?;
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))?;
    }
    // Whoever started this daemon waits for this line rather than
    // polling the socket.
    {
        use std::io::Write as _;
        let mut out = std::io::stdout();
        let _ = writeln!(out, "weft: listening on {}", socket.display());
        let _ = out.flush();
    }
    Ok(Some(listener))
}

/// What wakes the loop by the clock: the record, the jobs' frames, the latest
/// release where this daemon `asks` for it, and the receipts kept too long.
fn timers(tx: &Sender<Wake>, outside: &crate::outside::Shared, asks: bool, receipts: PathBuf) {
    // The record changes on disk without telling anyone, so it is polled.
    // A stat every quarter second is cheap and the board is never stale
    // for longer than that.
    let tick_tx = tx.clone();
    std::thread::spawn(move || {
        while tick_tx.send(Wake::Tick).is_ok() {
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    });
    let frames_tx = tx.clone();
    std::thread::spawn(move || {
        while frames_tx.send(Wake::Frames).is_ok() {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    });
    // What the latest release is, asked when the daemon starts and then
    // twice a day, never at every look: the kept answer is what each view
    // reads. A test's daemon, handed its harnesses, reaches no network.
    if asks {
        let (check_tx, out) = (tx.clone(), outside.clone());
        std::thread::spawn(move || {
            loop {
                let _ = out.release(true);
                if check_tx.send(Wake::Checked).is_err() {
                    return;
                }
                std::thread::sleep(crate::onboarding::CHECK_EVERY);
            }
        });
    }
    // Weft's receipts are pruned when it starts and once a day after.
    let prune_tx = tx.clone();
    std::thread::spawn(move || {
        loop {
            let removed = crate::receipts::prune(&receipts, crate::turns::now_millis());
            if !removed.is_empty() && prune_tx.send(Wake::Pruned(removed)).is_err() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_secs(24 * 60 * 60));
        }
    });
}

/// Older versions nothing runs any more are removed: never this one, nor the
/// one `weft` points at. A daemon not run from a version (a test's, a build's)
/// removes nothing.
fn remove_old_versions(config: &Path) {
    let versions = config.with_file_name("versions");
    if let Some(own) =
        std::env::current_exe().ok().and_then(|e| crate::versions::own(&versions, &e))
    {
        let newest = crate::versions::newest(&versions);
        let keep: Vec<PathBuf> = [Some(own), newest].into_iter().flatten().collect();
        crate::versions::prune(&versions, &keep);
    }
}
