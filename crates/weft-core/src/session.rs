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

/// What a session does in its turn, by its app's own events: none while
/// the app says nothing more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Doing {
    /// The app reports reasoning, or a turn began and nothing came back yet.
    Thinking { since: i64 },
    /// Its reply is arriving.
    Writing { since: i64 },
    /// A tool runs: its name as the app's profile says it, and the first
    /// line of what it was given.
    Tool { tool: String, arg: String, since: i64 },
}

/// The line under a working session's last message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Now {
    pub mark: Mark,
    pub said: String,
    /// What a tool was given, shown as code.
    pub code: Option<String>,
    /// When it began, for the seconds beside it.
    pub since: Option<i64>,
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
    /// What its turn does now.
    pub doing: Option<Doing>,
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
                None => word("session.asks_question").into(),
            },
            None => word(self.reviews().unwrap_or("session.asks_question")).into(),
        })
    }

    /// What its first request asks for, as a list says it.
    fn asks_what(&self) -> &'static str {
        match self.asks.first().map(|a| &a.what) {
            Some(What::Permission { .. }) => "session.asks_permission",
            _ => "session.asks_question",
        }
    }

    /// What its turn does, as a list says it.
    fn doing_word(&self) -> String {
        match &self.doing {
            Some(Doing::Thinking { .. }) => word("session.thinking").into(),
            Some(Doing::Writing { .. }) => word("session.writing").into(),
            Some(Doing::Tool { tool, .. }) => fill("session.running", &[("tool", tool)]),
            None => word("turn.working").into(),
        }
    }

    /// The line under its last message while it starts, works or asks:
    /// `name` is what the person calls its app.
    pub fn now(&self, name: &str) -> Option<Now> {
        let line = |mark, said: String| Now { mark, said, code: None, since: None };
        if self.runs == Runs::Starting {
            return Some(line(Mark::Works, fill("session.now_starting", &[("app", name)])));
        }
        if let Some(What::Permission { tool, command: Some(c), .. }) =
            self.asks.first().map(|a| &a.what).filter(|_| self.needs_you())
        {
            let first = c.lines().next().unwrap_or_default().to_string();
            let said = fill("session.now_asks_run", &[("tool", tool)]);
            return Some(Now { code: Some(first), ..line(Mark::Needs, said) });
        }
        if self.needs_you() {
            return Some(line(Mark::Needs, upper_first(&self.asks_for()?)));
        }
        if self.runs != Runs::Headless || (self.turn != Some(true) && self.children == 0) {
            return None;
        }
        Some(match &self.doing {
            Some(Doing::Thinking { since }) => Now {
                since: Some(*since),
                ..line(Mark::Works, word("session.now_thinking").into())
            },
            Some(Doing::Writing { .. }) => line(Mark::Works, word("session.now_writing").into()),
            Some(Doing::Tool { tool, arg, since }) => Now {
                mark: Mark::Works,
                said: fill("session.now_running", &[("tool", tool)]),
                code: (!arg.is_empty()).then(|| arg.clone()),
                since: Some(*since),
            },
            None => line(Mark::Works, word("session.now_working").into()),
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
            _ if !self.asks.is_empty() => said(Mark::Needs, self.asks_what()),
            _ if self.reviews().is_some() => said(Mark::Needs, self.reviews().unwrap_or_default()),
            Runs::Starting => said(Mark::Works, "session.starting"),
            Runs::Opening | Runs::Terminal => match self.turn {
                Some(true) => said(Mark::Works, "session.terminal"),
                _ => said(Mark::Idle, "session.terminal"),
            },
            Runs::Headless => match self.turn {
                Some(true) => (Mark::Works, self.doing_word()),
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

fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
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
            (with(|s| s.runs = Runs::Untrusted), Mark::Needs, "asks to trust the folder"),
            (with(|s| s.signed_out = true), Mark::Needs, "asks to sign in"),
            (with(|s| s.hooks_to_review = 2), Mark::Needs, "asks about its setup"),
            (with(|s| s.servers_to_review = 1), Mark::Needs, "asks about its setup"),
            (with(|s| (s.hooks_to_review, s.turn) = (2, Some(true))), Mark::Works, "working"),
            (with(|s| s.runs = Runs::Terminal), Mark::Idle, "in its terminal"),
            (with(|s| s.runs = Runs::Ended), Mark::Ended, "ended"),
            (with(|s| (s.runs, s.stopped) = (Runs::Ended, Some(1))), Mark::Ended, "stopped"),
            (held, Mark::Idle, "1 in its inbox"),
            (asking, Mark::Needs, "asks a question"),
            (with(|s| s.turn = Some(true)), Mark::Works, "working"),
            (
                with(|s| {
                    s.turn = Some(true);
                    s.doing = Some(Doing::Tool { tool: "Bash".into(), arg: "ls".into(), since: 1 });
                }),
                Mark::Works,
                "running Bash",
            ),
        ] {
            assert_eq!(s.stands(), (mark, said.to_string()));
            assert_eq!(s.needs_you(), mark == Mark::Needs, "{said}");
        }
    }

    #[test]
    fn the_line_under_its_messages_says_what_its_turn_does_and_never_guesses() {
        let working = Session { runs: Runs::Headless, turn: Some(true), ..Default::default() };
        let doing = |d: Option<Doing>| Session { doing: d, ..working.clone() };
        let said = |s: &Session| s.now("claude").map(|n| (n.mark, n.said, n.code, n.since));
        let starting = Session { runs: Runs::Starting, ..Default::default() };
        assert_eq!(said(&starting), Some((Mark::Works, "Starting claude".into(), None, None)));
        assert_eq!(
            said(&doing(Some(Doing::Thinking { since: 4 }))),
            Some((Mark::Works, "Thinking".into(), None, Some(4)))
        );
        assert_eq!(
            said(&doing(Some(Doing::Tool {
                tool: "Bash".into(),
                arg: "cargo test".into(),
                since: 9
            }))),
            Some((Mark::Works, "Running Bash".into(), Some("cargo test".into()), Some(9)))
        );
        assert_eq!(said(&doing(Some(Doing::Writing { since: 2 }))).unwrap().1, "Writing");
        assert_eq!(said(&doing(None)).unwrap().1, "Working", "the app says nothing more");
        let resting = Session { turn: Some(false), ..working.clone() };
        assert_eq!(said(&resting), None);
        let ask = Ask {
            id: 1,
            child: None,
            what: What::Permission {
                tool: "Bash".into(),
                input: json!({}),
                command: Some("rm it".into()),
                folder: None,
                also: Default::default(),
                for_session: false,
            },
        };
        let asking = Session { asks: vec![ask], ..working };
        let now = asking.now("claude").unwrap();
        assert_eq!(
            (now.mark, now.said, now.code),
            (Mark::Needs, "Asks to run Bash".into(), Some("rm it".into()))
        );
        assert_eq!(asking.stands(), (Mark::Needs, "asks permission".into()));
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
