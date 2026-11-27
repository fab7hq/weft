//! A weave's folder, `.fab7/weaves/<name>/`: `weave.md`, the lead's
//! playbook, and `agents/<agent>.md`, one file per agent. Each file is YAML
//! frontmatter between `---` lines, then the person's words. Reading one
//! says what is wrong by file and line.

use std::time::Duration;

use serde::{Deserialize, Deserializer};

/// A weave's folder, read.
#[derive(Debug, Clone, PartialEq)]
pub struct Folder {
    pub weave: Weave,
    /// In the order given.
    pub agents: Vec<Agent>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weave {
    pub name: String,
    pub description: String,
    pub lead: Lead,
    #[serde(default)]
    pub dial: Dial,
    #[serde(default)]
    pub limits: Limits,
    #[serde(default = "ten_minutes", deserialize_with = "duration")]
    pub stall_after: Duration,
    #[serde(default)]
    pub on: Vec<Trigger>,
    #[serde(default)]
    pub bounds: Bounds,
    /// The person's words after the frontmatter.
    #[serde(skip)]
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Agent {
    pub name: String,
    pub description: String,
    pub harness: HarnessChoice,
    /// Where it works, relative to the home repo or absolute; its pane
    /// starts in the first.
    #[serde(default = "home_repo")]
    pub repos: Vec<String>,
    /// Left out, Sense picks, as in the Ask dialog.
    pub route: Option<Route>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub rules: Vec<String>,
    /// Every step to this agent waits for the person's Send.
    #[serde(default)]
    pub needs_me: bool,
    /// Its instructions, after the frontmatter.
    #[serde(skip)]
    pub body: String,
}

/// A harness id, with the model and effort when the person names them.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(from = "HarnessField")]
pub struct HarnessChoice {
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// Who leads: an agent on a harness, or `self`, where the weave's one agent
/// takes each trigger as a new item.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(from = "HarnessField")]
pub enum Lead {
    Agent(HarnessChoice),
    Itself,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum HarnessField {
    Id(String),
    Full(FullHarness),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FullHarness {
    harness: String,
    model: Option<String>,
    effort: Option<String>,
}

impl From<HarnessField> for HarnessChoice {
    fn from(field: HarnessField) -> Self {
        match field {
            HarnessField::Id(harness) => HarnessChoice { harness, model: None, effort: None },
            HarnessField::Full(f) => {
                HarnessChoice { harness: f.harness, model: f.model, effort: f.effort }
            }
        }
    }
}

impl From<HarnessField> for Lead {
    fn from(field: HarnessField) -> Self {
        match field {
            HarnessField::Id(id) if id == "self" => Lead::Itself,
            other => Lead::Agent(other.into()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dial {
    /// Every step waits for the person's Send.
    #[default]
    Propose,
    /// The lead sends within `bounds`.
    Bounds,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Route {
    Direct,
    Goal,
    Plan,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Agent panes working at once.
    #[serde(default = "two")]
    pub agents: u32,
    /// Steps in one item before it stops for the person.
    #[serde(default = "four")]
    pub steps_per_item: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { agents: two(), steps_per_item: four() }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    #[serde(default)]
    pub new_work: NewWork,
    /// Routes the lead may send without the person, in Bounds.
    #[serde(default)]
    pub send: Vec<Route>,
}

/// Who may start a work item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NewWork {
    #[default]
    Me,
    Lead,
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

fn home_repo() -> Vec<String> {
    vec![".".into()]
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

/// Whether a weave's or an agent's name is one: lowercase letters, digits
/// and `-`.
pub fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Where a lead's step goes: in front of the person, and why, or sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// `new_work`, `needs_me`, `steps_per_item`, `propose` or `bounds`.
    Staged(&'static str),
    /// `limits.agents` panes are working: it starts when one ends.
    Queued,
    Sent,
}

/// The person's bounds on a lead's step to `agent`, checked in order.
/// `item_steps` is how many steps the item has, none for a new item;
/// `working`, how many of the weave's agent panes are working.
pub fn gate(weave: &Weave, agent: &Agent, item_steps: Option<usize>, working: usize) -> Gate {
    let route = agent.route.unwrap_or(Route::Direct);
    if item_steps.is_none() && weave.bounds.new_work == NewWork::Me {
        Gate::Staged("new_work")
    } else if agent.needs_me {
        Gate::Staged("needs_me")
    } else if item_steps.is_some_and(|n| n >= weave.limits.steps_per_item as usize) {
        Gate::Staged("steps_per_item")
    } else if weave.dial == Dial::Propose {
        Gate::Staged("propose")
    } else if !weave.bounds.send.contains(&route) {
        Gate::Staged("bounds")
    } else if working >= weave.limits.agents as usize {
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
    /// Relative to the weave's folder: `weave.md`, `agents/builder.md`.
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
    weave_md: &str,
    agents: &[(&str, &str)],
    harnesses: &[&str],
) -> Result<Folder, Vec<Problem>> {
    let mut problems = Vec::new();
    let weave = parse::<Weave>("weave.md", weave_md, &mut problems).map(|(mut w, body, front)| {
        w.body = body;
        let at = |key| Some(key_line(&front, key));
        if w.name != name {
            problems.push(problem(
                "weave.md",
                at("name"),
                format!("name '{}' is not the folder's name '{name}'", w.name),
                format!("write name: {name}"),
            ));
        }
        if let Lead::Agent(h) = &w.lead
            && !harnesses.contains(&h.harness.as_str())
        {
            problems.push(unknown_harness("weave.md", at("lead"), "lead", &h.harness, harnesses));
        }
        w
    });
    let mut read_agents: Vec<Agent> = Vec::new();
    for (file_name, text) in agents {
        let file = format!("agents/{file_name}");
        let Some((mut agent, body, front)) = parse::<Agent>(&file, text, &mut problems) else {
            continue;
        };
        agent.body = body;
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
        if !harnesses.contains(&agent.harness.harness.as_str()) {
            let h = &agent.harness.harness;
            problems.push(unknown_harness(&file, at("harness"), "harness", h, harnesses));
        }
        read_agents.push(agent);
    }
    match weave {
        Some(weave) if problems.is_empty() => Ok(Folder { weave, agents: read_agents }),
        _ => Err(problems),
    }
}

fn problem(file: &str, line: Option<usize>, message: String, fix: String) -> Problem {
    Problem::new("reads", file, line, message, fix)
}

fn unknown_harness(
    file: &str,
    line: Option<usize>,
    key: &str,
    id: &str,
    known: &[&str],
) -> Problem {
    let message = format!("{key} '{id}' is not an installed harness");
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
            ("reviewer.md", fixture!("software-delivery/agents/reviewer.md")),
        ];
        (fixture!("software-delivery/weave.md"), agents)
    }

    fn only(problems: Vec<Problem>) -> Problem {
        assert_eq!(problems.len(), 1, "{problems:?}");
        problems.into_iter().next().unwrap()
    }

    #[test]
    fn the_software_delivery_template_reads() {
        let (weave_md, agents) = software_delivery();
        let folder = read("software-delivery", weave_md, &agents, &HARNESSES).unwrap();
        let w = &folder.weave;
        assert_eq!(
            w.lead,
            Lead::Agent(HarnessChoice { harness: "claude-code".into(), model: None, effort: None })
        );
        assert_eq!((w.dial, w.limits.agents, w.limits.steps_per_item), (Dial::Propose, 2, 4));
        assert_eq!(w.stall_after, Duration::from_secs(600));
        let board = Trigger::Watch { every: Duration::from_secs(600), watch: "tools/board".into() };
        assert_eq!(w.on, [board]);
        assert_eq!((w.bounds.new_work, w.bounds.send.len()), (NewWork::Me, 0));
        assert!(w.body.starts_with("\n# Purpose\n"), "{:?}", w.body);
        let names: Vec<&str> = folder.agents.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["builder", "reviewer"]);
        let builder = &folder.agents[0];
        assert_eq!(
            (builder.route, builder.repos.as_slice()),
            (Some(Route::Goal), &[".".to_string()][..])
        );
        assert!(builder.body.contains("branch of your own"));
    }

    #[test]
    fn the_research_template_reads_with_every_default() {
        let agents = [
            ("researcher.md", fixture!("research/agents/researcher.md")),
            ("checker.md", fixture!("research/agents/checker.md")),
        ];
        let folder = read("research", fixture!("research/weave.md"), &agents, &HARNESSES).unwrap();
        let w = &folder.weave;
        assert_eq!(
            (w.dial, w.limits.clone(), w.bounds.clone()),
            (Dial::Propose, Limits::default(), Bounds::default())
        );
        assert!(w.on.is_empty());
        assert_eq!(folder.agents[1].harness.harness, "codex");
    }

    #[test]
    fn a_missing_description_is_named_with_its_file_and_line() {
        let text = "---\nname: builder\nharness: claude-code\n---\nWork.\n";
        let (weave_md, _) = software_delivery();
        let p = only(
            read("software-delivery", weave_md, &[("builder.md", text)], &HARNESSES).unwrap_err(),
        );
        assert_eq!((p.file.as_str(), p.line), ("agents/builder.md", Some(2)));
        assert!(p.message.contains("description"), "{}", p.message);
    }

    #[test]
    fn a_repeated_name_is_named_with_its_file_and_line() {
        let (weave_md, mut agents) = software_delivery();
        let twin = "---\ndescription: Another builder\nname: builder\nharness: codex\n---\n";
        agents.push(("builder-2.md", twin));
        let p = only(read("software-delivery", weave_md, &agents, &HARNESSES).unwrap_err());
        assert_eq!((p.file.as_str(), p.line), ("agents/builder-2.md", Some(3)));
        assert!(p.message.contains("another agent's"), "{}", p.message);
    }

    #[test]
    fn an_unknown_lead_is_named_with_its_file_and_line() {
        let (weave_md, agents) = software_delivery();
        let weave_md = weave_md.replace("lead: claude-code", "lead: cursor");
        let p = only(read("software-delivery", &weave_md, &agents, &HARNESSES).unwrap_err());
        assert_eq!((p.file.as_str(), p.line), ("weave.md", Some(4)));
        assert!(p.message.contains("'cursor' is not an installed harness"), "{}", p.message);
        assert_eq!(p.fix, "write one of: claude-code, codex, grok, agy");
    }

    #[test]
    fn a_lead_of_self_and_a_full_harness_read() {
        let weave_md = "---\nname: w\ndescription: d\nlead: self\n---\n";
        let agent =
            "---\nname: a\ndescription: d\nharness: {harness: codex, model: gpt-6.1-terra}\n---\n";
        let folder = read("w", weave_md, &[("a.md", agent)], &HARNESSES).unwrap();
        assert_eq!(folder.weave.lead, Lead::Itself);
        assert_eq!(folder.agents[0].harness.model.as_deref(), Some("gpt-6.1-terra"));
    }

    #[test]
    fn a_wrong_field_value_or_duration_is_refused_on_its_line() {
        let cases = [
            ("dial: propose", "dial: sometimes", 5),
            ("stall_after: 10m", "stall_after: 30s", 9),
            ("  send: []", "  send: [anything]", 15),
            ("dial: propose", "dial: propose\ncolour: blue", 6),
        ];
        let (weave_md, agents) = software_delivery();
        for (from, to, line) in cases {
            let text = weave_md.replacen(from, to, 1);
            let p = only(read("software-delivery", &text, &agents, &HARNESSES).unwrap_err());
            assert_eq!((p.file.as_str(), p.line), ("weave.md", Some(line)), "{to}: {}", p.message);
        }
    }

    #[test]
    fn a_file_with_no_frontmatter_is_refused_on_its_first_line() {
        let p = only(read("w", "# Purpose\n", &[], &HARNESSES).unwrap_err());
        assert_eq!((p.file.as_str(), p.line), ("weave.md", Some(1)));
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
        let (weave_md, agents) = software_delivery();
        let folder = read("software-delivery", weave_md, &agents, &HARNESSES).unwrap();
        let mut w = folder.weave.clone();
        let mut builder = folder.agents[0].clone();
        // Bounds that send a goal, with the lead free to start work.
        (w.dial, w.bounds.new_work, w.bounds.send) =
            (Dial::Bounds, NewWork::Lead, vec![Route::Goal]);
        assert_eq!(gate(&w, &builder, None, 0), Gate::Sent, "within the bounds");
        assert_eq!(gate(&w, &builder, Some(3), 0), Gate::Sent, "a step under the limit");

        w.bounds.new_work = NewWork::Me;
        assert_eq!(
            gate(&w, &builder, None, 0),
            Gate::Staged("new_work"),
            "1: new work is the person's"
        );
        assert_eq!(gate(&w, &builder, Some(1), 0), Gate::Sent, "a later step is not new work");
        builder.needs_me = true;
        assert_eq!(gate(&w, &builder, Some(1), 0), Gate::Staged("needs_me"), "2");
        builder.needs_me = false;
        assert_eq!(
            gate(&w, &builder, Some(4), 0),
            Gate::Staged("steps_per_item"),
            "3: four steps already"
        );
        w.dial = Dial::Propose;
        assert_eq!(gate(&w, &builder, Some(1), 0), Gate::Staged("propose"), "4");
        w.dial = Dial::Bounds;
        builder.route = Some(Route::Plan);
        assert_eq!(
            gate(&w, &builder, Some(1), 0),
            Gate::Staged("bounds"),
            "5: plan is not in send"
        );
        builder.route = None;
        assert_eq!(gate(&w, &builder, Some(1), 0), Gate::Staged("bounds"), "5: no route is direct");
        builder.route = Some(Route::Goal);
        assert_eq!(gate(&w, &builder, Some(1), 2), Gate::Queued, "6: two of two working");
        assert_eq!(gate(&w, &builder, Some(1), 1), Gate::Sent, "7");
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
