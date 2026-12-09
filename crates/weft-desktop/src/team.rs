//! A team, as its screens show it, from the daemon's view of it: its head,
//! what it puts in front of the person (NEEDS YOU), its rows (TEAM), what
//! starts its work, and its work (WORK); and what a pane making or changing
//! a team shows beside it. Nothing here is decided again: the rows, their
//! lanes and their lines are `weft_core`'s, the states the daemon's, and how
//! many things need the person is `weft_core`'s.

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
    /// Work the lead said is ready.
    Eval,
    /// A change the team could learn, taken or let go.
    Accept,
    DropProposal,
    /// The lead stopped and could not restart.
    Restart,
    /// A step failed and the team is held: each failed step typed again.
    Resume,
    /// The agent's pane, in front.
    Open,
    /// A row that asks nothing, put away.
    Dismiss,
    /// A row opened in place: a staged step's words, a change's diff.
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
    /// The staged step's words, or the proposal's diff.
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
    /// It is one of the bell's Notifications: any but a change offered, and
    /// an agent app asking, which is its agent's.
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

/// One of a team's rows: the lead, a step, the run's Eval or its Seal.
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

/// A work of the team.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
    pub item: String,
    pub title: String,
    /// The agent of its latest step, ticked once it is done.
    pub agent: String,
    pub status: String,
    pub tone: Tone,
    /// What the lead last decided of it, or what a team of one's agent
    /// said it decided, and what the team learned from it.
    pub said: Option<String>,
    /// When it started, as its row says it.
    pub when: String,
    /// It waited for the person and they read all of it: it no longer counts.
    pub read: bool,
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
    /// Dismiss all: an unread card the person may leave unanswered is there
    /// (any but a change offered; a staged step has its Drop).
    pub dismiss_all: bool,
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
        for c in &cards {
            let item = item_of(c);
            let on_item = || {
                let shown = item.as_deref().map(title_of_item).unwrap_or_default();
                fill("team.on_item", &[("title", &shown)])
            };
            let pane = c["pane"].as_u64().map(|p| p as u32);
            let kind = c["kind"].as_str().unwrap_or_default();
            let (title, about, text) = match kind {
                // What the run's lead said of it is on its work's row.
                "ready" => (
                    word("team.ready_title").to_string(),
                    word("team.ready_about").to_string(),
                    String::new(),
                ),
                "proposal" => {
                    let diff = s(&c["diff"]);
                    // What the change adds, in its first line.
                    let first = diff
                        .lines()
                        .find(|l| l.starts_with('+') && !l.starts_with("+++"))
                        .map(|l| l[1..].trim().to_string())
                        .unwrap_or_default();
                    (word("team.learn_title").to_string(), first, diff)
                }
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
                // Every card may go unanswered: no Eval wanted, no fix needed.
                "ready" => (Some(RowAct::Eval), true, Some(RowAct::Work), Vec::new()),
                "proposal" => {
                    (Some(RowAct::Accept), false, Some(RowAct::Show), vec![RowAct::DropProposal])
                }
                "lead_gone" => (Some(RowAct::Restart), true, open, Vec::new()),
                "failed" => (Some(RowAct::Resume), true, open, Vec::new()),
                "watch_failed" => (None, true, None, Vec::new()),
                // It goes once its person has answered it, in its pane.
                "asks_you" => (open, true, open, Vec::new()),
                _ => (open, true, open.or(item.as_ref().map(|_| RowAct::Work)), Vec::new()),
            };
            let owner = match kind {
                "ready" | "proposal" | "watch_failed" => Owner::Work,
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
                    notice: !matches!(kind, "proposal" | "asks_you"),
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
                    (false, Some(next)) => format!("{short}, {next}"),
                    (false, None) => short,
                };
                Start { said, failed, watch: t["watch"].as_str().map(str::to_string) }
            })
            .collect();

        let mut rows = rows_of(view, &cards, &agent_of, &silent);

        // The work not yet sealed, newest first, each with what was decided
        // of it last and what the team learned from it.
        let lead = list(&view["agents"]).any(|a| a["role"] == "lead");
        let mut work: Vec<(i64, Work)> = Vec::new();
        for (id, i) in items.into_iter().flatten() {
            let state = i["state"].as_str().unwrap_or_default();
            if state == "sealed" {
                continue;
            }
            let agent = list(&i["steps"]).last().map(|st| s(&st["agent"])).unwrap_or_default();
            // Its leaves the person has not read.
            let leaves = needs_you
                .iter()
                .filter(|(_, r)| !r.read && r.item.as_deref() == Some(id.as_str()))
                .count();
            let wake = list(&view["wakes"])
                .filter(|w| w["item"] == id.as_str())
                .filter_map(|w| w["at"].as_i64())
                .min();
            // What it waits for, all of it read: it no longer counts.
            let notices: Vec<&&Value> = cards
                .iter()
                .filter(|c| c["item"] == id.as_str() && c["kind"] != "proposal")
                .collect();
            let all_read = !notices.is_empty() && notices.iter().all(|c| read(c));
            let (status, tone, done) = match state {
                // A test run has no Eval. With the team's own Eval, ready
                // work is done; else it waits.
                "ready" if i["trial"] == true => {
                    (word("team.test_run").to_string(), Tone::Muted, true)
                }
                "ready" if view["team"]["auto_eval"] == true => {
                    (word("team.done").to_string(), Tone::Teal, true)
                }
                "ready" => (word("team.waits_for_eval").to_string(), Tone::Amber, true),
                // Its team stopped before it was ready: Start goes on with it.
                "stopped" => (word("team.stopped").to_string(), Tone::Faint, false),
                _ if held && leaves > 0 => {
                    (fill("team.held_need_n", &[("n", &leaves.to_string())]), Tone::Amber, false)
                }
                _ if held => (format!("◌ {}", word("team.held")), Tone::Muted, false),
                _ if leaves > 0 => (word("team.needs_you").to_string(), Tone::Amber, false),
                _ => match wake {
                    Some(at) => {
                        let time = crate::tree_view::clock(at, zone);
                        (format!("◆ {} · {time}", word("team.pending")), Tone::Orange, false)
                    }
                    None => (word("team.working").to_string(), Tone::Muted, false),
                },
            };
            let said =
                i["said"].as_str().filter(|said| !said.trim().is_empty()).map(|said| match lead {
                    true => fill("team.lead_said", &[("said", said)]),
                    false => fill("team.agent_said", &[("agent", &agent), ("said", said)]),
                });
            let learned = i["learned"].as_str().map(|what| fill("team.learned", &[("what", what)]));
            let said: Vec<String> = said.into_iter().chain(learned).collect();
            let read = tone == Tone::Amber && all_read;
            let tone = if read { Tone::Muted } else { tone };
            work.insert(
                0,
                (
                    at(i),
                    Work {
                        item: id.clone(),
                        title: title_of_item(id),
                        agent: if done { format!("{agent} ✓") } else { agent },
                        status,
                        tone,
                        said: (!said.is_empty()).then(|| said.join(" · ")),
                        when: said_at(at(i), now, zone),
                        read,
                    },
                ),
            );
        }
        work.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        let work: Vec<Work> = work.into_iter().map(|(_, w)| w).collect();
        let needs_you = placed(needs_you, &mut rows, &work);

        Team {
            title: title_of(&name),
            name,
            does: s(&team["does"]),
            running,
            draft: view["draft"] == true,
            trial,
            standing,
            needs: weft_core::weave::needs_you(view),
            dismiss_all: cards.iter().any(|c| c["kind"] != "proposal" && !read(c)),
            needs_you,
            starts,
            rows,
            work,
            auto_eval: team["auto_eval"] == true,
            auto_coach: team["auto_coach"] == true,
        }
    }
}

/// Each row put as a leaf of the work it is about, if that work is shown.
/// An agent's row with more than one unread says how many.
fn placed(rows_of: Vec<(Owner, Row)>, rows: &mut Rows, work: &[Work]) -> Vec<Row> {
    for l in rows.lines.iter_mut().filter(|l| matches!(l.kind, Kind::Lead | Kind::Step)) {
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
/// state in its own words when it needs the person.
fn rows_of(
    view: &Value,
    cards: &[&Value],
    agent_of: &dyn Fn(&Value) -> String,
    silent: &str,
) -> Rows {
    let laid = &view["rows"];
    let running = view["running"] == true;
    let trial = view["trial"] == true;
    let unproven: Vec<String> = cards
        .iter()
        .filter(|c| matches!(c["kind"].as_str(), Some("unproven" | "not_the_ask")))
        .map(|c| agent_of(c))
        .collect();
    // What an agent that needs the person says of itself.
    let needs_word = |name: &str| -> String {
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
                _ => Kind::Step,
            };
            let agent = s(&r["agent"]);
            let end = matches!(kind, Kind::Eval | Kind::Seal);
            let mark = r["mark"].as_str();
            let state = match (kind, mark) {
                (Kind::Eval, _) if running && !trial => {
                    Some((format!("○ {}", word("team.after_run")), Tone::Faint))
                }
                (Kind::Seal, _) if running && !trial => {
                    Some((format!("○ {}", word("team.after_eval")), Tone::Faint))
                }
                (_, Some("working")) => Some((format!("● {}", word("team.working")), Tone::Teal)),
                (_, Some("reported")) => {
                    Some((format!("✓ {}", word("team.reported")), Tone::Plain))
                }
                (_, Some("not_asked")) => {
                    Some((format!("○ {}", word("team.not_asked")), Tone::Faint))
                }
                (_, Some("idle")) => Some((format!("○ {}", word("team.idle")), Tone::Faint)),
                (_, Some("needs_you")) => Some((format!("■ {}", needs_word(&agent)), Tone::Amber)),
                _ => None,
            };
            let app = match kind {
                _ if end && trial => word("team.not_in_test").to_string(),
                _ if end => word("team.whole_run").to_string(),
                _ if r["missing"] == true => word("team.being_written").to_string(),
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
                (_, Some("working")) => Dot::Working,
                (_, Some("reported")) => Dot::Reported,
                (_, Some("needs_you")) => Dot::NeedsYou,
                // The lead's dot only once it has a state: a draft's has none.
                (Kind::Lead, _) if state.is_none() => Dot::None,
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

    /// A view as the daemon tells it, its rows laid out as it lays them.
    fn told(mut view: Value) -> Value {
        view["rows"] = weft_core::weave::rows::of(&view);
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
                {"id": "delivery/c-1", "kind": "ready", "item": "ask_2", "text": "Checked in DEV",
                 "at": NOON - HOUR},
                {"id": "delivery/c-2", "kind": "proposal", "item": "ask_4", "at": NOON - 3 * 24 * HOUR,
                 "diff": "--- a/agents/builder.md\n+++ b/agents/builder.md\n+Run the tests before you hand back.\n"}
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
        assert_eq!(
            (team.standing, team.needs),
            (Standing::Working, 1),
            "a proposal and a ready run are no need"
        );
        assert_eq!(
            said(&team.needs_you),
            [
                (
                    "Ready for Eval",
                    "The run is over · you start its Eval",
                    "Today 11:00",
                    Some(RowAct::Eval),
                    true
                ),
                (
                    "Next step waits for your yes: Promote the PROD stop fix",
                    "Click to read or change it before it goes",
                    "Today 10:00",
                    Some(RowAct::Send),
                    false
                ),
                (
                    "The team can learn from your Seal",
                    "Run the tests before you hand back.",
                    "Nov 27 12:00",
                    Some(RowAct::Accept),
                    false
                ),
            ]
        );
        // Each a leaf of its work; a change learned from sealed work, first.
        assert_eq!(under(&team), ["work Fill check skip", "work Missing PROD stop", "first"]);
        let agents: Vec<Option<&str>> = team.needs_you.iter().map(|r| r.agent.as_deref()).collect();
        assert_eq!(agents, [None, Some("promoter"), None], "the bell names the agent");
        // A click opens what a row is about; Edit and Drop live in the opened step.
        let clicks: Vec<(Option<RowAct>, &[RowAct])> =
            team.needs_you.iter().map(|r| (r.click, &r.more[..])).collect();
        assert_eq!(
            clicks,
            [
                (Some(RowAct::Work), &[][..]),
                (Some(RowAct::Show), &[RowAct::Edit, RowAct::Drop][..]),
                (Some(RowAct::Show), &[RowAct::DropProposal][..]),
            ]
        );
        assert_eq!(
            team.needs_you[1].text, "Promote the PROD stop fix\nto PROD.",
            "Edit starts from all of it"
        );
        assert!(team.auto_eval && team.auto_coach);
        // Every card can go unanswered: Dismiss all takes them, never a step
        // waiting for its Send or a change offered, which have their Drop.
        assert!(team.dismiss_all);
        let mut none = delivery();
        none["cards"] = json!([]);
        assert!(!Team::of(&none, &titles, NOON, 0).dismiss_all, "nothing to dismiss");
    }

    #[test]
    fn a_read_card_stays_with_its_eval_and_its_work_no_longer_waits_for_the_person() {
        let mut view = delivery();
        view["team"]["auto_eval"] = false.into();
        let team = Team::of(&view, &titles, NOON, 0);
        let ready = &team.needs_you[0];
        assert_eq!((ready.button, ready.dismiss, ready.read), (Some(RowAct::Eval), true, false));
        let w = &team.work[2];
        assert_eq!((w.status.as_str(), w.tone, w.read), ("waits for Eval", Tone::Amber, false));

        // Read, it keeps its Eval and loses its ✕; its work is no longer amber.
        view["cards"][0]["read"] = true.into();
        let team = Team::of(&view, &titles, NOON, 0);
        let ready = &team.needs_you[0];
        assert_eq!((ready.button, ready.dismiss, ready.read), (Some(RowAct::Eval), false, true));
        let w = &team.work[2];
        assert_eq!((w.status.as_str(), w.tone, w.read), ("waits for Eval", Tone::Muted, true));
        assert_eq!(team.needs, 1, "only the staged step counts");
        assert!(!team.dismiss_all, "nothing unread to dismiss");

        // A staged step read stays, with its Send; a change offered is no
        // notification, nor an agent app asking, which is its agent's.
        view["staged"][0]["read"] = true.into();
        let team = Team::of(&view, &titles, NOON, 0);
        let rows: Vec<(bool, bool)> = team.needs_you.iter().map(|r| (r.read, r.notice)).collect();
        assert_eq!(rows, [(true, true), (true, true), (false, false)]);
        assert_eq!(team.needs, 0);
    }

    #[test]
    fn work_its_team_stopped_before_it_was_ready_reads_stopped() {
        let mut view = delivery();
        view["running"] = false.into();
        view["items"]["ask_1"]["state"] = "stopped".into();
        let team = Team::of(&view, &titles, NOON, 0);
        let w = team.work.iter().find(|w| w.item == "ask_1").unwrap();
        assert_eq!((w.status.as_str(), w.tone, w.read), ("stopped", Tone::Faint, false));
    }

    #[test]
    fn each_work_says_its_time_what_the_lead_decided_and_what_the_team_learned() {
        // Ready work waits for the person's Eval; with the team's own, it is done.
        let mut view = delivery();
        view["team"]["auto_eval"] = false.into();
        let team = Team::of(&view, &titles, NOON, 0);
        let work: Vec<(&str, &str, &str, Option<&str>, &str)> = team
            .work
            .iter()
            .map(|w| {
                (
                    w.title.as_str(),
                    w.agent.as_str(),
                    w.status.as_str(),
                    w.said.as_deref(),
                    w.when.as_str(),
                )
            })
            .collect();
        assert_eq!(
            work,
            [
                ("Retention job", "builder", "working", None, "Today 11:00"),
                (
                    "Missing PROD stop",
                    "builder",
                    "needs you",
                    Some("lead: sent it back to builder, the test was missing"),
                    "Today 09:00"
                ),
                (
                    "Fill check skip",
                    "reviewer ✓",
                    "waits for Eval",
                    Some(
                        "lead: ready, reviewer found nothing wrong · the team learned: Run the tests first."
                    ),
                    "Yesterday 10:00"
                ),
            ],
            "sealed work is in Done, not here; a step staged for your yes needs you"
        );
        assert_eq!(team.work[2].tone, Tone::Amber);
        let own = Team::of(&delivery(), &titles, NOON, 0);
        assert_eq!((own.work[2].status.as_str(), own.work[2].tone), ("done", Tone::Teal));
        // A test run has no Eval or Seal: it waits for none.
        view["items"]["ask_2"]["trial"] = true.into();
        let tried = Team::of(&view, &titles, NOON, 0);
        assert_eq!((tried.work[2].status.as_str(), tried.work[2].tone), ("test run", Tone::Muted));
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
                ("lead", "Claude Code", Some("● working"), Some("hands out each step")),
                ("builder", "Claude Code", Some("● working"), None),
                ("reviewer", "Codex", Some("○ not asked yet"), Some("findings back to builder")),
                ("promoter", "Claude Code", Some("■ waits for you"), None),
                ("Eval", "the whole run", Some("○ after the run"), Some("runs on its own")),
                ("Seal", "the whole run", Some("○ after the Eval"), Some("you start it")),
            ]
        );
        let dots: Vec<(Dot, Option<u32>)> =
            team.rows.lines.iter().map(|l| (l.dot, l.pane)).collect();
        assert_eq!(
            dots,
            [
                (Dot::Working, Some(1)),
                (Dot::Working, Some(3)),
                (Dot::Ring, None),
                (Dot::NeedsYou, None),
                (Dot::Square, None),
                (Dot::Square, None)
            ]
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
        assert_eq!(starts, ["watches tools/board, next in 2 min", "every 30 min, next in 12 min"]);

        let mut view = delivery();
        view["team"]["on"] = json!([
            {"every": "1d", "say": "the day's notes", "next": 9 * HOUR},
            {"every": "7d", "say": "the week's notes", "next": 71 * HOUR}
        ]);
        // Now is midnight where the Mac is, two hours from UTC.
        let team = Team::of(&told(view), &titles, 0, 2 * HOUR);
        let starts: Vec<&str> = team.starts.iter().map(|s| s.said.as_str()).collect();
        assert_eq!(starts, ["every day, next at 11:00", "every 7 days, next in 3 days"]);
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
        let work: Vec<(&str, &str, Tone)> =
            team.work.iter().map(|w| (w.title.as_str(), w.status.as_str(), w.tone)).collect();
        assert_eq!(
            work,
            [
                ("Retention job", "◌ held", Tone::Muted),
                ("Missing PROD stop", "held · 1 need you", Tone::Amber),
                ("Fill check skip", "done", Tone::Teal),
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
