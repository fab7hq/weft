//! The session server.
//!
//! The server owns the pane processes. A client is one view of them: closing
//! it, losing an SSH connection, or quitting Weft leaves the agents working.
//!
//! What a client sees on attaching is each pane's screen, its modes and its
//! recent history, then every chunk printed after it, so a client that
//! arrives late shows the screen a client that never left would be showing.
//!
//! **One daemon, many projects.** A client names its project when it attaches
//! and sees only that project's panes, numbered from one within it. Nothing
//! crosses between projects here; that a single process holds them all is
//! what later makes it possible.

use std::collections::HashMap;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use anyhow::Result;

use crate::pane::Pane;
use crate::turns::Turn;

mod agents;
mod config;
mod headless;
mod jobs;
mod judges;
mod login;
mod marking;
mod offers;
mod prepare;
mod remote;
mod screens;
mod skip;
mod typing;
mod weave;
mod weave_make;
mod weave_setup;

use typing::*;

/// Each pane's agent state, and every session's latest event.
type Agents = (Vec<Option<Turn>>, Vec<weft_core::sessions::Row>);

/// What an act is on: a work, a pane, the words of an Ask, an Eval's round.
struct On<'a> {
    unit: Option<&'a str>,
    pane: Option<u32>,
    text: Option<&'a str>,
    eval: Option<&'a str>,
    /// A harness to start a new agent of, to ask in instead of `pane`.
    start: Option<&'a str>,
    /// What the person chose in the sheet before Send.
    draft: Option<&'a weft_core::ask::Draft>,
}
use weft_proto::{self, Call, Event as Out, Line, Lines, PROTOCOL, PaneInfo};

/// The pane a dialog that types nothing names: no pane.
const NO_PANE: u32 = u32::MAX;

/// The most lines of a pane's history one `read` answers.
const HISTORY_MAX: usize = 2_000;

/// The longest a write to a client may wait on it. One that stops reading is
/// let go after this: the daemon is one loop, and everything waits with it.
const CLIENT_WRITE: std::time::Duration = std::time::Duration::from_millis(500);

/// Send a line to a client: false when it has gone or stopped reading. Then
/// nothing more is written to it, and it reads the end of what it was sent,
/// so it knows it was let go. What it wrote is still read: a signal's
/// connection closes as soon as it has written.
fn deliver(s: &mut UnixStream, wire: &[u8]) -> bool {
    let sent = weft_proto::send(s, wire).is_ok();
    if !sent {
        let _ = s.shutdown(std::net::Shutdown::Write);
    }
    sent
}

/// At most one `presence` in this long.
const PRESENCE_EVERY: std::time::Duration = std::time::Duration::from_secs(10);

/// How often a project RingFrame is not set up in is asked again, while a
/// person works through its checklist.
const RECHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(3);

struct Slot {
    /// Its id, which is given when it starts and never changed (closing
    /// another pane renumbers nothing a client holds), its harness and
    /// command line, and the session Weft bound to it: this pane's entry in
    /// `panes.json`.
    map: crate::turns::Started,
    pane: Pane,
    /// The size the agent was last given, and the size each window last
    /// drew it at. A pane takes the size of the window that last focused it
    /// or typed into it, so two windows of different sizes never squeeze an
    /// agent for the other.
    size: (u16, u16),
    wants: HashMap<u64, (u16, u16)>,
    /// Started in turbo mode: its harness's turbo flags were added to the
    /// command line it was asked for, which `spec` keeps as it was.
    turbo: bool,
    /// `$WEFT_PANE_TOKEN`: 128 random bits, kept here and nowhere else. A
    /// signal naming this pane counts only with it.
    token: String,
    /// The harness's own transcript, as its hooks last named it: kept here
    /// and nowhere else, for its Conversation.
    transcript: Option<std::path::PathBuf>,
    /// The files its conversation pointed at: the only ones its devices may read.
    files: std::collections::HashSet<std::path::PathBuf>,
    /// When the pane last printed output, and the PTY sequence and reading
    /// from `weft-sense` Head 1 once output settles for 150 ms or a hook arrives.
    last_output_at: std::time::Instant,
    sense_settled_seq: u64,
    sensed_surface: Option<weft_sense::SurfaceReading>,
    /// The screen's text as Sense last read it: the same text is not read
    /// again. And whether a read is under way, off the run loop.
    sensed_text: Option<String>,
    sensing: bool,
    /// When its last read began: a moving screen is read at most every two seconds.
    sensed_at: Option<std::time::Instant>,
    /// The output sequence at which a still screen was told for a gap its
    /// harness names: told once per screen.
    gap_told: u64,
    /// Types this pane's sends one after another, off the run loop: made at
    /// its first send, ended with the pane.
    typer: Option<Sender<typing::Job>>,
    /// The Eval it judges, for a judge pane Weft started.
    judge: Option<String>,
    /// The folder its agent last said it works in, by its hooks; until
    /// then, the folder it was started in when apart from the root.
    folder: Option<PathBuf>,
    /// When Weft last typed into it what its agent has not taken yet: see
    /// [`typing::TAKEN_WITHIN`].
    untaken: Option<std::time::Instant>,
    /// While Weft opens it: until its agent is ready and took what Weft
    /// typed into it.
    opened: Option<typing::Opened>,
    /// Its agent needs the person, and whether they have read that: a new
    /// wait is unread again.
    wait: Wait,
}

/// Whether a pane's agent needs its person, as last told, and whether they
/// read it (the bell's Notifications).
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Wait {
    needs: bool,
    read: bool,
}

impl Slot {
    /// Give the agent this window's size, if it drew it at one.
    fn follow(&mut self, client: u64) {
        if let Some(&size) = self.wants.get(&client)
            && size != self.size
            && self.pane.resize(size.0, size.1).is_ok()
        {
            self.size = size;
        }
    }

    fn record(&mut self) {
        self.last_output_at = std::time::Instant::now();
    }
}

/// A newer Weft, and where its program is.
#[derive(Clone)]
struct Newer {
    version: String,
    program: PathBuf,
}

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
    how: weft_core::inject::Handoff,
    /// The Ask whose prompt this sends: delivered only when its pane reports
    /// receiving it.
    sends: Option<String>,
    /// The Ask Send compiles first, when this shows one not yet recorded.
    compile: Option<crate::ringframe::AskDraft>,
    /// The Eval Send opens, then hands to judges.
    eval: Option<crate::acts::Debate>,
    /// The Eval Stop voids.
    stop: Option<String>,
    /// Its yes button, when not Send.
    go: Option<weft_proto::Go>,
    /// What it types stays out of the dialog.
    hidden: bool,
    /// Its send, told as it goes, once the person said yes.
    job: Option<jobs::Handle>,
    /// An Eval dialog's reads, said again when a line is written.
    reads: Option<Box<crate::reads::EvalReads>>,
}

/// One project's panes. Panes are numbered within it, so a client counts from
/// one whatever else the daemon is holding.
struct Project {
    root: PathBuf,
    /// When this daemon opened it, as receipts count time.
    opened: i64,
    panes: Vec<Slot>,
    /// The agents that run with no terminal, numbered as the panes are.
    agents: Vec<headless::Agent>,
    /// The id the next pane started here is given.
    next_pane: u32,
    /// The record, followed here rather than in every client. One reader, and
    /// clients are told what it says.
    ledger: crate::ledger::Ledger,
    /// Each session's first prompt, as RingFrame titles it: what names an
    /// agent no Ask has titled.
    first_prompts: agents::Firsts,
    waiting: Vec<Waiting>,
    /// Which harness takes which act here, and what each harness answers
    /// about itself. Both are the machine's, so both are asked here.
    routing: weft_core::routing::Routing,
    /// The configuration layers RingFrame reads here, if any.
    ringframe: Option<String>,
    /// Whether clients tell the person when an agent needs them.
    notify: bool,
    /// Whether agents started here get their harness's turbo flags.
    turbo: bool,
    readiness: HashMap<String, weft_core::readiness::Readiness>,
    /// Sends said yes to that wait for their agent to be ready, looked at on
    /// each tick rather than waited on, so nothing else stops meanwhile.
    starting: Vec<Starting>,
    /// Sends of an Ask typed and submitted, each waiting for what its pane
    /// reports it received.
    due: Vec<typing::Due>,
    /// The judges of each Eval opened here.
    benches: Vec<judges::Bench>,
    /// The works whose Eval RingFrame is opening now, by root Ask: a second
    /// Eval of one is refused until the first has opened or failed.
    opening: std::collections::HashSet<String>,
    /// Evals held while their work's agent marks data and output, each
    /// opened when that agent's turn ends.
    marking: Vec<marking::Marking>,
    /// The sessions judges ran here, which are no agent of the person's:
    /// `.fab7/weft/judges.json`.
    judged: std::collections::HashSet<String>,
    /// The Evals the last Weft was judging here, with each role's harness:
    /// seated again when a window opens the project.
    unseated: Vec<(String, judges::Hosts)>,
    /// The harnesses Weft has a file for, read when the project opened, and
    /// the files it could not read.
    harnesses: weft_core::harness::Harnesses,
    unread: Vec<String>,
    /// Each agent's state, from its hooks' receipts; the session index built
    /// from them; and what clients were last told of both.
    turns: crate::turns::Turns,
    index: agents::Index,
    told: agents::Told,
    /// When ended sessions were last archived here.
    archived: Option<std::time::Instant>,
    /// Harness processes a receipt named and that have since gone: one
    /// gone with its start time never comes back, so it is not asked again.
    gone: std::collections::HashSet<(u32, String)>,
    /// What this project still needs before RingFrame is set up in it, if it
    /// is not; when that was last asked, and whether it is being asked now.
    setup: Option<weft_core::workspace::Needs>,
    /// Why an Ask could not finish here, as RingFrame last said, if it could not.
    gap: Option<String>,
    asked: std::time::Instant,
    asking: bool,
    /// The person's pick of it is being made ready.
    preparing: bool,
    /// Closed: no window had it open and none of its agents was running when
    /// the last one left. Its place in the list stays, so every other
    /// project keeps its number; the next window to open its path gets a new
    /// one.
    closed: bool,
    /// Reopened after an unclean end, at this time: kept open
    /// with no window until someone acts in it or dismisses it.
    reopened: Option<i64>,
    /// Its teams that ran when an earlier daemon ended are yet to run again.
    resume: bool,
    /// Which files an Eval here should skip, as the read check last found.
    skip: skip::Skip,
    /// The weaves whose lead runs here.
    weaves: Vec<weave::Running>,
    /// What clients are shown of every weave here, running or not.
    weave_shown: weave::Shown,
    /// The panes Weft opened with the `weave` skill.
    making: Vec<weave_make::Making>,
}

impl Project {
    fn slot(&mut self, id: u32) -> Option<&mut Slot> {
        self.panes.iter_mut().find(|s| s.map.pane == id)
    }

    fn runs_agents(&self) -> bool {
        self.agents.iter().any(|a| a.running())
    }

    /// Where the pane with this id is in the list, which is the order the
    /// per-pane answers come in.
    fn index_of(&self, id: u32) -> Option<usize> {
        self.panes.iter().position(|s| s.map.pane == id)
    }
}

#[derive(Default)]
struct Clients {
    next: u64,
    sinks: HashMap<u64, UnixStream>,
    /// Which project each client attached to. A client that has not attached
    /// yet is in none, and hears nothing.
    watching: HashMap<u64, usize>,
    /// Clients whose open is not answered yet: they hear nothing of their
    /// project until the answer, which holds everything as it is then.
    opening: std::collections::HashSet<u64>,
    /// The size each window opened its project at, then the size it last
    /// drew an agent at: the size an agent it asks for starts at.
    sizes: HashMap<u64, (u16, u16)>,
    /// Clients that opened their project with `output: "none"`: they are
    /// never sent a pane's raw bytes (remote.md D4).
    quiet: std::collections::HashSet<u64>,
    /// What each client called itself in its hello.
    names: HashMap<u64, String>,
    /// When `presence` was last sent.
    presence: Option<std::time::Instant>,
    /// `weft remote`'s last view, and the client that published it, which
    /// is where acts for it go (remote.md D8).
    remote: Option<(u64, serde_json::Value)>,
}

impl Clients {
    fn add(&mut self, stream: UnixStream) -> u64 {
        let id = self.next;
        self.next += 1;
        self.sinks.insert(id, stream);
        id
    }

    /// Send to everyone watching this project. A client that has gone is
    /// simply dropped — its departure is not an error, it is how a client
    /// leaves.
    fn broadcast(&mut self, project: usize, event: &Out) {
        let wire = Line::Event(event.clone()).encode();
        let (watching, opening) = (&self.watching, &self.opening);
        self.sinks.retain(|id, s| {
            watching.get(id) != Some(&project) || opening.contains(id) || deliver(s, &wire)
        });
    }

    /// Send to every client, whatever project it watches, or none.
    fn broadcast_all(&mut self, event: &Out) {
        let wire = Line::Event(event.clone()).encode();
        self.sinks.retain(|_, s| deliver(s, &wire));
    }

    fn named(&self, client: u64, name: &str) -> bool {
        self.names.get(&client).is_some_and(|n| n.starts_with(name))
    }

    /// The person typed into Weft here: say so, at most once in ten seconds.
    /// Only the app's typing counts; a remote device's is not the person at
    /// the machine (remote.md D6).
    fn typed(&mut self, client: u64) {
        if !self.named(client, "weft-desktop")
            || self.presence.is_some_and(|at| at.elapsed() < PRESENCE_EVERY)
        {
            return;
        }
        self.presence = Some(std::time::Instant::now());
        self.broadcast_all(&Out::Presence { at: crate::turns::now_millis() });
    }

    /// A pane's bytes, to everyone watching this project who asked for them.
    fn broadcast_output(&mut self, project: usize, pane: u32, seq: u64, bytes: Vec<u8>) {
        let wire = Line::Event(Out::Output { pane, seq, bytes }).encode();
        let (watching, quiet, opening) = (&self.watching, &self.quiet, &self.opening);
        self.sinks.retain(|id, s| {
            watching.get(id) != Some(&project)
                || quiet.contains(id)
                || opening.contains(id)
                || deliver(s, &wire)
        });
    }

    /// A job, to whoever has to show it: a project's to that project's
    /// clients, the machine's to every client. The client whose call began
    /// it is sent it with that call.
    fn send_job(&mut self, send: jobs::Send) {
        let wire = Line::Event(Out::Progress { job: send.job.clone() }).encode();
        let asker = send.call.map(|(client, call)| {
            let job = weft_proto::Job { call: Some(call), ..send.job.clone() };
            (client, Line::Event(Out::Progress { job }).encode())
        });
        let (watching, opening) = (&self.watching, &self.opening);
        self.sinks.retain(|id, s| {
            if let Some((client, own)) = &asker
                && client == id
            {
                return deliver(s, own);
            }
            let hears =
                send.project.is_none_or(|p| watching.get(id) == Some(&p) && !opening.contains(id));
            !hears || deliver(s, &wire)
        });
    }

    fn send_to(&mut self, id: u64, line: &Line) {
        let wire = line.encode();
        if let Some(s) = self.sinks.get_mut(&id)
            && !deliver(s, &wire)
        {
            self.sinks.remove(&id);
        }
    }
}

/// What the accept loop and the pane readers hand to the one thread that owns
/// the panes, so nothing needs a lock held across a blocking read.
/// Who is shown the RingFrame view: a project's clients, or the one client
/// that asked with no project open.
#[derive(Clone, Copy)]
enum Viewer {
    Project(usize),
    Client(u64),
}

enum Wake {
    Client(UnixStream),
    /// A lead's step, compiled by RingFrame or refused, ready to type.
    Stepped(Box<weave::Stepped>),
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
    /// A chunk a pane printed, and its number: a client that drew the
    /// pane's screen as of a number skips the chunks it already holds.
    Output {
        project: usize,
        pane: u32,
        seq: u64,
        bytes: Vec<u8>,
    },
    Exited {
        project: usize,
        pane: u32,
    },
    /// What became of the process of an agent that runs with no terminal, its
    /// `run`th.
    Agent {
        project: usize,
        pane: u32,
        run: u64,
        did: headless::Did,
    },
    /// Time to look at the ledgers again.
    Tick,
    /// Sense read a pane's screen, whose text was `text`.
    Sensed {
        root: PathBuf,
        pane: u32,
        text: String,
        reading: Option<weft_sense::SurfaceReading>,
    },
    /// Ten times a second: time to read what settled, and to frame a pane
    /// resized without printing.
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
    /// A fab7 release was installed: every project reads its harness files again.
    HarnessFiles,
    /// The person said where a harness's program is: every project runs it
    /// from there from now on.
    Program {
        harness: String,
        program: String,
    },
    /// RingFrame's read check of a project ended: its number, what it
    /// found, and the call to answer with it.
    SkipChecked {
        project: usize,
        check: u64,
        checked: Box<crate::reads::Checked>,
        call: Option<(u64, u64)>,
    },
    /// RingFrame was asked again to set a project up, and this is what it
    /// still needs, if anything, and why an Ask could not finish there.
    Workspace {
        project: usize,
        setup: Option<weft_core::workspace::Needs>,
        gap: Option<String>,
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
        project: Option<usize>,
        scope: String,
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
        gap: Option<String>,
    },
    /// RingFrame opened a unit's Eval on the person's yes, or would not: its
    /// judges start now.
    EvalOpened {
        client: u64,
        call_id: u64,
        project: usize,
        debate: Box<crate::acts::Debate>,
        opened: Result<String, crate::ringframe::Error>,
        /// The Ask it opens for: its work is refused a second Eval meanwhile.
        work: String,
        job: jobs::Handle,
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
    /// RingFrame read a project's first prompts, off the run loop: its
    /// reader comes back with what it read.
    FirstPrompts {
        project: usize,
        reader: ringframe::api::FirstPrompts,
        titles: std::collections::BTreeMap<String, String>,
    },
    /// Receipts too old to keep were removed from disk.
    Pruned(Vec<PathBuf>),
    /// A pane's worker finished typing a send: what it managed, and the Ask
    /// the send was of.
    Typed {
        project: usize,
        pane: u32,
        typed: Result<crate::pane::Attempt, weft_core::inject::Refusal>,
        sends: Option<String>,
        job: Option<jobs::Handle>,
    },
    /// A job moved.
    Progress {
        id: String,
        change: jobs::Move,
    },
    /// The Ask the person drafted was built off the run loop, or would not
    /// be: staged now, and the call that asked for it answered.
    Built {
        client: u64,
        call_id: u64,
        project: usize,
        pane: u32,
        built: Result<Box<crate::acts::Built>, String>,
        job: Option<jobs::Handle>,
    },
    /// RingFrame recorded the Ask a Send confirmed, or would not: it is
    /// typed now, and the call answered.
    Compiled {
        client: u64,
        call_id: u64,
        project: usize,
        send: Box<Compiling>,
        compiled: Result<Option<String>, String>,
    },
    /// What RingFrame made of the prompt a pane received after Weft's send of
    /// `ask`.
    Received {
        project: usize,
        pane: u32,
        ask: String,
        answer: Result<serde_json::Value, String>,
        /// The session to tie the pane to, when it is the Ask: a shared
        /// server's hook named no pane.
        tie: Option<String>,
    },
}

pub struct Session {
    projects: Vec<Project>,
    /// The socket this daemon listens on, which every harness it starts is
    /// told as `$WEFT_SOCKET`.
    socket: PathBuf,
    /// Weft's own session receipts, beside `config`.
    receipts: PathBuf,
    /// What signals forward to `ringframe observe`, one queue per project.
    forwarders: crate::forward::Forwarders,
    /// The file lines already forwarded as a prompt, by harness and session.
    forwarded: std::collections::HashSet<String>,
    /// The harnesses whose own stream is open.
    streams: std::collections::HashSet<String>,
    /// The sessions, by harness, whose turn an open stream has spoken of: a
    /// hook no longer moves it.
    streamed: std::collections::HashSet<(String, String)>,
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
    /// The panes clients asked to be sent screens of (`pane.attach`).
    attached: Vec<screens::Attachment>,
    /// Keeps `weft remote` running while remote access is on.
    supervisor: remote::Supervisor,
    /// A project a client dismissed, closed once its answer is sent.
    dismissed: Option<usize>,
    /// A newer Weft a window said is installed: started on once no agent runs.
    update: Option<Newer>,
    /// Active `weft-sense` model bundle, hot-reloaded in place (`ADR-0003`).
    sense: Arc<std::sync::RwLock<Option<weft_sense::SenseModel>>>,
    /// Sense's last answers on the Ask sheet, for their harness and words:
    /// what a Send of those words was shown.
    sensed: LastSensed,
    /// This daemon's own version, held while it runs so it is never removed
    /// from under it.
    _held: Option<crate::versions::Held>,
    /// What takes a while, told as it goes: made here, kept on the board.
    jobs: jobs::Jobs,
    board: jobs::Board,
}

/// A Send said yes to, while RingFrame records its Ask off the run loop.
struct Compiling {
    w: Waiting,
    into: Option<Elsewhere>,
}

/// What a call answers with. Everything gets one, so a client is never left
/// waiting on a call the daemon quietly dropped.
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

    fn no_project() -> Self {
        Answer::No("no_project", "open a project first".into())
    }

    fn failed(e: anyhow::Error) -> Self {
        Answer::No("failed", e.to_string())
    }

    fn line(self, id: u64) -> Line {
        match self {
            Answer::Ok(result) => Line::Result { id, result },
            Answer::Done | Answer::Later => Line::Result { id, result: serde_json::json!({}) },
            Answer::No(code, message) => Line::Error { id, code: code.into(), message },
        }
    }
}

/// What can be started here: each harness set up for RingFrame, fresh. A
/// session is resumed by its id, from its own Details, never
/// offered here as "the latest". A harness whose plugin is not in it is
/// offered by SET UP, not here: an agent started in it would record nothing.
fn starts(
    out_there: &dyn crate::outside::Outside,
    harnesses: &weft_core::harness::Harnesses,
    readiness: &HashMap<String, weft_core::readiness::Readiness>,
) -> serde_json::Value {
    let mut out = Vec::new();
    let ready =
        |h: &&weft_core::harness::Harness| readiness.get(&h.name).is_some_and(|r| r.is_ready());
    for h in harnesses.iter().filter(|h| out_there.on_path(&h.program)).filter(ready) {
        out.push(serde_json::json!({
            "harness": h.name,
            "label": h.name,
            "spec": h.spec(),
            "session": serde_json::Value::Null,
        }));
    }
    serde_json::Value::Array(out)
}

/// What this project routes, by act.
fn routing_json(routing: &weft_core::routing::Routing) -> serde_json::Value {
    serde_json::json!({
        "acts": routing
            .each()
            .into_iter()
            .map(|(a, h)| (a.to_string(), serde_json::json!(h)))
            .collect::<serde_json::Map<_, _>>(),
        "unknown": routing.unknown,
        "ignored": routing.ignored,
        "leftover": routing.leftover,
        "eval_stages": routing.eval_stages,
    })
}

/// Sense's last answers on the Ask sheet, each with the harness and words it
/// was for: the last few, as a reading for words since changed may finish
/// after the newest.
type LastSensed = Arc<std::sync::Mutex<Vec<((String, String), weft_sense::AskAnswer)>>>;

/// How many of Sense's last answers on the sheet are kept.
const SENSED_KEPT: usize = 8;

/// How long the Ask sheet waits for Sense before the person picks.
const SENSE_DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);

type SenseModelCell = Arc<std::sync::RwLock<Option<weft_sense::SenseModel>>>;

/// `read` on the loaded model, on a thread of its own: `None` when it gives
/// nothing or takes past [`SENSE_DEADLINE`].
fn in_time<T: Send + 'static>(
    model: &SenseModelCell,
    read: impl FnOnce(&weft_sense::SenseModel) -> Option<T> + Send + 'static,
) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    let model = Arc::clone(model);
    std::thread::spawn(move || {
        let guard = model.read().ok();
        let _ = tx.send(guard.as_ref().and_then(|m| read(m.as_ref()?)));
    });
    rx.recv_timeout(SENSE_DEADLINE).ok().flatten()
}

/// Sense on a reading of the sheet's words. Off without words or a bundle
/// that answers an Ask; failed when it errs or takes past [`SENSE_DEADLINE`].
fn sense_ask(
    model: &SenseModelCell,
    weft_dir: &Path,
    r: &crate::ringframe::Reading,
) -> crate::ringframe::Sensed {
    use crate::ringframe::Sensed;
    let answers = model.read().ok().is_some_and(|m| m.is_some());
    if r.words.trim().is_empty() || !answers {
        return Sensed::Off;
    }
    let (words, route, plan) =
        (r.words.to_string(), r.route.map(str::to_string), r.plan.map(str::to_string));
    let routes: Vec<String> = r.routes.iter().map(|c| c.to_string()).collect();
    // The counts are read, or counted again, before Sense's deadline starts.
    let rules = crate::memory::with_counts(model, weft_dir, r.rules);
    let answer = in_time(model, move |m| {
        let text = m.chosen_text(&words, route.as_deref(), plan.as_deref());
        m.ask(&text, &routes.iter().map(String::as_str).collect::<Vec<_>>(), &rules).ok()
    });
    answer.map_or(Sensed::Failed, |a| Sensed::Answered(Box::new(a)))
}

/// The plan Sense's plan head defaults to among the candidates, or none.
fn sense_plan(
    model: &SenseModelCell,
    words: &str,
    candidates: &[(String, String)],
) -> Option<String> {
    let (words, candidates) = (words.to_string(), candidates.to_vec());
    in_time(model, move |m| m.plan(&words, &candidates).ok().flatten())
}

/// Sense's answer for `key` as the newest, or none; the oldest go past
/// [`SENSED_KEPT`].
fn remember(last: &LastSensed, key: (String, String), shown: Option<weft_sense::AskAnswer>) {
    let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
    last.retain(|(k, _)| *k != key);
    last.extend(shown.map(|a| (key, a)));
    let over = last.len().saturating_sub(SENSED_KEPT);
    last.drain(..over);
}

/// The answer Sense gave these words on the sheet, if it is one of the last.
fn sensed_for(last: &LastSensed, (harness, words): (&str, &str)) -> Option<weft_sense::AskAnswer> {
    let last = last.lock().unwrap_or_else(|e| e.into_inner());
    let found = last.iter().rev().find(|((h, w), _)| h == harness && w == words);
    found.map(|(_, answer)| answer.clone())
}

/// The Ask the person drafted, with what they left unchosen at its default:
/// Sense's, as the sheet showed it, or else the direct route, the task that
/// route is for and every practice rule offered; and the plan their words
/// are most about. A draft that was sent says its plan, or that there is
/// none.
fn ask_draft(
    root: &Path,
    over: Option<&str>,
    (harness, words, scope): (String, String, Option<String>),
    (draft, sensed): (Option<&weft_core::ask::Draft>, Option<weft_sense::AskAnswer>),
    link: Option<(String, String)>,
    pick_plan: crate::ringframe::PlanPicking,
) -> Result<crate::ringframe::AskDraft, String> {
    let chosen = draft.cloned().unwrap_or_default();
    // A draft says its plan, or that there is none.
    let plan = draft.map(|_| chosen.plan.as_deref());
    let picked = (chosen.route.as_deref(), chosen.task.as_deref(), plan);
    // The answer the sheet showed, for each of its reads.
    let sense = |_: &crate::ringframe::Reading| match &sensed {
        Some(answer) => crate::ringframe::Sensed::Answered(Box::new(answer.clone())),
        None => crate::ringframe::Sensed::Off,
    };
    let asked = (harness.as_str(), words.as_str());
    let scope = scope.as_deref();
    let sheet = crate::ringframe::sheet_scoped(root, over, asked, picked, &sense, pick_plan, scope)
        .map_err(|crate::ringframe::Error::Refused { message, .. }| message)?;
    let text = |key: &str| sheet[key].as_str().unwrap_or_default().to_string();
    let plan = match draft {
        Some(_) => chosen.plan,
        None => sheet["plan"]["path"].as_str().map(str::to_string),
    };
    let ids = |key: &str| -> Option<Vec<String>> {
        let list = sheet[key].as_array()?.iter();
        Some(list.filter_map(|r| r.as_str().or(r["id"].as_str()).map(str::to_string)).collect())
    };
    // What the sheet showed chosen: Sense's proposals, none without them.
    let offered = ids("proposed").unwrap_or_default();
    let rules = chosen.rules.unwrap_or_else(|| offered.clone());
    let (route, task) = (text("route"), text("task"));
    if route.is_empty() {
        return Err(format!("Pick a route: {harness} offers none."));
    }
    let effects = ids("effects").unwrap_or_default();
    // The route Sense picked, never the direct one the sheet fell back to.
    let sense = sensed.map(|answer| crate::ringframe::SenseShown {
        route: answer.route.pick.as_ref().map(|pick| format!("native_{pick}")),
        task: sheet["task"].as_str().map(str::to_string),
        rules: offered.clone(),
        answer,
    });
    Ok(crate::ringframe::AskDraft {
        words,
        harness,
        route,
        task,
        effects,
        plan,
        rules,
        link,
        sense,
        session: None,
    })
}

/// The running agent a send types into, by pane: another one the person
/// picked, else the one it was staged for; none for a new agent, or for a
/// dialog that types nothing.
fn typed_into(into: Option<&Elsewhere>, w: &Waiting) -> Option<u32> {
    match into.map(|e| &e.to) {
        Some(Into::Start(_)) => None,
        Some(Into::Pane(pane)) => Some(*pane),
        None => (!w.payload.is_empty()).then_some(w.pane),
    }
}

/// RingFrame set up here, as `ringframe init` would, the folder prepared
/// first when it has no Git and `prepare` says so, or what it still needs;
/// and why an Ask could not finish here. Both reach RingFrame: never on the
/// run loop.
fn set_up_and_gap(
    root: &Path,
    prepare: Option<(&jobs::Jobs, usize)>,
) -> (Option<weft_core::workspace::Needs>, Option<String>) {
    (prepare::set_up(root, prepare), workspace_gap(root))
}

/// Whether an Ask could finish here at all, asked of RingFrame.
fn workspace_gap(root: &Path) -> Option<String> {
    match crate::ringframe::ask_preflight(root) {
        Ok(()) => None,
        Err(crate::ringframe::Error::Refused { message, .. }) => {
            Some(weft_core::offers::first_line(&message).to_string())
        }
    }
}

/// RingFrame's steps of a Seal or a receipt check, on its job: checking,
/// the worktree's files read, writing.
fn seal_told(job: &jobs::Handle, p: ringframe::api::SealProgress) {
    use ringframe::api::SealStep;
    match p.step {
        SealStep::Checking => job.now(0),
        SealStep::Files => {
            job.now(1);
            job.count(p.done as u64, Some(p.total as u64));
        }
        SealStep::Writing => job.now(2),
    }
}

/// An update of a row of the Updates view, as a job of the machine's.
fn update_job(
    jobs: &jobs::Jobs,
    asked: Option<(u64, u64)>,
    row: &str,
    steps: &[weft_proto::JobStep],
) -> jobs::Handle {
    let on = weft_proto::JobOn { harness: Some(row.to_string()), ..Default::default() };
    let job = jobs.begin("update", on, None, asked, steps.to_vec());
    job.now(0);
    job
}

/// Sense updated in place: from the bundle at `path` when one is named,
/// else its newest release, downloaded with each file's bytes told; said
/// as a job. Why it failed, when it did.
fn update_sense(
    weft_dir: &Path,
    out: &dyn crate::outside::Outside,
    slot: &SenseModelCell,
    path: &str,
    (jobs, asked): (&jobs::Jobs, Option<(u64, u64)>),
) -> Option<String> {
    use crate::versions::SenseStep;
    let job = update_job(
        jobs,
        asked,
        "sense",
        &[
            jobs::step("step.finding_release", &[], None),
            jobs::step("step.downloading", &[], Some("bytes")),
            jobs::step("step.installing", &[], None),
        ],
    );
    let updated = if !path.is_empty() {
        job.skip(0);
        job.skip(1);
        job.now(2);
        crate::versions::hot_reload_sense(weft_dir, Path::new(path), slot).map(|_| ())
    } else {
        match out.sense_release(true) {
            None => Err(anyhow::anyhow!("could not reach Sense's releases")),
            Some(latest) if !crate::versions::sense_wanted(weft_dir, Some(&latest)) => Ok(()),
            Some(latest) => {
                let told = |s: SenseStep| match s {
                    SenseStep::Downloading { done, total } => {
                        job.now(1);
                        job.count(done, total);
                    }
                    SenseStep::Installing => job.now(2),
                };
                crate::versions::hot_reload_from_hub(weft_dir, out, slot, &latest, &told)
                    .map(|_| ())
            }
        }
    };
    let note = updated.err().map(|e| format!("Sense update failed: {e}"));
    job.end(note.clone().map_or(Ok(()), Err));
    note
}

/// What a client is told when RingFrame would not open an Eval.
fn eval_refused(e: crate::ringframe::Error) -> Answer {
    ringframe_error(e)
}

/// What a client is told when RingFrame would not answer.
fn ringframe_error(e: crate::ringframe::Error) -> Answer {
    let crate::ringframe::Error::Refused { message, .. } = e;
    Answer::No("refused", message)
}

/// Readiness as a client reads it: one word per harness.
fn readiness_json(states: &HashMap<String, weft_core::readiness::Readiness>) -> serde_json::Value {
    use weft_core::readiness::{Gap, Readiness};
    serde_json::Value::Object(
        states
            .iter()
            .map(|(k, v)| {
                let word = match v {
                    Readiness::Ready => "ready",
                    Readiness::Missing(Gap::Marketplace) => "no_marketplace",
                    Readiness::Missing(Gap::Plugin) => "no_plugin",
                    Readiness::Unknown => "unknown",
                };
                (k.clone(), serde_json::json!(word))
            })
            .collect(),
    )
}

/// Write a file whole or not at all, so a reader never sees half of one.
/// A folder only this user can reach: made 0700, and refused when another
/// user owns it.
fn private_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    // SAFETY: geteuid has no preconditions and cannot fail.
    if std::fs::metadata(dir)?.uid() != unsafe { libc::geteuid() } {
        anyhow::bail!("{} belongs to another user", dir.display());
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

fn write_whole(path: &Path, text: String) {
    let part = path.with_extension("json.part");
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::write(&part, text).is_ok() {
        let _ = std::fs::rename(&part, path);
    }
}

/// Set for a daemon an update started, which ended nothing.
const UPDATED: &str = "WEFT_UPDATED";

impl Session {
    /// Serve until told to shut down. The socket is removed on the way out.
    /// Serve on `socket`, reading Weft's configuration from `config`. `weft
    /// --serve` passes `~/.fab7/weft/config.toml`; a test passes a path of its
    /// own, so nothing it does depends on the person's file.
    pub fn serve(socket: &Path, config: &Path) -> Result<()> {
        Self::serve_with(socket, config, None)
    }

    /// Serve, preparing the home (`prepare`) once the socket is this
    /// daemon's and before anything is read from it. Whoever started the
    /// daemon sees it listening at once, however long preparing takes (a
    /// fab7 release from the network); a client's first call waits for it.
    pub fn serve_preparing(socket: &Path, config: &Path, prepare: impl FnOnce()) -> Result<()> {
        Self::serve_on(socket, config, None, crate::outside::machine(), false, prepare)
    }

    /// Serve with these harnesses rather than the harness files beside
    /// `config`. For tests; `weft --serve` reads the files.
    pub fn serve_with(
        socket: &Path,
        config: &Path,
        harnesses: Option<weft_core::harness::Harnesses>,
    ) -> Result<()> {
        let assume_ready = harnesses.is_some();
        Self::serve_on(socket, config, harnesses, crate::outside::machine(), assume_ready, || {})
    }

    /// Serve in this world rather than the machine's: a UI test says which
    /// programs exist and what they answer, and nothing else is reached.
    pub fn serve_in(
        socket: &Path,
        config: &Path,
        harnesses: Option<weft_core::harness::Harnesses>,
        outside: crate::outside::Shared,
    ) -> Result<()> {
        Self::serve_on(socket, config, harnesses, outside, false, || {})
    }

    fn serve_on(
        socket: &Path,
        config: &Path,
        harnesses: Option<weft_core::harness::Harnesses>,
        outside: crate::outside::Shared,
        assume_ready: bool,
        prepare: impl FnOnce(),
    ) -> Result<()> {
        // Only this user may reach the daemon: its folder is 0700 and theirs,
        // and the socket 0600.
        if let Some(dir) = socket.parent() {
            private_dir(dir)?;
        }
        // Started again by an update, which ended nothing. Read
        // before any thread of this daemon runs, and not passed on.
        let updated = std::env::var_os(UPDATED).is_some();
        if updated {
            // SAFETY: the daemon's first act in a process that `exec` just
            // started; no other thread reads the environment yet.
            unsafe { std::env::remove_var(UPDATED) };
        }
        // A live daemon is left alone: this one ends cleanly, so a service
        // started beside it is not restarted over it.
        if weft_proto::is_live(socket) {
            // Still the line a starting client waits for: one is listening.
            println!("weft: already listening on {}", socket.display());
            return Ok(());
        }
        // A socket left by a server that died is not a live server.
        let _ = std::fs::remove_file(socket);
        let listener = UnixListener::bind(socket)?;
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))?;
        }
        // Whoever started this daemon waits for this line rather than
        // polling the socket.
        {
            use std::io::Write as _;
            let mut out = std::io::stdout();
            let _ = writeln!(out, "weft: listening on {}", socket.display());
            let _ = out.flush();
        }
        // The socket is this daemon's: no other starts beside it. Its home is
        // made ready before any thread runs and anything is read from it.
        prepare();
        // What the agents of a daemon that crashed left running.
        crate::agent::end_all(&Session::agents_kept(config));

        let (tx, rx) = channel();
        // The record changes on disk without telling anyone, so it is polled.
        // A stat every quarter second is cheap and the board is never stale
        // for longer than that.
        let tick_tx = tx.clone();
        std::thread::spawn(move || {
            while tick_tx.send(Wake::Tick).is_ok() {
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
        });
        let frames_tx = tx.clone();
        std::thread::spawn(move || {
            while frames_tx.send(Wake::Frames).is_ok() {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        });
        // What the latest release is, asked when the daemon starts and then
        // twice a day, never at every look: the kept answer is what each view
        // reads. A test's daemon, handed its harnesses, reaches no network.
        if harnesses.is_none() {
            let (check_tx, out) = (tx.clone(), outside.clone());
            std::thread::spawn(move || {
                loop {
                    let _ = out.release(true);
                    if check_tx.send(Wake::Checked).is_err() {
                        return;
                    }
                    std::thread::sleep(crate::onboarding::CHECK_EVERY);
                }
            });
        }
        // Weft's receipts are pruned when it starts and once a day after.
        let receipts = crate::receipts::base_of(config);
        let (pruned, prune_tx) = (receipts.clone(), tx.clone());
        std::thread::spawn(move || {
            loop {
                let removed = crate::receipts::prune(&pruned, crate::turns::now_millis());
                if !removed.is_empty() && prune_tx.send(Wake::Pruned(removed)).is_err() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_secs(24 * 60 * 60));
            }
        });
        let accept_tx = tx.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if accept_tx.send(Wake::Client(stream)).is_err() {
                    return;
                }
            }
        });

        let weft_dir = config.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
        // Sense loads in the background, as loading its graph takes a second;
        // then the latest Sense release is downloaded when the bundle found is
        // missing or older. Until then the one found reads, or none.
        let sense = Arc::new(std::sync::RwLock::new(None));
        let machine = harnesses.is_none();
        let fetch = machine && fetches_sense(config, &crate::routing::file());
        let (sense_dir, slot, out) = (weft_dir.clone(), sense.clone(), outside.clone());
        let session_jobs = jobs::Jobs::new(tx.clone());
        let startup_jobs = session_jobs.clone();
        std::thread::spawn(move || {
            {
                // A Sense installed meanwhile stays, and none is loaded for nothing.
                let _loading = crate::versions::loading();
                if slot.read().is_ok_and(|guard| guard.is_none())
                    && let Some(model) = crate::versions::load_sense(&sense_dir)
                    && let Ok(mut guard) = slot.write()
                {
                    *guard = Some(model);
                }
            }
            let latest = fetch.then(|| out.sense_release(true)).flatten();
            if let Some(latest) =
                latest.filter(|l| crate::versions::sense_wanted(&sense_dir, Some(l)))
            {
                let job = update_job(
                    &startup_jobs,
                    None,
                    "sense",
                    &[
                        jobs::step("step.downloading", &[], Some("bytes")),
                        jobs::step("step.installing", &[], None),
                    ],
                );
                let told = |s: crate::versions::SenseStep| match s {
                    crate::versions::SenseStep::Downloading { done, total } => {
                        job.now(0);
                        job.count(done, total);
                    }
                    crate::versions::SenseStep::Installing => job.now(1),
                };
                let installed =
                    crate::versions::hot_reload_from_hub(&sense_dir, &*out, &slot, &latest, &told);
                job.end(installed.as_ref().map(|_| ()).map_err(|e| e.to_string()));
                match installed {
                    Ok(current) => eprintln!("weft: Sense {} installed", current.version),
                    Err(e) => eprintln!("weft: Sense not installed: {e}"),
                }
            }
            // This machine's GPU is tried once per version, by this program.
            if machine && let Ok(program) = std::env::current_exe() {
                crate::versions::sense_on_gpu(&sense_dir, &slot, &program);
            }
        });
        let mut session = Session {
            projects: Vec::new(),
            socket: socket.to_path_buf(),
            receipts,
            forwarders: crate::forward::Forwarders::default(),
            forwarded: Default::default(),
            streams: Default::default(),
            streamed: Default::default(),
            clients: Clients::default(),
            tx,
            next_pending: 1,
            reopening: false,
            config: config.to_path_buf(),
            harnesses,
            outside,
            assume_ready,
            changing: Arc::default(),
            attached: Vec::new(),
            supervisor: Default::default(),
            dismissed: None,
            update: None,
            sense,
            sensed: LastSensed::default(),
            _held: crate::versions::hold_own(),
            jobs: session_jobs,
            board: jobs::Board::default(),
        };
        // Older versions nothing runs any more are removed: never this one,
        // nor the one `weft` points at. A daemon not run from a version
        // (a test's, a build's) removes nothing.
        let versions = config.with_file_name("versions");
        if let Some(own) =
            std::env::current_exe().ok().and_then(|e| crate::versions::own(&versions, &e))
        {
            let newest = crate::versions::newest(&versions);
            let keep: Vec<PathBuf> = [Some(own), newest].into_iter().flatten().collect();
            crate::versions::prune(&versions, &keep);
        }
        // The projects an earlier daemon had open when it ended without a
        // stop, reopened with their agents ended; after a stop
        // the list is empty. After an update nothing ended: they are open.
        session.reopen(!updated);
        session.remote_from_config();
        // What an earlier Weft kept of what the person sent, for prompt
        // suggestions and for learning, which are gone: nothing reads it.
        for kept in ["suggest", "labels"] {
            let _ = std::fs::remove_dir_all(config.with_file_name(kept));
        }
        let outcome = session.run(rx);
        let _ = std::fs::remove_file(socket);
        outcome
    }

    fn run(&mut self, rx: Receiver<Wake>) -> Result<()> {
        while let Some(event) = self.next_wake(&rx) {
            match event {
                Wake::Client(stream) => self.accept(stream),
                Wake::Left(client) => self.left(client),
                Wake::Request { client, call_id, call } => {
                    // Every call is answered, so a client never waits on one
                    // the daemon quietly dropped.
                    let answer = self.request(client, call_id, call);
                    let done = matches!(answer, Ok(Answer::Done));
                    if !matches!(answer, Ok(Answer::Later)) {
                        self.clients
                            .send_to(client, &answer.unwrap_or_else(Answer::failed).line(call_id));
                    }
                    if done {
                        return Ok(());
                    }
                    if let Some(at) = self.dismissed.take() {
                        self.close_if_idle(at);
                    }
                }
                Wake::Output { project, pane, seq: chunk, bytes } => {
                    if let Some(slot) = self.projects.get_mut(project).and_then(|p| p.slot(pane)) {
                        slot.record();
                    }
                    self.printed(project, pane);
                    self.clients.broadcast_output(project, pane, chunk, bytes);
                }
                Wake::Frames => {
                    self.frames();
                    self.sense_what_settled();
                    for send in self.board.due(std::time::Instant::now()) {
                        self.clients.send_job(send);
                    }
                }
                Wake::Progress { id, change } => {
                    if let Some(send) = self.board.apply(&id, change, std::time::Instant::now()) {
                        self.clients.send_job(send);
                    }
                }
                Wake::Built { client, call_id, project, pane, built, job } => {
                    let (answer, ended) = match built {
                        Ok(built) if !self.projects[project].closed => {
                            let staged = self.stage(project, pane, *built);
                            // An Eval a team's setting started: Weft says yes.
                            if (client, call_id) == weave::ON_ITS_OWN
                                && let Answer::Ok(v) = &staged
                                && let Some(id) = v["pending"].as_str()
                            {
                                self.yes_on_its_own(project, id);
                            }
                            (staged, Ok(()))
                        }
                        Ok(_) => (Answer::no_project(), Err("the project closed".into())),
                        Err(why) => (Answer::No("refused", why.clone()), Err(why)),
                    };
                    if let Some(job) = &job {
                        self.end_job(job, ended);
                    }
                    self.clients.send_to(client, &answer.line(call_id));
                }
                Wake::Watched { project, weave, trigger, output } => {
                    if !self.projects[project].closed {
                        self.watch_ran(project, &weave, trigger, output);
                    }
                }
                Wake::Stepped(stepped) => {
                    let (client, call_id) = (stepped.client, stepped.call_id);
                    let answer = self.stepped(*stepped);
                    self.clients.send_to(client, &answer.line(call_id));
                }
                Wake::Compiled { client, call_id, project, send, compiled } => {
                    let answer = self.compiled((client, call_id), project, *send, compiled);
                    self.clients.send_to(client, &answer.line(call_id));
                }
                Wake::Exited { project, pane } => {
                    self.clients.broadcast(project, &Out::Exited { pane });
                    self.judge_exited(project, pane);
                    self.weave_pane_exited(project, pane);
                }
                Wake::Judged { project, eval_id, did, seen } => {
                    if !self.projects[project].closed {
                        self.judged(project, &eval_id, did, seen);
                    }
                }
                Wake::Agent { project, pane, run, did } => {
                    self.agent_did(project, pane, run, did);
                }
                Wake::Tick => {
                    self.follow_the_record();
                    self.trusted_now();
                    self.overdue();
                    self.update_when_idle();
                }
                Wake::Sensed { root, pane, text, reading } => {
                    self.sensed(&root, pane, text, reading)
                }
                Wake::Checked => {
                    let open: Vec<usize> =
                        (0..self.projects.len()).filter(|&at| !self.projects[at].closed).collect();
                    for at in open {
                        self.setup(Viewer::Project(at), ("look", "", ""), None);
                    }
                }
                Wake::Readiness { project, harness, state } => {
                    // Harnesses handed over through `serve_with` are taken as
                    // set up for RingFrame: what the real machine answers does
                    // not overwrite them. A world of its own answers for itself.
                    let fixture = self.assume_ready
                        && self.harnesses.as_ref().is_some_and(|h| h.find(&harness).is_some());
                    let projects = match project {
                        Some(at) => at..at + 1,
                        None => 0..self.projects.len(),
                    };
                    for at in projects {
                        if let Some(p) = self.projects.get_mut(at).filter(|_| !fixture) {
                            p.readiness.insert(harness.clone(), state);
                        }
                        self.tell_readiness(at);
                    }
                }
                // What the machine's apps have is told to every project.
                Wake::Setup { to: Viewer::Project(_), view } => {
                    for at in 0..self.projects.len() {
                        self.clients.broadcast(at, &Out::Setup { view: view.clone() })
                    }
                }
                Wake::Setup { to: Viewer::Client(id), view } => {
                    self.clients.send_to(id, &Line::Event(Out::Setup { view }))
                }
                Wake::HarnessFiles => {
                    let (harnesses, unread) = self.harness_files_read();
                    for p in &mut self.projects {
                        (p.harnesses, p.unread) = (harnesses.clone(), unread.clone());
                    }
                }
                Wake::Program { harness, program } => {
                    for p in &mut self.projects {
                        p.harnesses = std::mem::take(&mut p.harnesses)
                            .with_programs(|n| (n == harness).then(|| program.clone()));
                    }
                }
                Wake::Workspace { project, setup, gap } => self.set_up(project, setup, gap),
                Wake::SkipChecked { project, check, checked, call } => {
                    self.skip_checked(project, check, *checked, call)
                }
                Wake::Answer { client, call_id, answer } => {
                    self.clients.send_to(client, &answer.line(call_id))
                }
                Wake::ConfigChecked { client, call_id, project, scope, key, value } => {
                    let answer = self.change_config(project, &scope, &key, value.as_ref());
                    self.clients.send_to(client, &answer.line(call_id));
                }
                Wake::Opened { client, call_id, project, raw, setup, gap } => {
                    self.set_up(project, setup, gap);
                    let answer = if self.clients.watching.get(&client) == Some(&project) {
                        // Ended sessions are archived as a project opens, and
                        // what moved is told to the windows already open, so
                        // the answer holds what they were told.
                        self.projects[project].ledger.refresh();
                        self.archive_when_due(project);
                        self.tell_agents(project);
                        self.clients.opening.remove(&client);
                        self.opened(project, raw)
                    } else {
                        Answer::No("superseded", "another project was opened instead".into())
                    };
                    self.clients.send_to(client, &answer.line(call_id));
                }
                Wake::EvalOpened { client, call_id, project, debate, opened, work, job } => {
                    self.projects[project].opening.remove(&work);
                    if self.projects[project].closed {
                        job.end(Err("the project closed".into()));
                        continue;
                    }
                    let answer = match opened {
                        Ok(eval_id) => {
                            job.to("step.starting_readers");
                            self.seat_judges(project, client, &eval_id, &debate.stage, Some(job));
                            Answer::nothing()
                        }
                        Err(e) => {
                            let crate::ringframe::Error::Refused { message, .. } = &e;
                            self.end_job(&job, Err(message.clone()));
                            eval_refused(e)
                        }
                    };
                    self.clients.send_to(client, &answer.line(call_id));
                }
                Wake::Signal(sent) => self.signal(*sent),
                Wake::Heard { harness, heard } => self.heard(harness, heard),
                Wake::Unheard { harness } => {
                    self.streams.remove(&harness);
                    self.streamed.retain(|(h, _)| *h != harness);
                    for p in &mut self.projects {
                        p.index.stale = true;
                    }
                }
                Wake::FirstPrompts { project, reader, titles } => {
                    self.first_prompts_read(project, reader, titles)
                }
                Wake::Pruned(removed) => {
                    for p in &mut self.projects {
                        p.turns.forget(&removed);
                    }
                }
                Wake::Typed { project, pane, typed, sends, job } => {
                    self.typed(project, pane, typed, sends, job)
                }
                Wake::Received { project, pane, ask, answer, tie } => {
                    self.received(project, pane, &ask, answer, tie)
                }
            }
        }
        Ok(())
    }

    /// End a job from the run loop, told before the answer that follows it.
    fn end_job(&mut self, job: &jobs::Handle, result: Result<(), String>) {
        let now = std::time::Instant::now();
        if let Some(send) = self.board.apply(&job.id, jobs::Move::End(result), now) {
            self.clients.send_job(send);
        }
    }

    fn accept(&mut self, stream: UnixStream) {
        // Refused on some systems once the other end has closed, as a
        // signal's connection does once it has written: it is read all the same.
        let _ = stream.set_write_timeout(Some(CLIENT_WRITE));
        let Ok(reading) = stream.try_clone() else { return };
        let id = self.clients.add(stream);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let mut lines = Lines::new(reading);
            while let Ok(Some(line)) = lines.next() {
                if let Line::Event(Out::Signal(sent)) = line {
                    let _ = tx.send(Wake::Signal(sent));
                    continue;
                }
                let Line::Call { id: call_id, call } = line else { continue };
                let leaving = call == Call::Detach;
                if tx.send(Wake::Request { client: id, call_id, call }).is_err() || leaving {
                    break;
                }
            }
            let _ = tx.send(Wake::Left(id));
        });
    }

    /// One of RingFrame's three acts. The daemon works out what to type and
    /// where it goes; a client only names the act.
    fn act(&mut self, (client, call_id): (u64, u64), at: usize, act: &str, on: On) -> Answer {
        let act = match act {
            "eval" => "check",
            "seal" => "decide",
            "proceed" => "send",
            other => other,
        };
        let On { unit: unit_id, pane, text, eval, start, draft } = on;
        if act == "stop" {
            return self.stage_stop(at, eval);
        }
        if act == "undo" {
            return self.offer((client, call_id), at, unit_id, text);
        }
        let root = self.projects[at].root.clone();
        let units = self.projects[at].ledger.units();
        // Eval and Seal act on one unit of work, named by any of its Asks,
        // or Seal by its Eval: the Ask that routes it is its newest open one.
        let record = self.projects[at].ledger.record();
        let work = weft_core::work::work(&units, &record);
        let mine = match (act, eval) {
            ("decide", Some(id)) => work.of_eval(id),
            _ => unit_id.and_then(|id| work.of_ask(id)),
        };
        let root_of = |u: &weft_core::work::UnitOfWork| {
            units.iter().find(|a| a.ask_id == u.root).cloned().unwrap_or_default()
        };
        let no =
            |why: weft_core::tree::Why| Answer::No(why.key.trim_start_matches("why."), why.say());
        let mut eval = eval.map(str::to_string);
        let unit_id = match act {
            "check" | "decide" => {
                let Some(u) = mine else {
                    if let Some(why) =
                        eval.as_deref().and_then(|e| weft_core::work::sealed_already(&record, e))
                    {
                        return no(why);
                    }
                    return Answer::No("no_unit", "Eval and Seal name the work they act on".into());
                };
                let ready = |_: Option<&str>| None;
                let why = if act == "check" {
                    weft_core::work::eval_why(u, &root_of(u), &ready)
                } else {
                    eval.as_deref()
                        .and_then(|e| weft_core::work::sealed_already(&record, e))
                        .or_else(|| weft_core::work::seal_why(&work, u, &root_of(u), &ready))
                };
                if let Some(why) = why {
                    return no(why);
                }
                if act == "decide" {
                    eval = work.to_seal(u).map(|e| e.id.clone());
                }
                u.route.as_deref()
            }
            _ => unit_id,
        };
        // A follow-up carries the unit's newest Eval, else its newest composed
        // Ask, so RingFrame links it into that unit; on rejected work, it
        // remediates that Eval.
        let follows = mine.map(|u| {
            let (rel, to) = weft_core::after_seal::follow_up_link(u);
            (rel.to_string(), to.to_string())
        });
        let unit = unit_id.and_then(|id| units.iter().find(|u| u.ask_id == id).cloned());
        let built = match act {
            "ask" | "follow_up" => {
                // A new agent, when the person picked one: started now, on
                // their Enter, and asked once it is ready.
                let pane = match start {
                    Some(harness) => match self.start_for(client, at, harness) {
                        Some(pane) => Some(pane),
                        None => {
                            return Answer::No(
                                "no_pane",
                                format!("Weft could not start {harness}"),
                            );
                        }
                    },
                    None => pane,
                };
                let Some(pane) = pane else {
                    return Answer::No("no_pane", "an Ask needs a pane to go into".into());
                };
                let Some(harness) = self.projects[at].slot(pane).map(|s| s.map.harness.clone())
                else {
                    return Answer::No("no_pane", format!("there is no pane {pane} here"));
                };
                // Sent only where what arrives can be proven.
                if let Some(why) = self.cannot_prove(at, pane) {
                    return Answer::No("no_receipt", why);
                }
                // A follow-up is an Ask about this work: RingFrame links it to
                // the work's newest Eval, else its newest composed Ask.
                let link = if act == "follow_up" {
                    let Some(unit) = &unit else {
                        return Answer::No("no_unit", "that Ask is not on the board".into());
                    };
                    let of_unit =
                        || ("follows".into(), weft_core::board::follow_up_of(unit).into());
                    Some(follows.unwrap_or_else(of_unit))
                } else {
                    None
                };
                let project = &self.projects[at];
                let over = project.ringframe.clone();
                let title = project.harnesses.find(&harness).map_or(&harness, |h| &h.title).clone();
                let words = text.unwrap_or_default().to_string();
                let sensed = sensed_for(&self.sensed, (&harness, &words));
                let draft = draft.cloned();
                let model = Arc::clone(&self.sense);
                let on = weft_proto::JobOn {
                    work: mine.map(|u| u.root.clone()),
                    pane: Some(pane),
                    harness: Some(harness.clone()),
                    ..Default::default()
                };
                let steps = ["step.reading_words", "step.choosing_plan", "step.writing_prompt"];
                let steps = steps.iter().map(|k| jobs::step(k, &[], None)).collect();
                let job = self.jobs.begin("ask", on, Some(at), Some((client, call_id)), steps);
                job.now(0);
                let asked = (harness, words, self.plan_scope(at, pane));
                let tx = self.tx.clone();
                // Sense and RingFrame read the words off the run loop: the
                // Ask sheet's Send answers once its dialog is staged.
                std::thread::spawn(move || {
                    let pick_plan = |w: &str, c: &[(String, String)]| {
                        job.now(1);
                        sense_plan(&model, w, c)
                    };
                    let drafted = (draft.as_ref(), sensed);
                    let built = ask_draft(&root, over.as_deref(), asked, drafted, link, &pick_plan)
                        .and_then(|draft| {
                            job.now(2);
                            crate::acts::ask(&root, draft, over.as_deref(), &title).map(Box::new)
                        });
                    let (project, job) = (at, Some(job));
                    let _ = tx.send(Wake::Built { client, call_id, project, pane, built, job });
                });
                return Answer::Later;
            }
            "send" => {
                let Some(unit) = unit else {
                    return Answer::No("no_unit", "that Ask is not on the board".into());
                };
                // The pane that owns the Ask: the one running its session.
                let map: Vec<_> = self.projects[at]
                    .panes
                    .iter_mut()
                    .map(|s| {
                        s.map.running = s.pane.running();
                        s.map.clone()
                    })
                    .collect();
                let Some(pane) = crate::turns::owning_pane(&map, &unit) else {
                    return Answer::No("no_pane", format!("no {} pane is open here", unit.harness));
                };
                // A send is proven by what the harness reports it received, so
                // Weft sends only to one whose file says where that is.
                if let Some(why) = self.cannot_prove(at, pane) {
                    return Answer::No("no_receipt", why);
                }
                match crate::acts::send(&root, &unit, &unit.harness) {
                    Ok(built) => (built, pane),
                    Err(why) => return Answer::No("refused", why),
                }
            }
            "check" | "decide" => {
                let Some(unit) = unit else {
                    return Answer::No("no_unit", "that Ask is not on the board".into());
                };
                // Where it goes is the project's to say. An Eval also says
                // which of its stages runs next, and on what.
                let project = &self.projects[at];
                if act == "decide" {
                    // The Seal's dialog is the client's: its Seal sends the
                    // disposition and reason picked there, accepted unless
                    // another was. RingFrame records it; nothing is typed.
                    let disposition = match text {
                        None => "accepted",
                        Some(d @ ("accepted" | "rejected" | "deferred" | "abandoned")) => d,
                        Some(other) => {
                            return Answer::No(
                                "no_disposition",
                                format!(
                                    "a Seal is accepted, rejected, deferred or abandoned, not {other}"
                                ),
                            );
                        }
                    };
                    let reason = draft.and_then(|d| d.reason.clone());
                    let answers = draft.and_then(|d| d.answers.clone());
                    let (tx, disposition) = (self.tx.clone(), disposition.to_string());
                    // What the project records of it in Git, when it says.
                    let export =
                        crate::routing::read_at(&self.config, &project.harnesses).export(&root);
                    let judged_by = eval.as_deref().and_then(|e| {
                        record.evals.iter().find(|v| v.id == e).and_then(|v| v.judged_by.clone())
                    });
                    let on = weft_proto::JobOn {
                        work: mine.map(|u| u.root.clone()),
                        eval: eval.clone(),
                        ..Default::default()
                    };
                    let steps = vec![
                        jobs::step("step.checking_work", &[], None),
                        jobs::step("step.reading_files_now", &[], Some("files")),
                        jobs::step("step.writing_decision", &[], None),
                        jobs::step("step.noting_git", &[], None),
                    ];
                    let job = self.jobs.begin("seal", on, Some(at), Some((client, call_id)), steps);
                    if !export.git_note {
                        job.skip(3);
                    }
                    job.now(0);
                    std::thread::spawn(move || {
                        let sealed = crate::ringframe::seal(
                            &root,
                            &disposition,
                            (eval.as_deref(), reason.as_deref(), answers.as_deref()),
                            &|p| seal_told(&job, p),
                        );
                        let answer = match sealed {
                            Ok(receipt) => {
                                let by = judged_by.as_deref();
                                if export.git_note {
                                    job.now(3);
                                }
                                if let Err(e) = crate::export::seal(&root, &receipt, export, by) {
                                    eprintln!(
                                        "weft: the Seal's record was not written to Git: {e}"
                                    );
                                }
                                job.end(Ok(()));
                                Answer::Ok(serde_json::json!({"receipt": receipt}))
                            }
                            Err(e) => {
                                let crate::ringframe::Error::Refused { message, .. } = &e;
                                job.end(Err(message.clone()));
                                ringframe_error(e)
                            }
                        };
                        let _ = tx.send(Wake::Answer { client, call_id, answer });
                    });
                    return Answer::Later;
                }
                // The harness the person picked in the Eval dialog, when one.
                if let Some(h) = start.filter(|h| project.harnesses.find(h).is_none()) {
                    return Answer::No("no_harness", format!("{h} is not set up here"));
                }
                let debate = weft_core::eval_stages::picked(
                    weft_core::eval_stages::resolve(
                        project.routing.eval_stages.as_ref(),
                        project.routing.get("eval"),
                        &unit.harness,
                    ),
                    start,
                );
                // The unit's own open Eval is debated again; one opened over
                // other work too is left, and RingFrame opens the unit's.
                let open = unit
                    .gathered
                    .as_ref()
                    .filter(|g| mine.is_some_and(|u| work.goes_on_with(u, &g.eval_id)))
                    .map(|g| g.eval_id.clone());
                let (title, asks) =
                    mine.map_or((unit.title.clone(), 1), |u| (root_of(u).title, u.asks.len()));
                // Pressed again: an earlier Eval of it that could not open
                // is said no more.
                if let Some(u) = mine {
                    self.board.forget_failed_open(at, &u.root);
                }
                let debate = crate::acts::Debate { unit, stage: debate, open };
                return self.stage_eval((client, call_id), at, debate, (&title, asks));
            }
            other => return Answer::No("unknown_act", format!("there is no act {other}")),
        };
        let (built, pane) = built;
        self.stage(at, pane, built)
    }

    /// A run's Eval with no one's yes, as a team's `auto_eval` says: staged as
    /// the person's would be, then said yes to by Weft. False when it cannot
    /// start; the person is then asked as before.
    pub(super) fn eval_on_its_own(&mut self, at: usize, unit: &str) -> bool {
        let on =
            On { unit: Some(unit), pane: None, text: None, eval: None, start: None, draft: None };
        !matches!(self.act(weave::ON_ITS_OWN, at, "eval", on), Answer::No(..))
    }

    /// Weft's yes to an Eval it staged on its own.
    fn yes_on_its_own(&mut self, at: usize, pending: &str) {
        let Some(i) = self.projects[at].waiting.iter().position(|w| w.id == pending) else {
            return;
        };
        let mut w = self.projects[at].waiting.remove(i);
        self.clients.broadcast(at, &Out::Resolved { id: pending.to_string(), yes: true });
        if let Some(debate) = w.eval.take() {
            let _ = self.evaluate(weave::ON_ITS_OWN, at, debate);
        }
    }

    /// Put an Eval's one dialog in front of everyone watching. It types into
    /// no pane: its judges are sessions of their own.
    fn stage_eval(
        &mut self,
        (client, call_id): (u64, u64),
        at: usize,
        debate: crate::acts::Debate,
        (title, asks): (&str, usize),
    ) -> Answer {
        // Every role's harness needs its harness file, or its judges cannot start.
        let mut titles = Vec::new();
        for into in debate.stage.harnesses() {
            let Some(h) = self.projects[at].harnesses.find(into) else {
                return Answer::No(
                    "no_harness",
                    format!("Weft has no harness file for {into}, so no judge can start"),
                );
            };
            titles.push(h.title.clone());
        }
        // What it would read, and which files it should skip, are asked of
        // RingFrame off the run loop; the dialog is staged with them, and
        // the project's own findings are kept as any check's.
        let (root, tx, judges) =
            (self.projects[at].root.clone(), self.tx.clone(), titles.join(" + "));
        let title = title.to_string();
        let check = self.projects[at].skip.begin();
        std::thread::spawn(move || {
            let ask = debate.unit.ask_id.clone();
            let mut checked = crate::reads::check(&root, std::slice::from_ref(&ask));
            let (preview, work) = checked.works.pop().map(|(_, p, w)| (p, w)).unwrap_or_default();
            let reads = crate::reads::EvalReads::new(&ask, preview, work);
            let mut built = crate::acts::eval(debate, &title, asks, &judges);
            built.payload = reads.payload();
            built.reads = Some(Box::new(reads));
            let checked = Box::new(checked);
            let _ = tx.send(Wake::SkipChecked { project: at, check, checked, call: None });
            let (project, pane, job) = (at, NO_PANE, None);
            let _ = tx.send(Wake::Built {
                client,
                call_id,
                project,
                pane,
                built: Ok(Box::new(built)),
                job,
            });
        });
        Answer::Later
    }

    /// The person said yes to an Eval: open it through RingFrame, off the run
    /// loop, then start its judges; one already gathered is judged at once.
    fn evaluate(&mut self, call: (u64, u64), at: usize, debate: crate::acts::Debate) -> Answer {
        self.evaluate_with(call, at, debate, None)
    }

    /// The same, told on `job` when its work's agent marked data and output
    /// first: its job's first steps were that marking.
    fn evaluate_with(
        &mut self,
        (client, call_id): (u64, u64),
        at: usize,
        debate: crate::acts::Debate,
        job: Option<jobs::Handle>,
    ) -> Answer {
        if let Some(eval_id) = debate.open.clone() {
            self.seat_judges(at, client, &eval_id, &debate.stage, job);
            return Answer::nothing();
        }
        let work = debate.unit.ask_id.clone();
        if !self.projects[at].opening.insert(work.clone()) {
            return Answer::No("opening", "This work's Eval is already opening".into());
        }
        let root_ask = self.root_of(at, &work);
        self.board.forget_failed_open(at, &root_ask);
        let reader = debate.stage.harness_of("read").to_string();
        let on = weft_proto::JobOn {
            work: Some(root_ask),
            ask: Some(work.clone()),
            harness: Some(reader.clone()),
            ..Default::default()
        };
        let title = self.harness_title(at, &reader);
        let job = job.unwrap_or_else(|| {
            let steps = marking::open_steps(&title);
            self.jobs.begin("eval_open", on, Some(at), Some((client, call_id)), steps)
        });
        job.to("step.reading_change");
        let project = &self.projects[at];
        let stage = weft_core::eval_stages::agents(&debate.stage);
        let (root, over, tx) = (project.root.clone(), project.ringframe.clone(), self.tx.clone());
        let said = self.where_the_agent_said(at, &debate.unit.ask_id);
        std::thread::spawn(move || {
            // What the agent said last in each of the unit's sessions: where
            // a reader looks for a departure it declared.
            let statements: Vec<serde_json::Value> = said
                .into_iter()
                .filter_map(|(session, map, home, named)| {
                    let path = crate::conversation::file(&map, &home, &session, named.as_deref());
                    let text = crate::conversation::last_reply(&map, path.as_deref())?;
                    Some(serde_json::json!({"session": session, "text": text}))
                })
                .collect();
            // Each of RingFrame's steps, and the files of the change read.
            let told = |p: ringframe::api::OpenProgress| {
                use ringframe::api::OpenStep;
                match p.step {
                    OpenStep::Changes => {
                        job.to("step.reading_change");
                        if p.total > 0 {
                            job.count(p.done as u64, Some(p.total as u64));
                            if p.untracked > 0 {
                                job.arg("new", p.untracked.to_string());
                            }
                        }
                    }
                    OpenStep::Windows => job.to("step.dividing"),
                    OpenStep::Brief => job.to("step.preparing_readers"),
                }
            };
            // RingFrame runs in this thread: should it panic, the open still
            // ends, so the work is no longer shown opening anywhere.
            let opened = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                crate::ringframe::eval_open(
                    &root,
                    &debate.unit.ask_id,
                    stage.as_ref(),
                    over.as_deref(),
                    statements,
                    &told,
                )
            }))
            .unwrap_or_else(|_| {
                Err(crate::ringframe::Error::Refused {
                    code: 1,
                    message: "RingFrame stopped while opening this Eval".into(),
                })
            });
            let debate = Box::new(debate);
            let project = at;
            let _ =
                tx.send(Wake::EvalOpened { client, call_id, project, debate, opened, work, job });
        });
        Answer::Later
    }

    /// The root Ask of the work an Ask is in; the Ask itself when the board
    /// has no work for it.
    fn root_of(&self, at: usize, ask: &str) -> String {
        let p = &self.projects[at];
        let units = p.ledger.units();
        let work = weft_core::work::work(&units, &p.ledger.record());
        work.of_ask(ask).map_or_else(|| ask.to_string(), |u| u.root.clone())
    }

    /// Each session one of the unit's open Asks arrived in, once, with its
    /// harness's transcript mapping, its configuration home, and the
    /// transcript its hooks named while a pane holds it.
    #[allow(clippy::type_complexity)]
    fn where_the_agent_said(
        &self,
        at: usize,
        ask: &str,
    ) -> Vec<(String, weft_core::conversation::Conversation, PathBuf, Option<PathBuf>)> {
        use crate::harness::OnThisMachine;
        let p = &self.projects[at];
        let units = p.ledger.units();
        let work = weft_core::work::work(&units, &p.ledger.record());
        let open = work.of_ask(ask).map(|u| u.open.clone()).unwrap_or_default();
        let mut out: Vec<(
            String,
            weft_core::conversation::Conversation,
            PathBuf,
            Option<PathBuf>,
        )> = Vec::new();
        for arrived in
            units.iter().filter(|u| open.contains(&u.ask_id)).filter_map(|u| u.arrived.as_ref())
        {
            if out.iter().any(|(s, ..)| *s == arrived.session) {
                continue;
            }
            let Some(h) = p.harnesses.find(&arrived.host) else { continue };
            let Some(map) = h.conversation.clone() else { continue };
            let named = p
                .panes
                .iter()
                .find(|s| s.map.session.as_ref().is_some_and(|b| b.session == arrived.session))
                .and_then(|s| s.transcript.clone());
            out.push((arrived.session.clone(), map, h.config_home(), named));
        }
        out
    }

    /// The person said Stop: RingFrame voids the Eval, off the run loop, and
    /// then its judges' panes close.
    fn stop_eval(&mut self, (client, call_id): (u64, u64), at: usize, eval_id: String) -> Answer {
        let (root, tx) = (self.projects[at].root.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let answer = match crate::ringframe::eval_void(&root, &eval_id, "stopped in Weft") {
                Ok(()) => {
                    let did = vec![judges::Did::Done];
                    let _ = tx.send(Wake::Judged { project: at, eval_id, did, seen: None });
                    Answer::nothing()
                }
                Err(e) => ringframe_error(e),
            };
            let _ = tx.send(Wake::Answer { client, call_id, answer });
        });
        Answer::Later
    }

    /// The exact wording, or an Eval record, as RingFrame wrote them; and
    /// for Settings, RingFrame's rules and a route's Rules block.
    /// Rules through every project's layer (`unit` `machine`) or a
    /// project's too (`project`); a preview, `<host>|<route>|<task>`, and a
    /// harness's profile (`unit` its name), through what applies there. With
    /// no project open, through the machine's layers alone.
    fn ringframe_read(
        &mut self,
        (client, call_id): (u64, u64),
        at: Option<usize>,
        what: &str,
        unit: &str,
    ) -> Answer {
        if what == "rules" && unit == "project" && at.is_none() {
            return Answer::no_project();
        }
        let root = at.map(|at| self.projects[at].root.clone());
        let config = crate::routing::read_at(&self.config, &self.harnesses_at(at));
        let layers = match &root {
            Some(root) if what != "rules" || unit == "project" => config.ringframe_override(root),
            _ => config.machine_ringframe_override(),
        };
        let (tx, what, unit) = (self.tx.clone(), what.to_string(), unit.to_string());
        std::thread::spawn(move || {
            let answer = if what == "rules" {
                crate::ringframe::rules(layers.as_deref()).map_or_else(ringframe_error, Answer::Ok)
            } else if what == "profile" {
                crate::ringframe::profile(root.as_deref(), &unit)
                    .map_or_else(ringframe_error, Answer::Ok)
            } else {
                match unit.split('|').collect::<Vec<_>>()[..] {
                    [host, capability, task] => crate::ringframe::preview(
                        root.as_deref(),
                        layers.as_deref(),
                        (host, capability, task),
                    )
                    .map_or_else(ringframe_error, Answer::Ok),
                    _ => Answer::No(
                        "bad_request",
                        "a preview names a host, a route and a task".into(),
                    ),
                }
            };
            let _ = tx.send(Wake::Answer { client, call_id, answer });
        });
        Answer::Later
    }

    fn read(
        &mut self,
        client: u64,
        call_id: u64,
        (at, pane): (usize, Option<u32>),
        what: &str,
        unit: &str,
    ) -> Answer {
        let root = self.projects[at].root.clone();
        match what {
            "rules" | "preview" | "profile" => {
                self.ringframe_read((client, call_id), Some(at), what, unit)
            }
            // What the Ask sheet offers: `unit` is `{"harness", "words"}`, and
            // the `route`, `task` and `plan` picked so far, when any (a plan
            // of "" is none). A `"stage": "heads"` read is Sense's heads alone,
            // at once; the full read that follows adds the plan and the rules.
            "ask" => {
                let asked: serde_json::Value = serde_json::from_str(unit).unwrap_or_default();
                let text = |key: &str| asked[key].as_str().map(str::to_string);
                let Some(harness) = text("harness") else {
                    return Answer::No("bad_request", "the Ask sheet names a harness".into());
                };
                let over = self.projects[at].ringframe.clone();
                let tx = self.tx.clone();
                let (words, picked) = (
                    text("words").unwrap_or_default(),
                    (text("route"), text("task"), text("plan")),
                );
                let heads = asked["stage"] == "heads";
                // The agent it goes to: the plans of the folder it works in.
                let scope = pane.and_then(|p| self.plan_scope(at, p));
                let (model, sensed) = (Arc::clone(&self.sense), Arc::clone(&self.sensed));
                let weft_dir = self.weft_dir();
                std::thread::spawn(move || {
                    let sense = |r: &crate::ringframe::Reading| sense_ask(&model, &weft_dir, r);
                    let pick_plan = |w: &str, c: &[(String, String)]| sense_plan(&model, w, c);
                    let plan = picked.2.as_deref().map(|p| Some(p).filter(|p| !p.is_empty()));
                    // Whether Sense reads the words at all: the sheet shows it
                    // working only then.
                    let senses = model.read().ok().is_some_and(|m| m.is_some());
                    let (asked, picked) = (
                        (harness.as_str(), words.as_str()),
                        (picked.0.as_deref(), picked.1.as_deref(), plan),
                    );
                    let answer = match heads {
                        true => crate::ringframe::heads_sheet(
                            &root,
                            over.as_deref(),
                            asked,
                            picked,
                            &sense,
                        ),
                        false => crate::ringframe::sheet_scoped(
                            &root,
                            over.as_deref(),
                            asked,
                            picked,
                            &sense,
                            &pick_plan,
                            scope.as_deref(),
                        ),
                    };
                    let answer = answer
                        .map(|mut sheet| {
                            sheet["senses"] = serde_json::json!(senses);
                            // What the full sheet showed, for the Send that follows.
                            if !heads {
                                let shown = serde_json::from_value(sheet["sense"].clone()).ok();
                                remember(&sensed, (harness.clone(), words.clone()), shown);
                            }
                            sheet
                        })
                        .map_or_else(ringframe_error, Answer::Ok);
                    let _ = tx.send(Wake::Answer { client, call_id, answer });
                });
                Answer::Later
            }
            "wording" => match crate::ringframe::ask_copy(&root, unit) {
                Ok(bytes) => Answer::Ok(serde_json::json!({
                    "text": String::from_utf8_lossy(&bytes)
                })),
                Err(e) => Answer::No("refused", format!("RingFrame would not hand it over: {e:?}")),
            },
            // What the person asked, as RingFrame recorded it: for an Ask whose
            // prompt is not composed yet, it is all there is to show.
            // `unit` is an Ask of rejected work: a follow-up's words, from
            // what its Eval found.
            "remedy" => self.remedy(at, unit),
            // `unit` is an Ask of rejected work: the commits Undo offers.
            "commits" => self.commits(at, unit),
            // Done: every sealed unit, parked first, in the words a person reads.
            "done" => {
                let (units, record) =
                    (self.projects[at].ledger.units(), self.projects[at].ledger.record());
                let work = weft_core::work::work(&units, &record);
                let rows = weft_core::done::done(&work, &units);
                Answer::Ok(serde_json::json!({ "done": rows }))
            }
            "source" => {
                let safe =
                    !unit.is_empty() && unit.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                let path = root.join(".fab7/rf/asks").join(unit).join("source.txt");
                match std::fs::read(&path) {
                    Ok(bytes) if safe => Answer::Ok(serde_json::json!({
                        "text": String::from_utf8_lossy(&bytes)
                    })),
                    _ => Answer::No("no_record", "what was asked is not on disk".into()),
                }
            }
            // `unit` is an Eval, or an Ask of the work a Seal would seal: the
            // questions that Eval left for the Seal, and which Eval it is.
            // Work with no Eval to seal has none.
            "questions" => {
                let (units, record) =
                    (self.projects[at].ledger.units(), self.projects[at].ledger.record());
                let work = weft_core::work::work(&units, &record);
                match work.eval_to_seal(unit) {
                    None => Answer::Ok(serde_json::json!({ "questions": [], "eval": null })),
                    Some(eval) => match crate::ringframe::eval_questions(&root, eval) {
                        Ok(questions) => {
                            Answer::Ok(serde_json::json!({ "questions": questions, "eval": eval }))
                        }
                        Err(e) => ringframe_error(e),
                    },
                }
            }
            // `unit` is an eval id here: a record is named by the Eval, not the Ask.
            "judges" => match crate::record::read(&root, unit) {
                Some(r) => Answer::Ok(serde_json::to_value(&r).unwrap_or(serde_json::Value::Null)),
                None => Answer::No("no_record", "that check's record is not on disk".into()),
            },
            // `unit` is an Ask: what its work changed in each repository, as
            // its Eval would read it. Off the run loop: it runs git.
            "changes" => {
                let (tx, unit) = (self.tx.clone(), unit.to_string());
                std::thread::spawn(move || {
                    let answer = match crate::ringframe::work_changes(&root, &unit) {
                        Ok(repos) => Answer::Ok(serde_json::json!({ "repos": repos })),
                        Err(crate::ringframe::Error::Refused { message, .. }) => {
                            Answer::No("refused", message)
                        }
                    };
                    let _ = tx.send(Wake::Answer { client, call_id, answer });
                });
                Answer::Later
            }
            // `unit` is an eval id: the Eval view, from RingFrame's files as
            // they are now, so it can be read while the Eval runs.
            "eval" => match crate::record::eval_view(&root, unit) {
                Some(v) => Answer::Ok(serde_json::to_value(&v).unwrap_or(serde_json::Value::Null)),
                None if root.join(".fab7/rf/evals").join(unit).join("record.json").exists() => {
                    Answer::No(
                        "no_view",
                        "this Eval was judged before the Eval view; its Details show its record"
                            .into(),
                    )
                }
                None => Answer::No("no_record", "that Eval is not on disk".into()),
            },
            // `unit` is `<eval id>/<window id>`: one change's hunk.
            "window" => match unit
                .split_once('/')
                .and_then(|(e, w)| crate::record::window_text(&root, e, w))
            {
                Some(text) => Answer::Ok(serde_json::json!({ "text": text })),
                None => Answer::No("no_record", "that change is not on disk".into()),
            },
            // `unit` is a seal id here, for the same reason: a receipt is
            // named by the Seal, not by the Ask it closed.
            // Checking a receipt recomputes its subject: off the run loop.
            "seal" => {
                let (tx, unit) = (self.tx.clone(), unit.to_string());
                let on = weft_proto::JobOn { seal: Some(unit.clone()), ..Default::default() };
                let steps = vec![
                    jobs::step("step.checking_work", &[], None),
                    jobs::step("step.reading_files_now", &[], Some("files")),
                ];
                let job =
                    self.jobs.begin("seal_check", on, Some(at), Some((client, call_id)), steps);
                job.now(0);
                std::thread::spawn(move || {
                    let checked =
                        crate::ringframe::seal_checked(&root, &unit, &|p| seal_told(&job, p));
                    let answer = match checked {
                        Ok(v) => {
                            job.end(Ok(()));
                            Answer::Ok(v)
                        }
                        // RingFrame's own words for why, as the person reads them.
                        Err(crate::ringframe::Error::Refused { message, .. }) => {
                            job.end(Err(message.clone()));
                            Answer::No("refused", message)
                        }
                    };
                    let _ = tx.send(Wake::Answer { client, call_id, answer });
                });
                Answer::Later
            }
            other => Answer::No("unknown_read", format!("there is nothing called {other}")),
        }
    }

    /// The RINGFRAME view: `look` at RingFrame's configuration and every
    /// harness file, `locate` one's program at `path`, `run` one's setup or
    /// update, or run `all` of Weft's own that is behind: RingFrame's
    /// configuration first, then Sense. Off the run loop: asking a harness costs processes,
    /// and its commands can take a minute. Every change goes to the clients as
    /// `Event::Setup`, and each harness's readiness is told as it is asked.
    /// A client's call is answered once it is all done, so the client knows
    /// while it runs; one Weft asks of itself is answered by no one.
    fn setup(
        &mut self,
        to: Viewer,
        (act, harness, path): (&str, &str, &str),
        asked: Option<(u64, u64)>,
    ) -> Answer {
        let tx = self.tx.clone();
        let config_path = self.config.clone();
        let sense_slot = Arc::clone(&self.sense);
        let harnesses = match to {
            Viewer::Project(at) => self.projects[at].harnesses.clone(),
            Viewer::Client(_) => self.harness_files(),
        };
        let given = self.harnesses.clone();
        let (act, harness, path) = (act.to_string(), harness.to_string(), path.to_string());
        let out = self.outside.clone();
        let waits = self.update.as_ref().map(|u| u.version.clone());
        let jobs = self.jobs.clone();
        let changing = Arc::clone(&self.changing);
        if !matches!(act.as_str(), "look" | "locate" | "run" | "all" | "sense") {
            return Answer::No("unknown_act", format!("the RingFrame view has no {act}"));
        }
        // Sense and RingFrame are Weft's own rows; Weft's has no act.
        if (act == "locate" || act == "run")
            && !(act == "run" && matches!(harness.as_str(), "sense" | "ringframe"))
            && harnesses.find(&harness).is_none()
        {
            return Answer::No(
                "unknown_harness",
                format!("Weft has no harness file for {harness}"),
            );
        }
        std::thread::spawn(move || {
            use crate::onboarding::{look, look_as_they_answer, pending, run, with};
            let weft_dir = config_path.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
            let show = |v: &weft_core::onboarding::View| {
                let view = serde_json::to_value(v).unwrap_or_default();
                let _ = tx.send(Wake::Setup { to, view });
            };
            let out = out.as_ref();
            // Opening the view draws it at once: each harness found reads as
            // being asked, and the release as pending, until they answer.
            if act == "look" {
                show(&pending(out, &harnesses));
            }
            // Opening the view asks both releases again, at once: Weft's and
            // RingFrame's; the other acts read the kept answers.
            let fresh = act == "look";
            let (mut check, weft) = std::thread::scope(|scope| {
                let release = scope.spawn(|| out.release(fresh));
                let weft =
                    scope.spawn(|| crate::onboarding::weft_check(out, fresh, waits.as_deref()));
                (
                    release.join().unwrap_or_else(|_| Err("the check did not finish".into())),
                    weft.join().unwrap_or_default(),
                )
            });
            // An act that changes the machine waits for one already changing it;
            // what it does is decided from a look taken once it is its turn.
            let _turn = (act != "look").then(|| changing.lock().unwrap_or_else(|e| e.into_inner()));
            let mut harnesses = harnesses;
            let mut note = None;
            // A step's row shows it running; a failed one stays on its row
            // until the next look.
            let mut failed: Option<(String, weft_core::onboarding::State)> = None;
            match act.as_str() {
                "locate" => match out.check_program(&path).and_then(|p| {
                    crate::onboarding::save(&config_path, &harness, "program", p.clone().into())
                        .map(|()| p)
                }) {
                    Ok(program) => {
                        harnesses =
                            harnesses.with_programs(|n| (n == harness).then(|| program.clone()));
                        let _ = tx.send(Wake::Program { harness: harness.clone(), program });
                    }
                    Err(e) => note = Some(e),
                },
                "sense" => {
                    note = update_sense(&weft_dir, out, &sense_slot, &path, (&jobs, asked));
                }
                "run" | "all" => {
                    if act == "run" && harness == "sense" {
                        note = update_sense(&weft_dir, out, &sense_slot, &path, (&jobs, asked));
                    } else {
                        // Weft is the person's to update, as they installed it.
                        let (base, _) = look(out, &harnesses, &check, &weft);
                        let sync_it = (act == "all" && base.configuration_behind)
                            || (act == "run" && harness == "ringframe");
                        if sync_it {
                            let job = update_job(
                                &jobs,
                                asked,
                                "ringframe",
                                &[
                                    jobs::step("step.finding_release", &[], None),
                                    jobs::step("step.downloading", &[], None),
                                    jobs::step("step.installing", &[], None),
                                ],
                            );
                            let synced = out.sync(&|step| {
                                use ringframe::api::SyncStep;
                                job.now(match step {
                                    SyncStep::Finding => 0,
                                    SyncStep::Downloading => 1,
                                    SyncStep::Installing => 2,
                                })
                            });
                            match &synced {
                                // The release's harness files run from now on.
                                Ok(()) => {
                                    harnesses = harness_files_at(&config_path, given.as_ref()).0;
                                    let _ = tx.send(Wake::HarnessFiles);
                                }
                                Err(said) => note = Some(format!("ringframe sync failed: {said}")),
                            }
                            job.end(synced);
                            check = out.release(true);
                        }
                        let (base, _) = look(out, &harnesses, &check, &weft);
                        if act == "all" && base.sense_behind {
                            note = update_sense(&weft_dir, out, &sense_slot, &path, (&jobs, asked))
                                .or(note);
                        }
                        let (base, _) = look(out, &harnesses, &check, &weft);
                        // A harness is set up, or its plugin updated, from its
                        // own row in Agent apps: Update all is Weft's versions.
                        let todo: Vec<String> = base
                            .rows
                            .iter()
                            .filter(|r| act == "run" && r.name == harness)
                            .map(|r| r.name.clone())
                            .collect();
                        for name in todo {
                            let h = harnesses.find(&name).cloned().expect("a row is a harness");
                            let (latest, release) = (base.plugin.clone(), base.latest.clone());
                            let step =
                                jobs::step("step.running", &[("command", "")], Some("steps"));
                            let job = update_job(&jobs, asked, &name, &[step]);
                            let ran = run(
                                out,
                                &h,
                                latest.as_deref(),
                                release.as_deref(),
                                |state, (i, n)| {
                                    if let weft_core::onboarding::State::Running(line) = &state {
                                        job.now(0);
                                        job.arg("command", line.clone());
                                        job.count(i as u64, Some(n as u64));
                                    }
                                    show(&with(base.clone(), &name, state));
                                },
                            );
                            if let Some(state) = ran {
                                let why = match &state {
                                    weft_core::onboarding::State::Failed { said, .. } => {
                                        said.clone()
                                    }
                                    _ => String::new(),
                                };
                                job.end(Err(why));
                                failed = Some((name, state));
                                break;
                            }
                            job.end(Ok(()));
                        }
                    }
                }
                _ => {}
            }
            // Looked at again, whatever was done: the tick is the harness's
            // answer now, never a command's exit code.
            let (mut v, states) = look_as_they_answer(out, &harnesses, &check, &weft, |v| {
                let mut v = v.clone();
                v.note = note.clone();
                show(&v);
            });
            if let Some(ver) = crate::versions::sense_version(&weft_dir).or_else(|| {
                sense_slot.read().ok().and_then(|g| g.as_ref().map(|m| m.version().to_string()))
            }) {
                let (line, step) = weft_core::sync::sense(Some(&ver), v.sense_latest.as_deref());
                v.sense = line;
                v.sense_behind = step.is_some();
            }
            v.note = note;
            // A failed step stays on its row until the next look, unless the
            // app says it is ready now: its answer, not a command's, is the tick.
            if let Some((name, state)) = failed
                && !matches!(
                    v.row(&name).map(|r| &r.state),
                    Some(weft_core::onboarding::State::Ready { .. })
                )
            {
                v = with(v, &name, state);
            }
            for (harness, state) in states {
                let _ = tx.send(Wake::Readiness { project: None, harness, state });
            }
            show(&v);
            if let Some((client, call_id)) = asked {
                let _ = tx.send(Wake::Answer { client, call_id, answer: Answer::nothing() });
            }
        });
        if asked.is_some() { Answer::Later } else { Answer::nothing() }
    }

    /// Ask one harness what it has, off the run loop.
    ///
    /// Asking costs two processes and can take seconds; doing it here would
    /// stop every pane in every project while it ran. The answer comes back as
    /// a `Wake` and is told to whoever is watching.
    fn look_at(&mut self, at: usize, name: &str) {
        use weft_core::readiness::Readiness;
        let (tx, name) = (self.tx.clone(), name.to_string());
        let found = self.projects[at].harnesses.find(&name).cloned();
        let out = self.outside.clone();
        std::thread::spawn(move || {
            let out = out.as_ref();
            let Some(h) = found.as_ref() else {
                let _ = tx.send(Wake::Readiness {
                    project: Some(at),
                    harness: name,
                    state: Readiness::Unknown,
                });
                return;
            };
            // A harness that is starting up can fail to answer once; ask again
            // before settling on "could not tell".
            let mut state = crate::readiness::check(out, h);
            for _ in 0..2 {
                if state != Readiness::Unknown {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
                state = crate::readiness::check(out, h);
            }
            let _ = tx.send(Wake::Readiness { project: Some(at), harness: name, state });
        });
    }

    fn tell_readiness(&mut self, at: usize) {
        let states = readiness_json(&self.projects[at].readiness);
        self.clients.broadcast(at, &Out::Readiness { states });
    }

    /// Tell each project's clients when its record has moved, or an agent's
    /// state has.
    fn follow_the_record(&mut self) {
        for at in 0..self.projects.len() {
            if self.projects[at].closed {
                continue;
            }
            self.recheck(at);
            self.type_what_started(at);
            self.type_marks(at);
            self.type_again(at);
            self.nothing_received(at);
            self.look_at_judges(at);
            self.close_idle_weave_panes(at);
            self.wake_weaves(at);
            self.find_stalls(at);
            self.find_asking(at);
            if std::mem::take(&mut self.projects[at].resume) {
                self.resume_weaves(at);
            }
            self.read_seals(at);
            self.coach_rounds(at);
            self.read_making(at);
            self.tell_weaves(at);
            if self.projects[at].ledger.refresh() {
                let board = self.board_of(at);
                self.clients.broadcast(at, &board);
            }
            self.archive_when_due(at);
            self.tell_agents(at);
            self.read_first_prompts(at);
        }
    }

    /// While RingFrame is not set up in a project, ask it again every few
    /// seconds, off the run loop, so each line of the checklist turns as the
    /// person fixes it, and the project is set up as soon as they all hold.
    fn recheck(&mut self, at: usize) {
        let p = &mut self.projects[at];
        if p.setup.is_none() || p.asking || p.asked.elapsed() < RECHECK_EVERY {
            return;
        }
        self.ask_set_up(at);
    }

    /// Ask RingFrame, off the run loop, to set a project up, and why an Ask
    /// could not finish there.
    /// Weft's own folder, where its config lives.
    fn weft_dir(&self) -> PathBuf {
        self.config.parent().unwrap_or_else(|| Path::new(".")).to_path_buf()
    }

    fn ask_set_up(&mut self, at: usize) {
        let p = &mut self.projects[at];
        p.asking = true;
        let (tx, root) = (self.tx.clone(), p.root.clone());
        std::thread::spawn(move || {
            let (setup, gap) = set_up_and_gap(&root, None);
            let _ = tx.send(Wake::Workspace { project: at, setup, gap });
        });
    }

    /// The person's pick of a folder: made ready off the run loop when it
    /// has no Git, told on its job, then asked again what it needs. Once
    /// at a time.
    fn prepare(&mut self, at: usize) {
        let p = &mut self.projects[at];
        if std::mem::replace(&mut p.preparing, true) {
            return;
        }
        let (tx, root, jobs) = (self.tx.clone(), p.root.clone(), self.jobs.clone());
        std::thread::spawn(move || {
            let (setup, gap) = set_up_and_gap(&root, Some((&jobs, at)));
            let _ = tx.send(Wake::Workspace { project: at, setup, gap });
        });
    }

    /// What RingFrame said when it was asked again: told to the project's
    /// clients when it moved.
    fn set_up(
        &mut self,
        at: usize,
        setup: Option<weft_core::workspace::Needs>,
        gap: Option<String>,
    ) {
        let Some(p) = self.projects.get_mut(at) else { return };
        (p.asking, p.asked, p.preparing) = (false, std::time::Instant::now(), false);
        if p.setup == setup && p.gap == gap {
            return;
        }
        (p.setup, p.gap) = (setup, gap.clone());
        self.clients.broadcast(at, &Out::Workspace { setup, gap });
    }

    /// Open again the projects `projects.json` (or `state.json` when absent) lists, as an
    /// earlier daemon left it: each reopened now, with no agent running in it.
    fn reopen(&mut self, mark: bool) {
        let weft_dir = self.config.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
        let proj_file = weft_dir.join("projects.json");
        let paths: Vec<PathBuf> = if proj_file.exists() {
            let text = std::fs::read_to_string(&proj_file).unwrap_or_default();
            weft_core::projects::read(&text)
                .into_iter()
                .map(|o| weft_core::state::normalize_project_path(&o.path))
                .collect()
        } else {
            crate::state::load(&weft_dir).open_projects
        };
        let now = crate::turns::now_millis();
        self.reopening = true;
        for path in paths {
            if path.is_dir() && self.projects.iter().all(|p| p.root != path) {
                let at = self.project_at(path);
                self.projects[at].reopened = mark.then_some(now);
                self.ask_set_up(at);
            }
        }
        self.reopening = false;
        self.write_projects();
    }

    /// `update {version, program}`: a newer Weft is installed at `program`;
    /// start on it once no agent runs. Every client is told it waits. One
    /// that is not newer than this daemon, or than the one waiting, changes
    /// nothing.
    fn update_to(&mut self, version: String, program: String) -> Answer {
        use std::os::unix::fs::MetadataExt as _;
        // The real file, this user's and writable by no one else: what is
        // checked is what starts.
        let path = PathBuf::from(&program);
        let real = path.is_absolute().then(|| path.canonicalize().ok()).flatten();
        // SAFETY: geteuid has no preconditions and cannot fail.
        let own = |m: &std::fs::Metadata| m.uid() == unsafe { libc::geteuid() };
        let safe = real
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .is_some_and(|m| m.is_file() && own(&m) && m.mode() & 0o022 == 0);
        let Some(path) = real.filter(|_| safe) else {
            return Answer::No(
                "no_version",
                format!("Weft {version} is not installed at {program}"),
            );
        };
        let waiting = self.update.as_ref().map_or(env!("CARGO_PKG_VERSION"), |u| &u.version);
        if !weft_core::sync::older(waiting, &version) {
            return Answer::Ok(serde_json::json!({"update": version}));
        }
        self.update = Some(Newer { version: version.clone(), program: path });
        self.clients.broadcast_all(&Out::Update { version: Some(version.clone()) });
        Answer::Ok(serde_json::json!({"update": version}))
    }

    /// With an update waiting and no agent running in any project, become
    /// the new version: the same process, so a service that runs it keeps
    /// it; windows and `weft remote` lose their connections and come back.
    fn update_when_idle(&mut self) {
        let Some(Newer { program, .. }) = self.update.clone() else { return };
        let busy = self
            .projects
            .iter_mut()
            .filter(|p| !p.closed)
            .any(|p| p.panes.iter_mut().any(|s| s.pane.running()) || p.runs_agents());
        if busy {
            return;
        }
        use std::os::unix::process::CommandExt as _;
        let failed = std::process::Command::new(&program).arg("--serve").env(UPDATED, "1").exec();
        // Only reached when it could not start: stay on this version, and say so.
        eprintln!("weft: could not start {}: {failed}", program.display());
        self.update = None;
        self.clients.broadcast_all(&Out::Update { version: None });
    }

    /// Someone acted in this project: it is no longer only reopened, and the
    /// rule every project closes by holds for it again.
    fn acted_in(&mut self, at: usize) {
        if self.projects.get_mut(at).and_then(|p| p.reopened.take()).is_some() {
            self.clients.broadcast(at, &Out::Reopened { since: None });
        }
    }

    /// The projects open here, beside `config.toml`, synced atomically to both
    /// `state.json` and `projects.json` (`ADR-0003`).
    fn write_projects(&self) {
        if self.reopening {
            return;
        }
        let open: Vec<_> = self
            .projects
            .iter()
            .filter(|p| !p.closed)
            .map(|p| weft_core::projects::Opened { path: p.root.clone(), opened: p.opened })
            .collect();
        let weft_dir = self.config.parent().unwrap_or_else(|| Path::new("."));
        crate::state::sync_open_projects(weft_dir, &open);
    }

    /// The board and the records behind it. Read here so that nothing opens a
    /// file to draw a frame.
    fn board_of(&mut self, at: usize) -> Out {
        let units = self.projects[at].ledger.units();
        let root = self.projects[at].root.clone();
        // Each open Eval's record says whether it is ready to seal.
        let notices = crate::record::notices(&root, &units);
        let records = units
            .iter()
            .filter_map(|u| u.check.as_ref())
            .filter_map(|c| {
                let mut v = serde_json::to_value(crate::record::read(&root, &c.eval_id)?).ok()?;
                if let Some(n) = notices.get(&c.eval_id) {
                    v["notice"] = serde_json::to_value(n).ok()?;
                }
                Some((c.eval_id.clone(), v))
            })
            .collect::<serde_json::Map<_, _>>();
        let work = weft_core::work::work(&units, &self.projects[at].ledger.record());
        Out::Units { units: units.to_vec(), records: serde_json::Value::Object(records), work }
    }

    /// The project this client is watching, if it has opened one.
    /// The harnesses Weft has a file for, each at the program the person
    /// said it is, when not on PATH; and the files that could not be read.
    fn harness_files_read(&self) -> (weft_core::harness::Harnesses, Vec<String>) {
        harness_files_at(&self.config, self.harnesses.as_ref())
    }

    fn harness_files(&self) -> weft_core::harness::Harnesses {
        self.harness_files_read().0
    }

    fn project_of(&self, client: u64) -> Option<usize> {
        self.clients.watching.get(&client).copied()
    }

    /// A client's connection ended. A client leaving is not the session
    /// ending: its agents keep running. Only what was its own is forgotten,
    /// and a project it leaves with no window and no agent running closes.
    fn left(&mut self, client: u64) {
        let had = self.clients.watching.remove(&client);
        self.clients.opening.remove(&client);
        self.clients.sinks.remove(&client);
        self.clients.sizes.remove(&client);
        self.clients.quiet.remove(&client);
        self.clients.names.remove(&client);
        self.attached.retain(|a| a.client != client);
        for slot in self.projects.iter_mut().flat_map(|p| &mut p.panes) {
            slot.wants.remove(&client);
        }
        if let Some(at) = had {
            self.close_if_idle(at);
        }
    }

    /// Close a project no client has open and none of whose agents runs: it
    /// stays listed only while there is someone or something in it. `weft
    /// remote` opens every listed project for the devices, so it does not
    /// count; its connection to a closed project ends, and it lets go of the
    /// project too.
    fn close_if_idle(&mut self, at: usize) {
        let windows = self
            .clients
            .watching
            .iter()
            .any(|(c, p)| *p == at && !self.clients.named(*c, "weft-remote"));
        let Some(p) = self.projects.get_mut(at).filter(|p| !p.closed) else { return };
        let runs = p.panes.iter_mut().any(|s| s.pane.running()) || p.runs_agents();
        if windows || p.reopened.is_some() || runs {
            return;
        }
        p.closed = true;
        let others: Vec<u64> =
            self.clients.watching.iter().filter(|(_, p)| **p == at).map(|(c, _)| *c).collect();
        for c in others {
            if let Some(s) = self.clients.sinks.remove(&c) {
                let _ = s.shutdown(std::net::Shutdown::Both);
            }
            self.clients.watching.remove(&c);
        }
        self.board.forget_project(at);
        self.write_projects();
    }

    /// The project this client is watching, and its panes.
    fn watched(&mut self, client: u64) -> Option<(usize, &mut Project)> {
        let at = self.project_of(client)?;
        self.projects.get_mut(at).map(|p| (at, p))
    }

    /// The project at this path, opened if this is the first client to ask.
    fn project_at(&mut self, root: PathBuf) -> usize {
        let root = weft_core::state::normalize_project_path(&root);
        match self.projects.iter().position(|p| p.root == root && !p.closed) {
            Some(at) => {
                self.projects[at].root = root;
                at
            }
            None => {
                let ledger = crate::ledger::Ledger::at(&root);
                // Every receipt read once, now: weftd writes the rest.
                let turns =
                    crate::turns::Turns::load(&crate::receipts::project_dir(&self.receipts, &root));
                let (harnesses, unread) = self.harness_files_read();
                let config = crate::routing::read_at(&self.config, &harnesses);
                let judged = judges::sessions(&root);
                let unseated = judges::benched(&root);
                self.projects.push(Project {
                    opened: crate::turns::now_millis(),
                    routing: config.routing(&root),
                    ringframe: config.ringframe_override(&root),
                    notify: config.notify(),
                    turbo: config.turbo(),
                    root,
                    panes: Vec::new(),
                    agents: Vec::new(),
                    next_pane: 0,
                    ledger,
                    first_prompts: Default::default(),
                    waiting: Vec::new(),
                    // Harnesses a test hands over are its fixture of a machine
                    // set up for RingFrame; the files' harnesses are asked.
                    readiness: match self.harnesses.as_ref().filter(|_| self.assume_ready) {
                        Some(h) => h
                            .iter()
                            .map(|h| (h.name.clone(), weft_core::readiness::Readiness::Ready))
                            .collect(),
                        None => HashMap::new(),
                    },
                    starting: Vec::new(),
                    due: Vec::new(),
                    benches: Vec::new(),
                    opening: Default::default(),
                    marking: Vec::new(),
                    judged,
                    unseated,
                    turns,
                    harnesses,
                    unread,
                    index: Default::default(),
                    told: Default::default(),
                    archived: None,
                    gone: Default::default(),
                    // Set up for RingFrame on the way in, when it can be,
                    // off the run loop: the person is not asked, and the tree
                    // says what is missing.
                    setup: None,
                    gap: None,
                    asked: std::time::Instant::now(),
                    asking: false,
                    preparing: false,
                    closed: false,
                    reopened: None,
                    resume: true,
                    skip: Default::default(),
                    weaves: Vec::new(),
                    weave_shown: Default::default(),
                    making: Vec::new(),
                });
                let at = self.projects.len() - 1;
                // A map a daemon before this one left names panes that are gone.
                self.write_map(at);
                self.write_projects();
                self.read_weaves(at);
                self.read_inboxes(at);
                at
            }
        }
    }

    /// The answer to opening a project: everything a window draws it from.
    fn opened(&mut self, at: usize, raw: bool) -> Answer {
        self.projects[at].ledger.refresh();
        let Out::Units { units, records, work } = self.board_of(at) else { unreachable!() };
        let panes = self.pane_infos(at);
        let weaves = self.weave_views(at);
        let opening = self.openings(at);
        let told = &self.projects[at].told;
        let (agent_panes, sessions, earlier) = (told.panes(), &told.shown, told.earlier);
        // Everything comes back in the answer — the board, the panes,
        // and each pane's screen with its history — rather than as
        // events sent before it. A client that waits for its answer
        // cannot miss what it asked for, and events from here on carry
        // only what changes: output numbered after the screen's.
        let sessions_now: Vec<_> = self.projects[at].agents.iter().map(|a| a.state()).collect();
        let project = &self.projects[at];
        let terminals = project.agents.iter().filter_map(|a| Some((a.pane, a.terminal()?)));
        let screens: Vec<_> = project
            .panes
            .iter()
            .map(|s| (s.map.pane, &s.pane))
            .chain(terminals)
            .filter(|_| raw)
            .map(|(id, pane)| {
                let (bytes, seq, (rows, cols)) = pane.screen_at(HISTORY_MAX);
                weft_proto::screen_json(&weft_proto::OpenScreen {
                    pane: id,
                    seq,
                    rows,
                    cols,
                    bytes,
                })
            })
            .collect();
        Answer::Ok(serde_json::json!({
            "panes": weft_proto::panes_json(&panes),
            "units": serde_json::to_value(&units).unwrap_or_default(),
            "records": records,
            "work": work,
            "screens": screens,
            // The agents that run with no terminal, each as its
            // `session.state` event says it.
            "sessions": sessions_now,
            // What is already waiting on a person, so a client that
            // arrives after it was staged can still answer it.
            "remote": self.clients.remote.as_ref().map(|(_, v)| v),
            "pendings": self.projects[at]
                .waiting
                .iter()
                .map(|w| {
                    weft_proto::pending_json(
                        &w.id,
                        w.pane,
                        &w.what,
                        &w.why,
                        if w.hidden { &[] } else { &w.payload },
                        w.sends.as_deref(),
                        w.go.as_ref(),
                    )
                })
                .collect::<Vec<_>>(),
            "readiness": readiness_json(&self.projects[at].readiness),
            // Which files an Eval here should skip, as last found; a
            // `skip` event follows once the check this open began is done.
            "skip": self.projects[at].skip.shown(),
            "routing": routing_json(&self.projects[at].routing),
            "agents": {"panes": agent_panes, "read": told.read(), "sessions": sessions,
                       "earlier": earlier, "zone": crate::turns::zone()},
            // The panes Weft is opening: then a `panes.opening` event each time they move.
            "opening": opening,
            "notify": self.projects[at].notify,
            "turbo": self.projects[at].turbo,
            "start_at_login": self.start_at_login(),
            "reopened": self.projects[at].reopened,
            "update": self.update.as_ref().map(|u| &u.version),
            "harnesses": &self.projects[at].harnesses,
            // Harness files that would not read, to be said once.
            "unread": &self.projects[at].unread,
            // Why this workspace could not finish an Ask, if it could not.
            "gap": self.projects[at].gap,
            // What it still needs before RingFrame is set up in it.
            "setup": self.projects[at].setup,
            // What takes a while here and on the machine, as `progress` says.
            "jobs": self.board.of(at, std::time::Instant::now()),
            // Every weave here, running or not, as `weave.state` says each.
            "weaves": weaves,
            // The templates `weft weave new --template` can write from.
            "weave_templates": weave_setup::templates(&self.config.with_file_name("weaves")),
        }))
    }

    /// Returns true when the session should end.
    /// Answers every call, or hands it to a worker that will
    /// (`Answer::Later`). `Answer::Done` ends the session.
    fn request(&mut self, client: u64, call_id: u64, call: Call) -> Result<Answer> {
        match call {
            Call::Hello { client: name, protocol } => {
                self.clients.names.insert(client, name);
                return Ok(if protocol == PROTOCOL {
                    Answer::Ok(serde_json::json!({
                        "protocol": PROTOCOL,
                        "name": self.machine_name(),
                        "system_name": crate::machine::system_name(),
                        // What is the machine's, not a project's: Settings
                        // shows it before any project is open.
                        "harnesses": self.harness_files(),
                        "start_at_login": self.start_at_login(),
                        "remote": self.clients.remote.as_ref().map(|(_, v)| v),
                        "update": self.update.as_ref().map(|u| &u.version),
                    }))
                } else {
                    Answer::No(
                        "protocol",
                        format!("this daemon speaks protocol {PROTOCOL}, not {protocol}"),
                    )
                });
            }
            // Opening resizes nothing: another window may be drawing these
            // agents at its own size.
            Call::Open { path: project, rows, cols, raw } => {
                self.clients.sizes.insert(client, (rows, cols));
                if raw {
                    self.clients.quiet.remove(&client);
                } else {
                    self.clients.quiet.insert(client);
                }
                let at = self.project_at(PathBuf::from(project));
                self.clients.watching.insert(client, at);
                // A window holds it now; `weft remote` opening it is not one.
                if !self.clients.named(client, "weft-remote") {
                    self.acted_in(at);
                }
                // An act routed to a harness with no pane yet still needs its
                // readiness, or it reads as "could not ask" rather than as a
                // missing pane.
                for harness in self.projects[at].routing.harnesses() {
                    if !self.projects[at].readiness.contains_key(&harness) {
                        self.look_at(at, &harness);
                    }
                }
                // Read now, so a call the window makes before its answer
                // sees the record.
                self.projects[at].ledger.refresh();
                // Which files an Eval here should skip, asked off the run
                // loop: clients are told once it is known.
                self.check_skip_on_open(at);
                self.resume_judges(at, client);
                self.clients.opening.insert(client);
                // RingFrame is asked, off the run loop, whether it is set up
                // here and whether an Ask could finish here; the window is
                // answered with the rest once it has said.
                self.projects[at].asking = true;
                let (tx, root) = (self.tx.clone(), self.projects[at].root.clone());
                std::thread::spawn(move || {
                    let (setup, gap) = set_up_and_gap(&root, None);
                    let project = at;
                    let _ = tx.send(Wake::Opened { client, call_id, project, raw, setup, gap });
                });
                return Ok(Answer::Later);
            }
            Call::Input { pane, bytes } => {
                self.clients.typed(client);
                if let Some(slot) = self.watched(client).and_then(|(_, p)| p.slot(pane)) {
                    slot.follow(client);
                    let _ = slot.pane.send(&bytes);
                }
                if let Some(at) = self.project_of(client) {
                    if !self.clients.named(client, "weft-remote") {
                        self.type_in_terminal(at, pane, &bytes);
                    }
                    self.answered(at, pane);
                    self.weave_typed_in(at, pane);
                }
            }
            Call::StartSession { harness, session, folder } => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                return Ok(self.session_start(at, &harness, session, folder));
            }
            Call::Session { pane, verb } => {
                self.clients.typed(client);
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                return Ok(self.session_verb(client, at, pane, verb));
            }
            Call::Say { pane, text } => {
                self.clients.typed(client);
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                if let Some(slot) = self.projects[at].slot(pane) {
                    slot.follow(client);
                }
                self.answered(at, pane);
                self.weave_typed_in(at, pane);
                return Ok(self.say(at, pane, text));
            }
            Call::StartAgent { harness, spec, session } => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                // A resume names a session the index holds, and runs that id
                // with the harness file's own resume line.
                let spec = match &session {
                    None => spec,
                    Some(id) => match self.resumable(at, &harness, id) {
                        Ok(spec) => spec,
                        Err(no) => return Ok(no),
                    },
                };
                self.acted_in(at);
                let started = self.spawn(client, at, &harness, &spec, session);
                // Asked when a pane starts, because that is when a person
                // would care.
                self.look_at(at, &harness);
                return Ok(match started {
                    Some(pane) => Answer::Ok(serde_json::json!({"pane": pane})),
                    None => Answer::No("not_started", format!("{spec} did not start")),
                });
            }
            Call::CloseAgent { pane } => {
                if let Some(at) = self.project_of(client) {
                    self.close(at, pane);
                }
            }
            Call::Resize { pane, rows, cols } => {
                self.clients.sizes.insert(client, (rows, cols));
                if let Some(slot) = self.watched(client).and_then(|(_, p)| p.slot(pane)) {
                    slot.wants.insert(client, (rows, cols));
                    slot.follow(client);
                }
                if let Some(at) = self.project_of(client)
                    && !self.clients.named(client, "weft-remote")
                {
                    self.resize_terminal(at, pane, (rows, cols));
                }
            }
            Call::Attach { pane, form } => return Ok(self.attach(client, pane, &form)),
            Call::Stage { pane, bytes, how, what, why } => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                let id = format!("pnd_{}", self.next_pending);
                self.next_pending += 1;
                let message = Out::Pending {
                    id: id.clone(),
                    pane,
                    what: what.clone(),
                    why: why.clone(),
                    payload: bytes.clone(),
                    sends: None,
                    go: None,
                };
                self.projects[at].waiting.push(Waiting {
                    id: id.clone(),
                    pane,
                    what,
                    why,
                    payload: bytes,
                    how,
                    sends: None,
                    compile: None,
                    eval: None,
                    stop: None,
                    go: None,
                    hidden: false,
                    job: None,
                    reads: None,
                });
                self.clients.broadcast(at, &message);
                return Ok(Answer::Ok(serde_json::json!({"pending": id})));
            }
            Call::Act { act, unit, pane, text, eval, start, draft } => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                if act.starts_with("weave.") {
                    let (unit, text) = (unit.as_deref(), text.as_deref());
                    return Ok(self.weave_act((client, call_id), at, &act, unit, text));
                }
                if act.starts_with("notice.") {
                    return Ok(self.notice_act(at, &act, pane));
                }
                let unit = unit.map(|u| self.recorded_as(at, &u));
                let on = On {
                    unit: unit.as_deref(),
                    pane,
                    text: text.as_deref(),
                    eval: eval.as_deref(),
                    start: start.as_deref(),
                    draft: draft.as_ref(),
                };
                return Ok(self.act((client, call_id), at, &act, on));
            }
            Call::Read { what, unit, pane, lines, before, after, q } => {
                // RingFrame's own reads need no project open.
                if matches!(what.as_str(), "rules" | "preview" | "profile") {
                    let at = self.project_of(client);
                    return Ok(self.ringframe_read((client, call_id), at, &what, &unit));
                }
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                if what == "history" {
                    let lines = lines.map_or(HISTORY_MAX, |n| n as usize).min(HISTORY_MAX);
                    return Ok(match pane.and_then(|p| self.projects[at].slot(p)) {
                        Some(slot) => {
                            Answer::Ok(serde_json::json!({"text": slot.pane.history(lines)}))
                        }
                        None => Answer::No("no_pane", "there is no such pane here".into()),
                    });
                }
                if what == "conversation" {
                    return Ok(self.conversation(at, pane, before, after));
                }
                if what == "file" {
                    return Ok(self.file_located(at, pane, &unit));
                }
                if what == "sessions" {
                    return Ok(self.earlier_sessions(at, after.as_deref(), q.as_deref()));
                }
                // The project's files, for the message field's `@`: listed
                // off the run loop.
                if what == "files" {
                    let (root, tx) = (self.projects[at].root.clone(), self.tx.clone());
                    std::thread::spawn(move || {
                        let files = crate::files::listed(&root);
                        let answer = Answer::Ok(serde_json::json!({"files": files}));
                        let _ = tx.send(Wake::Answer { client, call_id, answer });
                    });
                    return Ok(Answer::Later);
                }
                return Ok(self.read(client, call_id, (at, pane), &what, &unit));
            }
            Call::Setup { act, harness, path } => {
                // What is installed is the machine's: no project is needed.
                let to = self.project_of(client).map_or(Viewer::Client(client), Viewer::Project);
                return Ok(self.setup(to, (&act, &harness, &path), Some((client, call_id))));
            }
            Call::Available => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                // A harness not asked yet is asked now, off the loop: it is
                // offered once it says it is set up.
                let unasked: Vec<String> = {
                    let p = &self.projects[at];
                    p.harnesses
                        .iter()
                        .filter(|h| {
                            self.outside.on_path(&h.program) && !p.readiness.contains_key(&h.name)
                        })
                        .map(|h| h.name.clone())
                        .collect()
                };
                for name in unasked {
                    self.look_at(at, &name);
                }
                let p = &self.projects[at];
                let found = starts(self.outside.as_ref(), &p.harnesses, &p.readiness);
                return Ok(Answer::Ok(serde_json::json!({"starts": found})));
            }
            Call::Turbo { on } => {
                // Every project's `turbo` in `config.toml`, the only one;
                // every client is told, a device's tree among them. No
                // project need be open.
                let at = self.project_of(client);
                let key = ["turbo".to_string()];
                return Ok(
                    match self.change_config(at, "machine", &key, Some(&serde_json::json!(on))) {
                        Answer::Ok(_) => Answer::Ok(serde_json::json!({"turbo": on})),
                        other => other,
                    },
                );
            }
            Call::EvalCancel { work } => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                return Ok(self.cancel_marking(at, &work));
            }
            Call::SkipCheck => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                self.check_skip(at, Some((client, call_id)));
                return Ok(Answer::Later);
            }
            Call::Decisions => {
                // Read off the run loop: each pin's file is hashed again.
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                let (root, tx) = (self.projects[at].root.clone(), self.tx.clone());
                std::thread::spawn(move || {
                    let answer = match crate::ringframe::decisions(&root) {
                        Ok(d) => Answer::Ok(serde_json::to_value(d).unwrap_or_default()),
                        Err(crate::ringframe::Error::Refused { message, .. }) => {
                            Answer::No("decisions", message)
                        }
                    };
                    let _ = tx.send(Wake::Answer { client, call_id, answer });
                });
                return Ok(Answer::Later);
            }
            Call::SkipAdd { file, line } => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                return Ok(self.add_skip_line(
                    (client, call_id),
                    at,
                    weft_core::skip::Fix { file, line },
                ));
            }
            // With no project open, the machine's settings: a project's own
            // need it open.
            Call::ConfigGet => {
                return Ok(Answer::Ok(self.config_json(self.project_of(client))));
            }
            Call::ConfigSet { scope, key, value } => {
                let at = self.project_of(client);
                return Ok(self.set_config(client, call_id, at, scope, key, value));
            }
            Call::RemoteView { view } => {
                if !self.clients.named(client, "weft-remote") {
                    return Ok(Answer::No("not_remote", "only weft remote has a view".into()));
                }
                self.clients.remote = Some((client, view.clone()));
                self.remote_moved(&view);
                self.clients.broadcast_all(&Out::Remote { view });
                // Turned off before it first spoke: it was told nothing then.
                if !self.remote_wanted() {
                    let stop = Out::RemoteAct { act: serde_json::json!({"act": "stop"}) };
                    self.clients.send_to(client, &Line::Event(stop));
                }
            }
            Call::StartAtLogin { on, program, path } => {
                return Ok(self.turn_start_at_login(on, &program, &path));
            }
            Call::Remote { act } if matches!(act["act"].as_str(), Some("on" | "off")) => {
                return Ok(self.turn_remote(act["act"] == "on", (client, call_id)));
            }
            Call::Remote { act } => {
                let to = self.clients.remote.as_ref().map(|(c, _)| *c);
                match to.filter(|c| self.clients.sinks.contains_key(c)) {
                    Some(to) => self.clients.send_to(to, &Line::Event(Out::RemoteAct { act })),
                    None => {
                        return Ok(Answer::No("remote_off", "weft remote is not running".into()));
                    }
                }
            }
            Call::Resolve { pending, yes, to, start, mark } => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                // Taken, not read: whoever answers first answers for everyone,
                // and a second answer finds nothing to answer.
                let Some(i) = self.projects[at].waiting.iter().position(|w| w.id == pending) else {
                    return Ok(Answer::No("gone", "that was already answered".into()));
                };
                // Another agent, or a new one: the person's pick beside a send.
                let into = match (yes, to, start) {
                    (true, Some(pane), _)
                        if Some(pane) != Some(self.projects[at].waiting[i].pane) =>
                    {
                        match self.send_elsewhere(at, i, Into::Pane(pane)) {
                            Ok(into) => Some(into),
                            Err((code, why)) => return Ok(Answer::No(code, why)),
                        }
                    }
                    (true, None, Some(harness)) => {
                        match self.send_elsewhere(at, i, Into::Start(harness)) {
                            Ok(into) => Some(into),
                            Err((code, why)) => return Ok(Answer::No(code, why)),
                        }
                    }
                    _ => None,
                };
                // A Send is typed at once, whatever the agent's state; only
                // an agent Weft starts for it is waited for (`type_it`).
                let typed_into = typed_into(into.as_ref(), &self.projects[at].waiting[i]);
                let mut w = self.projects[at].waiting.remove(i);
                self.clients.broadcast(at, &Out::Resolved { id: pending, yes });
                if !yes {
                    return Ok(Answer::nothing());
                }
                let root = self.projects[at].root.clone();
                if let Some(debate) = w.eval.take() {
                    if mark {
                        let reads = w.reads.take();
                        return Ok(self.mark_then_eval((client, call_id), at, debate, reads));
                    }
                    return Ok(self.evaluate((client, call_id), at, debate));
                }
                if let Some(eval_id) = w.stop.take() {
                    return Ok(self.stop_eval((client, call_id), at, eval_id));
                }
                w.job = Some(self.send_job(client, call_id, at, &w, into.as_ref(), typed_into));
                // Send is the confirmation: the Ask is compiled as it was
                // shown, off the run loop, and its prompt is what is typed.
                if let Some(mut draft) = w.compile.take() {
                    // The session it is typed into, so the agent's own act on
                    // it is matched to it; a new agent has none yet.
                    let slot = typed_into.and_then(|pane| self.projects[at].slot(pane));
                    draft.session =
                        slot.and_then(|s| s.map.session.as_ref()).map(|b| b.session.clone());
                    let over = self.projects[at].ringframe.clone();
                    let tx = self.tx.clone();
                    let send = Box::new(Compiling { w, into });
                    std::thread::spawn(move || {
                        let compiled = crate::ringframe::compile(&root, &draft, over.as_deref())
                            .map(Some)
                            .map_err(|crate::ringframe::Error::Refused { message, .. }| message);
                        let project = at;
                        let _ =
                            tx.send(Wake::Compiled { client, call_id, project, send, compiled });
                    });
                    return Ok(Answer::Later);
                }
                let send = Compiling { w, into };
                return Ok(self.compiled((client, call_id), at, send, Ok(None)));
            }
            // A client leaving is not the session ending. That is the point.
            // What it is done with is when its connection ends (`left`).
            Call::Weave { pane, token, session, verb } => {
                return Ok(self.weave((client, call_id), pane, token, session, verb));
            }
            Call::Detach => {}
            Call::Update { version, program } => return Ok(self.update_to(version, program)),
            Call::Dismiss => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                let root = self.projects[at].root.clone();
                let weft_dir = self.config.parent().unwrap_or_else(|| Path::new("."));
                crate::state::remove_open_project(weft_dir, &root);
                self.acted_in(at);
                // Closed once the answer is sent: closing ends this client's
                // connection to it.
                self.dismissed = Some(at);
            }
            Call::Prepare => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                self.prepare(at);
            }
            Call::Shutdown => {
                // The person's stop: the next daemon opens nothing again.
                let weft_dir = self.config.parent().unwrap_or_else(|| Path::new("."));
                crate::state::sync_open_projects(weft_dir, &[]);
                return Ok(Answer::Done);
            }
        }
        Ok(Answer::nothing())
    }
}

/// Whether this daemon downloads Sense: only into Weft's own folder, the one
/// `weft --serve` serves. A daemon on another config, as a test's, downloads
/// nothing.
fn fetches_sense(config: &Path, own: &Path) -> bool {
    config == own
}

/// The harnesses Weft has a file for beside `config`, or those a test handed over, each at
/// the program the person said it is; and the files that could not be read.
fn harness_files_at(
    config: &Path,
    given: Option<&weft_core::harness::Harnesses>,
) -> (weft_core::harness::Harnesses, Vec<String>) {
    let (harnesses, unread) = match given {
        Some(h) => (h.clone(), Vec::new()),
        None => crate::harness::installed(&config.with_file_name("harnesses")),
    };
    let read = crate::routing::read_at(config, &harnesses);
    (harnesses.with_programs(|n| read.program(n).map(str::to_string)), unread)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::versions::tests::stage_sense_bundle as stage_sense_bundle_at;

    /// A route Sense did not pick is sent direct, and the record says the
    /// person chose it, not Sense.
    #[test]
    fn a_route_sense_did_not_pick_is_direct_and_the_person_s() {
        crate::ringframe::tests::fixture_home();
        let repo = crate::ringframe::tests::folder("draft-unsure", true);
        let unsure: weft_sense::AskAnswer = serde_json::from_value(serde_json::json!({
            "sense": "0.3.0",
            "route": {"pick": null, "p": {"direct": 0.3, "plan": 0.3, "goal": 0.2, "review": 0.2}},
            "task": {"on": ["implement"], "p": {"implement": 0.9}},
            "effects": {"on": ["read", "write"], "p": {"read": 0.9, "write": 0.9}},
            "result": "workspace_change",
            "rules": [],
        }))
        .unwrap();
        let words = ("claude-code".to_string(), "fix the typo".to_string(), None);
        let draft =
            ask_draft(&repo, None, words, (None, Some(unsure)), None, &|_, _| None).unwrap();
        assert_eq!(draft.route, "native_direct");
        assert_eq!(draft.sense.map(|s| s.route), Some(None), "Sense picked no route");
        let _ = std::fs::remove_dir_all(repo);
    }

    /// RingFrame's update installs a fab7 release's harness files: a harness
    /// set up after it runs the new files' commands, not those the project
    /// opened with.
    #[test]
    fn a_harness_set_up_after_ringframe_s_update_runs_the_release_s_harness_file() {
        let tmp = tempfile::tempdir().unwrap();
        let (weft_dir, proj_dir) = (tmp.path().join("weft"), tmp.path().join("proj"));
        let files = weft_dir.join("harnesses");
        std::fs::create_dir_all(&files).unwrap();
        std::fs::create_dir_all(&proj_dir).unwrap();
        let (sock, cfg) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
        std::fs::write(&cfg, "").unwrap();
        let fixture = include_str!("../../../weft-core/tests/fixtures/harnesses/antigravity.toml");
        let install = |word: &str| {
            let line = fixture.lines().find(|l| l.starts_with("install = ")).unwrap();
            fixture.replace(line, &format!("install = [\"plugin\", \"install\", \"{word}\"]"))
        };
        std::fs::write(files.join("antigravity.toml"), install("OLD")).unwrap();
        let world = crate::outside::Fixed::new()
            .answers("agy", &["plugin", "list"], 0, "[]")
            .with_sync(Ok(()))
            .sync_installs(&files.join("antigravity.toml"), &install("NEW"))
            .shared();
        let (sock_srv, cfg_srv) = (sock.clone(), cfg.clone());
        std::thread::spawn(move || {
            let _ = Session::serve_in(&sock_srv, &cfg_srv, None, world);
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !weft_proto::is_live(&sock) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let stream = UnixStream::connect(&sock).unwrap();
        let mut reader = Lines::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let mut call = |id: u64, call: Call| {
            weft_proto::send(&mut writer, &Line::Call { id, call }.encode()).unwrap();
        };
        call(1, Call::Hello { client: "test".into(), protocol: PROTOCOL });
        let path = proj_dir.display().to_string();
        call(2, Call::Open { path, rows: 24, cols: 80, raw: true });
        while !matches!(reader.next(), Ok(Some(Line::Result { id: 2, .. })) | Ok(None) | Err(_)) {}
        let run = |harness: &str| Call::Setup {
            act: "run".into(),
            harness: harness.into(),
            path: String::new(),
        };
        call(3, run("ringframe"));
        while !matches!(reader.next(), Ok(Some(Line::Result { id: 3, .. })) | Ok(None) | Err(_)) {}
        call(4, run("antigravity"));
        let mut ran = String::new();
        while std::time::Instant::now() < deadline {
            match reader.next() {
                Ok(Some(Line::Event(Out::Setup { view }))) => ran.push_str(&view.to_string()),
                Ok(Some(Line::Result { id: 4, .. })) | Ok(None) => break,
                _ => {}
            }
        }
        assert!(ran.contains("install NEW"), "the release's install ran: {ran}");
        assert!(!ran.contains("install OLD"), "not the one the project opened with: {ran}");
        let _ = UnixStream::connect(&sock).map(|mut s| {
            weft_proto::send(&mut s, &Line::Call { id: 1, call: Call::Shutdown }.encode())
        });
    }

    /// An app's plugin is the machine's: two setups of it asked at once run
    /// its install once, the second finding it in place when its turn comes,
    /// and what was done is told to every open project, asked or not.
    #[test]
    fn two_setups_asked_at_once_install_once_and_every_project_is_told() {
        let tmp = tempfile::tempdir().unwrap();
        let weft_dir = tmp.path().join("weft");
        let (one, two) = (tmp.path().join("one"), tmp.path().join("two"));
        for dir in [&weft_dir, &one, &two] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let (sock, cfg) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
        std::fs::write(&cfg, "").unwrap();
        let files = weft_dir.join("harnesses");
        std::fs::create_dir_all(&files).unwrap();
        let agy = include_str!("../../../weft-core/tests/fixtures/harnesses/antigravity.toml");
        std::fs::write(files.join("antigravity.toml"), agy).unwrap();
        let installed = r#"[{"name": "rf", "version": "0.8.1", "enabled": true}]"#;
        let world = crate::outside::Fixed::new()
            .becomes(
                "agy",
                (&["plugin", "install"], std::time::Duration::from_millis(300)),
                &["plugin", "list"],
                installed,
            )
            .answers("agy", &["plugin", "list"], 0, "[]")
            .with_release(Err("no release in this world".into()));
        let calls = world.calls();
        let (sock_srv, cfg_srv) = (sock.clone(), cfg.clone());
        std::thread::spawn(move || {
            let _ = Session::serve_in(&sock_srv, &cfg_srv, None, world.shared());
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !weft_proto::is_live(&sock) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let open = |dir: &Path| {
            let stream = UnixStream::connect(&sock).unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_millis(200))).unwrap();
            let mut reader = Lines::new(stream.try_clone().unwrap());
            let mut writer = stream;
            for (id, call) in [
                (1, Call::Hello { client: "test".into(), protocol: PROTOCOL }),
                (2, Call::Open { path: dir.display().to_string(), rows: 24, cols: 80, raw: true }),
            ] {
                weft_proto::send(&mut writer, &Line::Call { id, call }.encode()).unwrap();
            }
            while std::time::Instant::now() < deadline
                && !matches!(reader.next(), Ok(Some(Line::Result { id: 2, .. })))
            {}
            {}
            (reader, writer)
        };
        let (mut asking, mut writer) = open(&one);
        let (mut other, _kept) = open(&two);
        for id in [3, 4] {
            let call = Call::Setup {
                act: "run".into(),
                harness: "antigravity".into(),
                path: String::new(),
            };
            weft_proto::send(&mut writer, &Line::Call { id, call }.encode()).unwrap();
        }
        let mut answered = 0;
        while answered < 2 && std::time::Instant::now() < deadline {
            if let Ok(Some(Line::Result { id: 3 | 4, .. })) = asking.next() {
                answered += 1
            }
        }
        assert_eq!(answered, 2, "both asked are answered");
        let installs = |c: &Vec<String>| c.iter().filter(|c| c.contains("plugin install")).count();
        let made = calls.lock().unwrap().clone();
        assert_eq!(installs(&made), 1, "{made:?}");
        let mut told = false;
        while !told && std::time::Instant::now() < deadline {
            if let Ok(Some(Line::Event(Out::Setup { view }))) = other.next() {
                told = view.to_string().contains("antigravity")
            }
        }
        assert!(told, "the project that did not ask is told");
        let _ = UnixStream::connect(&sock).map(|mut s| {
            weft_proto::send(&mut s, &Line::Call { id: 1, call: Call::Shutdown }.encode())
        });
    }

    /// Updates' rows send only acts the daemon knows: RingFrame's row syncs
    /// its configuration; Weft's has none, since Weft is the person's to update.
    #[test]
    fn ringframe_s_row_syncs_and_weft_s_row_has_no_act() {
        let tmp = tempfile::tempdir().unwrap();
        let (weft_dir, proj_dir) = (tmp.path().join("weft"), tmp.path().join("proj"));
        std::fs::create_dir_all(&weft_dir).unwrap();
        std::fs::create_dir_all(&proj_dir).unwrap();
        let (sock, cfg) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
        std::fs::write(&cfg, "").unwrap();
        let world = crate::outside::Fixed::new()
            .with_sync(Err("the sync ran".into()))
            .with_release(Err("no release in this world".into()))
            .shared();
        let harnesses = weft_core::harness::fixture::harnesses();
        let (sock_srv, cfg_srv) = (sock.clone(), cfg.clone());
        std::thread::spawn(move || {
            let _ = Session::serve_in(&sock_srv, &cfg_srv, Some(harnesses), world);
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !weft_proto::is_live(&sock) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let stream = UnixStream::connect(&sock).unwrap();
        let mut reader = Lines::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let mut call = |id: u64, call: Call| {
            weft_proto::send(&mut writer, &Line::Call { id, call }.encode()).unwrap();
        };
        call(1, Call::Hello { client: "test".into(), protocol: PROTOCOL });
        let path = proj_dir.display().to_string();
        call(2, Call::Open { path, rows: 24, cols: 80, raw: true });
        // A Setup's view goes to the project's clients: one is, once its Open
        // is answered.
        while !matches!(reader.next(), Ok(Some(Line::Result { id: 2, .. })) | Ok(None) | Err(_)) {}
        let run = |harness: &str| Call::Setup {
            act: "run".into(),
            harness: harness.into(),
            path: String::new(),
        };
        call(3, run("weft"));
        call(4, run("ringframe"));

        // RingFrame's step is answered only once it has ended: after the view
        // that says what the sync came to, and nothing of it after.
        let (mut refused, mut synced, mut answered) = (None, false, None);
        let mut after = 0;
        while std::time::Instant::now() < deadline && (refused.is_none() || answered.is_none()) {
            match reader.next() {
                Ok(Some(Line::Error { id: 3, code, .. })) => refused = Some(code),
                Ok(Some(Line::Result { id: 4, .. })) => answered = Some(synced),
                Ok(Some(Line::Event(Out::Setup { view }))) => {
                    if answered.is_some() {
                        after += 1;
                    }
                    if view["note"].as_str().is_some_and(|n| n.contains("the sync ran")) {
                        synced = true;
                    }
                }
                Ok(None) => break,
                _ => {}
            }
        }
        assert_eq!(refused.as_deref(), Some("unknown_harness"), "Weft's row has no act");
        assert!(synced, "RingFrame's row ran its configuration sync");
        assert_eq!(answered, Some(true), "answered once the sync had ended, not when asked");
        assert_eq!(after, 0, "nothing of the step comes after its answer");
        let _ = UnixStream::connect(&sock).map(|mut s| {
            weft_proto::send(&mut s, &Line::Call { id: 1, call: Call::Shutdown }.encode())
        });
    }

    /// The machine's name is the system's until set; set, every answer says
    /// it, and emptied or set to the system's own again, the file forgets it.
    #[test]
    fn the_machine_s_name_is_the_system_s_until_set_and_kept_only_while_it_differs() {
        let tmp = tempfile::tempdir().unwrap();
        let (weft_dir, proj_dir) = (tmp.path().join("weft"), tmp.path().join("proj"));
        std::fs::create_dir_all(&weft_dir).unwrap();
        std::fs::create_dir_all(&proj_dir).unwrap();
        let (sock, cfg) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
        std::fs::write(&cfg, "").unwrap();
        let world = crate::outside::Fixed::new()
            .with_release(Err("no release in this world".into()))
            .shared();
        let harnesses = weft_core::harness::fixture::harnesses();
        let (sock_srv, cfg_srv) = (sock.clone(), cfg.clone());
        std::thread::spawn(move || {
            let _ = Session::serve_in(&sock_srv, &cfg_srv, Some(harnesses), world);
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !weft_proto::is_live(&sock) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let stream = UnixStream::connect(&sock).unwrap();
        let mut reader = Lines::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let mut ask = |id: u64, call: Call| {
            weft_proto::send(&mut writer, &Line::Call { id, call }.encode()).unwrap();
            loop {
                match reader.next() {
                    Ok(Some(Line::Result { id: got, result })) if got == id => return Ok(result),
                    Ok(Some(Line::Error { id: got, message, .. })) if got == id => {
                        return Err(message);
                    }
                    Ok(Some(_)) => {}
                    other => panic!("no answer to {id}: {other:?}"),
                }
            }
        };
        let system = crate::machine::system_name();
        let hello = ask(1, Call::Hello { client: "test".into(), protocol: PROTOCOL }).unwrap();
        assert_eq!(
            (hello["name"].as_str(), hello["system_name"].as_str()),
            (Some(&*system), Some(&*system))
        );
        let path = proj_dir.display().to_string();
        ask(2, Call::Open { path, rows: 24, cols: 80, raw: true }).unwrap();
        let set = |value: Option<serde_json::Value>| Call::ConfigSet {
            scope: "machine".into(),
            key: vec!["name".into()],
            value,
        };

        let said = ask(3, set(Some(serde_json::json!("  Studio  ")))).unwrap();
        assert_eq!(said["effective"]["name"], "Studio");
        assert!(std::fs::read_to_string(&cfg).unwrap().contains("name = \"Studio\""));
        let hello = ask(4, Call::Hello { client: "test".into(), protocol: PROTOCOL }).unwrap();
        assert_eq!(hello["name"], "Studio", "{hello}");

        for (id, value) in [(5, serde_json::json!("")), (7, serde_json::json!(system))] {
            ask(id, set(Some(serde_json::json!("Studio")))).unwrap();
            let said = ask(id + 1, set(Some(value))).unwrap();
            assert_eq!(said["effective"]["name"], system.as_str());
            assert!(!std::fs::read_to_string(&cfg).unwrap().contains("name"), "the key went");
        }
        let refused = ask(
            9,
            Call::ConfigSet {
                scope: "project".into(),
                key: vec!["name".into()],
                value: Some(serde_json::json!("Mine")),
            },
        );
        assert!(refused.is_err(), "the name is the machine's");
        assert!(ask(10, set(Some(serde_json::json!(7)))).is_err(), "a name is words");
        let _ = UnixStream::connect(&sock).map(|mut s| {
            weft_proto::send(&mut s, &Line::Call { id: 1, call: Call::Shutdown }.encode())
        });
    }

    /// Updates answers a client with no project open, from Weft's own
    /// harness files: what is installed is the machine's, not a project's.
    #[test]
    fn updates_answers_with_no_project_open() {
        let tmp = tempfile::tempdir().unwrap();
        let weft_dir = tmp.path().join("weft");
        std::fs::create_dir_all(&weft_dir).unwrap();
        let (sock, cfg) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
        std::fs::write(&cfg, "").unwrap();
        let world = crate::outside::Fixed::new()
            .with_release(Err("no release in this world".into()))
            .shared();
        let harnesses = weft_core::harness::fixture::harnesses();
        let titles: Vec<String> = harnesses.iter().map(|h| h.title.clone()).collect();
        let (sock_srv, cfg_srv) = (sock.clone(), cfg.clone());
        std::thread::spawn(move || {
            let _ = Session::serve_in(&sock_srv, &cfg_srv, Some(harnesses), world);
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !weft_proto::is_live(&sock) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let stream = UnixStream::connect(&sock).unwrap();
        let mut reader = Lines::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let mut call = |id: u64, call: Call| {
            weft_proto::send(&mut writer, &Line::Call { id, call }.encode()).unwrap();
        };
        call(1, Call::Hello { client: "test".into(), protocol: PROTOCOL });
        call(2, Call::Setup { act: "look".into(), harness: String::new(), path: String::new() });

        let (mut refused, mut rows) = (None, Vec::new());
        while std::time::Instant::now() < deadline && refused.is_none() && rows.is_empty() {
            match reader.next() {
                Ok(Some(Line::Error { id: 2, code, .. })) => refused = Some(code),
                Ok(Some(Line::Event(Out::Setup { view }))) => {
                    rows = view["rows"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|r| r["title"].as_str().map(str::to_string))
                        .collect();
                }
                Ok(None) => break,
                _ => {}
            }
        }
        assert_eq!(refused, None, "no project is needed");
        assert_eq!(rows, titles, "every harness Weft has a file for");
        let _ = UnixStream::connect(&sock).map(|mut s| {
            weft_proto::send(&mut s, &Line::Call { id: 1, call: Call::Shutdown }.encode())
        });
    }

    /// Settings answer a window with no project open: the machine's harness
    /// files, its settings, a machine setting changed, and RingFrame's own
    /// reads; only a project's own setting needs one open.
    #[test]
    fn settings_answer_with_no_project_open() {
        let tmp = tempfile::tempdir().unwrap();
        let weft_dir = tmp.path().join("weft");
        std::fs::create_dir_all(&weft_dir).unwrap();
        let (sock, cfg) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
        std::fs::write(&cfg, "").unwrap();
        let world = crate::outside::Fixed::new()
            .with_release(Err("no release in this world".into()))
            .shared();
        let harnesses = weft_core::harness::fixture::harnesses();
        let names: Vec<String> = harnesses.iter().map(|h| h.name.clone()).collect();
        let (sock_srv, cfg_srv) = (sock.clone(), cfg.clone());
        std::thread::spawn(move || {
            let _ = Session::serve_in(&sock_srv, &cfg_srv, Some(harnesses), world);
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !weft_proto::is_live(&sock) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let stream = UnixStream::connect(&sock).unwrap();
        let mut reader = Lines::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let mut ask = |id: u64, call: Call| {
            weft_proto::send(&mut writer, &Line::Call { id, call }.encode()).unwrap();
            loop {
                match reader.next() {
                    Ok(Some(Line::Result { id: got, result })) if got == id => return Ok(result),
                    Ok(Some(Line::Error { id: got, code, .. })) if got == id => return Err(code),
                    Ok(Some(_)) => {}
                    other => panic!("no answer to {id}: {other:?}"),
                }
            }
        };
        let hello = ask(1, Call::Hello { client: "test".into(), protocol: PROTOCOL }).unwrap();
        let said: Vec<&str> = hello["harnesses"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|h| h["name"].as_str())
            .collect();
        assert_eq!(said, names, "the machine's harness files");

        let config = ask(2, Call::ConfigGet).unwrap();
        assert_eq!(config["project"], serde_json::Value::Null);
        assert_eq!(config["effective"]["turbo"], false);
        let set = Call::ConfigSet {
            scope: "machine".into(),
            key: vec!["turbo".into()],
            value: Some(serde_json::json!(true)),
        };
        let config = ask(3, set).unwrap();
        assert_eq!(config["effective"]["turbo"], true);
        assert!(std::fs::read_to_string(&cfg).unwrap().contains("turbo = true"));
        let own = Call::ConfigSet {
            scope: "project".into(),
            key: vec!["export".into()],
            value: Some(serde_json::json!(true)),
        };
        assert_eq!(ask(4, own), Err("no_project".to_string()), "a project's own needs it open");

        let read = |what: &str, unit: &str| Call::Read {
            what: what.into(),
            unit: unit.into(),
            pane: None,
            lines: None,
            before: None,
            after: None,
            q: None,
        };
        // RingFrame answers, or refuses in its own words: never for want of a project.
        for (id, (what, unit)) in [
            (5, ("rules", "machine")),
            (6, ("profile", "claude-code")),
            (7, ("preview", "claude-code|goal|implement")),
        ] {
            assert_ne!(ask(id, read(what, unit)).err().as_deref(), Some("no_project"), "{what}");
        }
        assert_eq!(ask(8, read("rules", "project")).err().as_deref(), Some("no_project"));
        let _ = UnixStream::connect(&sock).map(|mut s| {
            weft_proto::send(&mut s, &Line::Call { id: 1, call: Call::Shutdown }.encode())
        });
    }

    #[test]
    fn sense_is_fetched_only_into_wefts_own_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let own = tmp.path().join(".fab7/weft/config.toml");
        let elsewhere = tmp.path().join("scratch/config.toml");
        assert!(fetches_sense(&own, &own));
        assert!(!fetches_sense(&elsewhere, &own));
    }

    #[test]
    fn hot_reloading_sense_bundle_in_weftd_keeps_running_panes_alive() {
        let tmp = tempfile::tempdir().unwrap();
        let weft_dir = tmp.path().join("weft");
        let proj_dir = tmp.path().join("proj");
        std::fs::create_dir_all(&weft_dir).unwrap();
        std::fs::create_dir_all(&proj_dir).unwrap();

        let v1_src = tmp.path().join("sense_0.1.0");
        let v2_src = tmp.path().join("sense_0.2.0");
        stage_sense_bundle_at(&v1_src, "0.1.0");
        stage_sense_bundle_at(&v2_src, "0.2.0");
        crate::versions::install_sense_bundle(&weft_dir, &v1_src).unwrap();

        let sock = weft_dir.join("weft.sock");
        let cfg = weft_dir.join("config.toml");
        std::fs::write(&cfg, "").unwrap();

        let harnesses = weft_core::harness::fixture::harnesses();
        let sock_srv = sock.clone();
        let cfg_srv = cfg.clone();
        // A world of its own: the release questions the setup view asks are
        // answered here, never by the network.
        let world = crate::outside::Fixed::new()
            .with_release(Ok(serde_json::json!({"tag_name": "v0.5.0"})))
            .with_weft(Some("0.5.0"))
            .shared();
        let srv = std::thread::spawn(move || {
            let _ = Session::serve_in(&sock_srv, &cfg_srv, Some(harnesses), world);
        });

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !weft_proto::is_live(&sock) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        let stream = UnixStream::connect(&sock).unwrap();
        let mut reader = Lines::new(stream.try_clone().unwrap());
        let mut writer = stream;

        weft_proto::send(
            &mut writer,
            &Line::Call { id: 1, call: Call::Hello { client: "test".into(), protocol: PROTOCOL } }
                .encode(),
        )
        .unwrap();
        let _ = reader.next().unwrap();

        weft_proto::send(
            &mut writer,
            &Line::Call {
                id: 2,
                call: Call::Open {
                    path: proj_dir.display().to_string(),
                    rows: 24,
                    cols: 80,
                    raw: true,
                },
            }
            .encode(),
        )
        .unwrap();
        let _ = reader.next().unwrap();

        // Verify state.json and projects.json were atomically written on project open
        let saved_state = crate::state::load(&weft_dir);
        assert_eq!(saved_state.open_projects, vec![proj_dir.clone()]);

        // Start a persistent shell pane and print its PID before Sense hot-reload
        weft_proto::send(
            &mut writer,
            &Line::Call {
                id: 3,
                call: Call::StartAgent {
                    harness: "claude-code".into(),
                    spec: "/bin/sh".into(),
                    session: None,
                },
            }
            .encode(),
        )
        .unwrap();
        let mut pane_id = None;
        while std::time::Instant::now() < deadline {
            if let Ok(Some(Line::Result { id: 3, result })) = reader.next() {
                pane_id = result["pane"].as_u64().map(|n| n as u32);
                break;
            }
        }
        let pane_id = pane_id.expect("started pane");
        weft_proto::send(
            &mut writer,
            &Line::Call {
                id: 4,
                call: Call::Input { pane: pane_id, bytes: b"echo PID_BEFORE=$$\n".to_vec() },
            }
            .encode(),
        )
        .unwrap();

        // Trigger Sense bundle hot-reload to 0.2.0 via Call::Setup
        weft_proto::send(
            &mut writer,
            &Line::Call {
                id: 5,
                call: Call::Setup {
                    act: "sense".into(),
                    harness: "sense".into(),
                    path: v2_src.display().to_string(),
                },
            }
            .encode(),
        )
        .unwrap();

        // Two Sense graphs are built in turn, the start's and this one: a
        // slow runner takes seconds over each.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let mut updated_to_v2 = false;
        while std::time::Instant::now() < deadline {
            if let Ok(Some(Line::Event(Out::Setup { view }))) = reader.next()
                && view["sense"].as_str().is_some_and(|s| s.contains("0.2.0"))
            {
                updated_to_v2 = true;
                break;
            }
        }
        assert!(updated_to_v2, "weftd hot-reloaded Sense 0.2.0 in place");
        assert_eq!(crate::versions::sense_version(&weft_dir).as_deref(), Some("0.2.0"));

        // Verify the running pane was never restarted and still has the exact same shell PID
        weft_proto::send(
            &mut writer,
            &Line::Call {
                id: 6,
                call: Call::Input { pane: pane_id, bytes: b"echo PID_AFTER=$$\n".to_vec() },
            }
            .encode(),
        )
        .unwrap();

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut pid_before = None;
        let mut pid_after = None;
        while std::time::Instant::now() < deadline && (pid_before.is_none() || pid_after.is_none())
        {
            std::thread::sleep(std::time::Duration::from_millis(20));
            weft_proto::send(
                &mut writer,
                &Line::Call {
                    id: 7,
                    call: Call::Read {
                        what: "history".into(),
                        unit: String::new(),
                        pane: Some(pane_id),
                        lines: Some(50),
                        before: None,
                        after: None,
                        q: None,
                    },
                }
                .encode(),
            )
            .unwrap();
            while let Ok(Some(line)) = reader.next() {
                if let Line::Result { id: 7, result } = line {
                    let hist = result["text"].as_str().unwrap_or_default();
                    for l in hist.lines() {
                        // After a prompt, when it was typed before the shell drew one.
                        if let Some((_, rest)) = l.split_once("PID_BEFORE=")
                            && rest.chars().all(|c| c.is_ascii_digit())
                            && !rest.is_empty()
                        {
                            pid_before = Some(rest.to_string());
                        }
                        if let Some((_, rest)) = l.split_once("PID_AFTER=")
                            && rest.chars().all(|c| c.is_ascii_digit())
                            && !rest.is_empty()
                        {
                            pid_after = Some(rest.to_string());
                        }
                    }
                    break;
                }
            }
        }
        assert!(pid_before.is_some(), "pane printed PID before hot-reload");
        assert_eq!(pid_before, pid_after, "pane PID unchanged across Sense hot-reload");

        weft_proto::send(&mut writer, &Line::Call { id: 8, call: Call::Shutdown }.encode())
            .unwrap();
        let _ = srv.join();
    }

    #[test]
    fn a_hook_decides_a_panes_turn_and_sense_reads_only_an_unhooked_one() {
        let dir = tempfile::tempdir().unwrap();
        let weft_dir = dir.path().join(".fab7/weft");
        std::fs::create_dir_all(&weft_dir).unwrap();
        let socket = weft_dir.join("weft.sock");
        let config = weft_dir.join("config.toml");
        std::fs::write(&config, "").unwrap();
        let project = dir.path().join("proj");
        std::fs::create_dir_all(&project).unwrap();

        let bundle = dir.path().join("bundle");
        stage_sense_bundle_at(&bundle, crate::versions::tests::TESTED);
        crate::versions::install_sense_bundle(&weft_dir, &bundle).unwrap();

        let harnesses = weft_core::harness::fixture::harnesses();
        let srv_sock = socket.clone();
        let srv_cfg = config.clone();
        let srv = std::thread::spawn(move || {
            let _ = Session::serve_with(&srv_sock, &srv_cfg, Some(harnesses));
        });

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !weft_proto::is_live(&socket) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        let stream = UnixStream::connect(&socket).unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let mut reader = Lines::new(stream.try_clone().unwrap());
        let mut writer = stream;

        fn call(
            writer: &mut UnixStream,
            reader: &mut Lines<UnixStream>,
            id: u64,
            c: Call,
        ) -> (serde_json::Value, Vec<Out>) {
            weft_proto::send(writer, &Line::Call { id, call: c }.encode()).unwrap();
            let mut events = Vec::new();
            while let Ok(Some(line)) = reader.next() {
                match line {
                    Line::Result { id: rid, result } if rid == id => return (result, events),
                    Line::Event(ev) => events.push(ev),
                    _ => {}
                }
            }
            panic!("did not receive Result for call {id}");
        }

        call(
            &mut writer,
            &mut reader,
            1,
            Call::Hello { client: "weft-desktop".into(), protocol: PROTOCOL },
        );
        call(
            &mut writer,
            &mut reader,
            2,
            Call::Open { path: project.display().to_string(), rows: 40, cols: 120, raw: true },
        );

        // 1. An Antigravity pane no hook has spoken for yet shows a permission prompt: Sense
        // reads it as waiting for the person.
        let token_file = dir.path().join("agy.token");
        let agy_script = dir.path().join("agy-mock.sh");
        std::fs::write(
            &agy_script,
            format!(
                "#!/bin/sh\nstty raw -echo 2>/dev/null || true\nprintf '%s' \"$WEFT_PANE_TOKEN\" > '{}'\nexec /bin/cat\n",
                token_file.display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&agy_script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        let (res, _) = call(
            &mut writer,
            &mut reader,
            3,
            Call::StartAgent {
                harness: "antigravity".into(),
                spec: agy_script.display().to_string(),
                session: None,
            },
        );
        let agy_pane = res["pane"].as_u64().unwrap() as u32;

        while !token_file.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let agy_token = std::fs::read_to_string(&token_file).unwrap();

        let perm_prompt = concat!(
            "\x1b[2J\x1b[H",
            "◈ Propose command: rm -f /tmp/hostlab-perm-probe && touch /tmp/hostlab-perm-probe\r\n",
            "  Allow execution of this command?\r\n",
            "  ❯ 1. Yes, run command\r\n",
            "    2. Always allow in this workspace\r\n",
            "    3. No, cancel (Esc)\r\n"
        );
        call(
            &mut writer,
            &mut reader,
            4,
            Call::Input { pane: agy_pane, bytes: perm_prompt.as_bytes().to_vec() },
        );

        let mut saw_waiting = false;
        let wait_until = std::time::Instant::now() + std::time::Duration::from_secs(40);
        while std::time::Instant::now() < wait_until && !saw_waiting {
            if let Ok(Some(Line::Event(Out::Agents { panes, .. }))) = reader.next()
                && panes.first().copied().flatten() == Some(Turn::Waiting)
            {
                saw_waiting = true;
            }
        }
        assert!(saw_waiting, "a permission prompt on a pane no hook spoke for reads as waiting");

        // Its hook then says working: the hook decides, whatever the screen shows.
        weft_proto::send(
            &mut writer,
            &Line::Event(Out::Signal(Box::new(weft_core::signal::Sent {
                pane: Some(agy_pane),
                token: Some(agy_token.clone()),
                harness: "antigravity".into(),
                session: "s-agy-1".into(),
                state: Some("working".into()),
                ..Default::default()
            })))
            .encode(),
        )
        .unwrap();
        let mut saw_working = false;
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < until && !saw_working {
            if let Ok(Some(Line::Event(Out::Agents { panes, .. }))) = reader.next()
                && panes.first().copied().flatten() == Some(Turn::Working)
            {
                saw_working = true;
            }
        }
        assert!(saw_working, "the hook's working stands over the prompt Sense read");

        // 2. A Claude Code pane whose screen reads as still working gets its Stop hook: its turn
        // has ended, as the hook says.
        let claude_token_file = dir.path().join("claude.token");
        let claude_script = dir.path().join("claude-mock.sh");
        std::fs::write(
            &claude_script,
            format!(
                "#!/bin/sh\nstty raw -echo 2>/dev/null || true\nprintf '%s' \"$WEFT_PANE_TOKEN\" > '{}'\nexec /bin/cat\n",
                claude_token_file.display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&claude_script, std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }

        let (res2, _) = call(
            &mut writer,
            &mut reader,
            5,
            Call::StartAgent {
                harness: "claude-code".into(),
                spec: claude_script.display().to_string(),
                session: None,
            },
        );
        let claude_pane = res2["pane"].as_u64().unwrap() as u32;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !claude_token_file.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let claude_token = std::fs::read_to_string(&claude_token_file).unwrap();

        let post_hook_screen = concat!(
            "\x1b[2J\x1b[38;1H",
            "● Done.\r\n",
            "◦ Verifying goal completion with judge… (12s · esc to interrupt)\r\n",
            "❯ "
        );
        call(
            &mut writer,
            &mut reader,
            6,
            Call::Input { pane: claude_pane, bytes: post_hook_screen.as_bytes().to_vec() },
        );
        std::thread::sleep(std::time::Duration::from_millis(200));

        weft_proto::send(
            &mut writer,
            &Line::Event(Out::Signal(Box::new(weft_core::signal::Sent {
                pane: Some(claude_pane),
                token: Some(claude_token),
                harness: "claude-code".into(),
                session: "s-claude-1".into(),
                state: Some("turn_ended".into()),
                ..Default::default()
            })))
            .encode(),
        )
        .unwrap();

        let mut ended_at = None;
        let mut working_after = false;
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < until {
            if let Ok(Some(Line::Event(Out::Agents { panes, .. }))) = reader.next() {
                match panes.get(claude_pane as usize).copied().flatten() {
                    Some(Turn::TurnEnded) => {
                        ended_at = ended_at.or(Some(std::time::Instant::now()))
                    }
                    Some(Turn::Working) if ended_at.is_some() => working_after = true,
                    _ => {}
                }
            }
        }
        assert!(ended_at.is_some(), "the Stop hook ends the turn");
        assert!(!working_after, "a screen Sense reads as working never takes it back");

        weft_proto::send(&mut writer, &Line::Call { id: 99, call: Call::Shutdown }.encode())
            .unwrap();
        let _ = srv.join();
    }

    /// A harness that never draws: its blank pane is not ready, until it has
    /// stayed blank and still for five seconds.
    #[test]
    fn a_blank_pane_reads_as_ready_once_still_for_five_seconds() {
        let dir = tempfile::tempdir().unwrap();
        let weft_dir = dir.path().join(".fab7/weft");
        std::fs::create_dir_all(&weft_dir).unwrap();
        let (socket, config) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
        std::fs::write(&config, "").unwrap();
        let project = dir.path().join("proj");
        std::fs::create_dir_all(&project).unwrap();
        let bundle = dir.path().join("bundle");
        stage_sense_bundle_at(&bundle, crate::versions::tests::TESTED);
        crate::versions::install_sense_bundle(&weft_dir, &bundle).unwrap();
        let harnesses = weft_core::harness::fixture::harnesses();
        let (srv_sock, srv_cfg) = (socket.clone(), config.clone());
        let srv = std::thread::spawn(move || {
            let _ = Session::serve_with(&srv_sock, &srv_cfg, Some(harnesses));
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !weft_proto::is_live(&socket) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let stream = UnixStream::connect(&socket).unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_millis(200))).unwrap();
        let mut reader = Lines::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let mut call = |id: u64, c: Call| {
            weft_proto::send(&mut writer, &Line::Call { id, call: c }.encode()).unwrap();
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while std::time::Instant::now() < until {
                if let Ok(Some(Line::Result { id: rid, result })) = reader.next()
                    && rid == id
                {
                    return result;
                }
            }
            panic!("no result for call {id}");
        };
        call(1, Call::Hello { client: "weft-desktop".into(), protocol: PROTOCOL });
        let path = project.display().to_string();
        call(2, Call::Open { path, rows: 40, cols: 120, raw: true });
        let script = dir.path().join("blank.sh");
        std::fs::write(&script, "#!/bin/sh\nstty raw -echo 2>/dev/null || true\nexec /bin/cat\n")
            .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let started = std::time::Instant::now();
        let spec = script.display().to_string();
        call(3, Call::StartAgent { harness: "claude-code".into(), spec, session: None });

        let mut ready_at = None;
        while ready_at.is_none() && started.elapsed() < std::time::Duration::from_secs(20) {
            if let Ok(Some(Line::Event(Out::Agents { panes, .. }))) = reader.next()
                && panes.first().copied().flatten() == Some(Turn::Ready)
            {
                ready_at = Some(started.elapsed());
            }
        }
        let ready_at = ready_at.expect("a blank, still pane reads as ready");
        assert!(ready_at >= std::time::Duration::from_secs(5), "not before: {ready_at:?}");

        weft_proto::send(&mut writer, &Line::Call { id: 99, call: Call::Shutdown }.encode())
            .unwrap();
        let _ = srv.join();
    }
    /// A reading for words since changed may finish after the newest: the
    /// answer each Send was shown is still found by its words.
    #[test]
    fn sense_s_answer_for_the_newest_words_survives_a_later_one_for_older_words() {
        let last = LastSensed::default();
        let answer = |v: &str| weft_sense::AskAnswer {
            sense: v.into(),
            route: weft_sense::ask::RouteAnswer { pick: None, p: Default::default() },
            task: weft_sense::ask::ClassesOn { on: vec![], p: Default::default() },
            effects: weft_sense::ask::ClassesOn { on: vec![], p: Default::default() },
            result: String::new(),
            rules: vec![],
            unticked: vec![],
        };
        let key = |w: &str| ("codex".to_string(), w.to_string());
        remember(&last, key("fix the login"), Some(answer("new")));
        remember(&last, key("fix the"), Some(answer("old")));
        let found = |w| sensed_for(&last, ("codex", w)).map(|a| a.sense);
        assert_eq!(found("fix the login").as_deref(), Some("new"));
        assert_eq!(found("fix the").as_deref(), Some("old"));
        remember(&last, key("fix the"), None);
        assert_eq!(found("fix the"), None, "no answer for those words now");
        for i in 0..SENSED_KEPT {
            remember(&last, key(&i.to_string()), Some(answer("more")));
        }
        assert_eq!(found("fix the login"), None, "the oldest go");
    }

    /// On the pinned bundle the sheet reads in two stages: Sense's heads at
    /// once, with no rule proposed, then the plan and the rules.
    #[test]
    fn the_ask_sheet_reads_sense_heads_first_then_the_rules() {
        let dir = tempfile::tempdir().unwrap();
        let weft_dir = dir.path().join(".fab7/weft");
        std::fs::create_dir_all(&weft_dir).unwrap();
        let (socket, config) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
        std::fs::write(&config, "").unwrap();
        crate::ringframe::tests::fixture_home();
        let project = crate::ringframe::tests::folder("sheet-stages", true);
        let bundle = dir.path().join("bundle");
        stage_sense_bundle_at(&bundle, crate::versions::tests::TESTED);
        crate::versions::install_sense_bundle(&weft_dir, &bundle).unwrap();
        let harnesses = weft_core::harness::fixture::harnesses();
        let (srv_sock, srv_cfg) = (socket.clone(), config.clone());
        std::thread::spawn(move || {
            let _ = Session::serve_with(&srv_sock, &srv_cfg, Some(harnesses));
        });
        while !weft_proto::is_live(&socket) {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let stream = UnixStream::connect(&socket).unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
        let mut reader = Lines::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let mut id = 0;
        let mut call = |c: Call| {
            id += 1;
            weft_proto::send(&mut writer, &Line::Call { id, call: c }.encode()).unwrap();
            while let Ok(Some(line)) = reader.next() {
                match line {
                    Line::Result { id: r, result } if r == id => return Ok(result),
                    Line::Error { id: r, message, .. } if r == id => return Err(message),
                    _ => {}
                }
            }
            panic!("no answer to call {id}");
        };
        call(Call::Hello { client: "weft-desktop".into(), protocol: PROTOCOL }).unwrap();
        let path = project.display().to_string();
        call(Call::Open { path, rows: 40, cols: 120, raw: true }).unwrap();
        let read = |stage: &str| Call::Read {
            what: "ask".into(),
            unit: serde_json::json!({"harness": "claude-code", "words": "Fix the login bug.",
                                     "stage": stage})
            .to_string(),
            pane: None,
            lines: None,
            before: None,
            after: None,
            q: None,
        };
        // Sense loads in the background once weftd starts.
        let started = std::time::Instant::now();
        let heads = loop {
            let heads = call(read("heads")).unwrap();
            if heads["senses"] == true || started.elapsed().as_secs() > 20 {
                break heads;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        };
        assert_eq!((&heads["stage"], &heads["senses"]), (&"heads".into(), &true.into()));
        assert!(heads["route"].is_string() && heads["sense"]["route"].is_object(), "{heads}");
        assert_eq!(heads["proposed"], serde_json::Value::Null, "no rule proposed yet");
        let full = call(read("full")).unwrap();
        assert_eq!(full["stage"], "full");
        assert!(full["proposed"].is_array(), "{full}");
        assert_eq!(full["sense"]["route"], heads["sense"]["route"], "the same heads");
        let _ = std::fs::remove_dir_all(project);
    }

    /// An agent whose hooks say it works in a project's folder: the Ask
    /// sheet for its pane reads that project's plans.
    #[test]
    fn an_agent_working_in_a_projects_folder_scopes_its_ask_sheets_plans() {
        let dir = tempfile::tempdir().unwrap();
        let weft_dir = dir.path().join(".fab7/weft");
        std::fs::create_dir_all(&weft_dir).unwrap();
        let (socket, config) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
        std::fs::write(&config, "").unwrap();
        crate::ringframe::tests::fixture_home();
        let project = crate::ringframe::tests::folder("sheet-scope", true);
        std::fs::create_dir_all(project.join("plans/app/sync")).unwrap();
        std::fs::write(project.join("plans/app/sync/plan.md"), "# Sync\n").unwrap();
        std::fs::create_dir_all(project.join("app/src")).unwrap();
        let harnesses = weft_core::harness::fixture::harnesses();
        let (srv_sock, srv_cfg) = (socket.clone(), config.clone());
        std::thread::spawn(move || {
            let _ = Session::serve_with(&srv_sock, &srv_cfg, Some(harnesses));
        });
        while !weft_proto::is_live(&socket) {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let stream = UnixStream::connect(&socket).unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
        let mut reader = Lines::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let mut id = 0;
        let mut send = |line: Line| weft_proto::send(&mut writer, &line.encode()).unwrap();
        let mut call = |c: Call| {
            id += 1;
            send(Line::Call { id, call: c });
            while let Ok(Some(line)) = reader.next() {
                if let Line::Result { id: r, result } = line
                    && r == id
                {
                    return result;
                }
            }
            panic!("no answer to call {id}");
        };
        call(Call::Hello { client: "weft-desktop".into(), protocol: PROTOCOL });
        let path = project.display().to_string();
        call(Call::Open { path, rows: 40, cols: 120, raw: true });
        let token_file = dir.path().join("token");
        let script = dir.path().join("agent.sh");
        let body = format!(
            "#!/bin/sh\nprintf '%s' \"$WEFT_PANE_TOKEN\" > '{}'\nexec /bin/cat\n",
            token_file.display()
        );
        std::fs::write(&script, body).unwrap();
        let spec = format!("/bin/sh {}", script.display());
        let started = call(Call::StartAgent { harness: "claude-code".into(), spec, session: None });
        let pane = started["pane"].as_u64().unwrap() as u32;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !token_file.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let read = |pane: u32| Call::Read {
            what: "ask".into(),
            unit: serde_json::json!({"harness": "claude-code", "words": "Sync it.",
                                     "stage": "full"})
            .to_string(),
            pane: Some(pane),
            lines: None,
            before: None,
            after: None,
            q: None,
        };
        assert_eq!(call(read(pane))["scope"], serde_json::Value::Null, "at the root");
        let sent = weft_core::signal::Sent {
            pane: Some(pane),
            token: Some(std::fs::read_to_string(&token_file).unwrap()),
            harness: "claude-code".into(),
            session: "s-scope".into(),
            workspace: Some(project.join("app/src").display().to_string()),
            state: Some("working".into()),
            ..Default::default()
        };
        weft_proto::send(
            &mut UnixStream::connect(&socket).unwrap(),
            &Line::Event(Out::Signal(Box::new(sent))).encode(),
        )
        .unwrap();
        let mut call = |c: Call| {
            id += 1;
            weft_proto::send(&mut writer, &Line::Call { id, call: c }.encode()).unwrap();
            while let Ok(Some(line)) = reader.next() {
                if let Line::Result { id: r, result } = line
                    && r == id
                {
                    return result;
                }
            }
            panic!("no answer to call {id}");
        };
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut scope = serde_json::Value::Null;
        while scope.is_null() && std::time::Instant::now() < until {
            scope = call(read(pane))["scope"].clone();
        }
        assert_eq!(scope, "app", "its hooks say it works in app/");
        let _ = std::fs::remove_dir_all(project);
    }

    /// Four panes whose spinner turns and whose seconds count, which Sense
    /// reads as the same words: each is read once, and off the run loop, so
    /// the daemon answers at once while Sense reads.
    #[test]
    fn sense_reads_off_the_run_loop_and_only_words_that_changed() {
        let dir = tempfile::tempdir().unwrap();
        let weft_dir = dir.path().join(".fab7/weft");
        std::fs::create_dir_all(&weft_dir).unwrap();
        let (socket, config) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
        std::fs::write(&config, "").unwrap();
        let project = dir.path().join("proj");
        std::fs::create_dir_all(&project).unwrap();
        let bundle = dir.path().join("bundle");
        stage_sense_bundle_at(&bundle, crate::versions::tests::TESTED);
        crate::versions::install_sense_bundle(&weft_dir, &bundle).unwrap();
        let harnesses = weft_core::harness::fixture::harnesses();
        let (srv_sock, srv_cfg) = (socket.clone(), config.clone());
        std::thread::spawn(move || {
            let _ = Session::serve_with(&srv_sock, &srv_cfg, Some(harnesses));
        });
        while !weft_proto::is_live(&socket) {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let stream = UnixStream::connect(&socket).unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let mut reader = Lines::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let mut id = 0;
        let mut call = |c: Call| {
            id += 1;
            let at = std::time::Instant::now();
            weft_proto::send(&mut writer, &Line::Call { id, call: c }.encode()).unwrap();
            while let Ok(Some(line)) = reader.next() {
                if matches!(line, Line::Result { id: r, .. } | Line::Error { id: r, .. } if r == id)
                {
                    break;
                }
            }
            at.elapsed()
        };
        call(Call::Hello { client: "weft-desktop".into(), protocol: PROTOCOL });
        call(Call::Open { path: project.display().to_string(), rows: 40, cols: 120, raw: true });
        let spinner = dir.path().join("spinner.sh");
        let script = "#!/bin/sh\ni=0\nwhile true; do for c in ⠋ ⠙ ⠹ ⠸; do \
                      i=$((i+1)); printf '\\r%s Working (%ds)' \"$c\" \"$i\"; sleep 0.3; done; done\n";
        std::fs::write(&spinner, script).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&spinner, std::fs::Permissions::from_mode(0o755)).unwrap();
        for _ in 0..4 {
            let spec = spinner.display().to_string();
            call(Call::StartAgent { harness: "claude-code".into(), spec, session: None });
        }
        let started = std::time::Instant::now();
        let mut slowest = std::time::Duration::ZERO;
        while started.elapsed() < std::time::Duration::from_secs(10) {
            slowest = slowest.max(call(Call::Available));
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(
            slowest < std::time::Duration::from_millis(150),
            "the daemon took {slowest:?} to answer while Sense read"
        );
    }
}
