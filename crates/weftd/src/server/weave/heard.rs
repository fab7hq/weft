//! What the lead and the agents' panes say: a step received, reported, failed
//! or held, and what goes on after.

use super::*;

impl Session {
    /// What is known of a step handed to its agent: `Ok(true)` it arrived;
    /// `Ok(false)` other words did; `Err` why neither could be proven.
    pub(in crate::server) fn weave_step_received(
        &mut self,
        at: usize,
        id: &str,
        verdict: Result<bool, String>,
    ) {
        let p = &mut self.projects[at];
        for running in &mut p.teams.on {
            let Some(tells) = running.work.received(id, &verdict) else { continue };
            tell_all(&p.root, running, tells);
            let held = |c: &serde_json::Value| is_held(c) && c["message"] == id;
            running.cards.retain(|c| !held(c));
            keep(&p.root, running);
            return;
        }
    }

    /// Show on its team what stands in this agent's inbox: a step, or the
    /// lead's mail. Only the person sends it again, or takes it back.
    pub(in crate::server) fn team_holds(&mut self, at: usize, pane: u32) {
        let held: Vec<(String, StepState)> = self
            .undelivered_of(at, pane)
            .into_iter()
            .filter_map(|id| Some((id.clone(), self.held_as(at, pane, &id)?)))
            .collect();
        let p = &mut self.projects[at];
        for running in &mut p.teams.on {
            let mut changed = false;
            for (message, state) in &held {
                let steps = running.work.items.iter_mut().flat_map(|i| {
                    let item = i.id.clone();
                    i.steps.iter_mut().map(move |s| (item.clone(), s))
                });
                let step = steps.into_iter().find(|(_, s)| s.id == *message);
                let (item, step) = match step {
                    Some((item, s)) if s.state.unarrived() => {
                        changed |= s.state != *state;
                        (s.state, s.pane) = (*state, pane);
                        (Some(item), Some(message))
                    }
                    None if running.lead == Some(pane) => (None, None),
                    _ => continue,
                };
                running.heard.retain(|(p, _)| *p != pane);
                let shown = |c: &serde_json::Value| is_held(c) && c["message"] == message.as_str();
                if running.cards.iter().any(|c| shown(c) && c["kind"] == state.word()) {
                    continue;
                }
                running.cards.retain(|c| !shown(c));
                let id = card_id(running);
                running.cards.push(serde_json::json!({"kind": state, "id": id, "at": now_ms(),
                    "item": item, "step": step, "pane": pane, "message": message}));
                changed = true;
            }
            if changed {
                keep(&p.root, running);
            }
        }
    }

    /// The person sent a message from this agent's inbox again: a step of
    /// this id goes as another, and what comes late for the first is not its.
    pub(in crate::server) fn team_sent_again(
        &mut self,
        at: usize,
        pane: u32,
        old: &str,
        new: &str,
    ) {
        let p = &mut self.projects[at];
        for running in &mut p.teams.on {
            let before = running.cards.len();
            running.cards.retain(|c| !(is_held(c) && c["message"] == old));
            let steps = running.work.items.iter_mut().flat_map(|i| &mut i.steps);
            let step = steps.into_iter().find(|s| s.id == old && s.state.unarrived());
            let found = step.is_some();
            if let Some(s) = step {
                s.tried.push((std::mem::replace(&mut s.id, new.into()), s.child.take()));
                (s.state, s.sent_at) = (StepState::Sending, Some(now_ms()));
                running.heard.push((pane, std::time::Instant::now()));
            }
            if found || running.cards.len() != before {
                keep(&p.root, running);
            }
        }
        self.team_holds(at, pane);
    }

    /// The person took a message out of this agent's inbox: it goes no more.
    pub(in crate::server) fn team_took_back(&mut self, at: usize, pane: u32, id: &str) {
        for weave in 0..self.projects[at].teams.on.len() {
            let p = &mut self.projects[at];
            let running = &mut p.teams.on[weave];
            let before = running.cards.len();
            running.cards.retain(|c| !(is_held(c) && c["message"] == id));
            let steps = running.work.items.iter().enumerate().flat_map(|(i, item)| {
                item.steps.iter().enumerate().map(move |(s, step)| (i, s, step))
            });
            let step = steps.into_iter().find(|(_, _, s)| s.id == id && s.state.unarrived());
            let step = step.map(|(i, s, _)| (i, s));
            if let Some(step) = step {
                self.stop_step(at, weave, step, "the person took it back");
            } else if running.lead == Some(pane) && running.cards.len() != before {
                // What it was told of is on record, and not told again.
                running.batch = None;
                for m in running.work.mail.iter_mut().filter(|m| m.state == MailState::Typed) {
                    m.state = MailState::Dropped;
                    append_mail(&p.root, &running.name, m);
                }
                keep(&p.root, running);
            }
        }
    }

    /// The person stopped what this agent was at: its step ends with no
    /// report, and its lead is told.
    pub(in crate::server) fn team_step_stopped(&mut self, at: usize, pane: u32, why: &str) {
        for weave in 0..self.projects[at].teams.on.len() {
            let running = &self.projects[at].teams.on[weave];
            let step = running.work.step_in(pane);
            if let Some((i, s)) = step
                && running.work.items[i].steps[s].state == StepState::Delivered
            {
                self.stop_step(at, weave, (i, s), why);
            }
        }
    }

    pub(super) fn stop_step(
        &mut self,
        at: usize,
        weave: usize,
        (item, step): (usize, usize),
        why: &str,
    ) {
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        let pane = running.work.items[item].steps[step].pane;
        let tells = running.work.stop_step((item, step), why);
        running.heard.retain(|(p, _)| *p != pane);
        tell_all(&p.root, running, tells);
        keep(&p.root, running);
        self.start_queued(at, weave);
    }

    /// A hook from a pane. From the lead: the prompt it received proves its
    /// playbook or the batch last typed, and its turn's end lets the next
    /// batch be typed. From an item's agent: its turn's end is a report, the
    /// final text `said` when the hook carried it.
    pub(in crate::server) fn weave_heard(
        &mut self,
        at: usize,
        pane: u32,
        sent: &weft_core::signal::Sent,
        said: Option<&str>,
    ) {
        let prompt = sent.prompt.as_deref().filter(|_| sent.forward.as_deref() == Some("prompt"));
        let ended = matches!(sent.state.as_deref(), Some("turn_ended" | "ended"));
        let failed = ended && sent.outcome.as_deref() == Some("failed");
        for weave in 0..self.projects[at].teams.on.len() {
            let running = &self.projects[at].teams.on[weave];
            let lead = running.lead == Some(pane);
            if ended && running.coach.round && running.coach.pane == Some(pane) {
                self.coach_over(at, weave);
                continue;
            }
            let open = running.work.step_in(pane).filter(|&(i, s)| {
                let state = running.work.items[i].steps[s].state;
                // One with no terminal says when a message arrived.
                let unsaid = self.projects[at].roster.agents.iter().any(|a| a.pane == pane);
                let over =
                    matches!(state, StepState::Failed | StepState::Superseded | StepState::Stopped);
                !over && (!unsaid || !running.work.items[i].steps[s].state.unarrived())
            });
            let mine =
                lead || running.work.items.iter().any(|i| i.steps.iter().any(|s| s.pane == pane));
            if failed && lead {
                self.hold(at, weave, None, said.unwrap_or("the lead's turn ended on an error"));
            } else if failed && let Some((item, step)) = open {
                self.fail_step(at, weave, (item, step), said);
            } else if lead {
                if let Some(prompt) = prompt {
                    self.lead_received(at, weave, prompt);
                    self.lead_typed(at, weave, prompt, sent.prompt_key.is_some());
                }
                if sent.forward.as_deref() == Some("native_report") {
                    self.native_reported(at, weave, sent, said);
                }
                match sent.state.as_deref() {
                    Some("turn_ended") => self.lead_turn_ended(at, weave, said),
                    Some("ended") => self.end_native(at, weave, "its lead's session ended"),
                    _ => {}
                }
                if ended {
                    let running = &mut self.projects[at].teams.on[weave];
                    let wrapped = running.wrap.as_ref().is_some_and(|id| {
                        running
                            .work
                            .mail
                            .iter()
                            .any(|m| &m.id == id && m.state == MailState::Received)
                    });
                    if wrapped {
                        running.wrap = None;
                    }
                }
            } else if let Some((item, step)) = open {
                let running = &mut self.projects[at].teams.on[weave];
                running.heard.retain(|(p, _)| *p != pane);
                running.stalled.retain(|p| *p != pane);
                let goes_on =
                    running.work.items[item].steps[step].goal && sent.goal_going == Some(true);
                let state = sent.state.as_deref();
                let mut waits = false;
                if let Some(own) = running.own.iter_mut().find(|o| o.pane == pane) {
                    waits = state == Some("turn_ended") && !own.going.is_empty();
                    own.over = waits || (own.over && state != Some("working"));
                }
                if ended && !goes_on && !waits {
                    running.own.retain(|o| o.pane != pane);
                    self.report(at, weave, item, step, said);
                } else {
                    running.heard.push((pane, std::time::Instant::now()));
                }
            }
            if ended && !failed && mine && self.projects[at].teams.on[weave].held {
                self.go_on(at, weave);
            }
            self.deliver(at, weave);
            if lead && sent.state.as_deref() == Some("turn_ended") {
                self.end_idle_run(at, weave);
            }
        }
        if ended && self.end_stopped(at) {
            self.tell_weaves(at);
        }
    }

    /// A hook of an agent that runs with no terminal: what it says of its
    /// subagents, and in its harness's own terminal of its turns too.
    pub(in crate::server) fn team_signalled(
        &mut self,
        at: usize,
        pane: u32,
        mut sent: weft_core::signal::Sent,
    ) {
        if self.projects[at].teams.on.is_empty() {
            return;
        }
        self.own_subagent(at, &sent);
        if matches!(sent.forward.as_deref(), Some("native_child" | "native_said")) {
            return self.native_heard(at, &sent);
        }
        if sent.started {
            self.native_started(at, &sent);
        }
        let agent = self.projects[at].roster.agents.iter().find(|a| a.pane == pane);
        if agent.is_some_and(|a| a.terminal().is_none()) {
            sent.state = None;
            if sent.forward.as_deref() == Some("prompt") {
                return;
            }
        }
        let said = sent.said.take();
        self.weave_heard(at, pane, &sent, said.as_deref());
        self.spawn_seen(at, &sent);
        if !self.native_aimed(at, &sent) {
            self.native_named(at, &sent);
        }
    }

    /// The item whose step is open in this pane.
    pub(in crate::server) fn item_at(&self, at: usize, pane: u32) -> Option<String> {
        self.projects[at].teams.on.iter().find_map(|running| {
            let (item, step) = running.work.step_in(pane)?;
            let item = &running.work.items[item];
            (!item.steps[step].ended()).then(|| item.id.clone())
        })
    }

    /// A subagent of the lead's that reads a step's file took that step: it
    /// is delivered, and tied to that subagent if nothing holds it yet.
    pub(super) fn step_file_read(&mut self, at: usize, sent: &weft_core::signal::Sent) {
        let (Some(read), Some(child)) = (sent.command.as_deref(), sent.child.as_ref()) else {
            return;
        };
        for w in 0..self.projects[at].teams.on.len() {
            let running = &mut self.projects[at].teams.on[w];
            if sent.pane.is_some() && running.lead != sent.pane {
                continue;
            }
            let child: String = child.chars().take(CHILD_CHARS).collect();
            let now = std::time::Instant::now();
            let Some(ask) = running.work.file_read(read, child, now) else { continue };
            self.weave_step_received(at, &ask, Ok(true));
            let p = &mut self.projects[at];
            keep(&p.root, &p.teams.on[w]);
            self.tell_weaves(at);
            return;
        }
    }

    /// The step's turn ended on an error: no report. The step failed, and
    /// the team holds.
    pub(super) fn fail_step(
        &mut self,
        at: usize,
        weave: usize,
        (item, step): (usize, usize),
        said: Option<&str>,
    ) {
        let running = &mut self.projects[at].teams.on[weave];
        let pane = running.work.items[item].steps[step].pane;
        let why = running.work.fail((item, step), said, now_ms());
        running.heard.retain(|(p, _)| *p != pane);
        running.stalled.retain(|p| *p != pane);
        self.hold(at, weave, Some((item, step)), &why);
    }

    /// Hold the team: nothing more is typed into its panes; one card says
    /// why, whatever else fails meanwhile.
    pub(super) fn hold(
        &mut self,
        at: usize,
        weave: usize,
        step: Option<(usize, usize)>,
        why: &str,
    ) {
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        if !running.held {
            running.held = true;
            let (item, ask, pane) = match step {
                Some((i, s)) => {
                    let st = &running.work.items[i].steps[s];
                    (Some(running.work.items[i].id.clone()), Some(st.id.clone()), Some(st.pane))
                }
                None => (None, None, running.lead),
            };
            let mut card = serde_json::json!({"kind": "failed", "item": item, "step": ask,
                                              "pane": pane, "why": one_line(why, EVIDENCE_CHARS)});
            card["id"] = card_id(running).into();
            card["at"] = now_ms().into();
            running.cards.push(card);
        }
        keep(&p.root, running);
    }

    /// The team goes on after a hold: its card goes, and each failed step
    /// not yet sent again goes again once, in the session that worked on it:
    /// its agent as it runs, or taken up again where it ended. One whose
    /// session cannot go on stays failed, and the lead is told.
    pub(super) fn go_on(&mut self, at: usize, weave: usize) {
        let running = &mut self.projects[at].teams.on[weave];
        running.held = false;
        running.cards.retain(|c| c["kind"] != "failed");
        let steps = running.work.to_go_again();
        self.send_again(at, weave, steps);
        self.start_queued(at, weave);
    }

    /// Each of these steps goes again in the session that worked on it; the
    /// lead is told of one whose session cannot go on.
    pub(super) fn send_again(
        &mut self,
        at: usize,
        weave: usize,
        steps: Vec<(String, String, bool)>,
    ) {
        for (id, who, native) in steps {
            let pane = match native {
                true => Some(NATIVE),
                false => self.step_session(at, weave, &id),
            };
            let Some(new) = new_id() else { continue };
            let p = &mut self.projects[at];
            let running = &mut p.teams.on[weave];
            let Some(again) = running.work.go_again(&id, pane.map(|p| (p, new)), now_ms()) else {
                continue;
            };
            let (item, step, child, words) = match again {
                GoesAgain::Lost(tell_lead) => {
                    tell_all(&p.root, running, vec![tell_lead]);
                    continue;
                }
                GoesAgain::Sent { item, step, child, words } => (item, step, child, words),
            };
            if !native {
                let pane = pane.unwrap_or(GONE);
                running.heard.push((pane, std::time::Instant::now()));
                running.closed_idle.retain(|(a, ..)| *a != id);
                let mut send = typed_into(pane, running.team(), "");
                send.id = step;
                (send.what, send.payload) = (format!("weave {}: {who}", running.team()), words);
                // Kept before it goes, as any send.
                keep(&p.root, running);
                self.send_waiting(at, send);
                continue;
            }
            let file = step_file(&p.root, &running.name, &step);
            crate::kept::write_or_say(&file, String::from_utf8_lossy(&words));
            let line = spawn_line(&step, &file);
            let said = match child {
                Some(child) => format!(
                    "step {step} to {who} goes again. Its subagent {child} has the work so far: \
                     send it this line, so that it goes on from there: {line} If your app cannot, \
                     spawn {who} with the same line"
                ),
                None => format!("step {step} to {who} goes again: spawn it with: {line}"),
            };
            tell(&p.root, running, serde_json::Value::Null, item, said);
        }
        keep(&self.projects[at].root, &self.projects[at].teams.on[weave]);
    }

    /// The pane of the session that worked on this step, running: as it is,
    /// or taken up again where it ended.
    pub(super) fn step_session(&mut self, at: usize, weave: usize, step: &str) -> Option<u32> {
        let p = &self.projects[at];
        let running = &p.teams.on[weave];
        let s = running.work.items.iter().flat_map(|i| &i.steps).find(|s| s.id == step)?;
        if let Some(seat) = p.seat(s.pane) {
            return if seat.running { Some(s.pane) } else { self.resume_agent(at, s.pane) };
        }
        let (_, harness, session) = running.closed_idle.iter().find(|(id, ..)| id == step)?;
        let a = running.work.folder.step_taker(&s.agent)?.clone();
        if a.execution.harness != *harness {
            return None;
        }
        let (session, folder) = (session.clone(), work_folder(&p.root, &a));
        self.start_member(at, &a, Some(session), &folder)
    }

    /// The person's Resume of a held team by its name, or of one work item
    /// they stopped by its id.
    pub(super) fn resume_work(&mut self, at: usize, id: Option<&str>) -> Answer {
        let on = self.projects[at].teams.on.iter();
        let item = on.enumerate().find_map(|(w, r)| {
            let item = r.work.items.iter().find(|i| Some(i.id.as_str()) == id && !i.trial)?;
            Some((w, item.id.clone()))
        });
        match item {
            Some((weave, item)) => self.resume_item(at, weave, &item),
            None => self.resume_held(at, id),
        }
    }

    /// A stopped item goes on from where it stopped: its open steps in their
    /// own sessions, then what waited to go and what its lead was not told.
    pub(super) fn resume_item(&mut self, at: usize, weave: usize, item: &str) -> Answer {
        let running = &mut self.projects[at].teams.on[weave];
        if running.stopping {
            return Answer::No("stopping", "the team is stopping its work".into());
        }
        let Some(steps) = running.work.resume(item) else {
            return Answer::No("gone", "that work is not stopped".into());
        };
        let said = "The person resumes this item: it goes on from where it stopped. Its open \
                    steps go again by themselves, and their reports come to you. Read where it \
                    stands (weft weave), and go on with it.";
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        if running.work.folder.lead().is_some() {
            let said = format!("item {item}: {said}");
            tell(&p.root, running, serde_json::Value::Null, item.into(), said);
        }
        keep(&p.root, running);
        self.send_again(at, weave, steps);
        self.start_queued(at, weave);
        self.deliver(at, weave);
        self.tell_weaves(at);
        Answer::nothing()
    }

    /// The person's Resume on a held team.
    pub(super) fn resume_held(&mut self, at: usize, name: Option<&str>) -> Answer {
        let found = self.projects[at].teams.on.iter().position(|w| Some(w.name.as_str()) == name);
        let Some(weave) = found.filter(|&w| self.projects[at].teams.on[w].held) else {
            return Answer::No("gone", "that team is not held".into());
        };
        self.go_on(at, weave);
        // Held through a restart, it has no lead yet for the work it left.
        let running = &self.projects[at].teams.on[weave];
        let open = running.work.items.iter().any(|i| i.state.open());
        if running.lead.is_none() && running.work.folder.lead().is_some() && open {
            match self.begin_lead(at, weave) {
                true => {}
                false => self.lead_gone(at, weave),
            }
        }
        self.deliver(at, weave);
        self.tell_weaves(at);
        Answer::nothing()
    }

    /// The prompt the lead's pane received: its playbook, or the batch last
    /// typed into it.
    pub(super) fn lead_received(&mut self, at: usize, weave: usize, prompt: &str) {
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        if !running.received && prompt.trim() == running.prompt.trim() {
            running.received = true;
        } else if running.batch.as_deref().is_some_and(|b| b.trim() == prompt.trim()) {
            (running.batch, running.ran) = (None, true);
            for m in running.work.mail.iter_mut().filter(|m| m.state == MailState::Typed) {
                m.state = MailState::Received;
                append_mail(&p.root, &running.name, m);
            }
        } else {
            return;
        }
        keep(&p.root, running);
    }

    /// The person said this to the agent in this pane, if it leads a team.
    pub(in crate::server) fn lead_told(&mut self, at: usize, pane: u32, text: &str) {
        if let Some(running) = self.led_by(at, pane) {
            running.work.person_said(text, now_ms());
        }
    }

    /// The person took back a message that the agent in this pane never got.
    pub(in crate::server) fn lead_untold(
        &mut self,
        at: usize,
        pane: u32,
        m: &weft_core::queue::Message,
    ) {
        if let Some(running) = self.led_by(at, pane).filter(|_| !m.team) {
            running.work.person_took_back(&m.text);
        }
    }

    pub(super) fn led_by(&mut self, at: usize, pane: u32) -> Option<&mut Running> {
        self.projects[at].teams.on.iter_mut().find(|w| w.lead == Some(pane))
    }

    /// Typed to the lead in its app's own terminal, where Weft types nothing.
    /// One read from a file (`again`) may be told more than once.
    pub(super) fn lead_typed(&mut self, at: usize, weave: usize, prompt: &str, again: bool) {
        if !self.in_terminal(at, self.projects[at].teams.on[weave].lead) {
            return;
        }
        let work = &mut self.projects[at].teams.on[weave].work;
        let mut had = work.heard.iter().chain(work.items.iter().flat_map(|i| &i.asked));
        if !again || !had.any(|s| s.text == prompt.trim()) {
            work.person_said(prompt, now_ms());
        }
    }

    pub(in crate::server) fn in_terminal(&self, at: usize, pane: Option<u32>) -> bool {
        let mut agents = self.projects[at].roster.agents.iter();
        agents.any(|a| Some(a.pane) == pane && a.terminal().is_some())
    }

    /// In the lead's terminal, only what its conversation has as the person's
    /// is theirs: the app may put a prompt to itself.
    pub(super) fn keep_the_persons(&mut self, at: usize, weave: usize) {
        let running = &self.projects[at].teams.on[weave];
        let Some(lead) = running.lead.filter(|_| !running.work.heard.is_empty()) else { return };
        if !self.in_terminal(at, Some(lead)) {
            return;
        }
        let Answer::Ok(read) = self.conversation(at, lead, None, None).0 else { return };
        let items = read["conversation"]["items"].as_array();
        let theirs = items.into_iter().flatten().filter(|i| i["kind"] == "person");
        let theirs: Vec<&str> = theirs.filter_map(|i| i["text"].as_str()).map(str::trim).collect();
        let running = &mut self.projects[at].teams.on[weave];
        running.work.heard.retain(|s| theirs.contains(&s.text.as_str()));
    }

    /// The agent's turn ended: what it said last is a report to the lead,
    /// once per step. Its session ending after it is no second report: the
    /// final text the hook carried.
    pub(super) fn report(
        &mut self,
        at: usize,
        weave: usize,
        item: usize,
        step: usize,
        said: Option<&str>,
    ) {
        let running = &self.projects[at].teams.on[weave];
        let s = &running.work.items[item].steps[step];
        let (ask, agent, pane) = (s.id.clone(), s.who(), s.pane);
        if running.work.mail.iter().any(|m| m.step == ask) {
            return;
        }
        let said = said.filter(|s| !s.trim().is_empty()).map(str::to_string);
        let text = said.unwrap_or_else(|| "(it said nothing)".into());
        let written: Vec<String> = match &running.work.items[item].steps[step].plans {
            Some(before) => {
                let now = crate::ringframe::plans(&self.projects[at].root);
                now.into_iter().filter(|p| !before.contains(p)).collect()
            }
            _ => Vec::new(),
        };
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        let id = running.work.items[item].id.clone();
        // A plan is the lead's to build; a team of one's agent decided it by
        // writing it, so it is built.
        let alone = running.work.folder.lead().is_none();
        let mut builds = Vec::new();
        for plan in written {
            match alone {
                true => builds.push(plan),
                false => {
                    let said = format!(
                        "{agent} wrote the plan {plan} for item {id}. Read it, and build it once \
                         it is good: weft ask {agent} --after {id} --build {plan}; or send a \
                         follow-up step"
                    );
                    tell(&p.root, running, serde_json::Value::Null, id.clone(), said);
                }
            }
        }
        let found = &mut running.work.items[item];
        found.steps[step].state = found.steps[step].state.on_report();
        found.steps[step].reported_at = Some(now_ms());
        // A team of one has no lead to say an item is ready: its agent's
        // report is the item's end, unless the agent said so itself.
        let over = matches!(found.state, ItemState::Ready | ItemState::Done | ItemState::NotDone);
        let done =
            (alone && !over && builds.is_empty()).then(|| (found.id.clone(), said_of(&text)));
        let mail = Mail {
            id: String::new(),
            from: format!("agent:{agent}#{pane}"),
            item: found.id.clone(),
            step: ask,
            text,
            kind: MailKind::Report,
            state: MailState::Queued,
        };
        post(&p.root, running, mail);
        let stale = running.stale.contains(&pane);
        match stale {
            true => running.stale.retain(|p| *p != pane),
            false => running.idle.push((pane, std::time::Instant::now())),
        }
        keep(&p.root, running);
        if stale {
            self.close_agent(at, pane);
        }
        if let Some((item, said)) = done {
            let _ = self.ready((at, weave), &item, said, (Vec::new(), false));
        }
        for plan in builds {
            let build = Staged::new(
                &agent,
                Some(id.clone()),
                format!("Build {plan}."),
                Some(plan),
                now_ms(),
            );
            self.send_or_stage((at, weave), build, By::Trigger);
        }
        self.start_queued(at, weave);
    }

    /// The lead's turn ended. Each native step it knew of, whose agent it
    /// did not spawn in that turn and no subagent is on, is missed: told to
    /// it again the first time, taken back the second.
    pub(super) fn lead_turn_ended(&mut self, at: usize, weave: usize, said: Option<&str>) {
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        let set: Vec<String> = running.wakes.iter().map(|w| w.item.clone()).collect();
        let said = said.map(said_of).filter(|s| !s.is_empty());
        if !running.stopping
            && running.work.nothing_asked(said.as_deref(), &set, now_ms())
            && running.trial
        {
            self.round_tested(at, weave, said.as_deref().unwrap_or("it had nothing to do"));
        }
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        let (remind, late) = running.work.lead_turn_ended();
        for (item, ask, agent) in remind {
            let line = spawn_line(&ask, &step_file(&p.root, &running.name, &ask));
            let said = format!(
                "step {ask} to {agent} was not spawned, or its subagent never started: spawn it \
                 with: {line} Or take it back: weft unask {ask}"
            );
            tell(&p.root, running, serde_json::Value::Null, item, said);
        }
        keep(&p.root, running);
        for (item, ask, agent) in late {
            if !self.withdraw_native(at, weave, &ask, Step::unstarted) {
                continue;
            }
            let p = &mut self.projects[at];
            let running = &mut p.teams.on[weave];
            let said = format!("no subagent started step {ask} of {agent}: it is taken back");
            note(running, "not_started", Some(&item), Some(&agent), &said);
            let card = serde_json::json!({"kind": "not_started", "item": item, "step": ask});
            tell(&p.root, running, card, item, said);
            keep(&p.root, running);
        }
    }
}
