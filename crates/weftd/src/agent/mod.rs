//! One agent session with no terminal: start it, prompt it, hear it, answer
//! it, cancel it. A harness speaks one of three protocols, each an adapter of
//! its own in this folder that turns its messages into [`Event`]s and back.
//! An adapter only translates; it reads and writes nothing. What only one harness says
//! in its protocol is in its harness file's `[headless]`. Nothing above this
//! module knows which protocol runs.

mod acp;
mod app_server;
mod left;
mod session;
mod stream_json;

use std::path::PathBuf;

use serde_json::{Value, json};
use weft_core::headless::{Headless, Speaks};

pub use session::Session;

/// Where a session starts, and the recorded one it goes on with.
#[derive(Debug, Clone)]
pub struct Start {
    pub folder: PathBuf,
    pub resume: Option<String>,
}

/// What a session said. `child` names the subagent it came from, by the
/// harness's own id.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// It takes prompts.
    Ready,
    /// The harness's own id of the session: said once known, and again when
    /// it changes.
    Session(String),
    /// The harness says that this prompt arrived.
    Arrived(String),
    Words {
        text: String,
        child: Option<String>,
    },
    Tool {
        id: String,
        name: String,
        input: Value,
        child: Option<String>,
    },
    ToolEnded {
        id: String,
        ok: bool,
        child: Option<String>,
    },
    Asks(Ask),
    /// The agent is at rest, every prompt it took answered; or one failed.
    Ended(End),
    /// The harness refused something Weft asked of it, in its own words, or
    /// asked for something Weft cannot show.
    Refused(String),
    /// The harness is gone, and the last it said of an error.
    Gone(String),
}

/// How a turn ended.
#[derive(Debug, Clone, PartialEq)]
pub enum End {
    Done,
    Cancelled,
    Failed(String),
}

/// A request that stands until the person answers it.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    /// The harness's id of the request, sent back with the answer.
    pub id: Value,
    pub child: Option<String>,
    pub what: What,
    /// The request as it came, for its answer.
    raw: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    Permission { tool: String, input: Value },
    Questions(Vec<Question>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub text: String,
    pub options: Vec<String>,
    /// More than one option may be picked.
    pub many: bool,
}

/// The person's answer to an [`Ask`].
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// Allow this one request.
    Allow,
    Deny,
    /// For each question, the labels of the options picked.
    Picked(Vec<Vec<String>>),
}

/// What one message of the harness came to: what it said, and what its
/// protocol wants sent back.
#[derive(Debug, Default, PartialEq)]
pub struct Heard {
    pub events: Vec<Event>,
    pub send: Vec<Value>,
}

impl From<Event> for Heard {
    fn from(event: Event) -> Self {
        Heard { events: vec![event], send: Vec::new() }
    }
}

impl From<Option<Event>> for Heard {
    fn from(event: Option<Event>) -> Self {
        Heard { events: event.into_iter().collect(), send: Vec::new() }
    }
}

/// One protocol. Every message is one line of JSON.
pub trait Protocol: Send {
    /// What to send once the harness runs.
    fn open(&mut self) -> Vec<Value>;
    fn hear(&mut self, message: &Value) -> Heard;
    /// `id` is Weft's own for this prompt, a UUID; [`Event::Arrived`] names it.
    fn prompt(&mut self, id: &str, text: &str) -> Value;
    /// End the turn that runs; nothing when none does.
    fn cancel(&mut self) -> Vec<Value>;
    fn answer(&mut self, ask: &Ask, answer: &Answer) -> Value;
}

pub fn protocol(how: &Headless, start: Start) -> Box<dyn Protocol> {
    match how.speaks {
        Speaks::StreamJson => Box::new(stream_json::StreamJson::new(how.clone(), start)),
        Speaks::AppServer => Box::new(app_server::AppServer::new(start)),
        Speaks::Acp => Box::new(acp::Acp::new(how.clone(), start)),
    }
}

/// How Weft names itself to a harness.
fn client() -> Value {
    json!({"name": "weft", "title": "Weft", "version": env!("CARGO_PKG_VERSION")})
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

/// The questions in the form most harnesses ask them.
fn questions(v: &Value) -> Vec<Question> {
    let options = |q: &Value| list(&q["options"]).iter().map(|o| text(&o["label"])).collect();
    list(v)
        .iter()
        .map(|q| Question {
            text: text(&q["question"]),
            options: options(q),
            many: q["multiSelect"] == true,
        })
        .collect()
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

/// A request Weft has no screen for is answered at once, so that the agent
/// does not wait for it, and said.
fn not_shown(message: &Value, asked: &str) -> Heard {
    let error = json!({"code": -32601, "message": "not supported"});
    Heard {
        events: vec![Event::Refused(cannot_show(asked))],
        send: vec![json!({"jsonrpc": "2.0", "id": message["id"], "error": error})],
    }
}

fn cannot_show(asked: &str) -> String {
    format!("It asked for {asked}, which Weft cannot show.")
}

/// What each question was answered with, in the order they were asked.
fn picked(answer: &Answer) -> &[Vec<String>] {
    match answer {
        Answer::Picked(picked) => picked,
        Answer::Allow | Answer::Deny => &[],
    }
}

#[cfg(test)]
mod tests;
