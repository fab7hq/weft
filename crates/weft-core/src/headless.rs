//! A harness file's `[headless]`: how the harness runs a session with no
//! terminal, and the protocol it then speaks on its standard input and output.

use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    /// Where the person's settings name their model, for a harness that starts
    /// a session with no terminal on another one.
    #[serde(default)]
    pub own_model: Option<OwnModel>,
    /// Its mode that plans and changes nothing, for one that does not take a
    /// typed `/plan` without its terminal: Weft then sets the mode.
    #[serde(default)]
    pub plan_mode: Option<String>,
    /// The tool whose request for permission asks the person to approve a
    /// plan: a decision of theirs, whatever they allow without asking.
    #[serde(default)]
    pub plan_ready: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// The command it would run, when it would run one.
    #[serde(default)]
    pub command: Option<String>,
    /// What is only said of it, and may be said otherwise each time.
    #[serde(default)]
    pub about: Vec<String>,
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
}

/// A setting in a file of the harness's configuration folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnModel {
    pub file: String,
    pub key: String,
}

/// A message that lists the prompts a harness holds, by their text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queue {
    pub method: String,
    /// The list of those that wait, each with its `text`.
    pub waiting: String,
    /// The text of the one that runs.
    pub running: String,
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
}
