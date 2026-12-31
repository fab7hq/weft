//! A team, as its screens show it, from the daemon's view of it: its head,
//! what it puts in front of the person (NEEDS YOU), its rows (TEAM), what
//! starts its work, and its work (WORK); its coach's screen and what opens
//! from it; one of its agents; and what a pane making or changing a team
//! shows beside it. Nothing here is decided again: the rows, their lanes and their
//! lines, each work's state and stage are `weft_core`'s, the states the
//! daemon's, and how many things need the person is `weft_core`'s.

use weft_core::eval_page::Results;
use weft_core::sessions::day_time;
pub use weft_core::weave::state::FileState;
use weft_core::weave::state::{
    CardKind, GivenState, MakingKind, Mark, Needs, RowKind, RunState, Stands, StepState, Waits,
};
use weft_core::words::{fill, word};
use weft_proto::team::{self, Card};
pub use weft_proto::team::{Edit, TeamView};

mod coach;
mod making;
mod needs;
mod rows;
mod said;
mod starts;
#[cfg(test)]
mod tests;

pub use coach::*;
pub use making::*;
use needs::*;
pub use rows::*;
pub use said::*;

/// Where a team stands, as its tree row and its head say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Running, something of it at work: a step, or an agent's turn.
    Working,
    /// Running, nothing at work: it waits for what wakes it.
    Ready,
    /// Running, its lead gone: the team waits for the person.
    WaitsForYou,
    /// A step failed: nothing more is typed into its panes until Resume.
    Held,
    /// Stop was pressed: the lead's wrap-up turn and each working turn end.
    Stopping,
    Stopped,
}

/// How a word on the screen is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Muted,
    Teal,
    Amber,
    Faint,
    /// Waiting on its own until a set time.
    Orange,
    /// Ended without what it was for.
    Red,
}

/// What a NEEDS YOU row offers, or what a click on it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RowAct {
    /// A staged step: sent, its words changed, or let go.
    Send,
    Edit,
    Drop,
    /// The lead stopped and could not restart.
    Restart,
    /// A step failed and the team is held: each failed step typed again.
    Resume,
    /// The agent's pane, in front.
    Open,
    /// A row that asks nothing, put away.
    Dismiss,
    /// A row opened in place: a staged step's words.
    Show,
    /// The work it is about.
    Work,
}

/// What needs the person, a leaf of the work it is about: a staged step or a
/// card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The staged step's or the card's id, `<team>/…`: what an act names.
    pub id: String,
    pub title: String,
    /// Its title in the bell, which names its agent apart.
    pub short: String,
    pub about: String,
    /// The agent it is about, as the bell names it.
    pub agent: Option<String>,
    /// The work it is about, by its root Ask.
    pub item: Option<String>,
    /// The agent's pane it is about.
    pub pane: Option<u32>,
    /// The staged step's words.
    pub text: String,
    /// When it came, in milliseconds, and as the row says it.
    pub at: i64,
    pub when: String,
    /// Its one button.
    pub button: Option<RowAct>,
    /// Close puts it away.
    pub dismiss: bool,
    /// The person closed it: it stays here, with its button, and no longer
    /// counts.
    pub read: bool,
    /// It is one of the bell's Notifications: any but an agent app asking,
    /// which is its agent's.
    pub notice: bool,
    /// An agent app asks.
    pub asks: bool,
    /// What a click on the row does.
    pub click: Option<RowAct>,
    /// What the row offers once opened in place.
    pub more: Vec<RowAct>,
    /// The work it is a leaf of, by index; none when it is about no work
    /// shown, and it comes first.
    pub work: Option<usize>,
}

/// What starts the team's work: a trigger, as the line under its rows says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    pub said: String,
    /// What it watches, if it watches.
    pub watch: Option<String>,
    /// It failed: drawn amber.
    pub failed: bool,
}

/// What a row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Lead,
    Step,
    /// The coach: it changes the team, it takes no steps.
    Coach,
}

/// What a row draws in its gutter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dot {
    /// The lead and the coach, who take no steps: nothing.
    None,
    Working,
    Reported,
    NeedsYou,
    /// A step not at work: a hollow ring.
    Ring,
}

/// One of a team's rows: the lead, a step, its coach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub kind: Kind,
    /// What it is called: its agent, or `analyst.2` for one of many.
    pub name: String,
    pub agent: String,
    /// Its agent app, and what it is run for.
    pub app: String,
    /// Where it stands, when it says.
    pub state: Option<(String, Tone)>,
    /// Who it waits for, where its findings go.
    pub note: Option<String>,
    /// What it is on: the work it has at work or waits on, the coach's last
    /// change.
    pub on: Option<String>,
    pub dot: Dot,
    /// Its live pane.
    pub pane: Option<u32>,
    pub lane: usize,
    /// A change touched it: drawn in the accent.
    pub changed: bool,
    /// Its agent is not written yet.
    pub missing: bool,
}

/// A line between two rows, by their index; `back` takes findings back to an
/// earlier row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub back: bool,
}

/// One running pane of a step's agent: two copies of an agent are two, each
/// by its own name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentPane {
    pub agent: String,
    pub pane: u32,
    /// The work of the newest step typed into it.
    pub item: String,
    /// Where it stands, its mark first.
    pub state: (String, Tone),
}

/// A work of the team, on three lines: its title and how it stands, its
/// stage, and the lead's latest word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
    pub item: String,
    pub title: String,
    /// How it stands, its mark first.
    pub status: String,
    pub tone: Tone,
    /// Its steps in the order sent, `›` between one and the next, `·`
    /// between those side by side, then what comes next; each part in its
    /// tone.
    pub stage: Vec<(String, Tone)>,
    /// When it started, as its page says it.
    pub when: String,
    /// When the person stopped it, or else when it started, as its row says
    /// it.
    pub at: String,
    /// Its team is held, and something in it needs the person.
    pub held: bool,
    /// Its team has nothing more to do on it.
    pub over: bool,
    /// It is what its team made of it: an Eval can read it.
    pub done: bool,
    /// A test round of the team, not its own work.
    pub test: bool,
    /// The person stopped it, and may resume it.
    pub resumes: bool,
    /// What its team said of it at its end: its result, or why it has none.
    pub said: Option<Said>,
    /// When it said so, in milliseconds.
    pub ready_at: Option<i64>,
    /// How many files it changed, as its Eval would read them, once known.
    pub files: Option<u64>,
    /// How its results were read, and what the person decided.
    pub read: Results,
    pub given: Vec<Given>,
}

/// What an agent said, and when, as a row says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub by: String,
    pub when: String,
    pub text: String,
}

impl Work {
    /// `2 of 5 steps done`.
    pub fn steps_done(&self) -> String {
        let done = self.given.iter().filter(|g| g.done).count().to_string();
        fill("team.steps_done", &[("n", &done), ("of", &self.given.len().to_string())])
    }

    /// What its row says at its end: what the person decided on its result,
    /// what its Eval found, and its time.
    pub fn ended(&self) -> Vec<(String, Tone)> {
        let read = self.read.now.as_ref();
        let decision = read.and_then(|e| e.decision.clone()).map(|d| (d, Tone::Faint));
        let found = read.and_then(|e| Some((e.found.clone()?, found_tone(e))));
        let parts = [decision, found, Some((self.at.clone(), Tone::Faint))];
        let mut out: Vec<(String, Tone)> = Vec::new();
        for part in parts.into_iter().flatten() {
            if !out.is_empty() {
                out.push((" · ".into(), Tone::Faint));
            }
            out.push(part);
        }
        out
    }
}

/// How what an Eval found is coloured: amber while there is something to see.
pub fn found_tone(e: &weft_core::eval_page::ItemEval) -> Tone {
    if e.clear { Tone::Faint } else { Tone::Amber }
}

/// An agent a work was given to, or will be: what it was asked or said, and
/// how that went, its tries in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Given {
    pub agent: String,
    pub text: String,
    pub tone: Tone,
    pub asides: Vec<String>,
    /// Its pane, or the session it had.
    pub pane: Option<u32>,
    pub session: Option<String>,
    pub done: bool,
}

/// The first line of a text that says something.
fn first_line(text: Option<&str>) -> Option<String> {
    let mut lines = text.unwrap_or_default().lines().map(str::trim);
    lines.find(|l| !l.is_empty()).map(str::to_string)
}

/// Whom a run was given to, in words.
/// `stopped`: when the person stopped the work it is on, if they did.
fn given(g: &team::Given, stopped: Option<Option<i64>>, now: i64, zone: i64) -> Given {
    let (said, title) = (first_line(g.said.as_deref()), first_line(g.title.as_deref()));
    let at = |t: i64| weft_core::sessions::when(t, now, zone);
    let failed: Vec<String> = g.failed_at.iter().map(|t| at(*t)).collect();
    let tries = g.tries.unwrap_or(1);
    let (text, tone, aside) = match g.state {
        GivenState::Working => {
            let asked = title.unwrap_or_else(|| word("team.working").into());
            let since = g.sent_at.map(at).map(|at| match tries {
                0 | 1 => fill("team.since", &[("at", &at)]),
                n => fill("team.try_since", &[("n", &n.to_string()), ("at", &at)]),
            });
            (format!("● {asked}"), Tone::Teal, since)
        }
        GivenState::Failed => {
            let at = failed.last().map(String::as_str).unwrap_or_default();
            let n = g.failed.unwrap_or(0).to_string();
            let how = match g.of {
                Some(1) => format!("{} {at}", word("team.failed")),
                _ => fill("team.failed_at", &[("n", &n), ("at", at)]),
            };
            let cause = first_line(g.cause.as_deref()).map(|c| format!(", {c}"));
            let text = said.or(title).unwrap_or_else(|| word("team.failed").into());
            let how = format!("{}{}", how.trim_end(), cause.unwrap_or_default());
            (text, Tone::Amber, Some(how))
        }
        GivenState::Done => {
            let done = g.reported_at.map(at).map(|at| match g.times {
                Some(n @ 2..) => fill("team.times_done_at", &[("n", &n.to_string()), ("at", &at)]),
                _ => fill("team.done_at", &[("at", &at)]),
            });
            (said.or(title).unwrap_or_else(|| word("team.done").into()), Tone::Plain, done)
        }
        GivenState::Stopped => {
            let text = title.unwrap_or_else(|| word("team.stopped").into());
            let at = stopped.flatten().map(|t| fill("team.stopped_at", &[("at", &at(t))]));
            (text, Tone::Plain, Some(at.unwrap_or_else(|| word("team.stopped").into())))
        }
        GivenState::Unknown => (word("session.unknown").into(), Tone::Faint, None),
        GivenState::Queued if stopped.is_some() => {
            let text = title.unwrap_or_else(|| word("team.queued").into());
            (text, Tone::Plain, Some(word("unit.not_sent").into()))
        }
        GivenState::Queued | GivenState::Waits => {
            let text = match &g.after[..] {
                [] if g.state == GivenState::Queued => word("team.queued").to_string(),
                [] => word("team.not_asked").to_string(),
                [one] => fill("team.after_agent", &[("agent", one)]),
                all => fill("team.waits_for_all", &[("n", &all.len().to_string())]),
            };
            (text, Tone::Faint, None)
        }
    };
    let app = g.app.clone().filter(|a| !a.is_empty());
    let line: Vec<String> = app.into_iter().chain(aside).collect();
    // Each try but the last one, which the line over it says.
    let earlier = failed.iter().enumerate().take(tries.max(1) as usize - 1);
    let earlier =
        earlier.map(|(i, at)| fill("team.try_failed", &[("n", &(i + 1).to_string()), ("at", at)]));
    Given {
        agent: g.name.as_ref().unwrap_or(&g.agent).clone(),
        text,
        tone,
        asides: std::iter::once(line.join(" · "))
            .filter(|l| !l.is_empty())
            .chain(earlier)
            .collect(),
        pane: g.pane,
        session: g.session.as_ref().map(|s| format!("{}/{}", s.harness, s.session)),
        done: g.state == GivenState::Done,
    }
}

/// One of a team's agents, as its page shows it: its file, read only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub app: String,
    pub file: String,
    pub body: String,
}

/// The agent `name` of the team a view says.
pub fn member(view: &TeamView, name: &str) -> Option<Member> {
    let a = view.agent(name)?;
    Some(Member {
        name: name.to_string(),
        app: with_effort(view, name, a.execution.title.clone()),
        file: format!("agents/{name}.md"),
        body: a.body.clone(),
    })
}

/// A team, as its screens show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Team {
    pub name: String,
    pub title: String,
    pub does: String,
    pub running: bool,
    /// Made in a pane and never saved: it never runs.
    pub draft: bool,
    /// A test round runs it.
    pub trial: bool,
    pub standing: Standing,
    /// How many things need the person, as `weft_core` counts them.
    pub needs: usize,
    /// NEEDS YOU: staged steps and cards, newest first.
    pub needs_you: Vec<Row>,
    /// Its coach, when it has one.
    pub coach: Option<Coach>,
    pub starts: Vec<Start>,
    /// When a trigger runs it next, while it is on.
    pub next: Option<i64>,
    pub rows: Rows,
    pub work: Vec<Work>,
    /// Its settings: its run's Eval on its own, its coach on its own.
    pub auto_eval: bool,
    pub auto_coach: bool,
}

/// A team's name as the screens say it: `release-notes` is "release notes".
pub fn title_of(name: &str) -> String {
    name.replace('-', " ")
}

/// The team one of whose steps had the session `harness/id`.
pub fn team_of_session(views: &[TeamView], key: &str) -> Option<String> {
    let (harness, id) = key.split_once('/')?;
    let had = |g: &team::Given| {
        g.session.as_ref().is_some_and(|s| s.harness == harness && s.session == id)
    };
    let of = views.iter().find(|v| v.work.iter().flat_map(|w| &w.assigned).any(had));
    of.map(|v| v.weave.clone())
}

/// The team and agent whose pane `pane` is, by every team's view: one of many
/// by its own name.
pub fn pane_of(views: &[TeamView], pane: u32) -> Option<(String, String)> {
    views.iter().find_map(|v| {
        let a = v.agents.iter().find(|a| a.panes.contains(&pane))?;
        let named = v.rows.panes.iter().find(|p| p.pane == Some(pane));
        let name = named.and_then(|p| p.name.as_ref()).unwrap_or(&a.name);
        Some((v.weave.clone(), name.clone()))
    })
}

impl Team {
    /// The team the daemon's view says, its work named by `title` (an item's
    /// root Ask to its work's title), at `now` (milliseconds), `zone` the
    /// Mac's distance from UTC.
    pub fn of(
        view: &TeamView,
        title: &dyn Fn(&str) -> Option<String>,
        now: i64,
        zone: i64,
    ) -> Team {
        let running = view.running;
        let unread = team::Settings::default();
        let team = view.team.as_ref().unwrap_or(&unread);
        let silent = minutes(team.limits.silent_after.as_deref().unwrap_or("10m"));
        let seen = Seen { view, title, silent, now, zone };
        let mut rows = rows_of(&seen);
        let work: Vec<Work> = view.work.iter().map(|w| seen.work(w)).collect();
        let needs_you = placed(seen.needs_you(), &mut rows, &work);

        Team {
            title: title_of(&view.weave),
            name: view.weave.clone(),
            does: team.does.clone(),
            running,
            draft: view.draft,
            trial: view.trial,
            standing: standing_of(view),
            needs: view.needs(),
            needs_you,
            coach: coach_of(view, &|item| seen.title_of(item), now, zone),
            starts: seen.starts(team),
            next: team.on.iter().filter_map(|t| t.next).filter(|_| running).min(),
            rows,
            work,
            auto_eval: team.auto_eval,
            auto_coach: team.auto_coach,
        }
    }

    /// The work that is over and folded away: all but the newest few, any
    /// that waits for its Resume, and any with something in it that needs the
    /// person.
    pub fn earlier(&self) -> Vec<usize> {
        const SHOWN: usize = 3;
        let over = self.work.iter().enumerate().filter(|(_, w)| w.over && !w.resumes).skip(SHOWN);
        let asks = |i: usize| self.needs_you.iter().any(|r| r.work == Some(i));
        over.map(|(i, _)| i).filter(|i| !asks(*i)).collect()
    }
}

/// Where a team stands, by what the daemon says of its run.
fn standing_of(view: &TeamView) -> Standing {
    let lead_gone = view.cards.iter().any(|c| c.kind == CardKind::LeadGone);
    match (view.running, lead_gone) {
        (false, _) => Standing::Stopped,
        _ if view.stopping => Standing::Stopping,
        (true, true) => Standing::WaitsForYou,
        _ if view.held => Standing::Held,
        _ if !view.at_work() => Standing::Ready,
        (true, false) => Standing::Working,
    }
}

/// The daemon's view of a team as it is shown now, and what names the things
/// in it.
struct Seen<'a> {
    view: &'a TeamView,
    /// The title of an item's work, by its root Ask.
    title: &'a dyn Fn(&str) -> Option<String>,
    /// How many minutes an agent may say nothing.
    silent: String,
    now: i64,
    zone: i64,
}

impl Seen<'_> {
    /// What a work is called.
    fn title_of(&self, item: &str) -> String {
        let known = self.view.items.get(item);
        if known.is_some_and(|i| i.trial) {
            return word("team.test_round").to_string();
        }
        let told = known.and_then(|i| i.title.clone());
        told.or_else(|| (self.title)(item)).unwrap_or_else(|| item.to_string())
    }

    /// The agent of the step a card names, by its id or its pane.
    fn agent_of(&self, card: &Card) -> String {
        let found = self.view.items.steps().rev().find(|st| {
            card.step.as_ref() == Some(&st.id) || (card.pane.is_some() && st.pane == card.pane)
        });
        found.map(|st| st.agent.clone()).unwrap_or_default()
    }

    /// The work a card is about: its own, or the one whose step it names.
    fn item_of(&self, card: &Card) -> Option<String> {
        let has = |i: &team::Item| i.steps.iter().any(|st| card.step.as_ref() == Some(&st.id));
        let found = || self.view.items.0.iter().find(|(_, i)| has(i)).map(|(id, _)| id.clone());
        card.item.clone().or_else(found)
    }

    /// The lead's name, when the team has one.
    fn lead(&self) -> Option<String> {
        self.view.lead_agent().map(|a| a.name.clone())
    }

    /// One work of the team, as `weft_core` says it stands.
    fn work(&self, w: &team::Run) -> Work {
        let (view, now, zone) = (self.view, self.now, self.zone);
        let none = team::Item::default();
        let i = view.items.get(&w.item).unwrap_or(&none);
        let (status, tone) = work_status(view, w, now, zone);
        let stopped = (w.state == RunState::Stopped).then_some(i.stopped_at);
        let when = said_at(i.at.unwrap_or(0), now, zone);
        // Who says how it ended: the lead, or a team's first agent.
        let ends = || {
            let first = || Some(view.agents.first()?.name.clone());
            self.lead().or_else(first).unwrap_or_default()
        };
        Work {
            item: w.item.clone(),
            title: self.title_of(&w.item),
            status,
            tone,
            stage: stage_of(view, w),
            at: match stopped.flatten() {
                Some(at) => said_at(at, now, zone),
                None => when.clone(),
            },
            when,
            held: w.state == RunState::Held && w.needs > 0,
            over: w.over,
            done: w.state == RunState::Done,
            test: i.trial,
            resumes: i.resumes,
            said: i.said.clone().filter(|_| w.over).map(|text| Said {
                by: ends(),
                when: said_at(i.ready_at.unwrap_or(0), now, zone),
                text,
            }),
            ready_at: i.ready_at,
            files: i.files,
            read: Results::default(),
            given: w.assigned.iter().map(|g| given(g, stopped, now, zone)).collect(),
        }
    }
}

/// The app line of `agent`: its app, and its effort when it has one.
fn with_effort(view: &TeamView, agent: &str, app: String) -> String {
    match view.agent(agent).and_then(|a| a.execution.effort.as_deref()) {
        Some(e) => fill("team.effort", &[("app", &app), ("effort", e)]),
        None => app,
    }
}

/// When the oldest of `agent`'s steps at work on run `item` was sent, or of
/// any agent's when none is named.
fn at_work_since(view: &TeamView, item: &str, agent: Option<&str>) -> Option<i64> {
    use StepState as S;
    let steps = view.items.get(item)?.steps.iter();
    steps
        .filter(|st| matches!(st.state, S::Sending | S::Delivered | S::Unproven))
        .filter(|st| agent.is_none_or(|a| st.agent == a))
        .filter_map(|st| st.sent_at)
        .min()
}

/// How a work row says its run stands, by `weft_core`'s state for it.
fn work_status(view: &TeamView, w: &team::Run, now: i64, zone: i64) -> (String, Tone) {
    match w.state {
        RunState::Trial => (word("state.ended").to_string(), Tone::Muted),
        RunState::Testing => (format!("● {}", word("team.testing")), Tone::Teal),
        RunState::Done => (format!("✓ {}", word("team.done")), Tone::Teal),
        RunState::NotDone => (format!("□ {}", word("team.not_done")), Tone::Red),
        RunState::Stopped => (format!("□ {}", word("team.stopped")), Tone::Muted),
        RunState::Held if w.needs > 0 => {
            let said = match w.needs {
                1 => word("team.held_need_one").to_string(),
                n => fill("team.held_need_n", &[("n", &n.to_string())]),
            };
            (format!("■ {said}"), Tone::Amber)
        }
        RunState::Held => (format!("◌ {}", word("team.held")), Tone::Muted),
        RunState::NeedsYou => (format!("■ {}", word("team.needs_you")), Tone::Amber),
        RunState::Pending => {
            let time = crate::tree_view::clock(w.wake.unwrap_or(0), zone);
            (format!("◆ {}", fill("team.pending_until", &[("time", &time)])), Tone::Orange)
        }
        RunState::Working if w.at_work > 1 => {
            let said = fill("team.n_at_work", &[("n", &w.at_work.to_string())]);
            (format!("● {said}"), Tone::Teal)
        }
        RunState::Working => match at_work_since(view, &w.item, None) {
            Some(sent) => {
                (format!("● {} · {}", word("team.working"), lasted(now - sent)), Tone::Teal)
            }
            None => (format!("● {}", word("team.working")), Tone::Teal),
        },
        RunState::Unknown => (format!("? {}", word("session.unknown")), Tone::Muted),
    }
}

/// A work's stage: its steps in the order sent, then what comes next or what
/// it waits for on its own. One not done ends with what was last said of it.
fn stage_of(view: &TeamView, w: &team::Run) -> Vec<(String, Tone)> {
    let stopped = format!("□ {}", word("team.stopped"));
    let mut out: Vec<(String, Tone)> = Vec::new();
    let next = |out: &mut Vec<(String, Tone)>, sep: &str| {
        if !out.is_empty() {
            out.push((format!(" {sep} "), Tone::Faint));
        }
    };
    for group in &w.stage {
        next(&mut out, "›");
        for (i, e) in group.iter().enumerate() {
            if i > 0 {
                out.push((" · ".into(), Tone::Faint));
            }
            let (mark, tone) = match e.mark {
                GivenState::Working => ("●", Tone::Teal),
                GivenState::Failed => ("■", Tone::Amber),
                GivenState::Done => ("✓", Tone::Muted),
                GivenState::Stopped => (stopped.as_str(), Tone::Muted),
                _ => ("?", Tone::Muted),
            };
            let copies = match e.copies.unwrap_or(1) {
                1 => String::new(),
                n => format!(" ×{n}"),
            };
            let tried = match e.tries.unwrap_or(1) {
                1 => String::new(),
                n => format!(" {}", fill("team.try_n", &[("n", &n.to_string())])),
            };
            out.push((format!("{} {mark}{tried}{copies}", e.agent), tone));
        }
    }
    let wakes = view.wakes.iter().filter(|k| k.item == w.item);
    let wake = wakes.min_by_key(|k| k.at.unwrap_or(0)).map(|k| &k.text);
    let last = w.last.as_ref().and_then(|l| Some((&l.agent, first_line(Some(&l.said))?)));
    if let Some(n) = &w.next {
        let held = w.state == RunState::Held || n.why == Some(Waits::Held);
        let why = match n.after.is_empty() {
            _ if held => word("team.held").to_string(),
            true => word("team.next").to_string(),
            false => fill("team.after_agent", &[("agent", &n.after.join(", "))]),
        };
        next(&mut out, "›");
        out.push((format!("{} ◌ {why}", n.agent), Tone::Muted));
    } else if let Some(text) = wake.filter(|t| !t.trim().is_empty()) {
        next(&mut out, "›");
        out.push((text.clone(), Tone::Muted));
    } else if let Some((agent, last)) = last {
        next(&mut out, "›");
        out.push((format!("{agent}: {last}"), Tone::Muted));
    }
    out
}

/// The team a view of `client` tells, as each screen and the bell show it.
pub fn shown(client: &crate::daemon::ProjectClient, view: &TeamView, now: i64) -> Team {
    let title =
        |item: &str| client.units.iter().find(|u| u.ask_id == item).map(|u| u.title.clone());
    let mut team = Team::of(view, &title, now, client.zone);
    for w in &mut team.work {
        w.read = weft_core::eval_page::results(&client.work.record, &w.item, w.ready_at);
    }
    for r in team.needs_you.iter_mut().filter(|r| r.asks) {
        let said = r.pane.and_then(|p| client.agent(p)?.asks_for());
        if let (Some(said), Some(agent)) = (said, &r.agent) {
            (r.title, r.short) = (format!("{agent} {said}"), capital(&said));
        }
    }
    team
}
