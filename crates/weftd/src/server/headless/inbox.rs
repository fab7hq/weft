//! The person's messages: kept, handed over in their order, and never sent
//! again by themselves.

use super::*;

impl Session {
    pub(super) fn inboxes(config: &Path) -> PathBuf {
        config.with_file_name("inboxes")
    }

    /// Once a day, and as Settings change: Weft's copies of files past their
    /// days go, but those of a message that has not reached its agent, in any
    /// project, open here or not. One that cannot be read keeps them all.
    pub(in crate::server) fn clear_sent_when_due(&mut self) {
        const EVERY: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
        if self.sent_cleared.is_some_and(|at| at.elapsed() < EVERY) {
            return;
        }
        self.sent_cleared = Some(std::time::Instant::now());
        let read = crate::routing::read_at(&self.config, &Default::default());
        let days = std::time::Duration::from_secs(read.keep_files_days().saturating_mul(86_400));
        let before = std::time::SystemTime::now().checked_sub(days);
        let Some(before) = before.filter(|_| !days.is_zero() && !read.unreadable) else { return };
        let mut needed = std::collections::HashSet::new();
        for file in std::fs::read_dir(Self::inboxes(&self.config)).into_iter().flatten().flatten() {
            let text = std::fs::read_to_string(file.path()).unwrap_or_default();
            let Ok(kept) = serde_json::from_str::<Kept>(&text) else { return };
            needed.extend(kept.messages.0.into_iter().flat_map(|m| m.files));
        }
        crate::sent::clear(&self.config.with_file_name("files"), &needed, before);
    }

    /// The agents of this project that the person had open in an earlier weftd,
    /// each with its number, and those it left messages of: they do not run,
    /// and nothing is sent by itself.
    pub(in crate::server) fn read_inboxes(&mut self, at: usize) {
        let dir = Self::inboxes(&self.config);
        let project = &mut self.projects[at];
        let steps = crate::server::weave::kept_steps(&project.root);
        let files = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path());
        let read = |file: PathBuf| {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            Some((file, serde_json::from_str::<Kept>(&text).ok()?))
        };
        let mut all: Vec<(PathBuf, Kept)> = files.filter_map(read).collect();
        // Those with a number first: the others come after them.
        all.sort_by_key(|(_, kept)| (kept.pane.is_none(), kept.pane));
        for (file, mut kept) in all {
            let here = project
                .known
                .harnesses
                .find(&kept.harness)
                .filter(|_| kept.project == project.root);
            let Some(harness) = here else { continue };
            // One of an account taken out of Weft waits until that is back.
            if self.accounts.all.removed(&harness.name, &kept.account) {
                continue;
            }
            // A team's next lead is told its mail again: only steps wait here.
            kept.messages.0.retain(|m| !m.team || steps.contains(&m.id));
            if kept.messages.0.is_empty() && kept.pane.is_none() {
                let _ = std::fs::remove_file(&file);
                continue;
            }
            let pane = kept.pane.unwrap_or(0).max(project.roster.next_pane);
            let agent = Agent::new(pane, harness, kept.folder, kept.session, &dir);
            let Some(mut agent) = agent else { continue };
            agent.open = agent.session.clone().filter(|_| kept.pane.is_some());
            (agent.queue, agent.kept) = (kept.messages, file);
            agent.named = self.accounts.all.shown(&agent.harness, &kept.account);
            agent.account = kept.account;
            agent.stops_taking();
            agent.woken = self.own.woken(&agent.harness, agent.session.as_deref());
            project.roster.next_pane = pane + 1;
            project.roster.agents.push(agent);
        }
        let panes: Vec<u32> = self.projects[at].roster.agents.iter().map(|a| a.pane).collect();
        panes.into_iter().for_each(|pane| self.count_for_eval(at, pane));
    }

    /// Keep an agent of the person's from when its session holds something, so
    /// that it is here again, ended, in the weftd after this one. A team's
    /// starts again with its team, and an Eval's reader with its Eval.
    pub(super) fn keep_open(&mut self, at: usize, pane: u32) {
        let p = &mut self.projects[at];
        let teams = crate::server::weave::team_panes(p).contains(&pane);
        let Some(a) = p.roster.agents.iter_mut().find(|a| a.pane == pane) else { return };
        let own = !teams && a.judge.is_none() && a.begun;
        let open = a.session.clone().filter(|id| own && !p.teams.sessions.contains(id));
        // One the person closed stays for its messages alone.
        if a.open == open || open.is_some() && !a.running() {
            return;
        }
        a.open = open;
        if let Err(e) = a.keep(&p.root) {
            eprintln!("weft: an agent is not kept open: {e}");
        }
    }

    /// Keep an agent's messages as they stand, and say how it stands.
    pub(super) fn keep_and_tell(&mut self, at: usize, pane: u32) -> std::io::Result<()> {
        let root = self.projects[at].root.clone();
        let kept = self.agent(at, pane).map_or(Ok(()), |a| a.keep(&root));
        if let Err(e) = &kept {
            eprintln!("weft: an agent's messages are not kept: {e}");
        }
        self.tell_agent(at, pane);
        kept
    }

    /// Hand over what waits, each message kept as handed over first.
    pub(super) fn hand_messages(&mut self, at: usize, pane: u32) {
        let root = self.projects[at].root.clone();
        while let Some(a) = self.agent(at, pane)
            && let Runs::Headless { ready: true, .. } = a.runs
            && !a.refusing
            // Sent while its harness waits for an answer, it may be refused.
            && a.asks.is_empty()
            && let Some(m) = a.queue.next(now_millis())
        {
            // A command alone may leave nothing in the session.
            a.begun |= m.sent.is_some() || !m.text.starts_with('/');
            if let Err(e) = a.keep(&root) {
                eprintln!("weft: a message is not sent, as it cannot be kept: {e}");
                a.queue.arrived(&m.id);
                a.queue.0.push(Message { state: State::NotSent, ..m });
                continue;
            }
            let Runs::Headless { process, .. } = &a.runs else { return };
            let seen = process.takes_pictures(&m.whole(true));
            // One that is gone is not to be read by its path either.
            let gone = m.files.iter().find(|f| !f.is_file()).cloned();
            let pictures = match &gone {
                Some(_) => Err(std::io::ErrorKind::NotFound.into()),
                None => m.pictures().filter(|_| seen).map(|p| Picture::read(p)).collect(),
            };
            let pictures: Vec<_> = match pictures {
                Ok(pictures) => pictures,
                Err(e) => {
                    eprintln!("weft: a message is not sent, as a file of it does not read: {e}");
                    a.queue.arrived(&m.id);
                    let gone = gone.map(|f| weft_core::queue::file_name(&f));
                    a.queue.0.push(Message { state: State::NotSent, gone, ..m });
                    let _ = a.keep(&root);
                    continue;
                }
            };
            // Another step picked is another mode; words alone go on in the plan.
            let works = m.sent.as_ref().is_some_and(|s| s.step != Step::Plan);
            process.prompt(&m.id, &m.whole(seen), &pictures, works);
            a.turn = Some(true);
            // How the one before ended is no longer how it stands.
            (a.error, a.stopped) = (None, None);
            a.came.clear();
            // They may be opened from the message at once.
            a.files.extend(m.files.iter().filter_map(|f| f.canonicalize().ok()));
            let said = json!({"prompt": m.text, "id": m.id, "sent": m.sent, "files": m.files});
            self.clients.broadcast(at, &Out::Said { pane, said });
            match m.team {
                true => self.own_told(at, pane, &m.text),
                false => self.lead_told(at, pane, &m.text),
            }
            self.own_prompted(at, pane);
            if !m.team {
                let said = Said { words: m.text, sent: m.sent, files: m.files, at: m.at };
                self.own_stepped(at, pane, said);
            }
        }
        self.tell_agent(at, pane);
    }

    /// Messages that should have given a sign by now.
    pub(in crate::server) fn overdue(&mut self) {
        let now = now_millis();
        let mut late = Vec::new();
        for (at, p) in self.projects.iter_mut().enumerate().filter(|(_, p)| !p.closed) {
            for a in p.roster.agents.iter_mut().filter(|a| a.signs_at_once && a.queue.overdue(now))
            {
                a.queue.unsigned(now);
                late.push((at, a.pane));
            }
        }
        for (at, pane) in late {
            let _ = self.keep_and_tell(at, pane);
            self.team_holds(at, pane);
        }
    }

    /// Take up each agent whose harness has its answers about the folder and
    /// its servers, in its own terminal.
    pub(in crate::server) fn answered_now(&mut self) {
        let mut answered = Vec::new();
        for (at, p) in self.projects.iter().enumerate().filter(|(_, p)| !p.closed) {
            let asking = |a: &&Agent| a.asks_first() && matches!(a.runs, Runs::Terminal { .. });
            for a in p.roster.agents.iter().filter(asking) {
                let h = self.app_as(at, &a.harness, &a.account);
                let done = |h: &Harness| {
                    (a.works || !crate::trust::asks(h, &a.folder)) && a.unanswered(h).is_empty()
                };
                if h.as_ref().is_some_and(done) {
                    answered.push((at, a.pane));
                }
            }
        }
        for (at, pane) in answered {
            self.hand_over(at, pane, Next::Headless);
        }
    }

    /// Queue a message and hand it over, also during a turn. One for a session
    /// that takes none now waits until it does; one that does not run has none.
    pub(in crate::server) fn prompt(
        &mut self,
        at: usize,
        pane: u32,
        says: Says,
        team: bool,
    ) -> Answer {
        let Some(id) = new_id() else {
            return no("failed", "the system gave no randomness for the message's id");
        };
        if self.agent(at, pane).is_none_or(|a| !a.running()) {
            return no_process();
        }
        match self.send_to(at, pane, (id.clone(), says), team) {
            Ok(()) => Answer::Ok(json!({"id": id})),
            Err(e) => Answer::No("not_kept", format!("the message cannot be kept: {e}")),
        }
    }

    /// The same for what Weft itself sends, such as a team's step: to one
    /// that takes nothing now, it is not sent.
    pub(in crate::server) fn send_to(
        &mut self,
        at: usize,
        pane: u32,
        (id, says): (String, Says),
        team: bool,
    ) -> std::io::Result<()> {
        let root = self.projects[at].root.clone();
        let Some(a) = self.agent(at, pane) else { return Ok(()) };
        a.queue.add(id.clone(), says, team, now_millis());
        if !matches!(a.runs, Runs::Headless { .. } | Runs::Handing(Next::Headless)) {
            a.queue.wait(now_millis());
        }
        if let Err(e) = a.keep(&root) {
            a.queue.arrived(&id);
            return Err(e);
        }
        self.hand_messages(at, pane);
        self.team_holds(at, pane);
        Ok(())
    }

    /// What became of a message this agent did not get, or may not have.
    pub(in crate::server) fn held_as(&self, at: usize, pane: u32, id: &str) -> Option<StepState> {
        let a = self.projects[at].roster.agents.iter().find(|a| a.pane == pane)?;
        match a.queue.0.iter().find(|m| m.id == id)?.state {
            State::NotSent => Some(StepState::NotSent),
            State::Unconfirmed => Some(StepState::Unconfirmed),
            _ => None,
        }
    }

    /// The messages of this agent's that stay for the person, by their ids.
    pub(in crate::server) fn undelivered_of(&self, at: usize, pane: u32) -> Vec<String> {
        let a = self.projects[at].roster.agents.iter().find(|a| a.pane == pane);
        let held = a.into_iter().flat_map(|a| &a.queue.0).filter(|m| m.undelivered());
        held.map(|m| m.id.clone()).collect()
    }

    /// The agent this message is for, while it does not have it.
    pub(in crate::server) fn holder_of(&self, at: usize, id: &str) -> Option<u32> {
        let holds = |a: &&Agent| a.queue.0.iter().any(|m| m.id == id);
        self.projects[at].roster.agents.iter().find(holds).map(|a| a.pane)
    }

    /// The person's own act on a message its agent does not have, or may not.
    pub(super) fn act_on_message(&mut self, at: usize, pane: u32, id: &str, act: &str) -> Answer {
        let Some(a) = self.agent(at, pane) else { return no_process() };
        if act == "send" && !a.running() {
            return no_process();
        }
        let Some(m) = a.queue.take(id) else {
            return no("no_message", "that message is with its agent, or gone");
        };
        match act {
            // Sent again, it is another message: an id is used once.
            "send" => {
                self.lead_untold(at, pane, &m);
                let says = Says { text: m.text, sent: m.sent, files: m.files };
                let sent = self.prompt(at, pane, says, m.team);
                if let Answer::Ok(new) = &sent {
                    self.team_sent_again(at, pane, id, new["id"].as_str().unwrap_or_default());
                }
                sent
            }
            "edit" | "delete" => {
                let _ = self.keep_and_tell(at, pane);
                self.lead_untold(at, pane, &m);
                self.team_took_back(at, pane, id);
                let step = m.sent.as_ref().map(|s| s.step);
                Answer::Ok(json!({"text": m.theirs(), "step": step, "files": m.files}))
            }
            _ => {
                a.queue.0.push(m);
                no("no_act", "a message is sent, edited or deleted")
            }
        }
    }
}
