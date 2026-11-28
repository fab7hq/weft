//! A weave's folder, `.fab7/weaves/<name>/`: `team.md`, the team and the
//! person's need, and `agents/<agent>.md`, one file per agent, the lead
//! included. Each file is YAML frontmatter between `---` lines, then the
//! person's words. Reading one says what is wrong by file and line.

use std::time::Duration;

use serde::{Deserialize, Deserializer};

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
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Team {
    pub name: String,
    pub does: String,
    #[serde(default)]
    pub you_decide: YouDecide,
    /// The lead may open a work item itself.
    #[serde(default)]
    pub starts_work: bool,
    #[serde(default)]
    pub on: Vec<Trigger>,
    /// What every agent takes that does not set its own.
    #[serde(default)]
    pub defaults: Defaults,
    #[serde(default)]
    pub limits: Limits,
    /// The person's need, after the frontmatter.
    #[serde(skip)]
    pub body: String,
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
    #[default]
    EachStep,
    /// A step is sent unless the gate stops it.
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
    /// Left out, Sense picks, as in the Ask dialog.
    pub route: Option<Route>,
    /// Where it works, relative to the home repo or absolute; its pane
    /// starts in the first.
    pub repos: Vec<String>,
    /// Every step to this agent waits for the person's Send.
    pub needs_me: bool,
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
/// person: each step staged for their Send, and each card.
pub fn needs_you(view: &serde_json::Value) -> usize {
    let count = |key: &str| view[key].as_array().map_or(0, Vec::len);
    count("staged") + count("cards")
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

/// Where a lead's step goes: in front of the person, and why, or sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// `starts_work`, `needs_me`, `steps_per_item` or `each_step`.
    Staged(&'static str),
    /// `limits.agents_at_once` panes are working: it starts when one ends.
    Queued,
    Sent,
}

/// The person's limits on a lead's step to `agent`, checked in order.
/// `item_steps` is how many steps the item has, none for a new item;
/// `working`, how many of the weave's agent panes are working.
pub fn gate(team: &Team, agent: &Agent, item_steps: Option<usize>, working: usize) -> Gate {
    if item_steps.is_none() && !team.starts_work {
        Gate::Staged("starts_work")
    } else if agent.execution.needs_me {
        Gate::Staged("needs_me")
    } else if item_steps.is_some_and(|n| n >= team.limits.steps_per_item as usize) {
        Gate::Staged("steps_per_item")
    } else if team.you_decide == YouDecide::EachStep {
        Gate::Staged("each_step")
    } else if working >= team.limits.agents_at_once as usize {
        Gate::Queued
    } else {
        Gate::Sent
    }
}

impl Trigger {
    pub fn every(&self) -> Duration {
        match self {
            Trigger::Every { every, .. } | Trigger::Watch { every, .. } => *every,
        }
    }
}

/// Which triggers are due at `now` (milliseconds), each once, with each
/// one's next time moved a period on. A trigger with no next time yet gets
/// one a period from now and is not due: starting is no trigger, and a time
/// kept from before a restart is honoured as it is.
pub fn due(triggers: &[Trigger], next: &mut Vec<Option<i64>>, now: i64) -> Vec<usize> {
    next.resize(triggers.len(), None);
    let mut fired = Vec::new();
    for (i, t) in triggers.iter().enumerate() {
        let period = t.every().as_millis() as i64;
        match next[i] {
            Some(at) if now >= at => {
                fired.push(i);
                next[i] = Some(now + period);
            }
            Some(_) => {}
            None => next[i] = Some(now + period),
        }
    }
    fired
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
    let team = parse::<Team>("team.md", team_md, &mut problems).map(|(mut team, body, front)| {
        team.body = body;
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
        match (&e.harness, &defaults.harness) {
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
    match team {
        Some(team) if problems.is_empty() => Ok(Folder { team, agents: read_agents }),
        _ => Err(problems),
    }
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
        },
        output: a.output,
        body,
    }
}

/// A team of two agents or more has exactly one lead; a team of one has
/// none; a team has an agent.
fn lead_problems(files: &[(&str, &str)], agents: &[Agent]) -> Vec<Problem> {
    let file_of = |a: &Agent| format!("agents/{}.md", a.name);
    let role_line = |a: &Agent| {
        let text = files.iter().find(|(f, _)| f.strip_suffix(".md") == Some(&a.name));
        text.and_then(|(_, t)| split(t)).map(|(front, _)| key_line(front, "role"))
    };
    let leads: Vec<&Agent> = agents.iter().filter(|a| a.is_lead()).collect();
    match (agents.len(), leads.as_slice()) {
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
    }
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
        .position(|l| l.trim_start().strip_prefix(key).is_some_and(|rest| rest.starts_with(':')));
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
        assert_eq!((t.you_decide, t.starts_work), (YouDecide::EachStep, false));
        assert_eq!(t.limits, Limits::default());
        let board = Trigger::Watch { every: Duration::from_secs(600), watch: "tools/board".into() };
        assert_eq!(t.on, [board]);
        assert!(t.body.starts_with("\nKeep delivery moving"), "{:?}", t.body);
        let names: Vec<&str> = folder.agents.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["builder", "lead", "reviewer"]);
        let lead = folder.lead().unwrap();
        assert_eq!(lead.name, "lead");
        assert!(lead.body.contains("# What counts as a work item"), "{}", lead.body);
        let builder = &folder.agents[0];
        assert_eq!(builder.execution.harness, "claude-code", "the team's");
        assert_eq!(
            (builder.execution.route, builder.execution.repos.as_slice()),
            (Some(Route::Goal), &[".".to_string()][..])
        );
        assert!(builder.output.expect.starts_with("A branch merged"));
        assert!(builder.body.contains("branch of your own"));
        assert_eq!(folder.agents[2].execution.harness, "codex", "its own");
    }

    #[test]
    fn the_research_template_reads_with_every_default() {
        let agents = [
            ("checker.md", fixture!("research/agents/checker.md")),
            ("lead.md", fixture!("research/agents/lead.md")),
            ("researcher.md", fixture!("research/agents/researcher.md")),
        ];
        let folder = read("research", fixture!("research/team.md"), &agents, &HARNESSES).unwrap();
        let t = &folder.team;
        assert_eq!(
            (t.you_decide, t.starts_work, t.limits.clone(), t.defaults.clone()),
            (YouDecide::EachStep, false, Limits::default(), Defaults::default())
        );
        assert!(t.on.is_empty());
        assert_eq!(folder.agents[0].execution.harness, "codex");
        assert_eq!(folder.lead().unwrap().name, "lead");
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

    #[test]
    fn route_repos_and_needs_me_are_refused_on_the_lead() {
        let (_, agents) = software_delivery();
        for (key, value) in [("route", "goal"), ("repos", "[.]"), ("needs_me", "false")] {
            let (team_md, mut agents) = (software_delivery().0, agents.clone());
            let lead = fixture!("software-delivery/agents/lead.md")
                .replace("output:", &format!("execution:\n  {key}: {value}\noutput:"));
            agents[1] = ("lead.md", &lead);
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
        assert_eq!((p.file.as_str(), p.line), ("team.md", Some(10)));
        assert!(p.message.contains("'cursor' is not an installed harness"), "{}", p.message);
        assert_eq!(p.fix, "write one of: claude-code, codex, grok, agy");
    }

    #[test]
    fn a_wrong_field_value_or_duration_is_refused_on_its_line() {
        let cases = [
            ("you_decide: each_step", "you_decide: sometimes", 4),
            ("silent_after: 10m", "silent_after: 30s", 14),
            ("starts_work: false", "starts_work: false\ncolour: blue", 6),
            ("agents_at_once: 2", "agents: 2", 12),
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
        assert_eq!(gate(&t, &builder, None, 0), Gate::Staged("starts_work"), "1: new work");
        assert_eq!(gate(&t, &builder, Some(1), 0), Gate::Sent, "a later step is not new work");
        builder.execution.needs_me = true;
        assert_eq!(gate(&t, &builder, Some(1), 0), Gate::Staged("needs_me"), "2");
        builder.execution.needs_me = false;
        assert_eq!(gate(&t, &builder, Some(4), 0), Gate::Staged("steps_per_item"), "3");
        t.you_decide = YouDecide::EachStep;
        assert_eq!(gate(&t, &builder, Some(1), 0), Gate::Staged("each_step"), "4");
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
        assert!(due(&triggers, &mut next, 0).is_empty(), "starting fires nothing");
        assert_eq!(next, [Some(30 * minute), Some(10 * minute)]);
        assert!(due(&triggers, &mut next, 10 * minute - 1).is_empty(), "not yet");
        assert_eq!(due(&triggers, &mut next, 10 * minute), [1], "on time");
        assert!(due(&triggers, &mut next, 10 * minute + 250).is_empty(), "once");
        // weftd restarts at 15 min with the times it kept: nothing fires twice.
        let mut kept = next.clone();
        assert!(due(&triggers, &mut kept, 15 * minute).is_empty());
        assert_eq!(due(&triggers, &mut kept, 20 * minute), [1]);
        assert_eq!(due(&triggers, &mut kept, 30 * minute), [0, 1], "both are due at 30");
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

    #[test]
    fn an_edit_replaces_the_body_and_drops_a_mapping_it_emptied() {
        let text = "---\nname: w\ndoes: d\ndefaults:\n  harness: codex\n---\n\nOld words.\n";
        let edited = edit(text, &[("defaults.harness", None)], Some("New words. ")).unwrap();
        assert_eq!(edited, "---\nname: w\ndoes: d\n---\n\nNew words.\n");
        assert_eq!(edit("no frontmatter", &[], None), None);
    }

    #[test]
    fn a_weave_needs_you_for_each_staged_step_and_card() {
        let view = serde_json::json!({"staged": [{"id": "w/st-1"}], "cards": [{"id": "w/c-1"}, {"id": "w/c-2"}]});
        assert_eq!(needs_you(&view), 3);
        assert_eq!(needs_you(&serde_json::json!({"running": false})), 0);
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
