//! What the person changes of a team before Save: its settings, an agent's
//! three blocks, each turned into the file's new text (what they did not
//! change stays as the file has it); and New team's three steps.

use serde_json::{Value, json};

use crate::text_field::{Shape, TextField};

/// What New team starts from: the templates Weft installed, as the project's
/// open said them, then a team of one agent.
pub fn templates(installed: &[String]) -> Vec<String> {
    installed.iter().filter(|t| *t != "self").cloned().chain(["self".to_string()]).collect()
}

/// The text fields of a team's screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TeamField {
    /// A NEEDS YOU row's words: a step's, edited, or a plan's change.
    Row,
    /// What the team or an agent does.
    Does,
    /// An agent's prompt.
    Prompt,
    /// What an agent hands back.
    Expect,
    /// A skill, a tool, an MCP server or a trigger's words, being added.
    Add,
    /// Where an agent works.
    Repo,
    /// A file's whole text, behind Edit files.
    File,
    /// New team ①: what it should do.
    Describe,
    /// New team ②: a change, in the person's words.
    Say,
}

/// Each of the team's text fields.
pub struct Fields {
    pub row: TextField,
    pub does: TextField,
    pub prompt: TextField,
    pub expect: TextField,
    pub add: TextField,
    pub repo: TextField,
    pub file: TextField,
    pub describe: TextField,
    pub say: TextField,
}

impl Default for Fields {
    fn default() -> Self {
        Fields {
            row: TextField::new(Shape::Area),
            does: TextField::new(Shape::Line),
            prompt: TextField::new(Shape::Area),
            expect: TextField::new(Shape::Area),
            add: TextField::new(Shape::Line),
            repo: TextField::new(Shape::Line),
            file: TextField::new(Shape::Area),
            describe: TextField::new(Shape::Area),
            say: TextField::new(Shape::Line),
        }
    }
}

impl Fields {
    pub fn get_mut(&mut self, which: TeamField) -> &mut TextField {
        match which {
            TeamField::Row => &mut self.row,
            TeamField::Does => &mut self.does,
            TeamField::Prompt => &mut self.prompt,
            TeamField::Expect => &mut self.expect,
            TeamField::Add => &mut self.add,
            TeamField::Repo => &mut self.repo,
            TeamField::File => &mut self.file,
            TeamField::Describe => &mut self.describe,
            TeamField::Say => &mut self.say,
        }
    }

    /// A field holding `text`, its cursor at its end.
    pub fn fill(&mut self, which: TeamField, text: &str) {
        let shape = match which {
            TeamField::Does | TeamField::Add | TeamField::Repo | TeamField::Say => Shape::Line,
            _ => Shape::Area,
        };
        let mut f = TextField::new(shape);
        f.paste(text);
        *self.get_mut(which) = f;
    }
}

/// Why the last Save wrote nothing: the file changed since it was read (its
/// text now, which the next Save goes onto), or the folder would not read.
#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    Stale { text: String },
    Check { problems: Vec<Value> },
    Other(String),
}

/// A file of the team as it was read: its path in the folder, its text and
/// the hash a Save names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub file: String,
    pub text: String,
    pub base: Option<String>,
}

impl Read {
    /// The file `file` as the team's view holds it.
    pub fn of(view: &Value, file: &str) -> Option<Read> {
        let f = view["files"].as_array()?.iter().find(|f| f["file"] == file)?;
        Some(Read {
            file: file.to_string(),
            text: f["text"].as_str()?.to_string(),
            base: f["hash"].as_str().map(str::to_string),
        })
    }
}

fn opt(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

fn names(v: &Value) -> Vec<String> {
    let list = v.as_array().into_iter().flatten();
    list.filter_map(|x| x.as_str().map(str::to_string)).collect()
}

/// A trigger as the folder writes it, without what the daemon adds.
fn trigger(t: &Value) -> Value {
    let mut out = serde_json::Map::new();
    for key in ["watch", "every", "say"] {
        if let Some(v) = t.get(key).filter(|v| !v.is_null()) {
            out.insert(key.to_string(), v.clone());
        }
    }
    Value::Object(out)
}

/// Team settings, as they read or as the person has them.
#[derive(Debug, Clone, PartialEq)]
pub struct TeamSettings {
    pub each_step: bool,
    pub on: Vec<Value>,
    pub harness: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub starts_work: bool,
    pub agents_at_once: u64,
    pub steps_per_item: u64,
    pub silent_after: String,
}

/// Team settings before Save: as they read, and as the person has them.
#[derive(Debug, Clone, PartialEq)]
pub struct TeamDraft {
    pub read: Read,
    pub does: String,
    pub then: TeamSettings,
    pub now: TeamSettings,
}

impl TeamDraft {
    pub fn of(view: &Value) -> Option<TeamDraft> {
        let t = &view["team"];
        if t.is_null() {
            return None;
        }
        let l = &t["limits"];
        let then = TeamSettings {
            each_step: t["you_decide"] != "within_limits",
            on: t["on"].as_array().into_iter().flatten().map(trigger).collect(),
            harness: opt(&t["defaults"]["harness"]),
            model: opt(&t["defaults"]["model"]),
            effort: opt(&t["defaults"]["effort"]),
            starts_work: t["starts_work"].as_bool().unwrap_or(false),
            agents_at_once: l["agents_at_once"].as_u64().unwrap_or(2),
            steps_per_item: l["steps_per_item"].as_u64().unwrap_or(4),
            silent_after: l["silent_after"].as_str().unwrap_or("10m").to_string(),
        };
        Some(TeamDraft {
            read: Read::of(view, "team.md")?,
            does: t["does"].as_str().unwrap_or_default().to_string(),
            now: then.clone(),
            then,
        })
    }

    /// What changed, as the keys of `team.md` to set or take out.
    pub fn sets(&self, does: &str) -> Vec<(&'static str, Option<Value>)> {
        let (now, then) = (&self.now, &self.then);
        let mut sets = Vec::new();
        if does.trim() != self.does {
            sets.push(("does", Some(json!(does.trim()))));
        }
        if now.each_step != then.each_step {
            let v = if now.each_step { "each_step" } else { "within_limits" };
            sets.push(("you_decide", Some(json!(v))));
        }
        if now.starts_work != then.starts_work {
            sets.push(("starts_work", Some(json!(now.starts_work))));
        }
        if now.on != then.on {
            sets.push(("on", (!now.on.is_empty()).then(|| json!(now.on))));
        }
        let text = |v: &Option<String>| v.as_ref().map(|s| json!(s));
        for (key, n, t) in [
            ("defaults.harness", &now.harness, &then.harness),
            ("defaults.model", &now.model, &then.model),
            ("defaults.effort", &now.effort, &then.effort),
        ] {
            if n != t {
                sets.push((key, text(n)));
            }
        }
        if now.agents_at_once != then.agents_at_once {
            sets.push(("limits.agents_at_once", Some(json!(now.agents_at_once))));
        }
        if now.steps_per_item != then.steps_per_item {
            sets.push(("limits.steps_per_item", Some(json!(now.steps_per_item))));
        }
        if now.silent_after != then.silent_after {
            sets.push(("limits.silent_after", Some(json!(now.silent_after))));
        }
        sets
    }

    /// `team.md` as Save writes it.
    pub fn text(&self, does: &str) -> Option<String> {
        weft_core::weave::edit(&self.read.text, &self.sets(does), None)
    }
}

/// An agent's settings, as they read or as the person has them.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentSettings {
    pub skills: Vec<String>,
    pub tools: Vec<String>,
    pub mcp: Vec<String>,
    pub harness: String,
    pub needs_me: bool,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub route: Option<String>,
    pub repos: Vec<String>,
}

/// An agent before Save: as it read, and as the person has it.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentDraft {
    pub read: Read,
    pub name: String,
    pub lead: bool,
    pub does: String,
    pub expect: String,
    pub body: String,
    pub then: AgentSettings,
    pub now: AgentSettings,
}

impl AgentDraft {
    pub fn of(view: &Value, agent: &str) -> Option<AgentDraft> {
        let a = view["agents"].as_array()?.iter().find(|a| a["name"] == agent)?;
        let e = &a["execution"];
        let then = AgentSettings {
            skills: names(&a["input"]["skills"]),
            tools: names(&a["input"]["tools"]),
            mcp: names(&a["input"]["mcp"]),
            harness: e["harness"].as_str().unwrap_or_default().to_string(),
            needs_me: e["needs_me"].as_bool().unwrap_or(false),
            model: opt(&e["model"]),
            effort: opt(&e["effort"]),
            route: opt(&e["route"]),
            repos: names(&e["repos"]),
        };
        Some(AgentDraft {
            read: Read::of(view, a["file"].as_str()?)?,
            name: agent.to_string(),
            lead: a["role"] == "lead",
            does: a["does"].as_str().unwrap_or_default().to_string(),
            expect: a["output"]["expect"].as_str().unwrap_or_default().to_string(),
            body: a["body"].as_str().unwrap_or_default().trim().to_string(),
            now: then.clone(),
            then,
        })
    }

    /// What changed, as the keys of the agent's file to set or take out.
    pub fn sets(&self, does: &str, expect: &str) -> Vec<(&'static str, Option<Value>)> {
        let (now, then) = (&self.now, &self.then);
        let mut sets = Vec::new();
        if does.trim() != self.does {
            sets.push(("does", Some(json!(does.trim()))));
        }
        if expect.trim() != self.expect {
            sets.push(("output.expect", Some(json!(expect.trim()))));
        }
        for (key, n, t) in [
            ("input.skills", &now.skills, &then.skills),
            ("input.tools", &now.tools, &then.tools),
            ("input.mcp", &now.mcp, &then.mcp),
        ] {
            if n != t {
                sets.push((key, Some(json!(n))));
            }
        }
        if now.harness != then.harness {
            sets.push(("execution.harness", Some(json!(now.harness))));
        }
        let text = |v: &Option<String>| v.as_ref().map(|s| json!(s));
        for (key, n, t) in [
            ("execution.model", &now.model, &then.model),
            ("execution.effort", &now.effort, &then.effort),
            ("execution.route", &now.route, &then.route),
        ] {
            if n != t {
                sets.push((key, text(n)));
            }
        }
        if now.needs_me != then.needs_me {
            sets.push(("execution.needs_me", Some(json!(now.needs_me))));
        }
        if now.repos != then.repos {
            sets.push(("execution.repos", Some(json!(now.repos))));
        }
        sets
    }

    /// The agent's file as Save writes it; its prompt only when it changed.
    pub fn text(&self, does: &str, prompt: &str, expect: &str) -> Option<String> {
        let body = (prompt.trim() != self.body).then_some(prompt);
        weft_core::weave::edit(&self.read.text, &self.sets(does, expect), body)
    }
}

/// A new team's name, from its template or the person's words: lowercase
/// words and `-`, and not one the project has.
pub fn new_name(words: &str, template: Option<&str>, taken: &[String]) -> String {
    const SMALL: [&str; 16] = [
        "a", "an", "and", "the", "to", "of", "on", "in", "for", "my", "our", "me", "i", "it",
        "each", "every",
    ];
    let base = match template {
        Some(t) if t != "self" => t.rsplit('-').next().unwrap_or(t).to_string(),
        _ => {
            let picked: Vec<String> = words
                .split(|c: char| !c.is_ascii_alphanumeric())
                .map(str::to_ascii_lowercase)
                .filter(|w| !w.is_empty() && !SMALL.contains(&w.as_str()))
                .take(2)
                .collect();
            if picked.is_empty() { "team".to_string() } else { picked.join("-") }
        }
    };
    let mut name = base.clone();
    let mut n = 1;
    while taken.contains(&name) {
        n += 1;
        name = format!("{base}-{n}");
    }
    name
}

/// Where New team is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewTeam {
    /// 1, 2 or 3.
    pub step: u8,
    /// The template picked; `self` for one agent; none: the person's words.
    pub template: Option<String>,
    /// The team's name, once its folder is written.
    pub name: Option<String>,
    /// What the last check found, once it answered.
    pub problems: Option<Vec<Value>>,
    /// The trial round: started, then its answer.
    pub trial: Option<Result<Value, String>>,
    pub each_step: bool,
    /// The person's own agent that writes the team, by its pane.
    pub writer: Option<u32>,
    /// Words for the writer, typed once it has started.
    pub to_say: Option<String>,
    /// Why the last step did not go.
    pub failed: Option<String>,
    /// A team that is there already, changed: it has no ①.
    pub existing: bool,
}

/// What the team's screens hold besides the daemon's view.
#[derive(Default)]
pub struct TeamUi {
    /// The NEEDS YOU row whose field is open, and the act it does.
    pub open: Option<(String, crate::team::RowAct)>,
    /// The proposal whose change is shown.
    pub shown: Option<String>,
    pub team: Option<TeamDraft>,
    pub agent: Option<AgentDraft>,
    /// The pick whose choices are open.
    pub choice: Option<String>,
    /// The list being added to: `skills`, `tools`, `mcp`, or `on`.
    pub adding: Option<String>,
    /// The prompt is being edited.
    pub prompt_open: bool,
    /// Where it works is being changed.
    pub repo_open: bool,
    /// A file's whole text is open, behind Edit files.
    pub file: Option<Read>,
    /// A Save is on its way.
    pub saving: bool,
    pub refused: Option<Refused>,
    pub new: Option<NewTeam>,
    pub fields: Fields,
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEAM_MD: &str = "---\nname: delivery\ndoes: Takes issues from a board\nyou_decide: each_step\non:\n  - watch: tools/board\n    every: 10m\ndefaults:\n  harness: claude-code\n---\n\nKeep delivery moving.\n";
    const BUILDER_MD: &str = "---\nname: builder\ndoes: Ships one work item\nexecution:\n  route: goal\noutput:\n  expect: A branch in DEV\n---\n\nWork on a branch.\n";

    fn view() -> Value {
        json!({
            "weave": "delivery",
            "files": [{"file": "team.md", "text": TEAM_MD, "hash": "h1"},
                      {"file": "agents/builder.md", "text": BUILDER_MD, "hash": "h2"}],
            "team": {"does": "Takes issues from a board", "you_decide": "each_step", "starts_work": false,
                     "on": [{"watch": "tools/board", "every": "10m", "next": 5}],
                     "defaults": {"harness": "claude-code", "model": null, "effort": null, "skills": null},
                     "limits": {"agents_at_once": 2, "steps_per_item": 4, "silent_after": "10m"}},
            "agents": [{"name": "builder", "role": null, "does": "Ships one work item", "file": "agents/builder.md",
                        "input": {"skills": ["write-tests"], "tools": [], "mcp": []},
                        "execution": {"harness": "claude-code", "model": null, "effort": null, "route": "goal",
                                      "repos": ["."], "needs_me": false},
                        "output": {"expect": "A branch in DEV"}, "body": "\nWork on a branch.\n"}]
        })
    }

    #[test]
    fn team_settings_save_only_what_changed() {
        let mut d = TeamDraft::of(&view()).unwrap();
        assert_eq!(d.read.base.as_deref(), Some("h1"));
        assert!(d.sets("Takes issues from a board").is_empty(), "nothing changed, nothing set");
        d.now.each_step = false;
        d.now.agents_at_once = 3;
        d.now.on[0]["every"] = json!("30m");
        d.now.on.push(json!({"every": "1d", "say": "Look again."}));
        let text = d.text("Fixes the bugs on our board").unwrap();
        let read = weft_core::weave::read(
            "delivery",
            &text,
            &[("builder.md", BUILDER_MD)],
            &["claude-code"],
        );
        let team = read.unwrap().team;
        assert_eq!(team.does, "Fixes the bugs on our board");
        assert_eq!(team.you_decide, weft_core::weave::YouDecide::WithinLimits);
        assert_eq!(team.limits.agents_at_once, 3);
        assert_eq!(team.on.len(), 2);
        assert_eq!(team.body.trim(), "Keep delivery moving.");
        assert_eq!(team.defaults.harness.as_deref(), Some("claude-code"));
    }

    #[test]
    fn an_agents_save_writes_its_blocks_and_never_the_teams_defaults() {
        let mut d = AgentDraft::of(&view(), "builder").unwrap();
        assert!(d.sets("Ships one work item", "A branch in DEV").is_empty());
        let unchanged =
            d.text("Ships one work item", "Work on a branch.", "A branch in DEV").unwrap();
        assert!(
            !unchanged.contains("harness"),
            "the team's harness stays the team's:\n{unchanged}"
        );
        d.now.skills.push("deploy-dev".into());
        d.now.needs_me = true;
        d.now.route = None;
        let text = d.text("Ships one work item", "Plan first.", "A branch merged in DEV").unwrap();
        let read = weft_core::weave::read(
            "delivery",
            TEAM_MD,
            &[
                ("builder.md", &text),
                ("lead.md", "---\nname: lead\nrole: lead\ndoes: d\noutput:\n  expect: e\n---\n"),
            ],
            &["claude-code"],
        );
        let folder = read.unwrap();
        let b = folder.agents.iter().find(|a| a.name == "builder").unwrap();
        assert_eq!(b.input.skills, ["write-tests", "deploy-dev"]);
        assert!(b.execution.needs_me);
        assert_eq!(b.execution.route, None);
        assert_eq!(b.output.expect, "A branch merged in DEV");
        assert_eq!(b.body.trim(), "Plan first.");
    }

    #[test]
    fn a_new_teams_name_comes_from_its_template_or_its_words() {
        let taken = vec!["delivery".to_string()];
        assert_eq!(new_name("", Some("software-delivery"), &taken), "delivery-2");
        assert_eq!(new_name("", Some("research"), &taken), "research");
        assert_eq!(new_name("Fix the bugs assigned to me", None, &taken), "fix-bugs");
        assert_eq!(new_name("Draft the notes each day", Some("self"), &taken), "draft-notes");
        assert_eq!(new_name("", None, &taken), "team");
    }
}
