//! One agent session with no terminal: start it, prompt it, hear it, answer
//! it, cancel it. A harness speaks one of three protocols, each an adapter of
//! its own in this folder that turns its messages into [`Event`]s and back.
//! An adapter only translates; it reads and writes nothing. What only one harness says
//! in its protocol is in its harness file's `[headless]`. Nothing above this
//! module knows which protocol runs.

mod account;
mod acp;
mod app_server;
mod delegated;
mod left;
mod limits;
mod offers;
mod past;
mod session;
mod stream_json;
mod terminal;
mod wakes;

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use serde_json::{Value, json};
use weft_core::headless::{Headless, Speaks};
use weft_core::models::Model;
pub use weft_core::session::{
    Choice, Context, Doing, Done, How, Is, Kind, Listed, Named, Question, Running,
};
use weft_core::signal::Sent;

pub use account::{sign_in, sign_out, signed_in};
pub use left::end_all;
pub use limits::limits;
pub use offers::offers;
pub use past::{Past, past};
pub use session::Session;
pub use terminal::Terminal;

/// Where a session starts, and the recorded one it goes on with.
#[derive(Debug, Clone)]
pub struct Start {
    pub folder: PathBuf,
    pub resume: Option<String>,
    /// Variables it gets beside the person's own.
    pub env: Vec<(String, String)>,
    /// Words it gets with no terminal, beside its file's.
    pub words: Vec<String>,
    /// Open no session: only its models are asked for.
    pub only_lists: bool,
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
    /// The harness did not take this prompt, and will not.
    NotTaken(String),
    Words {
        text: String,
        child: Option<String>,
    },
    /// The model reasons, as far as the harness tells of it.
    Thinking {
        text: String,
        child: Option<String>,
    },
    Tool {
        id: String,
        name: String,
        input: Value,
        child: Option<String>,
        /// When it may have started, where the harness tells of it only once
        /// it runs; else now.
        since: Option<u64>,
    },
    ToolEnded {
        id: String,
        ok: bool,
        child: Option<String>,
    },
    Asks(Ask),
    /// A turn is over, and one for a prompt that arrived meanwhile comes next.
    Next,
    /// The agent is at rest, every prompt it took answered; or one failed.
    Ended(End),
    /// Whether the goal it was given goes on past its turn's end.
    Goal(bool),
    /// The model and effort in effect, and those there are: once known, and
    /// after each change.
    Models(Models),
    /// The person is not signed in to the harness, or no longer: no model
    /// answers until they are.
    SignedOut,
    /// So many of the harness's hooks wait for the person's review, in its own
    /// terminal, and do not run.
    HooksToReview(usize),
    /// The harness refused something Weft asked of it, in its own words, or
    /// asked for something Weft cannot show.
    Refused(String),
    /// The harness is gone, and the last it said of an error.
    Gone(String),
    /// Something runs in the session that may go on after its turn: a
    /// subagent, a command left running, a wake that is set. Said again when
    /// more is known of it.
    Began(Running),
    /// What a subagent was asked to do, whole.
    Task {
        child: String,
        text: String,
    },
    /// What the command left running by this id printed last.
    Printed(String, String),
    /// The wake that was set by this id came, and begins a turn.
    Woke(String),
    /// What was told by this id runs no more, and how it ended where the
    /// harness says so.
    Over(String, Option<How>),
    /// The agent's own list of steps, whole.
    Listed(Vec<Listed>),
    /// How full the conversation is. None once what was said of it is old.
    Context(Option<Context>),
    /// Its answer about what is left of the person's plan, to be read as its
    /// harness file says.
    Limits(Value),
}

impl Event {
    fn task(child: &str, text: String) -> Self {
        Event::Task { child: child.into(), text }
    }
}

/// What a session runs on and what it can change to, all in the harness's own
/// words.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Models {
    /// The one in effect: an id of `models`, or a name that is not among them.
    pub model: String,
    pub models: Vec<Named>,
    pub effort: Option<String>,
    /// The efforts that the model in effect has.
    pub efforts: Vec<Named>,
}

/// A change to what the session runs on, by the harness's id.
#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    Model(String),
    Effort(String),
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

impl Ask {
    /// Asked for a call that was asked for before: the earlier request takes no
    /// answer any more.
    pub fn repeats(&self, earlier: &Ask) -> bool {
        let call = |ask: &Ask| ask.raw.pointer("/toolCall/toolCallId").cloned();
        call(self).is_some() && call(self) == call(earlier) && self.child == earlier.child
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    Permission { tool: String, input: Value },
    Questions(Vec<Question>),
}

/// The person's answer to an [`Ask`].
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// Allow this one request.
    Allow,
    Deny,
    /// For each question, the labels of the options picked, or the person's
    /// own words.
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

/// What a command printed, as its harness tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Print {
    /// The end of it, or all of it.
    Said(String),
    /// The file it is written to.
    File(PathBuf),
}

/// A picture that goes with a prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub path: PathBuf,
    pub mime: &'static str,
    /// Its bytes, in base64.
    pub data: String,
}

impl Picture {
    pub fn read(path: &Path) -> std::io::Result<Self> {
        use base64ct::{Base64, Encoding};
        let named = path.to_string_lossy();
        let mime = weft_core::files::picture_type(&named)
            .ok_or_else(|| std::io::Error::other("not a picture an agent takes"))?;
        let data = Base64::encode_string(&std::fs::read(path)?);
        Ok(Picture { path: path.into(), mime, data })
    }
}

/// One protocol. Every message is one line of JSON.
pub trait Protocol: Send {
    /// What to send once the harness runs.
    fn open(&mut self) -> Vec<Value>;
    fn hear(&mut self, message: &Value) -> Heard;
    /// `id` is Weft's own for this prompt, a UUID; [`Event::Arrived`] names it.
    fn prompt(&mut self, id: &str, text: &str, pictures: &[Picture]) -> Vec<Value>;
    /// Whether pictures can go with this text.
    fn takes_pictures(&self, _text: &str) -> bool {
        true
    }
    /// Put it back from planning to how it worked before; nothing when it
    /// does not plan.
    fn leave_plan(&mut self) -> Vec<Value>;
    /// Whether the harness names a prompt as it takes it, not only once it is
    /// done with it.
    fn signs_at_once(&self) -> bool {
        true
    }
    /// End the turn that runs, whoever began it: the harness says whether one
    /// does, not what was sent to it.
    fn cancel(&mut self) -> Vec<Value>;
    fn answer(&mut self, ask: &Ask, answer: &Answer) -> Value;
    /// For this session alone. [`Event::Models`] says what came of it.
    fn pick(&mut self, pick: &Pick) -> Vec<Value>;
    /// Ask for all that was said and done in the session, each message as the
    /// harness said it first, sent `to` at once when all is there. It is
    /// dropped by one that cannot, or that has none to tell.
    fn past(&mut self, _to: Sender<Vec<Value>>) -> Vec<Value> {
        Vec::new()
    }
    /// Stop one thing that runs beside the turn, by the id it was told with;
    /// nothing where the harness has no way to.
    fn stop(&mut self, id: &str) -> Vec<Value>;
    /// Each command that runs, by its id, where the harness has no call to stop
    /// one alone.
    fn runs(&self) -> Vec<(String, String)> {
        Vec::new()
    }
    /// The harness's hook says that no turn runs. What that ends, where the
    /// harness does not say itself that a turn it began is over.
    fn rests(&mut self) -> Vec<Event> {
        Vec::new()
    }
    /// A hook of the harness, this session's or a subagent's: what it tells
    /// that the protocol does not.
    fn hooked(&mut self, _sent: &Sent) -> Vec<Event> {
        Vec::new()
    }
    /// What each command left running printed last. It is looked at now and
    /// then: one that prints much would tell of every line.
    fn printed(&self) -> Vec<(String, Print)> {
        Vec::new()
    }
    /// Ask what is left of the person's plan: [`Event::Limits`] is the answer.
    /// Nothing where its protocol does not tell it.
    fn limits(&mut self) -> Vec<Value> {
        Vec::new()
    }
    /// Every model with its efforts, where the harness lists them so; None
    /// where it tells only those of the model in effect.
    fn able(&self) -> Option<Vec<Model>> {
        None
    }
}

/// `own_model` is the model the person's settings name, where the harness does
/// not start on it ([`Headless::own_model`]).
pub fn protocol(how: &Headless, start: Start, own_model: Option<String>) -> Box<dyn Protocol> {
    match how.speaks {
        Speaks::StreamJson => Box::new(stream_json::StreamJson::new(how.clone(), start)),
        Speaks::AppServer => Box::new(app_server::AppServer::new(start)),
        Speaks::Acp => Box::new(acp::Acp::new(how.clone(), start, own_model)),
    }
}

/// What a message typed as `/plan …` asks to have planned: nothing, for the
/// command alone.
fn to_plan(typed: &str) -> Option<&str> {
    let rest = typed.strip_prefix("/plan")?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

/// The mode a session is in, and the one it goes back to after planning.
#[derive(Debug, Default)]
struct Mode {
    now: Option<String>,
    before: Option<String>,
}

impl Mode {
    fn is(&mut self, mode: &str, planning: Option<&String>) {
        self.now = Some(mode.into());
        if planning.is_none_or(|p| p != mode) {
            self.before = self.now.clone();
        }
    }

    /// The mode to go back to, when it plans now.
    fn leaves(&mut self, planning: Option<&String>) -> Option<String> {
        if self.now.is_none() || self.now.as_ref() != planning {
            return None;
        }
        self.now = Some(self.before.clone().unwrap_or_else(|| "default".into()));
        self.now.clone()
    }
}

/// What a typed command that starts no turn came to. `rests` when no turn
/// runs beside it: none will end, so this says it.
fn command_done(prompt: String, refused: Option<String>, rests: bool) -> Vec<Event> {
    let (mut events, end) = match refused {
        Some(why) => (vec![Event::NotTaken(prompt), Event::Refused(why.clone())], End::Failed(why)),
        None => (vec![Event::Arrived(prompt)], End::Done),
    };
    events.extend(rests.then_some(Event::Ended(end)));
    events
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
    let choice = |o: &Value| Choice { label: text(&o["label"]), about: text(&o["description"]) };
    let options = |q: &Value| list(&q["options"]).iter().map(choice).collect();
    list(v)
        .iter()
        .map(|q| Question {
            text: text(&q["question"]),
            options: options(q),
            many: q["multiSelect"] == true,
        })
        .collect()
}

/// Each of a list's things by its id and its name, under these keys.
fn named(v: &Value, id: &str, name: &str) -> Vec<Named> {
    list(v).iter().map(|o| Named { id: text(&o[id]), name: text(&o[name]) }).collect()
}

/// Each model of a harness's list with its efforts, under these keys.
fn able(models: &Value, id: &str, efforts: impl Fn(&Value) -> Vec<Named>) -> Vec<Model> {
    let one =
        |m: &Value| Model { id: text(&m[id]), name: text(&m["displayName"]), efforts: efforts(m) };
    list(models).iter().map(one).collect()
}

/// Levels that have no name but their id.
fn levels<'a>(ids: impl Iterator<Item = &'a Value>) -> Vec<Named> {
    ids.map(|id| Named { id: text(id), name: text(id) }).collect()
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
