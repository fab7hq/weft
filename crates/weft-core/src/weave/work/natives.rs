//! The steps a lead hands to its own app's subagents.

use super::*;

impl Work {
    /// Whether `agent` runs native and has a step open: it takes one at a time.
    pub fn native_at_work(&self, agent: &str) -> bool {
        let mut steps = self.items.iter().flat_map(|i| &i.steps);
        steps.any(|s| s.agent == agent && s.native_open())
    }

    /// The subagent a lead's follow-up or stop names, and its agent: the one a
    /// step is tied to whose id holds the target, else the agent of the team the
    /// target's last path part names, with the subagent tied to its newest step.
    pub fn aimed(&self, target: &str) -> (Option<String>, Option<String>) {
        let steps = || self.items.iter().flat_map(|i| &i.steps).filter(|s| s.pane == NATIVE);
        let tied = steps().rfind(|s| s.child.as_deref().is_some_and(|c| c.contains(target)));
        if let Some(s) = tied {
            return (s.child.clone(), Some(s.agent.clone()));
        }
        let name = target.trim_end_matches('/').rsplit('/').next().unwrap_or(target);
        let ours = self.folder.agents.iter().any(|a| a.name == name && a.execution.native);
        if !ours {
            return (None, None);
        }
        let child = steps().filter(|s| s.agent == name).rev().find_map(|s| s.child.clone());
        (child, Some(name.to_string()))
    }

    /// The open step of the native agent a sub-agent's hook is about: the one
    /// its start bound to it, else, when the hook names its agent, that agent's
    /// oldest open step no other sub-agent holds, bound to it now.
    pub fn native_step(&mut self, sent: &crate::signal::Sent) -> Option<(usize, usize)> {
        let id = sent.child.as_deref().filter(|c| !c.is_empty());
        let at = |test: &dyn Fn(&Step) -> bool| {
            self.items.iter().enumerate().find_map(|(i, item)| {
                item.steps.iter().position(|s| s.native_open() && test(s)).map(|s| (i, s))
            })
        };
        let bound = id.and_then(|id| at(&|s| s.child.as_deref().is_some_and(|c| c.contains(id))));
        // One tied to a step that is over comes late for that one, and is not the
        // step's that took its place.
        let steps = self.items.iter().flat_map(|i| &i.steps);
        let late = id.is_some_and(|id| {
            steps.clone().any(|s| {
                let tried = s.tried.iter().filter_map(|(_, child)| child.as_deref());
                s.child.as_deref().into_iter().chain(tried).any(|c| c.contains(id))
            })
        });
        let found = bound.or_else(|| {
            let agent = sent.agent.as_deref().filter(|_| !late)?;
            at(&|s| s.agent == agent && s.child.is_none())
        })?;
        let step = &mut self.items[found.0].steps[found.1];
        if step.child.is_none() {
            step.child = id.map(str::to_string);
        }
        Some(found)
    }

    /// Whether the step runs in its lead's session, wherever it ran before.
    pub(super) fn is_native(&self, step: &Step) -> bool {
        let agent = self.folder.agents.iter().find(|a| a.name == step.agent);
        step.pane == NATIVE || agent.is_some_and(|a| a.execution.native)
    }

    /// Take back the native step `ask` while it `may` be: the lost step it
    /// took the place of is lost again. A spawn on its way may still start it.
    pub fn withdraw(&mut self, ask: &str, may: fn(&Step) -> bool) -> bool {
        let found = self.items.iter().enumerate().find_map(|(i, item)| {
            Some((i, item.steps.iter().position(|s| s.id == ask && may(s))?))
        });
        let Some((i, s)) = found else { return false };
        let step = self.items[i].steps.remove(s);
        let item = self.items[i].id.clone();
        let whole = self.items[i].steps.is_empty().then(|| self.items.remove(i));
        let who = step.who();
        let on = self.items.iter_mut().find(|i| i.id == item);
        let before = on.and_then(|i| i.steps.iter_mut().rev().find(|s| s.who() == who));
        match before.filter(|s| s.replaced) {
            Some(lost) => lost.replaced = false,
            None => self.cancel(Some(&item), &who, NotAsked::Cancelled),
        }
        self.taken_back.push(TakenBack { item, whole, step });
        true
    }

    /// The `k`th step taken back came after all: where it stands now.
    pub fn bring_back(&mut self, k: usize) -> Option<((usize, usize), Vec<Tell>)> {
        let TakenBack { item, whole, mut step } = self.taken_back.remove(k);
        // Its item may have gone with a later step of it.
        let whole = whole.or_else(|| {
            self.taken_back.iter_mut().filter(|t| t.item == item).find_map(|t| t.whole.take())
        });
        step.missed = 0;
        // Its number may be another copy's by now.
        let on = self.items.iter().find(|x| x.id == item);
        if step.worker.is_some() && self.workers(on, &step.agent).contains(&step.worker) {
            step.worker = self.new_worker(on, &step.agent);
        }
        let (ask, agent) = (step.id.clone(), step.who());
        let i = match whole {
            Some(mut whole) => {
                whole.steps.push(step);
                self.items.push(whole);
                self.items.len() - 1
            }
            None => {
                let i = self.items.iter().position(|x| x.id == item)?;
                self.items[i].replace(&agent);
                self.items[i].steps.push(step);
                i
            }
        };
        let said =
            format!("step {ask} to {agent} was taken back, but its subagent came: it is back");
        Some(((i, self.items[i].steps.len() - 1), vec![Tell::lead(&item, said)]))
    }

    /// The lead's turn ended. A native step it knew of and did not spawn is
    /// named to it once, then is late: those to remind it of, and those late.
    pub fn lead_turn_ended(&mut self) -> (Vec<Named>, Vec<Named>) {
        // What came after the last step it asked is for the next.
        if let Some(asked) = self.asked_at.take() {
            self.heard.retain(|s| s.at > asked);
        }
        let spawned = std::mem::take(&mut self.spawned);
        let (mut remind, mut late) = (Vec::new(), Vec::new());
        for item in &mut self.items {
            for s in item.steps.iter_mut().filter(|s| s.unstarted()) {
                if spawned.contains(&s.agent) {
                    s.missed = 0;
                } else if !s.known {
                    s.known = true;
                } else {
                    s.missed += 1;
                    let at = (item.id.clone(), s.id.clone(), s.who());
                    if s.missed == 1 { remind.push(at) } else { late.push(at) }
                }
            }
        }
        (remind, late)
    }

    /// The lead's session ended, and its subagents with it: no native step
    /// reports, and none taken back comes. With the ids of those taken back.
    pub fn end_natives(&mut self, why: &str) -> (Vec<Tell>, Vec<String>) {
        let mut tells = Vec::new();
        for item in &mut self.items {
            for s in item.steps.iter_mut().filter(|s| s.native_open()) {
                (s.state, s.cause, s.asks) = (StepState::Stopped, Some(why.to_string()), false);
                let said = format!("step {} to {} is stopped: {why}", s.id, s.who());
                tells.push(Tell::lead(&item.id, said));
            }
        }
        self.spawned.clear();
        (tells, self.taken_back.drain(..).map(|gone| gone.step.id).collect())
    }

    /// The lead stopped the subagent `target` names: its step will not report.
    /// None when no open step is its.
    pub fn native_stop(&mut self, target: &str) -> Option<Vec<Tell>> {
        let (child, agent) = self.aimed(target);
        let on = |s: &Step| {
            s.native_open()
                && match &child {
                    Some(c) => s.child.as_ref() == Some(c),
                    None => Some(&s.agent) == agent.as_ref(),
                }
        };
        let mut items = self.items.iter().enumerate();
        let at = items.find_map(|(i, it)| Some((i, it.steps.iter().position(&on)?)))?;
        self.items[at.0].steps[at.1].asks = false;
        Some(self.stop_step(at, "its lead stopped its subagent"))
    }

    /// A native step's subagent ended: its report is what it told its lead by
    /// itself, else what it `said` last. The lead has it already.
    pub fn native_report(
        &mut self,
        (item, step): (usize, usize),
        said: Option<&str>,
        now: i64,
    ) -> Mail {
        let id = self.items[item].id.clone();
        let step = &mut self.items[item].steps[step];
        (step.state, step.reported_at, step.asks) = (step.state.on_report(), Some(now), false);
        let told = step.told.join("\n\n");
        let said = Some(told.as_str()).filter(|t| !t.trim().is_empty()).or(said);
        let text = said.filter(|s| !s.trim().is_empty()).unwrap_or("(it said nothing)");
        Mail {
            id: String::new(),
            from: format!("agent:{}", step.who()),
            item: id,
            step: step.id.clone(),
            text: text.into(),
            kind: MailKind::Report,
            state: MailState::Received,
        }
    }

    /// A subagent `child` ran the command `read`: the open step whose file it
    /// names is its, by its id.
    pub fn file_read(
        &mut self,
        read: &str,
        child: String,
        now: std::time::Instant,
    ) -> Option<String> {
        let named = |s: &Step| read.contains(&format!("steps/{}.md", s.id));
        let mut steps = self.items.iter_mut().flat_map(|i| &mut i.steps);
        let step = steps.find(|s| s.native_open() && named(s))?;
        if step.child.is_none() {
            (step.child, step.heard_at) = (Some(child), Some(now));
        }
        Some(step.id.clone())
    }

    /// The native steps whose subagent has said nothing for `after`, each
    /// once until it is heard again.
    pub fn quiet_natives(
        &mut self,
        now: std::time::Instant,
        after: std::time::Duration,
    ) -> Vec<Named> {
        let mut quiet = Vec::new();
        for item in &mut self.items {
            for s in item.steps.iter_mut().filter(|s| s.native_open() && !s.stalled) {
                if s.heard_at.is_some_and(|h| now.duration_since(h) >= after) {
                    s.stalled = true;
                    item.stalls += 1;
                    quiet.push((item.id.clone(), s.id.clone(), s.who()));
                }
            }
        }
        quiet
    }
}
