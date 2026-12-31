//! A pane that stalls, asks, exits or is no longer needed, and a team whose
//! folder changed under it.

use super::*;

/// How long an agent pane may sit idle before it closes.
pub(super) const IDLE_CLOSE: std::time::Duration = std::time::Duration::from_secs(10 * 60);

pub(super) fn idle_close() -> std::time::Duration {
    #[cfg(test)]
    if let Some(ms) = std::env::var("WEFT_TEST_IDLE_MS").ok().and_then(|ms| ms.parse().ok()) {
        return std::time::Duration::from_millis(ms);
    }
    IDLE_CLOSE
}

/// The idle panes to close now: idle for [`IDLE_CLOSE`], and not typed in.
pub(super) fn idle_to_close(
    idle: &[(u32, std::time::Instant)],
    typed_in: &[u32],
    now: std::time::Instant,
) -> Vec<u32> {
    let due = |since: &std::time::Instant| now.duration_since(*since) >= idle_close();
    idle.iter().filter(|(p, since)| due(since) && !typed_in.contains(p)).map(|(p, _)| *p).collect()
}

impl Session {
    /// Close each weave's agent panes idle for [`IDLE_CLOSE`], but those the
    /// person typed in: their conversations stay resumable. One whose command
    /// still runs is not idle: closing it would end the command.
    pub(in crate::server) fn close_idle_weave_panes(&mut self, at: usize) {
        let now = std::time::Instant::now();
        let mut closing = Vec::new();
        let p = &mut self.projects[at];
        let idle = p.teams.on.iter().flat_map(|w| &w.idle).map(|(pane, _)| *pane);
        let seats: Vec<_> = idle.filter_map(|pane| Some((pane, p.seat(pane)?))).collect();
        let left = |pane| seats.iter().any(|(p, s)| *p == pane && s.left);
        for running in &mut p.teams.on {
            running.idle.iter_mut().filter(|(p, _)| left(*p)).for_each(|(_, since)| *since = now);
            let idle = idle_to_close(&running.idle, &running.typed_in, now);
            running.idle.retain(|(p, _)| !idle.contains(p));
            for &pane in &idle {
                let seat = seats.iter().find(|(p, _)| *p == pane).map(|(_, s)| s);
                if let Some(seat) = seat
                    && let Some(session) = &seat.session
                {
                    let (harness, session) = (seat.harness.clone(), session.clone());
                    for ask in running.work.asks_in(pane) {
                        running.closed_idle.push((ask, harness.clone(), session.clone()));
                    }
                }
            }
            closing.extend(idle);
        }
        for pane in closing {
            self.close_agent(at, pane);
        }
    }

    /// An agent whose step has had no hook for `limits.silent_after` is told
    /// to the lead, or to the person with no lead; nothing is typed into it.
    /// Its last words are no report: the lead, or the person, decides.
    pub(in crate::server) fn find_stalls(&mut self, at: usize) {
        let now = std::time::Instant::now();
        let p = &mut self.projects[at];
        for running in &mut p.teams.on {
            let after = running.work.folder.team.limits.silent_after;
            // A native agent's subagent, tied to its step, heard as a pane is.
            let quiet = running.work.quiet_natives(now, after);
            for (item, step, agent) in quiet {
                let said = format!(
                    "the native agent {agent} has said nothing for {} min on step {step}",
                    after.as_secs() / 60
                );
                note(running, "stall", Some(&item), Some(&agent), &said);
                let card = serde_json::json!({"kind": "stalled", "item": item, "step": step});
                tell(&p.root, running, card, item, said);
                keep(&p.root, running);
            }
            // A pane whose step closed works on nothing: it is no longer
            // heard, whatever it said after.
            let closed = |pane: u32| {
                running.work.step_in(pane).is_none_or(|(i, s)| {
                    let s = &running.work.items[i].steps[s];
                    s.ended() || s.reported_at.is_some()
                })
            };
            let gone: Vec<u32> =
                running.heard.iter().map(|(p, _)| *p).filter(|p| closed(*p)).collect();
            running.heard.retain(|(p, _)| !gone.contains(p));
            for pane in stalled(&running.heard, &running.stalled, after, now) {
                running.stalled.push(pane);
                let Some((item, step)) = running.work.step_in(pane) else { continue };
                running.work.items[item].stalls += 1;
                let agent = running.work.items[item].steps[step].agent.clone();
                let (item, step) = (
                    running.work.items[item].id.clone(),
                    running.work.items[item].steps[step].id.clone(),
                );
                let mut said = format!(
                    "the agent in pane {pane} has said nothing for {} min on step {step}",
                    after.as_secs() / 60
                );
                // Its subagent may have ended unseen: it holds no later turn.
                let mut own = running.own.iter_mut().filter(|o| o.pane == pane);
                if let Some(own) = own.find(|o| o.over) {
                    said += match own.going.is_empty() {
                        true => {
                            "; its turn ended before its own subagents did, with no report since"
                        }
                        false => "; its turn ended while a subagent of its own was still running",
                    };
                    own.going.clear();
                    own.over = false;
                }
                note(running, "stall", Some(&item), Some(&agent), &said);
                let card = serde_json::json!({"kind": "stalled", "item": item, "step": step, "pane": pane});
                tell(&p.root, running, card, item, said);
                keep(&p.root, running);
            }
        }
    }

    /// Each team's agent whose app asks its person (a question, a
    /// permission, a dialog of its own) is on the team's Needs you while it
    /// asks, whether or not the team has a lead: only the person can answer.
    pub(in crate::server) fn find_asking(&mut self, at: usize) {
        for weave in 0..self.projects[at].teams.on.len() {
            let running = &self.projects[at].teams.on[weave];
            let lead = running.work.folder.lead().map(|a| a.name.clone());
            let mut panes: Vec<(u32, String, String, String)> = running
                .lead
                .into_iter()
                .filter_map(|p| Some((p, lead.clone()?, String::new(), String::new())))
                .collect();
            // Each agent pane's newest step, while it is open.
            let mut newest: Vec<(&Item, &Step)> = Vec::new();
            for item in &running.work.items {
                for step in &item.steps {
                    newest.retain(|(_, s)| s.pane != step.pane || s.sent_at > step.sent_at);
                    if !newest.iter().any(|(_, s)| s.pane == step.pane) {
                        newest.push((item, step));
                    }
                }
            }
            for (item, step) in newest.into_iter().filter(|(_, s)| !s.ended()) {
                if !panes.iter().any(|(p, ..)| *p == step.pane) {
                    panes.push((step.pane, step.agent.clone(), item.id.clone(), step.id.clone()));
                }
            }
            let asking: Vec<_> = panes
                .into_iter()
                .filter(|(p, ..)| self.pane_state(at, *p) == Some(Turn::Waiting))
                .collect();
            let root = self.projects[at].root.clone();
            let running = &mut self.projects[at].teams.on[weave];
            let shown =
                |c: &serde_json::Value, pane: u32| c["kind"] == "asks_you" && c["pane"] == pane;
            let before = running.cards.len();
            running
                .cards
                .retain(|c| c["kind"] != "asks_you" || asking.iter().any(|(p, ..)| shown(c, *p)));
            let mut changed = running.cards.len() != before;
            for (pane, agent, item, step) in asking {
                if running.cards.iter().any(|c| shown(c, pane)) {
                    continue;
                }
                // The lead's own app asks: no item, no step.
                let some = |t: String| (!t.is_empty()).then_some(t);
                let id = card_id(running);
                running
                    .cards
                    .push(serde_json::json!({"kind": "asks_you", "id": id, "at": now_ms(),
                    "agent": agent, "pane": pane, "item": some(item), "step": some(step)}));
                changed = true;
            }
            if changed {
                keep(&root, running);
            }
        }
    }

    /// A pane exited. Each agent of an item, and each copy of one, restarts
    /// once, resuming its session in its repo, and its step is typed there
    /// only when it never was; a second exit ends its step, and the lead and
    /// the person are told. A lead restarts once with its playbook and the weave's state.
    /// The person ended an agent: its team's lead or coach is gone as one
    /// that ended by itself is. A step of its own was stopped with it.
    pub(in crate::server) fn weave_pane_ended(&mut self, at: usize, pane: u32) {
        let whole = |r: &Running| [r.lead, r.coach.pane].contains(&Some(pane));
        if self.projects[at].teams.on.iter().any(whole) {
            self.weave_pane_exited(at, pane);
        }
    }

    pub(in crate::server) fn weave_pane_exited(&mut self, at: usize, pane: u32) {
        self.making_exited(at, pane);
        for weave in 0..self.projects[at].teams.on.len() {
            let running = &self.projects[at].teams.on[weave];
            // The coach exited: its round is over, and the next starts anew.
            if running.coach.pane == Some(pane) {
                let p = &mut self.projects[at];
                let running = &mut p.teams.on[weave];
                running.coach.pane = None;
                keep(&p.root, running);
                if running.coach.round {
                    self.coach_over(at, weave);
                }
                return;
            }
            if running.lead == Some(pane) {
                self.heal_lead(at, weave);
                return;
            }
            if let Some((item, _)) = running.work.step_in(pane) {
                self.heal_agent(at, weave, item, pane);
                return;
            }
        }
    }

    pub(super) fn heal_agent(&mut self, at: usize, weave: usize, item: usize, pane: u32) {
        let p = &self.projects[at];
        let running = &p.teams.on[weave];
        let id = running.work.items[item].id.clone();
        if p.seat(pane).is_none() {
            return;
        }
        let last = self.last_error(at, pane);
        let step = running.work.items[item].steps.iter().rev().find(|s| s.pane == pane);
        let who = step.map(Step::who).unwrap_or_default();
        let key = format!("{id}/{who}");
        let healed = running.heals.get(&key).copied().unwrap_or(0);
        let Some(unsent) = step
            .map(|s| s.typed.clone().filter(|_| s.state.unarrived()).map(|t| (s.id.clone(), t)))
        else {
            return;
        };
        // What it was handed and never signed for waits for the person.
        let restarted = match healed {
            0 => self.resume_agent(at, pane),
            _ => None,
        };
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        let Some(new) = restarted else {
            running.work.exited.push(pane);
            running.heard.retain(|(p, _)| *p != pane);
            for s in
                running.work.items[item].steps.iter_mut().filter(|s| s.pane == pane && !s.ended())
            {
                (s.state, s.cause) = (StepState::Stopped, Some("its app exited twice".into()));
            }
            let said = format!(
                "the agent in pane {pane} exited again: {who} on item {id} was not restarted and \
                 its step is stopped. Ask {who} again on the item, or go on without it; what it showed last:\n{last}"
            );
            let mut card =
                serde_json::json!({"kind": "exited", "item": id, "pane": pane, "last": last});
            // The person is told too, whoever leads.
            if running.lead.is_some() {
                (card["id"], card["at"]) = (card_id(running).into(), now_ms().into());
                running.cards.push(card.take());
            }
            tell(&p.root, running, card, id, said);
            keep(&p.root, running);
            self.start_queued(at, weave);
            return;
        };
        *running.heals.entry(key).or_default() += 1;
        for s in running.work.items[item].steps.iter_mut().filter(|s| s.pane == pane) {
            s.pane = new;
        }
        keep(&p.root, running);
        if let Some((id, payload)) = unsent.filter(|_| new != pane) {
            let mut send = typed_into(new, "", "");
            (send.payload, send.id) = (payload, id);
            self.send_waiting(at, send);
        }
    }

    pub(super) fn heal_lead(&mut self, at: usize, weave: usize) {
        self.end_native(at, weave, "its lead's session ended");
        let running = &self.projects[at].teams.on[weave];
        let Some(lead) = running.work.folder.lead().cloned() else { return };
        let root = self.projects[at].root.clone();
        let restarted = match running.lead_heals {
            0 => self.start_member(at, &lead, None, &root),
            _ => None,
        };
        let Some(pane) = restarted else { return self.lead_gone(at, weave) };
        self.projects[at].teams.on[weave].lead_heals += 1;
        self.type_new_lead(at, weave, pane, "You were restarted.");
    }

    /// A new lead's pane, typed its playbook and the weave's state.
    pub(super) fn type_new_lead(&mut self, at: usize, weave: usize, pane: u32, why: &str) {
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        let snapshot = serde_json::to_string_pretty(&state_value(running.team(), Some(running)))
            .unwrap_or_default();
        let prompt = format!(
            "{}\n\n{why} The weave's state now (weft weave):\n{snapshot}",
            lead_prompt(&running.work.folder, &p.known.harnesses)
        );
        (running.lead, running.prompt, running.received, running.batch) =
            (Some(pane), prompt.clone(), false, None);
        let name = running.name.clone();
        keep(&p.root, running);
        self.send_waiting(at, typed_into(pane, &name, &prompt));
    }

    /// The lead is idle and a change replaced its prompt: a new lead takes
    /// over, and the old one's pane closes. It holds no work: the weave's
    /// state is all a lead knows.
    pub(super) fn replace_lead(&mut self, at: usize, weave: usize, old: u32) {
        let running = &self.projects[at].teams.on[weave];
        let Some(lead) = running.work.folder.lead().cloned() else { return };
        let root = self.projects[at].root.clone();
        let started = self.start_member(at, &lead, None, &root);
        let running = &mut self.projects[at].teams.on[weave];
        running.replace_lead = false;
        // Not started: the old lead goes on, its mail with it.
        let Some(pane) = started else { return self.deliver(at, weave) };
        self.type_new_lead(at, weave, pane, "The team was changed.");
        self.close_agent(at, old);
    }

    /// The running team goes on as `read` says: a trigger whose times changed
    /// starts its period again, and the others keep theirs.
    pub(in crate::server) fn take_folder(&mut self, at: usize, weave: usize, read: Folder) {
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        (running.next, running.last, running.failing) = weft_core::weave::carry_schedule(
            &running.work.folder.team.on,
            &read.team.on,
            (&running.next, &running.last, &running.failing),
        );
        let old = std::mem::replace(&mut running.work.folder, read);
        keep(&p.root, running);
        self.reload(at, weave, &old);
    }

    /// A change to a running team's folder (a Save, an applied proposal)
    /// reloads it: the lead is replaced at its next idle when its prompt
    /// changed; an agent's pane whose prompt changed closes after its step,
    /// at once when idle, and is never resumed; the queue is looked at again.
    pub(super) fn reload(&mut self, at: usize, weave: usize, old: &Folder) {
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        let new = &running.work.folder;
        let changed = lead_prompt(old, &p.known.harnesses) != lead_prompt(new, &p.known.harnesses);
        running.replace_lead |= running.lead.is_some() && changed;
        let agent = |f: &'_ Folder, name: &str| f.agents.iter().find(|a| a.name == name).cloned();
        let changed =
            |name: &str| need_of(old) != need_of(new) || agent(old, name) != agent(new, name);
        let (mut closing, mut theirs) = (Vec::new(), Vec::new());
        for item in &running.work.items {
            // A native agent's step goes on in the lead's session.
            let theirs_now = |s: &&Step| changed(&s.agent) && s.pane != NATIVE;
            for step in item.steps.iter().filter(theirs_now) {
                let pane = step.pane;
                theirs.push(step.id.clone());
                if running.idle.iter().any(|(p, _)| *p == pane) {
                    closing.push(pane);
                } else if !step.ended() && !running.stale.contains(&pane) {
                    running.stale.push(pane);
                }
            }
        }
        running.idle.retain(|(p, _)| !closing.contains(p));
        running.closed_idle.retain(|(a, ..)| !theirs.contains(a));
        keep(&self.projects[at].root, &self.projects[at].teams.on[weave]);
        for pane in closing {
            self.close_agent(at, pane);
        }
        self.start_queued(at, weave);
        self.deliver(at, weave);
    }

    /// The person typed in a pane: if a weave's agent runs there, it is never
    /// closed for being idle.
    /// The person typing in an agent's pane is also something that went
    /// wrong: the team did not do it on its own.
    pub(in crate::server) fn weave_typed_in(&mut self, at: usize, pane: u32) {
        let p = &mut self.projects[at];
        for running in &mut p.teams.on {
            let Some((item, step)) = running.work.step_in(pane) else { continue };
            if !running.typed_in.contains(&pane) {
                running.typed_in.push(pane);
                let (id, agent) = (
                    running.work.items[item].id.clone(),
                    running.work.items[item].steps[step].agent.clone(),
                );
                note(running, "typed", Some(&id), Some(&agent), "the person typed in its pane");
                keep(&p.root, running);
            }
        }
    }
}
