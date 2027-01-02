//! A harness file's `[headless]`: how the harness runs a session with no
//! terminal, and the protocol it then speaks on its standard input and output.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::conversation::Conversation;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Headless {
    pub speaks: Speaks,
    /// The words after the program.
    pub command: Vec<String>,
    /// The words before a recorded session's id, for a harness that goes on
    /// with one by its command line. Without them the protocol asks for it.
    #[serde(default)]
    pub resume: Vec<String>,
    /// The words its own terminal takes to hold a session alone, when it would
    /// share it otherwise.
    #[serde(default)]
    pub terminal: Vec<String>,
    /// How its own protocol names a question to the person: a tool, or a
    /// request beside the protocol's.
    #[serde(default)]
    pub question: Option<String>,
    /// What a request for permission holds, by the keys of its input.
    #[serde(default)]
    pub request: Request,
    /// A no to a request ends its turn, and a prompt that reaches it before
    /// that end is lost.
    #[serde(default)]
    pub no_ends_turn: bool,
    /// Where a request names the subagent's session it comes from, when that
    /// is not where the protocol says: a JSON pointer into its parameters.
    #[serde(default)]
    pub child: Option<String>,
    /// How it says which prompts it holds, beside the protocol.
    #[serde(default)]
    pub queue: Option<Queue>,
    /// Where a call names its tool, when that is not where the protocol says:
    /// a JSON pointer into the call.
    #[serde(default)]
    pub tool: Option<String>,
    /// What a person calls a tool its protocol names otherwise.
    #[serde(default)]
    pub tools: std::collections::BTreeMap<String, String>,
    /// How it says that a subagent began its work or ended it, beside the
    /// protocol.
    #[serde(default)]
    pub subagents: Option<Subagents>,
    /// The tool whose call starts a subagent, for a harness that says nothing
    /// more of one: its turn holds the subagent's work.
    #[serde(default)]
    pub delegates: Option<Delegates>,
    /// The tool an agent sets a timer or a schedule with, for a harness that
    /// says nothing more of one than the call.
    #[serde(default)]
    pub wakes: Option<Wakes>,
    /// Its hook that lists every schedule with its next time, for a harness
    /// that answers a hook over its protocol.
    #[serde(default)]
    pub schedules: Option<Schedules>,
    /// The tool it keeps its list of steps with, for a harness that does not
    /// tell the list as its protocol does.
    #[serde(default)]
    pub list: Option<OwnList>,
    /// Where it says how full the conversation is, for a harness that does not
    /// tell it as its protocol does.
    #[serde(default)]
    pub context: Option<Fill>,
    /// How it says that a command was left running or is done, beside the
    /// protocol.
    #[serde(default)]
    pub left: Option<Left>,
    /// How it says that a turn is over, beside the protocol: the only word of
    /// one it began itself, as when a subagent's end wakes it.
    #[serde(default)]
    pub own_turn: Option<OwnTurn>,
    /// Where the person's settings name their model, for a harness that starts
    /// a session with no terminal on another one.
    #[serde(default)]
    pub own_model: Option<OwnModel>,
    /// Its mode that plans and changes nothing. Weft sets it for a typed
    /// `/plan`.
    #[serde(default)]
    pub plan_mode: Option<String>,
    /// It takes a typed `/plan` itself with no terminal.
    #[serde(default)]
    pub plan_typed: bool,
    /// The tool whose request for permission asks the person to approve a
    /// plan, or a request beside the protocol's that asks it: a decision of
    /// theirs, whatever they allow without asking.
    #[serde(default)]
    pub plan_ready: Option<String>,
    /// Where that request has the plan itself, and what else is in it.
    #[serde(default)]
    pub plan: Option<Plan>,
    /// Where its first answer names who is signed in, for a harness that says
    /// it there: a JSON pointer, null when nobody is.
    #[serde(default)]
    pub signed_in: Option<String>,
    /// Where it lists its models with no session opened, for a harness whose
    /// protocol has no request for it.
    #[serde(default)]
    pub lists: Option<Lists>,
    /// How it tells a session's past, for a harness whose own record does not
    /// say all of it.
    #[serde(default)]
    pub replay: Option<Replay>,
}

/// A recorded session it says again on its protocol, message by message, as
/// it was said first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replay {
    /// What is true in a message of the past: a JSON pointer.
    pub marked: String,
    /// How such a message reads.
    pub read: Conversation,
}

impl Replay {
    /// Whether this message is of the past.
    pub fn marks(&self, message: &Value) -> bool {
        message.pointer(&self.marked) == Some(&Value::Bool(true))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// The command it would run, when it would run one.
    #[serde(default)]
    pub command: Option<String>,
    /// What is only said of it, and may be said otherwise each time.
    #[serde(default)]
    pub about: Vec<String>,
    /// The folder it would run in.
    #[serde(default)]
    pub folder: Option<String>,
}

impl Request {
    /// The command that this input asks to run.
    pub fn command<'a>(&self, input: &'a Value) -> Option<&'a str> {
        input.get(self.command.as_ref()?)?.as_str()
    }

    /// What a yes to this input allows: all of it but what is said of it.
    pub fn allows(&self, input: &Value) -> Value {
        let mut input = input.clone();
        if let Some(fields) = input.as_object_mut() {
            fields.retain(|key, _| !self.about.contains(key));
        }
        input
    }

    /// The folder a command would run in, when it is not `folder`.
    pub fn elsewhere(&self, input: &Value, folder: &std::path::Path) -> Option<String> {
        let at = input.get(self.folder.as_ref()?)?;
        let at = at.as_str().map_or_else(|| at.to_string(), str::to_string);
        (std::path::Path::new(&at) != folder).then_some(at)
    }

    /// What a yes to this input allows besides its command and its folder.
    pub fn also(&self, input: &Value) -> serde_json::Map<String, Value> {
        let Value::Object(mut fields) = self.allows(input) else { return Default::default() };
        let said = [&self.command, &self.folder];
        fields.retain(|key, _| !said.iter().any(|s| s.as_ref() == Some(key)));
        fields
    }
}

/// What a request for the person's yes to a plan has in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// The plan, in Markdown.
    pub text: String,
    /// What is only said of it, and allows nothing.
    #[serde(default)]
    pub about: Vec<String>,
    /// The fields its harness writes above a plan.
    #[serde(default)]
    pub fields: Vec<String>,
}

impl Plan {
    /// The plan without its harness's own fields above it. With any other
    /// there, all of it is the plan.
    fn said<'a>(&self, input: &'a Value) -> &'a str {
        let text = input[&self.text].as_str().unwrap_or_default().trim();
        let Some((above, plan)) = text.strip_prefix("---\n").and_then(|t| t.split_once("\n---\n"))
        else {
            return text;
        };
        let known = above.lines().all(|l| {
            l.starts_with(' ')
                || l.split_once(':').is_some_and(|(k, _)| self.fields.iter().any(|f| f == k))
        });
        if known { plan.trim() } else { text }
    }
}

/// A setting in a file of the harness's configuration folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnModel {
    pub file: String,
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Lists {
    /// The words after the program that print them, a model at one effort a
    /// line: its id and its name in columns, as `two-high` and `Two (High)`.
    /// Its `efforts` are from the lowest; another word there is the model's.
    Printed { command: Vec<String>, efforts: Vec<String> },
    /// Told by a session alone: one with nothing said in it, and `forget` is
    /// the words before its id that delete it.
    InSession { forget: Vec<String> },
}

/// A message that lists the prompts a harness holds, by the ids they were sent
/// with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queue {
    pub method: String,
    /// The list of those that wait, each with its `id`.
    pub waiting: String,
    /// The id of the one that runs.
    pub running: String,
}

/// A message whose update is of the kind that says a subagent began or
/// ended, and names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subagents {
    pub method: String,
    pub began: String,
    pub ended: String,
    /// Where the update names the subagent.
    pub id: String,
    /// Where it says what the subagent does.
    #[serde(default)]
    pub name: Option<String>,
    /// Where it says how one ended.
    #[serde(default)]
    pub how: Option<String>,
    /// How it is asked to stop one.
    #[serde(default)]
    pub stop: Option<Stop>,
}

/// A request that stops one thing that runs, and what it calls its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stop {
    pub method: String,
    pub id: String,
}

/// A tool, and where a call of it says what the subagent is and what it is to
/// do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delegates {
    pub tool: String,
    pub name: String,
    pub task: String,
}

/// A tool, and where a call of it says what it is for and when it comes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wakes {
    pub tool: String,
    pub name: String,
    /// For one that comes once: after how many seconds.
    pub seconds: String,
    /// For one that repeats: cron's five fields.
    pub cron: String,
    /// True for one that comes at its very times. Another that repeats within
    /// a day comes at any moment between two of them, always the same one.
    #[serde(default)]
    pub exact: Option<String>,
    /// True for one that goes on once its turn is over.
    #[serde(default)]
    pub stays: Option<String>,
}

/// A hook, and where its payload has the schedules: a JSON pointer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedules {
    pub hook: String,
    pub list: String,
}

/// A tool whose every call holds the whole list, and where each step of it has
/// its words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnList {
    pub tool: String,
    pub steps: String,
    pub text: String,
}

/// JSON pointers: into a prompt's answer for what is used and the model that
/// answered, and into that model's entry for what it can hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fill {
    pub used: String,
    pub model: String,
    pub size: String,
}

/// The messages that say a command was left running and that it is done, each
/// with JSON pointers into what they say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Left {
    pub began: String,
    /// Its id, and the command.
    pub id: String,
    pub name: String,
    pub ended: String,
    pub ended_id: String,
    /// The code it exited with, and whether it was stopped.
    #[serde(default)]
    pub exit: Option<String>,
    #[serde(default)]
    pub stopped: Option<String>,
    /// All it printed so far, in an update of the call it is named by.
    #[serde(default)]
    pub printed: Option<String>,
    /// How it is asked to stop one.
    #[serde(default)]
    pub stop: Option<Stop>,
}

/// A message whose update is of the kind that says a turn is over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnTurn {
    pub method: String,
    pub ended: String,
    /// Where the update says how, in the protocol's words.
    pub how: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Speaks {
    /// A JSON message a line, and control requests beside them.
    StreamJson,
    /// JSON-RPC to a server that keeps threads of turns.
    AppServer,
    /// The Agent Client Protocol.
    Acp,
}

impl Headless {
    pub fn of(v: &Value) -> Option<Self> {
        serde_json::from_value(v.clone()).ok()
    }

    /// The plan this request asks the person's yes to, in Markdown, and what
    /// else a yes to it allows. None for any other request, and for one that
    /// has no plan in it.
    pub fn plan(
        &self,
        tool: &str,
        input: &Value,
    ) -> Option<(String, serde_json::Map<String, Value>)> {
        self.plan_ready.as_deref().filter(|ready| *ready == tool)?;
        let of = self.plan.as_ref()?;
        let plan = of.said(input);
        let mut also = input.as_object()?.clone();
        also.retain(|key, _| *key != of.text && !of.about.contains(key));
        (!plan.is_empty()).then(|| (plan.to_string(), also))
    }

    /// The words after the program for a session, a new one or `resume`; none
    /// for an id that is not only an id.
    pub fn argv(&self, resume: Option<&str>) -> Option<Vec<String>> {
        if resume.is_some_and(|id| !crate::sessions::is_id(id)) {
            return None;
        }
        let mut words = self.command.clone();
        if let Some(id) = resume.filter(|_| !self.resume.is_empty()) {
            words.extend(self.resume.iter().cloned());
            words.push(id.into());
        }
        Some(words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::fixture::file;
    use serde_json::json;

    #[test]
    fn a_request_says_where_it_runs_and_all_else_it_allows() {
        let codex = Headless::of(&file("codex")["headless"]).unwrap().request;
        let asks = |cwd: &str, more: Value| {
            let mut input = json!({"command": "ls", "cwd": cwd, "reason": "harmless", "kind": "command",
                "commandActions": [], "availableDecisions": ["accept"]});
            input.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            input
        };
        let here = std::path::Path::new("/w");
        let plain = asks("/w", json!({}));
        assert_eq!((codex.elsewhere(&plain, here), codex.also(&plain).len()), (None, 0));
        let wider = asks("/etc", json!({"additionalPermissions": {"network": true}}));
        assert_eq!(codex.elsewhere(&wider, here).as_deref(), Some("/etc"));
        let also = json!({"additionalPermissions": {"network": true}});
        assert_eq!(Value::Object(codex.also(&wider)), also);
    }

    #[test]
    fn a_session_goes_on_by_its_id_and_by_nothing_else() {
        let of = |name: &str| Headless::of(&file(name)["headless"]).expect("its [headless]");
        let id = "0c9d5460-2f51-4320-8a24-7e407abfad5e";
        let claude = of("claude-code");
        assert!(claude.argv(Some(id)).unwrap().ends_with(&["--resume".into(), id.into()]));
        // The others are asked for it by their protocol.
        for name in ["codex", "grok", "antigravity"] {
            assert_eq!(of(name).argv(Some(id)), of(name).argv(None), "{name}");
        }
        for bad in ["--dangerously-skip-permissions", "", "a b", "../x"] {
            assert_eq!(claude.argv(Some(bad)), None, "{bad:?}");
        }
    }

    #[test]
    fn each_app_names_its_login() {
        let login = |name: &str| file(name)["sign_in"]["command"][0].clone();
        for (name, words) in [
            ("claude-code", "auth"),
            ("codex", "login"),
            ("grok", "login"),
            ("antigravity", "login"),
        ] {
            assert_eq!(login(name), words, "{name}");
        }
    }
}
