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

pub mod team;

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use weft_core::ledger::Unit;
use weft_core::steps::Step;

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
    /// An act with an id its app made: the daemon does it once. The same id
    /// again is answered as the first was, now or when it is over.
    Once {
        act: String,
        call: Box<Call>,
    },
    /// What became of the act with this id: answered as the act itself is,
    /// once it is over; `unknown_act_id` when this daemon knows none.
    Became {
        act: String,
    },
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
    /// Stop an agent and take its pane away.
    CloseAgent {
        pane: u32,
    },
    /// A person's own typing, into a pane they are showing. Not an act.
    Input {
        pane: u32,
        bytes: Vec<u8>,
    },
    Resize {
        pane: u32,
        rows: u16,
        cols: u16,
    },
    /// Put a prompt in front of the person. Answers with its pending id;
    /// nothing is typed until that is resolved.
    Stage {
        pane: u32,
        bytes: Vec<u8>,
        what: String,
        why: String,
    },
    /// An act by name: `stop`, `seal`, `undo`, or one of a team's
    /// (`weave.…`). One that made, sent or checked an Ask (`ask`, `follow_up`,
    /// `send`, `proceed`, `eval`) is refused with `unsupported`.
    Act {
        act: String,
        unit: Option<String>,
        text: Option<String>,
        /// The Eval a Seal or a stop is of.
        eval: Option<String>,
        /// What the person chose in a Seal's dialog.
        draft: Option<weft_core::ask::Draft>,
    },
    /// The exact wording, or the judgements, as RingFrame recorded them; or
    /// `what: "sessions"`, the earlier sessions a page at a time.
    Read {
        what: String,
        unit: String,
        pane: Option<u32>,
        /// A conversation's cursors: the page before one, or what was
        /// added after one; for sessions, the page after one.
        before: Option<String>,
        after: Option<String>,
        /// What the earlier sessions are searched for, when anything. For a
        /// `file` with no pane, the ended session whose conversation named
        /// it; with neither, it is one of a team's.
        q: Option<String>,
    },
    /// The Updates view: `look` at RingFrame's configuration and
    /// every harness file, `locate` one whose program is at `path`, `run` one's
    /// setup or update, or `all` that is behind. Answered by `Event::Setup`,
    /// again at every step. `sign_in` opens its own login, and `sign_in_close`
    /// ends it. `account_add` does the same for a new account called `path`,
    /// and answers `{account}` once someone signed in; `account_rename` calls
    /// one `path`, and `account_remove` takes one out of Weft.
    Setup {
        act: String,
        harness: String,
        path: String,
        /// The account it is about, by its id. Empty is the app's own, or its
        /// only one.
        account: String,
        /// A terminal it opens is drawn on the light sheet.
        light: bool,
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
    /// This machine's settings: `config.toml`'s tables, what applies, what
    /// Weft did not read, and what projects' own tables still say.
    ConfigGet,
    /// The person has seen what stops with projects' own settings: their
    /// tables are taken out of `config.toml`, a copy of it kept. Answers as
    /// [`Call::ConfigGet`] does.
    ConfigRetire,
    /// Notifications opened or cleared, each by its id and when it came:
    /// gone on every client. Never one that asks.
    PutAway {
        notices: Vec<(String, i64)>,
    },
    /// One key of `config.toml` set, or taken out when `value` is `None`:
    /// `scope` is `machine`, the only one there is, and `key` the path in the
    /// file. Applied to every open project at once, and every client is told
    /// (`Event::Config`). Answers as [`Call::ConfigGet`] does.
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
    /// A newer Weft, `version`, is installed at `program`: the daemon starts
    /// again on it once no agent is running. Needs no hello, as `shutdown`,
    /// so a window of any version can say it.
    Update {
        version: String,
        program: String,
    },
    /// Write a line that skips files into its file at the project's root:
    /// only one the last Eval looked at offered, never another.
    SkipAdd {
        file: String,
        line: String,
    },
    /// Close a project reopened after an unclean end, from a device or a
    /// window that has nothing to do in it. It closes as any
    /// project does once nobody is in it.
    Dismiss,
    /// Close this project on every device: its teams, agents and Evals
    /// stop first. Nothing is deleted, and its teams run again once it opens.
    CloseProject,
    /// The folder the person just picked, made ready when it has no Git:
    /// a repository with one commit, `init`, of its `.gitignore`, then
    /// RingFrame set up, on a job of kind `prepare`. Only from a window that
    /// opened it on the person's pick; nothing when it needs nothing.
    Prepare,
    /// A weave's verb. A lead's verb names its pane and that pane's
    /// `$WEFT_PANE_TOKEN`, and needs no `project.open`; `start` and `stop`
    /// name the folder they were run in.
    Weave {
        pane: Option<u32>,
        token: Option<String>,
        verb: WeaveVerb,
    },
    /// Start an agent with no terminal, in the project or in `folder`, as
    /// `account`, else as the one used last there; or go on with `session`, a
    /// recorded one, as the account it is in. Answers `{pane}`. An app that would
    /// ask for trust in the folder first starts nothing.
    StartSession {
        harness: String,
        session: Option<String>,
        folder: Option<String>,
        account: Option<String>,
    },
    /// Something for an agent with no terminal, named by its pane.
    Session {
        pane: u32,
        verb: SessionVerb,
    },
    /// Voice: its languages, its service's key, and what the person says.
    /// Which of them reads it is a setting (`Call::ConfigSet`, `voice`).
    /// Answers with the view ([`weft_core::voice::View`]), and `listen` with
    /// `{"listening": id}`.
    Voice(VoiceAct),
    /// Leave, without stopping anything.
    Detach,
    /// Stop every agent and end the session.
    Shutdown,
}

/// What a client asks of Voice.
#[derive(Clone, PartialEq)]
pub enum VoiceAct {
    Look,
    /// Download this pack, by its id.
    Add(String),
    /// Take it off, or stop its download.
    Remove(String),
    /// Keep this key for the service, or none.
    Key(Option<String>),
    /// Send the service a second of quiet.
    Test,
    /// The person speaks: what is heard comes as [`Event::Heard`], to this
    /// client alone.
    Listen,
    /// What they said since, 16-bit mono at 16 kHz.
    Sound {
        listening: u64,
        sound: Vec<u8>,
    },
    /// They stopped: the rest is read.
    Stop {
        listening: u64,
    },
    /// Nothing more of it is wanted.
    Drop {
        listening: u64,
    },
}

/// A key is never written where a call is.
impl std::fmt::Debug for VoiceAct {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = self.json();
        if let Some(key) = shown.get_mut("key").filter(|k| !k.is_null()) {
            *key = json!("…");
        }
        write!(f, "VoiceAct{shown}")
    }
}

impl VoiceAct {
    fn json(&self) -> Value {
        match self {
            VoiceAct::Look => json!({"act": "look"}),
            VoiceAct::Add(pack) => json!({"act": "add", "pack": pack}),
            VoiceAct::Remove(pack) => json!({"act": "remove", "pack": pack}),
            VoiceAct::Key(key) => json!({"act": "key", "key": key}),
            VoiceAct::Test => json!({"act": "test"}),
            VoiceAct::Listen => json!({"act": "listen"}),
            VoiceAct::Sound { listening, sound } => {
                json!({"act": "sound", "listening": listening, "sound": b64(sound)})
            }
            VoiceAct::Stop { listening } => json!({"act": "stop", "listening": listening}),
            VoiceAct::Drop { listening } => json!({"act": "drop", "listening": listening}),
        }
    }

    /// The act of what a client sent.
    pub fn of(p: &Value) -> Option<Self> {
        let s = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_string);
        let listening = || p.get("listening").and_then(Value::as_u64);
        Some(match s("act")?.as_str() {
            "look" => VoiceAct::Look,
            "add" => VoiceAct::Add(s("pack")?),
            "remove" => VoiceAct::Remove(s("pack")?),
            "key" => VoiceAct::Key(s("key")),
            "test" => VoiceAct::Test,
            "listen" => VoiceAct::Listen,
            "sound" => VoiceAct::Sound { listening: listening()?, sound: un_b64(&s("sound")?)? },
            "stop" => VoiceAct::Stop { listening: listening()? },
            "drop" => VoiceAct::Drop { listening: listening()? },
            _ => return None,
        })
    }
}

/// What a client asks of an agent that runs with no terminal.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionVerb {
    /// The person's words, the step they picked for them, and the files they
    /// added, each by its whole path.
    Prompt { text: String, step: Option<Step>, files: Vec<PathBuf> },
    /// Something for a message in the inbox: `send` it now, `edit` it, which
    /// takes it out and answers its `text`, or `delete` it.
    Inbox { id: String, act: String },
    /// Answer the request `ask`: allow it or not, once or where it offers it
    /// for this session, or for each of its questions the options picked or
    /// the person's own words.
    Answer { ask: u64, allow: bool, for_session: bool, picked: Vec<Vec<String>> },
    /// End all that works in it: the turn, its subagents and the commands it
    /// left running.
    Cancel,
    /// Stop one thing that runs beside its turn, by the app's id of it.
    Stop { id: String },
    /// Change its model or its effort, by the app's own id.
    Pick { model: Option<String>, effort: Option<String> },
    /// Open the app's own terminal on the session, in place of it, drawn on
    /// the light sheet when `light`.
    Terminal { rows: u16, cols: u16, light: bool },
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
            SessionVerb::Prompt { text, step, files } => {
                let mut prompt = json!({"verb": "prompt", "text": text});
                if let Some(step) = step {
                    prompt["step"] = json!(step);
                }
                if !files.is_empty() {
                    prompt["files"] = json!(files);
                }
                prompt
            }
            SessionVerb::Answer { ask, allow, for_session, picked } => {
                json!({"verb": "answer", "ask": ask, "allow": allow, "for_session": for_session,
                       "picked": picked})
            }
            SessionVerb::Inbox { id, act } => json!({"verb": "inbox", "id": id, "act": act}),
            SessionVerb::Cancel => json!({"verb": "cancel"}),
            SessionVerb::Stop { id } => json!({"verb": "stop", "id": id}),
            SessionVerb::Pick { model, effort } => {
                json!({"verb": "pick", "model": model, "effort": effort})
            }
            SessionVerb::Terminal { rows, cols, light } => {
                json!({"verb": "terminal", "rows": rows, "cols": cols, "light": light})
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
            "prompt" => SessionVerb::Prompt {
                text: s("text")?,
                // One it does not know is no prompt: it would go out without.
                step: match s("step") {
                    Some(step) => Some(Step::of(&step)?),
                    None => None,
                },
                files: match p.get("files") {
                    Some(files) => serde_json::from_value(files.clone()).ok()?,
                    None => Vec::new(),
                },
            },
            "answer" => SessionVerb::Answer {
                ask: n("ask")?,
                allow: p.get("allow")?.as_bool()?,
                for_session: p.get("for_session").and_then(Value::as_bool).unwrap_or(false),
                picked: serde_json::from_value(p.get("picked")?.clone()).ok()?,
            },
            "inbox" => SessionVerb::Inbox { id: s("id")?, act: s("act")? },
            "cancel" => SessionVerb::Cancel,
            "stop" => SessionVerb::Stop { id: s("id")? },
            "pick" => SessionVerb::Pick { model: s("model"), effort: s("effort") },
            "terminal" => SessionVerb::Terminal {
                rows: n("rows")? as u16,
                cols: n("cols")? as u16,
                light: p.get("light").and_then(Value::as_bool).unwrap_or(false),
            },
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
    /// The item is done, `without` the agents whose steps will not come;
    /// `not_done`, it ends without what it was for, and that is noted as
    /// something that went wrong.
    Ready { item: String, text: String, without: Vec<String>, not_done: bool },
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
    /// Stop its test round, and nothing else of it.
    StopTest { folder: String, name: String },
    /// Start a run of the weave now, as its trigger would.
    Run { folder: String, name: String },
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
    /// A team's folder and state taken out, a draft's or a saved one's; one
    /// that runs ends first.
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
            WeaveVerb::Ready { item, text, without, not_done } => {
                json!({"verb": "ready", "item": item, "text": text, "without": without,
                    "not_done": not_done})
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
            WeaveVerb::Run { folder, name } => {
                json!({"verb": "run", "folder": folder, "name": name})
            }
            WeaveVerb::Check { folder, name } => {
                json!({"verb": "check", "folder": folder, "name": name})
            }
            WeaveVerb::StopTest { folder, name } => {
                json!({"verb": "stop_test", "folder": folder, "name": name})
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
                without: p
                    .get("without")
                    .and_then(|w| serde_json::from_value(w.clone()).ok())
                    .unwrap_or_default(),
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
            "run" => WeaveVerb::Run { folder: s("folder")?, name: s("name")? },
            "check" => WeaveVerb::Check { folder: s("folder")?, name: s("name")? },
            "stop_test" => WeaveVerb::StopTest { folder: s("folder")?, name: s("name")? },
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
    /// `seal_check`, `send`, `ask`, `undo`, `update` (RingFrame or a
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
    /// The account of it, by its id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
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
    /// What a harness printed, as chunk `seq` of its pane.
    Output {
        pane: u32,
        seq: u64,
        bytes: Vec<u8>,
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
    /// A job moved: began, went on a step or a count, or ended.
    Progress {
        job: Job,
    },
    /// It was answered. Once.
    Resolved {
        id: String,
        yes: bool,
    },
    /// What each harness is short of here, by the name RingFrame records.
    Readiness {
        states: Value,
    },
    /// The RingFrame view, as it stands.
    Setup {
        view: Value,
    },
    /// Whether RingFrame is set up in this project, and what it still needs if
    /// not.
    Workspace {
        setup: Option<weft_core::workspace::Needs>,
    },
    /// The notifications put away, by this client or another.
    Notices {
        away: weft_core::notice::Away,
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
    /// Voice, as it stands: to every client, each time it changes.
    Voice {
        view: weft_core::voice::View,
    },
    /// What was heard so far of what the person says, to the client they speak
    /// to: the words that stay, and those that may change. `done` is the last
    /// of it, with a `fault`'s code when it could not be read.
    Heard {
        listening: u64,
        text: String,
        open: String,
        done: bool,
        fault: Option<String>,
    },
    /// The project was reopened after an unclean end at `since`
    /// (milliseconds), or no longer only that: someone acted in it.
    Reopened {
        since: Option<i64>,
    },
    /// The project closed: its connections end after this, and none is to
    /// open it again by itself.
    Closed,
    Presence {
        at: i64,
    },
    /// What moved in the sessions carried as they are (the running and the
    /// newest ended): the rows that changed or came, and the keys of those that
    /// went ([`weft_core::sessions::Row::key`]); how many earlier sessions
    /// there are, read a page at a time; and the Mac's distance from UTC, in
    /// milliseconds, so every client reads a time and a date group as the
    /// Mac does.
    Agents {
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

// --- the method names --------------------------------------------------------

/// An act's id: random, made by the app that asks for it.
pub fn act_id() -> String {
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .expect("/dev/urandom");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Call {
    /// This call as an act with a new id when it changes something, so its
    /// app can ask what became of it; else as it is.
    pub fn once(self) -> Self {
        match self.changes() {
            true => Call::Once { act: act_id(), call: Box::new(self) },
            false => self,
        }
    }

    /// Whether this changes something the person would have to do again, or
    /// must not do twice. What only reads, draws or types does not.
    pub fn changes(&self) -> bool {
        match self {
            Call::CloseAgent { .. }
            | Call::Stage { .. }
            | Call::Act { .. }
            | Call::Turbo { .. }
            | Call::ConfigRetire
            | Call::ConfigSet { .. }
            | Call::Remote { .. }
            | Call::StartAtLogin { .. }
            | Call::Resolve { .. }
            | Call::EvalOpen { .. }
            | Call::SkipAdd { .. }
            | Call::Dismiss
            | Call::CloseProject
            | Call::Prepare
            | Call::StartSession { .. }
            | Call::Session { .. } => true,
            Call::Setup { act, .. } => act != "look",
            Call::Voice(act) => {
                use VoiceAct as V;
                matches!(act, V::Add(_) | V::Remove(_) | V::Key(_) | V::Test)
            }
            Call::Weave { verb, .. } => {
                use WeaveVerb as V;
                !matches!(verb, V::Check { .. } | V::Status { .. } | V::Making)
            }
            Call::Once { .. }
            | Call::Became { .. }
            | Call::Hello { .. }
            | Call::Open { .. }
            | Call::Input { .. }
            | Call::Resize { .. }
            | Call::Read { .. }
            | Call::Available
            | Call::ConfigGet
            | Call::PutAway { .. }
            | Call::RemoteView { .. }
            | Call::Update { .. }
            | Call::Detach
            | Call::Shutdown => false,
        }
    }

    fn parts(&self) -> (&'static str, Value) {
        match self {
            Call::Once { call, .. } => call.parts(),
            Call::Became { act } => ("act.became", json!({"act": act})),
            Call::Hello { client, protocol } => {
                ("hello", json!({"client": client, "protocol": protocol}))
            }
            Call::Open { path, rows, cols, raw } => (
                "project.open",
                json!({"path": path, "rows": rows, "cols": cols,
                       "output": if *raw { "raw" } else { "none" }}),
            ),
            Call::CloseAgent { pane } => ("agent.close", json!({"pane": pane})),
            Call::Input { pane, bytes } => {
                ("pane.input", json!({"pane": pane, "bytes": b64(bytes)}))
            }
            Call::Resize { pane, rows, cols } => {
                ("pane.resize", json!({"pane": pane, "rows": rows, "cols": cols}))
            }
            Call::Stage { pane, bytes, what, why } => {
                ("stage", json!({"pane": pane, "bytes": b64(bytes), "what": what, "why": why}))
            }
            Call::Act { act, unit, text, eval, draft } => (
                "act",
                json!({"act": act, "unit": unit, "text": text, "eval": eval,
                       "draft": draft}),
            ),
            Call::Read { what, unit, pane, before, after, q } => (
                "read",
                json!({"what": what, "unit": unit, "pane": pane, "before": before, "after": after,
                       "q": q}),
            ),
            Call::Setup { act, harness, path, account, light } => (
                "setup",
                json!({"act": act, "harness": harness, "path": path, "account": account,
                       "light": light}),
            ),
            Call::Available => ("agents.available", json!({})),
            Call::Turbo { on } => ("project.turbo", json!({"on": on})),
            Call::ConfigGet => ("config.get", json!({})),
            Call::ConfigRetire => ("config.retire", json!({})),
            Call::PutAway { notices } => ("notices.put_away", json!({"notices": notices})),
            Call::ConfigSet { scope, key, value } => {
                ("config.set", json!({"scope": scope, "key": key, "value": value}))
            }
            Call::RemoteView { view } => ("remote.view", json!({"view": view})),
            Call::Remote { act } => ("remote", act.clone()),
            Call::StartAtLogin { on, program, path } => {
                ("service.login", json!({"on": on, "program": program, "path": path}))
            }
            Call::Resolve { pending, yes } => {
                ("pending.resolve", json!({"pending": pending, "yes": yes}))
            }
            Call::EvalOpen { unit, request, harness, model, effort } => (
                "eval.open",
                json!({"unit": unit, "request": request, "harness": harness, "model": model,
                       "effort": effort}),
            ),
            Call::Weave { pane, token, verb } => {
                let mut p = verb.to_json();
                p["pane"] = json!(pane);
                p["token"] = json!(token);
                ("weave", p)
            }
            Call::Voice(act) => ("voice", act.json()),
            Call::Detach => ("detach", json!({})),
            Call::Dismiss => ("project.dismiss", json!({})),
            Call::CloseProject => ("project.close", json!({})),
            Call::Prepare => ("project.prepare", json!({})),
            Call::StartSession { harness, session, folder, account } => (
                "session.start",
                json!({"harness": harness, "session": session, "folder": folder,
                       "account": account}),
            ),
            Call::Session { pane, verb } => {
                let mut p = verb.json();
                p["pane"] = json!(pane);
                ("session", p)
            }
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
            "agent.close" => Call::CloseAgent { pane: n("pane")? as u32 },
            "session.start" => Call::StartSession {
                harness: s("harness")?,
                session: s("session"),
                folder: s("folder"),
                account: s("account"),
            },
            "session" => Call::Session { pane: n("pane")? as u32, verb: SessionVerb::of(p)? },
            "pane.input" => Call::Input { pane: n("pane")? as u32, bytes: bytes("bytes")? },
            "pane.resize" => Call::Resize {
                pane: n("pane")? as u32,
                rows: n("rows")? as u16,
                cols: n("cols")? as u16,
            },
            "stage" => Call::Stage {
                pane: n("pane")? as u32,
                bytes: bytes("bytes")?,
                what: s("what")?,
                why: s("why")?,
            },
            "act" => Call::Act {
                act: s("act")?,
                unit: s("unit"),
                text: s("text"),
                eval: s("eval"),
                draft: p.get("draft").and_then(|d| serde_json::from_value(d.clone()).ok()),
            },
            "read" => Call::Read {
                what: s("what")?,
                unit: s("unit").unwrap_or_default(),
                pane: n("pane").map(|n| n as u32),
                before: s("before"),
                after: s("after"),
                q: s("q"),
            },
            "setup" => Call::Setup {
                act: s("act")?,
                harness: s("harness").unwrap_or_default(),
                path: s("path").unwrap_or_default(),
                account: s("account").unwrap_or_default(),
                light: p.get("light").and_then(Value::as_bool).unwrap_or(false),
            },
            "agents.available" => Call::Available,
            "project.turbo" => Call::Turbo { on: p.get("on")?.as_bool()? },
            "config.get" => Call::ConfigGet,
            "config.retire" => Call::ConfigRetire,
            "notices.put_away" => {
                Call::PutAway { notices: serde_json::from_value(p.get("notices")?.clone()).ok()? }
            }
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
            "pending.resolve" => {
                Call::Resolve { pending: s("pending")?, yes: p.get("yes")?.as_bool()? }
            }
            "eval.open" => Call::EvalOpen {
                unit: s("unit")?,
                request: s("request")?,
                harness: s("harness"),
                model: s("model"),
                effort: s("effort"),
            },
            "weave" => Call::Weave {
                pane: n("pane").map(|n| n as u32),
                token: s("token"),
                verb: WeaveVerb::of(p)?,
            },
            "act.became" => Call::Became { act: s("act")? },
            "voice" => Call::Voice(VoiceAct::of(p)?),
            "detach" => Call::Detach,
            "project.dismiss" => Call::Dismiss,
            "project.close" => Call::CloseProject,
            "project.prepare" => Call::Prepare,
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
            Event::Output { pane, seq, bytes } => {
                ("pane.output", json!({"pane": pane, "seq": seq, "bytes": b64(bytes)}))
            }
            Event::Units { units, records, work } => {
                ("units", json!({"units": units, "records": records, "work": work}))
            }
            Event::Pending { id, pane, what, why, payload, go } => {
                ("pending.added", pending_json(id, *pane, what, why, payload, go.as_ref()))
            }
            Event::Progress { job } => ("progress", json!({"job": job})),
            Event::Resolved { id, yes } => ("pending.resolved", json!({"id": id, "yes": yes})),
            Event::Presence { at } => ("presence", json!({"at": at})),
            Event::Turbo { on } => ("turbo", json!({"on": on})),
            Event::Config { config } => ("config", config.clone()),
            Event::Notices { away } => ("notices", json!({"away": away})),
            Event::StartAtLogin { on } => ("start_at_login", json!({"on": on})),
            Event::Reopened { since } => ("project.reopened", json!({"since": since})),
            Event::Closed => ("project.closed", json!({})),
            Event::Weave { state } => ("weave.state", state.clone()),
            Event::Session { state } => ("session.state", state.clone()),
            Event::Said { pane, said } => ("session.said", json!({"pane": pane, "said": said})),
            Event::Voice { view } => ("voice", json!({"view": view})),
            Event::Heard { listening, text, open, done, fault } => (
                "heard",
                json!({"listening": listening, "text": text, "open": open, "done": done,
                       "fault": fault}),
            ),
            Event::Update { version } => ("update.waiting", json!({"version": version})),
            Event::Remote { view } => ("remote", json!({"view": view})),
            Event::RemoteAct { act } => ("remote.act", act.clone()),
            Event::Readiness { states } => ("readiness", json!({"states": states})),
            Event::Setup { view } => ("setup", json!({"view": view})),
            Event::Workspace { setup } => ("workspace", json!({"setup": setup})),
            Event::Agents { changed, gone, earlier, zone } => (
                "agents",
                json!({"changed": changed, "gone": gone, "earlier": earlier, "zone": zone}),
            ),
            Event::Signal(sent) => ("signal", serde_json::to_value(sent).unwrap_or_default()),
        }
    }

    fn of(method: &str, p: &Value) -> Option<Self> {
        let s = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_string);
        let n = |k: &str| p.get(k).and_then(Value::as_u64);
        Some(match method {
            "pane.output" => Event::Output {
                pane: n("pane")? as u32,
                seq: n("seq")?,
                bytes: un_b64(p.get("bytes")?.as_str()?)?,
            },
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
            "pending.resolved" => Event::Resolved { id: s("id")?, yes: p.get("yes")?.as_bool()? },
            "presence" => Event::Presence { at: p.get("at")?.as_i64()? },
            "turbo" => Event::Turbo { on: p.get("on")?.as_bool()? },
            "config" => Event::Config { config: p.clone() },
            "notices" => {
                Event::Notices { away: serde_json::from_value(p.get("away")?.clone()).ok()? }
            }
            "start_at_login" => Event::StartAtLogin { on: p.get("on")?.as_bool()? },
            "project.reopened" => Event::Reopened { since: p.get("since")?.as_i64() },
            "project.closed" => Event::Closed,
            "weave.state" => Event::Weave { state: p.clone() },
            "session.state" => Event::Session { state: p.clone() },
            "session.said" => Event::Said { pane: n("pane")? as u32, said: p.get("said")?.clone() },
            "voice" => Event::Voice { view: serde_json::from_value(p.get("view")?.clone()).ok()? },
            "heard" => Event::Heard {
                listening: n("listening")?,
                text: s("text")?,
                open: s("open")?,
                done: p.get("done")?.as_bool()?,
                fault: s("fault"),
            },
            "update.waiting" => {
                Event::Update { version: p.get("version")?.as_str().map(str::to_string) }
            }
            "remote" => Event::Remote { view: p.get("view")?.clone() },
            "remote.act" => {
                p.get("act")?.as_str()?;
                Event::RemoteAct { act: p.clone() }
            }
            "readiness" => Event::Readiness { states: p.get("states")?.clone() },
            "setup" => Event::Setup { view: p.get("view")?.clone() },
            "workspace" => {
                Event::Workspace { setup: serde_json::from_value(p.get("setup")?.clone()).ok()? }
            }
            "agents" => Event::Agents {
                changed: serde_json::from_value(p.get("changed")?.clone()).ok()?,
                gone: serde_json::from_value(p.get("gone")?.clone()).ok()?,
                earlier: n("earlier").unwrap_or(0) as usize,
                zone: p.get("zone").and_then(Value::as_i64).unwrap_or(0),
            },
            "signal" => Event::Signal(Box::new(serde_json::from_value(p.clone()).ok()?)),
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

impl Line {
    /// One line, newline included.
    pub fn encode(&self) -> Vec<u8> {
        let v = match self {
            Line::Call { id, call } => {
                let (method, params) = call.parts();
                let mut line = json!({"id": id, "method": method, "params": params});
                if let Call::Once { act, .. } = call {
                    line["act"] = json!(act);
                }
                line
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
            Some(id) => {
                let call = Call::of(method, &params)?;
                let call = match v.get("act").and_then(Value::as_str) {
                    Some(act) => Call::Once { act: act.to_string(), call: Box::new(call) },
                    None => call,
                };
                Some(Line::Call { id, call })
            }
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
    use weft_core::turns::Turn;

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
            Call::CloseAgent { pane: 3 },
            Call::StartSession {
                harness: "grok".into(),
                session: Some("s1".into()),
                folder: Some("/w".into()),
                account: Some("x".into()),
            },
            Call::Session {
                pane: 3,
                verb: SessionVerb::Prompt { text: "Hi.\nNow.".into(), step: None, files: vec![] },
            },
            Call::Session {
                pane: 3,
                verb: SessionVerb::Prompt {
                    text: "Hi.".into(),
                    step: Some(Step::Plan),
                    files: vec![],
                },
            },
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
            Call::Session { pane: 3, verb: SessionVerb::Stop { id: "t1".into() } },
            Call::Session {
                pane: 3,
                verb: SessionVerb::Inbox { id: "m1".into(), act: "edit".into() },
            },
            Call::Session {
                pane: 3,
                verb: SessionVerb::Pick { model: None, effort: Some("low".into()) },
            },
            Call::Session {
                pane: 3,
                verb: SessionVerb::Terminal { rows: 24, cols: 80, light: true },
            },
            Call::Session { pane: 3, verb: SessionVerb::Back },
            Call::Session { pane: 3, verb: SessionVerb::Resume },
            Call::Session { pane: 3, verb: SessionVerb::End },
            // Arbitrary bytes, including what JSON cannot hold as text.
            Call::Input { pane: 2, bytes: vec![0x00, 0x1b, 0xff, b'a'] },
            Call::Resize { pane: 1, rows: 24, cols: 80 },
            Call::Resolve { pending: "pnd_1".into(), yes: false },
            Call::Resolve { pending: "pnd_1".into(), yes: true },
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
                text: None,
                eval: None,
                draft: None,
            },
            Call::Act {
                act: "ask".into(),
                unit: None,
                text: Some("do it".into()),
                eval: None,
                draft: None,
            },
            Call::Act {
                act: "ask".into(),
                unit: None,
                text: Some("do it".into()),
                eval: None,
                draft: None,
            },
            Call::Act {
                act: "decide".into(),
                unit: None,
                text: None,
                eval: Some("evl_1".into()),
                draft: None,
            },
            Call::Read {
                what: "judges".into(),
                unit: "ask_1".into(),
                pane: None,
                before: None,
                after: None,
                q: None,
            },
            Call::Read {
                what: "sessions".into(),
                unit: String::new(),
                pane: None,
                before: None,
                after: Some("codex/s9".into()),
                q: Some("login".into()),
            },
            Call::Setup {
                act: "locate".into(),
                harness: "codex".into(),
                path: "/opt/codex".into(),
                account: "x".into(),
                light: false,
            },
            Call::Available,
            Call::Turbo { on: true },
            Call::ConfigGet,
            Call::ConfigRetire,
            Call::PutAway { notices: vec![("eval evl_1".into(), 9)] },
            Call::Voice(VoiceAct::Look),
            Call::Voice(VoiceAct::Add("vi".into())),
            Call::Voice(VoiceAct::Remove("vi".into())),
            Call::Voice(VoiceAct::Key(Some("sk-1".into()))),
            Call::Voice(VoiceAct::Key(None)),
            Call::Voice(VoiceAct::Test),
            Call::Voice(VoiceAct::Listen),
            Call::Voice(VoiceAct::Sound { listening: 4, sound: vec![0, 1, 255] }),
            Call::Voice(VoiceAct::Stop { listening: 4 }),
            Call::Voice(VoiceAct::Drop { listening: 4 }),
            Call::ConfigSet {
                scope: "machine".into(),
                key: vec!["routing".into(), "eval".into()],
                value: Some(json!("codex")),
            },
            Call::ConfigSet { scope: "machine".into(), key: vec!["turbo".into()], value: None },
            Call::Weave {
                pane: Some(2),
                token: Some("t0k".into()),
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
                verb: WeaveVerb::Ready {
                    item: "ask_1".into(),
                    text: "done".into(),
                    without: vec!["helper".into()],
                    not_done: true,
                },
            },
            Call::Weave {
                pane: Some(2),
                token: Some("t0k".into()),
                verb: WeaveVerb::Unask { step: "demo/q-1".into() },
            },
            Call::Weave {
                pane: Some(3),
                token: None,
                verb: WeaveVerb::Wake {
                    item: "ask_1".into(),
                    at: "15:00".into(),
                    text: "Check the deploy.".into(),
                },
            },
            Call::Weave {
                pane: Some(2),
                token: Some("t0k".into()),
                verb: WeaveVerb::Learned { text: "pricer cites its source".into(), weft: false },
            },
            Call::Weave {
                pane: Some(5),
                token: Some("t0k".into()),
                verb: WeaveVerb::Coach { name: "research".into() },
            },
            Call::Weave {
                pane: Some(2),
                token: Some("t0k".into()),
                verb: WeaveVerb::State { item: None, step: Some("ask_2".into()) },
            },
            Call::Weave {
                pane: None,
                token: None,
                verb: WeaveVerb::Start { folder: "/home/me/work".into(), name: "delivery".into() },
            },
            Call::Weave {
                pane: None,
                token: None,
                verb: WeaveVerb::Stop { folder: "/home/me/work".into(), name: "delivery".into() },
            },
            Call::Weave {
                pane: None,
                token: None,
                verb: WeaveVerb::Check { folder: "/w".into(), name: "delivery".into() },
            },
            Call::Weave {
                pane: None,
                token: None,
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
                verb: WeaveVerb::Make {
                    folder: "/w".into(),
                    harness: "codex".into(),
                    name: Some("delivery".into()),
                },
            },
            Call::Weave { pane: Some(4), token: Some("t".into()), verb: WeaveVerb::Making },
            Call::Weave {
                pane: Some(0),
                token: Some("t".into()),
                verb: WeaveVerb::State { item: None, step: None },
            },
            Call::Weave {
                pane: None,
                token: None,
                verb: WeaveVerb::Status { folder: "/w".into(), name: "delivery".into() },
            },
            Call::Weave {
                pane: None,
                token: None,
                verb: WeaveVerb::Apply { folder: "/w".into(), pane: 4 },
            },
            Call::Weave {
                pane: None,
                token: None,
                verb: WeaveVerb::Delete { folder: "/w".into(), name: "delivery".into() },
            },
            Call::RemoteView { view: json!({"state": "off"}) },
            Call::Remote { act: json!({"act": "allow", "device": "d_1", "yes": true}) },
            Call::StartAtLogin { on: true, program: "/w/weft".into(), path: "/usr/bin".into() },
            Call::Dismiss,
            Call::CloseProject,
            Call::Prepare,
            Call::SkipAdd { file: ".gitignore".into(), line: "/output/".into() },
            Call::Update { version: "0.2.1".into(), program: "/w/weft".into() },
            Call::Detach,
            Call::Shutdown,
            Call::Became { act: "a1".into() },
        ] {
            assert!(matches!(call.clone().once(), Call::Once { .. }) == call.changes());
            roundtrip(Line::Call { id: 7, call: call.clone() });
            roundtrip(Line::Call {
                id: 7,
                call: Call::Once { act: "a1".into(), call: Box::new(call) },
            });
        }
    }

    #[test]
    fn a_staged_prompt_survives_the_wire() {
        roundtrip(Line::Call {
            id: 1,
            call: Call::Stage {
                pane: 0,
                bytes: b"/plan ship it".to_vec(),
                what: "Ready to send to codex".into(),
                why: "This is the exact wording.".into(),
            },
        });
    }

    #[test]
    fn every_event_survives_the_wire() {
        for event in [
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
            Event::Notices {
                away: weft_core::notice::Away {
                    before: 5,
                    ids: [("eval evl_1".to_string(), 9)].into(),
                    seen: [("update Weft 0.9.2".to_string(), 7)].into(),
                },
            },
            Event::StartAtLogin { on: false },
            Event::Reopened { since: Some(1_790_000_000_000) },
            Event::Weave { state: json!({"weave": "demo", "staged": [], "cards": []}) },
            Event::Session { state: json!({"pane": 3, "runs": "headless"}) },
            Event::Said { pane: 3, said: json!({"words": "hi"}) },
            Event::Voice { view: weft_core::voice::View::default() },
            Event::Heard {
                listening: 4,
                text: "Now show it".into(),
                open: "on the".into(),
                done: false,
                fault: None,
            },
            Event::Reopened { since: None },
            Event::Closed,
            Event::Update { version: Some("0.2.1".into()) },
            Event::Update { version: None },
            Event::Remote { view: json!({"state": "on"}) },
            Event::RemoteAct { act: json!({"act": "stop"}) },
            Event::Readiness { states: json!({"codex": "ready"}) },
            Event::Setup { view: json!({"rows": []}) },
            Event::Workspace {
                setup: Some(weft_core::workspace::Needs::refused(Some("workspace.no_commit"))),
            },
            Event::Workspace { setup: None },
            Event::Agents {
                gone: vec!["codex/s0".into(), "grok/pane 3".into()],
                earlier: 1_204,
                changed: vec![weft_core::sessions::Row {
                    id: "s1".into(),
                    harness: "claude-code".into(),
                    account: None,
                    state: weft_core::sessions::State::Quiet,
                    turn: Some(Turn::TurnEnded),
                    started: 1,
                    last: 2,
                    title: None,
                    asks: 0,
                    pane: None,
                    resumable: true,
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
        wire.extend(Line::Event(Event::Presence { at: 4 }).encode());
        let mut lines = Lines::new(&wire[..]);
        assert_eq!(lines.next().unwrap(), Some(Line::Event(Event::Presence { at: 4 })));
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

    #[test]
    fn a_key_is_not_written_where_a_call_is() {
        let call = Call::Voice(VoiceAct::Key(Some("sk-secret".into())));
        assert!(!format!("{call:?}").contains("secret"));
    }
}
