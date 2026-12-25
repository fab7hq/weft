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

/// Whom a row is about: an agent, the lead, or its work alone.
enum Owner {
    Agent(String),
    Lead,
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

/// A team's rows and the lines between them, in `lanes` lanes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rows {
    pub lines: Vec<Line>,
    pub edges: Vec<Edge>,
    pub lanes: usize,
    /// Each pane the lead's agents work in, under the lead in the tree.
    pub panes: Vec<AgentPane>,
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

/// The team's coach and what its screen shows beside its pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coach {
    pub name: String,
    pub app: String,
    /// Its pane while a round runs.
    pub pane: Option<u32>,
    /// Where it stands: proposing while a change waits, coaching while a
    /// round runs.
    pub state: Option<String>,
    /// WHAT WENT WRONG's head: since its last round, when it had one.
    pub since: String,
    /// The day of that round.
    pub since_day: Option<String>,
    /// What went wrong, grouped, the largest first; then Weft's own
    /// defects, with no count.
    pub wrong: Vec<Wrong>,
    /// The change it proposed, waiting for Save or Drop.
    pub proposed: Option<Proposed>,
    /// Every change it made, newest first.
    pub changes: Vec<Change>,
}

/// One group of what went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wrong {
    pub title: String,
    pub about: String,
    pub count: Option<usize>,
    /// What kind it is, which names its screen; none for Weft's own defects.
    pub kind: Option<String>,
    /// Each time it happened, newest first.
    pub cases: Vec<Case>,
}

/// One time something went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    /// Whom, and when.
    pub said: Said,
    /// The work it was on.
    pub item: Option<String>,
    pub title: String,
}

/// A change the coach proposed: its card, its line, what it changes, and
/// whether a test round of the team runs with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposed {
    pub id: String,
    pub line: String,
    pub edits: Vec<Edit>,
    /// When it proposed it.
    pub when: String,
    pub testing: bool,
}

/// A change the coach made: its commit, its line, and what it did since.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub commit: String,
    pub line: String,
    pub about: String,
    pub edits: Vec<Edit>,
    /// When it was made.
    pub when: String,
    /// Undone: drawn faint, with no Undo.
    pub undone: bool,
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

/// A period as the folder writes it (`10m`, `2h`, `1d`), as the screens say it.
pub fn when(every: &str) -> String {
    let (n, unit) = every.split_at(every.len().saturating_sub(1));
    match (unit, n) {
        ("m", n) => fill("team.minutes", &[("n", n)]),
        ("h", n) => fill("team.hours", &[("n", n)]),
        ("d", "1") => word("team.day").to_string(),
        ("d", n) => fill("team.days", &[("n", n)]),
        _ => every.to_string(),
    }
}

/// When a trigger comes next: in minutes within the hour, its time of day
/// within a day, else in days.
pub(crate) fn next_time(next: i64, now: i64, zone: i64) -> String {
    let n = ((next - now).max(0) + 59_999) / 60_000;
    match n {
        0..60 => fill("team.next_in", &[("n", &n.to_string())]),
        60..=1440 => fill("team.next_at", &[("time", &crate::tree_view::clock(next, zone))]),
        _ => fill("team.next_in_days", &[("n", &((n + 1439) / 1440).to_string())]),
    }
}

/// An `at` trigger as its line says it: its days, its time, its zone's city.
fn at_said(at: &str, zone: Option<&str>, days: &[String]) -> String {
    const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    let on: Vec<usize> = days.iter().filter_map(|d| DAYS.iter().position(|n| d == n)).collect();
    let name = |i: usize| word(&format!("team.day_{}", DAYS[i])).to_string();
    let run = on.windows(2).all(|w| w[1] == w[0] + 1);
    let days = match on.as_slice() {
        [] => word("team.every_day").to_string(),
        [first, .., last] if run && on.len() >= 3 => format!("{}–{}", name(*first), name(*last)),
        _ => on.iter().map(|i| name(*i)).collect::<Vec<_>>().join(", "),
    };
    let said = fill("team.at_days", &[("days", &days), ("at", at)]);
    match zone {
        Some(zone) => {
            let city = zone.rsplit('/').next().unwrap_or(zone).replace('_', " ");
            fill("team.at_zone", &[("said", &said), ("city", &city)])
        }
        None => said,
    }
}

/// A time as a row says it, nothing when there is none.
fn said_at(at: i64, now: i64, zone: i64) -> String {
    if at > 0 { day_time(at, now, zone) } else { String::new() }
}

fn minutes(every: &str) -> String {
    match every.split_at(every.len().saturating_sub(1)) {
        (n, "h") => n.parse::<u64>().map_or(n.to_string(), |n| (n * 60).to_string()),
        (n, "d") => n.parse::<u64>().map_or(n.to_string(), |n| (n * 24 * 60).to_string()),
        (n, _) => n.to_string(),
    }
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
        let (name, running, trial) = (view.weave.clone(), view.running, view.trial);
        let unread = team::Settings::default();
        let team = view.team.as_ref().unwrap_or(&unread);
        let lead_gone = view.cards.iter().any(|c| c.kind == CardKind::LeadGone);
        let standing = match (running, lead_gone) {
            (false, _) => Standing::Stopped,
            _ if view.stopping => Standing::Stopping,
            (true, true) => Standing::WaitsForYou,
            _ if view.held => Standing::Held,
            _ if !view.at_work() => Standing::Ready,
            (true, false) => Standing::Working,
        };
        let title_of_item = |item: &str| {
            if view.items.get(item).is_some_and(|i| i.trial) {
                return word("team.test_round").to_string();
            }
            let told = view.items.get(item).and_then(|i| i.title.clone());
            told.or_else(|| title(item)).unwrap_or_else(|| item.to_string())
        };
        // The agent of the step a card names, by its id or its pane.
        let agent_of = |card: &Card| -> String {
            let found = view.items.steps().rev().find(|st| {
                card.step.as_ref() == Some(&st.id) || (card.pane.is_some() && st.pane == card.pane)
            });
            found.map(|st| st.agent.clone()).unwrap_or_default()
        };
        // The work a card is about: its own, or the one whose step it names.
        let item_of = |card: &Card| -> Option<String> {
            let has = |i: &team::Item| i.steps.iter().any(|st| card.step.as_ref() == Some(&st.id));
            let found = || view.items.0.iter().find(|(_, i)| has(i)).map(|(id, _)| id.clone());
            card.item.clone().or_else(found)
        };
        let silent = minutes(team.limits.silent_after.as_deref().unwrap_or("10m"));

        let mut needs_you: Vec<(Owner, Row)> = Vec::new();
        for st in &view.staged {
            let first = st.text.lines().next().unwrap_or_default().trim().to_string();
            let about = match (st.why, st.lost.is_empty()) {
                (Waits::NotStarted, _) => fill("team.staged_not_started", &[("agent", &st.agent)]),
                (_, true) => word("team.staged_about").to_string(),
                (_, false) => fill("team.staged_without", &[("agents", &st.lost.join(", "))]),
            };
            let at = st.at.unwrap_or(0);
            needs_you.push((
                Owner::Agent(st.agent.clone()),
                Row {
                    id: st.id.clone(),
                    title: fill("team.staged_title", &[("step", &first)]),
                    short: word("team.staged_title_short").to_string(),
                    about,
                    agent: Some(st.agent.clone()),
                    item: st.item.clone(),
                    pane: None,
                    text: st.text.clone(),
                    at,
                    when: said_at(at, now, zone),
                    button: Some(RowAct::Send),
                    dismiss: false,
                    read: st.read,
                    notice: true,
                    asks: false,
                    click: Some(RowAct::Show),
                    more: vec![RowAct::Edit, RowAct::Drop],
                    work: None,
                },
            ));
        }
        let lead = view.lead_agent().map(|a| a.name.clone());
        let coach = view.coach_agent().map(|a| a.name.clone());
        // A change offered is the coach's screen's.
        for c in view.cards.iter().filter(|c| c.kind != CardKind::Proposal) {
            use CardKind as K;
            let item = item_of(c);
            let on_item = || {
                let shown = item.as_deref().map(title_of_item).unwrap_or_default();
                fill("team.on_item", &[("title", &shown)])
            };
            let of = c.agent.clone().unwrap_or_default();
            let why = || c.why.clone().unwrap_or_default();
            let (title, about) = match c.kind {
                K::CoachFailed => {
                    (word("team.coach_failed").to_string(), c.text.clone().unwrap_or_default())
                }
                K::CoachOff => (word("team.coach_off").to_string(), String::new()),
                K::LeadGone => {
                    (word("team.lead_gone").to_string(), word("team.lead_gone_about").to_string())
                }
                K::Exited => (word("team.stopped_twice").to_string(), on_item()),
                K::Stalled => (fill("team.silent", &[("n", &silent)]), on_item()),
                K::NotStarted => (word("team.not_started").to_string(), on_item()),
                K::WatchFailed => {
                    let watch = c.watch.as_deref().unwrap_or_default();
                    (fill("team.watch_failed", &[("watch", watch)]), why())
                }
                K::AsksYou => (
                    fill("team.app_asks_of", &[("agent", &of)]),
                    item.as_ref().map(|_| on_item()).unwrap_or_default(),
                ),
                K::Failed => {
                    let step = view.items.steps().find(|st| c.step.as_ref() == Some(&st.id));
                    let lead = lead.as_deref().unwrap_or("lead");
                    let agent = step.map_or(lead, |st| &st.agent);
                    (
                        fill("team.step_failed_of", &[("agent", agent)]),
                        step.and_then(|st| st.cause.clone()).unwrap_or_else(why),
                    )
                }
                // A step that may not have reached its agent.
                K::Unproven | K::NotTheAsk | K::NotSent | K::Unconfirmed => {
                    (word("team.unproven").to_string(), on_item())
                }
                K::Proposal | K::Unknown => (word("session.unknown").to_string(), on_item()),
            };
            let open = c.pane.map(|_| RowAct::Open);
            let (button, click) = match c.kind {
                K::LeadGone => (Some(RowAct::Restart), open),
                K::Failed => (Some(RowAct::Resume), open),
                K::WatchFailed | K::CoachFailed | K::CoachOff => (None, None),
                // It goes once its person has answered it, in its pane.
                K::AsksYou => (open, open),
                _ => (open, open.or(item.as_ref().map(|_| RowAct::Work))),
            };
            let owner = match c.kind {
                K::WatchFailed => Owner::Work,
                K::CoachFailed | K::CoachOff => Owner::Agent(coach.clone().unwrap_or_default()),
                K::LeadGone => Owner::Lead,
                K::AsksYou => Owner::Agent(of),
                _ => Owner::Agent(agent_of(c)),
            };
            let short = match c.kind {
                K::AsksYou => word("team.app_asks").to_string(),
                K::Failed => word("team.step_failed").to_string(),
                _ => title.clone(),
            };
            let agent = match &owner {
                Owner::Agent(agent) if !agent.is_empty() => Some(agent.clone()),
                Owner::Lead => lead.clone(),
                _ => None,
            };
            let at = c.at.unwrap_or(0);
            needs_you.push((
                owner,
                Row {
                    id: c.id.clone(),
                    title,
                    short,
                    about,
                    agent,
                    item,
                    pane: c.pane,
                    text: String::new(),
                    at,
                    when: said_at(at, now, zone),
                    button,
                    // Every card may go unanswered: no fix needed.
                    dismiss: !c.read,
                    read: c.read,
                    notice: c.kind != K::AsksYou,
                    asks: c.kind == K::AsksYou,
                    click,
                    more: Vec::new(),
                    work: None,
                },
            ));
        }
        needs_you.sort_by_key(|(_, r)| std::cmp::Reverse(r.at));

        // What starts the work: each trigger.
        let mut starts: Vec<Start> = Vec::new();
        for t in &team.on {
            let watched = |c: &Card| c.kind == CardKind::WatchFailed && c.watch == t.watch;
            let failed = t.watch.is_some() && view.cards.iter().any(watched);
            let next = t.next.filter(|_| running && t.at.is_none());
            let short = match (&t.watch, &t.at) {
                (Some(watch), _) => fill("team.watches_short", &[("watch", watch)]),
                (_, Some(at)) => at_said(at, t.zone.as_deref(), &t.days),
                _ => {
                    let every = when(t.every.as_deref().unwrap_or_default());
                    fill("team.every_short", &[("when", &every)])
                }
            };
            let said = match (failed, next) {
                (true, _) => format!("■ {short}: {}", word("team.failed")),
                (false, Some(next)) => format!("{short} · {}", next_time(next, now, zone)),
                (false, None) => short,
            };
            starts.push(Start { said, failed, watch: t.watch.clone() });
        }
        let draft = view.draft;
        let scheduled = team.on.iter().find(|t| t.at.is_some() || t.every.is_some());
        let then = match scheduled {
            Some(t) if draft => match (&t.at, t.every.as_deref()) {
                (Some(at), _) => {
                    Some(fill("team.first_run_at", &[("time", at.trim_end_matches('Z'))]))
                }
                (None, every) => {
                    let after = match every.unwrap_or_default() {
                        "1d" => word("team.one_day").to_string(),
                        every => when(every),
                    };
                    Some(fill("team.first_run_in", &[("when", &after)]))
                }
            },
            _ if !draft && !trial && !team.on.is_empty() => Some(word("team.or_start").to_string()),
            _ => None,
        };
        starts.extend(then.map(|said| Start { said, failed: false, watch: None }));
        let next = team.on.iter().filter_map(|t| t.next).filter(|_| running).min();

        let mut rows = rows_of(view, &agent_of, &silent, &title_of_item, now, zone);

        // Its work, newest first, as `weft_core` says it stands.
        let ends = lead.or_else(|| Some(view.agents.first()?.name.clone())).unwrap_or_default();
        let none = team::Item::default();
        let work: Vec<Work> = view
            .work
            .iter()
            .map(|w| {
                let i = view.items.get(&w.item).unwrap_or(&none);
                let (status, tone) = work_status(view, w, now, zone);
                let stopped = (w.state == RunState::Stopped).then_some(i.stopped_at);
                let when = said_at(i.at.unwrap_or(0), now, zone);
                Work {
                    item: w.item.clone(),
                    title: title_of_item(&w.item),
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
                        by: ends.clone(),
                        when: said_at(i.ready_at.unwrap_or(0), now, zone),
                        text,
                    }),
                    ready_at: i.ready_at,
                    files: i.files,
                    read: Results::default(),
                    given: w.assigned.iter().map(|g| given(g, stopped, now, zone)).collect(),
                }
            })
            .collect();
        let needs_you = placed(needs_you, &mut rows, &work);

        Team {
            title: title_of(&name),
            name,
            does: team.does.clone(),
            running,
            draft,
            trial,
            standing,
            needs: view.needs(),
            needs_you,
            coach: coach_of(view, &title_of_item, now, zone),
            starts,
            next,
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

/// A time as a short duration: minutes within the hour, hours within the
/// day, else days.
fn lasted(ms: i64) -> String {
    let n = ms.max(0) / 60_000;
    let (key, n) = match n {
        0..60 => ("team.short_minutes", n),
        60..1440 => ("team.short_hours", n / 60),
        _ => ("team.short_days", n / 1440),
    };
    fill(key, &[("n", &n.to_string())])
}

/// The app line of `agent`: its app, and its effort when it has one.
fn with_effort(view: &TeamView, agent: &str, app: String) -> String {
    match view.agent(agent).and_then(|a| a.execution.effort.as_deref()) {
        Some(e) => fill("team.effort", &[("app", &app), ("effort", e)]),
        None => app,
    }
}

/// A day as a row says it, without its time: `Nov 28`, `Today`.
fn day(at: i64, now: i64, zone: i64) -> String {
    let said = day_time(at, now, zone);
    said.rsplit_once(' ').map_or(said.clone(), |(d, _)| d.to_string())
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

/// What the coach is at: proposing while its change waits for the person,
/// coaching while its round runs.
fn coach_state(view: &TeamView) -> Option<&'static str> {
    let offers = view.cards.iter().any(|c| c.kind == CardKind::Proposal && !c.read);
    let round = view.coach.as_ref().is_some_and(|c| c.round);
    match (offers, round) {
        (true, _) => Some(word("team.proposing")),
        (_, true) => Some(word("team.coaching")),
        _ => None,
    }
}

/// The team's coach, and what its screen shows: what went wrong since its
/// last round, the change it proposed, every change it made.
fn coach_of(view: &TeamView, title: &dyn Fn(&str) -> String, now: i64, zone: i64) -> Option<Coach> {
    let row = view.rows.rows.iter().find(|r| r.kind == RowKind::Coach)?;
    let none = team::Coach::default();
    let c = view.coach.as_ref().unwrap_or(&none);
    let offered = view.cards.iter().filter(|card| card.kind == CardKind::Proposal && !card.read);
    let proposed = offered.max_by_key(|card| card.at.unwrap_or(0)).map(|card| Proposed {
        id: card.id.clone(),
        line: card.line.clone().unwrap_or_default(),
        edits: card.edits.clone(),
        when: said_at(card.at.unwrap_or(0), now, zone),
        testing: card.testing,
    });
    let state = coach_state(view).map(str::to_string);
    let since_day = c.at.map(|at| day(at, now, zone));
    let since = match &since_day {
        Some(day) => fill("team.went_wrong_since", &[("when", &day.to_uppercase())]),
        None => word("team.went_wrong").to_string(),
    };
    let mut wrong: Vec<Wrong> = view
        .went_wrong
        .iter()
        .map(|g| {
            let cases: Vec<Case> = g
                .cases
                .iter()
                .rev()
                .map(|c| {
                    let on = c.item.as_deref().map(title).unwrap_or_default();
                    Case {
                        said: Said {
                            by: c.agent.clone().unwrap_or_default(),
                            when: said_at(c.at.unwrap_or(0), now, zone),
                            text: first_line(c.text.as_deref()).unwrap_or_else(|| on.clone()),
                        },
                        item: c.item.clone(),
                        title: on,
                    }
                })
                .collect();
            let newest = g.cases.last().and_then(|c| c.by.as_deref().or(c.agent.as_deref()));
            Wrong {
                title: fill(
                    &format!("team.kind_{}", g.kind),
                    &[("agent", newest.unwrap_or_default())],
                ),
                about: cases.first().map(|c| c.said.text.clone()).unwrap_or_default(),
                count: Some(cases.len()),
                kind: Some(g.kind.clone()),
                cases,
            }
        })
        .collect();
    wrong.extend(c.issues.iter().map(|i| Wrong {
        title: fill("team.weft_issue", &[("text", &i.text)]),
        about: String::new(),
        count: None,
        kind: None,
        cases: Vec::new(),
    }));
    let changes = c.changes.iter().rev().map(|ch| {
        let when = day(ch.at.unwrap_or(0), now, zone);
        let largest = ch.before.iter().max_by(|(ka, a), (kb, b)| a.cmp(b).then_with(|| kb.cmp(ka)));
        let about = match largest {
            _ if ch.undone => {
                let undone = day(ch.undone_at.unwrap_or(0), now, zone);
                fill("team.change_undone", &[("when", &when), ("undone", &undone)])
            }
            Some((kind, n)) => fill(
                "team.change_since",
                &[
                    ("when", &when),
                    ("kind", word(&format!("team.count_{kind}"))),
                    ("before", &n.to_string()),
                    ("after", &ch.after.get(kind).unwrap_or(&0).to_string()),
                ],
            ),
            None => when,
        };
        Change {
            commit: ch.commit.clone(),
            line: ch.line.clone(),
            about,
            edits: ch.edits.clone(),
            when: said_at(ch.at.unwrap_or(0), now, zone),
            undone: ch.undone,
        }
    });
    Some(Coach {
        name: row.agent.clone(),
        app: with_effort(view, &row.agent, row.app.clone().unwrap_or_default()),
        pane: c.pane.or(row.pane),
        state,
        since,
        since_day,
        wrong,
        proposed,
        changes: changes.collect(),
    })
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

/// Words that follow a name, as they stand on their own.
pub fn capital(said: &str) -> String {
    let mut chars = said.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// Each row put as a leaf of the work it is about, if that work is shown.
/// An agent's row with more than one unread says how many.
fn placed(rows_of: Vec<(Owner, Row)>, rows: &mut Rows, work: &[Work]) -> Vec<Row> {
    for l in
        rows.lines.iter_mut().filter(|l| matches!(l.kind, Kind::Lead | Kind::Step | Kind::Coach))
    {
        let theirs = |(o, r): &&(Owner, Row)| {
            !r.read
                && (matches!(o, Owner::Agent(a) if *a == l.name)
                    || matches!(o, Owner::Lead) && l.kind == Kind::Lead)
        };
        let n = rows_of.iter().filter(theirs).count();
        if n > 1 {
            let said = fill("team.need_n", &[("n", &n.to_string())]);
            l.state = Some((format!("■ {said}"), Tone::Amber));
        }
    }
    rows_of
        .into_iter()
        .map(|(_, mut row)| {
            row.work = work.iter().position(|w| Some(&w.item) == row.item.as_ref());
            row
        })
        .collect()
}

/// The rows `weft_core` laid out, with the words each one says: an agent's
/// state in its own words when it needs the person, and what it is on.
fn rows_of(
    view: &TeamView,
    agent_of: &dyn Fn(&Card) -> String,
    silent: &str,
    title: &dyn Fn(&str) -> String,
    now: i64,
    zone: i64,
) -> Rows {
    let (running, trial) = (view.running, view.trial);
    let carded = |kinds: &[CardKind]| -> Vec<String> {
        view.cards.iter().filter(|c| kinds.contains(&c.kind)).map(agent_of).collect()
    };
    let unproven = carded(&[CardKind::Unproven, CardKind::NotTheAsk]);
    let failed = carded(&[CardKind::Failed]);
    // What an agent that needs the person says of itself.
    let needs_word = |name: &str| -> String {
        let n = failed.iter().filter(|f| *f == name).count();
        if n > 0 {
            return fill("team.n_failed", &[("n", &n.to_string())]);
        }
        if unproven.iter().any(|u| u == name) {
            return word("team.may_not_have").to_string();
        }
        needs_said(view.agent(name).map(|a| a.state).unwrap_or_default(), silent)
    };
    let has_steps = view.team.as_ref().is_some_and(|t| !t.steps.is_empty());
    let line = |r: &team::Row| {
        let kind = match r.kind {
            RowKind::Lead => Kind::Lead,
            RowKind::Coach => Kind::Coach,
            _ => Kind::Step,
        };
        let agent = r.agent.clone();
        let one_of_many = r.name.as_ref().is_some_and(|n| *n != r.agent);
        let queued = r.queued.first();
        let ready = || Some((format!("○ {}", word("turn.ready")), Tone::Teal));
        let coach = (kind == Kind::Coach).then(|| coach_state(view)).flatten();
        let state = match (kind, r.mark) {
            _ if coach.is_some() => coach.map(|said| (format!("● {said}"), Tone::Teal)),
            (_, Some(Mark::Working)) if r.at_work > 1 => {
                let said = fill("team.n_working", &[("n", &r.at_work.to_string())]);
                Some((format!("● {said}"), Tone::Teal))
            }
            (Kind::Lead, Some(Mark::Working)) => {
                Some((format!("● {}", word("team.deciding")), Tone::Teal))
            }
            // Between its turns, the lead of a running team is ready.
            (Kind::Lead, None) if running && !trial && view.making.is_none() => ready(),
            (_, Some(Mark::Working)) => Some((format!("● {}", word("team.working")), Tone::Teal)),
            (_, Some(Mark::NeedsYou)) => {
                let said = match r.needs {
                    Some(Needs::Failed) => word("team.failed").to_string(),
                    Some(Needs::Unproven | Needs::Unknown) => word("team.may_not_have").to_string(),
                    Some(Needs::WaitsForYou) => needs_said(Stands::WaitsForYou, silent),
                    Some(Needs::StoppedTwice) => needs_said(Stands::StoppedTwice, silent),
                    Some(Needs::Silent) => needs_said(Stands::Silent, silent),
                    Some(Needs::Stopped) => needs_said(Stands::Stopped, silent),
                    None => needs_word(&agent),
                };
                Some((format!("■ {said}"), Tone::Amber))
            }
            _ if queued.is_some() => Some((format!("◌ {}", word("team.queued")), Tone::Muted)),
            (_, Some(Mark::Reported)) => {
                Some((format!("✓ {}", word("team.reported")), Tone::Plain))
            }
            // The coach takes no steps: it is never asked one.
            (Kind::Coach, Some(Mark::NotAsked)) => ready(),
            (_, Some(Mark::NotAsked)) => {
                Some((format!("○ {}", word("team.not_asked")), Tone::Faint))
            }
            (_, Some(Mark::Idle)) => ready(),
            (_, Some(Mark::Unknown)) => {
                Some((format!("? {}", word("session.unknown")), Tone::Muted))
            }
            (_, None) => None,
        };
        // What it is on: the work its steps are at, each with how long;
        // else the work a step of its waits on, and after whom.
        let on: Vec<String> = match kind {
            Kind::Lead => r.items.iter().map(|i| title(i)).collect(),
            // One of many: what it was asked itself, and for how long.
            Kind::Step if one_of_many => {
                let after = queued.filter(|q| !q.after.is_empty()).map(|q| q.after.join(", "));
                let parts = [
                    r.title.clone(),
                    r.on.as_ref().map(|i| title(i)),
                    r.sent_at.map(|sent| lasted(now - sent)),
                    after.map(|a| fill("team.after_agent", &[("agent", &a)])),
                ];
                let said: Vec<String> = parts.into_iter().flatten().collect();
                (!said.is_empty()).then(|| said.join(" · ")).into_iter().collect()
            }
            Kind::Step if !r.items.is_empty() => r
                .items
                .iter()
                .map(|i| match at_work_since(view, i, Some(&agent)) {
                    Some(sent) => format!("{} · {}", title(i), lasted(now - sent)),
                    None => title(i),
                })
                .collect(),
            Kind::Step => queued
                .map(|q| {
                    let shown = title(q.item.as_deref().unwrap_or_default());
                    match q.after.is_empty() {
                        true => shown,
                        false => {
                            let after = fill("team.after_agent", &[("agent", &q.after.join(", "))]);
                            format!("{shown} · {after}")
                        }
                    }
                })
                .into_iter()
                .collect(),
            Kind::Coach => {
                let made = view.coach.iter().flat_map(|c| &c.changes).filter_map(|c| c.at);
                let last = made.max();
                last.map(|at| fill("team.coach_last", &[("when", &day(at, now, zone))]))
                    .into_iter()
                    .collect()
            }
        };
        let app = r.app.clone().unwrap_or_default();
        let app = match (kind, &r.for_each) {
            _ if r.missing => word("team.being_written").to_string(),
            (Kind::Coach, _) => with_effort(view, &agent, app),
            (_, Some(thing)) => format!("{app} · {}", fill("team.for_each", &[("thing", thing)])),
            _ => app,
        };
        let mut notes: Vec<String> = Vec::new();
        if let Some(back) = &r.back {
            notes.push(fill("team.findings_back", &[("agent", back)]));
        }
        if r.after.len() > 1 {
            notes.push(fill("team.waits_for_all", &[("n", &r.after.len().to_string())]));
        }
        match kind {
            Kind::Lead if has_steps => notes.push(word("team.hands_out").to_string()),
            Kind::Lead => notes.push(word("team.picks").to_string()),
            _ => {}
        }
        let dot = match (kind, r.mark) {
            // The lead and the coach take no steps: they have no dot.
            (Kind::Lead | Kind::Coach, _) => Dot::None,
            (_, Some(Mark::Working)) => Dot::Working,
            (_, Some(Mark::Reported)) => Dot::Reported,
            (_, Some(Mark::NeedsYou)) => Dot::NeedsYou,
            _ => Dot::Ring,
        };
        Line {
            kind,
            name: r.name.clone().unwrap_or_else(|| agent.clone()),
            agent,
            app,
            state,
            note: (!notes.is_empty()).then(|| notes.join(" · ")),
            on: (!on.is_empty()).then(|| on.join(", ")),
            dot,
            pane: r.pane,
            lane: r.lane.unwrap_or(0),
            changed: r.changed,
            missing: r.missing,
        }
    };
    // A row of a kind this app does not know is not drawn, nor its lines.
    let known: Vec<usize> =
        (0..view.rows.rows.len()).filter(|i| view.rows.rows[*i].kind != RowKind::Unknown).collect();
    let at = |i: usize| known.iter().position(|k| *k == i);
    let edges = view.rows.edges.iter();
    let edges = edges.filter_map(|e| Some(Edge { from: at(e.from)?, to: at(e.to)?, back: e.back }));
    let panes = view.rows.panes.iter().filter_map(|p| {
        let state = match p.mark {
            Stands::Working => (format!("● {}", word("team.working")), Tone::Teal),
            Stands::Reported => (format!("✓ {}", word("team.reported")), Tone::Faint),
            Stands::Idle => (format!("○ {}", word("turn.ready")), Tone::Teal),
            Stands::Unknown => (format!("? {}", word("session.unknown")), Tone::Muted),
            needs => (format!("■ {}", needs_said(needs, silent)), Tone::Amber),
        };
        let agent = p.name.as_ref().unwrap_or(&p.agent).clone();
        Some(AgentPane { agent, pane: p.pane?, item: p.item.clone(), state })
    });
    Rows {
        lines: known.iter().map(|i| line(&view.rows.rows[*i])).collect(),
        edges: edges.collect(),
        lanes: view.rows.lanes.max(1),
        panes: panes.collect(),
    }
}

impl Rows {
    /// How `agent` stands: its row's word, and for one the team runs for each
    /// of many, one that needs the person before how many are at work.
    pub fn state_of(&self, agent: &str) -> Option<(String, Tone)> {
        let mine = || self.lines.iter().filter(|l| l.agent == agent);
        let is = |tone: Tone| mine().find(|l| l.state.as_ref().is_some_and(|s| s.1 == tone));
        let working = mine().filter(|l| l.dot == Dot::Working).count();
        if is(Tone::Amber).is_none() && working > 1 {
            let said = fill("team.n_working", &[("n", &working.to_string())]);
            return Some((format!("● {said}"), Tone::Teal));
        }
        is(Tone::Amber).or_else(|| is(Tone::Teal)).or_else(|| mine().next_back())?.state.clone()
    }
}

/// What an agent, or one of its panes, that needs the person says of itself,
/// by where it stands.
fn needs_said(state: Stands, silent: &str) -> String {
    match state {
        Stands::WaitsForYou => word("team.waits").to_string(),
        Stands::StoppedTwice => word("team.stopped_twice_state").to_string(),
        Stands::Silent => fill("team.no_news", &[("n", silent)]),
        Stands::Stopped => word("team.stopped").to_string(),
        _ => word("team.may_not_have").to_string(),
    }
}

/// What FILES says of a file of a team being made.
pub fn file_said(state: FileState) -> &'static str {
    match state {
        FileState::New => word("team.file_new"),
        FileState::Changed => word("team.file_changed"),
        FileState::Gone => word("team.file_gone"),
        FileState::Same => "",
        FileState::Unknown => word("session.unknown"),
    }
}

/// What a pane making or changing a team shows beside it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Making {
    /// Its folder reads: Test and Save may go.
    pub ready: bool,
    /// A test round is at work: Test waits for it.
    pub testing: bool,
    /// A test round runs the team: its rows show it live.
    pub trial: bool,
    /// A new team no test round runs yet: its lines are a sketch.
    pub sketch: bool,
    /// Each of its files, and how it differs from when the pane opened: `team.md` first,
    /// then the agents in the team's order, the lead first.
    pub files: Vec<(String, FileState)>,
    /// Where those files are, in the project.
    pub folder: String,
    /// The team as its folder reads now; none before a view names the pane.
    pub team: Option<Team>,
}

impl Making {
    /// What the view naming `pane` as its making pane says, if one does,
    /// at `now` (milliseconds), `zone` the Mac's distance from UTC.
    pub fn of(views: &[TeamView], pane: u32, now: i64, zone: i64) -> Option<Making> {
        let makes = |v: &&TeamView| v.making.as_ref().is_some_and(|m| m.pane == Some(pane));
        let view = views.iter().find(makes)?;
        let m = view.making.as_ref()?;
        let mut files: Vec<(String, FileState)> =
            m.files.iter().map(|(file, state)| (file.clone(), *state)).collect();
        // team.md first, then the agents in the team's order, the lead
        // first; any other file after them.
        let lead = view.lead_agent();
        let others = view.agents.iter().filter(|a| a.role.as_deref() != Some("lead"));
        let named = lead.into_iter().chain(others).map(|a| &a.name);
        let order: Vec<&String> = view.rows.rows.iter().map(|r| &r.agent).chain(named).collect();
        let rank = |file: &str| match file {
            "team.md" => 0,
            _ => {
                let agent = file.strip_prefix("agents/").unwrap_or(file);
                let agent = agent.strip_suffix(".md").unwrap_or(agent);
                1 + order.iter().position(|a| *a == agent).unwrap_or(order.len())
            }
        };
        files.sort_by(|(a, _), (b, _)| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
        let trial = view.test.is_some();
        // Its round has a lead and agents of its own.
        let view = view.test.as_deref().unwrap_or(view);
        let mut team = Team::of(view, &|_| None, now, zone);
        if trial {
            // The round Test started, from when its lead did, and what the
            // lead last decided in it.
            if let Some(since) = view.lead.as_ref().and_then(|l| l.since) {
                let time = crate::tree_view::clock(since, zone);
                let said = fill("team.started_by_test", &[("time", &time)]);
                team.starts = vec![Start { said, failed: false, watch: None }];
            }
            let items = view.items.0.iter().rev();
            let mut said =
                items.filter_map(|(_, i)| i.said.as_deref()).filter(|s| !s.trim().is_empty());
            let lead = team.rows.lines.iter_mut().find(|l| l.kind == Kind::Lead);
            if let (Some(said), Some(lead)) = (said.next(), lead) {
                lead.note = Some(fill("team.decided", &[("said", said)]));
            }
        }
        Some(Making {
            ready: m.ready,
            testing: m.testing,
            trial,
            sketch: m.kind == MakingKind::New && !trial && !m.testing,
            files,
            folder: m.folder.clone(),
            team: Some(team),
        })
    }

    /// The file changed since the pane opened.
    pub fn changed(&self, file: &str) -> bool {
        self.files.iter().any(|(f, s)| f == file && *s == FileState::Changed)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    /// Noon, 30 November 2026, UTC.
    const NOON: i64 = 1_796_040_000_000;
    const HOUR: i64 = 3_600_000;

    /// A view as the daemon tells it, its rows and work laid out as it lays
    /// them.
    fn told(mut view: Value) -> Value {
        view["rows"] = weft_core::weave::rows::of(&view);
        view["work"] = weft_core::weave::rows::work(&view).into();
        view
    }

    /// A running team: a lead at work, then builder, reviewer (its findings
    /// back to builder) and promoter, a step staged and two cards.
    fn delivery() -> Value {
        told(json!({
            "weave": "delivery", "running": true,
            "team": {"does": "Fixes the bugs assigned to you on your board", "you_decide": "each_step",
                     "on": [{"watch": "tools/board", "every": "10m", "next": NOON + 2 * 60_000},
                            {"every": "30m", "say": "observation round", "next": NOON + 12 * 60_000}],
                     "steps": [{"agent": "builder", "after": []},
                               {"agent": "reviewer", "after": ["builder"], "back": "builder"},
                               {"agent": "promoter", "after": ["reviewer"]}],
                     "auto_eval": true, "auto_coach": true,
                     "limits": {"silent_after": "10m"}},
            "agents": [
                {"name": "lead", "role": "lead", "state": "working", "panes": [1],
                 "execution": {"title": "Claude Code"}},
                {"name": "builder", "role": null, "state": "working", "panes": [2, 3],
                 "execution": {"title": "Claude Code"}},
                {"name": "reviewer", "role": null, "state": "idle", "panes": [],
                 "execution": {"title": "Codex"}},
                {"name": "promoter", "role": null, "state": "waits_for_you", "panes": [],
                 "execution": {"title": "Claude Code"}}
            ],
            "items": {
                "ask_1": {"state": "working", "said": "sent it back to builder, the test was missing",
                          "at": NOON - 3 * HOUR, "steps": [{"id": "ask_1", "agent": "builder", "pane": 2}]},
                "ask_2": {"state": "ready", "said": "ready, reviewer found nothing wrong",
                          "at": NOON - 26 * HOUR, "ready_at": NOON - 25 * HOUR,
                          "steps": [{"id": "ask_2", "agent": "reviewer", "pane": 4}]},
                "ask_3": {"state": "working", "said": null, "at": NOON - HOUR,
                          "steps": [{"id": "ask_3", "agent": "builder", "pane": 3}]}
            },
            "staged": [{"id": "delivery/st-1", "agent": "promoter", "item": "ask_1", "at": NOON - 2 * HOUR,
                        "text": "Promote the PROD stop fix\nto PROD.", "why": "you_decide"}],
            "cards": [
                {"id": "delivery/c-2", "kind": "proposal", "at": NOON - 3 * 24 * HOUR,
                 "line": "builder runs the tests before it hands back", "edits": []}
            ]
        }))
    }

    fn titles(item: &str) -> Option<String> {
        let t = match item {
            "ask_1" => "Missing PROD stop",
            "ask_2" => "Fill check skip",
            "ask_3" => "Retention job",
            _ => return None,
        };
        Some(t.into())
    }

    type Said<'a> = (&'a str, &'a str, &'a str, Option<RowAct>, bool);

    /// Where each row that needs the person sits in WORK: under its work,
    /// or first, about no work.
    fn under(team: &Team) -> Vec<String> {
        let at = |w: Option<usize>| match w {
            Some(i) => format!("work {}", team.work[i].title),
            None => "first".into(),
        };
        team.needs_you.iter().map(|r| at(r.work)).collect()
    }

    /// Each NEEDS YOU row: its title, its line, its time, its button, its ✕.
    fn said(rows: &[Row]) -> Vec<Said<'_>> {
        rows.iter()
            .map(|r| (r.title.as_str(), r.about.as_str(), r.when.as_str(), r.button, r.dismiss))
            .collect()
    }

    #[test]
    fn needs_you_is_one_list_newest_first_each_row_with_its_time_and_one_button() {
        let team = Team::of(&TeamView::read(&delivery()), &titles, NOON, 0);
        assert_eq!((team.standing, team.needs), (Standing::Working, 1), "a proposal is no need");
        assert_eq!(
            said(&team.needs_you),
            [(
                "Next step waits for your yes: Promote the PROD stop fix",
                "Click to read or change it before it goes",
                "Today 10:00",
                Some(RowAct::Send),
                false
            )],
            "a change offered is the coach's, a ready run its work's"
        );
        assert_eq!(under(&team), ["work Missing PROD stop"]);
        let mut lost = delivery();
        lost["staged"][0]["lost"] = json!(["analyst.2"]);
        let row = &Team::of(&TeamView::read(&lost), &titles, NOON, 0).needs_you[0];
        assert_eq!(row.about, "analyst.2 gave no report. Proceed goes on without it");
        lost["staged"][0]["why"] = json!("not_started");
        let row = &Team::of(&TeamView::read(&lost), &titles, NOON, 0).needs_you[0];
        assert_eq!(row.about, "Weft could not start promoter. Proceed tries again");
        assert_eq!(team.needs_you[0].agent.as_deref(), Some("promoter"), "the bell names it");
        // A click opens the step; Edit and Drop live in the opened step.
        let r = &team.needs_you[0];
        assert_eq!((r.click, &r.more[..]), (Some(RowAct::Show), &[RowAct::Edit, RowAct::Drop][..]));
        assert_eq!(r.text, "Promote the PROD stop fix\nto PROD.", "Edit starts from all of it");
        assert!(team.auto_eval && team.auto_coach);

        // Read, it stays with its Send and no longer counts.
        let mut view = delivery();
        view["staged"][0]["read"] = true.into();
        let team = Team::of(&TeamView::read(&view), &titles, NOON, 0);
        let r = &team.needs_you[0];
        assert_eq!((r.read, r.notice, r.button, team.needs), (true, true, Some(RowAct::Send), 0));
    }

    /// A ready run is work done, not a card: nothing in it asks the person.
    /// Its page has its result, and how that was read and decided.
    #[test]
    fn a_ready_run_is_done_with_its_result_and_its_row_says_what_was_decided() {
        let mut team = Team::of(&TeamView::read(&delivery()), &titles, NOON, 0);
        let w = &mut team.work[2];
        assert_eq!((w.status.as_str(), w.tone, w.over, w.done), ("✓ done", Tone::Teal, true, true));
        assert_eq!(
            w.said,
            Some(super::Said {
                by: "lead".into(),
                when: "Yesterday 11:00".into(),
                text: "ready, reviewer found nothing wrong".into(),
            })
        );
        assert_eq!(w.ended(), [("Yesterday 10:00".to_string(), Tone::Faint)], "not read");

        w.read.now = Some(weft_core::eval_page::ItemEval {
            eval: "evl_1".into(),
            at: NOON,
            found: Some("1 found".into()),
            clear: false,
            failed: false,
            seal: Some("rejected · broke something".into()),
            decision: Some("rejected".into()),
        });
        let ended: String = w.ended().into_iter().map(|(said, _)| said).collect();
        assert_eq!(ended, "rejected · 1 found · Yesterday 10:00");
        assert_eq!(w.ended()[2].1, Tone::Amber, "there is something to see");
        w.read.now.as_mut().unwrap().clear = true;
        assert_eq!(w.ended()[2].1, Tone::Faint);
    }

    /// Work its team gave up on says why, in the words of the agent that
    /// last said something of it.
    #[test]
    fn work_not_done_is_red_and_ends_with_why() {
        let mut view = delivery();
        view["items"]["ask_2"]["state"] = "not_done".into();
        view["items"]["ask_2"]["steps"][0]["reply"] =
            "2 prices still have no source\nSee it.".into();
        let team = Team::of(&TeamView::read(&told(view)), &titles, NOON, 0);
        let w = &team.work[2];
        assert_eq!(
            (w.status.as_str(), w.tone, w.over, w.done),
            ("□ not done", Tone::Red, true, false)
        );
        let stage: String = w.stage.iter().map(|(s, _)| s.as_str()).collect();
        assert!(stage.ends_with("reviewer: 2 prices still have no source"), "{stage}");
    }

    /// The page shows what is open and the newest three that are over; an
    /// older one stays while something in it needs the person.
    #[test]
    fn older_work_is_folded_away_unless_it_needs_the_person() {
        let mut view = delivery();
        for n in 1..=5 {
            view["items"][format!("old_{n}")] =
                json!({"state": "ready", "at": NOON - (30 + n) * HOUR, "steps": []});
        }
        view["cards"] = json!([{"id": "delivery/c-9", "kind": "stalled", "item": "old_5",
                                "step": "s", "at": NOON}]);
        let team = Team::of(&TeamView::read(&told(view)), &|item| Some(item.into()), NOON, 0);
        let folded: Vec<&str> =
            team.earlier().into_iter().map(|i| team.work[i].item.as_str()).collect();
        assert_eq!(folded, ["old_3", "old_4"]);
    }

    #[test]
    fn work_its_team_stopped_before_it_was_ready_reads_stopped() {
        let mut view = delivery();
        view["running"] = false.into();
        view["items"]["ask_1"]["state"] = "stopped".into();
        let team = Team::of(&TeamView::read(&told(view)), &titles, NOON, 0);
        let w = team.work.iter().find(|w| w.item == "ask_1").unwrap();
        assert_eq!((w.status.as_str(), w.tone), ("□ stopped", Tone::Muted));
    }

    #[test]
    fn each_work_says_how_it_stands_and_its_time() {
        let team = Team::of(&TeamView::read(&delivery()), &titles, NOON, 0);
        let work: Vec<(&str, &str, &str)> = team
            .work
            .iter()
            .map(|w| (w.title.as_str(), w.status.as_str(), w.when.as_str()))
            .collect();
        assert_eq!(
            work,
            [
                ("Retention job", "● working", "Today 11:00"),
                ("Missing PROD stop", "■ asks", "Today 09:00"),
                ("Fill check skip", "✓ done", "Yesterday 10:00"),
            ],
            "a step staged for your yes asks"
        );
        let mut view = delivery();
        view["items"]["ask_2"]["trial"] = true.into();
        let tried = Team::of(&TeamView::read(&told(view)), &titles, NOON, 0);
        assert_eq!((tried.work[2].status.as_str(), tried.work[2].tone), ("ended", Tone::Muted));
    }

    const MIN: i64 = 60_000;
    const DAY: i64 = 24 * HOUR;

    /// The game research team, as the cards show it: a scout on one run,
    /// three analysts and a listener on another with the designer queued
    /// after them, one waiting on its own until a set time, two done; its
    /// coach mid-round with a change proposed, three changes
    /// made (one undone), and what went wrong since its last round.
    fn game_research() -> Value {
        let step = |agent: &str, after: &[&str]| json!({"agent": agent, "after": after});
        let agent = |name: &str, role: &str, state: &str, app: &str| {
            json!({"name": name, "role": role, "state": state, "panes": [],
                   "execution": {"title": app}})
        };
        let done = |ask: &str, agent: &str, sent: i64, reported: i64| json!({"id": ask, "agent": agent, "state": "reported", "sent_at": sent, "reported_at": reported});
        let open = |ask: &str, agent: &str, sent: i64| json!({"id": ask, "agent": agent, "state": "delivered", "sent_at": sent});
        let mut view = json!({
            "weave": "game-research", "running": true, "trial": false,
            "team": {"does": "Looks at what rival games ship", "on": [],
                     "steps": [step("scout", &[]), step("analyst", &["scout"]), step("pricer", &["scout"]),
                               step("listener", &["scout"]),
                               step("designer", &["analyst", "pricer", "listener"]),
                               step("critic", &["designer"])]},
            "agents": [agent("lead", "lead", "working", "Claude Code"), agent("scout", "", "working", "Codex"),
                       agent("analyst", "", "working", "Antigravity"), agent("pricer", "", "idle", "Grok Build"),
                       agent("listener", "", "working", "Claude Code"), agent("designer", "", "idle", "Claude Code"),
                       agent("critic", "", "idle", "Codex"), agent("coach", "coach", "idle", "Claude Code")],
            "items": {
                "bp": {"state": "working", "at": NOON - 20 * MIN, "said": "scout finds the passes",
                       "steps": [open("b1", "scout", NOON - 4 * MIN)]},
                "r30": {"state": "working", "at": NOON - 3 * HOUR, "said": "three rivals shipped",
                        "steps": [done("r1", "scout", NOON - 3 * HOUR, NOON - 2 * HOUR),
                                  open("r2", "analyst", NOON - 14 * MIN), open("r3", "analyst", NOON - 13 * MIN),
                                  open("r4", "analyst", NOON - 12 * MIN),
                                  done("r5", "pricer", NOON - 12 * MIN, NOON - 5 * MIN),
                                  open("r6", "listener", NOON - 8 * MIN)]},
                "pn": {"state": "working", "at": NOON - 4 * HOUR,
                       "steps": [done("p1", "scout", NOON - 4 * HOUR, NOON - 230 * MIN)]},
                "r29": {"state": "ready", "at": NOON - 27 * HOUR, "ready_at": NOON - 25 * HOUR, "said": "ready, critic found nothing",
                        "steps": [done("q1", "scout", NOON - 27 * HOUR, NOON - 26 * HOUR)]},
                "r28": {"state": "ready", "at": NOON - 51 * HOUR, "ready_at": NOON - 48 * HOUR, "said": "ready, one price unsourced",
                        "steps": [done("o1", "scout", NOON - 51 * HOUR, NOON - 50 * HOUR),
                                  done("o2", "analyst", NOON - 50 * HOUR, NOON - 49 * HOUR),
                                  done("o3", "analyst", NOON - 50 * HOUR, NOON - 49 * HOUR)]}},
            "queued": [{"id": "g/q-1", "agent": "designer", "item": "r30", "why": "after"}],
            "wakes": [{"item": "pn", "at": NOON + 3 * HOUR, "text": "waits for the store's 15:00 update"}],
            "staged": [],
            "cards": [
                {"id": "g/c-1", "kind": "proposal", "line": "pricer cites the store page for every price",
                 "edits": [{"file": "agents/pricer.md", "lines": [["-", "2. Find each price."],
                                                                  ["+", "2. Find each price and its page."]]},
                           {"file": "team.md", "lines": [[" ", "critic checks that:"]]}],
                 "at": NOON - MIN},
                {"id": "g/c-2", "kind": "coach_off", "at": NOON - 2 * MIN},
                {"id": "g/c-3", "kind": "coach_failed", "text": "the folder does not read", "at": NOON - 3 * MIN}],
            "friction": [
                {"kind": "stall", "item": "r30", "agent": "analyst", "at": NOON - 3 * DAY},
                {"kind": "stall", "item": "r30", "agent": "analyst", "at": NOON - 3 * DAY + 1},
                {"kind": "stall", "item": "r30", "agent": "analyst", "at": NOON - 3 * DAY + 2},
                {"kind": "stall", "item": "r30", "agent": "analyst", "at": NOON - 3 * DAY + 3},
                {"kind": "stall", "item": "r30", "agent": "analyst", "at": NOON - 30 * MIN},
                {"kind": "stall", "item": "r30", "agent": "analyst", "at": NOON - 20 * MIN},
                {"kind": "typed", "item": "bp", "agent": "scout", "at": NOON - 10 * MIN}],
            "coach": {"pane": 9, "round": true, "at": NOON - 2 * DAY,
                      "issues": [{"text": "a step's pane closed before its report", "at": NOON - HOUR}],
                      "changes": [
                          {"commit": "a1", "line": "listener reads Discord too", "at": NOON - 8 * DAY,
                           "undone": true, "undone_at": NOON - 6 * DAY},
                          {"commit": "b2", "line": "critic checks one rival at a time", "at": NOON - 5 * DAY,
                           "undone": false},
                          {"commit": "c3", "line": "analyst reads the patch notes first", "at": NOON - 2 * DAY,
                           "undone": false}]}
        });
        view["team"]["steps"][1]["for_each"] = "rival".into();
        view["agents"][7]["execution"]["effort"] = "high".into();
        // As the daemon tells it: what went wrong since the coach's last
        // round, and what each change did since.
        view["went_wrong"] = weft_core::weave::rows::friction(&view, NOON - 2 * DAY);
        view["coach"]["changes"] = weft_core::weave::rows::changes(&view).into();
        told(view)
    }

    fn game_titles(item: &str) -> Option<String> {
        let t = match item {
            "bp" => "Battle-pass prices",
            "r30" => "Round · Nov 30",
            "pn" => "Patch notes digest",
            "r29" => "Round · Nov 29",
            "r28" => "Round · Nov 28",
            _ => return None,
        };
        Some(t.into())
    }

    /// Each agent's row says every open run it is on, how many of its
    /// steps are at work, and a queued step after whom; the coach comes last,
    /// with its last change.
    #[test]
    fn each_row_says_every_run_it_is_on_and_the_coach_its_last_change() {
        let team = Team::of(&TeamView::read(&game_research()), &game_titles, NOON, 0);
        let rows: Vec<(&str, Option<&str>, Option<&str>)> = team
            .rows
            .lines
            .iter()
            .map(|l| (l.name.as_str(), l.state.as_ref().map(|s| s.0.as_str()), l.on.as_deref()))
            .collect();
        assert_eq!(
            rows,
            [
                ("lead", Some("● deciding"), None),
                ("scout", Some("● working"), Some("Battle-pass prices · 4m")),
                ("analyst", Some("● 3 working"), Some("Round · Nov 30 · 14m")),
                ("pricer", Some("✓ reported"), None),
                ("listener", Some("● working"), Some("Round · Nov 30 · 8m")),
                ("designer", Some("◌ queued"), Some("Round · Nov 30 · after analyst, listener")),
                ("critic", Some("○ not asked yet"), None),
                ("coach", Some("■ 2 asks"), Some("last change Nov 28")),
            ]
        );
        assert_eq!(team.rows.lines[7].app, "Claude Code · effort high");
        assert_eq!(team.rows.lines[0].app, "Claude Code", "no effort, none said");
        let mut quiet = game_research();
        quiet["cards"] = json!([]);
        let team = Team::of(&TeamView::read(&quiet), &game_titles, NOON, 0);
        assert_eq!(team.rows.lines[7].state, Some(("● coaching".into(), Tone::Teal)));
        quiet["coach"]["round"] = json!(false);
        let team = Team::of(&TeamView::read(&quiet), &game_titles, NOON, 0);
        assert_eq!(team.rows.lines[7].state, Some(("○ ready".into(), Tone::Teal)), "never asked");
        assert_eq!((team.rows.lines[7].kind, team.rows.lines[7].dot), (Kind::Coach, Dot::None));
    }

    /// Each of many is a row by its own name, on what it was asked itself; its
    /// pane has that name, and on the work's page it is a step of its own.
    #[test]
    fn each_of_many_is_a_row_a_tab_and_a_step_by_its_own_name() {
        let mut view = game_research();
        view["cards"] = json!([]);
        view["agents"][2]["panes"] = json!([5, 6]);
        let mut n = 0;
        for s in view["items"]["r30"]["steps"].as_array_mut().unwrap() {
            if s["agent"] == "analyst" {
                (s["worker"], s["title"]) = ((n + 1).into(), ["NVDA", "AMD", "TSLA"][n].into());
                (s["pane"], s["mark"]) = ((5 + n).into(), "working".into());
                n += 1;
            }
        }
        view["items"]["r30"]["steps"][3]["state"] = "failed".into();
        view["items"]["r30"]["steps"][3]["failed_at"] = json!([NOON - MIN]);
        let view = TeamView::read(&told(view));
        let team = Team::of(&view, &game_titles, NOON, 0);
        let mine = team.rows.lines.iter().filter(|l| l.agent == "analyst");
        let rows: Vec<(&str, &str, &str, Option<u32>, usize)> = mine
            .map(|l| {
                let said = l.state.as_ref().unwrap().0.as_str();
                (l.name.as_str(), said, l.on.as_deref().unwrap(), l.pane, l.lane)
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("analyst.1", "● working", "NVDA · 14m", Some(5), 0),
                ("analyst.2", "● working", "AMD · 13m", Some(6), 1),
                ("analyst.3", "■ failed", "TSLA", Some(7), 2),
            ]
        );
        assert_eq!(team.rows.state_of("analyst").unwrap().0, "■ failed");
        let work = team.work.iter().find(|w| w.item == "r30").unwrap();
        let step = |n: usize| (work.given[n].agent.as_str(), work.given[n].asides[0].as_str());
        assert_eq!(step(2).0, "analyst.2");
        assert_eq!(step(3).0, "analyst.3");
        assert!(step(3).1.contains(" · failed 11:59"), "{}", step(3).1);
        assert_eq!(pane_of(&[view], 6).unwrap().1, "analyst.2");
    }

    /// Each work row: its state, its stage (steps in the order sent, side
    /// by side while one was at work, then what comes next or what it waits
    /// for on its own).
    #[test]
    fn each_work_row_says_its_state_and_its_stage() {
        let team = Team::of(&TeamView::read(&game_research()), &game_titles, NOON, 0);
        let stage = |w: &Work| w.stage.iter().map(|(s, _)| s.as_str()).collect::<String>();
        let rows: Vec<(&str, &str, Tone, String)> = team
            .work
            .iter()
            .map(|w| (w.title.as_str(), w.status.as_str(), w.tone, stage(w)))
            .collect();
        assert_eq!(
            rows,
            [
                ("Battle-pass prices", "● working · 4m", Tone::Teal, "scout ● › analyst ◌ after scout".into()),
                (
                    "Round · Nov 30",
                    "● 4 at work",
                    Tone::Teal,
                    "scout ✓ › analyst ● ×3 · pricer ✓ · listener ● › designer ◌ after analyst, listener"
                        .into(),
                ),
                (
                    "Patch notes digest",
                    "◆ pending · 15:00",
                    Tone::Orange,
                    "scout ✓ › waits for the store's 15:00 update".into(),
                ),
                ("Round · Nov 29", "✓ done", Tone::Teal, "scout ✓".into()),
                ("Round · Nov 28", "✓ done", Tone::Teal, "scout ✓ › analyst ✓ ×2".into()),
            ]
        );
        let tones: Vec<Tone> = team.work[1].stage.iter().map(|(_, t)| *t).collect();
        assert_eq!(tones[2], Tone::Teal, "analysts at work");
    }

    /// The coach's screen: what went wrong since its last round, largest
    /// first, then Weft's own defects with no count; the change it proposed;
    /// every change newest first, with what it did since, and an undone one
    /// with no Undo. Its cards are the bell's, by the coach.
    #[test]
    fn the_coach_shows_what_went_wrong_its_proposal_and_every_change() {
        let team = Team::of(&TeamView::read(&game_research()), &game_titles, NOON, 0);
        let c = team.coach.clone().expect("a coach");
        assert_eq!(
            (c.name.as_str(), c.app.as_str(), c.pane, c.state.as_deref()),
            ("coach", "Claude Code · effort high", Some(9), Some("proposing"))
        );
        assert_eq!(c.since, "WHAT WENT WRONG · SINCE NOV 28");
        assert_eq!(c.since_day.as_deref(), Some("Nov 28"));
        let wrong: Vec<(&str, &str, Option<usize>)> =
            c.wrong.iter().map(|w| (w.title.as_str(), w.about.as_str(), w.count)).collect();
        assert_eq!(
            wrong,
            [
                ("analyst stalled", "Round · Nov 30", Some(2)),
                ("you wrote to scout yourself", "Battle-pass prices", Some(1)),
                ("Weft: a step's pane closed before its report", "", None),
            ]
        );
        assert_eq!(
            c.proposed,
            Some(Proposed {
                id: "g/c-1".into(),
                line: "pricer cites the store page for every price".into(),
                edits: vec![
                    Edit {
                        file: "agents/pricer.md".into(),
                        lines: vec![
                            ('-', "2. Find each price.".into()),
                            ('+', "2. Find each price and its page.".into()),
                        ],
                    },
                    Edit {
                        file: "team.md".into(),
                        lines: vec![(' ', "critic checks that:".into())],
                    },
                ],
                when: "Today 11:59".into(),
                testing: false,
            })
        );
        let changes: Vec<(&str, &str, bool)> =
            c.changes.iter().map(|ch| (ch.commit.as_str(), ch.about.as_str(), ch.undone)).collect();
        assert_eq!(
            changes,
            [
                ("c3", "Nov 28 · stalls since: 4 → 2", false),
                ("b2", "Nov 25", false),
                ("a1", "Nov 22 · undone Nov 24", true),
            ]
        );

        // Its change under test: Test waits for the test round.
        let mut view = game_research();
        view["cards"][0]["testing"] = true.into();
        let p = Team::of(&TeamView::read(&view), &game_titles, NOON, 0)
            .coach
            .unwrap()
            .proposed
            .unwrap();
        assert!(p.testing);

        // No proposal: it coaches while its round runs; none, it says nothing.
        let mut view = game_research();
        view["cards"] = json!([]);
        let coach =
            |v: &Value| Team::of(&TeamView::read(v), &game_titles, NOON, 0).coach.unwrap().state;
        assert_eq!(coach(&view).as_deref(), Some("coaching"));
        view["coach"]["round"] = false.into();
        assert_eq!(coach(&view), None);
        // A team with no coach has none.
        assert!(Team::of(&TeamView::read(&delivery()), &titles, NOON, 0).coach.is_none());

        // Its failing and its turning off are the bell's, by the coach.
        let rows: Vec<(&str, &str, Option<&str>, bool)> = team
            .needs_you
            .iter()
            .map(|r| (r.title.as_str(), r.about.as_str(), r.agent.as_deref(), r.notice))
            .collect();
        assert_eq!(
            rows,
            [
                ("Two changes undone: it no longer coaches on its own", "", Some("coach"), true),
                (
                    "The coach's change did not read, twice",
                    "the folder does not read",
                    Some("coach"),
                    true
                ),
            ]
        );
    }

    /// Each time one kind of thing went wrong: whom it happened to and when,
    /// what was said, and the work it was on. The one who sent work back is
    /// named in the title.
    #[test]
    fn what_went_wrong_has_each_time_newest_first() {
        let mut view = game_research();
        view["went_wrong"] = json!([{"kind": "send_back", "cases": [
            {"item": "r28", "agent": "pricer", "by": "critic", "at": NOON - DAY, "text": "One price has no source\nmore"},
            {"item": "bp", "agent": "pricer", "by": "critic", "at": NOON - HOUR, "text": null}]}]);
        let c = Team::of(&TeamView::read(&view), &game_titles, NOON, 0).coach.unwrap();
        let w = &c.wrong[0];
        assert_eq!(
            (w.title.as_str(), w.count, w.kind.as_deref()),
            ("critic sent back", Some(2), Some("send_back"))
        );
        let cases: Vec<(&str, &str, &str, &str)> = w
            .cases
            .iter()
            .map(|c| {
                (c.said.by.as_str(), c.said.when.as_str(), c.said.text.as_str(), c.title.as_str())
            })
            .collect();
        assert_eq!(
            cases,
            [
                ("pricer", "Today 11:00", "Battle-pass prices", "Battle-pass prices"),
                ("pricer", "Yesterday 12:00", "One price has no source", "Round · Nov 28"),
            ]
        );
    }

    #[test]
    fn a_time_at_work_says_itself_short() {
        assert_eq!([4 * MIN, 125 * MIN, 50 * HOUR].map(lasted), ["4m", "2h", "2d"]);
    }

    #[test]
    fn a_team_of_one_has_no_lead() {
        let view = told(json!({
            "weave": "release-notes", "running": true,
            "team": {"does": "Drafts the notes for each merged change", "on": []},
            "agents": [{"name": "writer", "state": "working", "panes": [7], "execution": {"title": "Codex"}}],
            "items": {"ask_9": {"state": "ready", "said": "left out the internal refactor, users see no change",
                                "steps": [{"id": "ask_9", "agent": "writer", "pane": 7}]}},
            "staged": [], "cards": []
        }));
        let team = Team::of(&TeamView::read(&view), &|_| Some("Notes for #409".into()), 0, 0);
        assert!(team.starts.is_empty() && team.needs_you.is_empty());
        let names: Vec<&str> = team.rows.lines.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["writer"], "no lead");
        assert_eq!(team.work[0].said.as_ref().unwrap().by, "writer", "its result is its own");
    }

    /// Each row as the screens say it: name, app line, state, note.
    fn lines(team: &Team) -> Vec<(&str, &str, Option<&str>, Option<&str>)> {
        team.rows
            .lines
            .iter()
            .map(|l| {
                (
                    l.name.as_str(),
                    l.app.as_str(),
                    l.state.as_ref().map(|s| s.0.as_str()),
                    l.note.as_deref(),
                )
            })
            .collect()
    }

    #[test]
    fn each_row_says_its_app_its_state_in_the_agents_words_and_who_it_waits_for() {
        let team = Team::of(&TeamView::read(&delivery()), &titles, NOON, 0);
        assert_eq!(
            lines(&team),
            [
                ("lead", "Claude Code", Some("● deciding"), Some("hands out each step")),
                ("builder", "Claude Code", Some("● working"), None),
                ("reviewer", "Codex", Some("○ not asked yet"), Some("findings back to builder")),
                ("promoter", "Claude Code", Some("■ waits for you"), None),
            ]
        );
        let dots: Vec<(Dot, Option<u32>)> =
            team.rows.lines.iter().map(|l| (l.dot, l.pane)).collect();
        assert_eq!(
            dots,
            [
                (Dot::None, Some(1)),
                (Dot::Working, Some(3)),
                (Dot::Ring, None),
                (Dot::NeedsYou, None)
            ]
        );
        // Between its turns the lead of a running team is ready, still with no dot.
        let mut idle = delivery();
        idle["agents"][0]["state"] = "idle".into();
        let lead = &Team::of(&TeamView::read(&told(idle)), &titles, NOON, 0).rows.lines[0];
        assert_eq!(
            (lead.state.as_ref().map(|s| s.0.as_str()), lead.dot),
            (Some("○ ready"), Dot::None)
        );
        let back: Vec<(usize, usize)> =
            team.rows.edges.iter().filter(|e| e.back).map(|e| (e.from, e.to)).collect();
        assert_eq!(back, [(2, 1)]);

        // A step run for each of a kind, waiting for two.
        let mut view = delivery();
        view["team"]["steps"][2] =
            json!({"agent": "promoter", "after": ["reviewer", "builder"], "for_each": "fix"});
        let team = Team::of(&TeamView::read(&told(view)), &titles, NOON, 0);
        assert_eq!(
            lines(&team)[3],
            (
                "promoter",
                "Claude Code · ↻ for each fix",
                Some("■ waits for you"),
                Some("waits for all 2")
            )
        );
    }

    #[test]
    fn a_pane_is_known_by_its_team_and_agent() {
        let views = [json!({"weave": "research", "agents": []}), delivery()];
        let views = views.each_ref().map(TeamView::read);
        assert_eq!(pane_of(&views, 3), Some(("delivery".into(), "builder".into())));
        assert_eq!(pane_of(&views, 1), Some(("delivery".into(), "lead".into())));
        assert_eq!(pane_of(&views, 4), None, "a step's pane is no agent's");
    }

    #[test]
    fn what_starts_the_work_says_when_it_comes_next() {
        let team = Team::of(&TeamView::read(&delivery()), &titles, NOON, 0);
        let starts: Vec<&str> = team.starts.iter().map(|s| s.said.as_str()).collect();
        assert_eq!(
            starts,
            ["watches tools/board · next in 2 min", "every 30 min · next in 12 min", "or Start"]
        );

        let mut view = delivery();
        view["team"]["on"] = json!([
            {"every": "1d", "say": "the day's notes", "next": 9 * HOUR},
            {"every": "7d", "say": "the week's notes", "next": 71 * HOUR}
        ]);
        // Now is midnight where the Mac is, two hours from UTC.
        let team = Team::of(&TeamView::read(&told(view)), &titles, 0, 2 * HOUR);
        let starts: Vec<&str> = team.starts.iter().map(|s| s.said.as_str()).collect();
        assert_eq!(
            starts,
            ["every day · next at 11:00", "every 7 days · next in 3 days", "or Start"]
        );
    }

    /// A failed step holds the team: its leaf names the agent and the cause,
    /// with Resume; the work says held and how many leaves need the person,
    /// a held work with none says held, a work waiting for a wake is pending.
    #[test]
    fn a_failed_step_is_a_leaf_with_resume_and_a_held_teams_work_says_so() {
        let mut view = delivery();
        view["held"] = true.into();
        view["staged"] = json!([]);
        view["items"]["ask_1"]["steps"][0]["state"] = "failed".into();
        view["items"]["ask_1"]["steps"][0]["cause"] = "API error 529, overloaded".into();
        view["cards"] = json!([{"id": "delivery/c-9", "kind": "failed", "item": "ask_1",
                                "step": "ask_1", "pane": 2, "at": NOON - 60_000,
                                "why": "builder's step failed: API error 529, overloaded"}]);
        view["wakes"] = json!([{"item": "ask_3", "at": NOON + 3 * HOUR, "text": "Check again."}]);
        let team = Team::of(&TeamView::read(&told(view.clone())), &titles, NOON, 0);
        assert_eq!(team.standing, Standing::Held);
        let r = &team.needs_you[0];
        assert_eq!(
            (r.title.as_str(), r.about.as_str(), r.button, r.dismiss),
            (
                "builder's step failed: the team is held",
                "API error 529, overloaded",
                Some(RowAct::Resume),
                true
            )
        );
        assert_eq!(
            (r.short.as_str(), r.agent.as_deref()),
            ("Stopped, and the team waits for it", Some("builder"))
        );
        assert_eq!(under(&team), ["work Missing PROD stop"]);
        // Its agent's row says how many of its steps failed.
        let builder = team.rows.lines.iter().find(|l| l.name == "builder").unwrap();
        assert_eq!(builder.state.as_ref().map(|s| s.0.as_str()), Some("■ 1 failed"));
        // What a held work does next waits, held.
        let stages: Vec<String> =
            team.work.iter().map(|w| w.stage.iter().map(|(s, _)| s.as_str()).collect()).collect();
        assert!(stages.iter().any(|s| s.ends_with("◌ held")), "{stages:?}");
        let work: Vec<(&str, &str, Tone)> =
            team.work.iter().map(|w| (w.title.as_str(), w.status.as_str(), w.tone)).collect();
        assert_eq!(
            work,
            [
                ("Retention job", "◌ held", Tone::Muted),
                ("Missing PROD stop", "■ held · 1 ask", Tone::Amber),
                ("Fill check skip", "✓ done", Tone::Teal),
            ]
        );
        // Not held: the work its lead will be woken for is pending till then.
        view["held"] = false.into();
        view["cards"] = json!([]);
        let team = Team::of(&TeamView::read(&told(view.clone())), &titles, NOON, 0);
        assert_eq!(team.standing, Standing::Working);
        assert_eq!(
            (team.work[0].status.as_str(), team.work[0].tone),
            ("◆ pending · 15:00", Tone::Orange)
        );
        // Stopping: Stop was pressed and turns are ending.
        view["stopping"] = true.into();
        assert_eq!(
            Team::of(&TeamView::read(&told(view)), &titles, NOON, 0).standing,
            Standing::Stopping
        );
    }

    #[test]
    fn an_at_trigger_says_its_days_its_time_and_its_zone() {
        let mut view = delivery();
        view["team"]["on"] = json!([
            {"at": "15:00", "zone": "Europe/Paris", "days": ["mon", "tue", "wed", "thu", "fri"], "say": "s"},
            {"at": "09:30", "zone": null, "days": [], "say": "s"},
            {"at": "18:00", "zone": "America/New_York", "days": ["mon", "wed"], "say": "s"}
        ]);
        let team = Team::of(&TeamView::read(&told(view)), &titles, NOON, 0);
        let starts: Vec<&str> = team.starts.iter().map(|s| s.said.as_str()).collect();
        assert_eq!(
            starts,
            [
                "Mon–Fri at 15:00 Paris time",
                "every day at 09:30",
                "Mon, Wed at 18:00 New York time",
                "or Start",
            ]
        );
    }

    #[test]
    fn healing_cards_offer_open_and_dismiss_and_their_agents_say_what_went_wrong() {
        let mut view = delivery();
        view["staged"] = json!([]);
        view["agents"][0]["state"] = json!("stopped");
        view["agents"][1]["state"] = json!("stopped_twice");
        view["agents"][2]["state"] = json!("silent");
        view["cards"] = json!([
            {"id": "delivery/c-3", "kind": "lead_gone", "at": 5},
            {"id": "delivery/c-4", "kind": "exited", "item": "ask_1", "pane": 2, "at": 4},
            {"id": "delivery/c-5", "kind": "stalled", "item": "ask_2", "step": "ask_2", "pane": 4, "at": 3},
            {"id": "delivery/c-6", "kind": "unproven", "step": "ask_3", "pane": 3, "at": 2},
            {"id": "delivery/c-7", "kind": "watch_failed", "watch": "tools/board",
             "why": "gh: not logged in to github.com", "at": 1}
        ]);
        let team = Team::of(&TeamView::read(&told(view)), &titles, NOON, 0);
        assert_eq!((team.standing, team.needs), (Standing::WaitsForYou, 5));
        let rows: Vec<(&str, &str, Option<RowAct>, bool)> = team
            .needs_you
            .iter()
            .map(|r| (r.title.as_str(), r.about.as_str(), r.button, r.dismiss))
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "Stopped and could not restart",
                    "The team waits until it runs again",
                    Some(RowAct::Restart),
                    true
                ),
                ("Stopped twice", "On Missing PROD stop", Some(RowAct::Open), true),
                ("No news for 10 min", "On Fill check skip", Some(RowAct::Open), true),
                ("A step may not have reached it", "On Retention job", Some(RowAct::Open), true),
                ("Watching tools/board failed", "gh: not logged in to github.com", None, true),
            ]
        );
        // Each a leaf of its work; the lead's and the watch's are about none.
        assert_eq!(
            under(&team),
            [
                "first",
                "work Missing PROD stop",
                "work Fill check skip",
                "work Retention job",
                "first"
            ]
        );
        assert!(team.starts[0].failed);
        assert_eq!(team.starts[0].said, "■ watches tools/board: failed");
        // An agent's row with two says how many.
        let states: Vec<Option<&str>> = lines(&team)[..4].iter().map(|l| l.2).collect();
        assert_eq!(
            states,
            [
                Some("■ stopped"),
                Some("■ 2 asks"),
                Some("■ no news for 10 min"),
                Some("■ waits for you")
            ]
        );
    }

    /// An agent app that asks its person: one row naming its agent, Open to
    /// answer it in its pane, and ✕ for one they will leave be. The lead's
    /// own app asks about no work.
    #[test]
    fn an_agent_app_that_asks_the_person_is_opened_to_answer_it() {
        let mut view = delivery();
        view["staged"] = json!([]);
        view["cards"] = json!([
            {"id": "delivery/c-8", "kind": "asks_you", "agent": "builder", "item": "ask_1",
             "step": "ask_1", "pane": 2, "at": 2},
            {"id": "delivery/c-9", "kind": "asks_you", "agent": "lead", "item": null,
             "step": null, "pane": 1, "at": 1}
        ]);
        let team = Team::of(&TeamView::read(&told(view)), &titles, NOON, 0);
        type Said<'a> = (&'a str, &'a str, Option<RowAct>, bool, Option<u32>);
        let rows: Vec<Said> = team
            .needs_you
            .iter()
            .map(|r| (r.title.as_str(), r.about.as_str(), r.button, r.dismiss, r.pane))
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "builder's agent app asks you",
                    "On Missing PROD stop",
                    Some(RowAct::Open),
                    true,
                    Some(2)
                ),
                ("lead's agent app asks you", "", Some(RowAct::Open), true, Some(1)),
            ]
        );
        assert_eq!(under(&team), ["work Missing PROD stop", "first"]);
        let short: Vec<&str> = team.needs_you.iter().map(|r| r.short.as_str()).collect();
        assert_eq!(short, ["Its agent app asks you"; 2], "the bell says it shorter");
    }

    #[test]
    fn a_running_team_with_nothing_at_work_is_ready_not_working() {
        let mut view = json!({
            "weave": "plant-watering", "running": true,
            "team": {"does": "Says whether to water", "on": [{"at": "07:00", "say": "Check."}]},
            "agents": [{"name": "gardener", "state": "idle", "panes": [], "execution": {"title": "Claude Code"}}],
            "items": {}, "staged": [], "cards": []
        });
        assert_eq!(
            Team::of(&TeamView::read(&told(view.clone())), &titles, 0, 0).standing,
            Standing::Ready
        );
        view["items"] = json!({"i1": {"state": "working", "steps": []}});
        assert_eq!(
            Team::of(&TeamView::read(&told(view.clone())), &titles, 0, 0).standing,
            Standing::Working
        );
        view["items"] = json!({"i1": {"state": "done", "steps": []}});
        view["agents"][0]["state"] = json!("working");
        assert_eq!(
            Team::of(&TeamView::read(&told(view)), &titles, 0, 0).standing,
            Standing::Working
        );
    }

    #[test]
    fn a_stopped_team_says_no_state() {
        let view = told(json!({
            "weave": "release-notes", "running": false,
            "team": {"does": "Drafts the notes", "on": [{"every": "1d", "say": "Do the day's round."}]},
            "agents": [{"name": "writer", "state": "stopped", "panes": [], "execution": {"title": "Codex"}}],
            "items": {}, "staged": [], "cards": []
        }));
        let team = Team::of(&TeamView::read(&view), &titles, 0, 0);
        assert_eq!((team.title.as_str(), team.standing), ("release notes", Standing::Stopped));
        assert!(team.rows.lines.iter().all(|l| l.state.is_none()));
        assert_eq!(team.starts[0].said, "every day");
    }

    #[test]
    fn a_making_pane_shows_the_team_its_view_names_and_its_files_team_md_first() {
        let mut view = delivery();
        view["making"] = json!({"pane": 9, "kind": "change", "ready": true,
            "files": {"agents/builder.md": "changed", "agents/checker.md": "new",
                      "agents/old.md": "gone", "agents/promoter.md": "changed",
                      "agents/lead.md": "changed", "team.md": "changed"}});
        let view = told(view);
        let other = json!({"weave": "research", "making": null});
        let views = [other, view].each_ref().map(TeamView::read);
        assert_eq!(Making::of(&views, 8, 0, 0), None, "no view names pane 8");
        let m = Making::of(&views, 9, 0, 0).unwrap();
        assert!(m.ready && !m.testing && !m.trial);
        let files: Vec<(&str, &str)> =
            m.files.iter().map(|(f, s)| (f.as_str(), file_said(*s))).collect();
        assert_eq!(
            files,
            [
                ("team.md", "changed"),
                ("agents/lead.md", "changed"),
                ("agents/builder.md", "changed"),
                ("agents/promoter.md", "changed"),
                ("agents/checker.md", "✓"),
                ("agents/old.md", "removed")
            ]
        );
        assert!(m.changed("team.md"));
        let team = m.team.unwrap();
        let changed: Vec<&str> =
            team.rows.lines.iter().filter(|l| l.changed).map(|l| l.name.as_str()).collect();
        assert_eq!(changed, ["lead", "builder", "promoter"]);

        // A new team, not yet ready.
        let new = json!({"weave": "game-research", "running": false, "team": null,
            "making": {"pane": 4, "kind": "new", "ready": false, "files": {"team.md": "new"}}});
        let m = Making::of(&[TeamView::read(&told(new))], 4, 0, 0).unwrap();
        assert!(!m.ready);
        assert_eq!(m.files, [("team.md".to_string(), FileState::New)]);

        // A file as it was is listed too, with no mark, and is not changed.
        let same = json!({"weave": "game-research", "running": false, "team": null,
            "making": {"pane": 4, "kind": "change", "files": {"team.md": "same"}}});
        let m = Making::of(&[TeamView::read(&told(same))], 4, 0, 0).unwrap();
        assert_eq!(m.files, [("team.md".to_string(), FileState::Same)]);
        assert_eq!((file_said(m.files[0].1), m.changed("team.md")), ("", false));
    }

    /// What both apps must read alike of each sample team, in one shape.
    fn reads(view: &Value) -> Value {
        let t = Team::of(&TeamView::read(view), &|_| None, NOON, 0);
        let standing = match t.standing {
            Standing::Working => "working",
            Standing::Ready => "ready",
            Standing::WaitsForYou => "waits",
            Standing::Held => "held",
            Standing::Stopping => "stopping",
            Standing::Stopped => "stopped",
        };
        let asks = t.needs_you.iter();
        let asks = asks.map(|r| json!([r.id, r.title, r.about, r.when, r.read, r.agent, r.work]));
        let rows = t.rows.lines.iter();
        let rows = rows.map(|l| {
            let state = l.state.as_ref().map(|(said, _)| said);
            json!([l.name, l.app, state, l.lane, l.pane, l.missing])
        });
        let edges = t.rows.edges.iter().map(|e| json!([e.from, e.to, e.back]));
        let work = t.work.iter().map(|w| {
            let stage: String = w.stage.iter().map(|(said, _)| said.as_str()).collect();
            let given = w.given.iter().map(|g| json!([g.agent, g.text, g.asides]));
            let given: Vec<Value> = given.collect();
            json!([
                w.item, w.title, w.status, stage, w.when, w.at, w.over, w.done, w.files, w.resumes,
                w.test, given
            ])
        });
        json!({
            "name": t.name, "title": t.title, "does": t.does, "standing": standing,
            "draft": t.draft, "needs": t.needs, "next": t.next,
            "starts": t.starts.first().map(|s| &s.said),
            "asks": asks.collect::<Vec<_>>(), "rows": rows.collect::<Vec<_>>(),
            "edges": edges.collect::<Vec<_>>(), "work": work.collect::<Vec<_>>(),
        })
    }

    /// The samples the web app reads too. `WEFT_WRITE_TEAMS=1` writes what is
    /// read of each again.
    #[test]
    fn each_sample_team_reads_as_both_apps_read_it() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../weft-proto/tests/fixtures/teams");
        let mut read = 0;
        for file in std::fs::read_dir(dir).unwrap().flatten() {
            let mut sample: Value =
                serde_json::from_slice(&std::fs::read(file.path()).unwrap()).unwrap();
            let reads = reads(&sample["view"]);
            if std::env::var_os("WEFT_WRITE_TEAMS").is_some() {
                sample["reads"] = reads;
                let text = serde_json::to_string_pretty(&sample).unwrap() + "\n";
                std::fs::write(file.path(), text).unwrap();
            } else {
                assert_eq!(reads, sample["reads"], "{}", file.path().display());
            }
            read += 1;
        }
        assert!(read >= 6, "{read} samples");
    }
}
