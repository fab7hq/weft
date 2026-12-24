//! A weave's folder, `.fab7/weaves/<name>/`: `team.md`, the team and the
//! person's need, and `agents/<agent>.md`, one file per agent, the lead
//! included. Each file is YAML frontmatter between `---` lines, then the
//! person's words. Reading one says what is wrong by file and line.

use std::time::Duration;

use jiff::tz::TimeZone;
use serde::{Deserialize, Deserializer};

pub mod rows;
pub mod state;

/// A weave's folder, read.
#[derive(Debug, Clone, PartialEq)]
pub struct Folder {
    pub team: Team,
    /// In the order given, the lead included.
    pub agents: Vec<Agent>,
}

impl Folder {
    /// The agent that hands out the steps; none in a team of one agent.
    pub fn lead(&self) -> Option<&Agent> {
        self.agents.iter().find(|a| a.is_lead())
    }

    /// The agent that changes the team from what went wrong; none in a team
    /// without one.
    pub fn coach(&self) -> Option<&Agent> {
        self.agents.iter().find(|a| a.role == Some(Role::Coach))
    }

    /// The agents the lead sends steps to: neither the lead nor the coach.
    pub fn takers(&self) -> impl Iterator<Item = &Agent> {
        self.agents.iter().filter(|a| a.role.is_none())
    }

    /// Whether every one of these agents, of a run's steps, is one of the
    /// team that changes nothing. A run of no steps proves nothing.
    pub fn changes_nothing(&self, agents: &[&str]) -> bool {
        let read_only =
            |n: &&str| self.agents.iter().any(|a| a.name == *n && a.execution.read_only);
        !agents.is_empty() && agents.iter().all(read_only)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Team {
    pub name: String,
    pub does: String,
    #[serde(default)]
    pub you_decide: YouDecide,
    /// The lead may open a work item itself; it may unless the person says no.
    #[serde(default = "yes")]
    pub starts_work: bool,
    #[serde(default)]
    pub on: Vec<Trigger>,
    /// What every agent takes that does not set its own.
    #[serde(default)]
    pub defaults: Defaults,
    #[serde(default)]
    pub limits: Limits,
    /// The steps of an item, in the order they are listed: each an agent's
    /// name, or the agent with what it waits for. None: the lead picks.
    #[serde(default)]
    pub steps: Vec<StepFile>,
    /// The run's Eval starts on its own once the lead says it is ready.
    #[serde(default)]
    pub auto_eval: bool,
    /// The coach changes the team on its own, after a Seal or once enough
    /// went wrong; off, its change waits for the person's Save.
    #[serde(default)]
    pub auto_coach: bool,
    /// The person's need, after the frontmatter.
    #[serde(skip)]
    pub body: String,
}

/// One of a team's steps as `team.md` writes it: an agent's name, or the
/// agent with `after`, `for_each` and `back`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum StepFile {
    Agent(String),
    Full(FullStep),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FullStep {
    pub agent: String,
    #[serde(default)]
    pub after: Option<Names>,
    #[serde(default)]
    pub for_each: Option<String>,
    #[serde(default)]
    pub back: Option<String>,
}

/// One name, or a list of them.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Names {
    One(String),
    Many(Vec<String>),
}

/// A step of an item: its agent, the steps it waits for, what it runs once
/// for each, and the earlier step its findings go back to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub agent: String,
    pub after: Vec<String>,
    pub for_each: Option<String>,
    pub back: Option<String>,
}

impl Team {
    /// Its steps with what they leave out filled in: a step with no `after`
    /// waits for the one listed before it.
    pub fn steps(&self) -> Vec<Step> {
        let mut out: Vec<Step> = Vec::new();
        for file in &self.steps {
            let before = out.last().map(|s| s.agent.clone());
            let step = match file {
                StepFile::Agent(agent) => Step {
                    agent: agent.clone(),
                    after: before.into_iter().collect(),
                    for_each: None,
                    back: None,
                },
                StepFile::Full(f) => Step {
                    agent: f.agent.clone(),
                    after: match &f.after {
                        None => before.into_iter().collect(),
                        Some(Names::One(n)) => vec![n.clone()],
                        Some(Names::Many(all)) => all.clone(),
                    },
                    for_each: f.for_each.clone(),
                    back: f.back.clone(),
                },
            };
            out.push(step);
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Defaults {
    pub harness: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub skills: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum YouDecide {
    /// Every step waits for the person's Send.
    EachStep,
    /// A step is sent unless the gate stops it: the team runs on its own.
    #[default]
    WithinLimits,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Agent panes working at once, the lead not counted.
    #[serde(default = "two")]
    pub agents_at_once: u32,
    /// Steps in one item before it stops for the person.
    #[serde(default = "four")]
    pub steps_per_item: u32,
    /// No hook for this long while working is a stall.
    #[serde(default = "ten_minutes", deserialize_with = "duration")]
    pub silent_after: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { agents_at_once: two(), steps_per_item: four(), silent_after: ten_minutes() }
    }
}

/// An agent, with what it takes from the team's defaults filled in.
#[derive(Debug, Clone, PartialEq)]
pub struct Agent {
    pub name: String,
    pub role: Option<Role>,
    pub does: String,
    pub input: Input,
    pub execution: Execution,
    pub output: Output,
    /// Its prompt, after the frontmatter; the playbook for the lead.
    pub body: String,
}

impl Agent {
    pub fn is_lead(&self) -> bool {
        self.role == Some(Role::Lead)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Lead,
    /// Learns from what went wrong and the Seals, and changes the team; the
    /// lead never sends it a step.
    Coach,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Input {
    pub skills: Vec<String>,
    /// Commands named to the agent in each step; never granted.
    pub tools: Vec<String>,
    /// MCP servers named to the agent in each step.
    pub mcp: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Execution {
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Left out, it is `direct`.
    pub route: Option<Route>,
    /// Where it works, relative to the home repo or absolute; its pane
    /// starts in the first.
    pub repos: Vec<String>,
    /// Every step to this agent waits for the person's Send.
    pub needs_me: bool,
    /// `changes: nothing`: it only reads, so its steps need no review.
    pub read_only: bool,
    /// `runs: native`: a subagent of the lead's harness, which the lead
    /// spawns; its harness is the lead's.
    pub native: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    /// The result in words: each step ends with it, and the lead judges the
    /// report against it.
    pub expect: String,
}

/// An agent's file as written: what it leaves out is the team's.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentFile {
    name: String,
    role: Option<Role>,
    does: String,
    #[serde(default)]
    input: InputFile,
    #[serde(default)]
    execution: ExecutionFile,
    output: Output,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct InputFile {
    skills: Option<Vec<String>>,
    #[serde(default)]
    tools: Vec<String>,
    #[serde(default)]
    mcp: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExecutionFile {
    harness: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    route: Option<Route>,
    repos: Option<Vec<String>>,
    needs_me: Option<bool>,
    changes: Option<Changes>,
    runs: Option<Runs>,
}

/// Where an agent runs: a pane of its own, or the lead's harness.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Runs {
    Pane,
    Native,
}

/// What an agent changes, when it says: only `nothing`.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Changes {
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Route {
    Direct,
    Goal,
    Plan,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Trigger {
    /// Types `say` into the lead each period.
    Every {
        #[serde(deserialize_with = "duration")]
        every: Duration,
        say: String,
    },
    /// Runs `watch` in the home repo each period and sends the lines that
    /// changed.
    Watch {
        #[serde(deserialize_with = "duration")]
        every: Duration,
        watch: String,
    },
    /// Types `say` into the lead at `at` ("HH:MM") in `zone` (the machine's
    /// when none), on `days` (`mon` … `sun`; every day when none).
    At {
        at: String,
        #[serde(default)]
        zone: Option<String>,
        #[serde(default)]
        days: Vec<String>,
        say: String,
    },
}

fn yes() -> bool {
    true
}

fn two() -> u32 {
    2
}

fn four() -> u32 {
    4
}

fn ten_minutes() -> Duration {
    Duration::from_secs(600)
}

/// A number and `m`, `h` or `d`; at least a minute.
fn duration<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
    let text = String::deserialize(d)?;
    parse_duration(&text).ok_or_else(|| {
        serde::de::Error::custom(format!(
            "'{text}' is not a duration: a number and m, h or d, at least 1m"
        ))
    })
}

fn parse_duration(text: &str) -> Option<Duration> {
    let (number, unit) = text.split_at(text.len().checked_sub(1)?);
    let minutes = match unit {
        "m" => 1,
        "h" => 60,
        "d" => 24 * 60,
        _ => return None,
    };
    let n: u64 = number.parse().ok().filter(|n| *n > 0)?;
    Some(Duration::from_secs(n * minutes * 60))
}

/// A duration as the folder writes one: in days, hours or minutes, the
/// largest that is whole.
pub fn duration_text(d: Duration) -> String {
    let minutes = d.as_secs() / 60;
    match minutes {
        m if m > 0 && m % (24 * 60) == 0 => format!("{}d", m / (24 * 60)),
        m if m > 0 && m % 60 == 0 => format!("{}h", m / 60),
        m => format!("{m}m"),
    }
}

/// A file's content hash, as a Save names the text it read: the SHA-256 of
/// its bytes, in hex.
pub fn hash(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// How many things a weave, as clients are shown it, puts in front of the
/// person: each step staged for their Send, and each card but a proposal,
/// which the team's page offers and nothing waits on. A test round puts
/// nothing there: what it finds is the pane's that makes the team.
pub fn needs_you(view: &serde_json::Value) -> usize {
    if view["trial"] == true {
        return 0;
    }
    // What the person read no longer counts.
    let unread = |v: &&serde_json::Value| v["read"] != true;
    let staged = view["staged"].as_array().into_iter().flatten().filter(unread).count();
    let cards = view["cards"].as_array().into_iter().flatten().filter(unread);
    // An agent app that asks the person is counted as its agent, by the tree.
    let elsewhere = |c: &&serde_json::Value| c["kind"] == "proposal" || c["kind"] == "asks_you";
    staged + cards.filter(|c| !elsewhere(c)).count()
}

/// What a diff changes in the folder of the team `name`, as its page shows
/// it: each file and its lines, each its sign (`+`, `-` or a space) and its
/// words; `⋯` between two parts of a file.
pub fn edits(diff: &str, name: &str) -> serde_json::Value {
    let mut files: Vec<(String, Vec<[String; 2]>)> = Vec::new();
    let folder = format!("/.fab7/weaves/{name}/");
    let mut in_file = false;
    for line in diff.lines() {
        if let Some(paths) = line.strip_prefix("diff --git ") {
            let path = paths.rsplit_once(&folder).map_or(paths, |(_, file)| file);
            files.push((path.to_string(), Vec::new()));
            in_file = false;
            continue;
        }
        let Some((_, lines)) = files.last_mut() else { continue };
        if line.starts_with("@@") {
            if in_file {
                lines.push([" ".into(), "⋯".into()]);
            }
            in_file = true;
        } else if in_file && line.starts_with(['+', '-', ' ']) {
            lines.push([line[..1].into(), line[1..].into()]);
        }
    }
    files.iter().map(|(file, lines)| serde_json::json!({"file": file, "lines": lines})).collect()
}

/// The frontmatter with each top-level key set to a plain value, or taken
/// out, on its own line, leaving every other line as written, comments
/// included. None when a key is dotted, a value is no plain value, or a key
/// holds more than its one line: the whole frontmatter is written again then.
fn edit_lines(front: &str, sets: &[(&str, Option<serde_json::Value>)]) -> Option<String> {
    let mut lines: Vec<String> = front.lines().map(str::to_string).collect();
    for (key, value) in sets {
        if key.contains('.') || value.as_ref().is_some_and(|v| v.is_object() || v.is_array()) {
            return None;
        }
        let at = lines
            .iter()
            .position(|l| l.strip_prefix(key).and_then(|r| r.strip_prefix(':')).is_some());
        let nested = |i: usize| lines.get(i + 1).is_some_and(|l| l.starts_with([' ', '\t', '-']));
        if at.is_some_and(nested) {
            return None;
        }
        let line = match value {
            Some(v) => {
                let v = yaml_serde::to_string(v).ok()?;
                Some(format!("{key}: {}", v.trim()))
            }
            None => None,
        };
        match (at, line) {
            (Some(i), Some(new)) => {
                let comment = lines[i].find(" #").map(|c| lines[i][c..].to_string());
                let value_end =
                    comment.as_ref().map_or(lines[i].len(), |c| lines[i].len() - c.len());
                let pad = lines[i][..value_end].len() - lines[i][..value_end].trim_end().len();
                lines[i] = format!("{new}{}{}", " ".repeat(pad), comment.unwrap_or_default());
            }
            (Some(i), None) => {
                lines.remove(i);
            }
            (None, Some(new)) => lines.push(new),
            (None, None) => {}
        }
    }
    Some(lines.iter().map(|l| format!("{l}\n")).collect())
}

/// One of a weave's files with its frontmatter changed: each `(key, value)`
/// set, a dotted key reaching into a mapping (`limits.agents_at_once`), or
/// taken out with no value; and its body replaced when one is given. What
/// it does not name stays as it was. None when the file has no frontmatter
/// that reads.
pub fn edit(
    text: &str,
    sets: &[(&str, Option<serde_json::Value>)],
    body: Option<&str>,
) -> Option<String> {
    use yaml_serde::{Mapping, Value};
    let (front, kept) = split(text)?;
    if body.is_none()
        && let Some(front) = edit_lines(front, sets)
    {
        return Some(format!("---\n{front}---\n{kept}"));
    }
    let mut map: Value = match front.trim().is_empty() {
        true => Value::Mapping(Mapping::new()),
        false => yaml_serde::from_str(front).ok()?,
    };
    for (key, value) in sets {
        let keys: Vec<&str> = key.split('.').collect();
        let (last, path) = keys.split_last()?;
        let mut at = &mut map;
        for k in path {
            let Value::Mapping(m) = at else { return None };
            let k = Value::String(k.to_string());
            if !m.get(&k).is_some_and(Value::is_mapping) {
                m.insert(k.clone(), Value::Mapping(Mapping::new()));
            }
            at = m.get_mut(&k)?;
        }
        let Value::Mapping(m) = at else { return None };
        let k = Value::String(last.to_string());
        match value {
            Some(v) => {
                m.insert(k, yaml_serde::to_value(v).ok()?);
            }
            None => {
                m.shift_remove(&k);
            }
        }
    }
    // A mapping emptied by what was taken out goes too.
    if let Value::Mapping(m) = &mut map {
        m.retain(|_, v| !v.as_mapping().is_some_and(Mapping::is_empty));
    }
    let front = yaml_serde::to_string(&map).ok()?;
    let body = match body {
        Some(b) => format!("\n{}\n", b.trim()),
        None => kept.to_string(),
    };
    Some(format!("---\n{front}---\n{body}"))
}

/// Whether a weave's or an agent's name is one: lowercase letters, digits
/// and `-`.
pub fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Where a lead's step goes: in front of the person, and why; back to the
/// lead, which decides what next; or sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// The person's own say: `starts_work`, `needs_me` or `each_step`.
    Staged(state::Waits),
    /// Past a limit, `steps_per_item`: refused to the lead.
    Refused(&'static str),
    /// `limits.agents_at_once` panes are working: it starts when one ends.
    Queued,
    Sent,
}

/// The person's limits on a lead's step to `agent`, checked in order.
/// `item_steps` is how many steps the item has, none for a new item;
/// `working`, how many of the weave's agent panes are working.
pub fn gate(team: &Team, agent: &Agent, item_steps: Option<usize>, working: usize) -> Gate {
    if item_steps.is_none() && !team.starts_work {
        Gate::Staged(state::Waits::StartsWork)
    } else if agent.role == Some(Role::Coach) {
        Gate::Refused("coach")
    } else if agent.execution.needs_me {
        Gate::Staged(state::Waits::NeedsMe)
    } else if item_steps.is_some_and(|n| n >= team.limits.steps_per_item as usize) {
        Gate::Refused("steps_per_item")
    } else if team.you_decide == YouDecide::EachStep {
        Gate::Staged(state::Waits::EachStep)
    } else if working >= team.limits.agents_at_once as usize {
        Gate::Queued
    } else {
        Gate::Sent
    }
}

/// Whether a step to `agent` may go now, by the team's `steps`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wait {
    Go,
    /// These steps are at work on the item: Weft holds it until they report.
    Held(Vec<String>),
    /// These steps were never asked on the item: refused to the lead.
    Never(Vec<String>),
}

/// Whether a step to `agent` may go on an item whose steps so far are
/// `done`, each `(agent, reported)`. Every copy of a step it comes after must
/// have reported. A step the team does not list, or a team with no steps,
/// goes.
pub fn waits(team: &Team, agent: &str, done: &[(&str, bool)]) -> Wait {
    let steps = team.steps();
    let Some(step) = steps.iter().find(|s| s.agent == agent) else { return Wait::Go };
    let (mut held, mut never) = (Vec::new(), Vec::new());
    for after in &step.after {
        let mine: Vec<bool> =
            done.iter().filter(|(a, _)| *a == after.as_str()).map(|(_, r)| *r).collect();
        if mine.is_empty() {
            never.push(after.clone());
        } else if mine.iter().any(|r| !r) {
            held.push(after.clone());
        }
    }
    match (never.is_empty(), held.is_empty()) {
        (false, _) => Wait::Never(never),
        (true, false) => Wait::Held(held),
        (true, true) => Wait::Go,
    }
}

impl Trigger {
    /// Its next time after `now` (milliseconds), `here` being the machine's
    /// zone; none when its time, zone or days do not read.
    pub fn next(&self, now: i64, here: &TimeZone) -> Option<i64> {
        match self {
            Trigger::Every { every, .. } | Trigger::Watch { every, .. } => {
                Some(now + every.as_millis() as i64)
            }
            Trigger::At { at, zone, days, .. } => {
                let zone = match zone {
                    Some(zone) => TimeZone::get(zone).ok()?,
                    None => here.clone(),
                };
                next_at(at, &zone, days, now)
            }
        }
    }

    /// What it types into the lead, when it types words.
    pub fn say(&self) -> Option<&str> {
        match self {
            Trigger::Every { say, .. } | Trigger::At { say, .. } => Some(say),
            Trigger::Watch { .. } => None,
        }
    }
}

const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// The first `at` ("HH:MM") after `now` in `tz` on one of `days`.
fn next_at(at: &str, tz: &TimeZone, days: &[String], now: i64) -> Option<i64> {
    let (h, m) = at.split_once(':').filter(|(_, m)| m.len() == 2)?;
    let h = h.parse::<i8>().ok().filter(|h| (0..24).contains(h))?;
    let m = m.parse::<i8>().ok().filter(|m| (0..60).contains(m))?;
    let on: Vec<i8> = days
        .iter()
        .map(|d| DAYS.iter().position(|n| n == d).map(|i| i as i8 + 1))
        .collect::<Option<_>>()?;
    let now = jiff::Timestamp::from_millisecond(now).ok()?;
    let mut day = now.to_zoned_datetime(tz.clone()).date();
    for _ in 0..8 {
        let when = day.at(h, m, 0, 0).to_zoned_datetime(tz.clone()).ok()?.timestamp();
        if when > now && (on.is_empty() || on.contains(&day.weekday().to_monday_one_offset())) {
            return Some(when.as_millisecond());
        }
        day = day.tomorrow().ok()?;
    }
    None
}

/// When a wake is due: at the next "HH:MM" in `here`, the machine's zone,
/// the next "HH:MMZ" in UTC, or a duration (`30m`, `2h`, `1d`) from `now`.
pub fn wake_time(text: &str, now: i64, here: &TimeZone) -> Option<i64> {
    match parse_duration(text) {
        Some(d) => Some(now + d.as_millis() as i64),
        None => {
            let (clock, tz) = clock_of(text, here);
            next_at(clock, &tz, &[], now)
        }
    }
}

/// A wake's time, said in the machine's zone and in UTC:
/// "2026-12-11 15:00 -05 (20:00Z)".
pub fn wake_said(at: i64, here: &TimeZone) -> String {
    let Ok(t) = jiff::Timestamp::from_millisecond(at) else { return at.to_string() };
    let local = t.to_zoned_datetime(here.clone());
    let offset = local.offset().seconds();
    let (sign, offset) = (if offset < 0 { '-' } else { '+' }, offset.abs());
    let (h, m) = (offset / 3600, offset % 3600 / 60);
    let zone = if m == 0 { format!("{sign}{h:02}") } else { format!("{sign}{h:02}:{m:02}") };
    format!(
        "{} {zone} ({}Z)",
        local.strftime("%Y-%m-%d %H:%M"),
        t.to_zoned_datetime(TimeZone::UTC).strftime("%H:%M")
    )
}

/// Whether a wake due `at` is at the clock time `text` names, "HH:MM" in
/// `here` or "HH:MMZ" in UTC.
pub fn wake_at(at: i64, text: &str, here: &TimeZone) -> bool {
    let (clock, tz) = clock_of(text, here);
    let Ok(t) = jiff::Timestamp::from_millisecond(at) else { return false };
    t.to_zoned_datetime(tz).strftime("%H:%M").to_string() == clock
}

/// A clock time and the zone it is read in: UTC when it ends in `Z`.
fn clock_of<'a>(text: &'a str, here: &TimeZone) -> (&'a str, TimeZone) {
    match text.strip_suffix('Z') {
        Some(clock) => (clock, TimeZone::UTC),
        None => (text, here.clone()),
    }
}

/// Which triggers are due at `now` (milliseconds), each once, with each
/// one's next time moved a period on. A trigger with no next time yet gets
/// one a period from now and is not due: starting is no trigger, and a time
/// kept from before a restart is honoured as it is.
pub fn due(
    triggers: &[Trigger],
    next: &mut Vec<Option<i64>>,
    now: i64,
    here: &TimeZone,
) -> Vec<usize> {
    next.resize(triggers.len(), None);
    let mut fired = Vec::new();
    for (i, t) in triggers.iter().enumerate() {
        match next[i] {
            Some(at) if now >= at => {
                fired.push(i);
                next[i] = t.next(now, here);
            }
            Some(_) => {}
            None => next[i] = t.next(now, here),
        }
    }
    fired
}

/// What each of the `new` triggers keeps of the `old` ones' schedule when a
/// team is changed: the next time of the trigger with the same times (its
/// words may differ), and a watch's last output and failing while it runs
/// the same command. A new trigger, or one whose times changed, starts its
/// period again.
pub fn carry_schedule(
    old: &[Trigger],
    new: &[Trigger],
    (next, last, failing): (&[Option<i64>], &[Option<String>], &[bool]),
) -> (Vec<Option<i64>>, Vec<Option<String>>, Vec<bool>) {
    let times = |t: &Trigger| match t {
        Trigger::Every { every, .. } => format!("every {every:?}"),
        Trigger::Watch { every, watch } => format!("watch {every:?} {watch}"),
        Trigger::At { at, zone, days, .. } => format!("at {at} {zone:?} {days:?}"),
    };
    let watch = |t: &Trigger| match t {
        Trigger::Watch { watch, .. } => Some(watch.clone()),
        _ => None,
    };
    let mut used = vec![false; old.len()];
    let mut out = (Vec::new(), Vec::new(), Vec::new());
    for t in new {
        // The same trigger first, then one with the same times.
        let found = (0..old.len())
            .find(|&i| !used[i] && &old[i] == t)
            .or_else(|| (0..old.len()).find(|&i| !used[i] && times(&old[i]) == times(t)));
        let Some(i) = found else {
            out.0.push(None);
            out.1.push(None);
            out.2.push(false);
            continue;
        };
        used[i] = true;
        let same_watch = watch(t).is_some() && watch(t) == watch(&old[i]);
        out.0.push(next.get(i).copied().flatten());
        out.1.push(last.get(i).cloned().flatten().filter(|_| same_watch));
        out.2.push(failing.get(i).copied().unwrap_or(false) && same_watch);
    }
    out
}

/// What changed between a watch's last output and this one, a line each:
/// `+ ` for a line that came, `- ` for one that went. Nothing when the same.
pub fn changed_lines(last: &str, now: &str) -> Vec<String> {
    let (was, is): (Vec<&str>, Vec<&str>) = (last.lines().collect(), now.lines().collect());
    let came = is.iter().filter(|l| !was.contains(l)).map(|l| format!("+ {l}"));
    let went = was.iter().filter(|l| !is.contains(l)).map(|l| format!("- {l}"));
    came.chain(went).collect()
}

/// What is wrong with a file of the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Relative to the weave's folder: `team.md`, `agents/builder.md`.
    pub file: String,
    /// The line it is on, from 1, when there is one.
    pub line: Option<usize>,
    /// Which check found it: `reads` for the folder itself.
    pub check: &'static str,
    pub message: String,
    /// What to do about it, in one line.
    pub fix: String,
}

impl Problem {
    pub fn new(
        check: &'static str,
        file: &str,
        line: Option<usize>,
        message: String,
        fix: String,
    ) -> Self {
        Problem { file: file.into(), line, check, message, fix }
    }
}

/// Read a weave's folder from its files' text. `name` is the folder's name;
/// `agents` are `(file name, text)` pairs from `agents/`; `harnesses` are
/// the installed harness ids. Every problem found is returned, not the first.
pub fn read(
    name: &str,
    team_md: &str,
    agents: &[(&str, &str)],
    harnesses: &[&str],
) -> Result<Folder, Vec<Problem>> {
    let mut problems = Vec::new();
    let mut steps_line = 1;
    let team = parse::<Team>("team.md", team_md, &mut problems).map(|(mut team, body, front)| {
        team.body = body;
        steps_line = key_line(&front, "steps");
        if team.name != name {
            problems.push(problem(
                "team.md",
                Some(key_line(&front, "name")),
                format!("name '{}' is not the folder's name '{name}'", team.name),
                format!("write name: {name}"),
            ));
        }
        if let Some(h) = team.defaults.harness.as_deref()
            && !harnesses.contains(&h)
        {
            let line = Some(nested_line(&front, "harness"));
            problems.push(unknown_harness("team.md", line, h, harnesses));
        }
        for t in &team.on {
            if let Trigger::At { at, zone, days, .. } = t
                && t.next(0, &TimeZone::UTC).is_none()
            {
                problems.push(problem(
                    "team.md",
                    Some(nested_line(&front, "at")),
                    format!("at '{at}' in {} on {days:?} does not read", zone.as_deref().unwrap_or("the machine's zone")),
                    "write at: \"HH:MM\", zone: a time zone such as Europe/Paris, days: [mon, tue, wed, thu, fri, sat, sun]".into(),
                ));
            }
        }
        team
    });
    let defaults = team.as_ref().map(|t| t.defaults.clone()).unwrap_or_default();
    let mut read_agents: Vec<Agent> = Vec::new();
    for (file_name, text) in agents {
        let file = format!("agents/{file_name}");
        let Some((agent, body, front)) = parse::<AgentFile>(&file, text, &mut problems) else {
            continue;
        };
        let at = |key| Some(key_line(&front, key));
        if read_agents.iter().any(|a| a.name == agent.name) {
            problems.push(problem(
                &file,
                at("name"),
                format!("name '{}' is another agent's too: each agent has its own", agent.name),
                "give this agent a name of its own, and its file that name".into(),
            ));
        } else if file_name.strip_suffix(".md") != Some(agent.name.as_str()) {
            problems.push(problem(
                &file,
                at("name"),
                format!("name '{}' is not the file's name '{file_name}'", agent.name),
                format!("write name: {}", file_name.trim_end_matches(".md")),
            ));
        }
        let e = &agent.execution;
        let native = e.runs == Some(Runs::Native);
        problems.extend(native_problems(&agent, &file, &front));
        match (&e.harness, &defaults.harness) {
            _ if native => {}
            (Some(h), _) if !harnesses.contains(&h.as_str()) => {
                let line = Some(nested_line(&front, "harness"));
                problems.push(unknown_harness(&file, line, h, harnesses));
            }
            // With no team read, whether it names a harness is unknown.
            (None, None) if team.is_some() => problems.push(Problem::new(
                "harness",
                &file,
                at("name"),
                format!("agent {} has no harness, and the team names none", agent.name),
                "write execution: harness: in this file, or defaults: harness: in team.md".into(),
            )),
            _ => {}
        }
        if agent.role == Some(Role::Lead) {
            let taken = [("route", e.route.is_some()), ("repos", e.repos.is_some())];
            let taken = taken.into_iter().chain([("needs_me", e.needs_me.is_some())]);
            for (key, _) in taken.filter(|(_, set)| *set) {
                problems.push(Problem::new(
                    "lead",
                    &file,
                    Some(nested_line(&front, key)),
                    format!("the lead takes no steps, so it has no {key}"),
                    format!(
                        "remove {key} from the lead, or give it to the agent that does the work"
                    ),
                ));
            }
        }
        read_agents.push(resolved(agent, body, &defaults));
    }
    problems.extend(lead_problems(agents, &read_agents));
    let lead_harness =
        read_agents.iter().find(|a| a.is_lead()).map(|l| l.execution.harness.clone());
    for a in read_agents.iter_mut().filter(|a| a.execution.native) {
        match &lead_harness {
            Some(harness) => a.execution.harness = harness.clone(),
            None => problems.push(Problem::new(
                "native",
                &format!("agents/{}.md", a.name),
                None,
                format!("{} runs native, and the team has no lead to spawn it", a.name),
                "remove runs: native, or add a lead".into(),
            )),
        }
    }
    if let Some(team) = &team {
        let files: Vec<&str> = agents.iter().filter_map(|(f, _)| f.strip_suffix(".md")).collect();
        problems.extend(steps_problems(team, (&files, &read_agents), steps_line));
    }
    match team {
        Some(team) if problems.is_empty() => Ok(Folder { team, agents: read_agents }),
        _ => Err(problems),
    }
}

/// What a native agent may not name: a harness (it runs on the lead's), a
/// route (a goal or a plan needs a session of its own); and the lead and the
/// coach run in panes of their own.
fn native_problems(agent: &AgentFile, file: &str, front: &str) -> Vec<Problem> {
    let e = &agent.execution;
    if e.runs != Some(Runs::Native) {
        return Vec::new();
    }
    let at = Some(nested_line(front, "runs"));
    let problem =
        |line, message: String, fix: &str| Problem::new("native", file, line, message, fix.into());
    let name = &agent.name;
    let mut out = Vec::new();
    if agent.role.is_some() {
        let message =
            format!("{name} runs native, and a lead or a coach runs in a pane of its own");
        return vec![problem(at, message, "remove runs: native")];
    }
    if e.harness.is_some() {
        let message = format!("{name} runs native, on the lead's harness, so it names no harness");
        let fix = "remove harness, or remove runs: native to give it a pane of its own";
        out.push(problem(Some(nested_line(front, "harness")), message, fix));
    }
    if e.route.is_some() {
        let message = format!("{name} runs native, and a route needs a session of its own");
        out.push(problem(Some(nested_line(front, "route")), message, "remove route"));
    }
    out
}

/// An agent's file with what it leaves out taken from the team.
fn resolved(a: AgentFile, body: String, defaults: &Defaults) -> Agent {
    let e = a.execution;
    let or = |own: Option<String>, team: &Option<String>| own.or_else(|| team.clone());
    Agent {
        name: a.name,
        role: a.role,
        does: a.does,
        input: Input {
            skills: a.input.skills.or_else(|| defaults.skills.clone()).unwrap_or_default(),
            tools: a.input.tools,
            mcp: a.input.mcp,
        },
        execution: Execution {
            harness: or(e.harness, &defaults.harness).unwrap_or_default(),
            model: or(e.model, &defaults.model),
            effort: or(e.effort, &defaults.effort),
            route: e.route,
            repos: e.repos.unwrap_or_else(|| vec![".".into()]),
            needs_me: e.needs_me.unwrap_or(false),
            read_only: e.changes == Some(Changes::Nothing),
            native: e.runs == Some(Runs::Native),
        },
        output: a.output,
        body,
    }
}

/// A team of two agents or more has exactly one lead; a team of one has
/// none; a team has an agent.
/// What is wrong with a team's `steps`: each names an agent of the team that
/// takes steps (one of its files, not the lead), once; its `after` and
/// `back` name steps listed before it, so steps never wait in a circle; a
/// `for_each` names something. A file that does not read is its own
/// problem, not the steps'.
fn steps_problems(team: &Team, (files, agents): (&[&str], &[Agent]), line: usize) -> Vec<Problem> {
    let takes = |f: &&str| agents.iter().find(|a| a.name == *f).is_none_or(|a| a.role.is_none());
    let takers: Vec<&str> = files.iter().copied().filter(takes).collect();
    let problem =
        |message: String, fix: String| Problem::new("steps", "team.md", Some(line), message, fix);
    let mut out = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    let steps = team.steps();
    for step in &steps {
        let name = step.agent.as_str();
        if !takers.contains(&name) {
            let message =
                format!("steps names '{name}', which is no agent of this team that takes steps");
            out.push(problem(message, format!("write one of: {}", takers.join(", "))));
        } else if seen.contains(&name) {
            let message = format!("steps names '{name}' twice");
            out.push(problem(message, "name each agent once in steps".into()));
        }
        let earlier = |n: &str| seen.contains(&n);
        for after in step.after.iter().filter(|a| !earlier(a)) {
            out.push(problem(
                format!("{name} comes after '{after}', which is no step listed before it"),
                format!("in after, name steps listed before {name}"),
            ));
        }
        if let Some(back) = step.back.as_deref().filter(|b| !earlier(b)) {
            out.push(problem(
                format!(
                    "{name} sends its findings back to '{back}', which is no step listed before it"
                ),
                format!("in back, name a step listed before {name}"),
            ));
        }
        if step.for_each.as_deref().is_some_and(|f| f.trim().is_empty()) {
            out.push(problem(
                format!("{name} runs for each of nothing"),
                "write what it runs once for, as for_each: rival".into(),
            ));
        }
        seen.push(name);
    }
    out
}

fn lead_problems(files: &[(&str, &str)], agents: &[Agent]) -> Vec<Problem> {
    let file_of = |a: &Agent| format!("agents/{}.md", a.name);
    let role_line = |a: &Agent| {
        let text = files.iter().find(|(f, _)| f.strip_suffix(".md") == Some(&a.name));
        text.and_then(|(_, t)| split(t)).map(|(front, _)| key_line(front, "role"))
    };
    let leads: Vec<&Agent> = agents.iter().filter(|a| a.is_lead()).collect();
    let coaches: Vec<&Agent> = agents.iter().filter(|a| a.role == Some(Role::Coach)).collect();
    let mut out: Vec<Problem> = match coaches.as_slice() {
        [one, ..] if leads.is_empty() => vec![Problem::new(
            "coach",
            &file_of(one),
            role_line(one),
            "a coach changes a team its lead runs, and this team has no lead".into(),
            "remove role: coach, or add a lead and the agents it hands steps to".into(),
        )],
        [_, others @ ..] => others
            .iter()
            .map(|a| {
                Problem::new(
                    "coach",
                    &file_of(a),
                    role_line(a),
                    format!("{} is a second coach: a team has one", a.name),
                    "remove role: coach from all agents but one".into(),
                )
            })
            .collect(),
        [] => Vec::new(),
    };
    let workers = agents.len() - coaches.len();
    out.extend(match (workers, leads.as_slice()) {
        (0, _) if files.is_empty() => vec![problem(
            "agents/",
            None,
            "the team has no agent".into(),
            "add agents/<agent>.md, one file per agent".into(),
        )],
        (1, [one]) => vec![Problem::new(
            "lead",
            &file_of(one),
            role_line(one),
            "a team of one agent has no lead: its agent takes each trigger itself".into(),
            "remove role: lead, or add the agents it would lead".into(),
        )],
        (n, []) if n >= 2 => vec![Problem::new(
            "lead",
            "agents/",
            None,
            format!("{n} agents and no lead: one of them hands out the steps"),
            "write role: lead in the file of the agent that hands out the steps".into(),
        )],
        (n, [_, others @ ..]) if n >= 2 => others
            .iter()
            .map(|a| {
                Problem::new(
                    "lead",
                    &file_of(a),
                    role_line(a),
                    format!("{} is a second lead: a team has one", a.name),
                    "remove role: lead from all agents but one".into(),
                )
            })
            .collect(),
        _ => Vec::new(),
    });
    out
}

fn problem(file: &str, line: Option<usize>, message: String, fix: String) -> Problem {
    Problem::new("reads", file, line, message, fix)
}

fn unknown_harness(file: &str, line: Option<usize>, id: &str, known: &[&str]) -> Problem {
    let message = format!("harness '{id}' is not an installed harness");
    problem(file, line, message, format!("write one of: {}", known.join(", ")))
}

/// The frontmatter as `T`, the body, and the frontmatter's text; a problem
/// when it does not read.
fn parse<T: for<'de> Deserialize<'de>>(
    file: &str,
    text: &str,
    problems: &mut Vec<Problem>,
) -> Option<(T, String, String)> {
    let Some((front, body)) = split(text) else {
        let message = "no frontmatter: the file starts with a --- line, then YAML, then ---";
        let fix = "start the file with a --- line, its YAML, then ---".into();
        problems.push(problem(file, Some(1), message.into(), fix));
        return None;
    };
    match yaml_serde::from_str::<T>(front) {
        Ok(value) => Some((value, body.to_string(), front.to_string())),
        Err(e) => {
            // The frontmatter starts on the file's second line. An error of
            // ours is placed at the mapping's start, so its value says where.
            let message = e.to_string();
            let line = value_line(front, &message)
                .or_else(|| e.location().map(|l| l.line() + 1))
                .unwrap_or(1);
            let fix = "correct this line as the weave folder's spec says".into();
            problems.push(problem(file, Some(line), message, fix));
            None
        }
    }
}

/// The YAML between the opening and closing `---` lines, and what follows.
fn split(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix("---\n")?;
    if let Some(body) = rest.strip_prefix("---\n") {
        return Some(("", body));
    }
    let end = rest
        .find("\n---\n")
        .map(|i| (i + 1, i + 5))
        .or_else(|| rest.strip_suffix("\n---").map(|front| (front.len() + 1, rest.len())))?;
    Some((&rest[..end.0], &rest[end.1..]))
}

/// The file's line of the value an error of ours quotes first, as `'30s'`.
fn value_line(front: &str, message: &str) -> Option<usize> {
    let quoted = message.split('\'').nth(1).filter(|q| !q.is_empty())?;
    let ends_with_it =
        |l: &str| l.trim_end().strip_suffix(quoted).is_some_and(|r| r.ends_with(": "));
    front.lines().position(ends_with_it).map(|i| i + 2)
}

/// The file's line of a key nested anywhere in the frontmatter, its first;
/// its opening line when the key is not there.
fn nested_line(front: &str, key: &str) -> usize {
    let found = front
        .lines()
        .map(|l| l.trim_start().trim_start_matches("- "))
        .position(|l| l.strip_prefix(key).is_some_and(|rest| rest.starts_with(':')));
    found.map_or(1, |i| i + 2)
}

/// The file's line of a top-level key in the frontmatter; its opening line
/// when the key is not there.
fn key_line(front: &str, key: &str) -> usize {
    let found =
        front.lines().position(|l| l.strip_prefix(key).is_some_and(|rest| rest.starts_with(':')));
    found.map_or(1, |i| i + 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HARNESSES: [&str; 4] = ["claude-code", "codex", "grok", "agy"];

    macro_rules! fixture {
        ($path:literal) => {
            include_str!(concat!("../tests/fixtures/weaves/", $path))
        };
    }

    fn software_delivery() -> (&'static str, Vec<(&'static str, &'static str)>) {
        let agents = vec![
            ("builder.md", fixture!("software-delivery/agents/builder.md")),
            ("coach.md", fixture!("software-delivery/agents/coach.md")),
            ("lead.md", fixture!("software-delivery/agents/lead.md")),
            ("reviewer.md", fixture!("software-delivery/agents/reviewer.md")),
        ];
        (fixture!("software-delivery/team.md"), agents)
    }

    fn only(problems: Vec<Problem>) -> Problem {
        assert_eq!(problems.len(), 1, "{problems:?}");
        problems.into_iter().next().unwrap()
    }

    const ONE: &str = "---\nname: w\ndoes: d\n---\n";

    fn agent(front: &str) -> String {
        format!("---\nname: a\ndoes: d\n{front}output:\n  expect: e\n---\n")
    }

    #[test]
    fn the_software_delivery_template_reads() {
        let (team_md, agents) = software_delivery();
        let folder = read("software-delivery", team_md, &agents, &HARNESSES).unwrap();
        let t = &folder.team;
        assert_eq!((t.you_decide, t.starts_work), (YouDecide::WithinLimits, true), "on its own");
        assert_eq!(t.limits, Limits { steps_per_item: 6, ..Limits::default() }, "room to merge");
        let board = Trigger::Watch { every: Duration::from_secs(600), watch: "tools/board".into() };
        assert_eq!(t.on, [board]);
        assert!(t.body.starts_with("\nKeep delivery moving"), "{:?}", t.body);
        let names: Vec<&str> = folder.agents.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["builder", "coach", "lead", "reviewer"]);
        assert_eq!(folder.coach().map(|c| c.name.as_str()), Some("coach"));
        let lead = folder.lead().unwrap();
        assert_eq!(lead.name, "lead");
        assert!(lead.body.contains("# What counts as a work item"), "{}", lead.body);
        let builder = &folder.agents[0];
        assert_eq!(builder.execution.harness, "claude-code", "the team's");
        assert_eq!(
            (builder.execution.route, builder.execution.repos.as_slice()),
            (Some(Route::Goal), &[".".to_string()][..])
        );
        assert!(builder.output.expect.starts_with("The branch"), "merged only once reviewed");
        assert!(lead.body.contains("then the builder merged the branch"), "{}", lead.body);
        assert!(builder.body.contains("git worktree of your own"), "builders side by side");
        let reviewer = &folder.agents[3];
        assert_eq!(reviewer.execution.harness, "codex", "its own");
        assert!(reviewer.execution.read_only && !builder.execution.read_only, "the reviewer reads");
        assert!(
            !folder.changes_nothing(&["builder", "reviewer"])
                && folder.changes_nothing(&["reviewer"])
        );
    }

    /// The templates for work beyond software: each on one harness, the
    /// team's, with a lead and its agents in order, the checker last.
    #[test]
    fn the_business_templates_read() {
        macro_rules! template {
            ($t:literal, [$($a:literal),*]) => {
                read(
                    $t,
                    include_str!(concat!("../tests/fixtures/weaves/", $t, "/team.md")),
                    &[$((
                        $a,
                        include_str!(concat!("../tests/fixtures/weaves/", $t, "/agents/", $a)),
                    )),*],
                    &HARNESSES,
                )
                .unwrap()
            };
        }
        let market = template!(
            "market-research",
            ["analyst.md", "checker.md", "coach.md", "lead.md", "scout.md"]
        );
        let content =
            template!("content-writing", ["coach.md", "editor.md", "lead.md", "writer.md"]);
        let sales = template!(
            "sales-prospecting",
            ["checker.md", "coach.md", "lead.md", "researcher.md", "writer.md"]
        );
        for (folder, order, reads) in [
            (&market, &["scout", "analyst", "checker"][..], "checker"),
            (&content, &["writer", "editor"][..], "editor"),
            (&sales, &["researcher", "writer", "checker"][..], "checker"),
        ] {
            assert!(folder.coach().is_some(), "{}: a coach", folder.team.name);
            let read_only: Vec<&str> = folder
                .agents
                .iter()
                .filter(|a| a.execution.read_only)
                .map(|a| a.name.as_str())
                .collect();
            assert_eq!(read_only, [reads], "{}: changes nothing", folder.team.name);
            let t = &folder.team;
            assert_eq!(t.defaults.harness.as_deref(), Some("claude-code"), "{}", t.name);
            assert!(folder.agents.iter().all(|a| a.execution.harness == "claude-code"));
            assert_eq!(folder.lead().unwrap().name, "lead");
            let steps: Vec<String> = t.steps().into_iter().map(|s| s.agent).collect();
            assert_eq!(steps, order, "{}", t.name);
            let lead = &folder.lead().unwrap().body;
            for heading in ["# Priorities", "# At a limit", "# When reports disagree"] {
                assert!(lead.contains(heading), "{}: {heading}", t.name);
            }
        }
        // Started three ways: by the person, each day, and by what changes.
        assert!(market.team.on.is_empty());
        assert_eq!(market.team.steps()[1].for_each.as_deref(), Some("rival"));
        let day = Trigger::Every {
            every: Duration::from_secs(86_400),
            say: "Write the next post due on content/calendar.md.".into(),
        };
        assert_eq!(content.team.on, [day]);
        let leads =
            Trigger::Watch { every: Duration::from_secs(1800), watch: "cat leads.csv".into() };
        assert_eq!(sales.team.on, [leads]);
    }

    #[test]
    fn an_agent_takes_the_teams_defaults_it_does_not_set() {
        let team_md = "---\nname: w\ndoes: d\ndefaults:\n  harness: codex\n  model: m1\n  \
                       effort: high\n  skills: [deploy]\n---\n";
        let own = agent(
            "input:\n  skills: []\n  tools: [gh]\n  mcp: [linear]\nexecution:\n  \
                         harness: claude-code\n  model: m2\n",
        );
        let a = &read("w", team_md, &[("a.md", &own)], &HARNESSES).unwrap().agents[0];
        assert_eq!(
            (a.execution.harness.as_str(), a.execution.model.as_deref()),
            ("claude-code", Some("m2"))
        );
        assert_eq!(a.execution.effort.as_deref(), Some("high"));
        assert!(a.input.skills.is_empty(), "its own, even empty");
        assert_eq!(
            (a.input.tools.as_slice(), a.input.mcp.as_slice()),
            (&["gh".to_string()][..], &["linear".to_string()][..])
        );
        let bare = agent("");
        let a = &read("w", team_md, &[("a.md", &bare)], &HARNESSES).unwrap().agents[0];
        assert_eq!(
            (a.execution.harness.as_str(), a.input.skills.as_slice()),
            ("codex", &["deploy".to_string()][..])
        );
        assert!(!a.execution.needs_me);
    }

    #[test]
    fn an_agent_with_no_harness_of_its_own_or_the_teams_is_refused() {
        let p = only(read("w", ONE, &[("a.md", &agent(""))], &HARNESSES).unwrap_err());
        assert_eq!((p.check, p.file.as_str(), p.line), ("harness", "agents/a.md", Some(2)));
        assert!(p.fix.contains("defaults: harness:"), "{}", p.fix);
    }

    #[test]
    fn two_agents_take_exactly_one_lead_and_one_agent_none() {
        let worker = |name: &str, extra: &str| {
            format!(
                "---\nname: {name}\n{extra}does: d\nexecution:\n  harness: codex\noutput:\n  expect: e\n---\n"
            )
        };
        let (a, b, lead) = (worker("a", ""), worker("b", ""), worker("b", "role: lead\n"));
        let p = only(read("w", ONE, &[("a.md", &a), ("b.md", &b)], &HARNESSES).unwrap_err());
        assert_eq!((p.check, p.file.as_str()), ("lead", "agents/"));
        let folder = read("w", ONE, &[("a.md", &a), ("b.md", &lead)], &HARNESSES).unwrap();
        assert_eq!(folder.lead().unwrap().name, "b");
        let second = worker("a", "role: lead\n");
        let p =
            only(read("w", ONE, &[("a.md", &second), ("b.md", &lead)], &HARNESSES).unwrap_err());
        assert_eq!((p.check, p.file.as_str(), p.line), ("lead", "agents/b.md", Some(3)));
        let p = only(read("w", ONE, &[("b.md", &lead)], &HARNESSES).unwrap_err());
        assert_eq!((p.check, p.file.as_str(), p.line), ("lead", "agents/b.md", Some(3)));
        let folder = read("w", ONE, &[("a.md", &a)], &HARNESSES).unwrap();
        assert_eq!(folder.lead(), None, "one agent leads no one");
    }

    /// A native agent is a subagent of the lead's harness: it runs on the
    /// lead's harness, takes no route of its own, and needs a lead to spawn
    /// it; the lead and the coach run in panes of their own.
    #[test]
    fn a_native_agent_runs_on_the_leads_harness_and_takes_no_harness_or_route() {
        let file = |name: &str, front: &str| {
            format!("---\nname: {name}\ndoes: d\n{front}output:\n  expect: e\n---\n")
        };
        let lead = file("lead", "role: lead\nexecution:\n  harness: codex\n");
        let native = file("a", "execution:\n  runs: native\n");
        let folder = read("w", ONE, &[("a.md", &native), ("lead.md", &lead)], &HARNESSES).unwrap();
        let a = &folder.agents[0];
        assert!(a.execution.native, "read as native");
        assert_eq!(a.execution.harness, "codex", "the lead's harness");
        assert!(!folder.lead().unwrap().execution.native);

        let refused = |agent: String, with_lead: &str| {
            let files = [("a.md", agent.as_str()), ("lead.md", with_lead)];
            let p = only(read("w", ONE, &files, &HARNESSES).unwrap_err());
            (p.check, p.file, p.message)
        };
        let named = file("a", "execution:\n  runs: native\n  harness: grok\n");
        let (check, f, message) = refused(named, &lead);
        assert_eq!((check, f.as_str()), ("native", "agents/a.md"));
        assert!(message.contains("lead's harness"), "{message}");
        let routed = file("a", "execution:\n  runs: native\n  route: goal\n");
        let (check, _, message) = refused(routed, &lead);
        assert_eq!(check, "native");
        assert!(message.contains("route"), "{message}");
        let native_lead =
            file("lead", "role: lead\nexecution:\n  harness: codex\n  runs: native\n");
        let (check, f, _) = refused(file("a", "execution:\n  harness: codex\n"), &native_lead);
        assert_eq!((check, f.as_str()), ("native", "agents/lead.md"));

        let alone = file("a", "execution:\n  runs: native\n");
        let p = only(read("w", ONE, &[("a.md", &alone)], &HARNESSES).unwrap_err());
        assert_eq!(p.check, "native", "no lead to spawn it: {p:?}");
    }

    /// A team's steps name its agents once each; a plain name follows the
    /// step before it, `after` names earlier steps (a list waits for all of
    /// them), `back` an earlier step; settings default to the person's
    /// Eval and Seal, and the coach off.
    #[test]
    fn steps_wait_for_earlier_steps_only_and_name_each_agent_once() {
        let worker = |name: &str, extra: &str| {
            format!(
                "---\nname: {name}\n{extra}does: d\nexecution:\n  harness: codex\noutput:\n  expect: e\n---\n"
            )
        };
        let files = [
            ("lead.md", worker("lead", "role: lead\n")),
            ("scout.md", worker("scout", "")),
            ("analyst.md", worker("analyst", "")),
            ("pricer.md", worker("pricer", "")),
            ("designer.md", worker("designer", "")),
            ("critic.md", worker("critic", "")),
        ];
        let files: Vec<(&str, &str)> = files.iter().map(|(f, t)| (*f, t.as_str())).collect();
        let team = |steps: &str| format!("---\nname: w\ndoes: d\n{steps}---\n");
        let good = team(
            "steps:\n  - scout\n  - agent: analyst\n    for_each: rival\n  - agent: pricer\n    after: scout\n  \
             - agent: designer\n    after: [analyst, pricer]\n  - agent: critic\n    back: designer\nauto_eval: true\n",
        );
        let folder = read("w", &good, &files, &HARNESSES).unwrap();
        let step = |agent: &str, after: &[&str], for_each: Option<&str>, back: Option<&str>| Step {
            agent: agent.into(),
            after: after.iter().map(|a| a.to_string()).collect(),
            for_each: for_each.map(Into::into),
            back: back.map(Into::into),
        };
        assert_eq!(
            folder.team.steps(),
            [
                step("scout", &[], None, None),
                step("analyst", &["scout"], Some("rival"), None),
                step("pricer", &["scout"], None, None),
                step("designer", &["analyst", "pricer"], None, None),
                step("critic", &["designer"], None, Some("designer")),
            ]
        );
        let t = &folder.team;
        assert_eq!((t.auto_eval, t.auto_coach), (true, false));

        for (steps, says) in [
            ("steps: [scout, lead]\n", "'lead', which is no agent of this team that takes steps"),
            ("steps: [scout, scout]\n", "'scout' twice"),
            (
                "steps:\n  - scout\n  - agent: critic\n    after: designer\n",
                "after 'designer', which is no step listed before it",
            ),
            (
                "steps:\n  - agent: scout\n    back: critic\n  - critic\n",
                "back to 'critic', which is no step listed before it",
            ),
            ("steps:\n  - agent: scout\n    for_each: ' '\n", "for each of nothing"),
        ] {
            let p = only(read("w", &team(steps), &files, &HARNESSES).unwrap_err());
            assert_eq!((p.check, p.file.as_str()), ("steps", "team.md"), "{steps}");
            assert!(p.message.contains(says), "{steps}: {}", p.message);
        }
    }

    /// A step goes once every copy of the steps it comes after reported;
    /// it is held while one works, and refused when one was never asked,
    /// unless a step is still being recorded.
    #[test]
    fn a_step_waits_for_every_copy_of_its_earlier_steps() {
        let team = |steps: &str| {
            yaml_serde::from_str::<Team>(&format!("name: w\ndoes: d\n{steps}")).unwrap()
        };
        let t = team(
            "steps:\n  - scout\n  - agent: analyst\n    for_each: rival\n  - pricer\n  \
                      - agent: designer\n    after: [analyst, pricer]\n",
        );
        assert_eq!(waits(&t, "scout", &[]), Wait::Go);
        assert_eq!(waits(&t, "analyst", &[("scout", false)]), Wait::Held(vec!["scout".into()]));
        let round = [("scout", true), ("analyst", true), ("analyst", false), ("pricer", true)];
        assert_eq!(waits(&t, "designer", &round), Wait::Held(vec!["analyst".into()]));
        let round = [("scout", true), ("analyst", true), ("analyst", true), ("pricer", true)];
        assert_eq!(waits(&t, "designer", &round), Wait::Go);
        let round = [("scout", true), ("analyst", true)];
        assert_eq!(waits(&t, "designer", &round), Wait::Never(vec!["pricer".into()]));
        assert_eq!(waits(&team(""), "anyone", &[]), Wait::Go);
    }

    #[test]
    fn route_repos_and_needs_me_are_refused_on_the_lead() {
        let (_, agents) = software_delivery();
        for (key, value) in [("route", "goal"), ("repos", "[.]"), ("needs_me", "false")] {
            let (team_md, mut agents) = (software_delivery().0, agents.clone());
            let lead = fixture!("software-delivery/agents/lead.md")
                .replace("output:", &format!("execution:\n  {key}: {value}\noutput:"));
            agents[2] = ("lead.md", &lead);
            let p = only(read("software-delivery", team_md, &agents, &HARNESSES).unwrap_err());
            assert_eq!(
                (p.check, p.file.as_str(), p.line),
                ("lead", "agents/lead.md", Some(6)),
                "{key}"
            );
        }
    }

    #[test]
    fn a_missing_does_or_expect_is_named_with_its_file_and_line() {
        let text = "---\nname: builder\noutput:\n  expect: e\n---\nWork.\n";
        let (team_md, _) = software_delivery();
        // One agent alone: no steps naming the others.
        let steps = "steps:\n  - builder\n  - agent: reviewer\n    back: builder\n";
        let team_md = &team_md.replace(steps, "");
        let p = only(
            read("software-delivery", team_md, &[("builder.md", text)], &HARNESSES).unwrap_err(),
        );
        assert_eq!((p.file.as_str(), p.line), ("agents/builder.md", Some(2)));
        assert!(p.message.contains("does"), "{}", p.message);
        let text = "---\nname: builder\ndoes: d\n---\n";
        let p = only(
            read("software-delivery", team_md, &[("builder.md", text)], &HARNESSES).unwrap_err(),
        );
        assert!(p.message.contains("output"), "{}", p.message);
    }

    #[test]
    fn a_repeated_name_is_named_with_its_file_and_line() {
        let (team_md, mut agents) = software_delivery();
        let twin = "---\ndoes: Another builder\nname: builder\noutput:\n  expect: e\n---\n";
        agents.push(("builder-2.md", twin));
        let p = only(read("software-delivery", team_md, &agents, &HARNESSES).unwrap_err());
        assert_eq!((p.file.as_str(), p.line), ("agents/builder-2.md", Some(3)));
        assert!(p.message.contains("another agent's"), "{}", p.message);
    }

    #[test]
    fn an_unknown_harness_is_named_with_its_file_and_line() {
        let (team_md, agents) = software_delivery();
        let team_md = team_md.replace("harness: claude-code", "harness: cursor");
        let p = only(read("software-delivery", &team_md, &agents, &HARNESSES).unwrap_err());
        assert_eq!((p.file.as_str(), p.line), ("team.md", Some(8)));
        assert!(p.message.contains("'cursor' is not an installed harness"), "{}", p.message);
        assert_eq!(p.fix, "write one of: claude-code, codex, grok, agy");
    }

    #[test]
    fn an_at_trigger_fires_at_its_time_on_its_days_in_its_zone() {
        let (team_md, agents) = software_delivery();
        let at = "  - at: \"15:00\"\n    zone: Europe/Paris\n    days: [mon, tue, wed, thu, fri]\n    \
                  say: Round.";
        let text = team_md.replacen("  - watch: tools/board\n    every: 10m", at, 1);
        let folder = read("software-delivery", &text, &agents, &HARNESSES).unwrap();
        let days = ["mon", "tue", "wed", "thu", "fri"].map(String::from).to_vec();
        let paris = Trigger::At {
            at: "15:00".into(),
            zone: Some("Europe/Paris".into()),
            days,
            say: "Round.".into(),
        };
        assert_eq!(folder.team.on, [paris]);
        let in_paris = |d: i8, h: i8| {
            let t = jiff::civil::date(2026, 12, d).at(h, 0, 0, 0).in_tz("Europe/Paris").unwrap();
            t.timestamp().as_millisecond()
        };
        // Friday 11 December, 14:00 in Paris.
        let mut next = Vec::new();
        let here = TimeZone::get("Asia/Tokyo").unwrap();
        assert!(due(&folder.team.on, &mut next, in_paris(11, 14), &here).is_empty());
        assert_eq!(next, [Some(in_paris(11, 15))], "today at 15:00 Paris time");
        assert_eq!(due(&folder.team.on, &mut next, in_paris(11, 15), &here), [0]);
        assert_eq!(next, [Some(in_paris(14, 15))], "then Monday: no weekend");
        // Any day, in the machine's zone.
        let daily = Trigger::At { at: "09:30".into(), zone: None, days: vec![], say: "s".into() };
        let first = daily.next(in_paris(12, 0), &here).unwrap();
        let tokyo = jiff::civil::date(2026, 12, 12).at(9, 30, 0, 0).in_tz("Asia/Tokyo").unwrap();
        assert_eq!(first, tokyo.timestamp().as_millisecond(), "Saturday 09:30 in Tokyo");
        assert_eq!(daily.next(first, &here), Some(first + 86_400_000), "the next day");
        for (from, to) in [
            ("zone: Europe/Paris", "zone: Mars/Base"),
            ("\"15:00\"", "\"25:00\""),
            ("[mon, tue, wed, thu, fri]", "[funday]"),
        ] {
            let bad = text.replacen(from, to, 1);
            let p = only(read("software-delivery", &bad, &agents, &HARNESSES).unwrap_err());
            assert_eq!((p.file.as_str(), p.line), ("team.md", Some(5)), "{to}: {}", p.message);
        }
    }

    #[test]
    fn a_changed_team_keeps_each_triggers_schedule_unless_its_times_changed() {
        let every =
            |e: u64, say: &str| Trigger::Every { every: Duration::from_secs(e), say: say.into() };
        let watch =
            |e: u64, w: &str| Trigger::Watch { every: Duration::from_secs(e), watch: w.into() };
        let old = [watch(600, "bin/board"), every(3600, "Round.")];
        let kept =
            (&[Some(10), Some(20)][..], &[Some("a".to_string()), None][..], &[true, false][..]);

        // The round's words changed, and the watch moved after it: both keep theirs.
        let new = [every(3600, "Observation round."), watch(600, "bin/board")];
        let (next, last, failing) = carry_schedule(&old, &new, kept);
        assert_eq!(next, [Some(20), Some(10)]);
        assert_eq!(last, [None, Some("a".to_string())]);
        assert_eq!(failing, [false, true]);

        // A new period, a new watch command, a new trigger: each starts again,
        // and a watch with a new command reads its output afresh.
        let new = [every(1800, "Round."), watch(600, "bin/tasks"), every(60, "Ping.")];
        let (next, last, failing) = carry_schedule(&old, &new, kept);
        assert_eq!(next, [None, None, None]);
        assert_eq!(last, [None, None, None]);
        assert_eq!(failing, [false, false, false]);

        // A trigger taken out leaves the others as they were.
        let (next, last, _) = carry_schedule(&old, &old[1..], kept);
        assert_eq!((next, last), (vec![Some(20)], vec![None]));
    }

    #[test]
    fn a_wake_is_a_time_of_day_or_a_while_from_now() {
        let here = TimeZone::get("America/New_York").unwrap();
        let now = jiff::civil::date(2026, 12, 11).at(14, 0, 0, 0).to_zoned_datetime(here.clone());
        let now = now.unwrap().timestamp().as_millisecond();
        assert_eq!(wake_time("30m", now, &here), Some(now + 30 * 60_000));
        assert_eq!(wake_time("2h", now, &here), Some(now + 2 * 3_600_000));
        assert_eq!(wake_time("15:00", now, &here), Some(now + 3_600_000), "today, here");
        assert_eq!(wake_time("13:00", now, &here), Some(now + 23 * 3_600_000), "tomorrow");
        assert_eq!(wake_time("soon", now, &here), None);

        // A Z reads the time in UTC: 14:00 in New York is 19:00Z.
        assert_eq!(wake_time("20:00Z", now, &here), Some(now + 3_600_000), "today, UTC");
        assert_eq!(wake_time("18:00Z", now, &here), Some(now + 23 * 3_600_000), "tomorrow");
        assert_eq!(wake_time("25:00Z", now, &here), None);

        // Said in both zones, and found again by either.
        let due = now + 3_600_000;
        assert_eq!(wake_said(due, &here), "2026-12-11 15:00 -05 (20:00Z)");
        assert!(wake_at(due, "15:00", &here) && wake_at(due, "20:00Z", &here));
        assert!(!wake_at(due, "20:00", &here) && !wake_at(due, "15:00Z", &here));
        assert!(!wake_at(due, "30m", &here));
    }

    #[test]
    fn a_wrong_field_value_or_duration_is_refused_on_its_line() {
        let cases = [
            ("on:", "you_decide: sometimes\non:", 4),
            ("steps_per_item: 6", "silent_after: 30s", 10),
            ("defaults:", "colour: blue\ndefaults:", 7),
            ("steps_per_item: 6", "agents: 2", 10),
        ];
        let (team_md, agents) = software_delivery();
        for (from, to, line) in cases {
            let text = team_md.replacen(from, to, 1);
            let p = only(read("software-delivery", &text, &agents, &HARNESSES).unwrap_err());
            assert_eq!((p.file.as_str(), p.line), ("team.md", Some(line)), "{to}: {}", p.message);
        }
        let rules = agent("execution:\n  harness: codex\nrules: [x]\n");
        let p = only(read("w", ONE, &[("a.md", &rules)], &HARNESSES).unwrap_err());
        assert!(p.message.contains("rules"), "rules are RingFrame's: {}", p.message);
    }

    #[test]
    fn a_file_with_no_frontmatter_is_refused_on_its_first_line() {
        let p = only(
            read(
                "w",
                "# Purpose\n",
                &[("a.md", &agent("execution:\n  harness: codex\n"))],
                &HARNESSES,
            )
            .unwrap_err(),
        );
        assert_eq!((p.file.as_str(), p.line), ("team.md", Some(1)));
        let p = only(read("w", ONE, &[], &HARNESSES).unwrap_err());
        assert_eq!(p.file, "agents/", "a team has an agent");
    }

    #[test]
    fn durations_are_minutes_hours_or_days() {
        assert_eq!(parse_duration("1m"), Some(Duration::from_secs(60)));
        assert_eq!(parse_duration("2h"), Some(Duration::from_secs(7200)));
        assert_eq!(parse_duration("1d"), Some(Duration::from_secs(86400)));
        for bad in ["", "m", "0m", "30s", "1.5h", "-1m"] {
            assert_eq!(parse_duration(bad), None, "{bad}");
        }
    }

    #[test]
    fn each_row_of_the_gate_gives_its_outcome() {
        let (team_md, agents) = software_delivery();
        let folder = read("software-delivery", team_md, &agents, &HARNESSES).unwrap();
        let mut t = folder.team.clone();
        let mut builder = folder.agents[0].clone();
        (t.you_decide, t.starts_work) = (YouDecide::WithinLimits, true);
        assert_eq!(gate(&t, &builder, None, 0), Gate::Sent, "6: within the limits");
        assert_eq!(gate(&t, &builder, Some(3), 0), Gate::Sent, "a step under the limit");

        t.starts_work = false;
        assert_eq!(
            gate(&t, &builder, None, 0),
            Gate::Staged(state::Waits::StartsWork),
            "1: new work"
        );
        assert_eq!(gate(&t, &builder, Some(1), 0), Gate::Sent, "a later step is not new work");
        builder.execution.needs_me = true;
        assert_eq!(gate(&t, &builder, Some(1), 0), Gate::Staged(state::Waits::NeedsMe), "2");
        builder.execution.needs_me = false;
        assert_eq!(
            gate(&t, &builder, Some(6), 0),
            Gate::Refused("steps_per_item"),
            "3: the lead's"
        );
        t.you_decide = YouDecide::EachStep;
        assert_eq!(gate(&t, &builder, Some(1), 0), Gate::Staged(state::Waits::EachStep), "4");
        t.you_decide = YouDecide::WithinLimits;
        assert_eq!(gate(&t, &builder, Some(1), 2), Gate::Queued, "5: two of two working");
        assert_eq!(gate(&t, &builder, Some(1), 1), Gate::Sent, "6");
    }

    #[test]
    fn a_trigger_fires_on_time_once_and_again_after_a_restart_without_firing_twice() {
        let minute = 60_000;
        let every =
            |m: u64| Trigger::Every { every: Duration::from_secs(m * 60), say: "round".into() };
        let triggers = [every(30), every(10)];
        let mut next = Vec::new();
        assert!(due(&triggers, &mut next, 0, &TimeZone::UTC).is_empty(), "starting fires nothing");
        assert_eq!(next, [Some(30 * minute), Some(10 * minute)]);
        assert!(due(&triggers, &mut next, 10 * minute - 1, &TimeZone::UTC).is_empty(), "not yet");
        assert_eq!(due(&triggers, &mut next, 10 * minute, &TimeZone::UTC), [1], "on time");
        assert!(due(&triggers, &mut next, 10 * minute + 250, &TimeZone::UTC).is_empty(), "once");
        // weftd restarts at 15 min with the times it kept: nothing fires twice.
        let mut kept = next.clone();
        assert!(due(&triggers, &mut kept, 15 * minute, &TimeZone::UTC).is_empty());
        assert_eq!(due(&triggers, &mut kept, 20 * minute, &TimeZone::UTC), [1]);
        assert_eq!(
            due(&triggers, &mut kept, 30 * minute, &TimeZone::UTC),
            [0, 1],
            "both are due at 30"
        );
    }

    #[test]
    fn an_edit_sets_and_takes_out_keys_and_keeps_the_rest() {
        let team = fixture!("software-delivery/team.md");
        let sets = [
            ("does", Some(serde_json::json!("Fixes the bugs on our board"))),
            ("limits.agents_at_once", Some(serde_json::json!(3))),
            ("you_decide", Some(serde_json::json!("within_limits"))),
            ("defaults.model", None),
        ];
        let edited = edit(team, &sets, None).unwrap();
        let folder =
            read("software-delivery", &edited, &software_delivery().1, &HARNESSES).unwrap();
        assert_eq!(folder.team.does, "Fixes the bugs on our board");
        assert_eq!(folder.team.limits.agents_at_once, 3);
        assert_eq!(folder.team.you_decide, YouDecide::WithinLimits);
        let before = read("software-delivery", team, &software_delivery().1, &HARNESSES).unwrap();
        assert_eq!(
            (folder.team.on, folder.team.body),
            (before.team.on, before.team.body),
            "what it did not name stays"
        );
        assert_eq!(
            edit(team, &[], None).map(|t| hash(&t)),
            edit(&edit(team, &[], None).unwrap(), &[], None).map(|t| hash(&t))
        );
    }

    /// A person's setting changes its own line: their comments, order and
    /// words elsewhere stay as they wrote them.
    #[test]
    fn a_setting_changes_its_line_and_keeps_the_persons_comments() {
        let text = "---\nname: w   # the team's name\n# Who decides\nauto_coach: false  # off for now\n\
                    limits:\n  agents_at_once: 2   # the Mac is small\n---\n\nWords.\n";
        let sets = [
            ("auto_coach", Some(serde_json::json!(true))),
            ("auto_eval", Some(serde_json::json!(true))),
        ];
        let edited = edit(text, &sets, None).unwrap();
        assert_eq!(
            edited,
            "---\nname: w   # the team's name\n# Who decides\nauto_coach: true  # off for now\n\
             limits:\n  agents_at_once: 2   # the Mac is small\nauto_eval: true\n---\n\nWords.\n"
        );
        let out = edit(&edited, &[("auto_eval", None)], None).unwrap();
        assert!(!out.contains("auto_eval") && out.contains("# Who decides"), "{out}");
    }

    #[test]
    fn an_edit_replaces_the_body_and_drops_a_mapping_it_emptied() {
        let text = "---\nname: w\ndoes: d\ndefaults:\n  harness: codex\n---\n\nOld words.\n";
        let edited = edit(text, &[("defaults.harness", None)], Some("New words. ")).unwrap();
        assert_eq!(edited, "---\nname: w\ndoes: d\n---\n\nNew words.\n");
        assert_eq!(edit("no frontmatter", &[], None), None);
    }

    #[test]
    fn a_weave_needs_you_for_each_unread_staged_step_and_card_but_a_proposal() {
        let view = serde_json::json!({"staged": [{"id": "w/st-1"}], "cards": [{"id": "w/c-1"}, {"id": "w/c-2"}]});
        assert_eq!(needs_you(&view), 3);
        let offered = serde_json::json!({"cards": [{"id": "w/c-3", "kind": "proposal"}]});
        assert_eq!(needs_you(&offered), 0, "an improvement is offered, not waited on");
        assert_eq!(needs_you(&serde_json::json!({"running": false})), 0);
        let mut trial = view.clone();
        trial["trial"] = true.into();
        assert_eq!(needs_you(&trial), 0, "a test round's findings are the making pane's");
        // An agent app that asks the person is counted as its agent, once.
        let asks = serde_json::json!({"cards": [{"id": "w/c-4", "kind": "asks_you", "pane": 4}]});
        assert_eq!(needs_you(&asks), 0, "its pane is the one counted");
        let mut read = view.clone();
        read["staged"][0]["read"] = true.into();
        read["cards"][1]["read"] = true.into();
        assert_eq!(needs_you(&read), 1, "what the person read stays, uncounted");
    }

    #[test]
    fn a_change_is_shown_file_by_file_with_its_lines_alone() {
        let diff = "diff --git a/.fab7/weaves/w/agents/pricer.md b/.fab7/weaves/w/agents/pricer.md\n\
                    index 1..2 100644\n--- a/.fab7/weaves/w/agents/pricer.md\n\
                    +++ b/.fab7/weaves/w/agents/pricer.md\n@@ -1,2 +1,2 @@\n ## Work\n-2. Find it.\n\
                    +2. Find it, and its page.\n@@ -9 +9 @@ last\n--- a rule\n+\n\
                    diff --git a/.fab7/weaves/w/new.md b/.fab7/weaves/w/new.md\nnew file mode 100644\n";
        let expected = serde_json::json!([
            {"file": "agents/pricer.md", "lines": [[" ", "## Work"], ["-", "2. Find it."],
                ["+", "2. Find it, and its page."], [" ", "⋯"], ["-", "-- a rule"], ["+", ""]]},
            {"file": "new.md", "lines": []}]);
        assert_eq!(edits(diff, "w"), expected);
        assert_eq!(edits("", "w"), serde_json::json!([]));
    }

    /// An agent that changes nothing says so, a coach is an agent of the team
    /// that the lead never sends a step, and coaching on its own is off until
    /// the person turns it on.
    #[test]
    fn a_read_only_agent_and_the_coach_read_and_are_checked() {
        let worker = |name: &str, extra: &str, exec: &str| {
            format!(
                "---\nname: {name}\n{extra}does: d\nexecution:\n  harness: codex\n{exec}output:\n  expect: e\n---\n"
            )
        };
        let files = [
            ("lead.md", worker("lead", "role: lead\n", "")),
            ("watcher.md", worker("watcher", "", "  changes: nothing\n")),
            ("builder.md", worker("builder", "", "")),
            ("coach.md", worker("coach", "role: coach\n", "")),
        ];
        let files: Vec<(&str, &str)> = files.iter().map(|(f, t)| (*f, t.as_str())).collect();
        let folder = read("w", ONE, &files, &HARNESSES).unwrap();
        let by = |n: &str| folder.agents.iter().find(|a| a.name == n).unwrap();
        assert_eq!(
            (by("watcher").execution.read_only, by("builder").execution.read_only),
            (true, false)
        );
        assert_eq!(by("coach").role, Some(Role::Coach));
        assert_eq!(folder.lead().unwrap().name, "lead", "a coach is no second lead");
        assert!(!folder.team.auto_coach, "off by default");
        let on = read("w", "---\nname: w\ndoes: d\nauto_coach: true\n---\n", &files, &HARNESSES);
        assert!(on.unwrap().team.auto_coach);

        let bad = worker("watcher", "", "  changes: little\n");
        let p = only(
            read("w", ONE, &[files[0], ("watcher.md", &bad), files[2]], &HARNESSES).unwrap_err(),
        );
        assert_eq!((p.check, p.file.as_str()), ("reads", "agents/watcher.md"));

        let second = worker("builder", "role: coach\n", "");
        let p = only(
            read("w", ONE, &[files[0], files[1], files[3], ("builder.md", &second)], &HARNESSES)
                .unwrap_err(),
        );
        assert_eq!((p.check, p.file.as_str()), ("coach", "agents/builder.md"));
        assert!(p.message.contains("second coach"), "{}", p.message);

        let alone = only(read("w", ONE, &[files[2], files[3]], &HARNESSES).unwrap_err());
        assert_eq!((alone.check, alone.file.as_str()), ("coach", "agents/coach.md"));

        let steps = "---\nname: w\ndoes: d\nsteps: [builder, coach]\n---\n";
        let p = only(read("w", steps, &files, &HARNESSES).unwrap_err());
        assert!(p.message.contains("'coach', which is no agent of this team that takes steps"));

        let team = &folder.team;
        assert_eq!(gate(team, by("coach"), Some(0), 0), Gate::Refused("coach"));
        assert_eq!(gate(team, by("builder"), Some(0), 0), Gate::Sent);
    }

    /// A run whose every step went to agents that change nothing ends done:
    /// there is nothing to review.
    #[test]
    fn a_run_of_read_only_steps_needs_no_review() {
        let worker = |name: &str, exec: &str| {
            format!(
                "---\nname: {name}\ndoes: d\nexecution:\n  harness: codex\n{exec}output:\n  expect: e\n---\n"
            )
        };
        let (lead, watcher, builder) = (
            "---\nname: lead\nrole: lead\ndoes: d\nexecution:\n  harness: codex\noutput:\n  expect: e\n---\n".to_string(),
            worker("watcher", "  changes: nothing\n"),
            worker("builder", ""),
        );
        let files =
            [("lead.md", lead.as_str()), ("watcher.md", &watcher), ("builder.md", &builder)];
        let folder = read("w", ONE, &files, &HARNESSES).unwrap();
        assert!(folder.changes_nothing(&["watcher", "watcher"]));
        assert!(!folder.changes_nothing(&["watcher", "builder"]));
        assert!(
            !folder.changes_nothing(&["gone"]),
            "an agent no longer in the team may have changed things"
        );
        assert!(!folder.changes_nothing(&[]), "no step, no proof it changed nothing");
    }

    #[test]
    fn a_files_hash_is_the_sha256_of_its_bytes() {
        assert_eq!(hash(""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_ne!(hash("a\n"), hash("a"));
    }

    #[test]
    fn a_duration_is_written_as_it_reads() {
        for text in ["1m", "45m", "2h", "90m", "1d", "36h"] {
            assert_eq!(duration_text(parse_duration(text).unwrap()), text);
        }
    }

    #[test]
    fn a_watch_says_only_the_lines_that_changed() {
        let last = "#601 assigned me\n#593 comments 7\n";
        assert!(changed_lines(last, last).is_empty(), "unchanged");
        let now = "#601 assigned me\n#593 comments 8\n#610 new\n";
        assert_eq!(
            changed_lines(last, now),
            ["+ #593 comments 8", "+ #610 new", "- #593 comments 7"]
        );
    }
}
