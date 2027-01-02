//! An agent's process: started, resumed, handed to its terminal and back, and
//! ended. There is one at a time.

use super::*;

impl Session {
    /// Start an agent on a new session or a recorded one. One Weft already
    /// holds is not started twice: its own agent goes on.
    pub(in crate::server) fn session_start(
        &mut self,
        at: usize,
        harness: &str,
        session: Option<String>,
        folder: Option<String>,
        account: Option<String>,
    ) -> Answer {
        let folder = folder.map_or_else(|| self.projects[at].root.clone(), PathBuf::from);
        let on = On { account, ..On::default() };
        match self.agent_start(at, harness, session.clone(), &folder, on) {
            Ok(pane) => {
                self.account_used(at, pane);
                // The session that made a draft makes it again.
                if let Some(id) = session {
                    self.remake(at, pane, harness, &id);
                }
                Answer::Ok(json!({"pane": pane}))
            }
            Err(no) => no,
        }
    }

    /// A session that reads an Eval, with nothing sent yet.
    pub(in crate::server) fn start_reader(
        &mut self,
        at: usize,
        harness: &str,
        (model, effort): (Option<String>, Option<String>),
        (eval_id, account): (String, Option<String>),
    ) -> Option<u32> {
        let picks = [model.map(Pick::Model), effort.map(Pick::Effort)];
        let picks = picks.into_iter().flatten().collect();
        let root = self.projects[at].root.clone();
        let on = On { picks, judge: Some(eval_id), account };
        let pane = self.agent_start(at, harness, None, &root, on).ok()?;
        if !self.projects[at].seat(pane)?.running {
            self.close_agent(at, pane);
            return None;
        }
        Some(pane)
    }

    /// The same, for the person, for a team or to read an Eval, on what
    /// `picks` say.
    pub(in crate::server) fn agent_start(
        &mut self,
        at: usize,
        harness: &str,
        session: Option<String>,
        folder: &Path,
        On { picks, judge, account }: On,
    ) -> Result<u32, Answer> {
        let inboxes = Self::inboxes(&self.config);
        let Some(h) = self.projects[at].known.harnesses.find(harness).cloned() else {
            return Err(Answer::No("unknown_harness", format!("no harness {harness} here")));
        };
        let account = self.account_for(at, &h, session.as_deref(), account.as_deref())?;
        let project = &mut self.projects[at];
        if let Some(id) = &session {
            if !weft_core::sessions::is_id(id) {
                return Err(no("no_session", "that is no session's id"));
            }
            let holds = |a: &&Agent| a.harness == harness && a.session.as_ref() == Some(id);
            if let Some(pane) = project.roster.agents.iter().find(holds).map(|a| a.pane) {
                if let Some(no) = self.runs_elsewhere(at, pane) {
                    return Err(no);
                }
                self.resume(at, pane);
                return Ok(pane);
            }
            // One writer per session: one another program runs is its own.
            if project.roster.index.runs(harness, id) {
                return Err(Answer::No("running", format!("{id} is running in another program")));
            }
        }
        if !folder.is_absolute() || !folder.is_dir() {
            let why = format!("there is no folder {}", folder.display());
            return Err(Answer::No("no_folder", why));
        }
        let agent = Agent::new(project.roster.next_pane, &h, folder.into(), session, &inboxes);
        let Some(mut agent) = agent else {
            return Err(no("not_started", "the system gave no randomness for the agent's token"));
        };
        (agent.picks, agent.judge) = (picks, judge);
        agent.named = self.accounts.all.shown(harness, &account);
        agent.limits = self.limits.of(harness, &account);
        agent.account = account;
        // One gone on with runs on what it ran on, which only it can say.
        let known = |o: &&Offers| !agent.begun && !o.model.is_empty();
        if let Some(offers) = self.models.of(harness, &agent.account).filter(known) {
            agent.starts_on(offers);
        }
        let pane = agent.pane;
        project.roster.next_pane += 1;
        project.roster.agents.push(agent);
        self.tell_woken(at, pane);
        self.count_for_eval(at, pane);
        self.acted_in(at);
        self.go(at, pane);
        Ok(pane)
    }

    /// One writer per session: one this agent held that another program runs
    /// now is that program's.
    pub(super) fn runs_elsewhere(&mut self, at: usize, pane: u32) -> Option<Answer> {
        let ended = |a: &&mut Agent| matches!(a.runs, Runs::Ended);
        let a = self.agent(at, pane).filter(ended)?;
        let (harness, id) = (a.harness.clone(), a.session.clone()?);
        self.tell_agents(at);
        let runs = self.projects[at].roster.index.runs(&harness, &id);
        runs.then(|| Answer::No("running", format!("{id} is running in another program")))
    }

    /// Start it again when it does not run: one still ending, once it is gone.
    pub(super) fn resume(&mut self, at: usize, pane: u32) {
        if let Some(a) = self.agent(at, pane)
            && matches!(a.runs, Runs::Handing(Next::Nothing | Next::Closed))
        {
            (a.error, a.signed_out) = (None, false);
            a.runs = Runs::Handing(Next::Headless);
            return self.tell_agent(at, pane);
        }
        if let Some(a) = self.agent(at, pane).filter(|a| !a.running()) {
            (a.error, a.signed_out) = (None, false);
            self.go(at, pane);
        }
    }

    /// The agents of this account that were signed out start again, to hear
    /// whether they still are.
    pub(in crate::server) fn signed_in_again(&mut self, harness: &str, account: &str) {
        let mut out = Vec::new();
        for (at, p) in self.projects.iter().enumerate() {
            let runs = |a: &&Agent| matches!(a.runs, Runs::Headless { .. });
            let theirs = |a: &&Agent| a.signed_out && a.runs_as(harness, account);
            let agents = p.roster.agents.iter().filter(theirs);
            out.extend(agents.filter(runs).map(|a| (at, a.pane)));
        }
        for (at, pane) in out {
            if let Some(a) = self.agent(at, pane) {
                (a.error, a.signed_out) = (None, false);
            }
            self.hand_over(at, pane, Next::Headless);
        }
    }

    /// The same for a team: its agent, if it runs again.
    pub(in crate::server) fn resume_agent(&mut self, at: usize, pane: u32) -> Option<u32> {
        self.resume(at, pane);
        self.projects[at].seat(pane)?.running.then_some(pane)
    }

    /// Why an agent's process ended, in its own words.
    pub(in crate::server) fn last_error(&self, at: usize, pane: u32) -> String {
        let a = self.projects[at].roster.agents.iter().find(|a| a.pane == pane);
        a.and_then(|a| a.error.clone()).unwrap_or_default()
    }

    /// Run it with no terminal, when its harness trusts the folder.
    pub(super) fn go(&mut self, at: usize, pane: u32) {
        let Some((h, mut start, kept)) = self.starting(at, pane) else { return };
        let (tx, turbo) = (self.tx.clone(), self.projects[at].known.turbo);
        let Some(a) = self.agent(at, pane) else { return };
        a.run += 1;
        (a.turn, a.turbo) = (Some(false), turbo);
        a.running.clear();
        a.hooks = 0;
        a.servers.clear();
        a.runs = if !a.works && crate::trust::asks(&h, &a.folder) {
            Runs::Untrusted
        } else {
            a.servers = a.unanswered(&h);
            a.unsaid = Some(start.resume.is_none() && a.picks.is_empty());
            start.words = h.servers.iter().flat_map(|s| s.without(&a.servers)).collect();
            let mark = new_token().unwrap_or_else(|| a.token[..16].into());
            match agent::Session::start(&h, start, &mark, &kept) {
                Ok((process, events)) => {
                    a.signs_at_once = process.signs_at_once();
                    let run = a.run;
                    std::thread::spawn(move || {
                        for event in events {
                            let did = Did::Said(Box::new(event));
                            if tx.send(Wake::Agent { project: at, pane, run, did }).is_err() {
                                return;
                            }
                        }
                    });
                    Runs::Headless { process, ready: false }
                }
                Err(e) => {
                    a.error = Some(e.to_string());
                    Runs::Ended
                }
            }
        };
        self.tell_agent(at, pane);
    }

    /// What either process of it starts with.
    pub(super) fn starting(&mut self, at: usize, pane: u32) -> Option<(Harness, Start, PathBuf)> {
        let (socket, kept) = (self.socket.clone(), Self::agents_kept(&self.config));
        let a = self.agent(at, pane)?;
        let env = vec![
            ("WEFT_PANE".to_string(), a.pane.to_string()),
            ("WEFT_PANE_TOKEN".to_string(), a.token.clone()),
            ("WEFT_SOCKET".to_string(), socket.to_string_lossy().into_owned()),
        ];
        let resume = a.session.clone().filter(|_| a.begun);
        let start =
            Start { folder: a.folder.clone(), resume, env, words: Vec::new(), only_lists: false };
        let (harness, account) = (a.harness.clone(), a.account.clone());
        Some((self.app_as(at, &harness, &account)?, start, kept))
    }

    /// End its process, then do what comes next: one process holds a session
    /// at a time. Ending waits for the harness, so it is done off the run loop.
    pub(super) fn hand_over(&mut self, at: usize, pane: u32, next: Next) {
        let tx = self.tx.clone();
        let Some(a) = self.agent(at, pane) else { return };
        if let Runs::Handing(comes) = &mut a.runs {
            // Its process ends already: only what comes after is another.
            *comes = next;
            return self.tell_agent(at, pane);
        }
        // In its terminal the person's own choice of model holds.
        if matches!(next, Next::Terminal(..)) {
            a.picks.clear();
        }
        let process = std::mem::replace(&mut a.runs, Runs::Handing(next));
        a.run += 1;
        a.asks.clear();
        a.running.clear();
        a.stops_taking();
        let run = a.run;
        std::thread::spawn(move || {
            // Dropped, each ends with all it started.
            drop(process);
            let _ = tx.send(Wake::Agent { project: at, pane, run, did: Did::Free });
        });
        let _ = self.keep_and_tell(at, pane);
        self.team_holds(at, pane);
    }

    /// Take an agent away: its session ends, and stays to be gone on with.
    pub(in crate::server) fn close_agent(&mut self, at: usize, pane: u32) {
        // What an Eval's reader did not get is handed to another.
        if self.projects[at].judges(pane) {
            self.team_gone(at, pane);
        }
        match self.agent(at, pane).map(|a| &a.runs) {
            Some(Runs::Headless { .. } | Runs::Terminal { .. } | Runs::Handing(_)) => {
                self.hand_over(at, pane, Next::Closed)
            }
            Some(Runs::Untrusted | Runs::Ended) => self.agent_closed(at, pane),
            None => {}
        }
    }

    /// Its team is stopped: nothing the team sent it is to go any more.
    pub(in crate::server) fn team_gone(&mut self, at: usize, pane: u32) {
        if let Some(a) = self.agent(at, pane) {
            a.queue.0.retain(|m| !m.team);
            let _ = self.keep_and_tell(at, pane);
        }
    }

    /// It is gone from the project, unless it left a message for the person
    /// yet; and the project with it when no window has it open and
    /// nothing else runs: a window may leave before its agent's end is done.
    pub(super) fn agent_closed(&mut self, at: usize, pane: u32) {
        let Some(a) = self.agent(at, pane) else { return };
        a.runs = Runs::Ended;
        let (harness, account) = (a.harness.clone(), a.account.clone());
        // What an account removed from Weft was not given stays on disk, to be
        // read again once the account is back.
        let empty = a.queue.0.is_empty() || self.accounts.all.removed(&harness, &account);
        // A session making a team, closed: the team stays as written, though
        // a message it never took keeps the session listed.
        self.making_exited(at, pane);
        let root = self.projects[at].root.clone();
        if let Some(a) = self.agent(at, pane)
            && a.open.take().is_some()
            && let Err(e) = a.keep(&root)
        {
            eprintln!("weft: a closed agent is still kept: {e}");
        }
        if !empty {
            self.tell_agent(at, pane);
            return self.close_if_idle(at);
        }
        self.projects[at].roster.agents.retain(|a| a.pane != pane);
        let closed = session::Session { pane, runs: session::Runs::Closed, ..Default::default() };
        let state = json!(closed);
        self.clients.broadcast(at, &Out::Session { state });
        self.tell_agents(at);
        self.close_if_idle(at);
    }

    pub(super) fn open_terminal(&mut self, at: usize, pane: u32, size: (u16, u16), light: bool) {
        let Some((h, start, kept)) = self.starting(at, pane) else { return };
        let tx = self.tx.clone();
        // Its hooks tell its turns: not while some wait to be reviewed, and
        // while it may ask something first nobody knows yet.
        let told = h.signal.is_some();
        let Some(a) = self.agent(at, pane) else { return };
        let mark = new_token().unwrap_or_else(|| a.token[..16].into());
        a.run += 1;
        let (run, told) = (a.run, told);
        let (says, runs) = (tx.clone(), move |event| Did::Said(Box::new(event)));
        let tell = move |event| {
            let _ = says.send(Wake::Agent { project: at, pane, run, did: runs(event) });
        };
        match Terminal::open(&h, &start, &mark, &kept, size, light, tell) {
            Ok((process, printed)) => {
                a.turn = (told && !a.asks_first() && a.hooks == 0).then_some(false);
                a.runs = Runs::Terminal { process, typed: false };
                std::thread::spawn(move || {
                    let tell = |did| tx.send(Wake::Agent { project: at, pane, run, did }).is_ok();
                    if printed.into_iter().all(|(seq, bytes)| tell(Did::Printed(seq, bytes))) {
                        tell(Did::Left);
                    }
                });
                self.tell_agent(at, pane);
            }
            Err(e) => {
                a.error = Some(e.to_string());
                self.go(at, pane);
            }
        }
    }

    pub(in crate::server) fn resize_terminal(&mut self, at: usize, pane: u32, size: (u16, u16)) {
        if let Some(a) = self.agent(at, pane)
            && let Runs::Terminal { process, .. } = &mut a.runs
        {
            let _ = process.pane.resize(size.0, size.1);
        }
    }

    /// The person's typing, into an agent's own terminal.
    pub(in crate::server) fn type_in_terminal(&mut self, at: usize, pane: u32, bytes: &[u8]) {
        let Some(a) = self.agent(at, pane) else { return };
        if let Runs::Terminal { process, typed } = &mut a.runs {
            *typed = true;
            let _ = process.pane.send(bytes);
        }
    }
}
