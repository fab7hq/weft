//! A team's folder read, and each problem with where it is and how to fix it.

use super::*;

/// An agent's file as written: what it leaves out is the team's.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AgentFile {
    pub(super) name: String,
    pub(super) role: Option<Role>,
    pub(super) does: String,
    #[serde(default)]
    pub(super) input: InputFile,
    #[serde(default)]
    pub(super) execution: ExecutionFile,
    pub(super) output: Output,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InputFile {
    pub(super) skills: Option<Vec<String>>,
    #[serde(default)]
    pub(super) tools: Vec<String>,
    #[serde(default)]
    pub(super) mcp: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ExecutionFile {
    pub(super) harness: Option<String>,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    pub(super) route: Option<Route>,
    pub(super) repos: Option<Vec<String>>,
    pub(super) needs_me: Option<bool>,
    pub(super) changes: Option<Changes>,
    pub(super) runs: Option<Runs>,
}

/// Where an agent runs: a pane of its own, or the lead's harness.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Runs {
    Pane,
    Native,
}

/// What an agent changes, when it says: only `nothing`.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Changes {
    Nothing,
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
        problems.extend(team_problems(&team, name, &front, harnesses));
        (team, key_line(&front, "steps"))
    });
    let (team, steps_line) = team.unzip();
    let defaults = team.as_ref().map(|t| t.defaults.clone()).unwrap_or_default();
    let mut read_agents: Vec<Agent> = Vec::new();
    for (file_name, text) in agents {
        let file = format!("agents/{file_name}");
        let Some((agent, body, front)) = parse::<AgentFile>(&file, text, &mut problems) else {
            continue;
        };
        problems.extend(name_problem(&agent, file_name, &front, &read_agents));
        problems.extend(native_problems(&agent, &file, &front));
        problems.extend(harness_problem(&agent, &file, &front, team.as_ref(), harnesses));
        problems.extend(lead_takes_no_steps(&agent, &file, &front));
        read_agents.push(resolved(agent, body, &defaults));
    }
    problems.extend(lead_problems(agents, &read_agents));
    problems.extend(run_on_the_leads_harness(&mut read_agents));
    if let (Some(team), Some(line)) = (&team, steps_line) {
        let files: Vec<&str> = agents.iter().filter_map(|(f, _)| f.strip_suffix(".md")).collect();
        problems.extend(steps_problems(team, (&files, &read_agents), line));
    }
    match team {
        Some(team) if problems.is_empty() => Ok(Folder { team, agents: read_agents }),
        _ => Err(problems),
    }
}

/// What is wrong with `team.md` itself: its name, its harness, and the times
/// it starts at.
fn team_problems(team: &Team, name: &str, front: &str, harnesses: &[&str]) -> Vec<Problem> {
    let mut out = Vec::new();
    if team.name != name {
        out.push(problem(
            "team.md",
            Some(key_line(front, "name")),
            format!("name '{}' is not the folder's name '{name}'", team.name),
            format!("write name: {name}"),
        ));
    }
    if let Some(h) = team.defaults.harness.as_deref()
        && !harnesses.contains(&h)
    {
        let line = Some(nested_line(front, "harness"));
        out.push(unknown_harness("team.md", line, h, harnesses));
    }
    for t in &team.on {
        if let Trigger::At { at, zone, days, .. } = t
            && t.next(0, &TimeZone::UTC).is_none()
        {
            out.push(problem(
                "team.md",
                Some(nested_line(front, "at")),
                format!("at '{at}' in {} on {days:?} does not read", zone.as_deref().unwrap_or("the machine's zone")),
                "write at: \"HH:MM\", zone: a time zone such as Europe/Paris, days: [mon, tue, wed, thu, fri, sat, sun]".into(),
            ));
        }
    }
    out
}

/// An agent has a name of its own, and its file that name.
fn name_problem(
    agent: &AgentFile,
    file_name: &str,
    front: &str,
    others: &[Agent],
) -> Option<Problem> {
    let (message, fix) = if others.iter().any(|a| a.name == agent.name) {
        (
            format!("name '{}' is another agent's too: each agent has its own", agent.name),
            "give this agent a name of its own, and its file that name".into(),
        )
    } else if file_name.strip_suffix(".md") != Some(agent.name.as_str()) {
        (
            format!("name '{}' is not the file's name '{file_name}'", agent.name),
            format!("write name: {}", file_name.trim_end_matches(".md")),
        )
    } else {
        return None;
    };
    Some(problem(&format!("agents/{file_name}"), Some(key_line(front, "name")), message, fix))
}

/// An agent in a pane of its own runs on an installed harness: its own, or
/// the team's.
fn harness_problem(
    agent: &AgentFile,
    file: &str,
    front: &str,
    team: Option<&Team>,
    harnesses: &[&str],
) -> Option<Problem> {
    if agent.execution.runs == Some(Runs::Native) {
        return None;
    }
    match agent.execution.harness.as_deref() {
        Some(h) if !harnesses.contains(&h) => {
            Some(unknown_harness(file, Some(nested_line(front, "harness")), h, harnesses))
        }
        // With no team read, whether it names a harness is unknown.
        None if team.is_some_and(|t| t.defaults.harness.is_none()) => Some(Problem::new(
            "harness",
            file,
            Some(key_line(front, "name")),
            format!("agent {} has no harness, and the team names none", agent.name),
            "write execution: harness: in this file, or defaults: harness: in team.md".into(),
        )),
        _ => None,
    }
}

/// The lead hands steps out, so it says nothing of how it would take one.
fn lead_takes_no_steps(agent: &AgentFile, file: &str, front: &str) -> Vec<Problem> {
    if agent.role != Some(Role::Lead) {
        return Vec::new();
    }
    let e = &agent.execution;
    let taken = [
        ("route", e.route.is_some()),
        ("repos", e.repos.is_some()),
        ("needs_me", e.needs_me.is_some()),
    ];
    let problem = |(key, _): (&str, bool)| {
        Problem::new(
            "lead",
            file,
            Some(nested_line(front, key)),
            format!("the lead takes no steps, so it has no {key}"),
            format!("remove {key} from the lead, or give it to the agent that does the work"),
        )
    };
    taken.into_iter().filter(|(_, set)| *set).map(problem).collect()
}

/// Gives each native agent the lead's harness; a problem for each when the
/// team has no lead.
fn run_on_the_leads_harness(agents: &mut [Agent]) -> Vec<Problem> {
    let lead = agents.iter().find(|a| a.is_lead()).map(|l| l.execution.harness.clone());
    let mut out = Vec::new();
    for a in agents.iter_mut().filter(|a| a.execution.native) {
        match &lead {
            Some(harness) => a.execution.harness = harness.clone(),
            None => out.push(Problem::new(
                "native",
                &format!("agents/{}.md", a.name),
                None,
                format!("{} runs native, and the team has no lead to spawn it", a.name),
                "remove runs: native, or add a lead".into(),
            )),
        }
    }
    out
}

/// What a native agent may not name: a harness (it runs on the lead's), a
/// route (a goal or a plan needs a session of its own); and the lead and the
/// coach run in panes of their own.
pub(super) fn native_problems(agent: &AgentFile, file: &str, front: &str) -> Vec<Problem> {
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
pub(super) fn resolved(a: AgentFile, body: String, defaults: &Defaults) -> Agent {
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

/// What is wrong with a team's `steps`: each names an agent of the team that
/// takes steps (one of its files, not the lead), once; its `after` and
/// `back` name steps listed before it, so steps never wait in a circle; a
/// `for_each` names something. A file that does not read is its own
/// problem, not the steps'.
pub(super) fn steps_problems(
    team: &Team,
    (files, agents): (&[&str], &[Agent]),
    line: usize,
) -> Vec<Problem> {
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

/// A team of two agents or more has exactly one lead; a team of one has
/// none; a team has an agent.
pub(super) fn lead_problems(files: &[(&str, &str)], agents: &[Agent]) -> Vec<Problem> {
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

pub(super) fn problem(file: &str, line: Option<usize>, message: String, fix: String) -> Problem {
    Problem::new("reads", file, line, message, fix)
}

pub(super) fn unknown_harness(
    file: &str,
    line: Option<usize>,
    id: &str,
    known: &[&str],
) -> Problem {
    let message = format!("harness '{id}' is not an installed harness");
    problem(file, line, message, format!("write one of: {}", known.join(", ")))
}

/// The frontmatter as `T`, the body, and the frontmatter's text; a problem
/// when it does not read.
pub(super) fn parse<T: for<'de> Deserialize<'de>>(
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
pub(super) fn split(text: &str) -> Option<(&str, &str)> {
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
pub(super) fn value_line(front: &str, message: &str) -> Option<usize> {
    let quoted = message.split('\'').nth(1).filter(|q| !q.is_empty())?;
    let ends_with_it =
        |l: &str| l.trim_end().strip_suffix(quoted).is_some_and(|r| r.ends_with(": "));
    front.lines().position(ends_with_it).map(|i| i + 2)
}

/// The file's line of a key nested anywhere in the frontmatter, its first;
/// its opening line when the key is not there.
pub(super) fn nested_line(front: &str, key: &str) -> usize {
    let found = front
        .lines()
        .map(|l| l.trim_start().trim_start_matches("- "))
        .position(|l| l.strip_prefix(key).is_some_and(|rest| rest.starts_with(':')));
    found.map_or(1, |i| i + 2)
}

/// The file's line of a top-level key in the frontmatter; its opening line
/// when the key is not there.
pub(super) fn key_line(front: &str, key: &str) -> usize {
    let found =
        front.lines().position(|l| l.strip_prefix(key).is_some_and(|rest| rest.starts_with(':')));
    found.map_or(1, |i| i + 2)
}
