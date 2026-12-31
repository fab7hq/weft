//! A weave's folder, `.fab7/weaves/<name>/`: `team.md`, the team and the
//! person's need, and `agents/<agent>.md`, one file per agent, the lead
//! included. Each file is YAML frontmatter between `---` lines, then the
//! person's words. Reading one says what is wrong by file and line.

use std::time::Duration;

use jiff::tz::TimeZone;
use serde::{Deserialize, Deserializer};

mod clock;
mod edit;
mod read;
#[cfg(test)]
mod tests;

pub use clock::*;
pub use edit::*;
pub use read::*;

pub mod rows;
pub mod state;
pub mod work;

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

/// What changed between a watch's last output and this one, a line each:
/// `+ ` for a line that came, `- ` for one that went. Nothing when the same.
pub fn changed_lines(last: &str, now: &str) -> Vec<String> {
    let (was, is): (Vec<&str>, Vec<&str>) = (last.lines().collect(), now.lines().collect());
    let came = is.iter().filter(|l| !was.contains(l)).map(|l| format!("+ {l}"));
    let went = was.iter().filter(|l| !is.contains(l)).map(|l| format!("- {l}"));
    came.chain(went).collect()
}
