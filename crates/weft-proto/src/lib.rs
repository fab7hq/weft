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

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::too_many_lines))]

mod call;
mod line;
mod socket;
pub mod team;
#[cfg(test)]
mod tests;
mod verbs;

pub use call::*;
pub use line::*;
pub use socket::*;
pub use verbs::*;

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
    /// Stop this project's teams, agents and Evals, as closing it does. It
    /// stays in the person's list, and its teams run again once it opens.
    StopProject,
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
    /// Voice: its languages, and what the person says. Answers with the view ([`weft_core::voice::View`]), and `listen` with
    /// `{"listening": id}`.
    Voice(VoiceAct),
    /// Leave, without stopping anything.
    Detach,
    /// Stop every agent and end the session.
    Shutdown,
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
    /// to: the words that stay, and those that may change. `closed`: it takes
    /// no more sound, and the last words are still to come. `done` is the last
    /// of it, with a `fault`'s code when it could not be read.
    Heard {
        listening: u64,
        text: String,
        open: String,
        closed: bool,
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

// --- bytes in a text protocol ------------------------------------------------

// --- the method names --------------------------------------------------------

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
