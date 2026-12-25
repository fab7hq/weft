//! What a team was asked, how each part of it stands, and the rules of it:
//! who may be asked what, what waits for what, and what keeps a run from
//! being done. A run as data: it reads no clock and starts nothing.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::state::{Began, ItemState, MailKind, MailState, NotAsked, StepState, Waits, Woke};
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
    /// Native steps taken back before a subagent started them, newest
    /// last: a late spawn, start or report of one brings it back. Not kept
    /// on disk.
    pub taken_back: Vec<TakenBack>,
    /// The native agents the lead spawned in its turn going on.
    pub spawned: Vec<String>,
    /// What the person said to the lead since the last turn it asked a step
    /// in: for the items it asks steps on next.
    pub heard: Vec<Said>,
    /// When the lead last asked a step in its turn going on.
    pub asked_at: Option<i64>,
}

/// What the person said to the lead, word for word.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    pub at: i64,
    pub text: String,
    /// The agents it was given to, of an item it is for.
    #[serde(default)]
    pub to: Vec<String>,
}

/// What is to be told: to the lead a line on this item, or with no lead to
/// the person as `card`, which is null for what only a lead decides.
pub struct Tell {
    pub card: Value,
    pub item: String,
    pub said: String,
}

impl Tell {
    fn lead(item: &str, said: String) -> Self {
        Tell { card: Value::Null, item: item.into(), said }
    }
}

/// What becomes of the first waiting step that can go.
pub enum Next {
    Send(Staged),
    /// It waits for the person.
    Stage(Staged),
    /// Its item was at its limit.
    Refused,
}

/// What becomes of a failed step the person or its agent's next good turn
/// lets go on.
pub enum GoesAgain {
    /// Under a new id `step`, with these `words`. `child` is the subagent
    /// that worked on it, of a native one.
    Sent { item: String, step: String, child: Option<String>, words: Vec<u8> },
    /// Its session cannot go on: it stays failed.
    Lost(Tell),
}

/// Said before the words of a step that goes again in its own session, which
/// holds the work so far.
const GO_ON: &str =
    "Your last turn on this step ended on an error. Go on with it from where it stopped.";

/// The same, of one the person stopped and then resumed.
const RESUMED: &str = "The person stopped this step and now resumes it. Go on with it from where \
                       it stopped, and do not repeat what is done.";

/// What a subagent that just started works on.
pub enum Started {
    /// Its item and its place.
    Step(usize, usize),
    /// One taken back, by its place there.
    TakenBack(usize),
}

/// An item's step: its item, its id and who it is for.
pub type Named = (String, String, String);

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
    /// What the person had said to the lead when it asked for it.
    pub said: Vec<Said>,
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
    /// What began it before any step was asked: the person's Start, or the
    /// team's own trigger. None for one its lead began.
    pub began: Option<Began>,
    /// When the person stopped it, while it is stopped.
    pub stopped_at: Option<i64>,
    /// What its lead last decided of it, in its own first line; in a team
    /// of one, what its agent said it decided.
    pub said: Option<String>,
    /// When it was said ready or done, in milliseconds.
    pub ready_at: Option<i64>,
    /// What the person said to the lead that it is for, oldest first.
    pub asked: Vec<Said>,
}

impl Item {
    /// Whether it has this of what the person said.
    pub fn has(&self, said: &Said) -> bool {
        self.asked.iter().any(|a| a.at == said.at && a.text == said.text)
    }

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
            said: Vec::new(),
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
    /// Whether nothing closed it: it may go on.
    pub fn unsettled(&self) -> bool {
        self.state.in_flight() || matches!(self.state, StepState::Failed | StepState::Stopped)
    }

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

    /// The same, for the gate: one that began with no step yet asked is still
    /// new work.
    pub fn steps_so_far(&self, item: Option<&Item>) -> Option<usize> {
        item.filter(|i| !i.steps.is_empty()).map(|i| self.steps_of(i))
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

    /// Whether `item` is one the person stopped: nothing of it goes, and
    /// nothing asks for it, until they resume it.
    pub fn rests(&self, item: &str) -> bool {
        self.items.iter().any(|i| i.id == item && i.state == ItemState::Stopped)
    }

    /// The same, of a waiting step.
    pub fn step_rests(&self, step: &Staged) -> bool {
        step.item.as_deref().is_some_and(|i| self.rests(i))
    }

    /// The item what woke the team begins, before its lead asked any step of
    /// it: what it says stands for it until then.
    pub fn begin(&mut self, id: String, say: &str, began: Began, trial: bool, now: i64) {
        let (began, said) = (Some(began), Some(say.to_string()));
        self.items.push(Item {
            id,
            at: now,
            began,
            said,
            trial,
            state: ItemState::Open,
            ..Item::default()
        });
    }

    /// The item a lead's step that names none is the first step of: the
    /// oldest one begun with no step yet that the lead was told of.
    pub fn begun(&self) -> Option<&Item> {
        self.items.iter().find(|i| {
            i.began.is_some()
                && i.state.open()
                && i.steps.is_empty()
                && self.told(i)
                && !self.waits_on(i)
        })
    }

    /// Whether the lead was handed what began the item.
    fn told(&self, item: &Item) -> bool {
        !self.mail.iter().any(|m| m.item == item.id && m.state == MailState::Queued)
    }

    /// Whether a step of the item's is still to go.
    fn waits_on(&self, item: &Item) -> bool {
        self.queued.iter().chain(&self.staged).any(|q| q.item.as_ref() == Some(&item.id))
    }

    /// The lead ended a turn that `said` this, having asked nothing on what
    /// began an item: with nothing set for a time either (`set`), there was
    /// nothing to do. The person's own is done, by what the lead said; one of
    /// the team's triggers leaves no item. Whether there was one.
    pub fn nothing_asked(&mut self, said: Option<&str>, set: &[String], now: i64) -> bool {
        let over: Vec<String> = self
            .items
            .iter()
            .filter(|i| i.began.is_some() && i.state.open() && i.steps.is_empty())
            .filter(|i| {
                let mut told = self.mail.iter().filter(|m| m.item == i.id);
                told.all(|m| m.state == MailState::Received)
            })
            .filter(|i| i.cancelled.is_empty() && !self.waits_on(i) && !set.contains(&i.id))
            .map(|i| i.id.clone())
            .collect();
        self.items.retain(|i| !(over.contains(&i.id) && i.began == Some(Began::Team)));
        for item in self.items.iter_mut().filter(|i| over.contains(&i.id)) {
            (item.state, item.ready_at) = (ItemState::Done, Some(now));
            item.said = said.map(str::to_string).or(item.said.take());
        }
        !over.is_empty()
    }

    /// The person stopped the team's work: each open item stops where it is,
    /// and keeps its steps, what waits to go and what its lead was not yet
    /// told. A step at work stops, with `why`. What belongs to no item yet
    /// is one of its own, by an id `new_id` gives.
    pub fn stop(&mut self, why: &str, now: i64, mut new_id: impl FnMut() -> Option<String>) {
        let here: Vec<String> = self.items.iter().map(|i| i.id.clone()).collect();
        let none = |q: &&mut Staged| q.item.as_ref().is_none_or(|i| !here.contains(i));
        for q in self.queued.iter_mut().chain(&mut self.staged).filter(none) {
            let Some(id) = new_id() else { continue };
            let said = Some(q.text.clone());
            let from = q.from.clone();
            q.item = Some(id.clone());
            self.items.push(Item {
                id,
                at: q.at,
                said,
                from,
                state: ItemState::Open,
                ..Item::default()
            });
        }
        for m in self.mail.iter_mut().filter(|m| m.state == MailState::Typed) {
            m.state = MailState::Queued;
        }
        for item in self.items.iter_mut().filter(|i| i.state.open()) {
            (item.state, item.stopped_at) = (ItemState::Stopped, Some(now));
            for s in &mut item.steps {
                if s.native_open() || s.state.in_flight() {
                    (s.state, s.cause, s.asks) = (StepState::Stopped, Some(why.to_string()), false);
                }
            }
        }
        for s in self.items.iter_mut().flat_map(|i| &mut i.steps) {
            s.pane = GONE;
        }
        // What is about no item said how the run went, and the run is over.
        let items = &self.items;
        let rests = |id: &str| items.iter().any(|i| i.id == id && i.state == ItemState::Stopped);
        self.mail.retain(|m| m.state != MailState::Queued || rests(&m.item));
        self.spawned.clear();
        self.taken_back.clear();
        self.exited.clear();
    }

    /// Whether the stopped `item` can go on: its team has a lead to go on
    /// with it, or something of it can go by itself.
    pub fn resumes(&self, item: &Item) -> bool {
        let words = item.steps.iter().any(|s| s.unsettled() && s.typed.is_some());
        item.state == ItemState::Stopped
            && !item.trial
            && (self.folder.lead().is_some() || words || self.waits_on(item))
    }

    /// The person resumes the stopped `item`: it is open again, and all it
    /// kept goes on. Its steps that ended with no report are to go again, as
    /// [`Work::to_go_again`] names them, however often they did before. None
    /// when it is not stopped.
    pub fn resume(&mut self, item: &str) -> Option<Vec<(String, String, bool)>> {
        let i = self.items.iter().position(|i| i.id == item)?;
        if !self.resumes(&self.items[i]) {
            return None;
        }
        let open =
            if self.items[i].steps.is_empty() { ItemState::Open } else { ItemState::Working };
        (self.items[i].state, self.items[i].stopped_at) = (open, None);
        for s in self.items[i].steps.iter_mut().filter(|s| s.state.lost()) {
            s.retried = false;
        }
        let steps = self.items[i].steps.iter().filter(|s| s.lost() && !s.retried);
        Some(steps.map(|s| (s.id.clone(), s.who(), self.is_native(s))).collect())
    }

    /// Whether the step runs in its lead's session, wherever it ran before.
    fn is_native(&self, step: &Step) -> bool {
        let agent = self.folder.agents.iter().find(|a| a.name == step.agent);
        step.pane == NATIVE || agent.is_some_and(|a| a.execution.native)
    }

    /// The first waiting step that can go, taken from the queue: it waits for
    /// no earlier step, its agent is free, and fewer than
    /// `limits.agents_at_once` work. The gate holds again, as its item may
    /// have reached its limit meanwhile. None when nothing can go now.
    pub fn next(&mut self, trial: bool) -> Option<(Next, Vec<Tell>)> {
        if self.working() >= self.folder.team.limits.agents_at_once as usize {
            return None;
        }
        let free = self.queued.iter().position(|q| {
            let item = self.items.iter().find(|i| Some(&i.id) == q.item.as_ref());
            !self.step_rests(q)
                && !matches!(self.after_steps(item, &q.agent), super::Wait::Held(_))
                && !self.busy(q.item.as_ref(), &q.who())
                && !self.native_at_work(&q.agent)
        })?;
        let next = self.queued.remove(free);
        let who = next.who();
        let a = self.folder.step_taker(&next.agent);
        let item = self.items.iter().find(|i| Some(&i.id) == next.item.as_ref());
        let steps = self.steps_so_far(item);
        let gate = a.map(|a| super::gate(&self.folder.team, a, steps, 0));
        let lost = item.map(|i| self.lost_before(i, &next.agent)).unwrap_or_default();
        Some(match (gate, item) {
            (Some(super::Gate::Refused(_)), Some(i)) => {
                let said =
                    format!("your queued step for {who} was not sent: {}", self.over_limit(i));
                let id = i.id.clone();
                self.cancel(Some(&id), &who, NotAsked::OverLimit);
                (Next::Refused, vec![Tell::lead(&id, said)])
            }
            // In a test round, the person said yes to the round with Test.
            _ if trial => (Next::Send(next), Vec::new()),
            (_, Some(i)) if !lost.is_empty() => {
                let lost = lost.join(" and ");
                let said = format!(
                    "your step for {who} waits for the person: {lost} ended with no report. \
                     Ask {lost} again on the item, and {who} waits for that instead"
                );
                (Next::Stage(Staged { why: Waits::Lost, ..next }), vec![Tell::lead(&i.id, said)])
            }
            (Some(super::Gate::Staged(why)), _) => {
                (Next::Stage(Staged { why, ..next }), Vec::new())
            }
            _ => (Next::Send(next), Vec::new()),
        })
    }

    /// Whether the step `id` arrived as it was sent, as far as anything
    /// proves. None when no step here waits for that.
    pub fn received(&mut self, id: &str, verdict: &Result<bool, String>) -> Option<Vec<Tell>> {
        let item = self.items.iter_mut().find(|i| i.steps.iter().any(|s| s.id == id))?;
        let step = item.steps.iter_mut().find(|s| s.id == id)?;
        if !step.state.unarrived() {
            return None;
        }
        let why = match verdict {
            Ok(true) => {
                (step.state, item.state) = (StepState::Delivered, ItemState::Working);
                return Some(Vec::new());
            }
            Ok(false) => {
                step.state = StepState::NotTheAsk;
                None
            }
            Err(why) => {
                (step.state, step.cause) = (StepState::Unproven, Some(why.clone()));
                Some(why)
            }
        };
        let who = match step.pane {
            NATIVE => format!("native agent {}", step.who()),
            pane => format!("the agent in pane {pane}"),
        };
        let pane = (step.pane != NATIVE).then_some(step.pane);
        let card = json!({"kind": step.state, "step": id, "pane": pane});
        let said = match why {
            None => format!("{who} received other words than step {id}"),
            Some(why) => unproven_said(&who, id, why),
        };
        Some(vec![Tell { card, item: String::new(), said }])
    }

    /// The step's turn ended on an error: what the hold it puts on its team
    /// says of it.
    pub fn fail(&mut self, (item, step): (usize, usize), said: Option<&str>, now: i64) -> String {
        let s = &mut self.items[item].steps[step];
        let cause =
            said.filter(|c| !c.trim().is_empty()).unwrap_or("its app ended the turn on an error");
        (s.state, s.cause) = (StepState::Failed, Some(cause.to_string()));
        s.failed_at.push(now);
        format!("{}'s step failed: {cause}", s.who())
    }

    /// The failed steps that have not gone again: each by its id, who it is
    /// for and whether it is a native agent's.
    pub fn to_go_again(&self) -> Vec<(String, String, bool)> {
        let steps = self.items.iter().flat_map(|i| &i.steps);
        let again = steps.filter(|s| {
            s.state == StepState::Failed && !s.retried && !s.replaced && s.typed.is_some()
        });
        let again = again.filter(|s| {
            !self
                .items
                .iter()
                .any(|i| i.state == ItemState::Stopped && i.steps.iter().any(|x| x.id == s.id))
        });
        again.map(|s| (s.id.clone(), s.who(), self.is_native(s))).collect()
    }

    /// The failed step `id` goes again, once: in the pane its session runs in
    /// and under a new id, as what comes late for the failed send is not its.
    /// With none, its session cannot go on.
    pub fn go_again(&mut self, id: &str, to: Option<(u32, String)>, now: i64) -> Option<GoesAgain> {
        let item = self.items.iter_mut().find(|i| i.steps.iter().any(|s| s.id == id))?;
        let step = item.steps.iter_mut().find(|s| s.id == id)?;
        step.retried = true;
        let (stopped, words) = (step.state == StepState::Stopped, step.typed.clone());
        let Some(((pane, new), words)) = to.zip(words) else {
            let who = step.who();
            let how = if stopped { "was stopped" } else { "failed" };
            let said = format!(
                "step {id} to {who} {how}, and its session cannot go on: ask {who} again on the \
                 item, or go on without it"
            );
            return Some(GoesAgain::Lost(Tell::lead(&item.id, said)));
        };
        let child = step.child.take();
        step.tried.push((std::mem::replace(&mut step.id, new), child.clone()));
        (step.state, step.sent_at, step.pane) = (StepState::Sending, Some(now), pane);
        step.cause = None;
        if pane == NATIVE {
            (step.known, step.missed) = (false, 0);
            step.told.clear();
        }
        // A command its app takes a goal or a plan by stays the first word.
        let words = match words.first() {
            Some(b'/') => words,
            _ if stopped => [RESUMED.as_bytes(), b"\n\n", &words].concat(),
            _ => [GO_ON.as_bytes(), b"\n\n", &words].concat(),
        };
        Some(GoesAgain::Sent { item: item.id.clone(), step: step.id.clone(), child, words })
    }

    /// The step will not report: `why` it is stopped.
    pub fn stop_step(&mut self, (item, step): (usize, usize), why: &str) -> Vec<Tell> {
        let id = self.items[item].id.clone();
        let s = &mut self.items[item].steps[step];
        (s.state, s.cause) = (StepState::Stopped, Some(why.to_string()));
        vec![Tell::lead(&id, format!("step {} to {} is stopped: {why}", s.id, s.who()))]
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

    /// The open native step a subagent of `agent` that just started is: one
    /// its spawn named first, else one still free, else one taken back.
    pub fn started(&self, agent: Option<&str>) -> Option<Started> {
        let free =
            |s: &Step| s.native_open() && s.child.is_none() && agent.is_none_or(|a| s.agent == a);
        let steps = || {
            let all = self.items.iter().enumerate();
            all.flat_map(|(i, it)| it.steps.iter().enumerate().map(move |(s, step)| (i, s, step)))
        };
        let named = steps().find(|(_, _, s)| free(s) && s.state == StepState::Delivered);
        if let Some((i, s, _)) = named.or_else(|| steps().find(|(_, _, s)| free(s))) {
            return Some(Started::Step(i, s));
        }
        let agent = agent.filter(|a| !self.native_at_work(a))?;
        self.taken_back.iter().rposition(|t| t.step.agent == agent).map(Started::TakenBack)
    }

    /// The person said `text` to the lead.
    pub fn person_said(&mut self, text: &str, now: i64) {
        // A command alone (`/clear`) is for the app.
        let command = crate::inject::leading_command(text.as_bytes());
        if command.is_some_and(|c| c == text.trim()) {
            return;
        }
        self.heard.push(Said { at: now, text: text.trim().into(), to: Vec::new() });
    }

    /// The person took back what the lead never got.
    pub fn person_took_back(&mut self, text: &str) {
        if let Some(at) = self.heard.iter().rposition(|s| s.text == text.trim()) {
            self.heard.remove(at);
        }
    }

    /// The lead asks for a step now: what the person said that it is for.
    pub fn asks(&mut self, now: i64) -> Vec<Said> {
        self.asked_at = Some(now);
        self.heard.clone()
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

    /// With no lead to tell, what a clock says is `agent`'s next item. Due
    /// again while the same still waits, it is one step.
    pub fn clock_says(&mut self, agent: &str, say: &str, now: i64) {
        let mut waits = self.queued.iter().chain(&self.staged);
        if !waits.any(|q| q.woke == Some(Woke::Trigger) && q.text == say) {
            let step = Staged::new(agent, None, say.into(), None, now);
            self.queued.push(Staged { woke: Some(Woke::Trigger), ..step });
        }
    }

    /// As [`Work::clock_says`], of what a watch found: it joins what it found
    /// before while that still waits.
    pub fn watch_found(&mut self, agent: &str, words: String, now: i64) {
        match self.queued.iter_mut().find(|q| q.woke == Some(Woke::Watch)) {
            Some(q) => q.text = format!("{}\n{words}", q.text),
            None => {
                let step = Staged::new(agent, None, words, None, now);
                self.queued.push(Staged { woke: Some(Woke::Watch), ..step });
            }
        }
    }
}

/// What the lead is told of a step Weft could not prove its agent received,
/// with why, so "not received" can be told from "received, not proven".
pub fn unproven_said(who: &str, ask: &str, why: &str) -> String {
    format!(
        "Weft could not prove {who} received step {ask} ({why}). Its report, when it comes, \
         proves it did."
    )
}

/// The team's coach, as it stands.
#[derive(Default)]
pub struct Coach {
    /// Its pane, once a round started it; the person may type in it too.
    pub pane: Option<u32>,
    /// A round runs: until its turn ends and what it changed is out of the
    /// team's folder.
    pub round: bool,
    /// The commit the round's changes are made on: the team as the person last
    /// had it, whatever the coach commits meanwhile. Empty: the latest one.
    pub base: String,
    /// Its turn ended, and what it changed could not be taken out yet: when
    /// that was last tried.
    pub over: Option<std::time::Instant>,
    /// A round waits to start; `true` when the person asked for
    /// it, else it also waits while the team changed lately.
    pub due: Option<bool>,
    /// When the latest round started, and what it reads from: the round
    /// before's start, or all of it the first time.
    pub at: i64,
    pub reads_from: i64,
    /// Every change made, oldest first: `{commit, line, at, undone}`.
    pub changes: Vec<serde_json::Value>,
    /// Weft's own defects it named: `{text, at}`.
    pub issues: Vec<serde_json::Value>,
    /// Changes in a row that were refused: the second goes on the bell.
    pub bad: u32,
    /// When what went wrong was last counted for `auto_coach`.
    pub counted: Option<std::time::Instant>,
}

impl Coach {
    /// Whether the round due may start: none runs, and one of its own (not
    /// the person's) keeps to the pace its changes may come at.
    pub fn may_round(&self, persons: bool, now: i64) -> bool {
        !self.round && (persons || coach_may_change(&self.changes, now))
    }

    /// A round starts, and reads what went wrong since the one before.
    pub fn begins(&mut self, now: i64) {
        (self.due, self.round) = (None, true);
        (self.reads_from, self.at) = (self.at, now);
    }
}

pub const HOUR_MS: i64 = 3600 * 1000;

/// Whether the team's coach may make a change of its own now: none in the
/// last hour, and fewer than six in the last day.
pub fn coach_may_change(changes: &[serde_json::Value], now: i64) -> bool {
    let since =
        |ms: i64| changes.iter().filter(|c| now - c["at"].as_i64().unwrap_or(0) < ms).count();
    since(HOUR_MS) == 0 && since(24 * HOUR_MS) < 6
}

/// The person undid the `i`th change. Whether the last two are both undone.
pub fn undone(changes: &mut [Value], i: usize, now: i64) -> bool {
    changes[i]["undone"] = true.into();
    changes[i]["undone_at"] = now.into();
    changes.len() >= 2 && changes.iter().rev().take(2).all(|c| c["undone"] == true)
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
            items: vec![Item { id: "i".into(), state: ItemState::Open, ..Default::default() }],
            mail: Vec::new(),
            staged: Vec::new(),
            queued: Vec::new(),
            exited: Vec::new(),
            taken_back: Vec::new(),
            spawned: Vec::new(),
            heard: Vec::new(),
            asked_at: None,
        }
    }

    /// What the person says is for the steps the lead asks next, in the turn
    /// it is said or a later one; what came after its last step, for the next.
    #[test]
    fn what_the_person_says_is_for_the_steps_asked_after_it() {
        let mut work = team();
        let texts = |said: Vec<Said>| said.into_iter().map(|s| s.text).collect::<Vec<_>>();
        work.person_said("Split a bill.\n", 1);
        work.person_said("/clear", 2);
        work.lead_turn_ended();
        work.person_said("In euros.", 3);
        work.person_said("Never sent.", 4);
        work.person_took_back("Never sent.");
        assert_eq!(texts(work.asks(5)), ["Split a bill.", "In euros."]);
        assert_eq!(texts(work.asks(6)), ["Split a bill.", "In euros."], "each item of that turn");
        work.person_said("/goal Add a readme.", 7);
        work.lead_turn_ended();
        assert_eq!(texts(work.asks(8)), ["/goal Add a readme."]);
        work.lead_turn_ended();
        assert_eq!(texts(work.asks(9)), Vec::<String>::new());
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

    /// Both steps of an item are taken back, and it with the second: the first
    /// comes after all, then the second, and both are on it again.
    #[test]
    fn a_step_taken_back_before_its_item_went_comes_back_with_it() {
        let mut work = team();
        for id in ["a", "b"] {
            let step = step(if id == "a" { "analyst" } else { "writer" }, None, StepState::Sending);
            work.items[0].steps.push(Step { id: id.into(), pane: NATIVE, ..step });
        }
        assert!(work.withdraw("a", Step::unstarted) && work.withdraw("b", Step::unstarted));
        assert!(work.items.is_empty());
        for agent in ["analyst", "writer"] {
            let Some(Started::TakenBack(k)) = work.started(Some(agent)) else { panic!("{agent}") };
            assert!(work.bring_back(k).is_some(), "{agent}");
        }
        let ids: Vec<_> = work.items[0].steps.iter().map(|s| s.id.as_str()).collect();
        assert_eq!((work.items.len(), ids), (1, vec!["a", "b"]));
    }

    /// Stop keeps what is open where it is, and nothing of it goes until its
    /// Resume: then a step that was at work goes again, and what waited can go.
    #[test]
    fn stopped_work_keeps_all_it_had_and_goes_on_only_when_resumed() {
        let mut work = team();
        work.folder.team.steps.clear();
        let sent = |id: &str, state| Step {
            id: id.into(),
            pane: 3,
            typed: Some(b"Count.".to_vec()),
            ..step("analyst", None, state)
        };
        work.items[0].steps = vec![sent("a", StepState::Reported), sent("b", StepState::Delivered)];
        work.queued.push(Staged { id: "q".into(), ..waits("writer", None) });
        work.staged.push(Staged { id: "new".into(), item: None, ..waits("analyst", None) });
        let mail = |item: &str| Mail {
            id: "m".into(),
            kind: MailKind::Report,
            from: "analyst".into(),
            item: item.into(),
            step: "a".into(),
            text: "OK".into(),
            state: MailState::Typed,
        };
        work.mail = vec![mail("i"), mail("")];
        work.stop("why", 9, || Some("j".into()));

        let states: Vec<_> = work.items.iter().map(|i| (i.id.as_str(), i.state)).collect();
        assert_eq!(states, [("i", ItemState::Stopped), ("j", ItemState::Stopped)]);
        assert_eq!(work.items[0].stopped_at, Some(9));
        let steps: Vec<_> = work.items[0].steps.iter().map(|s| (s.state, s.pane)).collect();
        assert_eq!(steps, [(StepState::Reported, GONE), (StepState::Stopped, GONE)]);
        assert_eq!(work.staged[0].item.as_deref(), Some("j"), "it was no item's yet");
        let of: Vec<_> = work.mail.iter().map(|m| (m.item.as_str(), m.state)).collect();
        assert_eq!(of, [("i", MailState::Queued)], "to tell again; the run's own is over");
        assert!(work.next(false).is_none(), "nothing of it goes");
        assert!(work.to_go_again().is_empty());

        assert_eq!(work.resume("i"), Some(vec![("b".into(), "analyst".into(), false)]));
        assert_eq!(work.resume("i"), None, "once");
        assert_eq!(work.items[0].state, ItemState::Working);
        assert!(work.rests("j"), "the other work rests on");
        let again = work.go_again("b", Some((7, "b2".into())), 1);
        let Some(GoesAgain::Sent { words, .. }) = again else { panic!("it goes again") };
        assert!(String::from_utf8(words).unwrap().starts_with(RESUMED));
        assert!(matches!(work.next(false), Some((Next::Send(q), _)) if q.id == "q"));
    }

    /// What woke the lead is an item before its first step: the step it asks
    /// next is that item's. A Start its lead asks nothing on is done; one of
    /// the team's triggers leaves nothing.
    #[test]
    fn what_wakes_the_lead_begins_an_item_its_next_step_is_of() {
        let mut work = team();
        work.items.clear();
        let mail = |item: &str, state| Mail {
            id: item.into(),
            kind: MailKind::Trigger,
            from: "Start".into(),
            item: item.into(),
            step: String::new(),
            text: "Go.".into(),
            state,
        };
        work.begin("one".into(), "Go.", Began::Person, false, 1);
        work.mail.push(mail("one", MailState::Queued));
        assert!(work.begun().is_none(), "its lead does not know of it yet");
        assert!(!work.nothing_asked(None, &[], 2));
        work.mail[0].state = MailState::Received;
        assert_eq!(work.begun().map(|i| i.id.as_str()), Some("one"));
        assert!(!work.nothing_asked(None, &["one".into()], 2), "it set a time to look again");
        assert!(work.nothing_asked(Some("Nothing new."), &[], 2));
        let one = &work.items[0];
        assert_eq!((one.state, one.said.as_deref()), (ItemState::Done, Some("Nothing new.")));

        work.begin("two".into(), "Go.", Began::Team, false, 3);
        work.mail.push(mail("two", MailState::Received));
        assert!(work.nothing_asked(Some("Nothing new."), &[], 4));
        assert_eq!(work.items.len(), 1);
        work.begin("three".into(), "Go.", Began::Team, false, 5);
        work.items[1].steps.push(step("analyst", None, StepState::Delivered));
        assert!(!work.nothing_asked(None, &[], 6), "it is at work");
        assert_eq!(work.begun().map(|i| i.id.as_str()), None);
    }

    /// Any order of what can happen to a team's steps, Stop, Resume and
    /// sending again among it: each step asked is in one place at any time, is
    /// sent once, and nothing of stopped work moves.
    #[test]
    fn no_order_of_events_loses_a_step_or_sends_it_twice() {
        for seed in 1..=2_000u64 {
            let mut rng = seed;
            let mut any = |n: usize| {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                (rng % n.max(1) as u64) as usize
            };
            let mut work = team();
            work.folder.team.limits.steps_per_item = 12;
            work.folder.team.limits.agents_at_once = 3;
            let (mut asked, mut sent, mut refused) = (Vec::new(), Vec::new(), Vec::new());
            let mut gone = 0;
            let mut log = Vec::new();
            for n in 0..60 {
                let act = any(13);
                log.push(act);
                let open: Vec<(usize, usize)> = work
                    .items
                    .iter()
                    .enumerate()
                    .flat_map(|(i, it)| (0..it.steps.len()).map(move |s| (i, s)))
                    .filter(|&(i, s)| !work.items[i].steps[s].ended())
                    .collect();
                let one = (!open.is_empty()).then(|| open[any(open.len())]);
                match act {
                    0..=2 => {
                        let agent = ["analyst", "writer"][any(2)];
                        let on = work.items.iter().find(|i| i.state != ItemState::Stopped);
                        let item = on.map(|i| i.id.clone());
                        let worker = work.new_worker(on, agent);
                        let step = Staged::new(agent, item, format!("t{n}"), None, 0);
                        work.queued.push(Staged { id: format!("t{n}"), worker, ..step });
                        asked.push(format!("t{n}"));
                    }
                    // What can go goes, to a pane or as a native step.
                    3..=5 => {
                        work.hold_staged();
                        match work.next(false) {
                            Some((Next::Send(q), _)) => {
                                assert!(!work.step_rests(&q), "{seed} {log:?}");
                                sent.push(q.id.clone());
                                let who = q.who();
                                let step = Step {
                                    id: q.id.clone(),
                                    agent: q.agent.clone(),
                                    worker: q.worker,
                                    pane: if any(2) == 0 { NATIVE } else { n },
                                    state: StepState::Sending,
                                    typed: Some(b"words".to_vec()),
                                    ..Default::default()
                                };
                                let on =
                                    work.items.iter().position(|i| Some(&i.id) == q.item.as_ref());
                                let i = on.unwrap_or_else(|| {
                                    let state = ItemState::Working;
                                    work.items.push(Item { id: q.id, state, ..Default::default() });
                                    work.items.len() - 1
                                });
                                work.items[i].replace(&who);
                                work.items[i].steps.push(step);
                            }
                            Some((Next::Stage(q), _)) => work.staged.push(q),
                            Some((Next::Refused, tells)) => refused.push(tells.len()),
                            None => {}
                        }
                    }
                    6 => {
                        let Some((i, s)) = one else { continue };
                        let id = work.items[i].steps[s].id.clone();
                        let verdict = [Ok(true), Ok(false), Err("why".to_string())][any(3)].clone();
                        work.received(&id, &verdict);
                        assert!(work.received(&id, &Ok(true)).is_none() || verdict.is_err());
                    }
                    7 => {
                        let Some(at) = one else { continue };
                        let step = &work.items[at.0].steps[at.1];
                        let child = step.child.clone().filter(|_| step.native_open());
                        if let Some(child) = child.filter(|_| any(2) == 0) {
                            assert!(work.native_stop(&child).is_some(), "{seed} {log:?}");
                        } else {
                            let mail = work.native_report(at, None, 0);
                            assert!(
                                !work.mail.iter().any(|m| m.step == mail.step),
                                "{seed} {log:?}"
                            );
                            work.mail.push(mail);
                        }
                    }
                    8 => {
                        let Some(at) = one else { continue };
                        match any(3) {
                            0 => _ = work.fail(at, None, 0),
                            1 => _ = work.stop_step(at, "why"),
                            _ => gone += work.end_natives("why").1.len(),
                        }
                    }
                    10 => {
                        gone += work.taken_back.len();
                        let mut new = 0;
                        work.stop("why", 0, || {
                            new += 1;
                            Some(format!("i{n}.{new}"))
                        });
                        let steps = work.items.iter().flat_map(|i| &i.steps);
                        let quiet = steps.clone().all(|s| !s.state.in_flight() && !s.native_open());
                        assert!(quiet, "at work after Stop: {seed} {log:?}");
                        assert!(work.next(false).is_none(), "{seed} {log:?}");
                    }
                    // A failed step sent again by itself, or by a Resume.
                    11 | 12 => {
                        let rest = work.items.iter().filter(|i| i.state == ItemState::Stopped);
                        let rest: Vec<String> = rest.map(|i| i.id.clone()).collect();
                        let steps = match (act, rest.is_empty()) {
                            (11, false) => work.resume(&rest[any(rest.len())]).unwrap_or_default(),
                            _ => work.to_go_again(),
                        };
                        for (k, (id, _, native)) in steps.into_iter().enumerate() {
                            let new = format!("{id}.{n}.{k}");
                            let to = (any(4) > 0).then_some((if native { NATIVE } else { n }, new));
                            if let Some((_, new)) = &to {
                                sent.push(new.clone());
                            }
                            assert!(work.go_again(&id, to, 0).is_some(), "{seed} {log:?}");
                            let more = work.to_go_again();
                            assert!(!more.iter().any(|(i, ..)| *i == id), "{seed} {log:?}");
                        }
                    }
                    _ => {
                        if let Some((i, s)) = one {
                            let id = work.items[i].steps[s].id.clone();
                            work.withdraw(&id, Step::unstarted);
                        }
                        match work.started(Some("analyst")) {
                            Some(Started::Step(i, s)) => {
                                work.items[i].steps[s].child = Some(format!("c{n:03}"));
                            }
                            Some(Started::TakenBack(k)) if any(2) == 0 => {
                                work.bring_back(k);
                            }
                            _ => {}
                        }
                    }
                }
                let kept = work.items.iter().flat_map(|i| &i.steps);
                let whole = work.taken_back.iter().map(|t| &t.step);
                let waits = work.queued.iter().chain(&work.staged).map(|q| &q.id);
                let mut all: Vec<_> = kept.chain(whole).map(|s| &s.id).chain(waits).collect();
                let places = all.len();
                all.sort();
                all.dedup();
                assert_eq!(all.len(), places, "one is in two places: {seed} {log:?}");
                let mut once = sent.clone();
                once.sort();
                once.dedup();
                assert_eq!(once.len(), sent.len(), "one was sent twice: {seed} {log:?}");
            }
            let here = work.items.iter().map(|i| i.steps.len()).sum::<usize>()
                + work.taken_back.len()
                + work.queued.len()
                + work.staged.len();
            assert_eq!(here + refused.len() + gone, asked.len(), "one is lost: {seed} {log:?}");
        }
    }
}
