//! One agent's session as weftd tells it to every client: how it runs, what
//! it asks, what is on its way to it, and its Eval line.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::eval_line::EvalLine;
use crate::queue::Message;

/// How it runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Runs {
    /// Not started: its app would ask for trust in the folder first.
    Untrusted,
    Starting,
    /// With no terminal: it takes messages.
    Headless,
    /// Its app's own terminal is on the way.
    Opening,
    /// In its app's own terminal.
    Terminal,
    #[default]
    Ended,
    /// Gone from the project.
    Closed,
}

/// A name the app gives, and what it calls it by.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub label: String,
    /// What the app says of it: empty when it says nothing.
    pub about: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub text: String,
    pub options: Vec<Choice>,
    /// More than one may be picked.
    pub many: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum What {
    Questions {
        questions: Vec<Question>,
    },
    Permission {
        tool: String,
        input: Value,
        /// The command it would run, when it would run one.
        command: Option<String>,
        /// The same may be allowed until this session ends.
        for_session: bool,
    },
}

/// Something the session waits for the person to answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    pub id: u64,
    /// The subagent that asks, when not the agent itself.
    pub child: Option<String>,
    #[serde(flatten)]
    pub what: What,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub pane: u32,
    pub harness: String,
    pub folder: PathBuf,
    /// Its app's id of it.
    pub session: Option<String>,
    pub runs: Runs,
    /// A turn runs. None where that is not known.
    pub turn: Option<bool>,
    pub asks: Vec<Ask>,
    /// The model in effect: an id of `models`, or a name not among them.
    pub model: String,
    pub models: Vec<Named>,
    pub effort: Option<String>,
    pub efforts: Vec<Named>,
    pub signed_out: bool,
    pub hooks_to_review: usize,
    pub error: Option<String>,
    /// The Eval it reads, for a session Weft started to read one.
    pub judge: Option<String>,
    /// What an Eval of it is of.
    pub unit: Option<String>,
    /// None while it is not known yet.
    pub eval: Option<EvalLine>,
    /// On its way to the agent.
    pub sending: Vec<Message>,
    /// Back with the person: not sent, or with no sign that it arrived.
    pub inbox: Vec<Message>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_closed_session_and_both_kinds_of_request_are_read() {
        let closed: Session = serde_json::from_value(json!({"pane": 4, "runs": "closed"})).unwrap();
        assert_eq!((closed.pane, closed.runs), (4, Runs::Closed));
        for (ask, asks) in [
            (
                json!({"id": 1, "child": null, "tool": "Bash", "input": {}, "command": "ls",
                    "for_session": true}),
                "ls",
            ),
            (
                json!({"id": 2, "child": "c", "questions": [
                {"text": "Which?", "options": [{"label": "Teal", "about": ""}], "many": false}]}),
                "Which?",
            ),
        ] {
            let read: Ask = serde_json::from_value(ask.clone()).unwrap();
            assert_eq!(serde_json::to_value(&read).unwrap(), ask);
            assert_eq!(
                asks,
                match &read.what {
                    What::Questions { questions } => questions[0].text.as_str(),
                    What::Permission { command, .. } => command.as_deref().unwrap(),
                }
            );
        }
    }
}
