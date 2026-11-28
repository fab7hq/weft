//! A team, as its screen shows it, from the daemon's view of it: its head,
//! what it puts in front of the person (NEEDS YOU), the picture of what
//! starts its work, its lead and its agents (TEAM), and its work (WORK).
//! Nothing here is decided again: the states are the daemon's, and how many
//! things need the person is `weft_core`'s.

use serde_json::Value;
use weft_core::words::{fill, word};

/// Where a team stands, as its tree row and its head say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Working,
    /// Running, its lead gone: the team waits for the person.
    WaitsForYou,
    Stopped,
}

/// How a word on the screen is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Muted,
    Teal,
    Amber,
}

/// What a NEEDS YOU row offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RowAct {
    /// A staged step: let it go, change its words, or send it.
    Drop,
    Edit,
    Send,
    /// Work the lead said is ready.
    Eval,
    Seal,
    /// A plan written by a plan step.
    ReadPlan,
    Change,
    Build,
    /// A change to the team's own files, after the person's Seal.
    SeeChange,
    DropProposal,
    Accept,
    /// The lead stopped and could not restart.
    StartAgain,
    /// A card that asks nothing but a look.
    Dismiss,
    /// The agent's pane, in front.
    Open,
}

/// One NEEDS YOU row: a staged step or a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The staged step's or the card's id, `<team>/…`: what an act names.
    pub id: String,
    pub title: String,
    pub about: String,
    /// The work it is about, by its root Ask.
    pub item: Option<String>,
    /// The agent's pane it is about.
    pub pane: Option<u32>,
    /// The staged step's words, the proposal's diff, or the plan's file.
    pub text: String,
    pub acts: Vec<RowAct>,
}

/// What starts the team's work: a trigger, or the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    pub label: String,
    pub when: String,
    /// It failed: drawn amber.
    pub failed: bool,
}

/// The lead or an agent in the picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub name: String,
    /// Its agent app's title.
    pub app: String,
    /// Its state, when it has one to say, and its colour.
    pub state: Option<(String, Tone)>,
    /// What it hands back.
    pub expect: String,
    /// Its panes, when more than one.
    pub panes: usize,
    pub lead: bool,
}

impl Node {
    /// It waits for the person, or something went wrong: its line is amber.
    pub fn waits(&self) -> bool {
        self.state.as_ref().is_some_and(|(_, t)| *t == Tone::Amber)
    }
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
}

/// One agent's line in the trial round: how its latest trial step stands,
/// and what it said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrialRow {
    pub agent: String,
    /// `✓` it answered, `■` it failed or is stuck, `●` at work, `○` waiting
    /// for the person's Send.
    pub mark: &'static str,
    pub tone: Tone,
    /// Its reply's first line, else what stands.
    pub said: String,
}

/// The trial round as it stands: each agent but the lead, by its latest
/// trial step (Ask ids are time-ordered), or its trial step still staged.
pub fn trial_rows(view: &Value) -> Vec<TrialRow> {
    let trial = |v: &Value| v["why"] == "test";
    let items: Vec<(&String, &Value)> = view["items"].as_object().into_iter().flatten().collect();
    let cards: Vec<&Value> = view["cards"].as_array().into_iter().flatten().collect();
    let silent = minutes(view["team"]["limits"]["silent_after"].as_str().unwrap_or("10m"));
    let mut rows = Vec::new();
    for a in view["agents"].as_array().into_iter().flatten().filter(|a| a["role"] != "lead") {
        let name = s(&a["name"]);
        let staged = view["staged"].as_array().into_iter().flatten();
        if staged.into_iter().any(|st| trial(st) && st["agent"] == name.as_str()) {
            let said = word("team.waits").to_string();
            rows.push(TrialRow { agent: name, mark: "○", tone: Tone::Muted, said });
            continue;
        }
        let latest = items
            .iter()
            .flat_map(|(id, i)| {
                i["steps"].as_array().into_iter().flatten().map(move |st| (*id, st))
            })
            .filter(|(_, st)| trial(st) && st["agent"] == name.as_str())
            .max_by(|x, y| s(&x.1["ask"]).cmp(&s(&y.1["ask"])));
        let Some((item, step)) = latest else { continue };
        let reply = step["reply"].as_str().map(str::to_string);
        let stuck = cards.iter().find_map(|c| match c["kind"].as_str() {
            Some("exited") if c["item"] == item.as_str() => {
                Some(word("team.stopped_twice_state").to_string())
            }
            Some("stalled") if c["item"] == item.as_str() => {
                Some(fill("team.no_news", &[("n", &silent)]))
            }
            _ => None,
        });
        let (mark, tone, said) = match (step["state"].as_str(), stuck) {
            (Some("unproven" | "not_the_ask"), _) => {
                ("■", Tone::Amber, reply.unwrap_or_else(|| word("team.may_not_have").into()))
            }
            (_, Some(stuck)) => ("■", Tone::Amber, stuck),
            (Some("reported"), _) => {
                ("✓", Tone::Teal, reply.unwrap_or_else(|| word("team.done").into()))
            }
            _ => ("●", Tone::Teal, reply.unwrap_or_else(|| word("team.working").into())),
        };
        rows.push(TrialRow { agent: name, mark, tone, said });
    }
    rows
}

/// A team, as its screens show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Team {
    pub name: String,
    pub title: String,
    pub does: String,
    pub each_step: bool,
    pub running: bool,
    pub standing: Standing,
    /// How many things need the person, as `weft_core` counts them.
    pub needs: usize,
    pub rows: Vec<Row>,
    pub starts: Vec<Start>,
    pub lead: Option<Node>,
    pub agents: Vec<Node>,
    pub work: Vec<Work>,
}

/// A team's name as the screens say it: `release-notes` is "release notes".
pub fn title_of(name: &str) -> String {
    name.replace('-', " ")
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

/// A trigger's name: what it watches, or how often it speaks and what it says.
pub fn trigger_label(t: &Value) -> String {
    let every = when(t["every"].as_str().unwrap_or_default());
    match (t["watch"].as_str(), t["say"].as_str()) {
        (Some(watch), _) => fill("team.watches", &[("watch", watch)]),
        (None, Some(say)) => fill("team.every_says", &[("when", &every), ("say", say)]),
        _ => fill("team.every", &[("when", &every)]),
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

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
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
        let cards: Vec<&Value> = view["cards"].as_array().into_iter().flatten().collect();
        let lead_gone = cards.iter().any(|c| c["kind"] == "lead_gone");
        let standing = match (running, lead_gone) {
            (false, _) => Standing::Stopped,
            (true, true) => Standing::WaitsForYou,
            (true, false) => Standing::Working,
        };
        let title_of_item = |item: &str| title(item).unwrap_or_else(|| item.to_string());
        let items = view["items"].as_object();
        // The agent of the step a card names, by its Ask or its pane.
        let agent_of = |card: &Value| -> String {
            let steps = items
                .into_iter()
                .flat_map(|m| m.values())
                .flat_map(|i| i["steps"].as_array().into_iter().flatten().collect::<Vec<_>>());
            let found = steps.into_iter().rev().find(|st| {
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
                i["steps"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|st| !card["step"].is_null() && st["ask"] == card["step"])
            });
            found.map(|(id, _)| id.clone())
        };
        let silent = minutes(team["limits"]["silent_after"].as_str().unwrap_or("10m"));

        let mut rows: Vec<Row> = Vec::new();
        for st in view["staged"].as_array().into_iter().flatten() {
            let text = s(&st["text"]);
            let agent = s(&st["agent"]);
            let item = st["item"].as_str().map(str::to_string);
            let about = match &item {
                Some(i) => format!("{agent} · {}", title_of_item(i)),
                None => agent,
            };
            rows.push(Row {
                id: s(&st["id"]),
                title: text.lines().next().unwrap_or_default().trim().to_string(),
                about,
                item,
                pane: None,
                text,
                acts: vec![RowAct::Drop, RowAct::Edit, RowAct::Send],
            });
        }
        for c in &cards {
            let item = item_of(c);
            let on_item = || {
                let shown = item.as_deref().map(title_of_item).unwrap_or_default();
                fill("team.on_item", &[("title", &shown)])
            };
            let pane = c["pane"].as_u64().map(|p| p as u32);
            let healing = |title: String, about: String| (title, about, String::new());
            let (title, about, text) = match c["kind"].as_str().unwrap_or_default() {
                "ready" => (
                    fill("team.ready_title", &[("title", &title_of_item(&s(&c["item"])))]),
                    s(&c["text"]),
                    String::new(),
                ),
                "plan_ready" => (
                    fill("team.plan_title", &[("title", &title_of_item(&s(&c["item"])))]),
                    String::new(),
                    s(&c["plan"]),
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
                "lead_gone" => healing(
                    word("team.lead_gone").to_string(),
                    word("team.lead_gone_about").to_string(),
                ),
                "exited" => {
                    healing(fill("team.stopped_twice", &[("agent", &agent_of(c))]), on_item())
                }
                "stalled" => healing(
                    fill("team.silent", &[("agent", &agent_of(c)), ("n", &silent)]),
                    on_item(),
                ),
                "watch_failed" => {
                    healing(fill("team.watch_failed", &[("watch", &s(&c["watch"]))]), s(&c["why"]))
                }
                // A step that may not have reached its agent: unproven, or
                // another prompt arrived.
                _ => healing(fill("team.unproven", &[("agent", &agent_of(c))]), on_item()),
            };
            let acts = match c["kind"].as_str().unwrap_or_default() {
                "ready" => vec![RowAct::Eval, RowAct::Seal],
                "plan_ready" => vec![RowAct::ReadPlan, RowAct::Change, RowAct::Build],
                "proposal" => vec![RowAct::SeeChange, RowAct::DropProposal, RowAct::Accept],
                "lead_gone" => vec![RowAct::StartAgain],
                "watch_failed" => vec![RowAct::Dismiss],
                _ if pane.is_some() => vec![RowAct::Dismiss, RowAct::Open],
                _ => vec![RowAct::Dismiss],
            };
            rows.push(Row { id: s(&c["id"]), title, about, item, pane, text, acts });
        }

        // What starts the work: each trigger, then the person.
        let triggers: Vec<&Value> = team["on"].as_array().into_iter().flatten().collect();
        let mut starts: Vec<Start> = triggers
            .iter()
            .map(|t| {
                let failed = t["watch"].is_string()
                    && cards
                        .iter()
                        .any(|c| c["kind"] == "watch_failed" && c["watch"] == t["watch"]);
                let every = when(t["every"].as_str().unwrap_or_default());
                let when = match (failed, t["next"].as_i64()) {
                    (true, _) => format!("■ {}", word("team.failed")),
                    (false, Some(next)) if running => next_time(next, now, zone),
                    _ => fill("team.every_short", &[("when", &every)]),
                };
                let label = match t["watch"].as_str() {
                    Some(watch) => fill("team.watches", &[("watch", watch)]),
                    None => fill("team.every", &[("when", &every)]),
                };
                Start { label, when, failed }
            })
            .collect();
        starts.push(Start {
            label: word("team.you").to_string(),
            when: word("act.ask").to_string(),
            failed: false,
        });

        // Each agent's state, as the daemon says it; a step that may not
        // have reached one says so on it.
        let unproven: Vec<String> = cards
            .iter()
            .filter(|c| matches!(c["kind"].as_str(), Some("unproven" | "not_the_ask")))
            .map(|c| agent_of(c))
            .collect();
        let node = |a: &Value| -> Node {
            let lead = a["role"] == "lead";
            let name = s(&a["name"]);
            let panes = a["panes"].as_array().map_or(0, Vec::len);
            let amber = |w: String| Some((format!("■ {w}"), Tone::Amber));
            let state = match a["state"].as_str() {
                _ if !running => None,
                _ if unproven.contains(&name) => amber(word("team.may_not_have").to_string()),
                Some("working") if panes > 1 => {
                    let n = fill("team.n_working", &[("n", &panes.to_string())]);
                    Some((format!("● {n}"), Tone::Teal))
                }
                Some("working") => Some((format!("● {}", word("team.working")), Tone::Teal)),
                Some("waits_for_you") => amber(word("team.waits").to_string()),
                Some("stopped_twice") => amber(word("team.stopped_twice_state").to_string()),
                Some("silent") => amber(fill("team.no_news", &[("n", &silent)])),
                Some("stopped") => amber(word("team.stopped").to_string()),
                _ => Some((format!("○ {}", word("team.idle")), Tone::Muted)),
            };
            Node {
                name,
                app: s(&a["execution"]["title"]),
                state,
                expect: s(&a["output"]["expect"]),
                panes,
                lead,
            }
        };
        let all: Vec<&Value> = view["agents"].as_array().into_iter().flatten().collect();
        let lead = all.iter().find(|a| a["role"] == "lead").map(|a| node(a));
        let agents = all.iter().filter(|a| a["role"] != "lead").map(|a| node(a)).collect();

        // The work not yet sealed, newest first.
        let mut work: Vec<Work> = Vec::new();
        for (id, i) in items.into_iter().flatten() {
            let state = i["state"].as_str().unwrap_or_default();
            if state == "sealed" {
                continue;
            }
            let agent = i["steps"].as_array().and_then(|st| st.last()).map(|st| s(&st["agent"]));
            let asks_you = cards.iter().any(|c| {
                c["item"] == id.as_str()
                    && matches!(c["kind"].as_str(), Some("plan_ready" | "exited" | "stalled"))
            });
            let (status, tone, done) = match state {
                "ready" => (word("team.done"), Tone::Teal, true),
                "stopped" => (word("team.needs_you"), Tone::Amber, false),
                _ if asks_you => (word("team.needs_you"), Tone::Amber, false),
                _ => (word("team.working"), Tone::Muted, false),
            };
            let agent = agent.unwrap_or_default();
            work.insert(
                0,
                Work {
                    item: id.clone(),
                    title: title_of_item(id),
                    agent: if done { format!("{agent} ✓") } else { agent },
                    status: status.to_string(),
                    tone,
                },
            );
        }

        Team {
            title: title_of(&name),
            name,
            does: s(&team["does"]),
            each_step: team["you_decide"] != "within_limits",
            running,
            standing,
            needs: weft_core::weave::needs_you(view),
            rows,
            starts,
            lead,
            agents,
            work,
        }
    }

    /// Mark the agents whose trial step failed or is stuck: each says so,
    /// but one that already waits for the person or went wrong says that.
    pub fn mark_trial(&mut self, rows: &[TrialRow]) {
        for row in rows.iter().filter(|r| r.tone == Tone::Amber) {
            let node = self.agents.iter_mut().find(|n| n.name == row.agent);
            if let Some(node) = node.filter(|n| !n.waits()) {
                node.state = Some((format!("■ {}", word("team.in_trial")), Tone::Amber));
            }
        }
    }

    /// The head's line: what the team does, and how the person decides.
    pub fn head(&self) -> String {
        let key = if self.each_step { "team.head_each_step" } else { "team.head_within" };
        fill(key, &[("does", &self.does)])
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A running team as the daemon says it: a lead at work, a builder with
    /// two panes, a promoter with a step staged, and three cards.
    fn delivery() -> Value {
        json!({
            "weave": "delivery", "running": true,
            "team": {"does": "Fixes the bugs assigned to you on your board", "you_decide": "each_step",
                     "on": [{"watch": "tools/board", "every": "10m", "next": 120_000},
                            {"every": "30m", "say": "observation round", "next": 720_000}],
                     "limits": {"silent_after": "10m"}},
            "agents": [
                {"name": "lead", "role": "lead", "state": "working", "panes": [1],
                 "execution": {"title": "Claude Code"}, "output": {"expect": "a step for each agent"}},
                {"name": "builder", "role": null, "state": "working", "panes": [2, 3],
                 "execution": {"title": "Claude Code"}, "output": {"expect": "a branch verified in DEV"}},
                {"name": "reviewer", "role": null, "state": "idle", "panes": [],
                 "execution": {"title": "Codex"}, "output": {"expect": "what is wrong, or ready"}},
                {"name": "promoter", "role": null, "state": "waits_for_you", "panes": [],
                 "execution": {"title": "Claude Code"}, "output": {"expect": "the fix in PROD"}}
            ],
            "items": {
                "ask_1": {"state": "working", "steps": [{"ask": "ask_1", "agent": "builder", "pane": 2}]},
                "ask_2": {"state": "ready", "steps": [{"ask": "ask_2", "agent": "reviewer", "pane": 4}]},
                "ask_3": {"state": "working", "steps": [{"ask": "ask_3", "agent": "builder", "pane": 3}]},
                "ask_4": {"state": "sealed", "steps": []}
            },
            "staged": [{"id": "delivery/st-1", "agent": "promoter", "item": "ask_1",
                        "text": "Promote the PROD stop fix\nto PROD.", "why": "you_decide"}],
            "cards": [
                {"id": "delivery/c-1", "kind": "ready", "item": "ask_2", "text": "Checked in DEV"},
                {"id": "delivery/c-2", "kind": "plan_ready", "item": "ask_3", "agent": "builder",
                 "plan": "plans/retention.md"}
            ]
        })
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

    #[test]
    fn a_running_team_shows_what_needs_you_with_its_acts_and_its_work() {
        let team = Team::of(&delivery(), &titles, 0, 0);
        assert_eq!((team.standing, team.needs), (Standing::Working, 3));
        assert_eq!(
            team.head(),
            "Fixes the bugs assigned to you on your board · you decide each step"
        );
        let rows: Vec<(&str, &str, &[RowAct])> =
            team.rows.iter().map(|r| (r.title.as_str(), r.about.as_str(), &r.acts[..])).collect();
        assert_eq!(
            rows,
            [
                (
                    "Promote the PROD stop fix",
                    "promoter · Missing PROD stop",
                    &[RowAct::Drop, RowAct::Edit, RowAct::Send][..]
                ),
                ("Fill check skip is done", "Checked in DEV", &[RowAct::Eval, RowAct::Seal][..]),
                (
                    "A plan for Retention job",
                    "",
                    &[RowAct::ReadPlan, RowAct::Change, RowAct::Build][..]
                ),
            ]
        );
        assert_eq!(
            team.rows[0].text, "Promote the PROD stop fix\nto PROD.",
            "Edit starts from all of it"
        );
        let work: Vec<(&str, &str, &str)> = team
            .work
            .iter()
            .map(|w| (w.title.as_str(), w.agent.as_str(), w.status.as_str()))
            .collect();
        assert_eq!(
            work,
            [
                ("Retention job", "builder", "needs you"),
                ("Fill check skip", "reviewer ✓", "done"),
                ("Missing PROD stop", "builder", "working"),
            ],
            "sealed work is in Done, not here"
        );
    }

    #[test]
    fn the_picture_says_what_starts_the_work_and_each_agents_state() {
        let team = Team::of(&delivery(), &titles, 0, 0);
        let starts: Vec<(&str, &str)> =
            team.starts.iter().map(|s| (s.label.as_str(), s.when.as_str())).collect();
        assert_eq!(
            starts,
            [
                ("Watches tools/board", "next in 2 min"),
                ("Every 30 min", "next in 12 min"),
                ("You", "Ask")
            ]
        );
        let lead = team.lead.as_ref().unwrap();
        assert_eq!(
            (lead.app.as_str(), lead.state.clone()),
            ("Claude Code", Some(("● working".into(), Tone::Teal)))
        );
        let states: Vec<(&str, Option<String>, bool)> = team
            .agents
            .iter()
            .map(|a| (a.name.as_str(), a.state.clone().map(|s| s.0), a.waits()))
            .collect();
        assert_eq!(
            states,
            [
                ("builder", Some("● 2 working".into()), false),
                ("reviewer", Some("○ idle".into()), false),
                ("promoter", Some("■ waits for you".into()), true),
            ]
        );
    }

    #[test]
    fn a_trigger_due_after_an_hour_says_its_time_and_one_days_off_says_the_days() {
        let mut view = delivery();
        let hour = 3_600_000;
        view["team"]["on"] = json!([
            {"watch": "tools/merges", "every": "5m", "next": 3 * 60_000},
            {"every": "1d", "say": "the day's notes", "next": 9 * hour},
            {"every": "7d", "say": "the week's notes", "next": 71 * hour}
        ]);
        // Now is midnight where the Mac is, two hours from UTC.
        let team = Team::of(&view, &titles, 0, 2 * hour);
        let when: Vec<&str> = team.starts.iter().map(|s| s.when.as_str()).collect();
        assert_eq!(when, ["next in 3 min", "next at 11:00", "next in 3 days", "Ask"]);
    }

    #[test]
    fn healing_cards_offer_dismiss_and_open_and_turn_their_agents_amber() {
        let mut view = delivery();
        view["staged"] = json!([]);
        view["agents"][1]["state"] = json!("stopped_twice");
        view["agents"][2]["state"] = json!("silent");
        view["cards"] = json!([
            {"id": "delivery/c-3", "kind": "lead_gone"},
            {"id": "delivery/c-4", "kind": "exited", "item": "ask_1", "pane": 2, "last": "…"},
            {"id": "delivery/c-5", "kind": "stalled", "item": "ask_2", "step": "ask_2", "pane": 4},
            {"id": "delivery/c-6", "kind": "unproven", "step": "ask_3", "pane": 3},
            {"id": "delivery/c-7", "kind": "watch_failed", "watch": "tools/board",
             "why": "gh: not logged in to github.com"},
            {"id": "delivery/c-8", "kind": "proposal", "item": "ask_4",
             "diff": "--- a/agents/builder.md\n+++ b/agents/builder.md\n+Run the tests before you hand back.\n"}
        ]);
        view["agents"][0]["state"] = json!("stopped");
        let team = Team::of(&view, &titles, 0, 0);
        assert_eq!(team.standing, Standing::WaitsForYou);
        let rows: Vec<(&str, &str, &[RowAct])> =
            team.rows.iter().map(|r| (r.title.as_str(), r.about.as_str(), &r.acts[..])).collect();
        assert_eq!(
            rows,
            [
                (
                    "The lead stopped and could not restart",
                    "The team waits",
                    &[RowAct::StartAgain][..]
                ),
                (
                    "builder stopped twice",
                    "On Missing PROD stop",
                    &[RowAct::Dismiss, RowAct::Open][..]
                ),
                (
                    "No news from reviewer for 10 min",
                    "On Fill check skip",
                    &[RowAct::Dismiss, RowAct::Open][..]
                ),
                (
                    "A step may not have reached builder",
                    "On Retention job",
                    &[RowAct::Dismiss, RowAct::Open][..]
                ),
                (
                    "Watching tools/board failed",
                    "gh: not logged in to github.com",
                    &[RowAct::Dismiss][..]
                ),
                (
                    "The team can learn from your Seal",
                    "Run the tests before you hand back.",
                    &[RowAct::SeeChange, RowAct::DropProposal, RowAct::Accept][..]
                ),
            ]
        );
        assert!(team.starts[0].failed && team.starts[0].when == "■ failed");
        assert_eq!(team.lead.unwrap().state.unwrap().0, "■ stopped");
        let states: Vec<String> = team.agents.iter().map(|a| a.state.clone().unwrap().0).collect();
        assert_eq!(states, ["■ may not have it", "■ no news for 10 min", "■ waits for you"]);
    }

    #[test]
    fn a_stopped_team_of_one_agent_has_no_lead_and_says_no_state() {
        let view = json!({
            "weave": "release-notes", "running": false,
            "team": {"does": "Drafts the notes", "you_decide": "within_limits",
                     "on": [{"every": "1d", "say": "Do the day's round."}]},
            "agents": [{"name": "writer", "state": "stopped", "panes": [],
                        "execution": {"title": "Codex"}, "output": {"expect": "release notes"}}],
            "items": {}, "staged": [], "cards": []
        });
        let team = Team::of(&view, &titles, 0, 0);
        assert_eq!(
            (team.title.as_str(), team.standing, team.lead.is_none()),
            ("release notes", Standing::Stopped, true)
        );
        assert_eq!(team.head(), "Drafts the notes · within limits");
        assert_eq!(team.agents[0].state, None);
        assert_eq!(team.starts[0].label, "Every day");
        assert_eq!(team.starts[0].when, "every day");
    }

    #[test]
    fn the_trial_round_says_each_agents_latest_trial_step_and_marks_the_one_that_failed() {
        let mut view = delivery();
        view["items"] = json!({
            "ask_01A": {"state": "working", "steps": [
                {"ask": "ask_01A", "agent": "builder", "pane": 5, "state": "reported", "why": "test",
                 "reply": "Holds the trading app."}]},
            "ask_01B": {"state": "working", "steps": [
                {"ask": "ask_01B", "agent": "builder", "pane": 6, "state": "reported", "why": "test",
                 "reply": "Read the repository. Nothing was changed."}]},
            "ask_01C": {"state": "working", "steps": [
                {"ask": "ask_01C", "agent": "reviewer", "pane": 7, "state": "unproven", "why": "test",
                 "reply": null}]},
            "ask_01D": {"state": "working", "steps": [
                {"ask": "ask_01D", "agent": "promoter", "pane": 8, "state": "reported", "why": null,
                 "reply": "Promoted."}]}
        });
        view["staged"] = json!([]);
        view["cards"] = json!([]);
        let rows = trial_rows(&view);
        let said: Vec<(&str, &str, &str)> =
            rows.iter().map(|r| (r.agent.as_str(), r.mark, r.said.as_str())).collect();
        assert_eq!(
            said,
            [
                ("builder", "✓", "Read the repository. Nothing was changed."),
                ("reviewer", "■", "may not have it"),
            ],
            "the latest trial step of each; a lead's step is no trial's"
        );
        let mut team = Team::of(&view, &titles, 0, 0);
        team.mark_trial(&rows);
        assert_eq!(team.agents[1].state.clone().unwrap().0, "■ in the trial round");
        assert_eq!(team.agents[0].state.clone().unwrap().0, "● 2 working");

        // A trial step stuck, or still waiting for the person's Send.
        view["cards"] =
            json!([{"id": "delivery/c-9", "kind": "stalled", "item": "ask_01B", "pane": 6}]);
        view["staged"] = json!([{"id": "delivery/st-3", "agent": "reviewer", "item": null,
                                 "text": "This is a test round.", "why": "test"}]);
        let rows = trial_rows(&view);
        let said: Vec<(&str, &str)> = rows.iter().map(|r| (r.mark, r.said.as_str())).collect();
        assert_eq!(said, [("■", "no news for 10 min"), ("○", "waits for you")]);
    }
}
