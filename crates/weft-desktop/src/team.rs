//! A team, as its screens show it, from the daemon's view of it: its head,
//! what it puts in front of the person (NEEDS YOU), its rows (TEAM), what
//! starts its work, and its work (WORK); its coach's screen and the runs
//! waiting for review; and what a pane making or changing a team shows
//! beside it. Nothing here is decided again: the rows, their lanes and their
//! lines, each work's state and stage are `weft_core`'s, the states the
//! daemon's, and how many things need the person is `weft_core`'s.

use serde_json::Value;
use weft_core::sessions::day_time;
use weft_core::words::{fill, word};

/// Where a team stands, as its tree row and its head say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Working,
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
    /// It asks nothing and is unread: ✕ marks it read.
    pub dismiss: bool,
    /// The person read it: it stays, with its button, and no longer counts.
    pub read: bool,
    /// It is one of the bell's Notifications: any but an agent app asking,
    /// which is its agent's.
    pub notice: bool,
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
    Eval,
    Seal,
    /// The coach, after the Seal: it changes the team, it takes no steps.
    Coach,
}

/// What a row draws in its gutter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dot {
    /// A lead with no state yet, as a draft's: nothing.
    None,
    Working,
    Reported,
    NeedsYou,
    /// A step not at work: a hollow ring.
    Ring,
    /// Eval and Seal: a hollow square.
    Square,
}

/// One of a team's rows: the lead, a step, the run's Eval or its Seal, its
/// coach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub kind: Kind,
    pub name: String,
    /// Its agent app, and what it is run for; Eval's and Seal's reach.
    pub app: String,
    /// Where it stands, when it says.
    pub state: Option<(String, Tone)>,
    /// Who it waits for, where its findings go, who starts it.
    pub note: Option<String>,
    /// What it is on: the work it has at work or waits on, the runs that
    /// wait for the person's Eval, the coach's last change.
    pub on: Option<String>,
    pub dot: Dot,
    /// The live pane a click opens.
    pub pane: Option<u32>,
    pub lane: usize,
    /// A change touched it: drawn in the accent.
    pub changed: bool,
    /// Its agent is not written yet.
    pub missing: bool,
    /// Not part of a test round: drawn faint.
    pub faint: bool,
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

/// One running pane of a step's agent: two copies of an agent are two.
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
    /// What the lead last decided of it, or what a team of one's agent
    /// said it decided, and what the team learned from it.
    pub said: Option<String>,
    /// When it started, as its row says it.
    pub when: String,
    /// It waits for the person's review: an amber edge, and Review.
    pub review: bool,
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
}

/// A change the coach proposed: its card, its line, the files it touches,
/// and whether a test round of the team runs with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposed {
    pub id: String,
    pub line: String,
    pub files: Vec<String>,
    pub testing: bool,
}

/// A change the coach made: its commit, its line, and what it did since.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub commit: String,
    pub line: String,
    pub about: String,
    /// Undone: drawn faint, with no Undo.
    pub undone: bool,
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
    /// How many runs wait for the person's review.
    pub review: usize,
    /// Its coach, when it has one.
    pub coach: Option<Coach>,
    pub starts: Vec<Start>,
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

/// The team and agent whose pane `pane` is, by every team's view.
pub fn pane_of(views: &[Value], pane: u32) -> Option<(String, String)> {
    views.iter().find_map(|v| {
        let agents = v["agents"].as_array()?;
        let a = agents.iter().find(|a| {
            a["panes"].as_array().into_iter().flatten().any(|p| p.as_u64() == Some(pane.into()))
        })?;
        Some((s(&v["weave"]), s(&a["name"])))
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
fn next_time(next: i64, now: i64, zone: i64) -> String {
    let n = ((next - now).max(0) + 59_999) / 60_000;
    match n {
        0..60 => fill("team.next_in", &[("n", &n.to_string())]),
        60..=1440 => fill("team.next_at", &[("time", &crate::tree_view::clock(next, zone))]),
        _ => fill("team.next_in_days", &[("n", &((n + 1439) / 1440).to_string())]),
    }
}

/// An `at` trigger as its line says it: its days, its time, its zone's city.
fn at_said(at: &str, zone: Option<&str>, days: &Value) -> String {
    const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    let on: Vec<usize> =
        list(days).filter_map(|d| DAYS.iter().position(|n| d == *n)).collect::<Vec<_>>();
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

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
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
    pub fn of(view: &Value, title: &dyn Fn(&str) -> Option<String>, now: i64, zone: i64) -> Team {
        let name = s(&view["weave"]);
        let team = &view["team"];
        let running = view["running"].as_bool().unwrap_or(false);
        let trial = view["trial"] == true;
        let cards: Vec<&Value> = list(&view["cards"]).collect();
        let lead_gone = cards.iter().any(|c| c["kind"] == "lead_gone");
        let held = view["held"] == true;
        let standing = match (running, lead_gone) {
            (false, _) => Standing::Stopped,
            _ if view["stopping"] == true => Standing::Stopping,
            (true, true) => Standing::WaitsForYou,
            _ if held => Standing::Held,
            (true, false) => Standing::Working,
        };
        let title_of_item = |item: &str| title(item).unwrap_or_else(|| item.to_string());
        let items = view["items"].as_object();
        // The agent of the step a card names, by its Ask or its pane.
        let agent_of = |card: &Value| -> String {
            let steps = items.into_iter().flat_map(|m| m.values()).flat_map(|i| list(&i["steps"]));
            let found = steps.collect::<Vec<_>>().into_iter().rev().find(|st| {
                (!card["step"].is_null() && st["ask"] == card["step"])
                    || (!card["pane"].is_null() && st["pane"] == card["pane"])
            });
            found.map(|st| s(&st["agent"])).unwrap_or_default()
        };
        // The work a card is about: its own, or the one whose step it names.
        let item_of = |card: &Value| -> Option<String> {
            if let Some(item) = card["item"].as_str() {
                return Some(item.to_string());
            }
            let found = items.into_iter().flatten().find(|(_, i)| {
                list(&i["steps"]).any(|st| !card["step"].is_null() && st["ask"] == card["step"])
            });
            found.map(|(id, _)| id.clone())
        };
        let silent = minutes(team["limits"]["silent_after"].as_str().unwrap_or("10m"));
        let at = |v: &Value| v["at"].as_i64().unwrap_or(0);
        let read = |v: &Value| v["read"] == true;

        let mut needs_you: Vec<(Owner, Row)> = Vec::new();
        for st in list(&view["staged"]) {
            let text = s(&st["text"]);
            let item = st["item"].as_str().map(str::to_string);
            let first = text.lines().next().unwrap_or_default().trim().to_string();
            needs_you.push((
                Owner::Agent(s(&st["agent"])),
                Row {
                    id: s(&st["id"]),
                    title: fill("team.staged_title", &[("step", &first)]),
                    short: word("team.staged_title_short").to_string(),
                    about: word("team.staged_about").to_string(),
                    agent: Some(s(&st["agent"])),
                    item,
                    pane: None,
                    text,
                    at: at(st),
                    when: said_at(at(st), now, zone),
                    button: Some(RowAct::Send),
                    dismiss: false,
                    read: read(st),
                    notice: true,
                    click: Some(RowAct::Show),
                    more: vec![RowAct::Edit, RowAct::Drop],
                    work: None,
                },
            ));
        }
        let coach = list(&view["agents"]).find(|a| a["role"] == "coach").map(|a| s(&a["name"]));
        // A change offered is the coach's screen's.
        for c in cards.iter().filter(|c| c["kind"] != "proposal") {
            let item = item_of(c);
            let on_item = || {
                let shown = item.as_deref().map(title_of_item).unwrap_or_default();
                fill("team.on_item", &[("title", &shown)])
            };
            let pane = c["pane"].as_u64().map(|p| p as u32);
            let kind = c["kind"].as_str().unwrap_or_default();
            let coach_name = coach.clone().unwrap_or_default();
            let (title, about, text) = match kind {
                "coach_failed" => {
                    (word("team.coach_failed").to_string(), s(&c["text"]), String::new())
                }
                "coach_off" => (word("team.coach_off").to_string(), String::new(), String::new()),
                "lead_gone" => (
                    word("team.lead_gone").to_string(),
                    word("team.lead_gone_about").to_string(),
                    String::new(),
                ),
                "exited" => (word("team.stopped_twice").to_string(), on_item(), String::new()),
                "stalled" => (fill("team.silent", &[("n", &silent)]), on_item(), String::new()),
                "watch_failed" => (
                    fill("team.watch_failed", &[("watch", &s(&c["watch"]))]),
                    s(&c["why"]),
                    String::new(),
                ),
                "asks_you" => (
                    fill("team.app_asks_of", &[("agent", &s(&c["agent"]))]),
                    item.as_ref().map(|_| on_item()).unwrap_or_default(),
                    String::new(),
                ),
                "failed" => {
                    let step = items.into_iter().flat_map(|m| m.values());
                    let step =
                        step.flat_map(|i| list(&i["steps"])).find(|st| st["ask"] == c["step"]);
                    let cause = step.and_then(|st| st["cause"].as_str()).map(str::to_string);
                    let lead = list(&view["agents"]).find(|a| a["role"] == "lead");
                    let lead = lead.map_or_else(|| "lead".to_string(), |a| s(&a["name"]));
                    let agent = step.map_or(lead, |st| s(&st["agent"]));
                    (
                        fill("team.step_failed_of", &[("agent", &agent)]),
                        cause.unwrap_or_else(|| s(&c["why"])),
                        String::new(),
                    )
                }
                // A step that may not have reached its agent: unproven, or
                // another prompt arrived.
                _ => (word("team.unproven").to_string(), on_item(), String::new()),
            };
            let open = pane.map(|_| RowAct::Open);
            let (button, dismiss, click, more) = match kind {
                // Every card may go unanswered: no fix needed.
                "lead_gone" => (Some(RowAct::Restart), true, open, Vec::new()),
                "failed" => (Some(RowAct::Resume), true, open, Vec::new()),
                "watch_failed" | "coach_failed" | "coach_off" => (None, true, None, Vec::new()),
                // It goes once its person has answered it, in its pane.
                "asks_you" => (open, true, open, Vec::new()),
                _ => (open, true, open.or(item.as_ref().map(|_| RowAct::Work)), Vec::new()),
            };
            let owner = match kind {
                "watch_failed" => Owner::Work,
                "coach_failed" | "coach_off" => Owner::Agent(coach_name),
                "lead_gone" => Owner::Lead,
                "asks_you" => Owner::Agent(s(&c["agent"])),
                _ => Owner::Agent(agent_of(c)),
            };
            let short = match kind {
                "asks_you" => word("team.app_asks").to_string(),
                "failed" => word("team.step_failed").to_string(),
                _ => title.clone(),
            };
            let lead =
                || list(&view["agents"]).find(|a| a["role"] == "lead").map(|a| s(&a["name"]));
            let agent = match &owner {
                Owner::Agent(agent) if !agent.is_empty() => Some(agent.clone()),
                Owner::Lead => lead(),
                _ => None,
            };
            needs_you.push((
                owner,
                Row {
                    id: s(&c["id"]),
                    title,
                    short,
                    about,
                    agent,
                    item,
                    pane,
                    text,
                    at: at(c),
                    when: said_at(at(c), now, zone),
                    button,
                    dismiss: dismiss && !read(c),
                    read: read(c),
                    notice: kind != "asks_you",
                    click,
                    more,
                    work: None,
                },
            ));
        }
        needs_you.sort_by_key(|(_, r)| std::cmp::Reverse(r.at));

        // What starts the work: each trigger.
        let starts: Vec<Start> = list(&team["on"])
            .map(|t| {
                let failed = t["watch"].is_string()
                    && cards
                        .iter()
                        .any(|c| c["kind"] == "watch_failed" && c["watch"] == t["watch"]);
                let every = fill("team.every_short", &[("when", &when(s(&t["every"]).as_str()))]);
                let next = t["next"].as_i64().filter(|_| running).map(|n| next_time(n, now, zone));
                let next = next.filter(|_| t["at"].is_null());
                let short = match (t["watch"].as_str(), t["at"].as_str()) {
                    (Some(watch), _) => fill("team.watches_short", &[("watch", watch)]),
                    (_, Some(at)) => at_said(at, t["zone"].as_str(), &t["days"]),
                    _ => every,
                };
                let said = match (failed, next) {
                    (true, _) => format!("■ {short}: {}", word("team.failed")),
                    (false, Some(next)) => format!("{short} · {next}"),
                    (false, None) => short,
                };
                Start { said, failed, watch: t["watch"].as_str().map(str::to_string) }
            })
            .collect();

        let mut rows = rows_of(view, &cards, &agent_of, &silent, &title_of_item, now, zone);

        // The work not yet sealed, newest first, as `weft_core` says it
        // stands, with what was decided of it last and what the team learned
        // from it.
        let lead = list(&view["agents"]).any(|a| a["role"] == "lead");
        let work: Vec<Work> = list(&view["work"])
            .map(|w| {
                let id = s(&w["item"]);
                let i = &view["items"][&id];
                let agent = list(&i["steps"]).last().map(|st| s(&st["agent"])).unwrap_or_default();
                let said =
                    i["said"].as_str().filter(|said| !said.trim().is_empty()).map(
                        |said| match lead {
                            true => fill("team.lead_said", &[("said", said)]),
                            false => fill("team.agent_said", &[("agent", &agent), ("said", said)]),
                        },
                    );
                let learned =
                    i["learned"].as_str().map(|what| fill("team.learned", &[("what", what)]));
                let said: Vec<String> = said.into_iter().chain(learned).collect();
                let (status, tone) = work_status(view, w, now, zone);
                Work {
                    title: title_of_item(&id),
                    status,
                    tone,
                    stage: stage_of(view, w),
                    said: (!said.is_empty()).then(|| said.join(" · ")),
                    when: said_at(at(i), now, zone),
                    review: w["state"] == "review",
                    item: id,
                }
            })
            .collect();
        let needs_you = placed(needs_you, &mut rows, &work);
        let review = work.iter().filter(|w| w.review).count();

        Team {
            title: title_of(&name),
            name,
            does: s(&team["does"]),
            running,
            draft: view["draft"] == true,
            trial,
            standing,
            needs: weft_core::weave::needs_you(view),
            needs_you,
            review,
            coach: coach_of(view, &cards, &title_of_item, now, zone),
            starts,
            rows,
            work,
            auto_eval: team["auto_eval"] == true,
            auto_coach: team["auto_coach"] == true,
        }
    }

    /// Each run waiting for review says it waits for the person's Seal
    /// once its Eval judged it, by `judged` (its root Ask).
    pub fn judged(&mut self, judged: &dyn Fn(&str) -> bool) {
        for w in self.work.iter_mut().filter(|w| w.review && judged(&w.item)) {
            w.status = format!("■ {}", word("team.waits_seal"));
        }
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
fn with_effort(view: &Value, agent: &str, app: String) -> String {
    let effort = list(&view["agents"])
        .find(|a| a["name"] == agent)
        .and_then(|a| a["execution"]["effort"].as_str());
    match effort {
        Some(e) => fill("team.effort", &[("app", &app), ("effort", e)]),
        None => app,
    }
}

/// A day as a row says it, without its time: `Nov 28`, `Today`.
fn day(at: i64, now: i64, zone: i64) -> String {
    let said = day_time(at, now, zone);
    said.rsplit_once(' ').map_or(said.clone(), |(d, _)| d.to_string())
}

/// When the newest of `agent`'s steps at work on run `item` was sent, or
/// any agent's when none is named.
fn at_work_since(view: &Value, item: &str, agent: Option<&str>) -> Option<i64> {
    let at_work = |st: &&Value| {
        ["sending", "delivered", "unproven"].iter().any(|k| st["state"] == *k)
            && agent.is_none_or(|a| st["agent"] == a)
    };
    list(&view["items"][item]["steps"])
        .filter(at_work)
        .filter_map(|st| st["sent_at"].as_i64())
        .max()
}

/// How a work row says its run stands, by `weft_core`'s state for it.
fn work_status(view: &Value, w: &Value, now: i64, zone: i64) -> (String, Tone) {
    let n = |k: &str| w[k].as_u64().unwrap_or(0).to_string();
    let item = s(&w["item"]);
    match w["state"].as_str().unwrap_or_default() {
        "trial" => (word("team.test_run").to_string(), Tone::Muted),
        "review" => (format!("■ {}", word("team.waits_eval")), Tone::Amber),
        "done" => (word("team.done").to_string(), Tone::Teal),
        // Its team stopped before it was ready: Start goes on with it.
        "stopped" => (word("team.stopped").to_string(), Tone::Faint),
        "held" if w["needs"].as_u64().unwrap_or(0) > 0 => {
            (format!("■ {}", fill("team.held_need_n", &[("n", &n("needs"))])), Tone::Amber)
        }
        "held" => (format!("◌ {}", word("team.held")), Tone::Muted),
        "needs_you" => (format!("■ {}", word("team.needs_you")), Tone::Amber),
        "pending" => {
            let time = crate::tree_view::clock(w["wake"].as_i64().unwrap_or(0), zone);
            (format!("◆ {}", fill("team.pending_until", &[("time", &time)])), Tone::Orange)
        }
        _ if w["at_work"].as_u64().unwrap_or(0) > 1 => {
            (format!("● {}", fill("team.n_at_work", &[("n", &n("at_work"))])), Tone::Teal)
        }
        _ => match at_work_since(view, &item, None) {
            Some(sent) => {
                (format!("● {} · {}", word("team.working"), lasted(now - sent)), Tone::Teal)
            }
            None => (format!("● {}", word("team.working")), Tone::Teal),
        },
    }
}

/// A work's stage: its steps in the order sent, then what comes next, what
/// it waits for on its own, or its Eval, waiting for the person.
fn stage_of(view: &Value, w: &Value) -> Vec<(String, Tone)> {
    let mut out: Vec<(String, Tone)> = Vec::new();
    let next = |out: &mut Vec<(String, Tone)>, sep: &str| {
        if !out.is_empty() {
            out.push((format!(" {sep} "), Tone::Faint));
        }
    };
    for group in list(&w["stage"]) {
        next(&mut out, "›");
        for (i, e) in list(group).enumerate() {
            if i > 0 {
                out.push((" · ".into(), Tone::Faint));
            }
            let (mark, tone) = match e["mark"].as_str() {
                Some("working") => ("●", Tone::Teal),
                Some("failed") => ("■", Tone::Amber),
                _ => ("✓", Tone::Muted),
            };
            let copies = match e["copies"].as_u64().unwrap_or(1) {
                1 => String::new(),
                n => format!(" ×{n}"),
            };
            out.push((format!("{} {mark}{copies}", s(&e["agent"])), tone));
        }
    }
    let item = s(&w["item"]);
    let wake = list(&view["wakes"])
        .filter(|k| k["item"] == item.as_str())
        .min_by_key(|k| k["at"].as_i64().unwrap_or(0))
        .and_then(|k| k["text"].as_str())
        .filter(|t| !t.trim().is_empty());
    if let Some(n) = w["next"].as_object() {
        let after: Vec<&str> = list(&n["after"]).filter_map(Value::as_str).collect();
        let held = w["state"] == "held" || n.get("why").is_some_and(|y| y == "held");
        let why = match after.is_empty() {
            _ if held => word("team.held").to_string(),
            true => word("team.next").to_string(),
            false => fill("team.after_agent", &[("agent", &after.join(", "))]),
        };
        next(&mut out, "›");
        out.push((format!("{} ◌ {why}", s(&n["agent"])), Tone::Muted));
    } else if let Some(text) = wake {
        next(&mut out, "›");
        out.push((text.to_string(), Tone::Muted));
    } else if w["state"] == "review" {
        next(&mut out, "›");
        out.push((format!("{} ■", word("act.eval")), Tone::Amber));
    }
    out
}

/// The team's coach, and what its screen shows: what went wrong since its
/// last round, the change it proposed, every change it made.
fn coach_of(
    view: &Value,
    cards: &[&Value],
    title: &dyn Fn(&str) -> String,
    now: i64,
    zone: i64,
) -> Option<Coach> {
    let row = list(&view["rows"]["rows"]).find(|r| r["kind"] == "coach")?;
    let c = &view["coach"];
    let proposed = cards
        .iter()
        .filter(|card| card["kind"] == "proposal" && card["read"] != true)
        .max_by_key(|card| card["at"].as_i64().unwrap_or(0))
        .map(|card| Proposed {
            id: s(&card["id"]),
            line: s(&card["line"]),
            files: list(&card["files"]).filter_map(Value::as_str).map(str::to_string).collect(),
            testing: card["testing"] == true,
        });
    let state = match (&proposed, c["round"] == true) {
        (Some(_), _) => Some(word("team.proposing").to_string()),
        (None, true) => Some(word("team.coaching").to_string()),
        _ => None,
    };
    let since = match c["at"].as_i64() {
        Some(at) => fill("team.went_wrong_since", &[("when", &day(at, now, zone).to_uppercase())]),
        None => word("team.went_wrong").to_string(),
    };
    let mut wrong: Vec<Wrong> = list(&view["went_wrong"])
        .map(|g| {
            let newest = list(&g["cases"]).last().cloned().unwrap_or_default();
            let kind = s(&g["kind"]);
            let about = match newest["text"].as_str().filter(|t| !t.trim().is_empty()) {
                Some(text) => text.to_string(),
                None => newest["item"].as_str().map(title).unwrap_or_default(),
            };
            Wrong {
                title: fill(&format!("team.kind_{kind}"), &[("agent", &s(&newest["agent"]))]),
                about,
                count: g["count"].as_u64().map(|n| n as usize),
            }
        })
        .collect();
    wrong.extend(list(&c["issues"]).map(|i| Wrong {
        title: fill("team.weft_issue", &[("text", &s(&i["text"]))]),
        about: String::new(),
        count: None,
    }));
    let changes = c["changes"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .map(|ch| {
            let when = day(ch["at"].as_i64().unwrap_or(0), now, zone);
            let undone = ch["undone"] == true;
            let before = ch["before"].as_object();
            let largest = before
                .into_iter()
                .flatten()
                .max_by(|(ka, a), (kb, b)| a.as_u64().cmp(&b.as_u64()).then_with(|| kb.cmp(ka)));
            let about = match largest {
                _ if undone => {
                    let at = ch["undone_at"].as_i64().unwrap_or(0);
                    fill("team.change_undone", &[("when", &when), ("undone", &day(at, now, zone))])
                }
                Some((kind, n)) => fill(
                    "team.change_since",
                    &[
                        ("when", &when),
                        ("kind", word(&format!("team.count_{kind}"))),
                        ("before", &n.to_string()),
                        ("after", &ch["after"][kind].as_u64().unwrap_or(0).to_string()),
                    ],
                ),
                None => when,
            };
            Change { commit: s(&ch["commit"]), line: s(&ch["line"]), about, undone }
        })
        .collect();
    Some(Coach {
        name: s(&row["agent"]),
        app: with_effort(view, &s(&row["agent"]), s(&row["app"])),
        pane: c["pane"].as_u64().or(row["pane"].as_u64()).map(|p| p as u32),
        state,
        since,
        wrong,
        proposed,
        changes,
    })
}

/// A run's Eval, as the record says it: the one a Seal on the run seals,
/// what it found, and when it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    pub eval: String,
    pub found: usize,
    /// It found nothing at all: nothing wrong, nothing unsettled.
    pub nothing: bool,
    pub at: Option<i64>,
}

/// The Eval a Seal on the run `item` (its root Ask) seals, once judged.
pub fn judged_of(work: &weft_core::work::Work, item: &str) -> Option<Judged> {
    let unit = work.of_ask(item)?;
    let eval = work.to_seal(unit)?;
    let report = eval.report.as_ref()?;
    Some(Judged {
        eval: eval.id.clone(),
        found: report.faults,
        nothing: report.faults + report.cannot_settle + report.against_decisions == 0,
        at: eval.completed_at.as_deref().and_then(weft_core::turns::millis),
    })
}

/// A run waiting for the person's review, as To review shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub item: String,
    pub title: String,
    /// When it was ready, as its row says it, and as a time of day.
    pub when: String,
    pub time: String,
    /// Its steps, and each agent that took them with how many.
    pub steps: usize,
    pub agents: String,
    /// What its lead, or a team of one's agent, said of it last, and who.
    pub said: Option<String>,
    pub by: String,
    /// Its Eval, once judged.
    pub eval: Option<Judged>,
}

impl Run {
    /// Its head's line: its steps, who took them, when it was ready.
    pub fn about(&self) -> String {
        let key = if self.steps == 1 { "team.review_step" } else { "team.review_steps" };
        let n = self.steps.to_string();
        fill(key, &[("n", &n), ("agents", &self.agents), ("time", &self.time)])
    }

    /// Its Eval found nothing: it may be sealed with the others like it.
    pub fn clean(&self) -> bool {
        self.eval.as_ref().is_some_and(|j| j.nothing)
    }

    /// Its line under its title: `ready · ` and its Eval's, in its tone.
    pub fn eval_said(&self) -> (String, String, Tone) {
        let ready = format!("{} · ", word("team.ready"));
        match &self.eval {
            None => (ready, word("team.no_eval_yet").to_string(), Tone::Muted),
            Some(j) => {
                let ready = format!("{ready}{}", fill("team.eval_of", &[("said", "")]));
                match j.nothing {
                    true => (ready, word("team.nothing_found").to_string(), Tone::Teal),
                    false => {
                        let n = j.found.to_string();
                        (ready, fill("team.found", &[("n", &n)]), Tone::Amber)
                    }
                }
            }
        }
    }
}

/// The runs of a team that wait for the person's review, oldest first.
pub fn to_review(
    view: &Value,
    title: &dyn Fn(&str) -> Option<String>,
    judged: &dyn Fn(&str) -> Option<Judged>,
    now: i64,
    zone: i64,
) -> Vec<Run> {
    let lead = list(&view["agents"]).find(|a| a["role"] == "lead").map(|a| s(&a["name"]));
    let mut runs: Vec<Run> = list(&view["work"])
        .filter(|w| w["state"] == "review")
        .map(|w| {
            let item = s(&w["item"]);
            let i = &view["items"][&item];
            let steps: Vec<&Value> =
                list(&i["steps"]).filter(|st| st["state"] != "superseded").collect();
            let mut agents: Vec<(String, usize)> = Vec::new();
            for st in &steps {
                let a = s(&st["agent"]);
                match agents.iter_mut().find(|(n, _)| *n == a) {
                    Some((_, n)) => *n += 1,
                    None => agents.push((a, 1)),
                }
            }
            let ready = i["ready_at"].as_i64().or(i["at"].as_i64()).unwrap_or(0);
            let by = lead.clone().or_else(|| steps.last().map(|st| s(&st["agent"])));
            Run {
                title: title(&item).unwrap_or_else(|| item.clone()),
                when: said_at(ready, now, zone),
                time: crate::tree_view::clock(ready, zone),
                steps: steps.len(),
                agents: agents
                    .iter()
                    .map(|(a, n)| if *n > 1 { format!("{a} ×{n}") } else { a.clone() })
                    .collect::<Vec<_>>()
                    .join(", "),
                said: i["said"].as_str().filter(|t| !t.trim().is_empty()).map(str::to_string),
                by: by.unwrap_or_default(),
                eval: judged(&item),
                item,
            }
        })
        .collect();
    runs.reverse();
    runs
}

/// What a run changed in one repository, as To review shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    pub name: String,
    pub added: u64,
    pub removed: u64,
    pub files: Vec<Changed>,
}

/// One file a run changed, with its lines added and removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    pub path: String,
    pub added: u64,
    pub removed: u64,
}

impl Repo {
    /// Its lines added and removed, and how many files, each in its tone.
    pub fn said(&self) -> Vec<(String, Tone)> {
        let mut out = lines_said(self.added, self.removed);
        let n = match self.files.len() {
            1 => word("reads.one_file").to_string(),
            n => fill("reads.files", &[("n", &n.to_string())]),
        };
        let sep = if out.is_empty() { "" } else { " · " };
        out.push((format!("{sep}{n}"), Tone::Muted));
        out
    }
}

impl Changed {
    /// Its lines added and removed, only those it has.
    pub fn said(&self) -> Vec<(String, Tone)> {
        lines_said(self.added, self.removed)
    }
}

fn lines_said(added: u64, removed: u64) -> Vec<(String, Tone)> {
    let mut out = Vec::new();
    if added > 0 {
        out.push((format!("+{added}"), Tone::Teal));
    }
    if removed > 0 {
        if !out.is_empty() {
            out.push((" ".into(), Tone::Muted));
        }
        out.push((format!("−{removed}"), Tone::Amber));
    }
    out
}

/// What a run changed, by the daemon's read of it: each repository with
/// files, the workspace's first.
pub fn changed_of(read: &Value) -> Vec<Repo> {
    let n = |v: &Value, k: &str| v[k].as_u64().unwrap_or(0);
    list(&read["repos"])
        .map(|r| Repo {
            name: s(&r["repo"]),
            added: n(r, "total_added"),
            removed: n(r, "total_removed"),
            files: list(&r["files"])
                .map(|f| Changed {
                    path: s(&f["path"]),
                    added: n(f, "added"),
                    removed: n(f, "removed"),
                })
                .collect(),
        })
        .filter(|r| !r.files.is_empty())
        .collect()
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
    view: &Value,
    cards: &[&Value],
    agent_of: &dyn Fn(&Value) -> String,
    silent: &str,
    title: &dyn Fn(&str) -> String,
    now: i64,
    zone: i64,
) -> Rows {
    let laid = &view["rows"];
    let running = view["running"] == true;
    let trial = view["trial"] == true;
    let unproven: Vec<String> = cards
        .iter()
        .filter(|c| matches!(c["kind"].as_str(), Some("unproven" | "not_the_ask")))
        .map(|c| agent_of(c))
        .collect();
    let failed: Vec<String> =
        cards.iter().filter(|c| c["kind"] == "failed").map(|c| agent_of(c)).collect();
    // What an agent that needs the person says of itself.
    let needs_word = |name: &str| -> String {
        let n = failed.iter().filter(|f| *f == name).count();
        if n > 0 {
            return fill("team.n_failed", &[("n", &n.to_string())]);
        }
        if unproven.iter().any(|u| u == name) {
            return word("team.may_not_have").to_string();
        }
        let agent = list(&view["agents"]).find(|a| a["name"] == name);
        needs_said(agent.and_then(|a| a["state"].as_str()), silent)
    };
    let has_steps = list(&view["team"]["steps"]).next().is_some();
    let lines: Vec<Line> = list(&laid["rows"])
        .map(|r| {
            let kind = match r["kind"].as_str() {
                Some("lead") => Kind::Lead,
                Some("eval") => Kind::Eval,
                Some("seal") => Kind::Seal,
                Some("coach") => Kind::Coach,
                _ => Kind::Step,
            };
            let agent = s(&r["agent"]);
            let end = matches!(kind, Kind::Eval | Kind::Seal);
            let mark = r["mark"].as_str();
            let n = |k: &str| r[k].as_u64().unwrap_or(0);
            let queued = list(&r["queued"]).next();
            let state = match (kind, mark) {
                (Kind::Eval, _) if n("waiting") > 0 => {
                    let said = fill("team.eval_waits", &[("n", &n("waiting").to_string())]);
                    Some((format!("■ {said}"), Tone::Amber))
                }
                (Kind::Eval, _) if running && !trial => {
                    Some((format!("○ {}", word("team.after_run")), Tone::Faint))
                }
                (Kind::Seal, _) if running && !trial => {
                    Some((format!("○ {}", word("team.after_eval")), Tone::Faint))
                }
                (_, Some("working")) if n("at_work") > 1 => {
                    let said = fill("team.n_working", &[("n", &n("at_work").to_string())]);
                    Some((format!("● {said}"), Tone::Teal))
                }
                (Kind::Lead, Some("working")) => {
                    Some((format!("● {}", word("team.deciding")), Tone::Teal))
                }
                // Between its turns, the lead of a running team is idle.
                (Kind::Lead, None) if running && !trial && view["making"].is_null() => {
                    Some((format!("○ {}", word("team.idle")), Tone::Faint))
                }
                (_, Some("working")) => Some((format!("● {}", word("team.working")), Tone::Teal)),
                (_, Some("needs_you")) => Some((format!("■ {}", needs_word(&agent)), Tone::Amber)),
                _ if queued.is_some() => Some((format!("◌ {}", word("team.queued")), Tone::Muted)),
                (_, Some("reported")) => {
                    Some((format!("✓ {}", word("team.reported")), Tone::Plain))
                }
                // The coach takes no steps: it is never asked one.
                (Kind::Coach, Some("not_asked")) => {
                    Some((format!("○ {}", word("team.idle")), Tone::Faint))
                }
                (_, Some("not_asked")) => {
                    Some((format!("○ {}", word("team.not_asked")), Tone::Faint))
                }
                (_, Some("idle")) => Some((format!("○ {}", word("team.idle")), Tone::Faint)),
                _ => None,
            };
            // What it is on: the work its steps are at, each with how long;
            // else the work a step of its waits on, and after whom.
            let items: Vec<&str> = list(&r["items"]).filter_map(Value::as_str).collect();
            let on = match kind {
                Kind::Lead => items.iter().map(|i| title(i)).collect::<Vec<_>>(),
                Kind::Eval => items.first().map(|i| title(i)).into_iter().collect(),
                Kind::Step if !items.is_empty() => items
                    .iter()
                    .map(|i| match at_work_since(view, i, Some(&agent)) {
                        Some(sent) => format!("{} · {}", title(i), lasted(now - sent)),
                        None => title(i),
                    })
                    .collect(),
                Kind::Step => queued
                    .map(|q| {
                        let after: Vec<&str> =
                            list(&q["after"]).filter_map(Value::as_str).collect();
                        let shown = title(q["item"].as_str().unwrap_or_default());
                        match after.is_empty() {
                            true => shown,
                            false => {
                                let after =
                                    fill("team.after_agent", &[("agent", &after.join(", "))]);
                                format!("{shown} · {after}")
                            }
                        }
                    })
                    .into_iter()
                    .collect(),
                Kind::Coach => list(&view["coach"]["changes"])
                    .filter_map(|c| c["at"].as_i64())
                    .max()
                    .map(|at| fill("team.coach_last", &[("when", &day(at, now, zone))]))
                    .into_iter()
                    .collect(),
                Kind::Seal => Vec::new(),
            };
            let app = match kind {
                _ if end && trial => word("team.not_in_test").to_string(),
                _ if end => word("team.whole_run").to_string(),
                _ if r["missing"] == true => word("team.being_written").to_string(),
                Kind::Coach => with_effort(view, &agent, s(&r["app"])),
                _ => match r["for_each"].as_str() {
                    Some(thing) => {
                        format!("{} · {}", s(&r["app"]), fill("team.for_each", &[("thing", thing)]))
                    }
                    None => s(&r["app"]),
                },
            };
            let mut notes: Vec<String> = Vec::new();
            if let Some(back) = r["back"].as_str() {
                notes.push(fill("team.findings_back", &[("agent", back)]));
            }
            let after = r["after"].as_array().map_or(0, Vec::len);
            if after > 1 {
                notes.push(fill("team.waits_for_all", &[("n", &after.to_string())]));
            }
            match kind {
                Kind::Lead if has_steps => notes.push(word("team.hands_out").to_string()),
                Kind::Lead => notes.push(word("team.picks").to_string()),
                _ if end && trial => {}
                Kind::Eval if r["auto"] == true => notes.push(word("team.on_its_own").to_string()),
                _ if end => notes.push(word("team.you_start_it").to_string()),
                _ => {}
            }
            let dot = match (kind, mark) {
                (Kind::Eval | Kind::Seal, _) => Dot::Square,
                // The lead takes no steps: it has no dot.
                (Kind::Lead, _) => Dot::None,
                (_, Some("working")) => Dot::Working,
                (_, Some("reported")) => Dot::Reported,
                (_, Some("needs_you")) => Dot::NeedsYou,
                _ => Dot::Ring,
            };
            let name = match kind {
                Kind::Eval => word("act.eval").to_string(),
                Kind::Seal => word("act.seal").to_string(),
                _ => agent,
            };
            Line {
                kind,
                name,
                app,
                state,
                note: (!notes.is_empty()).then(|| notes.join(" · ")),
                on: (!on.is_empty()).then(|| on.join(", ")),
                dot,
                pane: r["pane"].as_u64().map(|p| p as u32),
                lane: r["lane"].as_u64().unwrap_or(0) as usize,
                changed: r["changed"] == true,
                missing: r["missing"] == true,
                faint: end && trial,
            }
        })
        .collect();
    let index = |e: &Value, k: &str| e[k].as_u64().unwrap_or(0) as usize;
    let all: Vec<Edge> = list(&laid["edges"])
        .map(|e| Edge { from: index(e, "from"), to: index(e, "to"), back: e["back"] == true })
        .collect();
    // Eval to Seal goes on the line the steps come down; with no line into
    // the Eval, none goes on from it.
    let kind = |i: usize| lines.get(i).map(|l: &Line| l.kind);
    let into = |i: usize| all.iter().any(|e| e.to == i && !e.back);
    let edges = all
        .iter()
        .filter(|e| {
            !(kind(e.from) == Some(Kind::Eval) && kind(e.to) == Some(Kind::Seal) && !into(e.from))
        })
        .copied()
        .collect();
    let panes = list(&laid["panes"])
        .filter_map(|p| {
            let state = match p["mark"].as_str()? {
                "working" => (format!("● {}", word("team.working")), Tone::Teal),
                "reported" => (format!("✓ {}", word("team.reported")), Tone::Faint),
                "idle" => (format!("○ {}", word("team.idle")), Tone::Faint),
                needs => (format!("■ {}", needs_said(Some(needs), silent)), Tone::Amber),
            };
            Some(AgentPane {
                agent: s(&p["agent"]),
                pane: u32::try_from(p["pane"].as_u64()?).ok()?,
                item: s(&p["item"]),
                state,
            })
        })
        .collect();
    Rows { lines, edges, lanes: laid["lanes"].as_u64().unwrap_or(1).max(1) as usize, panes }
}

/// What an agent, or one of its panes, that needs the person says of itself,
/// by the daemon's word for where it stands.
fn needs_said(state: Option<&str>, silent: &str) -> String {
    match state {
        Some("waits_for_you") => word("team.waits").to_string(),
        Some("stopped_twice") => word("team.stopped_twice_state").to_string(),
        Some("silent") => fill("team.no_news", &[("n", silent)]),
        _ => word("team.stopped").to_string(),
    }
}

/// How a file of a team being made stands against when its pane opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileState {
    New,
    Changed,
    Gone,
}

impl FileState {
    /// What FILES says of it.
    pub fn said(self) -> &'static str {
        match self {
            FileState::New => word("team.file_new"),
            FileState::Changed => word("team.file_changed"),
            FileState::Gone => word("team.file_gone"),
        }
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
    /// Each file that differs from when the pane opened: `team.md` first,
    /// then the agents in the team's order, the lead first.
    pub files: Vec<(String, FileState)>,
    /// The team as its folder reads now; none before a view names the pane.
    pub team: Option<Team>,
}

impl Making {
    /// What the view naming `pane` as its making pane says, if one does,
    /// at `now` (milliseconds), `zone` the Mac's distance from UTC.
    pub fn of(views: &[Value], pane: u32, now: i64, zone: i64) -> Option<Making> {
        let view = views.iter().find(|v| v["making"]["pane"].as_u64() == Some(u64::from(pane)))?;
        let m = &view["making"];
        let mut files: Vec<(String, FileState)> = m["files"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(file, state)| {
                let state = match state.as_str() {
                    Some("changed") => FileState::Changed,
                    Some("gone") => FileState::Gone,
                    _ => FileState::New,
                };
                (file.clone(), state)
            })
            .collect();
        // team.md first, then the agents in the team's order, the lead
        // first; any other file after them.
        let lead = list(&view["agents"]).filter(|a| a["role"] == "lead");
        let others = list(&view["agents"]).filter(|a| a["role"] != "lead");
        let order: Vec<String> = list(&view["rows"]["rows"])
            .map(|r| s(&r["agent"]))
            .chain(lead.chain(others).map(|a| s(&a["name"])))
            .filter(|a| !a.is_empty())
            .collect();
        let rank = |file: &str| match file {
            "team.md" => 0,
            _ => {
                let agent = file.strip_prefix("agents/").unwrap_or(file);
                let agent = agent.strip_suffix(".md").unwrap_or(agent);
                1 + order.iter().position(|a| a == agent).unwrap_or(order.len())
            }
        };
        files.sort_by(|(a, _), (b, _)| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
        let trial = view["trial"] == true;
        let mut team = Team::of(view, &|_| None, now, zone);
        if trial {
            // The round Test started, from when its lead did, and what the
            // lead last decided in it.
            if let Some(since) = view["lead"]["since"].as_i64() {
                let time = crate::tree_view::clock(since, zone);
                let said = fill("team.started_by_test", &[("time", &time)]);
                team.starts = vec![Start { said, failed: false, watch: None }];
            }
            let items = view["items"].as_object().into_iter().flat_map(|m| m.values().rev());
            let mut said =
                items.filter_map(|i| i["said"].as_str()).filter(|s| !s.trim().is_empty());
            let lead = team.rows.lines.iter_mut().find(|l| l.kind == Kind::Lead);
            if let (Some(said), Some(lead)) = (said.next(), lead) {
                lead.note = Some(fill("team.decided", &[("said", said)]));
            }
        }
        Some(Making {
            ready: m["ready"].as_bool().unwrap_or(false),
            testing: m["testing"] == true,
            trial,
            files,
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
    use serde_json::json;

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
                          "at": NOON - 3 * HOUR, "steps": [{"ask": "ask_1", "agent": "builder", "pane": 2}]},
                "ask_2": {"state": "ready", "said": "ready, reviewer found nothing wrong",
                          "learned": "Run the tests first.", "at": NOON - 26 * HOUR,
                          "steps": [{"ask": "ask_2", "agent": "reviewer", "pane": 4}]},
                "ask_3": {"state": "working", "said": null, "at": NOON - HOUR,
                          "steps": [{"ask": "ask_3", "agent": "builder", "pane": 3}]},
                "ask_4": {"state": "sealed", "steps": []}
            },
            "staged": [{"id": "delivery/st-1", "agent": "promoter", "item": "ask_1", "at": NOON - 2 * HOUR,
                        "text": "Promote the PROD stop fix\nto PROD.", "why": "you_decide"}],
            "cards": [
                {"id": "delivery/c-2", "kind": "proposal", "item": "ask_4", "at": NOON - 3 * 24 * HOUR,
                 "line": "builder runs the tests before it hands back", "files": ["agents/builder.md"]}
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
        let team = Team::of(&delivery(), &titles, NOON, 0);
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
        assert_eq!(team.needs_you[0].agent.as_deref(), Some("promoter"), "the bell names it");
        // A click opens the step; Edit and Drop live in the opened step.
        let r = &team.needs_you[0];
        assert_eq!((r.click, &r.more[..]), (Some(RowAct::Show), &[RowAct::Edit, RowAct::Drop][..]));
        assert_eq!(r.text, "Promote the PROD stop fix\nto PROD.", "Edit starts from all of it");
        assert!(team.auto_eval && team.auto_coach);

        // Read, it stays with its Send and no longer counts.
        let mut view = delivery();
        view["staged"][0]["read"] = true.into();
        let team = Team::of(&view, &titles, NOON, 0);
        let r = &team.needs_you[0];
        assert_eq!((r.read, r.notice, r.button, team.needs), (true, true, Some(RowAct::Send), 0));
    }

    /// A ready run is work, not a card: its row waits for the person's
    /// Eval, then their Seal, with an amber edge and Review; TEAMS counts it.
    #[test]
    fn a_run_ready_for_review_is_its_work_rows_and_counted_beside_the_team() {
        let mut team = Team::of(&delivery(), &titles, NOON, 0);
        let w = &team.work[2];
        assert_eq!(
            (w.title.as_str(), w.status.as_str(), w.tone, w.review),
            ("Fill check skip", "■ waits for your Eval", Tone::Amber, true)
        );
        assert_eq!(team.review, 1);
        assert!(team.work.iter().filter(|w| w.item != "ask_2").all(|w| !w.review));
        team.judged(&|item| item == "ask_2");
        assert_eq!(team.work[2].status, "■ waits for your Seal");
    }

    #[test]
    fn work_its_team_stopped_before_it_was_ready_reads_stopped() {
        let mut view = delivery();
        view["running"] = false.into();
        view["items"]["ask_1"]["state"] = "stopped".into();
        let team = Team::of(&told(view), &titles, NOON, 0);
        let w = team.work.iter().find(|w| w.item == "ask_1").unwrap();
        assert_eq!((w.status.as_str(), w.tone), ("stopped", Tone::Faint));
    }

    #[test]
    fn each_work_says_its_time_what_the_lead_decided_and_what_the_team_learned() {
        let team = Team::of(&delivery(), &titles, NOON, 0);
        let work: Vec<(&str, &str, Option<&str>, &str)> = team
            .work
            .iter()
            .map(|w| (w.title.as_str(), w.status.as_str(), w.said.as_deref(), w.when.as_str()))
            .collect();
        assert_eq!(
            work,
            [
                ("Retention job", "● working", None, "Today 11:00"),
                (
                    "Missing PROD stop",
                    "■ needs you",
                    Some("lead: sent it back to builder, the test was missing"),
                    "Today 09:00"
                ),
                (
                    "Fill check skip",
                    "■ waits for your Eval",
                    Some(
                        "lead: ready, reviewer found nothing wrong · the team learned: Run the tests first."
                    ),
                    "Yesterday 10:00"
                ),
            ],
            "sealed work is in Done, not here; a step staged for your yes needs you"
        );
        // A test run has no Eval or Seal: it waits for none.
        let mut view = delivery();
        view["items"]["ask_2"]["trial"] = true.into();
        let tried = Team::of(&told(view), &titles, NOON, 0);
        assert_eq!((tried.work[2].status.as_str(), tried.work[2].tone), ("test run", Tone::Muted));
    }

    const MIN: i64 = 60_000;
    const DAY: i64 = 24 * HOUR;

    /// The game research team, as the cards show it: a scout on one run,
    /// three analysts and a listener on another with the designer queued
    /// after them, one waiting on its own until a set time, two ready for
    /// review; its coach mid-round with a change proposed, three changes
    /// made (one undone), and what went wrong since its last round.
    fn game_research() -> Value {
        let step = |agent: &str, after: &[&str]| json!({"agent": agent, "after": after});
        let agent = |name: &str, role: &str, state: &str, app: &str| {
            json!({"name": name, "role": role, "state": state, "panes": [],
                   "execution": {"title": app}})
        };
        let done = |ask: &str, agent: &str, sent: i64, reported: i64| json!({"ask": ask, "agent": agent, "state": "reported", "sent_at": sent, "reported_at": reported});
        let open = |ask: &str, agent: &str, sent: i64| json!({"ask": ask, "agent": agent, "state": "delivered", "sent_at": sent});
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
                 "files": ["agents/pricer.md", "team.md"], "at": NOON - MIN},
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
    /// steps are at work, and a queued step after whom; the Eval row counts
    /// the runs that wait for the person; the coach comes after the Seal
    /// with its last change.
    #[test]
    fn each_row_says_every_run_it_is_on_and_the_coach_its_last_change() {
        let team = Team::of(&game_research(), &game_titles, NOON, 0);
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
                ("analyst", Some("● 3 working"), Some("Round · Nov 30 · 12m")),
                ("pricer", Some("✓ reported"), None),
                ("listener", Some("● working"), Some("Round · Nov 30 · 8m")),
                ("designer", Some("◌ queued"), Some("Round · Nov 30 · after analyst, listener")),
                ("critic", Some("○ not asked yet"), None),
                ("Eval", Some("■ 2 waits"), Some("Round · Nov 28")),
                ("Seal", Some("○ after the Eval"), None),
                ("coach", Some("■ 2 need you"), Some("last change Nov 28")),
            ]
        );
        assert_eq!(team.rows.lines[9].app, "Claude Code · effort high");
        assert_eq!(team.rows.lines[0].app, "Claude Code", "no effort, none said");
        let mut quiet = game_research();
        quiet["cards"] = json!([]);
        let team = Team::of(&quiet, &game_titles, NOON, 0);
        assert_eq!(team.rows.lines[9].state, Some(("○ idle".into(), Tone::Faint)), "never asked");
        assert_eq!((team.rows.lines[9].kind, team.review), (Kind::Coach, 2));
    }

    /// Each work row: its state, its stage (steps in the order sent, side
    /// by side while one was at work, then what comes next, what it waits
    /// for on its own, or its Eval) and the lead's latest word.
    #[test]
    fn each_work_row_says_its_state_its_stage_and_the_leads_word() {
        let team = Team::of(&game_research(), &game_titles, NOON, 0);
        let stage = |w: &Work| w.stage.iter().map(|(s, _)| s.as_str()).collect::<String>();
        let rows: Vec<(&str, &str, Tone, String, bool)> = team
            .work
            .iter()
            .map(|w| (w.title.as_str(), w.status.as_str(), w.tone, stage(w), w.review))
            .collect();
        assert_eq!(
            rows,
            [
                ("Battle-pass prices", "● working · 4m", Tone::Teal, "scout ● › analyst ◌ after scout".into(), false),
                (
                    "Round · Nov 30",
                    "● 4 at work",
                    Tone::Teal,
                    "scout ✓ › analyst ● ×3 · pricer ✓ · listener ● › designer ◌ after analyst, listener"
                        .into(),
                    false
                ),
                (
                    "Patch notes digest",
                    "◆ pending · 15:00",
                    Tone::Orange,
                    "scout ✓ › waits for the store's 15:00 update".into(),
                    false
                ),
                ("Round · Nov 29", "■ waits for your Eval", Tone::Amber, "scout ✓ › Eval ■".into(), true),
                ("Round · Nov 28", "■ waits for your Eval", Tone::Amber, "scout ✓ › analyst ✓ ×2 › Eval ■".into(), true),
            ]
        );
        let tones: Vec<Tone> = team.work[1].stage.iter().map(|(_, t)| *t).collect();
        assert_eq!(tones[2], Tone::Teal, "analysts at work");
        assert_eq!(team.work[3].stage.last().unwrap().1, Tone::Amber, "its Eval waits");
        assert_eq!(team.work[0].said.as_deref(), Some("lead: scout finds the passes"));
    }

    /// The coach's screen: what went wrong since its last round, largest
    /// first, then Weft's own defects with no count; the change it proposed;
    /// every change newest first, with what it did since, and an undone one
    /// with no Undo. Its cards are the bell's, by the coach.
    #[test]
    fn the_coach_shows_what_went_wrong_its_proposal_and_every_change() {
        let team = Team::of(&game_research(), &game_titles, NOON, 0);
        let c = team.coach.clone().expect("a coach");
        assert_eq!(
            (c.name.as_str(), c.app.as_str(), c.pane, c.state.as_deref()),
            ("coach", "Claude Code · effort high", Some(9), Some("proposing"))
        );
        assert_eq!(c.since, "WHAT WENT WRONG · SINCE NOV 28");
        let wrong: Vec<(&str, &str, Option<usize>)> =
            c.wrong.iter().map(|w| (w.title.as_str(), w.about.as_str(), w.count)).collect();
        assert_eq!(
            wrong,
            [
                ("analyst stalled", "Round · Nov 30", Some(2)),
                ("you typed into scout's pane", "Battle-pass prices", Some(1)),
                ("Weft: a step's pane closed before its report", "", None),
            ]
        );
        assert_eq!(
            c.proposed,
            Some(Proposed {
                id: "g/c-1".into(),
                line: "pricer cites the store page for every price".into(),
                files: vec!["agents/pricer.md".into(), "team.md".into()],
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
        let p = Team::of(&view, &game_titles, NOON, 0).coach.unwrap().proposed.unwrap();
        assert!(p.testing);

        // No proposal: it coaches while its round runs; none, it says nothing.
        let mut view = game_research();
        view["cards"] = json!([]);
        let coach = |v: &Value| Team::of(v, &game_titles, NOON, 0).coach.unwrap().state;
        assert_eq!(coach(&view).as_deref(), Some("coaching"));
        view["coach"]["round"] = false.into();
        assert_eq!(coach(&view), None);
        // A team with no coach has none.
        assert!(Team::of(&delivery(), &titles, NOON, 0).coach.is_none());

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

    /// To review: the runs waiting, oldest first, each with what its Eval
    /// found; only those whose Eval found nothing are sealed together.
    #[test]
    fn to_review_lists_the_runs_oldest_first_and_only_those_with_nothing_found_seal_together() {
        let judged = |item: &str| match item {
            "r29" => Some(Judged { eval: "e2".into(), found: 0, nothing: true, at: Some(NOON) }),
            "r28" => Some(Judged { eval: "e1".into(), found: 1, nothing: false, at: Some(NOON) }),
            _ => None,
        };
        let runs = to_review(&game_research(), &game_titles, &judged, NOON, 0);
        let shown: Vec<(&str, &str, usize, &str, bool)> = runs
            .iter()
            .map(|r| (r.title.as_str(), r.when.as_str(), r.steps, r.agents.as_str(), r.clean()))
            .collect();
        assert_eq!(
            shown,
            [
                ("Round · Nov 28", "Nov 28 12:00", 3, "scout, analyst ×2", false),
                ("Round · Nov 29", "Yesterday 11:00", 1, "scout", true),
            ]
        );
        let about: Vec<String> = runs.iter().map(Run::about).collect();
        assert_eq!(
            about,
            ["3 steps · scout, analyst ×2 · ready 12:00", "1 step · scout · ready 11:00"]
        );
        let said: Vec<(String, String, Tone)> = runs.iter().map(Run::eval_said).collect();
        assert_eq!(
            said,
            [
                ("ready · Eval: ".into(), "1 found".into(), Tone::Amber),
                ("ready · Eval: ".into(), "nothing found".into(), Tone::Teal),
            ]
        );
        assert_eq!(
            (runs[1].said.as_deref(), runs[1].by.as_str()),
            (Some("ready, critic found nothing"), "lead")
        );
        let none = to_review(&game_research(), &game_titles, &|_| None, NOON, 0);
        assert_eq!(none[0].eval_said().1, "no Eval yet");
        assert!(none.iter().all(|r| !r.clean()), "no Eval: nothing to seal yet");
    }

    /// What a run changed, as To review shows it: each repo with its
    /// lines and files, each file with only the counts it has; a repo with
    /// no files is left out.
    #[test]
    fn a_runs_changes_are_each_repo_and_its_files_with_their_lines() {
        let read = json!({"repos": [
            {"repo": "game-notes", "total_added": 142, "total_removed": 8, "files": [
                {"path": "features/2026-11-28.md", "status": "added", "added": 96, "removed": 0},
                {"path": "prices/rivals.csv", "status": "modified", "added": 38, "removed": 8},
                {"path": "sources.md", "status": "modified", "added": 8, "removed": 0}]},
            {"repo": "site", "total_added": 0, "total_removed": 0, "files": []},
            {"repo": "art", "total_added": 0, "total_removed": 3, "files": [
                {"path": "old.png", "status": "deleted", "added": 0, "removed": 3}]}]});
        let repos = changed_of(&read);
        let said =
            |parts: Vec<(String, Tone)>| parts.into_iter().map(|(t, _)| t).collect::<String>();
        type Shown = (String, String, Vec<(String, String)>);
        let shown: Vec<Shown> = repos
            .iter()
            .map(|r| {
                let files = r.files.iter().map(|f| (f.path.clone(), said(f.said()))).collect();
                (r.name.clone(), said(r.said()), files)
            })
            .collect();
        assert_eq!(
            shown,
            [
                (
                    "game-notes".into(),
                    "+142 −8 · 3 files".into(),
                    vec![
                        ("features/2026-11-28.md".into(), "+96".into()),
                        ("prices/rivals.csv".into(), "+38 −8".into()),
                        ("sources.md".into(), "+8".into()),
                    ]
                ),
                ("art".into(), "−3 · 1 file".into(), vec![("old.png".into(), "−3".into())]),
            ]
        );
        assert_eq!(repos[0].said()[0], ("+142".into(), Tone::Teal));
        assert_eq!(repos[0].said()[1], (" ".into(), Tone::Muted));
        assert_eq!(repos[0].said()[2], ("−8".into(), Tone::Amber));
        assert!(changed_of(&Value::Null).is_empty(), "nothing while it loads");
    }

    #[test]
    fn a_time_at_work_says_itself_short() {
        assert_eq!([4 * MIN, 125 * MIN, 50 * HOUR].map(lasted), ["4m", "2h", "2d"]);
    }

    #[test]
    fn a_team_of_one_says_what_its_agent_decided() {
        let view = told(json!({
            "weave": "release-notes", "running": true,
            "team": {"does": "Drafts the notes for each merged change", "on": []},
            "agents": [{"name": "writer", "state": "working", "panes": [7], "execution": {"title": "Codex"}}],
            "items": {"ask_9": {"state": "ready", "said": "left out the internal refactor, users see no change",
                                "steps": [{"ask": "ask_9", "agent": "writer", "pane": 7}]}},
            "staged": [], "cards": []
        }));
        let team = Team::of(&view, &|_| Some("Notes for #409".into()), 0, 0);
        assert!(team.starts.is_empty() && team.needs_you.is_empty());
        assert_eq!(
            team.work[0].said.as_deref(),
            Some("writer decided: left out the internal refactor, users see no change")
        );
        let names: Vec<&str> = team.rows.lines.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["writer", "Eval", "Seal"], "no lead");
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
        let team = Team::of(&delivery(), &titles, NOON, 0);
        assert_eq!(
            lines(&team),
            [
                ("lead", "Claude Code", Some("● deciding"), Some("hands out each step")),
                ("builder", "Claude Code", Some("● working"), None),
                ("reviewer", "Codex", Some("○ not asked yet"), Some("findings back to builder")),
                ("promoter", "Claude Code", Some("■ waits for you"), None),
                ("Eval", "the whole run", Some("■ 1 waits"), Some("runs on its own")),
                ("Seal", "the whole run", Some("○ after the Eval"), Some("you start it")),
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
                (Dot::NeedsYou, None),
                (Dot::Square, None),
                (Dot::Square, None)
            ]
        );
        // Between its turns the lead of a running team is idle, still with no dot.
        let mut idle = delivery();
        idle["agents"][0]["state"] = "idle".into();
        let lead = &Team::of(&told(idle), &titles, NOON, 0).rows.lines[0];
        assert_eq!(
            (lead.state.as_ref().map(|s| s.0.as_str()), lead.dot),
            (Some("○ idle"), Dot::None)
        );
        let back: Vec<(usize, usize)> =
            team.rows.edges.iter().filter(|e| e.back).map(|e| (e.from, e.to)).collect();
        assert_eq!(back, [(2, 1)]);

        // A step run for each of a kind, waiting for two.
        let mut view = delivery();
        view["team"]["steps"][2] =
            json!({"agent": "promoter", "after": ["reviewer", "builder"], "for_each": "fix"});
        let team = Team::of(&told(view), &titles, NOON, 0);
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
        assert_eq!(pane_of(&views, 3), Some(("delivery".into(), "builder".into())));
        assert_eq!(pane_of(&views, 1), Some(("delivery".into(), "lead".into())));
        assert_eq!(pane_of(&views, 4), None, "a step's pane is no agent's");
    }

    #[test]
    fn what_starts_the_work_says_when_it_comes_next() {
        let team = Team::of(&delivery(), &titles, NOON, 0);
        let starts: Vec<&str> = team.starts.iter().map(|s| s.said.as_str()).collect();
        assert_eq!(
            starts,
            ["watches tools/board · next in 2 min", "every 30 min · next in 12 min"]
        );

        let mut view = delivery();
        view["team"]["on"] = json!([
            {"every": "1d", "say": "the day's notes", "next": 9 * HOUR},
            {"every": "7d", "say": "the week's notes", "next": 71 * HOUR}
        ]);
        // Now is midnight where the Mac is, two hours from UTC.
        let team = Team::of(&told(view), &titles, 0, 2 * HOUR);
        let starts: Vec<&str> = team.starts.iter().map(|s| s.said.as_str()).collect();
        assert_eq!(starts, ["every day · next at 11:00", "every 7 days · next in 3 days"]);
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
        let team = Team::of(&told(view.clone()), &titles, NOON, 0);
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
            ("Its step failed: the team is held", Some("builder"))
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
                ("Missing PROD stop", "■ held · 1 need you", Tone::Amber),
                ("Fill check skip", "■ waits for your Eval", Tone::Amber),
            ]
        );
        // Not held: the work its lead will be woken for is pending till then.
        view["held"] = false.into();
        view["cards"] = json!([]);
        let team = Team::of(&told(view.clone()), &titles, NOON, 0);
        assert_eq!(team.standing, Standing::Working);
        assert_eq!(
            (team.work[0].status.as_str(), team.work[0].tone),
            ("◆ pending · 15:00", Tone::Orange)
        );
        // Stopping: Stop was pressed and turns are ending.
        view["stopping"] = true.into();
        assert_eq!(Team::of(&told(view), &titles, NOON, 0).standing, Standing::Stopping);
    }

    #[test]
    fn an_at_trigger_says_its_days_its_time_and_its_zone() {
        let mut view = delivery();
        view["team"]["on"] = json!([
            {"at": "15:00", "zone": "Europe/Paris", "days": ["mon", "tue", "wed", "thu", "fri"], "say": "s"},
            {"at": "09:30", "zone": null, "days": [], "say": "s"},
            {"at": "18:00", "zone": "America/New_York", "days": ["mon", "wed"], "say": "s"}
        ]);
        let team = Team::of(&told(view), &titles, NOON, 0);
        let starts: Vec<&str> = team.starts.iter().map(|s| s.said.as_str()).collect();
        assert_eq!(
            starts,
            [
                "Mon–Fri at 15:00 Paris time",
                "every day at 09:30",
                "Mon, Wed at 18:00 New York time"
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
        let team = Team::of(&told(view), &titles, NOON, 0);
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
                Some("■ 2 need you"),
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
        let team = Team::of(&told(view), &titles, NOON, 0);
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
    fn a_stopped_team_says_no_state_and_a_test_round_leaves_out_eval_and_seal() {
        let view = told(json!({
            "weave": "release-notes", "running": false,
            "team": {"does": "Drafts the notes", "on": [{"every": "1d", "say": "Do the day's round."}]},
            "agents": [{"name": "writer", "state": "stopped", "panes": [], "execution": {"title": "Codex"}}],
            "items": {}, "staged": [], "cards": []
        }));
        let team = Team::of(&view, &titles, 0, 0);
        assert_eq!((team.title.as_str(), team.standing), ("release notes", Standing::Stopped));
        assert!(team.rows.lines.iter().all(|l| l.state.is_none()));
        assert_eq!(team.starts[0].said, "every day");

        let mut trial = view;
        (trial["running"], trial["trial"]) = (json!(true), json!(true));
        let team = Team::of(&told(trial), &titles, 0, 0);
        let end: Vec<(&str, bool, Option<&str>)> = team.rows.lines[1..]
            .iter()
            .map(|l| (l.app.as_str(), l.faint, l.state.as_ref().map(|s| s.0.as_str())))
            .collect();
        assert_eq!(end, [("not in a test round", true, None), ("not in a test round", true, None)]);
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
        let views = [other, view];
        assert_eq!(Making::of(&views, 8, 0, 0), None, "no view names pane 8");
        let m = Making::of(&views, 9, 0, 0).unwrap();
        assert!(m.ready && !m.testing && !m.trial);
        let files: Vec<(&str, &str)> =
            m.files.iter().map(|(f, s)| (f.as_str(), s.said())).collect();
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
        let m = Making::of(&[told(new)], 4, 0, 0).unwrap();
        assert!(!m.ready);
        assert_eq!(m.files, [("team.md".to_string(), FileState::New)]);
    }
}
