//! The subagents a lead or an agent starts in its own app.

use super::*;

/// Where a native step's words are kept, for its spawn to name.
pub(super) fn step_file(root: &Path, name: &str, ask: &str) -> PathBuf {
    root.join(".fab7/weft/weave").join(name).join("steps").join(format!("{ask}.md"))
}

/// The step a spawn line names, by its shape: `Weft step <id>:`.
pub(super) fn spawn_names(prompt: &str) -> Option<String> {
    let rest = prompt.split("Weft step ").nth(1)?;
    let id: String =
        rest.chars().take_while(|c| c.is_ascii_alphanumeric() || "_-".contains(*c)).collect();
    (!id.is_empty() && rest[id.len()..].starts_with(':')).then_some(id)
}

/// What the lead spawns a native agent with: its step, by its file.
pub(super) fn spawn_line(ask: &str, file: &Path) -> String {
    format!("Weft step {ask}: read {} and do what it says. It is your whole step.", file.display())
}

impl Session {
    /// The lead's spawn of a native agent with no step's line: the agent's
    /// oldest step not yet proven is what it was spawned for, and its words
    /// are that step's or they are not.
    pub(super) fn native_unnamed(&mut self, at: usize, sent: &weft_core::signal::Sent) {
        let (Some(pane), Some(agent)) = (sent.pane, sent.agent.as_deref()) else { return };
        let Some(running) = self.projects[at].teams.on.iter().find(|w| w.lead == Some(pane)) else {
            return;
        };
        let mut steps = running.work.items.iter().flat_map(|i| &i.steps);
        let step =
            steps.find(|s| s.pane == NATIVE && s.agent == agent && s.state == StepState::Sending);
        let Some((id, words)) = step.and_then(|s| Some((s.id.clone(), s.typed.clone()?))) else {
            return;
        };
        self.weave_step_received(at, &id, Ok(crate::server::sends::received_whole(sent, &words)));
    }

    /// The lead's spawn of a native agent with a step's line, which names
    /// the step: that step, still unproven, is delivered. The line is Weft's
    /// and no prompt of a person, so RingFrame is not given it.
    pub(in crate::server) fn native_named(
        &mut self,
        at: usize,
        sent: &weft_core::signal::Sent,
    ) -> bool {
        if sent.forward.as_deref() != Some("native_spawn") {
            return false;
        }
        let (Some(pane), Some(prompt)) = (sent.pane, sent.prompt.as_deref()) else {
            return false;
        };
        let Some(w) = self.projects[at].teams.on.iter().position(|w| w.lead == Some(pane)) else {
            return false;
        };
        let running = &self.projects[at].teams.on[w];
        let mut steps = running.work.items.iter().flat_map(|i| &i.steps);
        let sending = |s: &&Step| s.pane == NATIVE && s.state == StepState::Sending;
        let Some(ask) = spawn_names(prompt) else {
            // A line the lead reworded, still naming its step.
            let named = steps.find(|s| sending(s) && prompt.contains(&s.id));
            let Some(ask) = named.map(|s| s.id.clone()) else {
                self.native_unnamed(at, sent);
                return false;
            };
            self.weave_step_received(at, &ask, Ok(true));
            return true;
        };
        // A step's line, whatever became of the step.
        let open = steps.any(|s| sending(&s) && s.id == ask);
        let back = running.work.taken_back.iter().position(|t| t.step.id == ask);
        if open || back.is_some_and(|k| self.bring_back(at, w, k).is_some()) {
            self.weave_step_received(at, &ask, Ok(true));
        }
        true
    }

    /// A native agent ended: what it said last is its step's report, the
    /// step its start bound to it, else its agent's oldest open one. It is
    /// recorded, and not typed to the lead, whose harness handed it over
    /// already.
    pub(super) fn native_reported(
        &mut self,
        at: usize,
        weave: usize,
        sent: &weft_core::signal::Sent,
        said: Option<&str>,
    ) {
        let Some((item, step)) = self.native_step_or_back(at, weave, sent) else {
            return;
        };
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        let mail = running.work.native_report((item, step), said, now_ms());
        let (item, text) = (mail.item.clone(), mail.text.clone());
        post(&p.root, running, mail);
        // Its own app keeps what it said: no session of the item's does.
        self.own_said(&item, Says { by: "agent", text: &text, asked: false });
        self.start_queued(at, weave);
    }

    /// A native agent's start, in the lead's hooks: its agent's oldest open
    /// step no sub-agent holds is this sub-agent's.
    pub(in crate::server) fn native_started(&mut self, at: usize, sent: &weft_core::signal::Sent) {
        let (Some(pane), Some(child)) = (sent.pane, sent.child.as_ref()) else { return };
        let Some(w) = self.projects[at].teams.on.iter().position(|w| w.lead == Some(pane)) else {
            return;
        };
        let child: String = child.chars().take(CHILD_CHARS).collect();
        let running = &self.projects[at].teams.on[w];
        let found = match running.work.started(sent.agent.as_deref()) {
            Some(Started::Step(i, s)) => Some((i, s)),
            Some(Started::TakenBack(k)) => self.bring_back(at, w, k),
            None => None,
        };
        if let Some((i, s)) = found {
            let p = &mut self.projects[at];
            let step = &mut p.teams.on[w].work.items[i].steps[s];
            (step.child, step.heard_at) = (Some(child), Some(std::time::Instant::now()));
            keep(&p.root, &p.teams.on[w]);
            self.tell_weaves(at);
        }
    }

    /// An agent's own subagent, in its pane, starts, works or ends: while
    /// one goes on, the agent's turn's end is no report.
    pub(in crate::server) fn own_subagent(&mut self, at: usize, sent: &weft_core::signal::Sent) {
        let (Some(pane), Some(child)) = (sent.pane, sent.child.as_deref()) else { return };
        let ended = matches!(sent.state.as_deref(), Some("turn_ended" | "ended"));
        let goes = match sent.forward.as_deref() {
            Some("native_report" | "native_stop") => false,
            Some("native_child") => !ended,
            _ if sent.started => true,
            _ => return,
        };
        for running in &mut self.projects[at].teams.on {
            if running.lead == Some(pane) || running.work.step_in(pane).is_none() {
                continue;
            }
            let known = running.own.iter().position(|o| o.pane == pane);
            let own = match known {
                Some(k) => &mut running.own[k],
                None => {
                    running.own.push(Own { pane, going: Vec::new(), over: false });
                    running.own.last_mut().expect("just pushed")
                }
            };
            let of = |c: &String| c.contains(child) || child.contains(c.as_str());
            if goes && !own.going.iter().any(of) {
                own.going.push(child.chars().take(CHILD_CHARS).collect());
            } else if !goes && own.going.iter().any(of) {
                own.going.retain(|c| !of(c));
            } else if !goes
                && own.going.len() == 1
                && sent.forward.as_deref() == Some("native_stop")
            {
                // A stop may name it by another name than its id.
                own.going.clear();
            }
        }
    }

    /// A subagent's hook in an agent's pane, not its lead's: that agent is
    /// at work through it, so its pane is heard. Nothing of the pane moves.
    pub(in crate::server) fn pane_child_heard(&mut self, at: usize, pane: u32) {
        for running in &mut self.projects[at].teams.on {
            if running.lead == Some(pane) || running.work.step_in(pane).is_none() {
                continue;
            }
            running.stalled.retain(|p| *p != pane);
            running.heard.retain(|(p, _)| *p != pane);
            running.heard.push((pane, std::time::Instant::now()));
        }
    }

    /// The item that the subagents of the lead in this pane work on, when
    /// they all work on one.
    pub(in crate::server) fn native_item_at(&self, at: usize, lead: u32) -> Option<String> {
        let weaves = self.projects[at].teams.on.iter().filter(|r| r.lead == Some(lead));
        let open = |i: &&Item| i.steps.iter().any(|s| s.pane == NATIVE && !s.ended());
        let mut items = weaves.flat_map(|r| &r.work.items).filter(open);
        let one = items.next()?.id.clone();
        items.next().is_none().then_some(one)
    }

    /// A native agent's own hook: how its step stands. It waits for the
    /// person, works again, or its turn failed; nothing of the lead's pane
    /// moves. In an agent's own pane, it is that agent heard.
    pub(in crate::server) fn native_heard(&mut self, at: usize, sent: &weft_core::signal::Sent) {
        if let Some(pane) = sent.pane {
            self.pane_child_heard(at, pane);
        }
        self.step_file_read(at, sent);
        let ended = matches!(sent.state.as_deref(), Some("turn_ended" | "ended"));
        let failed = ended && sent.outcome.as_deref() == Some("failed");
        for weave in 0..self.projects[at].teams.on.len() {
            if sent.pane.is_some() && self.projects[at].teams.on[weave].lead != sent.pane {
                continue;
            }
            let Some((item, step)) = self.native_step_or_back(at, weave, sent) else { continue };
            if failed {
                self.fail_step(at, weave, (item, step), None);
            } else {
                let p = &mut self.projects[at];
                let running = &mut p.teams.on[weave];
                let s = &mut running.work.items[item].steps[step];
                (s.heard_at, s.stalled) = (Some(std::time::Instant::now()), false);
                s.told.extend(
                    sent.said.clone().filter(|_| sent.forward.as_deref() == Some("native_said")),
                );
                match sent.state.as_deref() {
                    Some("waiting") => s.asks = true,
                    Some("working") => s.asks = false,
                    _ => {}
                }
                // The tie its hook may have made is kept.
                keep(&p.root, running);
            }
            self.tell_weaves(at);
            return;
        }
    }

    /// The lead spawned a subagent, whatever words its app shows. One of
    /// its native agents: that agent's unstarted step is not missed in this
    /// turn. Any other: the lead did work no agent of the team was asked,
    /// friction for the coach. A pane agent's own subagents are its own.
    pub(in crate::server) fn spawn_seen(&mut self, at: usize, sent: &weft_core::signal::Sent) {
        if sent.forward.as_deref() != Some("native_spawn") {
            return;
        }
        let Some(pane) = sent.pane else { return };
        let p = &mut self.projects[at];
        let Some(running) = p.teams.on.iter_mut().find(|w| w.lead == Some(pane)) else { return };
        let agent = sent.agent.as_deref().filter(|a| !a.is_empty());
        let ours =
            |a: &str| running.work.folder.agents.iter().any(|x| x.name == a && x.execution.native);
        match agent {
            Some(a) if ours(a) => {
                if !running.work.spawned.iter().any(|s| s == a) {
                    running.work.spawned.push(a.to_string());
                }
            }
            _ => {
                let what = agent.unwrap_or("of no type");
                let said = format!("the lead started a subagent {what}, no agent of the team");
                note(running, "outside_subagent", None, agent, &said);
                keep(&p.root, running);
            }
        }
    }

    /// The lead handing a subagent it started another prompt, or stopping
    /// it, as its harness's `native.follow` and `native.stop` say. From any
    /// other pane it is that agent's own subagent, and moves no team step.
    /// Either is never a prompt for RingFrame.
    pub(in crate::server) fn native_aimed(
        &mut self,
        at: usize,
        sent: &weft_core::signal::Sent,
    ) -> bool {
        let follow = match sent.forward.as_deref() {
            Some("native_follow") => true,
            Some("native_stop") => false,
            _ => return false,
        };
        let (Some(pane), Some(target)) = (sent.pane, sent.child.as_deref()) else { return true };
        let Some(w) = self.projects[at].teams.on.iter().position(|w| w.lead == Some(pane)) else {
            return true;
        };
        match follow {
            true => self.native_followed(at, w, target, sent.prompt.as_deref()),
            false => self.native_stopped(at, w, target),
        }
        true
    }

    /// A follow-up naming a step delivers it, tied to the subagent it went
    /// to; a hidden one ties that subagent to its agent's waiting step,
    /// unproven. Either is a spawn of its agent in the lead's turn.
    pub(super) fn native_followed(
        &mut self,
        at: usize,
        w: usize,
        target: &str,
        prompt: Option<&str>,
    ) {
        let (child, agent) = self.projects[at].teams.on[w].work.aimed(target);
        let named = prompt.and_then(|p| {
            let running = &self.projects[at].teams.on[w];
            let sending = |s: &&Step| s.pane == NATIVE && s.state == StepState::Sending;
            let mut steps = running.work.items.iter().flat_map(|i| &i.steps);
            spawn_names(p)
                .or_else(|| steps.find(|s| sending(s) && p.contains(&s.id)).map(|s| s.id.clone()))
        });
        if let Some(ask) = named.as_deref() {
            let running = &self.projects[at].teams.on[w];
            if let Some(k) = running.work.taken_back.iter().position(|t| t.step.id == ask) {
                self.bring_back(at, w, k);
            }
            self.weave_step_received(at, ask, Ok(true));
        }
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[w];
        let agent = agent.or_else(|| {
            let steps = running.work.items.iter().flat_map(|i| &i.steps);
            steps.into_iter().find(|s| Some(&s.id) == named.as_ref()).map(|s| s.agent.clone())
        });
        if let Some(a) = agent.as_ref().filter(|a| !running.work.spawned.contains(a)) {
            running.work.spawned.push(a.clone());
        }
        let mut steps = running.work.items.iter_mut().flat_map(|i| &mut i.steps);
        let step = match named.as_ref() {
            Some(ask) => steps.find(|s| &s.id == ask && s.native_open()),
            None if prompt.is_none() => steps
                .find(|s| s.native_open() && s.child.is_none() && Some(&s.agent) == agent.as_ref()),
            None => None,
        };
        if let (Some(step), Some(child)) = (step, child) {
            (step.child, step.heard_at, step.stalled) =
                (Some(child), Some(std::time::Instant::now()), false);
        }
        keep(&p.root, running);
        self.tell_weaves(at);
    }

    /// The lead stopped a subagent: the open step it was on is stopped, its
    /// agent free, the step waiting for it starts, and the lead is told.
    pub(super) fn native_stopped(&mut self, at: usize, w: usize, target: &str) {
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[w];
        let Some(tells) = running.work.native_stop(target) else { return };
        tell_all(&p.root, running, tells);
        keep(&p.root, running);
        self.start_queued(at, w);
        self.tell_weaves(at);
    }

    /// The lead's session ended, and its subagents with it: each native
    /// step still open is stopped, its agent free, and the lead told. What
    /// was taken back can no longer come late.
    pub(super) fn end_native(&mut self, at: usize, weave: usize, why: &str) {
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        let (tells, gone) = running.work.end_natives(why);
        for ask in gone {
            let _ = std::fs::remove_file(step_file(&p.root, &running.name, &ask));
        }
        if tells.is_empty() {
            return;
        }
        tell_all(&p.root, running, tells);
        keep(&p.root, running);
        self.start_queued(at, weave);
        self.tell_weaves(at);
    }
}
