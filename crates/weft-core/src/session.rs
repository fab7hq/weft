//! One agent's session as weftd tells it to every client: how it runs, what
//! it asks, what is on its way to it, and its Eval line.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::eval_line::EvalLine;
use crate::queue::Message;
use crate::turns::Turn;
use crate::words::{fill, word};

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
        /// Where it would run it, when not in the session's folder.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder: Option<String>,
        /// What else a yes to the command allows.
        #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
        also: serde_json::Map<String, Value>,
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
    /// Its subagents at work: they may go on after the turn that started them.
    pub children: usize,
    pub asks: Vec<Ask>,
    /// The model in effect: an id of `models`, or a name not among them.
    pub model: String,
    pub models: Vec<Named>,
    pub effort: Option<String>,
    pub efforts: Vec<Named>,
    pub signed_out: bool,
    pub hooks_to_review: usize,
    /// MCP servers of the project that the person has not said yes or no to:
    /// it runs without them.
    pub servers_to_review: usize,
    pub error: Option<String>,
    /// When its process ended with its turn unfinished.
    pub stopped: Option<i64>,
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

/// What a list shows of it, beside its word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Works,
    Needs,
    Idle,
    Ended,
    Unknown,
}

impl Session {
    /// Whether it runs, or stands at its app's question about the folder.
    pub fn here(&self) -> bool {
        !matches!(self.runs, Runs::Ended | Runs::Closed)
    }

    /// Whether only the person can help it on.
    pub fn needs_you(&self) -> bool {
        let asks = self.signed_out || self.reviews().is_some() || !self.asks.is_empty();
        self.runs == Runs::Untrusted || (self.here() && asks)
    }

    /// What its app asks about in its own terminal, as a list says it. Its
    /// session goes on without an answer, so a turn that runs comes first.
    fn reviews(&self) -> Option<&'static str> {
        match self.turn {
            Some(true) => None,
            _ if self.hooks_to_review > 0 => Some("session.hooks"),
            _ if self.servers_to_review > 0 => Some("session.servers"),
            _ => None,
        }
    }

    /// What only the person can help it on with, as a list says it after its
    /// name: `asks to run cargo publish`.
    pub fn asks_for(&self) -> Option<String> {
        if !self.needs_you() {
            return None;
        }
        Some(match self.asks.first().map(|a| &a.what) {
            _ if self.runs == Runs::Untrusted => word("session.asks_folder").into(),
            _ if self.signed_out => word("session.signed_out").into(),
            Some(What::Permission { command: Some(c), .. }) => {
                fill("session.asks_run", &[("command", c.lines().next().unwrap_or_default())])
            }
            Some(What::Permission { tool, .. }) => fill("session.asks_use", &[("tool", tool)]),
            Some(What::Questions { questions }) => match questions.first() {
                Some(q) => fill("session.asks_this", &[("question", &q.text)]),
                None => word("session.needs_you").into(),
            },
            None => word(self.reviews().unwrap_or("session.needs_you")).into(),
        })
    }

    /// Its turn, as a pane's is said.
    pub fn turn_now(&self) -> Option<Turn> {
        match self.turn {
            _ if !self.here() => None,
            _ if self.needs_you() => Some(Turn::Waiting),
            Some(true) => Some(Turn::Working),
            Some(false) => Some(Turn::Ready),
            None => None,
        }
    }

    /// Whether its app's own terminal may be opened on it now.
    pub fn may_open(&self) -> bool {
        self.runs == Runs::Headless && self.turn == Some(false)
    }

    /// How a list says it stands.
    pub fn stands(&self) -> (Mark, String) {
        let said = |mark, key: &str| (mark, word(key).to_string());
        let (mark, how) = match self.runs {
            Runs::Closed => said(Mark::Ended, "session.ended"),
            Runs::Ended if self.stopped.is_some() || self.error.is_some() => {
                said(Mark::Ended, "session.stopped")
            }
            Runs::Ended => said(Mark::Ended, "session.ended"),
            Runs::Untrusted => said(Mark::Needs, "session.asks_folder"),
            _ if self.signed_out => said(Mark::Needs, "session.signed_out"),
            _ if !self.asks.is_empty() => said(Mark::Needs, "session.needs_you"),
            _ if self.reviews().is_some() => said(Mark::Needs, self.reviews().unwrap_or_default()),
            Runs::Starting => said(Mark::Works, "session.starting"),
            Runs::Opening | Runs::Terminal => match self.turn {
                Some(true) => said(Mark::Works, "session.terminal"),
                _ => said(Mark::Idle, "session.terminal"),
            },
            Runs::Headless => match self.turn {
                Some(true) => said(Mark::Works, "turn.working"),
                Some(false) if self.children > 0 => said(Mark::Works, "turn.working"),
                Some(false) => said(Mark::Idle, "turn.ready"),
                None => said(Mark::Unknown, "session.unknown"),
            },
        };
        match self.inbox.len() {
            n if n > 0 && matches!(mark, Mark::Works | Mark::Idle | Mark::Unknown) => {
                (mark, fill("session.inbox", &[("n", &n.to_string())]))
            }
            _ => (mark, how),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_list_says_how_a_session_stands_by_what_stops_it_first() {
        let headless = Session { runs: Runs::Headless, turn: Some(false), ..Default::default() };
        let ask = Ask { id: 1, child: None, what: What::Questions { questions: Vec::new() } };
        let message = Message {
            id: "m".into(),
            text: "t".into(),
            at: 0,
            state: crate::queue::State::NotSent,
            team: false,
        };
        let with = |change: fn(&mut Session)| {
            let mut s = headless.clone();
            change(&mut s);
            s
        };
        let held = Session { inbox: vec![message], ..headless.clone() };
        let asking = Session { asks: vec![ask], turn: Some(true), ..held.clone() };
        for (s, mark, said) in [
            (headless.clone(), Mark::Idle, "ready"),
            (with(|s| s.turn = Some(true)), Mark::Works, "working"),
            (with(|s| s.children = 1), Mark::Works, "working"),
            (with(|s| s.turn = None), Mark::Unknown, "unknown"),
            (with(|s| s.runs = Runs::Untrusted), Mark::Needs, "asks about the folder"),
            (with(|s| s.signed_out = true), Mark::Needs, "signed out"),
            (with(|s| s.hooks_to_review = 2), Mark::Needs, "hooks to review"),
            (with(|s| s.servers_to_review = 1), Mark::Needs, "MCP servers to review"),
            (with(|s| (s.hooks_to_review, s.turn) = (2, Some(true))), Mark::Works, "working"),
            (with(|s| s.runs = Runs::Terminal), Mark::Idle, "in its terminal"),
            (with(|s| s.runs = Runs::Ended), Mark::Ended, "ended"),
            (with(|s| (s.runs, s.stopped) = (Runs::Ended, Some(1))), Mark::Ended, "stopped"),
            (held, Mark::Idle, "1 in its inbox"),
            (asking, Mark::Needs, "needs you"),
        ] {
            assert_eq!(s.stands(), (mark, said.to_string()));
            assert_eq!(s.needs_you(), mark == Mark::Needs, "{said}");
        }
    }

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
