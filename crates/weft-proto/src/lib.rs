//! The socket API.
//!
//! One NDJSON line per message. The desktop app is a client of this and so is
//! everything else; if the app needs something this cannot express, that is a
//! gap here rather than a reason for a private path.
//!
//! **It speaks in decisions, never in keystrokes.** `pane.input` is the one
//! exception: a client showing a pane forwards the person's own typing into
//! it. Everything that would type on the person's behalf goes through a
//! pending, which is shown before anything is written.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
pub use weft_core::board::PaneInfo;
use weft_core::inject::Handoff;
use weft_core::ledger::Unit;
use weft_core::turns::Turn;

/// The pane an app's own login prints in, and takes the person's typing: the
/// machine's, and no agent's.
pub const SIGN_IN: u32 = 1 << 30;

/// What this daemon speaks. A client that asks for another is refused with a
/// number rather than left to guess.
pub const PROTOCOL: u64 = 13;

/// Refuse anything absurd rather than allocating on a corrupt length.
pub const MAX_LINE: usize = 16 * 1024 * 1024;

/// A call, from a client. Every one gets a `result` or an `error`.
#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    /// Version handshake, first.
    Hello {
        client: String,
        protocol: u64,
    },
    /// Watch a project. The daemon holds many; a client sees one. `rows` and
    /// `cols` are the size an agent this window asks for starts at, until it
    /// draws one at another.
    Open {
        path: String,
        rows: u16,
        cols: u16,
        /// `output: "raw"` (the default) streams every pane's bytes as
        /// `pane.output`; `"none"` never does, for a client that draws
        /// screens instead (remote.md D4).
        raw: bool,
    },
    /// Start a harness, fresh or resuming a recorded session. A resumed
    /// agent names its session, so the daemon knows it from the start.
    /// Answers with `{"pane": id}`.
    StartAgent {
        harness: String,
        spec: String,
        session: Option<String>,
    },
    /// Stop an agent and take its pane away.
    CloseAgent {
        pane: u32,
    },
    /// A person's own typing, into a pane they are showing. Not an act.
    Input {
        pane: u32,
        bytes: Vec<u8>,
    },
    /// A message the person wrote, typed into a pane as a paste and sent
    /// with Enter once the pane has taken it. Not an act.
    Say {
        pane: u32,
        text: String,
    },
    Resize {
        pane: u32,
        rows: u16,
        cols: u16,
    },
    /// `form: "screen"` sends this client the pane's rendered screen as
    /// `pane.screen` frames, at most ten a second; `"none"` stops them.
    /// Watching resizes nothing (remote.md D2).
    Attach {
        pane: u32,
        form: String,
    },
    /// Put a prompt in front of the person. Answers with its pending id;
    /// nothing is typed until that is resolved.
    Stage {
        pane: u32,
        bytes: Vec<u8>,
        how: Handoff,
        what: String,
        why: String,
    },
    /// An act by name: `stop`, `seal`, `undo`, or one of a team's
    /// (`weave.…`). One that made, sent or checked an Ask (`ask`, `follow_up`,
    /// `send`, `proceed`, `eval`) is refused with `unsupported`.
    Act {
        act: String,
        unit: Option<String>,
        pane: Option<u32>,
        text: Option<String>,
        /// The Eval a Seal or a stop is of.
        eval: Option<String>,
        /// For an Eval, the harness that reads.
        start: Option<String>,
        /// What the person chose in a Seal's dialog.
        draft: Option<weft_core::ask::Draft>,
    },
    /// The exact wording, or the judgements, as RingFrame recorded them; or
    /// `what: "history"`, a pane's last `lines` of scrollback and screen as
    /// text (remote.md D7), where `unit` is empty; or `what: "sessions"`,
    /// the earlier sessions a page at a time.
    Read {
        what: String,
        unit: String,
        pane: Option<u32>,
        lines: Option<u64>,
        /// A conversation's cursors: the page before one, or what was
        /// added after one; for sessions, the page after one.
        before: Option<String>,
        after: Option<String>,
        /// What the earlier sessions are searched for, when anything.
        q: Option<String>,
    },
    /// The Updates view: `look` at RingFrame's configuration and
    /// every harness file, `locate` one whose program is at `path`, `run` one's
    /// setup or update, or `all` that is behind. Answered by `Event::Setup`,
    /// again at every step.
    Setup {
        act: String,
        harness: String,
        path: String,
    },
    /// The agents that could be started here: fresh, or picking up a session
    /// RingFrame has a receipt for.
    Available,
    /// Turn turbo mode on or off, for every project: `turbo` in
    /// `config.toml`. Agents started from now on follow it; one already
    /// running keeps the mode it was started in. Answers with `{"turbo": bool}`.
    Turbo {
        on: bool,
    },
    /// Weft's settings for this project: `config.toml`'s machine tables, this
    /// project's, what applies here, and what Weft did not read.
    ConfigGet,
    /// One key of `config.toml` set, or taken out when `value` is `None`:
    /// `scope` is `machine` (every project) or `project` (this one), `key` the
    /// path inside it. Applied to every open project at once, and every client
    /// is told (`Event::Config`). Answers as [`Call::ConfigGet`] does.
    ConfigSet {
        scope: String,
        key: Vec<String>,
        value: Option<Value>,
    },
    /// `weft remote`'s view, from the client whose hello names it
    /// `weft-remote`: kept, and sent to every client as `remote` (remote.md D8).
    RemoteView {
        view: Value,
    },
    /// An act for `weft remote` (`{act, …}`), from any other client: passed
    /// to it unchanged as `remote.act` (remote.md D8).
    Remote {
        act: Value,
    },
    /// Turn Weft's own "Start at login" on or off: the
    /// service runs `program --serve` with `path` as its `PATH`, the window's
    /// when it was turned on. Answers with `{"start_at_login": bool}`.
    StartAtLogin {
        on: bool,
        program: String,
        path: String,
    },
    /// Yes or no, by id. Whoever answers first answers for everyone.
    Resolve {
        pending: String,
        yes: bool,
        /// An Eval's yes, its work's agent first marking data and output in
        /// `.gitattributes` and `.gitignore`: the Eval opens when that
        /// agent's turn ends.
        mark: bool,
    },
    /// Open an Eval of a unit of work, `session:<id>` or `item:<id>` as
    /// `read review` names it, on what it did since its last one. Answers
    /// with `{"eval": id}` once its readers start. The same `request` sent
    /// again is answered with the Eval it opened.
    EvalOpen {
        unit: String,
        request: String,
        /// Who reads: the project's setting or the session's own when none.
        harness: Option<String>,
        model: Option<String>,
        effort: Option<String>,
    },
    /// Drop the Eval of the work `work` (its root Ask) held while its agent
    /// marks data and output. The agent's turn goes on.
    EvalCancel {
        work: String,
    },
    /// A newer Weft, `version`, is installed at `program`: the daemon starts
    /// again on it once no agent is running. Needs no hello, as `shutdown`,
    /// so a window of any version can say it.
    Update {
        version: String,
        program: String,
    },
    /// The person's decisions in this project, as its settings list them:
    /// answers with `weft_core::decisions::Decisions`.
    Decisions,
    /// Look again at which files an Eval of this project should skip
    /// (`.gitignore`, `.gitattributes`). Answers with `{"findings": [..]}`,
    /// the project's as `Event::Skip` says them, once the check is done.
    SkipCheck,
    /// Write one line a finding proposed into its file at the project's
    /// root: only a line the daemon's latest check proposed, never another.
    /// The check runs again; every client is told what it finds, and an
    /// open Eval dialog is sent again with its reads. Answers as
    /// [`Call::SkipCheck`] does.
    SkipAdd {
        file: String,
        line: String,
    },
    /// Close a project reopened after an unclean end, from a device or a
    /// window that has nothing to do in it. It closes as any
    /// project does once nobody is in it.
    Dismiss,
    /// The folder the person just picked, made ready when it has no Git:
    /// a repository with one commit, `init`, of its `.gitignore`, then
    /// RingFrame set up, on a job of kind `prepare`. Only from a window that
    /// opened it on the person's pick; nothing when it needs nothing.
    Prepare,
    /// A weave's verb. A lead's verb names its pane and that pane's
    /// `$WEFT_PANE_TOKEN`, and needs no `project.open`; `start` and `stop`
    /// name the folder they were run in. Run under a harness's shared
    /// server, whose `$WEFT_PANE` is the pane that started it, it also names
    /// the session the server says it runs for: weftd takes the pane holding
    /// that session, once it finds the caller is under that server.
    Weave {
        pane: Option<u32>,
        token: Option<String>,
        session: Option<String>,
        verb: WeaveVerb,
    },
    /// Start an agent with no terminal, in the project or in `folder`; or go
    /// on with `session`, a recorded one. Answers `{pane}`. An app that would
    /// ask for trust in the folder first starts nothing.
    StartSession {
        harness: String,
        session: Option<String>,
        folder: Option<String>,
    },
    /// Something for an agent with no terminal, named by its pane.
    Session {
        pane: u32,
        verb: SessionVerb,
    },
    /// Leave, without stopping anything.
    Detach,
    /// Stop every agent and end the session.
    Shutdown,
}

/// What a client asks of an agent that runs with no terminal.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionVerb {
    Prompt {
        text: String,
    },
    /// Something for a message in the inbox: `send` it now, `edit` it, which
    /// takes it out and answers its `text`, or `delete` it.
    Inbox {
        id: String,
        act: String,
    },
    /// Answer the request `ask`: allow it or not, once or where it offers it
    /// for this session, or for each of its questions the options picked or
    /// the person's own words.
    Answer {
        ask: u64,
        allow: bool,
        for_session: bool,
        picked: Vec<Vec<String>>,
    },
    /// End the turn that runs.
    Cancel,
    /// Change its model or its effort, by the app's own id.
    Pick {
        model: Option<String>,
        effort: Option<String>,
    },
    /// Open the app's own terminal on the session, in place of it.
    Terminal {
        rows: u16,
        cols: u16,
    },
    /// Close that terminal and take the session again.
    Back,
    /// Start it, when it does not run: the app's record of trust is read
    /// again.
    Resume,
    /// End it. It can be resumed.
    End,
}

impl SessionVerb {
    fn json(&self) -> Value {
        match self {
            SessionVerb::Prompt { text } => json!({"verb": "prompt", "text": text}),
            SessionVerb::Answer { ask, allow, for_session, picked } => {
                json!({"verb": "answer", "ask": ask, "allow": allow, "for_session": for_session,
                       "picked": picked})
            }
            SessionVerb::Inbox { id, act } => json!({"verb": "inbox", "id": id, "act": act}),
            SessionVerb::Cancel => json!({"verb": "cancel"}),
            SessionVerb::Pick { model, effort } => {
                json!({"verb": "pick", "model": model, "effort": effort})
            }
            SessionVerb::Terminal { rows, cols } => {
                json!({"verb": "terminal", "rows": rows, "cols": cols})
            }
            SessionVerb::Back => json!({"verb": "back"}),
            SessionVerb::Resume => json!({"verb": "resume"}),
            SessionVerb::End => json!({"verb": "end"}),
        }
    }

    /// The verb of what a client sent.
    pub fn of(p: &Value) -> Option<Self> {
        let s = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_string);
        let n = |k: &str| p.get(k).and_then(Value::as_u64);
        Some(match s("verb")?.as_str() {
            "prompt" => SessionVerb::Prompt { text: s("text")? },
            "answer" => SessionVerb::Answer {
                ask: n("ask")?,
                allow: p.get("allow")?.as_bool()?,
                for_session: p.get("for_session").and_then(Value::as_bool).unwrap_or(false),
                picked: serde_json::from_value(p.get("picked")?.clone()).ok()?,
            },
            "inbox" => SessionVerb::Inbox { id: s("id")?, act: s("act")? },
            "cancel" => SessionVerb::Cancel,
            "pick" => SessionVerb::Pick { model: s("model"), effort: s("effort") },
            "terminal" => {
                SessionVerb::Terminal { rows: n("rows")? as u16, cols: n("cols")? as u16 }
            }
            "back" => SessionVerb::Back,
            "resume" => SessionVerb::Resume,
            "end" => SessionVerb::End,
            _ => return None,
        })
    }
}

/// What `weft` asks of a weave.
#[derive(Debug, Clone, PartialEq)]
pub enum WeaveVerb {
    /// A new work item for `agent`, from the lead's words; or, `after` an
    /// item, its next step; with `build`, the goal that builds that plan.
    Ask {
        agent: String,
        from: Option<String>,
        after: Option<String>,
        text: String,
        build: Option<String>,
    },
    /// Take back a queued or staged step, by its id.
    Unask { step: String },
    /// Type `text` to the lead at `at` ("HH:MM", "HH:MMZ" or a duration),
    /// about `item`.
    Wake { item: String, at: String, text: String },
    /// Take back `item`'s wakes at the clock time `at` ("HH:MM" or "HH:MMZ").
    Unwake { item: String, at: String },
    /// The item is ready for the person; `not_done`, it ends without what
    /// it was for, and that is noted as something that went wrong.
    Ready { item: String, text: String, not_done: bool },
    /// The weave's state; an item's steps; a step's whole last reply.
    State { item: Option<String>, step: Option<String> },
    /// What the team's coach reads for its round: what went wrong since its
    /// last round, the Seals and Evals, and its earlier changes.
    Coach { name: String },
    /// The coach's change to the team's folder is made: `text`, in one line,
    /// what it changes. With `weft`, `text` is a defect of Weft's own, noted
    /// for the person, and no change.
    Learned { text: String, weft: bool },
    /// Run the weave's lead, in the project whose root holds `folder`.
    Start { folder: String, name: String },
    /// Stop the weave's lead.
    Stop { folder: String, name: String },
    /// Check the weave's folder against what is installed here.
    Check { folder: String, name: String },
    /// Write a new weave's folder from a template, or one agent's `lead:
    /// self` weave; without `write`, only say what it would write.
    New { folder: String, name: String, template: Option<String>, self_lead: bool, write: bool },
    /// One real round of the team, a test round, from its first trigger's
    /// words: the person's Test, never the pane making the team.
    Test { folder: String, name: String },
    /// The person's new text of one of the weave's files, `team.md` or
    /// `agents/<agent>.md`, written only when the file is still the one they
    /// read (`base`, its hash; none for a new file) and the folder reads
    /// with it. Never from a pane.
    Save { folder: String, name: String, file: String, text: String, base: Option<String> },
    /// The person's settings of a team, in its `team.md`: whether its run's
    /// Eval starts on its own, and whether its coach changes it on its own.
    /// Each one named is set; never from a pane.
    Settings { folder: String, name: String, auto_eval: Option<bool>, auto_coach: Option<bool> },
    /// The person's agent on `harness`, in a new pane with the `weave` skill,
    /// to make a new team, or to change the one `name` names. Never from a
    /// pane.
    Make { folder: String, harness: String, name: Option<String> },
    /// What the pane it is run in was opened to make, from that pane.
    Making,
    /// A weave's state, its test round's included, for the person
    /// and their agent.
    Status { folder: String, name: String },
    /// The person's Save beside a making pane: the team it made, or the
    /// draft it went on with, started; or the change it made, taken by the
    /// running team from its next step.
    Apply { folder: String, pane: u32 },
    /// A draft team's folder and state, taken out.
    Delete { folder: String, name: String },
}

impl WeaveVerb {
    fn to_json(&self) -> Value {
        match self {
            WeaveVerb::Ask { agent, from, after, text, build } => json!({"verb": "ask",
                "agent": agent, "from": from, "after": after, "text": text, "build": build}),
            WeaveVerb::Unask { step } => json!({"verb": "unask", "step": step}),
            WeaveVerb::Wake { item, at, text } => {
                json!({"verb": "wake", "item": item, "at": at, "text": text})
            }
            WeaveVerb::Unwake { item, at } => json!({"verb": "unwake", "item": item, "at": at}),
            WeaveVerb::Ready { item, text, not_done } => {
                json!({"verb": "ready", "item": item, "text": text, "not_done": not_done})
            }
            WeaveVerb::State { item, step } => json!({"verb": "state", "item": item, "step": step}),
            WeaveVerb::Coach { name } => json!({"verb": "coach", "name": name}),
            WeaveVerb::Learned { text, weft } => {
                json!({"verb": "learned", "text": text, "weft": weft})
            }
            WeaveVerb::Start { folder, name } => {
                json!({"verb": "start", "folder": folder, "name": name})
            }
            WeaveVerb::Stop { folder, name } => {
                json!({"verb": "stop", "folder": folder, "name": name})
            }
            WeaveVerb::Check { folder, name } => {
                json!({"verb": "check", "folder": folder, "name": name})
            }
            WeaveVerb::Test { folder, name } => {
                json!({"verb": "test", "folder": folder, "name": name})
            }
            WeaveVerb::New { folder, name, template, self_lead, write } => json!({"verb": "new",
                "folder": folder, "name": name, "template": template, "self": self_lead,
                "write": write}),
            WeaveVerb::Save { folder, name, file, text, base } => json!({"verb": "save",
                "folder": folder, "name": name, "file": file, "text": text, "base": base}),
            WeaveVerb::Settings { folder, name, auto_eval, auto_coach } => json!({
                "verb": "settings", "folder": folder, "name": name, "auto_eval": auto_eval,
                "auto_coach": auto_coach}),
            WeaveVerb::Make { folder, harness, name } => {
                json!({"verb": "make", "folder": folder, "harness": harness, "name": name})
            }
            WeaveVerb::Making => json!({"verb": "making"}),
            WeaveVerb::Status { folder, name } => {
                json!({"verb": "status", "folder": folder, "name": name})
            }
            WeaveVerb::Apply { folder, pane } => {
                json!({"verb": "apply", "folder": folder, "making": pane})
            }
            WeaveVerb::Delete { folder, name } => {
                json!({"verb": "delete", "folder": folder, "name": name})
            }
        }
    }

    /// The verb a `weave` call's params name, as [`Call::Weave`] carries it.
    pub fn of(p: &Value) -> Option<Self> {
        let s = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_string);
        Some(match p.get("verb")?.as_str()? {
            "ask" => WeaveVerb::Ask {
                agent: s("agent")?,
                from: s("from"),
                after: s("after"),
                text: s("text")?,
                build: s("build"),
            },
            "unask" => WeaveVerb::Unask { step: s("step")? },
            "wake" => WeaveVerb::Wake { item: s("item")?, at: s("at")?, text: s("text")? },
            "unwake" => WeaveVerb::Unwake { item: s("item")?, at: s("at")? },
            "ready" => WeaveVerb::Ready {
                item: s("item")?,
                text: s("text")?,
                not_done: p.get("not_done").and_then(Value::as_bool).unwrap_or(false),
            },
            "state" => WeaveVerb::State { item: s("item"), step: s("step") },
            "coach" => WeaveVerb::Coach { name: s("name")? },
            "learned" => WeaveVerb::Learned {
                text: s("text")?,
                weft: p.get("weft").and_then(Value::as_bool).unwrap_or(false),
            },
            "start" => WeaveVerb::Start { folder: s("folder")?, name: s("name")? },
            "stop" => WeaveVerb::Stop { folder: s("folder")?, name: s("name")? },
            "check" => WeaveVerb::Check { folder: s("folder")?, name: s("name")? },
            "test" => WeaveVerb::Test { folder: s("folder")?, name: s("name")? },
            "new" => WeaveVerb::New {
                folder: s("folder")?,
                name: s("name")?,
                template: s("template"),
                self_lead: p.get("self").and_then(Value::as_bool).unwrap_or(false),
                write: p.get("write").and_then(Value::as_bool).unwrap_or(false),
            },
            "save" => WeaveVerb::Save {
                folder: s("folder")?,
                name: s("name")?,
                file: s("file")?,
                text: s("text")?,
                base: s("base"),
            },
            "settings" => {
                let b = |k: &str| p.get(k).and_then(Value::as_bool);
                WeaveVerb::Settings {
                    folder: s("folder")?,
                    name: s("name")?,
                    auto_eval: b("auto_eval"),
                    auto_coach: b("auto_coach"),
                }
            }
            "make" => {
                WeaveVerb::Make { folder: s("folder")?, harness: s("harness")?, name: s("name") }
            }
            "making" => WeaveVerb::Making,
            "status" => WeaveVerb::Status { folder: s("folder")?, name: s("name")? },
            "apply" => WeaveVerb::Apply { folder: s("folder")?, pane: pane_of(p)? },
            "delete" => WeaveVerb::Delete { folder: s("folder")?, name: s("name")? },
            _ => return None,
        })
    }
}

/// A making pane, as `apply` and `cancel` name it: `making`, since a
/// `weave` call's own `pane` is the pane it is run from.
fn pane_of(p: &Value) -> Option<u32> {
    p.get("making")?.as_u64()?.try_into().ok()
}

/// A dialog's yes button: the words key it says, and whether it stops
/// something (amber).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Go {
    pub word: String,
    pub warn: bool,
}

/// Something the machine is doing that takes a while, as it stands: its
/// steps, how far along it is, and how it ended. Sent whole each time.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Job {
    /// Unique for this daemon's run: `job_17`.
    pub id: String,
    /// What it is, as its words name it: `eval_open`, `readers`, `seal`,
    /// `seal_check`, `send`, `ask`, `undo`, `update` (RingFrame, Sense or a
    /// harness, named in `on.harness`), `remote`.
    pub kind: String,
    /// What it is about.
    #[serde(default)]
    pub on: JobOn,
    /// The call that began it, on the copy sent to the client that made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<u64>,
    pub steps: Vec<JobStep>,
    /// How much is done, 0 to 1, when the machine can tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share: Option<f32>,
    /// Milliseconds since it began, as of this message.
    pub age_ms: u64,
    /// How it ended; none while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<JobEnd>,
}

/// What a job is about; each part only when it has one.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct JobOn {
    /// The work, by its root Ask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eval: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
}

/// One step of a job, in words a person reads.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct JobStep {
    /// Its words, as a key of `words.json`.
    pub key: String,
    /// The values its words take: `{harness}`, `{agent}`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub args: std::collections::BTreeMap<String, String>,
    pub state: StepState,
    /// Milliseconds it took, or has taken so far.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    /// How many of how many, when it counts something.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    /// What it counts: `files`, `bytes`, `readers`, `reads`, `steps`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepState {
    Done,
    Now,
    Next,
    Failed,
    Skipped,
}

/// A pane Weft opened, until its agent is ready and has taken what Weft
/// typed into it; or any pane whose agent never took what Weft typed.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Opening {
    pub pane: u32,
    /// Its steps, as a job's: started, ready, typed, taken.
    pub steps: Vec<JobStep>,
    /// Milliseconds since it began, when sent: each device times it itself.
    pub age_ms: u64,
    /// Its agent never took what Weft typed: it asks its person.
    #[serde(default)]
    pub stuck: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct JobEnd {
    pub ok: bool,
    /// Why it failed, in the words of what refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// Something that happened. Unsolicited, to every client of that project.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The panes of the project just opened, in order.
    Panes {
        panes: Vec<PaneInfo>,
    },
    /// What a harness printed, as chunk `seq` of its pane.
    Output {
        pane: u32,
        seq: u64,
        bytes: Vec<u8>,
    },
    /// A pane's screen, to the one client that attached to it: escape codes
    /// that draw the whole screen (`full`) or turn the last frame into this
    /// one, as of the pane's chunk `seq` (remote.md D3).
    Screen {
        pane: u32,
        seq: u64,
        full: bool,
        rows: u16,
        cols: u16,
        bytes: Vec<u8>,
    },
    Added {
        pane: u32,
        harness: String,
        spec: String,
        /// Started in turbo mode.
        turbo: bool,
    },
    Exited {
        pane: u32,
    },
    /// The board, the Eval record behind each check, and the record as
    /// units of work. Sent on opening a project and whenever the
    /// ledger moves, so nothing reads a file to draw a frame.
    Units {
        units: Vec<Unit>,
        records: Value,
        work: weft_core::work::Work,
    },
    /// Something is waiting on a person. Every attached client is told.
    Pending {
        id: String,
        pane: u32,
        what: String,
        why: String,
        payload: Vec<u8>,
        /// Its yes button, when not Send.
        go: Option<Go>,
    },
    /// Which files an Eval of this project should skip, as the latest check
    /// found them: each with the line that keeps it out. A nested
    /// repository is said only in an Eval dialog's reads, never here.
    Skip {
        findings: Vec<weft_core::skip::Finding>,
    },
    /// A job moved: began, went on a step or a count, or ended.
    Progress {
        job: Job,
    },
    /// It was answered. Once.
    Resolved {
        id: String,
        yes: bool,
    },
    /// A prompt was typed, or was not, and why not.
    Injected {
        pane: u32,
        refusal: Option<String>,
        /// It was typed and sent, and RingFrame would not record that it
        /// went: why, in RingFrame's words.
        unrecorded: Option<String>,
    },
    /// What each harness is short of here, by the name RingFrame records.
    Readiness {
        states: Value,
    },
    /// Each pane Weft is opening, or whose agent never took what Weft typed:
    /// all of them, whenever one changed. None, when none is.
    Opening {
        panes: Vec<Opening>,
    },
    /// The RingFrame view, as it stands.
    Setup {
        view: Value,
    },
    /// Whether RingFrame is set up in this project, what it still needs if
    /// not, and why an Ask could not finish here, asked again with it.
    Workspace {
        setup: Option<weft_core::workspace::Needs>,
        gap: Option<String>,
    },
    /// `weft remote`'s view, as it last published it.
    Remote {
        view: Value,
    },
    /// An act a client asked of `weft remote`, as it was asked; sent only to
    /// `weft remote`.
    RemoteAct {
        act: Value,
    },
    /// The person typed into Weft on this machine, at `at` (milliseconds):
    /// sent to every client, at most once in ten seconds (remote.md D6).
    /// A project's turbo switch changed: agents started from now on run so.
    Turbo {
        on: bool,
    },
    /// `config.toml` changed: this project's settings, as `config.get`
    /// answers them.
    Config {
        config: Value,
    },
    /// Weft's "Start at login" was turned on or off, to every client.
    StartAtLogin {
        on: bool,
    },
    /// A newer Weft is installed and waits for no agent to be running, or
    /// none does.
    Update {
        version: Option<String>,
    },
    /// A weave of this project, running or not, as clients show it, each
    /// time it changes: its state as weftd keeps it (`state.json`), its
    /// files with their hashes, its team and agents as they read, and each
    /// agent's state now.
    Weave {
        state: Value,
    },
    /// An agent that runs with no terminal, as it stands, each time that
    /// changes: where it runs, its turn, what it asks, its model.
    Session {
        state: Value,
    },
    /// Something such an agent said or did, as it came.
    Said {
        pane: u32,
        said: Value,
    },
    /// The project was reopened after an unclean end at `since`
    /// (milliseconds), or no longer only that: someone acted in it.
    Reopened {
        since: Option<i64>,
    },
    Presence {
        at: i64,
    },
    /// Each agent's state, as its hooks reported it: one per pane, in order;
    /// what moved in the sessions carried as they are (the running, those
    /// panes hold, and the newest ended): the rows that changed or came, and the keys of those that
    /// went ([`weft_core::sessions::Row::key`]); how many earlier sessions
    /// there are, read a page at a time; and the Mac's distance from UTC, in
    /// milliseconds, so every client reads a time and a date group as the
    /// Mac does.
    Agents {
        panes: Vec<Option<Turn>>,
        /// Whether the person read each pane's wait, in the same order: a
        /// pane whose agent needs no one is never read.
        read: Vec<bool>,
        changed: Vec<weft_core::sessions::Row>,
        gone: Vec<String>,
        earlier: usize,
        zone: i64,
    },
    /// One hook, from `weft signal` to the daemon: sent one way
    /// on a connection of its own, and answered by nothing.
    Signal(Box<weft_core::signal::Sent>),
}

/// One line on the wire: a call, its answer, or an event.
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Call { id: u64, call: Call },
    Result { id: u64, result: Value },
    Error { id: u64, code: String, message: String },
    Event(Event),
}

// --- bytes in a text protocol ------------------------------------------------

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Pane output is arbitrary bytes and JSON holds text, so what crosses is
/// base64. A third larger, and paid only by a client that asked for output.
fn b64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() {
                ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

fn un_b64(text: &str) -> Option<Vec<u8>> {
    let (mut acc, mut bits) = (0u32, 0u8);
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for ch in text.bytes() {
        let six = match ch {
            b'A'..=b'Z' => ch - b'A',
            b'a'..=b'z' => ch - b'a' + 26,
            b'0'..=b'9' => ch - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => continue,
            _ => return None,
        };
        acc = acc << 6 | six as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn handoff_json(how: &Handoff) -> Value {
    match how {
        Handoff::Whole => json!({"kind": "whole"}),
        Handoff::TypeCommand { command, at } => {
            json!({"kind": "type", "command": command, "at": at})
        }
        Handoff::EnterMode { command, at, active } => {
            json!({"kind": "mode", "command": command, "at": at, "active": active})
        }
    }
}

fn handoff_of(v: &Value) -> Option<Handoff> {
    let command = v.get("command").and_then(Value::as_str).map(str::to_string);
    let at = v.get("at").and_then(Value::as_u64).map(|n| n as usize);
    match v.get("kind")?.as_str()? {
        "whole" => Some(Handoff::Whole),
        "type" => Some(Handoff::TypeCommand { command: command?, at: at? }),
        "mode" => Some(Handoff::EnterMode {
            command: command?,
            at: at?,
            active: v.get("active")?.as_str()?.to_string(),
        }),
        _ => None,
    }
}

// --- the method names --------------------------------------------------------

impl Call {
    fn parts(&self) -> (&'static str, Value) {
        match self {
            Call::Hello { client, protocol } => {
                ("hello", json!({"client": client, "protocol": protocol}))
            }
            Call::Open { path, rows, cols, raw } => (
                "project.open",
                json!({"path": path, "rows": rows, "cols": cols,
                       "output": if *raw { "raw" } else { "none" }}),
            ),
            Call::StartAgent { harness, spec, session } => {
                ("agent.start", json!({"harness": harness, "spec": spec, "session": session}))
            }
            Call::CloseAgent { pane } => ("agent.close", json!({"pane": pane})),
            Call::Input { pane, bytes } => {
                ("pane.input", json!({"pane": pane, "bytes": b64(bytes)}))
            }
            Call::Say { pane, text } => ("pane.say", json!({"pane": pane, "text": text})),
            Call::Resize { pane, rows, cols } => {
                ("pane.resize", json!({"pane": pane, "rows": rows, "cols": cols}))
            }
            Call::Attach { pane, form } => ("pane.attach", json!({"pane": pane, "form": form})),
            Call::Stage { pane, bytes, how, what, why } => (
                "stage",
                json!({"pane": pane, "bytes": b64(bytes), "how": handoff_json(how),
                       "what": what, "why": why}),
            ),
            Call::Act { act, unit, pane, text, eval, start, draft } => (
                "act",
                json!({"act": act, "unit": unit, "pane": pane, "text": text, "eval": eval,
                       "start": start, "draft": draft}),
            ),
            Call::Read { what, unit, pane, lines, before, after, q } => (
                "read",
                json!({"what": what, "unit": unit, "pane": pane, "lines": lines,
                       "before": before, "after": after, "q": q}),
            ),
            Call::Setup { act, harness, path } => {
                ("setup", json!({"act": act, "harness": harness, "path": path}))
            }
            Call::Available => ("agents.available", json!({})),
            Call::Turbo { on } => ("project.turbo", json!({"on": on})),
            Call::ConfigGet => ("config.get", json!({})),
            Call::ConfigSet { scope, key, value } => {
                ("config.set", json!({"scope": scope, "key": key, "value": value}))
            }
            Call::RemoteView { view } => ("remote.view", json!({"view": view})),
            Call::Remote { act } => ("remote", act.clone()),
            Call::StartAtLogin { on, program, path } => {
                ("service.login", json!({"on": on, "program": program, "path": path}))
            }
            Call::Resolve { pending, yes, mark } => {
                let mut p = json!({"pending": pending, "yes": yes});
                if *mark {
                    p["mark"] = json!(true);
                }
                ("pending.resolve", p)
            }
            Call::EvalOpen { unit, request, harness, model, effort } => (
                "eval.open",
                json!({"unit": unit, "request": request, "harness": harness, "model": model,
                       "effort": effort}),
            ),
            Call::EvalCancel { work } => ("eval.cancel", json!({"work": work})),
            Call::Weave { pane, token, session, verb } => {
                let mut p = verb.to_json();
                p["pane"] = json!(pane);
                p["token"] = json!(token);
                if let Some(session) = session {
                    p["session"] = json!(session);
                }
                ("weave", p)
            }
            Call::Detach => ("detach", json!({})),
            Call::Dismiss => ("project.dismiss", json!({})),
            Call::Prepare => ("project.prepare", json!({})),
            Call::StartSession { harness, session, folder } => {
                ("session.start", json!({"harness": harness, "session": session, "folder": folder}))
            }
            Call::Session { pane, verb } => {
                let mut p = verb.json();
                p["pane"] = json!(pane);
                ("session", p)
            }
            Call::SkipCheck => ("skip.check", json!({})),
            Call::Decisions => ("decisions.list", json!({})),
            Call::SkipAdd { file, line } => ("skip.add", json!({"file": file, "line": line})),
            Call::Update { version, program } => {
                ("update", json!({"version": version, "program": program}))
            }
            Call::Shutdown => ("shutdown", json!({})),
        }
    }

    fn of(method: &str, p: &Value) -> Option<Self> {
        let s = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_string);
        let n = |k: &str| p.get(k).and_then(Value::as_u64);
        let bytes = |k: &str| un_b64(p.get(k)?.as_str()?);
        Some(match method {
            "hello" => Call::Hello { client: s("client")?, protocol: n("protocol")? },
            "project.open" => Call::Open {
                path: s("path")?,
                rows: n("rows")? as u16,
                cols: n("cols")? as u16,
                raw: match s("output").as_deref() {
                    None | Some("raw") => true,
                    Some("none") => false,
                    Some(_) => return None,
                },
            },
            "agent.start" => {
                Call::StartAgent { harness: s("harness")?, spec: s("spec")?, session: s("session") }
            }
            "agent.close" => Call::CloseAgent { pane: n("pane")? as u32 },
            "session.start" => Call::StartSession {
                harness: s("harness")?,
                session: s("session"),
                folder: s("folder"),
            },
            "session" => Call::Session { pane: n("pane")? as u32, verb: SessionVerb::of(p)? },
            "pane.input" => Call::Input { pane: n("pane")? as u32, bytes: bytes("bytes")? },
            "pane.say" => Call::Say { pane: n("pane")? as u32, text: s("text")? },
            "pane.resize" => Call::Resize {
                pane: n("pane")? as u32,
                rows: n("rows")? as u16,
                cols: n("cols")? as u16,
            },
            "pane.attach" => Call::Attach { pane: n("pane")? as u32, form: s("form")? },
            "stage" => Call::Stage {
                pane: n("pane")? as u32,
                bytes: bytes("bytes")?,
                how: handoff_of(p.get("how")?)?,
                what: s("what")?,
                why: s("why")?,
            },
            "act" => Call::Act {
                act: s("act")?,
                unit: s("unit"),
                pane: n("pane").map(|n| n as u32),
                text: s("text"),
                eval: s("eval"),
                start: s("start"),
                draft: p.get("draft").and_then(|d| serde_json::from_value(d.clone()).ok()),
            },
            "read" => Call::Read {
                what: s("what")?,
                unit: s("unit").unwrap_or_default(),
                pane: n("pane").map(|n| n as u32),
                lines: n("lines"),
                before: s("before"),
                after: s("after"),
                q: s("q"),
            },
            "setup" => Call::Setup {
                act: s("act")?,
                harness: s("harness").unwrap_or_default(),
                path: s("path").unwrap_or_default(),
            },
            "agents.available" => Call::Available,
            "project.turbo" => Call::Turbo { on: p.get("on")?.as_bool()? },
            "config.get" => Call::ConfigGet,
            "config.set" => Call::ConfigSet {
                scope: s("scope")?,
                key: p
                    .get("key")?
                    .as_array()?
                    .iter()
                    .map(|k| k.as_str().map(str::to_string))
                    .collect::<Option<_>>()?,
                value: p.get("value").filter(|v| !v.is_null()).cloned(),
            },
            "remote.view" => Call::RemoteView { view: p.get("view")?.clone() },
            "remote" => {
                p.get("act")?.as_str()?;
                Call::Remote { act: p.clone() }
            }
            "service.login" => Call::StartAtLogin {
                on: p.get("on")?.as_bool()?,
                program: s("program").unwrap_or_default(),
                path: s("path").unwrap_or_default(),
            },
            "pending.resolve" => Call::Resolve {
                pending: s("pending")?,
                yes: p.get("yes")?.as_bool()?,
                mark: p.get("mark").and_then(Value::as_bool).unwrap_or(false),
            },
            "eval.open" => Call::EvalOpen {
                unit: s("unit")?,
                request: s("request")?,
                harness: s("harness"),
                model: s("model"),
                effort: s("effort"),
            },
            "eval.cancel" => Call::EvalCancel { work: s("work")? },
            "weave" => Call::Weave {
                pane: n("pane").map(|n| n as u32),
                token: s("token"),
                session: s("session"),
                verb: WeaveVerb::of(p)?,
            },
            "detach" => Call::Detach,
            "project.dismiss" => Call::Dismiss,
            "project.prepare" => Call::Prepare,
            "skip.check" => Call::SkipCheck,
            "decisions.list" => Call::Decisions,
            "skip.add" => Call::SkipAdd { file: s("file")?, line: s("line")? },
            "update" => Call::Update { version: s("version")?, program: s("program")? },
            "shutdown" => Call::Shutdown,
            _ => return None,
        })
    }
}

impl Event {
    fn parts(&self) -> (&'static str, Value) {
        match self {
            Event::Panes { panes } => ("panes", json!({"panes": panes_json(panes)})),
            Event::Output { pane, seq, bytes } => {
                ("pane.output", json!({"pane": pane, "seq": seq, "bytes": b64(bytes)}))
            }
            Event::Screen { pane, seq, full, rows, cols, bytes } => (
                "pane.screen",
                json!({"pane": pane, "seq": seq, "full": full, "rows": rows, "cols": cols,
                       "bytes": b64(bytes)}),
            ),
            Event::Added { pane, harness, spec, turbo } => (
                "pane.added",
                json!({"pane": pane, "harness": harness, "spec": spec, "turbo": turbo}),
            ),
            Event::Exited { pane } => ("pane.exited", json!({"pane": pane})),
            Event::Units { units, records, work } => {
                ("units", json!({"units": units, "records": records, "work": work}))
            }
            Event::Pending { id, pane, what, why, payload, go } => {
                ("pending.added", pending_json(id, *pane, what, why, payload, go.as_ref()))
            }
            Event::Progress { job } => ("progress", json!({"job": job})),
            Event::Skip { findings } => ("skip", json!({"findings": findings})),
            Event::Resolved { id, yes } => ("pending.resolved", json!({"id": id, "yes": yes})),
            Event::Injected { pane, refusal, unrecorded } => {
                ("injected", json!({"pane": pane, "refusal": refusal, "unrecorded": unrecorded}))
            }
            Event::Presence { at } => ("presence", json!({"at": at})),
            Event::Turbo { on } => ("turbo", json!({"on": on})),
            Event::Config { config } => ("config", config.clone()),
            Event::StartAtLogin { on } => ("start_at_login", json!({"on": on})),
            Event::Reopened { since } => ("project.reopened", json!({"since": since})),
            Event::Weave { state } => ("weave.state", state.clone()),
            Event::Session { state } => ("session.state", state.clone()),
            Event::Said { pane, said } => ("session.said", json!({"pane": pane, "said": said})),
            Event::Update { version } => ("update.waiting", json!({"version": version})),
            Event::Remote { view } => ("remote", json!({"view": view})),
            Event::RemoteAct { act } => ("remote.act", act.clone()),
            Event::Readiness { states } => ("readiness", json!({"states": states})),
            Event::Opening { panes } => ("panes.opening", json!({"panes": panes})),
            Event::Setup { view } => ("setup", json!({"view": view})),
            Event::Workspace { setup, gap } => ("workspace", json!({"setup": setup, "gap": gap})),
            Event::Agents { panes, read, changed, gone, earlier, zone } => (
                "agents",
                json!({"panes": panes, "read": read, "changed": changed, "gone": gone,
                       "earlier": earlier, "zone": zone}),
            ),
            Event::Signal(sent) => ("signal", serde_json::to_value(sent).unwrap_or_default()),
        }
    }

    fn of(method: &str, p: &Value) -> Option<Self> {
        let s = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_string);
        let n = |k: &str| p.get(k).and_then(Value::as_u64);
        Some(match method {
            "panes" => Event::Panes { panes: panes_of(p.get("panes")?)? },
            "pane.output" => Event::Output {
                pane: n("pane")? as u32,
                seq: n("seq")?,
                bytes: un_b64(p.get("bytes")?.as_str()?)?,
            },
            "pane.screen" => Event::Screen {
                pane: n("pane")? as u32,
                seq: n("seq")?,
                full: p.get("full")?.as_bool()?,
                rows: n("rows")? as u16,
                cols: n("cols")? as u16,
                bytes: un_b64(p.get("bytes")?.as_str()?)?,
            },
            "pane.added" => Event::Added {
                pane: n("pane")? as u32,
                harness: s("harness")?,
                spec: s("spec")?,
                turbo: p.get("turbo").and_then(Value::as_bool).unwrap_or(false),
            },
            "pane.exited" => Event::Exited { pane: n("pane")? as u32 },
            "units" => Event::Units {
                units: serde_json::from_value(p.get("units")?.clone()).ok()?,
                records: p.get("records").cloned().unwrap_or_else(|| json!({})),
                work: serde_json::from_value(p.get("work").cloned().unwrap_or_default())
                    .unwrap_or_default(),
            },
            "pending.added" => Event::Pending {
                id: s("id")?,
                pane: n("pane")? as u32,
                what: s("what")?,
                why: s("why")?,
                payload: un_b64(p.get("payload")?.as_str()?)?,
                go: p.get("go").filter(|g| !g.is_null()).and_then(|g| {
                    Some(Go {
                        word: g.get("word")?.as_str()?.to_string(),
                        warn: g.get("warn").and_then(Value::as_bool).unwrap_or(false),
                    })
                }),
            },
            "progress" => {
                Event::Progress { job: serde_json::from_value(p.get("job")?.clone()).ok()? }
            }
            "skip" => {
                Event::Skip { findings: serde_json::from_value(p.get("findings")?.clone()).ok()? }
            }
            "pending.resolved" => Event::Resolved { id: s("id")?, yes: p.get("yes")?.as_bool()? },
            "presence" => Event::Presence { at: p.get("at")?.as_i64()? },
            "turbo" => Event::Turbo { on: p.get("on")?.as_bool()? },
            "config" => Event::Config { config: p.clone() },
            "start_at_login" => Event::StartAtLogin { on: p.get("on")?.as_bool()? },
            "project.reopened" => Event::Reopened { since: p.get("since")?.as_i64() },
            "weave.state" => Event::Weave { state: p.clone() },
            "session.state" => Event::Session { state: p.clone() },
            "session.said" => Event::Said { pane: n("pane")? as u32, said: p.get("said")?.clone() },
            "update.waiting" => {
                Event::Update { version: p.get("version")?.as_str().map(str::to_string) }
            }
            "remote" => Event::Remote { view: p.get("view")?.clone() },
            "remote.act" => {
                p.get("act")?.as_str()?;
                Event::RemoteAct { act: p.clone() }
            }
            "readiness" => Event::Readiness { states: p.get("states")?.clone() },
            "panes.opening" => {
                Event::Opening { panes: serde_json::from_value(p.get("panes")?.clone()).ok()? }
            }
            "setup" => Event::Setup { view: p.get("view")?.clone() },
            "workspace" => Event::Workspace {
                setup: serde_json::from_value(p.get("setup")?.clone()).ok()?,
                gap: s("gap"),
            },
            "agents" => Event::Agents {
                panes: serde_json::from_value(p.get("panes")?.clone()).ok()?,
                read: p
                    .get("read")
                    .and_then(|r| serde_json::from_value(r.clone()).ok())
                    .unwrap_or_default(),
                changed: serde_json::from_value(p.get("changed")?.clone()).ok()?,
                gone: serde_json::from_value(p.get("gone")?.clone()).ok()?,
                earlier: n("earlier").unwrap_or(0) as usize,
                zone: p.get("zone").and_then(Value::as_i64).unwrap_or(0),
            },
            "signal" => Event::Signal(Box::new(serde_json::from_value(p.clone()).ok()?)),
            "injected" => Event::Injected {
                pane: n("pane")? as u32,
                refusal: p.get("refusal")?.as_str().map(str::to_string),
                unrecorded: s("unrecorded"),
            },
            _ => return None,
        })
    }
}

/// A pane's screen as `project.open` gives it to a `raw` client: escape
/// codes that draw it, history and all, on a fresh terminal of `rows` ×
/// `cols`, as of the pane's chunk `seq`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenScreen {
    pub pane: u32,
    pub seq: u64,
    pub rows: u16,
    pub cols: u16,
    pub bytes: Vec<u8>,
}

pub fn screen_json(s: &OpenScreen) -> Value {
    json!({"pane": s.pane, "seq": s.seq, "rows": s.rows, "cols": s.cols, "bytes": b64(&s.bytes)})
}

/// Reads one back.
pub fn screen_of(v: &Value) -> Option<OpenScreen> {
    let n = |k: &str| v.get(k).and_then(Value::as_u64);
    Some(OpenScreen {
        pane: n("pane")? as u32,
        seq: n("seq")?,
        rows: n("rows")? as u16,
        cols: n("cols")? as u16,
        bytes: un_b64(v.get("bytes")?.as_str()?)?,
    })
}

/// A pending as `project.open` lists it: the shape `pending.added` carries.
pub fn pending_json(
    id: &str,
    pane: u32,
    what: &str,
    why: &str,
    payload: &[u8],
    go: Option<&Go>,
) -> Value {
    let go = go.map(|g| json!({"word": g.word, "warn": g.warn}));
    json!({"id": id, "pane": pane, "what": what, "why": why, "payload": b64(payload),
           "go": go})
}

/// Reads one back, as the event it would have been.
pub fn pending_of(v: &Value) -> Option<Event> {
    Event::of("pending.added", v)
}

/// Panes as they go on the wire. One shape, whether in a result or an event.
pub fn panes_json(panes: &[PaneInfo]) -> Value {
    Value::Array(
        panes
            .iter()
            .map(|p| {
                json!({"pane": p.pane, "harness": p.harness, "spec": p.spec, "running": p.running,
                       "turbo": p.turbo, "judge": p.judge})
            })
            .collect(),
    )
}

pub fn panes_of(v: &Value) -> Option<Vec<PaneInfo>> {
    v.as_array()?
        .iter()
        .map(|p| {
            Some(PaneInfo {
                pane: p.get("pane")?.as_u64()? as u32,
                harness: p.get("harness")?.as_str()?.to_string(),
                spec: p.get("spec")?.as_str()?.to_string(),
                running: p.get("running")?.as_bool()?,
                turbo: p.get("turbo").and_then(Value::as_bool).unwrap_or(false),
                judge: p.get("judge").and_then(Value::as_str).map(str::to_string),
            })
        })
        .collect()
}

impl Line {
    /// One line, newline included.
    pub fn encode(&self) -> Vec<u8> {
        let v = match self {
            Line::Call { id, call } => {
                let (method, params) = call.parts();
                json!({"id": id, "method": method, "params": params})
            }
            Line::Result { id, result } => json!({"id": id, "result": result}),
            Line::Error { id, code, message } => {
                json!({"id": id, "error": {"code": code, "message": message}})
            }
            Line::Event(e) => {
                let (method, params) = e.parts();
                json!({"method": method, "params": params})
            }
        };
        let mut out = serde_json::to_vec(&v).unwrap_or_default();
        out.push(b'\n');
        out
    }

    pub fn decode(line: &[u8]) -> Option<Self> {
        let v: Value = serde_json::from_slice(line).ok()?;
        let id = v.get("id").and_then(Value::as_u64);
        if let Some(err) = v.get("error") {
            return Some(Line::Error {
                id: id?,
                code: err.get("code")?.as_str()?.to_string(),
                message: err.get("message")?.as_str()?.to_string(),
            });
        }
        if let Some(result) = v.get("result") {
            return Some(Line::Result { id: id?, result: result.clone() });
        }
        let method = v.get("method")?.as_str()?;
        let params = v.get("params").cloned().unwrap_or_else(|| json!({}));
        match id {
            Some(id) => Some(Line::Call { id, call: Call::of(method, &params)? }),
            None => Some(Line::Event(Event::of(method, &params)?)),
        }
    }
}

// --- where it listens --------------------------------------------------------
/// Where a project's session listens. One session per project directory.
/// A Unix socket path is length-limited by `sun_path` — 104 bytes on macOS,
/// 108 on Linux — and the limit is on the path, not on the name. A deep
/// `TMPDIR`, which an isolated host environment routinely has, overruns it.
const SUN_LEN: usize = 100;

/// Where the daemon listens. One per machine, so one name.
pub fn socket_path() -> PathBuf {
    let base =
        std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    socket_path_in(&base, "weft.sock".to_string())
}

fn socket_path_in(base: &Path, name: String) -> PathBuf {
    let chosen = base.join("weft").join(&name);
    if chosen.as_os_str().len() <= SUN_LEN {
        return chosen;
    }
    // Too deep to bind. `/tmp` is the one directory that is always short.
    PathBuf::from("/tmp").join("weft").join(name)
}

/// A socket of one's own, for a test or a probe that starts its own daemon.
///
/// The real one is per machine, which is the point of it — so anything that
/// wants a daemon to itself has to say so rather than quietly taking the
/// machine's and fighting whatever else is running.
///
/// It is alone in a folder of its own, so what a daemon keeps beside its
/// configuration (`projects.json`, receipts) is that daemon's alone: a daemon
/// reopens the projects its folder lists, never another's.
pub fn private_socket(name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    let dir = format!("{name}-{}-{n}", std::process::id());
    let socket = socket_path_in(&std::env::temp_dir(), format!("{dir}/d.sock"));
    if let Some(folder) = socket.parent() {
        // Process ids come round again: what an earlier run left in a folder
        // of this name was another daemon's.
        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::create_dir_all(folder);
    }
    socket
}

/// Is a session already listening there?
pub fn is_live(socket: &Path) -> bool {
    socket.exists() && UnixStream::connect(socket).is_ok()
}

/// Stop the daemon at `socket`, whatever protocol it speaks. `shutdown`
/// needs no hello, so a newer `weft` stops an older daemon it could not
/// otherwise talk to, as an upgrade does before starting the new one.
pub fn stop(socket: &Path) -> io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    send(&mut stream, &Line::Call { id: 1, call: Call::Shutdown }.encode())?;
    // Its whole answer, or the connection closing as it stops.
    stream.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
    let _ = BufReader::new(stream).read_line(&mut String::new());
    Ok(())
}

/// Like `stop`, it needs no hello, so an older daemon is told by a newer
/// one. Tell the daemon at `socket` that Weft `version` is installed at
/// `program`. Its refusal, when it refused.
pub fn tell_update(socket: &Path, version: &str, program: &Path) -> io::Result<Result<(), String>> {
    let mut stream = UnixStream::connect(socket)?;
    let call =
        Call::Update { version: version.into(), program: program.to_string_lossy().into_owned() };
    send(&mut stream, &Line::Call { id: 1, call }.encode())?;
    stream.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    Ok(match Line::decode(line.as_bytes()) {
        Some(Line::Error { message, .. }) => Err(message),
        _ => Ok(()),
    })
}

/// Drop a stale socket so a new server can bind.
pub fn clear_dead(socket: &Path) {
    if socket.exists() && UnixStream::connect(socket).is_err() {
        let _ = std::fs::remove_file(socket);
    }
}

pub fn send(w: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    w.write_all(bytes)?;
    w.flush()
}

/// Lines off a socket, one JSON object each.
pub struct Lines<R> {
    inner: BufReader<R>,
}

impl<R: Read> Lines<R> {
    pub fn new(inner: R) -> Self {
        Self { inner: BufReader::new(inner) }
    }

    /// The next message, or `None` at the end. A line that does not parse is
    /// skipped: one client's bad message is not the session's problem.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> io::Result<Option<Line>> {
        loop {
            let mut buf = Vec::new();
            let n = self.inner.by_ref().take(MAX_LINE as u64).read_until(b'\n', &mut buf)?;
            if n == 0 {
                return Ok(None);
            }
            if let Some(line) = Line::decode(&buf) {
                return Ok(Some(line));
            }
        }
    }
}

#[cfg(test)]
mod where_it_listens {
    use super::*;

    #[test]
    fn one_machine_has_one_socket() {
        // It used to be one per project, with the project hashed into the
        // name. One daemon holds every project now, and a client says which
        // it wants when it attaches.
        assert_eq!(socket_path(), socket_path(), "stable");
        assert!(socket_path().to_string_lossy().ends_with("weft.sock"));
    }

    #[test]
    fn a_deep_tmpdir_still_yields_a_path_a_socket_can_bind() {
        // Found by the W3 probe: an isolated host environment puts TMPDIR deep
        // enough that the socket path overran sun_path and no session started.
        let deep = std::path::Path::new(
            "/Users/someone/Documents/projects/example/sandbox/hosts/harness/run30/runtime/tmp",
        );
        let path = socket_path_in(deep, "7e1ede271e5eceef.sock".into());
        assert!(
            path.as_os_str().len() <= SUN_LEN,
            "{} is {} bytes",
            path.display(),
            path.as_os_str().len()
        );
    }

    #[test]
    fn a_socket_nothing_is_listening_on_is_not_a_live_session() {
        let path = std::env::temp_dir().join(format!("weft-dead-{}.sock", std::process::id()));
        std::fs::write(&path, b"").unwrap();
        assert!(!is_live(&path), "a leftover file is not a server");
        clear_dead(&path);
        assert!(!path.exists(), "and it is cleared out of the way");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(line: Line) {
        let wire = line.encode();
        assert_eq!(*wire.last().expect("a line"), b'\n', "one line, newline ended");
        assert_eq!(Line::decode(&wire), Some(line));
    }

    #[test]
    fn every_call_survives_the_wire() {
        for call in [
            Call::Hello { client: "weft-desktop/0.1".into(), protocol: PROTOCOL },
            Call::Open { path: "/home/me/work/a thing".into(), rows: 40, cols: 120, raw: true },
            Call::Open { path: "/home/me/work".into(), rows: 40, cols: 120, raw: false },
            Call::StartAgent {
                harness: "codex".into(),
                spec: "codex resume 01a0".into(),
                session: Some("01a0".into()),
            },
            Call::StartAgent { harness: "codex".into(), spec: "codex".into(), session: None },
            Call::CloseAgent { pane: 3 },
            Call::StartSession {
                harness: "grok".into(),
                session: Some("s1".into()),
                folder: Some("/w".into()),
            },
            Call::Session { pane: 3, verb: SessionVerb::Prompt { text: "Hi.\nNow.".into() } },
            Call::Session {
                pane: 3,
                verb: SessionVerb::Answer {
                    ask: 2,
                    allow: true,
                    for_session: true,
                    picked: vec![vec!["Red".into()], Vec::new()],
                },
            },
            Call::Session { pane: 3, verb: SessionVerb::Cancel },
            Call::Session {
                pane: 3,
                verb: SessionVerb::Inbox { id: "m1".into(), act: "edit".into() },
            },
            Call::Session {
                pane: 3,
                verb: SessionVerb::Pick { model: None, effort: Some("low".into()) },
            },
            Call::Session { pane: 3, verb: SessionVerb::Terminal { rows: 24, cols: 80 } },
            Call::Session { pane: 3, verb: SessionVerb::Back },
            Call::Session { pane: 3, verb: SessionVerb::Resume },
            Call::Session { pane: 3, verb: SessionVerb::End },
            // Arbitrary bytes, including what JSON cannot hold as text.
            Call::Input { pane: 2, bytes: vec![0x00, 0x1b, 0xff, b'a'] },
            Call::Say { pane: 2, text: "one\ntwo".into() },
            Call::Resize { pane: 1, rows: 24, cols: 80 },
            Call::Attach { pane: 1, form: "screen".into() },
            Call::Attach { pane: 1, form: "none".into() },
            Call::Resolve { pending: "pnd_1".into(), yes: false, mark: false },
            Call::Resolve { pending: "pnd_1".into(), yes: true, mark: true },
            Call::EvalCancel { work: "ask_1".into() },
            Call::EvalOpen {
                unit: "session:1".into(),
                request: "r1".into(),
                harness: Some("codex".into()),
                model: None,
                effort: Some("high".into()),
            },
            Call::Act {
                act: "send".into(),
                unit: Some("ask_1".into()),
                pane: None,
                text: None,
                eval: None,
                start: None,
                draft: None,
            },
            Call::Act {
                act: "ask".into(),
                unit: None,
                pane: Some(1),
                text: Some("do it".into()),
                eval: None,
                start: None,
                draft: None,
            },
            Call::Act {
                act: "ask".into(),
                unit: None,
                pane: None,
                text: Some("do it".into()),
                eval: None,
                start: Some("codex".into()),
                draft: None,
            },
            Call::Act {
                act: "decide".into(),
                unit: None,
                pane: None,
                text: None,
                eval: Some("evl_1".into()),
                start: None,
                draft: None,
            },
            Call::Read {
                what: "judges".into(),
                unit: "ask_1".into(),
                pane: None,
                lines: None,
                before: None,
                after: None,
                q: None,
            },
            Call::Read {
                what: "history".into(),
                unit: String::new(),
                pane: Some(2),
                lines: Some(40),
                before: None,
                after: None,
                q: None,
            },
            Call::Read {
                what: "sessions".into(),
                unit: String::new(),
                pane: None,
                lines: None,
                before: None,
                after: Some("codex/s9".into()),
                q: Some("login".into()),
            },
            Call::Setup {
                act: "locate".into(),
                harness: "codex".into(),
                path: "/opt/codex".into(),
            },
            Call::Available,
            Call::Turbo { on: true },
            Call::ConfigGet,
            Call::ConfigSet {
                scope: "project".into(),
                key: vec!["routing".into(), "eval".into()],
                value: Some(json!("codex")),
            },
            Call::ConfigSet { scope: "machine".into(), key: vec!["turbo".into()], value: None },
            Call::Weave {
                pane: Some(2),
                token: Some("t0k".into()),
                session: None,
                verb: WeaveVerb::Ask {
                    agent: "helper".into(),
                    from: Some("board:601".into()),
                    after: None,
                    text: "reply OK".into(),
                    build: None,
                },
            },
            Call::Weave {
                pane: Some(2),
                token: Some("t0k".into()),
                session: None,
                verb: WeaveVerb::Ask {
                    agent: "helper".into(),
                    from: None,
                    after: Some("ask_1".into()),
                    text: "go".into(),
                    build: Some(".fab7/rf/plans/p.md".into()),
                },
            },
            Call::Weave {
                pane: Some(2),
                token: Some("t0k".into()),
                session: None,
                verb: WeaveVerb::Ready {
                    item: "ask_1".into(),
                    text: "done".into(),
                    not_done: true,
                },
            },
            Call::Weave {
                pane: Some(2),
                token: Some("t0k".into()),
                session: None,
                verb: WeaveVerb::Unask { step: "demo/q-1".into() },
            },
            Call::Weave {
                pane: Some(3),
                token: None,
                session: None,
                verb: WeaveVerb::Wake {
                    item: "ask_1".into(),
                    at: "15:00".into(),
                    text: "Check the deploy.".into(),
                },
            },
            Call::Weave {
                pane: Some(2),
                token: Some("t0k".into()),
                session: None,
                verb: WeaveVerb::Learned { text: "pricer cites its source".into(), weft: false },
            },
            Call::Weave {
                pane: Some(5),
                token: Some("t0k".into()),
                session: None,
                verb: WeaveVerb::Coach { name: "research".into() },
            },
            Call::Weave {
                pane: Some(2),
                token: Some("t0k".into()),
                session: None,
                verb: WeaveVerb::State { item: None, step: Some("ask_2".into()) },
            },
            Call::Weave {
                pane: None,
                token: None,
                session: None,
                verb: WeaveVerb::Start { folder: "/home/me/work".into(), name: "delivery".into() },
            },
            Call::Weave {
                pane: None,
                token: None,
                session: None,
                verb: WeaveVerb::Stop { folder: "/home/me/work".into(), name: "delivery".into() },
            },
            Call::Weave {
                pane: None,
                token: None,
                session: None,
                verb: WeaveVerb::Check { folder: "/w".into(), name: "delivery".into() },
            },
            Call::Weave {
                pane: None,
                token: None,
                session: None,
                verb: WeaveVerb::New {
                    folder: "/w".into(),
                    name: "d".into(),
                    template: Some("research".into()),
                    self_lead: false,
                    write: true,
                },
            },
            Call::Weave {
                pane: None,
                token: None,
                session: None,
                verb: WeaveVerb::Save {
                    folder: "/w".into(),
                    name: "delivery".into(),
                    file: "agents/builder.md".into(),
                    text: "---\nname: builder\n---\n".into(),
                    base: Some("9f86d0".into()),
                },
            },
            Call::Weave {
                pane: None,
                token: None,
                session: None,
                verb: WeaveVerb::Save {
                    folder: "/w".into(),
                    name: "delivery".into(),
                    file: "agents/new.md".into(),
                    text: "x".into(),
                    base: None,
                },
            },
            Call::Weave {
                pane: None,
                token: None,
                session: None,
                verb: WeaveVerb::Make {
                    folder: "/w".into(),
                    harness: "codex".into(),
                    name: Some("delivery".into()),
                },
            },
            Call::Weave {
                pane: Some(4),
                token: Some("t".into()),
                session: None,
                verb: WeaveVerb::Making,
            },
            Call::Weave {
                pane: Some(0),
                token: Some("t".into()),
                session: Some("th-1".into()),
                verb: WeaveVerb::State { item: None, step: None },
            },
            Call::Weave {
                pane: None,
                token: None,
                session: None,
                verb: WeaveVerb::Status { folder: "/w".into(), name: "delivery".into() },
            },
            Call::Weave {
                pane: None,
                token: None,
                session: None,
                verb: WeaveVerb::Apply { folder: "/w".into(), pane: 4 },
            },
            Call::Weave {
                pane: None,
                token: None,
                session: None,
                verb: WeaveVerb::Delete { folder: "/w".into(), name: "delivery".into() },
            },
            Call::RemoteView { view: json!({"state": "off"}) },
            Call::Remote { act: json!({"act": "allow", "device": "d_1", "yes": true}) },
            Call::StartAtLogin { on: true, program: "/w/weft".into(), path: "/usr/bin".into() },
            Call::Dismiss,
            Call::Prepare,
            Call::SkipCheck,
            Call::Decisions,
            Call::SkipAdd { file: ".gitignore".into(), line: "/output/".into() },
            Call::Update { version: "0.2.1".into(), program: "/w/weft".into() },
            Call::Detach,
            Call::Shutdown,
        ] {
            roundtrip(Line::Call { id: 7, call });
        }
    }

    #[test]
    fn a_staged_prompt_carries_its_handoff() {
        for how in [
            Handoff::Whole,
            Handoff::TypeCommand { command: "/goal".into(), at: 6 },
            Handoff::EnterMode { command: "/plan".into(), at: 6, active: "Plan mode".into() },
        ] {
            roundtrip(Line::Call {
                id: 1,
                call: Call::Stage {
                    pane: 0,
                    bytes: b"/plan ship it".to_vec(),
                    how,
                    what: "Ready to send to codex".into(),
                    why: "This is the exact wording.".into(),
                },
            });
        }
    }

    #[test]
    fn every_event_survives_the_wire() {
        for event in [
            Event::Skip {
                findings: vec![weft_core::skip::Finding {
                    kind: "untracked_bulk".into(),
                    path: "output/".into(),
                    files: 329,
                    bytes: 4_000_000,
                    commits: 0,
                    kinds_of_files: vec![("html".into(), 300), ("css".into(), 29)],
                    fix: Some(weft_core::skip::Fix {
                        file: ".gitignore".into(),
                        line: "/output/".into(),
                    }),
                    added: false,
                }],
            },
            Event::Skip { findings: Vec::new() },
            Event::Panes {
                panes: vec![
                    PaneInfo {
                        pane: 0,
                        harness: "codex".into(),
                        spec: "codex resume 01a0".into(),
                        running: true,
                        turbo: true,
                        judge: None,
                    },
                    PaneInfo {
                        pane: 1,
                        harness: "codex".into(),
                        spec: "codex -m gpt-6".into(),
                        running: true,
                        turbo: false,
                        judge: Some("evl_1".into()),
                    },
                ],
            },
            Event::Progress {
                job: Job {
                    id: "job_1".into(),
                    kind: "eval_open".into(),
                    on: JobOn { work: Some("ask_1".into()), ..JobOn::default() },
                    call: Some(4),
                    steps: vec![
                        JobStep {
                            key: "step.reading_change".into(),
                            args: Default::default(),
                            state: StepState::Now,
                            ms: Some(1800),
                            done: Some(38),
                            total: Some(103),
                            unit: Some("files".into()),
                        },
                        JobStep {
                            key: "step.starting_readers".into(),
                            args: [("harness".to_string(), "codex".to_string())].into(),
                            state: StepState::Next,
                            ms: None,
                            done: None,
                            total: None,
                            unit: None,
                        },
                    ],
                    share: Some(0.25),
                    age_ms: 1800,
                    end: None,
                },
            },
            Event::Progress {
                job: Job {
                    id: "job_2".into(),
                    kind: "seal".into(),
                    on: JobOn::default(),
                    call: None,
                    steps: Vec::new(),
                    share: None,
                    age_ms: 9000,
                    end: Some(JobEnd { ok: false, why: Some("the record moved".into()) }),
                },
            },
            Event::Output { pane: 0, seq: 7, bytes: vec![0x1b, b'[', b'2', b'J', 0xfe] },
            Event::Screen {
                pane: 0,
                seq: 41,
                full: true,
                rows: 24,
                cols: 80,
                bytes: vec![0x1b, b'[', b'H', 0xe6, 0xbc, 0xa2],
            },
            Event::Added {
                pane: 1,
                harness: "claude-code".into(),
                spec: "claude".into(),
                turbo: false,
            },
            Event::Exited { pane: 1 },
            Event::Units { units: Vec::new(), records: json!({}), work: Default::default() },
            Event::Units {
                units: Vec::new(),
                records: json!({}),
                work: weft_core::work::Work {
                    units: vec![weft_core::work::UnitOfWork {
                        root: "ask_2".into(),
                        asks: vec!["ask_2".into()],
                        open: vec!["ask_2".into()],
                        evals: Vec::new(),
                        seals: Vec::new(),
                        status: weft_core::work::Status::Asked,
                        at: "2026-10-18T10:00:00Z".into(),
                        route: Some("ask_2".into()),
                        follows: "ask_2".into(),
                    }],
                    ..Default::default()
                },
            },
            Event::Pending {
                id: "pnd_1".into(),
                pane: 2,
                what: "Ready to send".into(),
                why: "the exact wording".into(),
                payload: b"/plan ship it".to_vec(),
                go: None,
            },
            Event::Pending {
                id: "pnd_2".into(),
                pane: u32::MAX,
                what: "Stop this Eval?".into(),
                why: "The judges stop.".into(),
                payload: Vec::new(),
                go: Some(Go { word: "dialog.stop_eval.go".into(), warn: true }),
            },
            Event::Resolved { id: "pnd_1".into(), yes: true },
            Event::Presence { at: 1_790_000_000_000 },
            Event::Turbo { on: true },
            Event::Config { config: json!({"machine": {"turbo": true}, "project": null}) },
            Event::StartAtLogin { on: false },
            Event::Reopened { since: Some(1_790_000_000_000) },
            Event::Weave { state: json!({"weave": "demo", "staged": [], "cards": []}) },
            Event::Session { state: json!({"pane": 3, "runs": "headless"}) },
            Event::Said { pane: 3, said: json!({"words": "hi"}) },
            Event::Reopened { since: None },
            Event::Update { version: Some("0.2.1".into()) },
            Event::Update { version: None },
            Event::Remote { view: json!({"state": "on"}) },
            Event::RemoteAct { act: json!({"act": "stop"}) },
            Event::Injected { pane: 0, refusal: Some("NoProcess".into()), unrecorded: None },
            Event::Injected { pane: 0, refusal: None, unrecorded: Some("ledger.io".into()) },
            Event::Readiness { states: json!({"codex": "ready"}) },
            Event::Opening {
                panes: vec![Opening {
                    pane: 2,
                    steps: vec![JobStep {
                        key: "step.waiting_ready".into(),
                        args: [("agent".to_string(), "Codex".to_string())].into(),
                        state: StepState::Now,
                        ms: None,
                        done: None,
                        total: None,
                        unit: None,
                    }],
                    age_ms: 4_000,
                    stuck: false,
                }],
            },
            Event::Opening { panes: Vec::new() },
            Event::Setup { view: json!({"rows": []}) },
            Event::Workspace {
                setup: Some(weft_core::workspace::Needs::refused(Some("workspace.no_commit"))),
                gap: Some("no commit yet".into()),
            },
            Event::Workspace { setup: None, gap: None },
            Event::Agents {
                panes: vec![Some(Turn::TurnEnded), None],
                read: vec![true, false],
                gone: vec!["codex/s0".into(), "grok/pane 3".into()],
                earlier: 1_204,
                changed: vec![weft_core::sessions::Row {
                    id: "s1".into(),
                    harness: "claude-code".into(),
                    state: weft_core::sessions::State::Quiet,
                    turn: Some(Turn::TurnEnded),
                    started: 1,
                    last: 2,
                    title: None,
                    asks: 0,
                    pane: None,
                    resumable: true,
                    asked: true,
                }],
                zone: 7 * 3_600_000,
            },
            Event::Signal(Box::new(weft_core::signal::Sent {
                harness: "claude-code".into(),
                hook: "Stop".into(),
                session: "s1".into(),
                workspace: Some("/w".into()),
                state: Some("turn_ended".into()),
                pid: Some(4821),
                pid_start: Some("1790000000.120000".into()),
                pane: Some(2),
                token: Some("0f".repeat(16)),
                ..Default::default()
            })),
        ] {
            roundtrip(Line::Event(event));
        }
    }

    #[test]
    fn an_answer_is_a_result_or_an_error_and_carries_its_id() {
        roundtrip(Line::Result { id: 9, result: json!({"pending": "pnd_2"}) });
        roundtrip(Line::Error {
            id: 9,
            code: "no_pane".into(),
            message: "No codex pane is open here.".into(),
        });
    }

    #[test]
    fn base64_carries_any_byte_at_any_length() {
        for len in 0..=32usize {
            let bytes: Vec<u8> = (0..len).map(|i| (i * 37 % 256) as u8).collect();
            assert_eq!(un_b64(&b64(&bytes)).as_deref(), Some(&bytes[..]), "{len} bytes");
        }
        assert_eq!(b64(b"Man"), "TWFu");
        assert_eq!(b64(b"Ma"), "TWE=");
        assert_eq!(b64(b"M"), "TQ==");
    }

    #[test]
    fn a_line_that_does_not_parse_is_skipped_rather_than_fatal() {
        let mut wire = b"not json\n".to_vec();
        wire.extend(Line::Event(Event::Exited { pane: 4 }).encode());
        let mut lines = Lines::new(&wire[..]);
        assert_eq!(lines.next().unwrap(), Some(Line::Event(Event::Exited { pane: 4 })));
        assert_eq!(lines.next().unwrap(), None);
    }

    #[test]
    fn a_pending_listed_on_opening_reads_as_the_event_it_was() {
        let go = Go { word: "act.eval".into(), warn: false };
        let listed = pending_json("pnd_3", 1, "Ready to send", "why", b"/plan \x1b", Some(&go));
        let event = Event::Pending {
            id: "pnd_3".into(),
            pane: 1,
            what: "Ready to send".into(),
            why: "why".into(),
            payload: b"/plan \x1b".to_vec(),
            go: Some(go),
        };
        assert_eq!(pending_of(&listed), Some(event));
    }

    #[test]
    fn a_project_opened_without_saying_how_streams_raw_output() {
        let line =
            br#"{"id":1,"method":"project.open","params":{"path":"/p","rows":24,"cols":80}}"#;
        let Some(Line::Call { call: Call::Open { raw, .. }, .. }) = Line::decode(line) else {
            panic!("an open")
        };
        assert!(raw, "a client that names no output gets raw");
        let other = br#"{"id":1,"method":"project.open","params":{"path":"/p","rows":24,"cols":80,"output":"some"}}"#;
        assert_eq!(Line::decode(other), None, "only raw or none");
    }

    #[test]
    fn a_method_this_daemon_does_not_know_is_not_a_guess() {
        assert_eq!(Line::decode(br#"{"id":1,"method":"unit.teleport","params":{}}"#), None);
        assert_eq!(Line::decode(br#"{"method":"nothing.happened","params":{}}"#), None);
    }
}
