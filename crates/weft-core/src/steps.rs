//! The four steps a person can pick for one message, and what each sends: a
//! command of the agent's app before their words, and rules under them. The
//! commands are each harness file's, the rules fab7's, and the person changes
//! both in Settings. Their words are never changed.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::harness::Harnesses;
use crate::words::word;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Brainstorm,
    Plan,
    Implement,
    Review,
}

/// Around the ring from its top, and as Settings lists them.
pub const STEPS: [Step; 4] = [Step::Brainstorm, Step::Plan, Step::Implement, Step::Review];

impl Step {
    /// As settings and files name it.
    pub fn id(self) -> &'static str {
        match self {
            Step::Brainstorm => "brainstorm",
            Step::Plan => "plan",
            Step::Implement => "implement",
            Step::Review => "review",
        }
    }

    pub fn of(id: &str) -> Option<Self> {
        STEPS.into_iter().find(|s| s.id() == id)
    }

    /// As a person reads it.
    pub fn name(self) -> &'static str {
        match self {
            Step::Brainstorm => word("steps.brainstorm"),
            Step::Plan => word("steps.plan"),
            Step::Implement => word("steps.implement"),
            Step::Review => word("steps.review"),
        }
    }
}

/// A harness file's `[steps]`: its app's command for each step.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Commands {
    pub commands: BTreeMap<Step, String>,
    /// A rule that goes with a step's own command, and with no other.
    pub adds: BTreeMap<Step, String>,
    /// The only commands the app takes with no terminal; empty: it takes any.
    pub only: Vec<String>,
    /// The most characters a command takes after it.
    pub most: BTreeMap<String, usize>,
}

/// The rules fab7 ships for each step.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules(BTreeMap<Step, Vec<String>>);

impl Rules {
    /// The rules of `steps.toml`; none where it does not read.
    pub fn read(text: &str) -> Self {
        #[derive(Deserialize)]
        struct Of {
            rules: Vec<String>,
        }
        let read: BTreeMap<Step, Of> = toml::from_str(text).unwrap_or_default();
        Rules(read.into_iter().map(|(step, of)| (step, of.rules)).collect())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub text: String,
    pub on: bool,
}

/// What the person changed of a step.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changed {
    /// All of its rules, once one was changed.
    pub rules: Option<Vec<Rule>>,
    /// By harness.
    pub commands: BTreeMap<String, String>,
}

/// A step as Settings shows it and as a message is sent with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Set {
    pub step: Step,
    pub rules: Vec<Rule>,
    /// By harness.
    pub commands: BTreeMap<String, Command>,
    /// The person changed something of it.
    pub changed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Command {
    /// Empty: the step sends its rules alone.
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adds: Option<String>,
    /// The commands the app takes, when this is not one of them: it reads it
    /// as words.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub only: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub most: Option<usize>,
}

/// The steps of what `config.get` answers.
pub fn of_config(config: &serde_json::Value) -> Vec<Set> {
    serde_json::from_value(config["steps"].clone()).unwrap_or_default()
}

/// The four steps as they stand: what is shipped, with the person's changes.
pub fn sets(harnesses: &Harnesses, shipped: &Rules, config: &Config) -> Vec<Set> {
    let set = |step| {
        let changed = config.step(step);
        let rule = |text: &String| Rule { text: text.clone(), on: true };
        let own = changed.and_then(|c| c.rules.clone());
        let rules = shipped.0.get(&step).into_iter().flatten();
        let commands = harnesses.iter().map(|h| {
            let its = h.steps.commands.get(&step).map(String::as_str).unwrap_or_default();
            let own = changed.and_then(|c| c.commands.get(&h.name)).map(String::as_str);
            let command = own.unwrap_or(its);
            let taken = h.steps.only.is_empty() || h.steps.only.iter().any(|c| c == command);
            let set = Command {
                command: command.into(),
                adds: h.steps.adds.get(&step).filter(|_| command == its).cloned(),
                only: match taken || command.is_empty() {
                    true => Vec::new(),
                    false => h.steps.only.clone(),
                },
                most: h.steps.most.get(command).copied(),
            };
            (h.name.clone(), set)
        });
        Set {
            step,
            rules: own.unwrap_or_else(|| rules.map(rule).collect()),
            commands: commands.collect(),
            changed: changed.is_some_and(|c| *c != Changed::default()),
        }
    };
    STEPS.map(set).into()
}

impl Set {
    /// What goes with a message to this harness: the rules that are on, after
    /// the one its command needs.
    pub fn sent(&self, harness: &str) -> Stepped {
        let command = self.commands.get(harness).cloned().unwrap_or_default();
        let on = self.rules.iter().filter(|r| r.on).map(|r| r.text.clone());
        Stepped {
            step: self.step,
            command: command.command,
            rules: command.adds.into_iter().chain(on).collect(),
        }
    }

    /// How many characters the command would get, and the most it takes, for
    /// a message that is too long for it.
    pub fn too_long(&self, harness: &str, words: &str) -> Option<(usize, usize)> {
        let most = self.commands.get(harness)?.most?;
        let has = self.sent(harness).after_command(words).chars().count();
        (has > most).then_some((has, most))
    }
}

/// What Weft sent with a message of the person's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stepped {
    pub step: Step,
    pub command: String,
    pub rules: Vec<String>,
}

impl Stepped {
    /// All that its app gets: the command and the words, an empty line, and
    /// the rules.
    pub fn whole(&self, words: &str) -> String {
        match self.command.as_str() {
            "" => self.after_command(words),
            command => format!("{command} {}", self.after_command(words)),
        }
    }

    fn after_command(&self, words: &str) -> String {
        match self.rules.is_empty() {
            true => words.into(),
            false => format!("{words}\n\n{}", self.rules.join("\n")),
        }
    }
}

/// A message that was sent with a step, as Weft keeps it: no app's record
/// tells the person's words from the rules under them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    pub words: String,
    #[serde(flatten)]
    pub sent: Stepped,
}

impl Said {
    /// The one of `said` that an app's record has as `text`: whole, or
    /// without the command, and its lines perhaps run together.
    pub fn of<'a>(text: &str, said: &'a [Said]) -> Option<&'a Said> {
        let plain = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
        let text = plain(text);
        said.iter().rev().find(|s| {
            text == plain(&s.sent.whole(&s.words)) || text == plain(&s.sent.after_command(&s.words))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::fixture;

    fn all() -> Harnesses {
        let files = ["claude-code", "codex", "grok", "antigravity"]
            .map(|n| (n.to_string(), fixture::text(n).to_string()));
        Harnesses::read(files.to_vec()).0
    }

    fn shipped() -> Rules {
        Rules::read(include_str!("../tests/fixtures/steps.toml"))
    }

    fn sets_of(config: &str) -> Vec<Set> {
        sets(&all(), &shipped(), &crate::config::read(config, &all()))
    }

    const APPS: [&str; 4] = ["claude-code", "codex", "grok", "antigravity"];

    /// The exact text of each step for each app.
    #[test]
    fn each_step_sends_its_apps_command_the_words_and_the_rules() {
        let commands = [
            ["", "", "", "/grill-me"],
            ["/plan", "/plan", "/plan", "/plan"],
            ["/goal", "/goal", "/goal", "/goal"],
            ["/code-review", "/review", "/code-review", ""],
        ];
        let rules = [
            "Change no file.\nAsk me first where a wrong guess would be costly.\n\
             Look for what would prove you wrong, and say what you found.",
            "Once I approve the plan, write it to plans/<name>/plan.md and stop. Building it is a \
             later request.\nSay for each step what done means, as a check that can be run.\n\
             Start from the simplest version that works end to end, and grow it.",
            "Do one step at a time.\nShow each check as it runs, with its result.\n\
             When a check fails, fix the code, never the check.",
            "Report only. Change no file.\nSay first what makes the result wrong.\nLeave out style.",
        ];
        for (set, (commands, rules)) in sets_of("").iter().zip(commands.iter().zip(rules)) {
            for (app, command) in APPS.iter().zip(commands) {
                let before = if command.is_empty() { String::new() } else { format!("{command} ") };
                let its = match (set.step, *app) {
                    (Step::Review, "codex") => {
                        "Review the changes that are not committed, unless I name something else.\n"
                    }
                    (Step::Implement, "claude-code") => {
                        "Planning is over: change what the work needs.\n"
                    }
                    _ => "",
                };
                assert_eq!(
                    set.sent(app).whole("Fix the login.\nThen /plan it."),
                    format!("{before}Fix the login.\nThen /plan it.\n\n{its}{rules}"),
                    "{:?} {app}",
                    set.step
                );
            }
        }
    }

    #[test]
    fn the_persons_changes_stand_and_a_step_may_send_the_words_alone() {
        let sets = sets_of(
            "[steps.review]\nrules = [{ text = \"Be brief.\", on = true }, { text = \"No.\", on = false }]\n\
             commands = { codex = \"/deep\", grok = \"\" }\n\
             [steps.brainstorm]\nrules = []\n",
        );
        let review = &sets[3];
        assert!(review.changed && !sets[1].changed);
        assert_eq!(review.sent("claude-code").whole("It"), "/code-review It\n\nBe brief.");
        // The rule its own command needs goes with that command.
        assert_eq!(review.sent("codex").whole("It"), "/deep It\n\nBe brief.");
        assert_eq!(review.commands["codex"].only, ["/plan", "/goal", "/review"]);
        assert!(review.commands["claude-code"].only.is_empty());
        assert_eq!(review.sent("grok").whole("It"), "It\n\nBe brief.");
        assert_eq!(sets[0].sent("codex").whole("It"), "It");
    }

    #[test]
    fn a_goal_says_what_it_would_get_when_that_is_too_much() {
        let sets = sets_of("");
        let (plan, goal) = (&sets[1], &sets[2]);
        for app in ["claude-code", "codex"] {
            let rules = goal.sent(app).after_command("").chars().count();
            let fits = "é".repeat(4000 - rules);
            assert_eq!(goal.too_long(app, &fits), None);
            assert_eq!(goal.too_long(app, &format!("{fits}é")), Some((4001, 4000)));
        }
        assert_eq!(goal.too_long("grok", &"é".repeat(9000)), None);
        assert_eq!(plan.too_long("codex", &"é".repeat(9000)), None);
    }

    #[test]
    fn an_apps_record_of_a_step_gives_the_words_back() {
        let sent = sets_of("")[3].sent("claude-code");
        let said = [Said { words: "The login,\nplease".into(), sent: sent.clone() }];
        let whole = sent.whole("The login,\nplease");
        let words = |text: &str| Said::of(text, &said).map(|s| s.words.as_str());
        assert_eq!(words(&whole), Some("The login,\nplease"));
        assert_eq!(words(whole.strip_prefix("/code-review ").unwrap()), Some("The login,\nplease"));
        assert_eq!(words(&whole.replace('\n', " ")), Some("The login,\nplease"));
        assert_eq!(words("The login, please"), None, "said again with no step");
    }
}
