//! One agent's session as weftd tells it to every client: how it runs, what
//! it asks, what is on its way to it, and its Eval line.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::eval_line::EvalLine;
use crate::queue::{Message, State};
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

/// What runs in a session without needing its turn: it may go on after the
/// turn that started it, and ends with the session's process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    /// The app's id of it.
    pub id: String,
    pub kind: Kind,
    /// The command, or what the app says that a subagent does. Empty when it
    /// says nothing.
    pub name: String,
    pub since: i64,
    /// When a wake comes. None where the app does not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
    /// What a subagent does now, as far as its app tells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doing: Option<Doing>,
    /// The last line a command printed. Empty while it printed none, and
    /// where its app does not tell.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub printed: String,
    /// Its app can stop this one alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stops: bool,
}

impl Running {
    pub fn new(id: String, kind: Kind, name: String, since: i64) -> Self {
        Running {
            id,
            kind,
            name,
            since,
            at: None,
            doing: None,
            printed: String::new(),
            stops: false,
        }
    }
}

/// The last line with words in it of what a command printed, as a terminal
/// would show it: without its colours, and of a line written over and over
/// only the last.
pub fn last_printed(text: &str) -> String {
    const FITS: usize = 200;
    let mut lines = text.rsplit(['\n', '\r']).map(plain).filter(|l| !l.is_empty());
    lines.next().unwrap_or_default().chars().take(FITS).collect()
}

/// A line without a terminal's own codes.
fn plain(line: &str) -> String {
    let mut chars = line.chars();
    let mut plain = String::new();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' if chars.next() == Some('[') => {
                chars.by_ref().find(|c| ('@'..='~').contains(c));
            }
            c if c.is_control() && c != '\t' => {}
            c => plain.push(c),
        }
    }
    plain.trim().to_string()
}

/// A subagent whose work is over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Done {
    pub id: String,
    pub name: String,
    pub since: i64,
    pub at: i64,
    /// None where its app says only that it is over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub how: Option<How>,
    /// The first line of the last it said. Empty when its app told none of it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub said: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Finished,
    Stopped,
    Failed,
}

/// Why the agent began a turn that nobody prompted: what came or ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Woken {
    pub at: i64,
    pub kind: Kind,
    /// As the app names it. Empty when it says nothing.
    pub name: String,
    /// How it ended, where its app says so. None for a timer, which came.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub how: Option<How>,
}

impl Woken {
    /// Its mark, what it is, whether that is a command, and what became of
    /// it: `✓`, `cargo test`, true, `finished`.
    pub fn line(&self) -> (&'static str, String, bool, &'static str) {
        let name = first_line(&self.name);
        let (mark, how) = match (self.kind, self.how) {
            (Kind::Wake, _) => return ("◆", name, false, word("woken.timer")),
            (_, Some(How::Finished)) => ("✓", "woken.finished"),
            (_, Some(How::Failed)) => ("!", "woken.failed"),
            (_, Some(How::Stopped)) => ("□", "woken.stopped"),
            (_, None) => ("□", "woken.over"),
        };
        let code = self.kind == Kind::Command && !name.is_empty();
        let none = word(if self.kind == Kind::Command { "side.command" } else { "side.agent" });
        (mark, if name.is_empty() { none.into() } else { name }, code, word(how))
    }
}

/// A step of the agent's own list of what it is to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    pub text: String,
    pub is: Is,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Is {
    ToDo,
    Now,
    Done,
    /// It is not going to be done.
    Dropped,
}

impl Is {
    /// By the code its app gives; none for one that Weft does not know.
    pub fn of(code: &str) -> Option<Self> {
        Some(match code {
            "pending" => Is::ToDo,
            "in_progress" | "inProgress" => Is::Now,
            "completed" | "done" => Is::Done,
            "skipped" | "failed" => Is::Dropped,
            _ => return None,
        })
    }
}

/// How much of what its model can hold the conversation takes, in tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    pub used: u64,
    pub size: u64,
}

/// How much is used of what the person's plan allows in a span of time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limit {
    pub minutes: u32,
    pub percent: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Agent,
    Command,
    /// The app's own timer, which starts a turn when it comes.
    Wake,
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
    /// The person's yes to its plan, which is in Markdown.
    Plan {
        plan: String,
        /// What else a yes to it allows.
        #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
        also: serde_json::Map<String, Value>,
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
    /// Its account, when its app has more than one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<crate::accounts::Named>,
    pub folder: PathBuf,
    /// Its app's id of it.
    pub session: Option<String>,
    pub runs: Runs,
    /// A turn runs. None where that is not known.
    pub turn: Option<bool>,
    /// What runs in it beside its turn.
    pub running: Vec<Running>,
    /// The subagents that are done since its process began, the last at the end.
    pub done: Vec<Done>,
    /// What began each turn that nobody prompted, the last at the end.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub woken: Vec<Woken>,
    /// Its own list of what it is to do, where it keeps one.
    pub list: Vec<Listed>,
    /// None while its app has not said it.
    pub context: Option<Context>,
    /// Empty where its app says none.
    pub limits: Vec<Limit>,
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
    /// Not with the agent: one that waits until it can take it, one not sent,
    /// or one with no sign that it arrived.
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
    /// Its app, and its account when that has several.
    pub fn called(&self) -> String {
        crate::accounts::called(&self.harness, self.account.as_ref())
    }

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
            Some(What::Plan { .. }) => word("session.has_plan").into(),
            Some(What::Permission { tool, .. }) => fill("session.asks_use", &[("tool", tool)]),
            Some(What::Questions { questions }) => match questions.first() {
                Some(q) => fill("session.asks_this", &[("question", &q.text)]),
                None => word("session.asks_question").into(),
            },
            None => word(self.reviews().unwrap_or("session.asks_question")).into(),
        })
    }

    /// What it asks the person, as the bell says it: `Run cargo publish?`.
    /// `name` is what the person calls its app.
    pub fn question(&self, name: &str) -> Option<String> {
        if !self.needs_you() {
            return None;
        }
        let first = |text: &str| text.lines().next().unwrap_or_default().to_string();
        Some(match self.asks.first().map(|a| &a.what) {
            _ if self.runs == Runs::Untrusted => word("notice.asks_folder").into(),
            _ if self.signed_out => fill("notice.asks_sign_in", &[("app", name)]),
            Some(What::Permission { command: Some(c), .. }) => {
                fill("notice.asks_run", &[("command", &first(c))])
            }
            Some(What::Plan { .. }) => word("notice.has_plan").into(),
            Some(What::Permission { tool, .. }) => fill("notice.asks_use", &[("tool", tool)]),
            Some(What::Questions { questions }) => match questions.first() {
                Some(q) => first(&q.text),
                None => word("notice.waits").into(),
            },
            None if self.reviews().is_some() => word("notice.asks_setup").into(),
            None => word("notice.waits").into(),
        })
    }

    /// What its first request asks for, as a list says it.
    fn asks_what(&self) -> &'static str {
        match self.asks.first().map(|a| &a.what) {
            Some(What::Plan { .. }) => "session.has_plan",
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
            // A plan stands right under it, and its title says the same.
            let plan = matches!(self.asks.first().map(|a| &a.what), Some(What::Plan { .. }));
            if plan && !self.signed_out {
                return None;
            }
            return Some(line(Mark::Needs, upper_first(&self.asks_for()?)));
        }
        if self.runs != Runs::Headless || (self.turn != Some(true) && !self.delegates()) {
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

    /// Whether a subagent of it works.
    pub fn delegates(&self) -> bool {
        self.running.iter().any(|r| r.kind == Kind::Agent)
    }

    /// Whether its app's own terminal may be opened on it now: that ends its
    /// process, and all that runs in it.
    pub fn may_open(&self) -> bool {
        self.runs == Runs::Headless && self.turn == Some(false) && self.running.is_empty()
    }

    /// What still runs in it with no turn, in a few words, and whether that
    /// is one thing: `cargo test still runs`. `clock` says a time of day.
    pub fn still(&self, clock: impl Fn(i64) -> String) -> Option<(String, bool)> {
        let one = match self.running.as_slice() {
            [] => return None,
            [one] => one,
            all => {
                let n = all.len().to_string();
                return Some((fill("session.still_run", &[("n", &n)]), false));
            }
        };
        let name = first_line(&one.name);
        let said = match (one.kind, one.at) {
            (Kind::Wake, Some(at)) => fill("session.still_wakes", &[("time", &clock(at))]),
            (Kind::Agent, _) if name.is_empty() => word("session.still_agent").into(),
            _ if name.is_empty() => word("session.still_command").into(),
            _ => fill("session.still_runs", &[("name", &name)]),
        };
        Some((said, true))
    }

    /// How a list says it stands.
    pub fn stands(&self) -> (Mark, String) {
        let said = |mark, key: &str| (mark, word(key).to_string());
        match self.runs {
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
                Some(false) if self.delegates() => said(Mark::Works, "turn.working"),
                Some(false) => said(Mark::Idle, "turn.ready"),
                None => said(Mark::Unknown, "session.unknown"),
            },
        }
    }
}

impl Session {
    /// Why a message that is not with the agent is not, as said beside its
    /// state: when one that waits goes, or what became of any other.
    pub fn why(&self, m: &Message) -> String {
        let key = match (m.state, self.runs) {
            (State::Unconfirmed, _) => "message.unconfirmed_why",
            (State::NotSent, _) => match &m.gone {
                Some(name) => return fill("message.gone", &[("name", name)]),
                None => "message.not_sent_why",
            },
            (_, Runs::Opening | Runs::Terminal) => "message.waits_terminal",
            (_, Runs::Ended | Runs::Closed) => "message.waits_run",
            _ if self.signed_out => "message.waits_sign_in",
            _ if !self.asks.is_empty() => "message.waits_answer",
            _ => "message.waits_run",
        };
        fill(key, &[("harness", &self.harness)])
    }
}

/// The first line of a name, cut where it would not fit in a line of a box.
fn first_line(name: &str) -> String {
    const FITS: usize = 60;
    let line = name.trim().lines().next().unwrap_or_default();
    match line.char_indices().nth(FITS) {
        Some((at, _)) => format!("{}…", line[..at].trim_end()),
        None => line.into(),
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
    fn the_last_line_a_command_printed_is_as_a_terminal_shows_it() {
        assert_eq!(last_printed("one\ntwo\n\n"), "two");
        assert_eq!(last_printed("one\n 10%\r 50%\r 90%"), "90%");
        assert_eq!(last_printed("\u{1b}[32mok\u{1b}[0m \u{1b}[1mdone\u{1b}[0m\n"), "ok done");
        assert_eq!(last_printed("\n \n"), "");
    }

    fn running(kind: Kind, name: &str) -> Running {
        Running::new(name.into(), kind, name.into(), 1)
    }

    #[test]
    fn its_terminal_waits_for_all_that_runs_in_it_and_says_what_that_is() {
        let ready = Session { runs: Runs::Headless, turn: Some(false), ..Default::default() };
        let still = |running: Vec<Running>| {
            let s = Session { running, ..ready.clone() };
            assert_eq!(s.may_open(), s.running.is_empty());
            s.still(|at| format!("12:0{at}"))
        };
        let one = |said: &str| Some((said.to_string(), true));
        assert_eq!(still(vec![]), None);
        let test = running(Kind::Command, "cargo test\n  --workspace");
        assert_eq!(still(vec![test.clone()]), one("cargo test still runs"));
        let agent = running(Kind::Agent, "Check the callers");
        assert_eq!(still(vec![agent]), one("Check the callers still runs"));
        assert_eq!(still(vec![running(Kind::Agent, "")]), one("A subagent still works"));
        assert_eq!(still(vec![running(Kind::Command, "")]), one("A command still runs"));
        let wake = Running { at: Some(5), ..running(Kind::Wake, "") };
        assert_eq!(still(vec![wake.clone()]), one("It wakes itself at 12:05"));
        assert_eq!(still(vec![test, wake]), Some(("2 things still run".into(), false)));
        let long = running(Kind::Command, &"é".repeat(80));
        assert_eq!(still(vec![long]), one(&format!("{}… still runs", "é".repeat(60))));
    }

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
            files: vec![],
            sent: None,
            gone: None,
        };
        let with = |change: fn(&mut Session)| {
            let mut s = headless.clone();
            change(&mut s);
            s
        };
        let goes = Message { state: State::Waiting, ..message.clone() };
        let goes = Session { inbox: vec![goes], turn: Some(true), ..headless.clone() };
        let held = Session { inbox: vec![message], ..headless.clone() };
        let asking = Session { asks: vec![ask], turn: Some(true), ..held.clone() };
        for (s, mark, said) in [
            (headless.clone(), Mark::Idle, "ready"),
            (with(|s| s.turn = Some(true)), Mark::Works, "working"),
            (with(|s| s.running = vec![running(Kind::Agent, "")]), Mark::Works, "working"),
            (with(|s| s.running = vec![running(Kind::Command, "ls")]), Mark::Idle, "ready"),
            (with(|s| s.turn = None), Mark::Unknown, "unknown"),
            (with(|s| s.runs = Runs::Untrusted), Mark::Needs, "asks to trust the folder"),
            (with(|s| s.signed_out = true), Mark::Needs, "asks to sign in"),
            (with(|s| s.hooks_to_review = 2), Mark::Needs, "asks about its setup"),
            (with(|s| s.servers_to_review = 1), Mark::Needs, "asks about its setup"),
            (with(|s| (s.hooks_to_review, s.turn) = (2, Some(true))), Mark::Works, "working"),
            (with(|s| s.runs = Runs::Terminal), Mark::Idle, "in its terminal"),
            (with(|s| s.runs = Runs::Ended), Mark::Ended, "ended"),
            (with(|s| (s.runs, s.stopped) = (Runs::Ended, Some(1))), Mark::Ended, "stopped"),
            (held, Mark::Idle, "ready"),
            (goes, Mark::Works, "working"),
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
            (json!({"id": 3, "child": null, "plan": "One step."}), "One step."),
        ] {
            let read: Ask = serde_json::from_value(ask.clone()).unwrap();
            assert_eq!(serde_json::to_value(&read).unwrap(), ask);
            assert_eq!(
                asks,
                match &read.what {
                    What::Questions { questions } => questions[0].text.as_str(),
                    What::Plan { plan, .. } => plan.as_str(),
                    What::Permission { command, .. } => command.as_deref().unwrap(),
                }
            );
        }
    }
}
