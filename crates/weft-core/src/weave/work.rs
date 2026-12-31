//! What a team was asked, how each part of it stands, and the rules of it:
//! who may be asked what, what waits for what, and what keeps a run from
//! being done. A run as data: it reads no clock and starts nothing.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::state::{Began, ItemState, MailKind, MailState, NotAsked, StepState, Waits, Woke};
use super::{Agent, Folder};

mod coach;
mod left;
mod natives;
#[cfg(test)]
mod tests;

pub use coach::*;
pub use left::*;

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

    /// The newest step typed into this pane: its item and its place.
    pub fn step_in(&self, pane: u32) -> Option<(usize, usize)> {
        let all = self.items.iter().enumerate().flat_map(|(i, item)| {
            item.steps.iter().enumerate().map(move |(s, step)| (i, s, step.pane))
        });
        all.filter(|(_, _, p)| *p == pane).map(|(i, s, _)| (i, s)).next_back()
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
