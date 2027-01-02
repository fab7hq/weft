//! The session server.
//!
//! The server owns the agents' sessions. A client is one view of them:
//! closing it, losing an SSH connection, or quitting Weft leaves the agents
//! working.
//!
//! **One daemon, many projects.** A client names its project when it opens
//! it and sees only that project's agents, numbered from one within it. Nothing
//! crosses between projects here; that a single process holds them all is
//! what later makes it possible.

use std::collections::HashMap;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use anyhow::Result;

use crate::turns::Turn;

mod accounts;
mod acts;
mod agents;
mod config;
mod eval;
mod eval_line;
mod headless;
mod jobs;
mod judges;
mod limits;
mod login;
mod models;
mod notices;
mod offers;
mod own;
mod prepare;
mod remote;
mod sends;
mod sign_in;
mod signals;
mod sub_agents;
mod voice;
mod weave;
mod weave_make;
mod weave_setup;

use weft_core::accounts::OWN;
use weft_proto::{self, Call, Event as Out, Line, Lines, PROTOCOL};

mod clients;
mod projects;
mod request;
mod serve;
mod setup;
#[cfg(test)]
mod tests;

use clients::*;
use request::*;
use serve::*;
use setup::*;

/// The pane a dialog that types nothing names: no pane.
const NO_PANE: u32 = u32::MAX;

/// The most lines of a terminal's history a client opening its project is sent.
const HISTORY_MAX: usize = 2_000;

/// The longest a write to a client may wait on it. One that stops reading is
/// let go after this: the daemon is one loop, and everything waits with it.
const CLIENT_WRITE: std::time::Duration = std::time::Duration::from_millis(500);

/// At most one `presence` in this long.
const PRESENCE_EVERY: std::time::Duration = std::time::Duration::from_secs(10);

/// How often a project RingFrame is not set up in is asked again, while a
/// person works through its checklist.
const RECHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(3);

/// Something that would be typed, waiting on a person.
///
/// It lives here rather than in a client so that every attached client sees
/// the same question and only one of them can answer it. Nothing is written
/// until it is resolved.
struct Waiting {
    id: String,
    pane: u32,
    /// What the person is shown, kept for a client that opens the project
    /// after it was staged (remote.md D5).
    what: String,
    why: String,
    payload: Vec<u8>,
    /// The Eval Stop cancels.
    stop: Option<String>,
    /// Its yes button, when not Send.
    go: Option<weft_proto::Go>,
    /// What it types stays out of the dialog.
    hidden: bool,
}

/// One project's panes. Panes are numbered within it, so a client counts from
/// one whatever else the daemon is holding.
struct Project {
    root: PathBuf,
    /// When this daemon opened it, as receipts count time.
    opened: i64,
    roster: agents::Roster,
    /// The record, followed here rather than in every client. One reader, and
    /// clients are told what it says.
    ledger: crate::ledger::Ledger,
    waiting: Vec<Waiting>,
    known: config::Known,
    evals: eval::Evals,
    setup: prepare::Setup,
    /// Closed: no window had it open and none of its agents was running when
    /// the last one left. Its place in the list stays, so every other
    /// project keeps its number; the next window to open its path gets a new
    /// one.
    closed: bool,
    /// The person closed it: it is closed once the last of its agents ended,
    /// whoever has it open, and nothing starts in it until then.
    closing: bool,
    /// Reopened after an unclean end, at this time: kept open
    /// with no window until someone acts in it or dismisses it.
    reopened: Option<i64>,
    teams: weave::Teams,
}

impl Project {
    fn runs_agents(&self) -> bool {
        self.roster.agents.iter().any(|a| a.running())
    }

    /// An agent runs, or a team is on: its triggers fire with no pane open.
    fn in_use(&self) -> bool {
        self.runs_agents() || self.teams.on.iter().any(|w| !w.trial)
    }
}

/// What the accept loop and the pane readers hand to the one thread that owns
/// the panes, so nothing needs a lock held across a blocking read.
enum Wake {
    Client(UnixStream),
    /// A weave's watch ran: what it printed, or why it failed.
    Watched {
        project: usize,
        weave: String,
        trigger: usize,
        output: Result<String, String>,
    },
    /// A client's connection ended, with or without saying Detach.
    Left(u64),
    Request {
        client: u64,
        call_id: u64,
        call: Call,
    },
    /// What became of the process of an agent that runs with no terminal, its
    /// `run`th.
    Agent {
        project: usize,
        pane: u32,
        run: u64,
        did: headless::Did,
    },
    /// How many files a session has for an Eval to read, as its `count`th
    /// count found, and whether a subagent of it still works.
    ToRead {
        project: usize,
        pane: u32,
        count: u64,
        works: bool,
        files: Option<usize>,
    },
    /// How many files a finished item of a team changed; none when it could
    /// not be read.
    ItemFiles {
        project: usize,
        item: String,
        files: Option<usize>,
    },
    /// What a session's harness says are its agent's replies and thinking,
    /// or nothing; and the read that waits for it.
    Spoken {
        project: usize,
        of: (String, String),
        told: Option<weft_core::spoken::Spoken>,
        to: agents::Reading,
    },
    /// About what each agent app offers to run on.
    Models(models::Did),
    /// What one app says is left of the person's plan.
    Limits(Box<limits::Said>),
    Voice(voice::Did),
    /// Time to look at the ledgers again.
    Tick,
    /// Ten times a second: time to send the jobs that fell due.
    Frames,
    /// A harness answered what it has installed. Asked off the run loop,
    /// because asking costs a process and panes must not wait on it.
    Readiness {
        /// The project asked for, or every project: what an app has is the
        /// machine's.
        project: Option<usize>,
        harness: String,
        state: weft_core::readiness::Readiness,
    },
    /// The latest release was asked again: each open project's view is
    /// looked at again, so Updates says what is behind now.
    Checked,
    /// The RingFrame view moved.
    Setup {
        to: Viewer,
        view: serde_json::Value,
    },
    /// What the `run`th login of an app did.
    SignIn {
        run: u64,
        did: sign_in::Did,
    },
    /// The login of a new account is over.
    Account(Box<accounts::Added>),
    /// Who the apps say is signed in.
    Says(Vec<crate::onboarding::Says>),
    /// A fab7 release was installed: every project reads its harness files again.
    HarnessFiles,
    /// The person said where a harness's program is: every project runs it
    /// from there from now on.
    Program {
        harness: String,
        program: String,
    },
    /// The lines an Eval just looked at offered for its own files.
    SkipOffered {
        project: usize,
        lines: Vec<weft_core::skip::Fix>,
    },
    /// RingFrame was asked again to set a project up, and this is what it
    /// still needs, if anything.
    Workspace {
        project: usize,
        setup: Option<weft_core::workspace::Needs>,
    },
    /// A call a worker finished, for the client that made it.
    Answer {
        client: u64,
        call_id: u64,
        answer: Answer,
    },
    /// RingFrame reads a `config.set`'s settings: make the change.
    ConfigChecked {
        client: u64,
        call_id: u64,
        key: Vec<String>,
        value: Option<serde_json::Value>,
    },
    /// RingFrame was asked about a project a client is opening: it is
    /// answered now.
    Opened {
        client: u64,
        call_id: u64,
        project: usize,
        raw: bool,
        setup: Option<weft_core::workspace::Needs>,
    },
    /// RingFrame opened an Eval, or would not: its readers start now.
    EvalOpened {
        project: usize,
        opening: Box<eval::Opening>,
        opened: Result<String, Answer>,
    },
    /// What the judges of an Eval do next, as RingFrame's answers decided.
    Judged {
        project: usize,
        eval_id: String,
        did: Vec<judges::Did>,
        /// What its readers are doing, as its record says now.
        seen: Option<judges::Seen>,
    },
    /// A hook, from `weft signal`.
    Signal(Box<weft_core::signal::Sent>),
    /// A session's turn, as its harness's own stream said it.
    Heard {
        harness: String,
        heard: weft_core::listen::Heard,
    },
    /// A harness's stream ended: its server closed it.
    Unheard {
        harness: String,
    },
    /// A project's first prompts were read, off the run loop: the reader
    /// comes back with what it read.
    FirstPrompts {
        project: usize,
        reader: agents::FirstPrompts,
        titles: std::collections::BTreeMap<String, ringframe::api::Titled>,
    },
    /// Receipts too old to keep were removed from disk.
    Pruned(Vec<PathBuf>),
    /// A job moved.
    Progress {
        id: String,
        change: jobs::Move,
    },
}

pub struct Session {
    projects: Vec<Project>,
    /// The socket this daemon listens on, which every harness it starts is
    /// told as `$WEFT_SOCKET`.
    socket: PathBuf,
    /// Weft's own session receipts, beside `config`.
    receipts: PathBuf,
    heard: signals::Heard,
    clients: Clients,
    tx: Sender<Wake>,
    next_pending: u64,
    /// While the projects an earlier daemon left open are opened again, the
    /// list they come from is not rewritten in part: a read meanwhile would
    /// find some of them gone.
    reopening: bool,
    /// Weft's `config.toml`, read each time a project opens.
    config: PathBuf,
    /// The harnesses to use instead of the files beside `config`, for a test
    /// that must not depend on the machine's.
    harnesses: Option<weft_core::harness::Harnesses>,
    /// The machine, or the world a test describes: every program the daemon
    /// runs, and every question it asks of the machine, goes through it.
    outside: crate::outside::Shared,
    /// Handed harnesses through [`Session::serve_with`] are taken as set up
    /// for RingFrame without asking; in a world of its own, a test says so.
    assume_ready: bool,
    /// What the machine's apps have is changed by one setup at a time:
    /// another waits, then looks again before it acts.
    changing: Arc<std::sync::Mutex<()>>,
    /// Keeps `weft remote` running while remote access is on.
    supervisor: remote::Supervisor,
    /// A project a client dismissed, closed once its answer is sent.
    dismissed: Option<usize>,
    /// A newer Weft a window said is installed: started on once no agent runs.
    update: Option<Newer>,
    /// What each agent app last said it offers to run on.
    models: models::Kept,
    limits: limits::Kept,
    accounts: crate::accounts::Kept,
    voice: voice::Voice,
    looks: accounts::Looks,
    /// Which notifications were put away.
    notices: notices::Notices,
    sign_ins: sign_in::SignIns,
    _held: Option<crate::versions::Held>,
    /// What takes a while, told as it goes: made here, kept on the board.
    /// When old copies of files that were sent were last cleared.
    sent_cleared: Option<std::time::Instant>,
    jobs: jobs::Jobs,
    board: jobs::Board,
    acts: acts::Acts,
    /// Whose work each agent's turn is, and which files are whose.
    own: own::Own,
}

/// What a call answers with. Everything gets one, so a client is never left
/// waiting on a call the daemon quietly dropped.
#[derive(Clone)]
enum Answer {
    Ok(serde_json::Value),
    /// A code a program can branch on, and a sentence for a person.
    No(&'static str, String),
    /// The session is ending.
    Done,
    /// A worker answers it, once what it waits on is done.
    Later,
}

impl Answer {
    fn nothing() -> Self {
        Answer::Ok(serde_json::json!({}))
    }

    /// What an earlier Weft did with an Ask, and no Weft does now: never
    /// taken for a plain message.
    fn unsupported() -> Self {
        Answer::No("unsupported", weft_core::words::word("why.no_asks").into())
    }

    fn closing() -> Self {
        Answer::No("closing", weft_core::words::word("why.closing").into())
    }

    fn no_pane(pane: u32) -> Self {
        Answer::No("no_pane", format!("there is no agent {pane} here"))
    }

    fn no_project() -> Self {
        Answer::No("no_project", "open a project first".into())
    }

    fn line(self, id: u64) -> Line {
        match self {
            Answer::Ok(result) => Line::Result { id, result },
            Answer::Done | Answer::Later => Line::Result { id, result: serde_json::json!({}) },
            Answer::No(code, message) => Line::Error { id, code: code.into(), message },
        }
    }
}

/// Set for a daemon an update started, which ended nothing.
const UPDATED: &str = "WEFT_UPDATED";

impl Session {
    /// Weft's own folder, where its config lives.
    fn weft_dir(&self) -> PathBuf {
        self.config.parent().unwrap_or_else(|| Path::new(".")).to_path_buf()
    }
}
