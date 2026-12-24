//! What a team was asked, how each part of it stands, and the rules of it:
//! who may be asked what, what waits for what, and what keeps a run from
//! being done. A run as data: it reads no clock and starts nothing.

use serde_json::{Value, json};

use super::state::{ItemState, MailKind, MailState, NotAsked, StepState, Waits, Woke};
use super::{Agent, Folder};

/// A team's work: its folder as it read at the start, what it was asked, and
/// what waits.
pub struct Work {
    pub folder: Folder,
    /// Its work items, oldest first.
    pub items: Vec<Item>,
    /// Every message for the lead, oldest first.
    pub mail: Vec<Mail>,
    /// Steps the gate put in front of the person, oldest first.
    pub staged: Vec<Staged>,
    /// Steps waiting for a working agent to end, oldest first.
    pub queued: Vec<Staged>,
    /// Agent panes that exited a second time and were not restarted.
    pub exited: Vec<u32>,
}

/// A lead's step the gate stopped for the person's Send.
#[derive(Clone)]
pub struct Staged {
    pub id: String,
    /// When the lead asked it, in milliseconds.
    pub at: i64,
    pub agent: String,
    /// Which of the agent's copies on the item it is for ([`Step::worker`]).
    pub worker: Option<u32>,
    /// The item it would be a step of; none for new work.
    pub item: Option<String>,
    pub from: Option<String>,
    pub text: String,
    /// The plan it builds, for a Build.
    pub build: Option<String>,
    /// Which bound stopped it ([`crate::weave::Gate`]).
    pub why: Waits,
    /// The person changed its words.
    pub edited: bool,
    /// The person read it (the bell's Notifications): it no longer counts.
    pub read: bool,
    /// What woke a team of one agent for it; none for a step a lead asked.
    pub woke: Option<Woke>,
}

/// A message for the lead: an agent's report, kept whole, typed trimmed; or
/// a trigger's words.
pub struct Mail {
    pub id: String,
    /// `report`, `trigger` or `watch`.
    pub kind: MailKind,
    /// `agent:<name>#<pane>`.
    pub from: String,
    pub item: String,
    pub step: String,
    pub text: String,
    /// `queued`, `typed`, then `received` once the lead's pane reports the
    /// batch it was in.
    pub state: MailState,
}

/// A work item: the unit of work its root step starts.
#[derive(Default)]
pub struct Item {
    /// Weft's own, given before its first step is sent; a run from before
    /// had its first Ask's.
    pub id: String,
    /// When it started, in milliseconds.
    pub at: i64,
    /// What the team learned from its Seal, applied by Weft.
    pub learned: Option<String>,
    pub from: Option<String>,
    /// Oldest first; each `follows` the one before.
    pub steps: Vec<Step>,
    /// `open`, `working` once a step arrived; `done` once the lead says so
    /// and nothing it was asked is left, `not_done` when it ends without
    /// what it was for, `stopped` when the person stopped its run. `ready`
    /// and `sealed` are a run's from before.
    pub state: ItemState,
    /// What it was to be asked and never got, until another step to that
    /// agent takes its place: `{agent, why}`, `why` being `cancelled` or
    /// `over_limit`.
    pub cancelled: Vec<serde_json::Value>,
    /// The agents its lead ended it without, in so many words.
    pub without: Vec<String>,
    /// What the person changed of its steps, in plain words, oldest first.
    pub by_person: Vec<String>,
    /// How many times one of its agents went silent.
    pub stalls: usize,
    /// Started in a test round: it has no Eval or Seal.
    pub trial: bool,
    /// What its lead last decided of it, in its own first line; in a team
    /// of one, what its agent said it decided.
    pub said: Option<String>,
    /// When it was said ready or done, in milliseconds.
    pub ready_at: Option<i64>,
}

impl Item {
    /// What it is called: its first step's words, else what was said of it.
    pub fn title(&self) -> Option<&str> {
        let first = self.steps.first().map(|s| s.title.as_str()).filter(|t| !t.is_empty());
        first.or(self.said.as_deref())
    }
}

/// A native step taken back, with its item when that went with it.
pub struct TakenBack {
    pub item: String,
    pub whole: Option<Item>,
    pub step: Step,
}

#[derive(Default)]
pub struct Step {
    /// Weft's own of this one send, a UUID; a run from before had its Ask's.
    pub id: String,
    /// Its sends before this one, each failed, by its id and the subagent it
    /// was tied to: what comes late for one is not this one's.
    pub tried: Vec<(String, Option<String>)>,
    /// The Ask RingFrame recorded it as.
    pub ask: Option<String>,
    /// Its words' first line.
    pub title: String,
    /// When each send of it that failed did, oldest first.
    pub failed_at: Vec<i64>,
    /// What a native agent sent its lead by itself, its report whatever it
    /// ends on.
    pub told: Vec<String>,
    pub agent: String,
    /// Which copy of the agent on its item, from 1, for an agent the team
    /// runs once for each of many: its steps are its own, in its own session.
    pub worker: Option<u32>,
    /// The agent's pane it was typed into.
    pub pane: u32,
    /// For a plan step, the plans held when it was sent: one held at its
    /// turn's end and not then is the plan it wrote.
    pub plans: Option<Vec<String>>,
    /// `sending`; then `delivered` once RingFrame says the pane received
    /// this Ask, `not_the_ask` when it received something else, or
    /// `unproven` when RingFrame could not say; `reported` at its turn's end
    /// once delivered; `failed` when its harness ended the turn on an error;
    /// `stopped` when the team stopped before it reported, or, for a native
    /// step, when its lead's session ended.
    pub state: StepState,
    /// The first line of its report, as kept for a run from before this one
    /// began: that report's mail is not read again.
    pub reply: Option<String>,
    /// Why it failed, in its harness's words.
    pub cause: Option<String>,
    /// What was typed for it, to type again once after it failed.
    pub typed: Option<Vec<u8>>,
    pub retried: bool,
    /// When it was typed and reported, in milliseconds.
    pub sent_at: Option<i64>,
    pub reported_at: Option<i64>,
    /// The open steps of its pane it superseded: its report answers them too.
    pub answers: Vec<String>,
    /// It is a `/goal`: a turn's end is no report while the goal goes on.
    pub goal: bool,
    /// A native agent's step: the sub-agent its start named, its id or a
    /// text that holds it; its own hooks and its end are this step's.
    pub child: Option<String>,
    /// A native agent's step whose sub-agent waits for the person.
    pub asks: bool,
    /// A native step the lead knows of: one turn of its has ended since.
    pub known: bool,
    /// The lead's turn ends since it knew of this native step with no
    /// spawn of its agent and no subagent on it.
    pub missed: u8,
    /// A native step's subagent last heard from, since it was tied.
    pub heard_at: Option<std::time::Instant>,
    /// That subagent was told stalled, until it is heard from again.
    pub stalled: bool,
    /// It ended with no report, and a later step took its place.
    pub replaced: bool,
    /// Its agent's session, `{"harness", "session"}`, kept from when it is
    /// known: what the step opens once its pane is gone.
    pub session: Option<serde_json::Value>,
}

impl Step {
    /// Who it is for, as its lead names it: `analyst`, or `analyst.2`.
    pub fn who(&self) -> String {
        called(&self.agent, self.worker)
    }
}

impl Staged {
    /// A step not yet sent: what waits on nobody's bound.
    pub fn new(
        agent: &str,
        item: Option<String>,
        text: String,
        build: Option<String>,
        now: i64,
    ) -> Self {
        Self {
            id: String::new(),
            at: now,
            agent: agent.into(),
            worker: None,
            item,
            from: None,
            text,
            build,
            why: Waits::Unknown,
            edited: false,
            read: false,
            woke: None,
        }
    }

    /// As [`Step::who`].
    pub fn who(&self) -> String {
        called(&self.agent, self.worker)
    }
}

pub fn called(agent: &str, worker: Option<u32>) -> String {
    worker.map_or_else(|| agent.to_string(), |n| format!("{agent}.{n}"))
}

/// The pane of a step from an earlier run: gone, and never one running now.
pub const GONE: u32 = u32::MAX;

/// The pane of a native agent's step: it runs in the lead's session, in no
/// pane of its own.
pub const NATIVE: u32 = u32::MAX - 1;

impl Step {
    /// A native step its spawn has not started: no subagent proved it, started
    /// on it or was heard on it.
    pub fn not_started(&self) -> bool {
        self.pane == NATIVE
            && self.state == StepState::Sending
            && self.child.is_none()
            && self.reported_at.is_none()
    }

    /// A native step no subagent is on yet, its spawn seen or not.
    pub fn unstarted(&self) -> bool {
        self.pane == NATIVE
            && self.child.is_none()
            && self.reported_at.is_none()
            && matches!(self.state, StepState::Sending | StepState::Delivered)
    }

    /// Whether a step is over: reported, superseded, received as other words,
    /// failed, stopped, or its pane gone (it will never report).
    pub fn ended(&self) -> bool {
        self.state.ended() || self.pane == GONE
    }

    /// A native agent's step until its end reports: its subagent works on
    /// whatever words it was handed, proven or not.
    pub fn native_open(&self) -> bool {
        self.pane == NATIVE
            && self.reported_at.is_none()
            && matches!(
                self.state,
                StepState::Sending
                    | StepState::Delivered
                    | StepState::Unproven
                    | StepState::NotTheAsk
            )
    }

    /// Whether a step ended with no report, and none took its place.
    pub fn lost(&self) -> bool {
        !self.replaced
            && (self.state.lost() || self.state == StepState::Unknown)
            && !self.native_open()
    }
}

impl Item {
    /// A step to `who` takes the place of one that will not come, if any: the
    /// pane of the lost step it replaces.
    pub fn replace(&mut self, who: &str) -> Option<u32> {
        if let Some(i) = self.cancelled.iter().position(|c| c["agent"] == who) {
            self.cancelled.remove(i);
            return None;
        }
        let s = self.steps.iter_mut().find(|s| s.who() == who && s.lost())?;
        s.replaced = true;
        Some(s.pane)
    }
}

impl Folder {
    /// The agent `name` is, and which copy of it when it names one: `analyst`,
    /// `analyst.2`.
    pub fn worker_named(&self, name: &str) -> Option<(&Agent, Option<u32>)> {
        if let Some(a) = self.step_taker(name) {
            return Some((a, None));
        }
        let (agent, n) = name.rsplit_once('.')?;
        Some((self.step_taker(agent)?, Some(n.parse().ok()?)))
    }

    /// An agent of the weave that takes steps: any but its lead.
    pub fn step_taker(&self, agent: &str) -> Option<&Agent> {
        self.takers().find(|a| a.name == agent)
    }
}

impl Work {
    /// The steps typed into a pane.
    pub fn asks_in(&self, pane: u32) -> Vec<String> {
        let steps = self.items.iter().flat_map(|i| &i.steps);
        steps.filter(|s| s.pane == pane).map(|s| s.id.clone()).collect()
    }

    /// Whether the item's newest step of `who` is still open: its pane works
    /// on it.
    pub fn busy(&self, item: Option<&String>, who: &str) -> bool {
        let item = self.items.iter().find(|i| Some(&i.id) == item);
        item.and_then(|i| i.steps.iter().rev().find(|s| s.who() == who)).is_some_and(|s| !s.ended())
    }

    /// The copies of `agent` an item has: with a step, or one still to go.
    pub fn workers(&self, item: Option<&Item>, agent: &str) -> Vec<Option<u32>> {
        let Some(item) = item else { return Vec::new() };
        let to_go = self.queued.iter().chain(&self.staged);
        let to_go = to_go.filter(|q| q.item.as_ref() == Some(&item.id) && q.agent == agent);
        let steps = item.steps.iter().filter(|s| s.agent == agent).map(|s| s.worker);
        let mut all: Vec<_> = steps.chain(to_go.map(|q| q.worker)).flatten().map(Some).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// The number of a new copy of `agent` on `item`, for one the team runs once
    /// for each of many.
    pub fn new_worker(&self, item: Option<&Item>, agent: &str) -> Option<u32> {
        let last = self.workers(item, agent).into_iter().flatten().max();
        self.for_each(agent).then(|| last.unwrap_or(0) + 1)
    }

    /// The agents a step to `agent` comes after whose step ended with no report
    /// and was not asked again: whether it goes without them is the person's.
    pub fn lost_before(&self, item: &Item, agent: &str) -> Vec<String> {
        let steps = self.folder.team.steps();
        let Some(step) = steps.iter().find(|s| s.agent == agent) else { return Vec::new() };
        let lost = item.steps.iter().filter(|s| step.after.contains(&s.agent) && s.lost());
        lost.map(Step::who).collect()
    }

    /// A step in front of the person whose earlier steps are at work again waits
    /// for them, and one held for a lost step that was made good goes on.
    pub fn hold_staged(&mut self) {
        for s in std::mem::take(&mut self.staged) {
            let item = self.items.iter().find(|i| Some(&i.id) == s.item.as_ref());
            let held = matches!(self.after_steps(item, &s.agent), super::Wait::Held(_));
            let made_good = s.why == Waits::Lost
                && item.is_some_and(|i| self.lost_before(i, &s.agent).is_empty());
            match item.is_some() && (held || made_good) {
                true => self.queued.push(Staged { why: Waits::After, ..s }),
                false => self.staged.push(s),
            }
        }
    }

    /// Whether a step to `agent` on `item` (none: new work) may go by the
    /// team's steps: every copy of the steps it comes after is over, and none
    /// is still to go.
    pub fn after_steps(&self, item: Option<&Item>, agent: &str) -> super::Wait {
        let steps = item.into_iter().flat_map(|i| &i.steps).map(|s| (s.agent.as_str(), s.ended()));
        let to_go = self.queued.iter().chain(&self.staged);
        let to_go = to_go.filter(|q| q.item.is_some() && q.item.as_ref() == item.map(|i| &i.id));
        let done: Vec<(&str, bool)> =
            steps.chain(to_go.map(|q| (q.agent.as_str(), false))).collect();
        super::waits(&self.folder.team, agent, &done)
    }

    /// An item's steps as its limit counts them: sent, and queued.
    pub fn steps_of(&self, item: &Item) -> usize {
        let queued = self.queued.iter().filter(|q| q.item.as_ref() == Some(&item.id)).count();
        item.steps.len() + queued
    }

    /// Why a step on `item` was refused: its limit, and what the lead may do.
    pub fn over_limit(&self, item: &Item) -> String {
        let limit = self.folder.team.limits.steps_per_item;
        format!(
            "item {} has had {} steps, its limit (limits.steps_per_item: {limit}): decide what next, \
             weft ready --item {} --not-done \"<what is left, and why>\", or leave it",
            item.id,
            self.steps_of(item),
            item.id
        )
    }

    /// The weave's agents working: each pane with a step not yet reported, each
    /// native agent's open step, and each step being compiled.
    pub fn working(&self) -> usize {
        let steps = || self.items.iter().flat_map(|i| &i.steps);
        let mut panes: Vec<u32> = steps()
            // A step of a run before this one: its pane is gone, nothing works there.
            .filter(|s| s.pane != GONE && s.pane != NATIVE)
            // One taken over, stopped or failed works no more.
            .filter(|s| !s.ended() && !self.mail.iter().any(|m| m.step == s.id))
            .map(|s| s.pane)
            .collect();
        panes.sort();
        panes.dedup();
        let native = steps().filter(|s| s.native_open()).count();
        panes.len() + native
    }

    /// Whether the team runs `agent` once for each of many.
    pub fn for_each(&self, agent: &str) -> bool {
        self.folder.team.steps().iter().any(|s| s.agent == agent && s.for_each.is_some())
    }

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

    /// The newest step typed into this pane: its item and its place.
    pub fn step_in(&self, pane: u32) -> Option<(usize, usize)> {
        let all = self.items.iter().enumerate().flat_map(|(i, item)| {
            item.steps.iter().enumerate().map(move |(s, step)| (i, s, step.pane))
        });
        all.filter(|(_, _, p)| *p == pane).map(|(i, s, _)| (i, s)).next_back()
    }

    /// What a run's end still waits for. The lead may end it `without` an agent
    /// whose step will not come, never past one that may.
    pub fn unsettled(&self, item: &Item, without: &[String]) -> Vec<Left> {
        let steps = item.steps.iter().filter(|s| !s.replaced);
        let mut left: Vec<Left> = steps.filter_map(|s| self.of_step(s)).collect();
        let mine = |i: &Option<String>| i.as_ref() == Some(&item.id);
        let waiting = |s: &Staged, why| Left { agent: s.who(), step: Some(s.id.clone()), why };
        left.extend(self.queued.iter().filter(|q| mine(&q.item)).map(|q| waiting(q, Why::Queued)));
        left.extend(
            self.staged.iter().filter(|s| mine(&s.item)).map(|s| waiting(s, Why::NeedsYou)),
        );

        // An agent given up is every copy of it.
        let gives_up =
            |who: &str| without.iter().any(|w| w == who || who.starts_with(&format!("{w}.")));
        left.retain(|l| may_come(l.why) || !gives_up(&l.agent));
        for c in &item.cancelled {
            let agent = c["agent"].as_str().unwrap_or_default();
            if !gives_up(agent) {
                let why = match NotAsked::of(&c["why"]) {
                    NotAsked::Cancelled => Why::TakenBack,
                    NotAsked::OverLimit => Why::OverLimit,
                    NotAsked::Unknown => Why::NotKnown,
                };
                left.push(Left { agent: agent.into(), step: None, why });
            }
        }
        for step in self.folder.team.steps() {
            let asked = item.steps.iter().any(|s| s.agent == step.agent)
                || left.iter().any(|l| {
                    l.agent == step.agent || l.agent.starts_with(&format!("{}.", step.agent))
                });
            if !asked && !gives_up(&step.agent) {
                left.push(Left { agent: step.agent.clone(), step: None, why: Why::NeverAsked });
            }
        }
        left
    }

    fn of_step(&self, s: &Step) -> Option<Left> {
        use StepState as S;
        let why = match s.state {
            S::Reported | S::Superseded => return None,
            _ if self.exited.contains(&s.pane) => Why::Exited,
            S::Delivered if s.ended() => Why::Stopped,
            S::Delivered => Why::AtWork,
            // Its subagent works on whatever words it was handed.
            S::NotTheAsk if s.native_open() => Why::AtWork,
            S::NotTheAsk => Why::OtherWords,
            S::Failed => Why::Failed,
            S::Unknown => Why::NotKnown,
            S::Stopped => Why::Stopped,
            _ if s.ended() => Why::Stopped,
            S::Sending => Why::Sending,
            S::Unproven | S::Unconfirmed => Why::Unproven,
            S::NotSent => Why::NotSent,
        };
        Some(Left { agent: s.who(), step: Some(s.id.clone()), why })
    }

    /// A step `agent` was to have on `item` will not come: `why` it will not.
    pub fn cancel(&mut self, item: Option<&str>, agent: &str, why: NotAsked) {
        let found = self.items.iter_mut().find(|i| Some(i.id.as_str()) == item);
        let Some(found) = found else { return };
        let said = cancelled(agent, why);
        // The same step refused twice is one step.
        if why != NotAsked::OverLimit || !found.cancelled.contains(&said) {
            found.cancelled.push(said);
        }
    }
}

/// What stands between a run and its end.
pub struct Left {
    pub agent: String,
    pub step: Option<String>,
    pub why: Why,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    // It may still come.
    AtWork,
    Sending,
    /// Whether its agent received it is not known.
    Unproven,
    NotSent,
    Queued,
    NeedsYou,
    // It will not.
    Failed,
    Stopped,
    OtherWords,
    Exited,
    /// Its state is one this Weft does not know.
    NotKnown,
    TakenBack,
    OverLimit,
    NeverAsked,
}

fn may_come(why: Why) -> bool {
    use Why::*;
    matches!(why, AtWork | Sending | Unproven | NotSent | Queued | NeedsYou)
}

/// Why a run is not done, and what its lead may do of it.
pub fn said(item: &str, left: &[Left]) -> String {
    let each: Vec<String> = left
        .iter()
        .map(|l| {
            let step = l.step.as_ref().map(|s| format!(" ({s})")).unwrap_or_default();
            format!("{}{step} {}", l.agent, in_words(l.why))
        })
        .collect();
    let mut said = format!("item {item} is not done: {}.", each.join("; "));
    if left.iter().any(|l| may_come(l.why)) {
        said += " Wait for what may still come.";
    }
    if let Some(l) = left.iter().find(|l| !may_come(l.why)) {
        said += &format!(
            " Ask again what will not, or end without it: weft ready --item {item} --without {} \
             \"<what was done, and why without it>\".",
            l.agent
        );
    }
    said + &format!(
        " If it ends here: weft ready --item {item} --not-done \"<what is left, and why>\"."
    )
}

fn in_words(why: Why) -> &'static str {
    match why {
        Why::AtWork => "is at work",
        Why::Sending => "was not said to have received its step yet",
        Why::Unproven => "may not have received its step: the person decides",
        Why::NotSent => "has its step waiting, unsent, for the person",
        Why::Queued => "has a step queued",
        Why::NeedsYou => "has a step waiting for the person's Send",
        Why::Failed => "failed its step",
        Why::Stopped => "was stopped before its report",
        Why::OtherWords => "received other words than its step",
        Why::Exited => "exited before its report",
        Why::NotKnown => "has a step of which this Weft does not know how it went",
        Why::OverLimit => "was refused its step: the item is at its limit",
        Why::NeverAsked => "is a step of every item, and was never asked",
        Why::TakenBack => "had its step taken back",
    }
}

pub fn cancelled(agent: &str, why: NotAsked) -> Value {
    json!({"agent": agent, "why": why})
}

#[cfg(test)]
mod tests {
    use super::super::Wait;
    use super::*;

    /// A team that runs its analyst once for each of many, then its writer.
    fn team() -> Work {
        let agent = |name: &str, role: &str| {
            let runs = "execution:\n  harness: codex\noutput:\n  expect: e";
            format!("---\nname: {name}\n{role}does: d\n{runs}\n---\nDo it.\n")
        };
        let (lead, analyst, writer) =
            (agent("lead", "role: lead\n"), agent("analyst", ""), agent("writer", ""));
        let team = "---\nname: w\ndoes: d\nsteps:\n  - agent: analyst\n    for_each: stock\n  \
                    - writer\nlimits:\n  steps_per_item: 4\n---\nDo it.\n";
        let files = [
            ("lead.md", lead.as_str()),
            ("analyst.md", analyst.as_str()),
            ("writer.md", writer.as_str()),
        ];
        let folder = super::super::read("w", team, &files, &["codex"]);
        Work {
            folder: folder.unwrap_or_else(|p| panic!("{p:?}")),
            items: vec![Item { id: "i".into(), ..Default::default() }],
            mail: Vec::new(),
            staged: Vec::new(),
            queued: Vec::new(),
            exited: Vec::new(),
        }
    }

    fn step(agent: &str, worker: Option<u32>, state: StepState) -> Step {
        Step { agent: agent.into(), worker, state, ..Default::default() }
    }

    fn waits(agent: &str, worker: Option<u32>) -> Staged {
        Staged { worker, ..Staged::new(agent, Some("i".into()), String::new(), None, 0) }
    }

    #[test]
    fn each_copy_has_a_number_of_its_own_also_while_it_waits() {
        let mut work = team();
        assert_eq!(work.new_worker(Some(&work.items[0]), "analyst"), Some(1));
        assert_eq!(work.new_worker(Some(&work.items[0]), "writer"), None, "it is run once");
        work.items[0].steps.push(step("analyst", Some(1), StepState::Reported));
        work.queued.push(waits("analyst", Some(2)));
        work.staged.push(waits("analyst", Some(3)));
        let item = &work.items[0];
        assert_eq!(work.workers(Some(item), "analyst"), [Some(1), Some(2), Some(3)]);
        assert_eq!(work.new_worker(Some(item), "analyst"), Some(4));
        assert_eq!(work.new_worker(None, "analyst"), Some(1), "new work begins its own");
        let named = |name: &str| work.folder.worker_named(name).map(|(a, n)| (a.name.clone(), n));
        assert_eq!(named("analyst.2"), Some(("analyst".into(), Some(2))));
        assert_eq!(named("analyst"), Some(("analyst".into(), None)));
        assert_eq!((named("analyst.x"), named("nobody.1")), (None, None));
    }

    /// The step after them waits for every copy, sent or still to go; one that
    /// is lost is named, and gone once another is asked in its place.
    #[test]
    fn the_step_after_them_waits_for_every_copy() {
        let mut work = team();
        let held = |w: &Work| matches!(w.after_steps(Some(&w.items[0]), "writer"), Wait::Held(_));
        work.items[0].steps.push(step("analyst", Some(1), StepState::Reported));
        work.queued.push(waits("analyst", Some(2)));
        assert!(held(&work), "one is still to go");
        work.queued.clear();
        work.items[0].steps.push(step("analyst", Some(2), StepState::Delivered));
        assert!(held(&work), "one is at work");
        work.items[0].steps[1].state = StepState::Failed;
        assert!(!held(&work));
        assert_eq!(work.lost_before(&work.items[0], "writer"), ["analyst.2"]);
        work.items[0].replace("analyst.2");
        assert!(work.lost_before(&work.items[0], "writer").is_empty());
    }

    #[test]
    fn a_step_that_waits_counts_against_its_items_limit() {
        let mut work = team();
        work.items[0].steps.push(step("analyst", Some(1), StepState::Reported));
        work.queued.push(waits("analyst", Some(2)));
        assert_eq!(work.steps_of(&work.items[0]), 2);
        assert!(work.over_limit(&work.items[0]).contains("has had 2 steps"));
        assert!(work.over_limit(&work.items[0]).contains("limits.steps_per_item: 4"));
    }
}
