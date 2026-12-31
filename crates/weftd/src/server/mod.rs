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

/// What an act is on: a work, its words, an Eval.
struct On<'a> {
    text: Option<&'a str>,
    eval: Option<&'a str>,
    /// What the person chose in a Seal's dialog.
    draft: Option<&'a weft_core::ask::Draft>,
}
use weft_core::accounts::OWN;
use weft_proto::{self, Call, Event as Out, Line, Lines, PROTOCOL};

/// The pane a dialog that types nothing names: no pane.
const NO_PANE: u32 = u32::MAX;

/// The most lines of a terminal's history a client opening its project is sent.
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
    /// drew a terminal at: the size a sign-in it asks for starts at.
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
        titles: std::collections::BTreeMap<String, String>,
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

/// RingFrame's steps of a receipt check, on its job: checking, the worktree's
/// files read.
fn seal_told(job: &jobs::Handle, p: ringframe::api::SealProgress) {
    use ringframe::api::SealStep;
    match p.step {
        SealStep::Checking => job.now(0),
        SealStep::Files => {
            job.now(1);
            job.count(p.done as u64, Some(p.total as u64));
        }
    }
}

/// An update of a row of the Updates view, as a job of the machine's.
fn update_job(
    jobs: &jobs::Jobs,
    asked: Option<(u64, u64)>,
    (row, account): (&str, Option<&str>),
    steps: &[weft_proto::JobStep],
) -> jobs::Handle {
    let account = account.map(str::to_string);
    let on = weft_proto::JobOn { harness: Some(row.into()), account, ..Default::default() };
    let job = jobs.begin("update", on, None, asked, steps.to_vec());
    job.now(0);
    job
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
        crate::process::asks_no_more(false);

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

        let jobs = jobs::Jobs::new(tx.clone());
        let voice = voice::Voice::new(config, outside.voices());
        let mut session = Session {
            projects: Vec::new(),
            socket: socket.to_path_buf(),
            receipts,
            heard: Default::default(),
            clients: Clients::default(),
            tx,
            next_pending: 1,
            reopening: false,
            config: config.to_path_buf(),
            harnesses,
            outside,
            assume_ready,
            changing: Arc::default(),
            supervisor: Default::default(),
            dismissed: None,
            update: None,
            models: models::Kept::read(config),
            accounts: crate::accounts::Kept::read(config),
            voice,
            looks: Default::default(),
            notices: notices::Notices::read(config),
            sign_ins: Default::default(),
            _held: crate::versions::hold_own(),
            jobs,
            sent_cleared: None,
            board: jobs::Board::default(),
            acts: Default::default(),
            own: own::Own::new(config),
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
        session.ask_models(false);
        // What an earlier Weft kept of what the person sent, for prompt
        // suggestions and for learning, which are gone: nothing reads it.
        for kept in ["suggest", "labels"] {
            let _ = std::fs::remove_dir_all(config.with_file_name(kept));
        }
        let outcome = session.run(rx);
        crate::process::asks_no_more(true);
        let _ = std::fs::remove_file(socket);
        outcome
    }

    fn run(&mut self, rx: Receiver<Wake>) -> Result<()> {
        while let Ok(event) = rx.recv() {
            match event {
                Wake::Client(stream) => self.accept(stream),
                Wake::Left(client) => self.left(client),
                Wake::Request { client, call_id, call } => {
                    // Every call is answered, so a client never waits on one
                    // the daemon quietly dropped.
                    let by = (client, call_id);
                    // An act is met only once its client said hello.
                    let met = match self.clients.names.contains_key(&client) {
                        true => self.meet(by, call),
                        false => Ok(call),
                    };
                    let answer = match met {
                        Ok(call) => {
                            self.request(client, call_id, call).unwrap_or_else(Answer::failed)
                        }
                        Err(answer) => answer,
                    };
                    let done = matches!(answer, Answer::Done);
                    self.answer(by, answer);
                    if done {
                        // What was told of the units last is written first.
                        self.own.watch.ask(|_| ());
                        return Ok(());
                    }
                    if let Some(at) = self.dismissed.take() {
                        self.close_if_idle(at);
                    }
                }
                Wake::Frames => {
                    for send in self.board.due(std::time::Instant::now()) {
                        self.clients.send_job(send);
                    }
                }
                Wake::Progress { id, change } => {
                    if let Some(send) = self.board.apply(&id, change, std::time::Instant::now()) {
                        self.clients.send_job(send);
                    }
                }
                Wake::Watched { project, weave, trigger, output } => {
                    if !self.projects[project].closed {
                        self.watch_ran(project, &weave, trigger, output);
                    }
                }
                Wake::Judged { project, eval_id, did, seen } => {
                    if !self.projects[project].closed {
                        self.judged(project, &eval_id, did, seen);
                    }
                }
                Wake::Agent { project, pane, run, did } => {
                    self.agent_did(project, pane, run, did);
                }
                Wake::ToRead { project, pane, count, works, files } => {
                    if !self.projects[project].closed {
                        self.counted_for_eval((project, pane, count), works, files);
                    }
                }
                Wake::ItemFiles { project, item, files } => {
                    if !self.projects[project].closed {
                        self.item_files_counted(project, item, files);
                    }
                }
                Wake::Spoken { project, of, told, to } => {
                    self.spoken_told(of, told);
                    let call = to.call;
                    let answer = self.conversation_read(project, to, false);
                    self.answer(call, answer);
                }
                Wake::Tick => {
                    self.voice.rest();
                    self.follow_the_record();
                    self.answered_now();
                    self.overdue();
                    self.update_when_idle();
                }
                Wake::Checked => {
                    let open: Vec<usize> =
                        (0..self.projects.len()).filter(|&at| !self.projects[at].closed).collect();
                    for at in open {
                        self.setup(Viewer::Project(at), ("look", "", "", ""), None);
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
                            p.known.readiness.insert(harness.clone(), state);
                        }
                        self.tell_readiness(at);
                    }
                }
                Wake::Account(did) => self.account_added(*did),
                Wake::Says(says) => self.accounts_said(says),
                // What the machine's apps have is told to every client.
                Wake::Setup { to: Viewer::Project(_), view } => {
                    let view = self.setup_told(view);
                    self.behind_noticed(&view);
                    self.clients.broadcast_all(&Out::Setup { view })
                }
                Wake::Setup { to: Viewer::Client(id), view } => {
                    let view = self.setup_told(view);
                    self.behind_noticed(&view);
                    self.clients.send_to(id, &Line::Event(Out::Setup { view }))
                }
                Wake::Models(did) => self.models_did(did),
                Wake::Voice(did) => self.voice_did(did),
                Wake::SignIn { run, did } => self.sign_in_did(run, did),
                Wake::HarnessFiles => {
                    let (harnesses, unread) = self.harness_files_read();
                    for p in &mut self.projects {
                        (p.known.harnesses, p.known.unread) = (harnesses.clone(), unread.clone());
                    }
                }
                Wake::Program { harness, program } => {
                    for p in &mut self.projects {
                        p.known.harnesses = std::mem::take(&mut p.known.harnesses)
                            .with_programs(|n| (n == harness).then(|| program.clone()));
                    }
                }
                Wake::Workspace { project, setup } => self.set_up(project, setup),
                Wake::SkipOffered { project, lines } => {
                    self.projects[project].evals.skip_offered = lines
                }
                Wake::Answer { client, call_id, answer } => self.answer((client, call_id), answer),
                Wake::ConfigChecked { client, call_id, key, value } => {
                    let answer = self.change_config(&key, value.as_ref());
                    self.answer((client, call_id), answer);
                }
                Wake::Opened { client, call_id, project, raw, setup } => {
                    self.set_up(project, setup);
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
                    self.answer((client, call_id), answer);
                }
                Wake::EvalOpened { project, opening, opened } => {
                    self.eval_opened(project, *opening, opened)
                }
                Wake::Signal(sent) => self.signal(*sent),
                Wake::Heard { harness, heard } => self.heard(harness, heard),
                Wake::Unheard { harness } => {
                    self.heard.streams.remove(&harness);
                    self.heard.streamed.retain(|(h, _)| *h != harness);
                    for p in &mut self.projects {
                        p.roster.index.stale = true;
                    }
                }
                Wake::FirstPrompts { project, reader, titles } => {
                    self.first_prompts_read(project, reader, titles)
                }
                Wake::Pruned(removed) => {
                    for p in &mut self.projects {
                        p.roster.turns.forget(&removed);
                    }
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

    /// An act on recorded work, by name.
    fn act(&mut self, (client, call_id): (u64, u64), at: usize, act: &str, on: On) -> Answer {
        let On { text, eval, draft } = on;
        match act {
            "stop" => self.stage_stop(at, eval),
            "seal" => self.seal((client, call_id), at, eval, (text, draft)),
            "undo" => self.undo(at, eval.unwrap_or_default(), text),
            "ask" | "follow_up" | "send" | "proceed" | "eval" => Answer::unsupported(),
            _ => Answer::No("unknown_act", format!("there is no act {act}")),
        }
    }

    /// What Eval's readers must not do, for Settings.
    fn rules(&mut self, (client, call_id): (u64, u64)) -> Answer {
        let config = crate::routing::read_at(&self.config, &Default::default());
        let layers = config.ringframe_override();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let answer =
                crate::ringframe::rules(layers.as_deref()).map_or_else(ringframe_error, Answer::Ok);
            let _ = tx.send(Wake::Answer { client, call_id, answer });
        });
        Answer::Later
    }

    fn read(&mut self, client: u64, call_id: u64, at: usize, what: &str, unit: &str) -> Answer {
        let root = self.projects[at].root.clone();
        match what {
            // The Ask sheet's: no Ask is made any more.
            "ask" => Answer::unsupported(),
            "wording" => match crate::ringframe::ask_copy(&root, unit) {
                Ok(bytes) => Answer::Ok(serde_json::json!({
                    "text": String::from_utf8_lossy(&bytes)
                })),
                Err(e) => Answer::No("refused", format!("RingFrame would not hand it over: {e:?}")),
            },
            // What the person asked, as RingFrame recorded it: for an Ask whose
            // prompt is not composed yet, it is all there is to show.
            // `unit` is an Eval sealed as rejected: the commits Undo offers.
            "commits" => self.commits(at, unit),
            // What History lists beside the sessions.
            "past" => self.past(at),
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
            "questions" => self.questions((client, call_id), at, unit),
            // `unit` is an eval id here: a record is named by the Eval, not the Ask.
            "judges" => match crate::record::read(&root, unit) {
                Some(r) => Answer::Ok(serde_json::to_value(&r).unwrap_or(serde_json::Value::Null)),
                None => Answer::No("no_record", "that check's record is not on disk".into()),
            },
            // `unit` is an eval id: the Eval view, from RingFrame's files as
            // they are now, so it can be read while the Eval runs.
            "eval" => match crate::record::eval_view(&root, unit) {
                Some(mut v) => {
                    // Called as its agent is, wherever it is named.
                    if let Ok((_, of)) = self.eval_of(at, Some(unit)) {
                        (v.title, v.agent) = self.unit_named(at, &of.unit);
                    }
                    let by = |f: weft_core::eval_view::Failed| {
                        let title = self.harness_title(at, &f.reader);
                        f.by(&title)
                    };
                    v.failed = v.failed.map(by);
                    Answer::Ok(serde_json::to_value(&v).unwrap_or(serde_json::Value::Null))
                }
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
    /// configuration. Off the run loop: asking a harness costs processes, and
    /// its commands can take a minute. Every change goes to the clients as
    /// `Event::Setup`, and each harness's readiness is told as it is asked.
    /// A client's call is answered once it is all done, so the client knows
    /// while it runs; one Weft asks of itself is answered by no one.
    fn setup(
        &mut self,
        to: Viewer,
        (act, harness, account, path): (&str, &str, &str, &str),
        asked: Option<(u64, u64)>,
    ) -> Answer {
        let tx = self.tx.clone();
        let config_path = self.config.clone();
        let harnesses = match to {
            Viewer::Project(at) => self.projects[at].known.harnesses.clone(),
            Viewer::Client(_) => self.harness_files(),
        };
        let given = self.harnesses.clone();
        let (act, harness, path) = (act.to_string(), harness.to_string(), path.to_string());
        let accounts = self.accounts.clone();
        let account = match account {
            "" => accounts.all.meant(&harness).unwrap_or_else(|| OWN.into()),
            id => id.to_string(),
        };
        let out = self.outside.clone();
        let waits = self.update.as_ref().map(|u| u.version.clone());
        let jobs = self.jobs.clone();
        let changing = Arc::clone(&self.changing);
        if !matches!(act.as_str(), "look" | "locate" | "run" | "all") {
            return Answer::No("unknown_act", format!("the RingFrame view has no {act}"));
        }
        // RingFrame is Weft's own row; Weft's has no act.
        if (act == "locate" || act == "run")
            && !(act == "run" && harness == "ringframe")
            && harnesses.find(&harness).is_none()
        {
            return Answer::No(
                "unknown_harness",
                format!("Weft has no harness file for {harness}"),
            );
        }
        std::thread::spawn(move || {
            use crate::onboarding::{look, look_as_they_answer, pending, run, with};
            let show = |v: &weft_core::onboarding::View| {
                let view = serde_json::to_value(v).unwrap_or_default();
                let _ = tx.send(Wake::Setup { to, view });
            };
            let out = out.as_ref();
            // Opening the view draws it at once: each harness found reads as
            // being asked, and the release as pending, until they answer.
            if act == "look" {
                show(&pending(out, (&harnesses, &accounts)));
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
                "run" | "all" => {
                    // Weft is the person's to update, as they installed it.
                    let base = look(out, (&harnesses, &accounts), &check, &weft).view;
                    let sync_it = (act == "all" && base.configuration_behind)
                        || (act == "run" && harness == "ringframe");
                    if sync_it {
                        let job = update_job(
                            &jobs,
                            asked,
                            ("ringframe", None),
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
                    let base = look(out, (&harnesses, &accounts), &check, &weft).view;
                    // A harness is set up, or its plugin updated, from its
                    // own row in Agent apps: Update all is Weft's versions.
                    let todo: Vec<String> = base
                        .rows
                        .iter()
                        .filter(|r| act == "run" && r.name == harness)
                        .map(|r| r.name.clone())
                        .collect();
                    for name in todo {
                        let h = harnesses.find(&name).expect("a row is a harness");
                        let h = accounts.run(h, &account);
                        let (latest, release) = (base.plugin.clone(), base.latest.clone());
                        let step = jobs::step("step.running", &[("command", "")], Some("steps"));
                        let of = h.has_accounts().then_some(account.as_str());
                        let job = update_job(&jobs, asked, (&name, of), &[step]);
                        let ran =
                            run(out, &h, latest.as_deref(), release.as_deref(), |state, (i, n)| {
                                if let weft_core::onboarding::State::Running(line) = &state {
                                    job.now(0);
                                    job.arg("command", line.clone());
                                    job.count(i as u64, Some(n as u64));
                                }
                                show(&with(base.clone(), (&name, &account), state));
                            });
                        if let Some(state) = ran {
                            let why = match &state {
                                weft_core::onboarding::State::Failed { said, .. } => said.clone(),
                                _ => String::new(),
                            };
                            job.end(Err(why));
                            failed = Some((name, state));
                            break;
                        }
                        job.end(Ok(()));
                    }
                }
                _ => {}
            }
            // Looked at again, whatever was done: the tick is the harness's
            // answer now, never a command's exit code.
            let apps = (&harnesses, &accounts);
            let looked = look_as_they_answer(out, apps, &check, &weft, |v| {
                let mut v = v.clone();
                v.note = note.clone();
                show(&v);
            });
            let mut v = looked.view;
            v.note = note;
            // A failed step stays on its row until the next look, unless the
            // app says it is ready now: its answer, not a command's, is the tick.
            let stands = |v: &weft_core::onboarding::View, name: &str| {
                let r = v.row(name)?;
                let of = r.accounts.iter().flatten().find(|a| a.id == account);
                Some(of.map_or(&r.state, |a| &a.state).clone())
            };
            if let Some((name, state)) = failed
                && !matches!(stands(&v, &name), Some(weft_core::onboarding::State::Ready { .. }))
            {
                v = with(v, (&name, &account), state);
            }
            for (harness, state) in looked.states {
                let _ = tx.send(Wake::Readiness { project: None, harness, state });
            }
            show(&v);
            // After the view: an account it finds is told with it.
            let _ = tx.send(Wake::Says(looked.says));
            if let Some((client, call_id)) = asked {
                let _ = tx.send(Wake::Answer { client, call_id, answer: Answer::nothing() });
                let changed = act != "look";
                let _ = tx.send(Wake::Models(models::Did::Looked { changed }));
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
        let found = self.projects[at].known.harnesses.find(&name).cloned();
        let (out, accounts) = (self.outside.clone(), self.accounts.clone());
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
            // It is ready as soon as one of its accounts is.
            let check = || {
                let all = accounts.each(h).into_iter();
                let mut said = all.map(|(_, h)| crate::readiness::check(out, &h));
                let first = said.next().unwrap_or(Readiness::Unknown);
                if first.is_ready() { first } else { said.find(|r| r.is_ready()).unwrap_or(first) }
            };
            let mut state = check();
            for _ in 0..2 {
                if state != Readiness::Unknown {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
                state = check();
            }
            let _ = tx.send(Wake::Readiness { project: Some(at), harness: name, state });
        });
    }

    fn tell_readiness(&mut self, at: usize) {
        let states = readiness_json(&self.projects[at].known.readiness);
        self.clients.broadcast(at, &Out::Readiness { states });
    }

    /// Tell each project's clients when its record has moved, or an agent's
    /// state has.
    fn follow_the_record(&mut self) {
        self.clear_sent_when_due();
        for at in 0..self.projects.len() {
            if self.projects[at].closed {
                continue;
            }
            self.recheck(at);
            self.look_at_judges(at);
            self.close_idle_weave_panes(at);
            self.end_tested(at);
            self.wake_weaves(at);
            self.find_stalls(at);
            self.find_asking(at);
            if std::mem::take(&mut self.projects[at].teams.resume) {
                self.resume_weaves(at);
            }
            self.coach_rounds(at);
            self.read_making(at);
            self.tell_weaves(at);
            self.tell_board(at);
            self.eval_lines_follow(at);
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
        if p.setup.needs.is_none() || p.setup.asking || p.setup.asked.elapsed() < RECHECK_EVERY {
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
        p.setup.asking = true;
        let (tx, root) = (self.tx.clone(), p.root.clone());
        std::thread::spawn(move || {
            let setup = prepare::set_up(&root, None);
            let _ = tx.send(Wake::Workspace { project: at, setup });
        });
    }

    /// The person's pick of a folder: made ready off the run loop when it
    /// has no Git, told on its job, then asked again what it needs. Once
    /// at a time.
    fn prepare(&mut self, at: usize) {
        let p = &mut self.projects[at];
        if std::mem::replace(&mut p.setup.preparing, true) {
            return;
        }
        let (tx, root, jobs) = (self.tx.clone(), p.root.clone(), self.jobs.clone());
        std::thread::spawn(move || {
            let setup = prepare::set_up(&root, Some((&jobs, at)));
            let _ = tx.send(Wake::Workspace { project: at, setup });
        });
    }

    /// What RingFrame said when it was asked again: told to the project's
    /// clients when it moved.
    fn set_up(&mut self, at: usize, setup: Option<weft_core::workspace::Needs>) {
        let Some(p) = self.projects.get_mut(at) else { return };
        (p.setup.asking, p.setup.asked, p.setup.preparing) =
            (false, std::time::Instant::now(), false);
        if p.setup.needs == setup {
            return;
        }
        p.setup.needs = setup;
        self.clients.broadcast(at, &Out::Workspace { setup });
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
        if self.projects.iter().any(|p| !p.closed && p.runs_agents()) {
            return;
        }
        use std::os::unix::process::CommandExt as _;
        crate::process::asks_no_more(true);
        let failed = std::process::Command::new(&program).arg("--serve").env(UPDATED, "1").exec();
        // Only reached when it could not start: stay on this version, and say so.
        eprintln!("weft: could not start {}: {failed}", program.display());
        crate::process::asks_no_more(false);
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
    /// Tell the windows what the record says, when it has moved since they
    /// were last told.
    fn tell_board(&mut self, at: usize) {
        if self.projects[at].ledger.to_tell() {
            let board = self.board_of(at);
            self.clients.broadcast(at, &board);
        }
    }

    fn board_of(&mut self, at: usize) -> Out {
        let units = self.projects[at].ledger.units();
        let root = self.projects[at].root.clone();
        let record = self.projects[at].ledger.record();
        let of_asks = units.iter().filter_map(|u| u.check.as_ref()).map(|c| &c.eval_id);
        let of_units = record.evals.iter().filter(|e| e.of.is_some()).map(|e| &e.id);
        let records = of_asks
            .chain(of_units)
            .filter_map(|id| {
                let read = crate::record::read(&root, id)?;
                Some((id.clone(), serde_json::to_value(read).ok()?))
            })
            .collect::<serde_json::Map<_, _>>();
        let work = weft_core::work::work(&units, &record);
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
        self.sign_in_left(client);
        self.voice_left(client);
        let had = self.clients.watching.remove(&client);
        self.clients.opening.remove(&client);
        self.clients.sinks.remove(&client);
        self.clients.sizes.remove(&client);
        self.clients.quiet.remove(&client);
        self.clients.names.remove(&client);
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
        let held = !p.closing && (windows || p.reopened.is_some());
        if held || p.in_use() {
            return;
        }
        p.closed = true;
        // Off the list before anyone hears of it: `weft remote` opens again
        // what it lists.
        self.write_projects();
        self.clients.broadcast(at, &Out::Closed);
        let others: Vec<u64> =
            self.clients.watching.iter().filter(|(_, p)| **p == at).map(|(c, _)| *c).collect();
        for c in others {
            if let Some(s) = self.clients.sinks.remove(&c) {
                let _ = s.shutdown(std::net::Shutdown::Both);
            }
            self.clients.watching.remove(&c);
        }
        self.board.forget_project(at);
    }

    /// The person closed this project: its Evals, its teams' work and its
    /// agents stop, and it closes once they have ended (`close_if_idle`).
    fn close_project(&mut self, at: usize) {
        self.projects[at].closing = true;
        self.close_judges(at);
        self.close_teams(at);
        let panes: Vec<u32> = self.projects[at].roster.agents.iter().map(|a| a.pane).collect();
        for pane in panes {
            self.close_agent(at, pane);
        }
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
                let teamed = weave::team_sessions(&root);
                let unseated = judges::benched(&root);
                // Harnesses a test hands over are its fixture of a machine
                // set up for RingFrame; the files' harnesses are asked.
                let ready = |h: &weft_core::harness::Harness| {
                    (h.name.clone(), weft_core::readiness::Readiness::Ready)
                };
                let given = self.harnesses.as_ref().filter(|_| self.assume_ready);
                let readiness = given.map(|h| h.iter().map(ready).collect()).unwrap_or_default();
                self.projects.push(Project {
                    opened: crate::turns::now_millis(),
                    known: config::Known {
                        routing: config.routing(),
                        notify: config.notify(),
                        turbo: config.turbo(),
                        readiness,
                        harnesses,
                        unread,
                    },
                    root,
                    roster: agents::Roster::new(turns),
                    ledger,
                    waiting: Vec::new(),
                    evals: eval::Evals { judged, unseated, ..Default::default() },
                    teams: weave::Teams::of(teamed),
                    setup: Default::default(),
                    closed: false,
                    closing: false,
                    reopened: None,
                });
                let at = self.projects.len() - 1;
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
        let weaves = self.weave_views(at);
        let told = &self.projects[at].roster.told;
        let (sessions, earlier) = (&told.shown, told.earlier);
        // Everything comes back in the answer — the board, the agents,
        // and each terminal's screen with its history — rather than as
        // events sent before it. A client that waits for its answer
        // cannot miss what it asked for, and events from here on carry
        // only what changes: output numbered after the screen's.
        let sessions_now: Vec<_> =
            self.projects[at].roster.agents.iter().map(|a| a.state()).collect();
        let project = &self.projects[at];
        let screens: Vec<_> = project
            .roster
            .agents
            .iter()
            .filter_map(|a| Some((a.pane, a.terminal()?)))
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
            // An app newer than this Weft asks nothing of it that it does not do.
            "version": env!("CARGO_PKG_VERSION"),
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
            "notices": self.notices.away,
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
                        w.go.as_ref(),
                    )
                })
                .collect::<Vec<_>>(),
            "readiness": readiness_json(&self.projects[at].known.readiness),
            "routing": routing_json(&self.projects[at].known.routing),
            "agents": {"sessions": sessions, "earlier": earlier, "zone": crate::turns::zone()},
            "notify": self.projects[at].known.notify,
            "turbo": self.projects[at].known.turbo,
            "start_at_login": self.start_at_login(),
            "voice": self.voice_view(),
            "reopened": self.projects[at].reopened,
            "update": self.update.as_ref().map(|u| &u.version),
            "harnesses": &self.projects[at].known.harnesses,
            // Harness files that would not read, to be said once.
            "unread": &self.projects[at].known.unread,
            // What it still needs before RingFrame is set up in it.
            "setup": self.projects[at].setup.needs,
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
        // Nothing is opened or sent for a client of another protocol, or of
        // none it named. Any version's window may end or update this one.
        let any = matches!(call, Call::Hello { .. } | Call::Update { .. } | Call::Shutdown);
        if !any && !self.clients.names.contains_key(&client) {
            let why = format!("say hello first: this daemon speaks protocol {PROTOCOL}");
            return Ok(Answer::No("protocol", why));
        }
        if call.changes() && self.project_of(client).is_some_and(|at| self.projects[at].closing) {
            return Ok(Answer::closing());
        }
        match call {
            Call::Once { call, .. } => return self.request(client, call_id, *call),
            Call::Became { .. } => return Ok(Answer::No("unknown_act_id", String::new())),
            Call::Hello { client: name, protocol } => {
                return Ok(if protocol == PROTOCOL {
                    self.clients.names.insert(client, name);
                    Answer::Ok(serde_json::json!({
                                "protocol": PROTOCOL,
                                "name": self.machine_name(),
                                "system_name": crate::machine::system_name(),
                                // What is the machine's, not a project's: Settings
                                // shows it before any project is open.
                                "harnesses": self.harness_files(),
                                "start_at_login": self.start_at_login(),
                                "voice": self.voice_view(),
                                "remote": self.clients.remote.as_ref().map(|(_, v)| v),
                    "notices": self.notices.away,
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
                // One already open keeps its agents, whatever became of its folder.
                let root = weft_core::state::normalize_project_path(Path::new(&project));
                if !root.is_dir() && !self.projects.iter().any(|p| p.root == root && !p.closed) {
                    return Ok(Answer::No("no_folder", "its folder is gone".into()));
                }
                self.clients.sizes.insert(client, (rows, cols));
                if raw {
                    self.clients.quiet.remove(&client);
                } else {
                    self.clients.quiet.insert(client);
                }
                let at = self.project_at(PathBuf::from(project));
                if self.projects[at].closing {
                    return Ok(Answer::closing());
                }
                self.clients.watching.insert(client, at);
                // A window holds it now; `weft remote` opening it is not one.
                if !self.clients.named(client, "weft-remote") {
                    self.acted_in(at);
                }
                // An act routed to a harness with no pane yet still needs its
                // readiness, or it reads as "could not ask" rather than as a
                // missing pane.
                for harness in self.projects[at].known.routing.harnesses() {
                    if !self.projects[at].known.readiness.contains_key(&harness) {
                        self.look_at(at, &harness);
                    }
                }
                // Read now, so a call the window makes before its answer
                // sees the record.
                self.projects[at].ledger.refresh();
                self.resume_judges(at);
                self.clients.opening.insert(client);
                // RingFrame is asked, off the run loop, whether it is set up
                // here; the window is answered with the rest once it has said.
                self.projects[at].setup.asking = true;
                let (tx, root) = (self.tx.clone(), self.projects[at].root.clone());
                std::thread::spawn(move || {
                    let setup = prepare::set_up(&root, None);
                    let project = at;
                    let _ = tx.send(Wake::Opened { client, call_id, project, raw, setup });
                });
                return Ok(Answer::Later);
            }
            Call::Input { pane: weft_proto::SIGN_IN, bytes } => {
                self.type_in_sign_in(client, &bytes)
            }
            Call::Resize { pane: weft_proto::SIGN_IN, rows, cols } => {
                self.resize_sign_in(client, (rows, cols))
            }
            Call::Input { pane, bytes } => {
                self.clients.typed(client);
                if let Some(at) = self.project_of(client) {
                    if !self.clients.named(client, "weft-remote") {
                        self.type_in_terminal(at, pane, &bytes);
                    }
                    self.weave_typed_in(at, pane);
                }
            }
            Call::StartSession { harness, session, folder, account } => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                return Ok(self.session_start(at, &harness, session, folder, account));
            }
            Call::Session { pane, verb } => {
                self.clients.typed(client);
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                return Ok(self.session_verb(client, at, pane, verb));
            }
            Call::CloseAgent { pane } => {
                if let Some(at) = self.project_of(client) {
                    self.close_agent(at, pane);
                }
            }
            Call::Resize { pane, rows, cols } => {
                self.clients.sizes.insert(client, (rows, cols));
                if let Some(at) = self.project_of(client)
                    && !self.clients.named(client, "weft-remote")
                {
                    self.resize_terminal(at, pane, (rows, cols));
                }
            }
            Call::Stage { pane, bytes, what, why } => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                let id = format!("pnd_{}", self.next_pending);
                self.next_pending += 1;
                let message = Out::Pending {
                    id: id.clone(),
                    pane,
                    what: what.clone(),
                    why: why.clone(),
                    payload: bytes.clone(),
                    go: None,
                };
                self.projects[at].waiting.push(Waiting {
                    id: id.clone(),
                    pane,
                    what,
                    why,
                    payload: bytes,
                    stop: None,
                    go: None,
                    hidden: false,
                });
                self.clients.broadcast(at, &message);
                return Ok(Answer::Ok(serde_json::json!({"pending": id})));
            }
            Call::EvalOpen { unit, request, harness, model, effort } => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                let want = eval::Wanted { unit, request: Some(request), harness, model, effort };
                return Ok(self.eval_open((client, call_id), at, want));
            }
            Call::Act { act, unit, text, eval, draft } => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                if act.starts_with("weave.") {
                    let (unit, text) = (unit.as_deref(), text.as_deref());
                    return Ok(self.weave_act((client, call_id), at, &act, unit, text));
                }
                let on = On { text: text.as_deref(), eval: eval.as_deref(), draft: draft.as_ref() };
                return Ok(self.act((client, call_id), at, &act, on));
            }
            Call::Read { what, unit, pane, before, after, q } => {
                // RingFrame's rules need no project open.
                if what == "rules" {
                    return Ok(self.rules((client, call_id)));
                }
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                if what == "conversation" {
                    let call = (client, call_id);
                    let of = agents::Reading { call, pane, unit, before, after };
                    return Ok(self.conversation_read(at, of, true));
                }
                if what == "child" {
                    let Some(pane) = pane else { return Ok(Answer::no_project()) };
                    return Ok(self.child_conversation(at, (pane, &unit), before, after));
                }
                if what == "review" {
                    return Ok(self.reviewed((client, call_id), at, pane, &unit));
                }
                if what == "file" {
                    return Ok(self.file_located(at, (pane, q.as_deref()), &unit));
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
                return Ok(self.read(client, call_id, at, &what, &unit));
            }
            Call::Setup { act, harness, account, light, .. } if act == "sign_in" => {
                let whose = sign_in::Whose::Account(&account);
                return Ok(self.sign_in((client, call_id), &harness, whose, light));
            }
            Call::Setup { act, harness, path, light, .. } if act == "account_add" => {
                let whose = sign_in::Whose::New(&path);
                return Ok(self.sign_in((client, call_id), &harness, whose, light));
            }
            Call::Setup { act, harness, path, account, .. } if act == "account_rename" => {
                return Ok(self.rename_account(&harness, &account, &path));
            }
            Call::Setup { act, harness, account, .. } if act == "account_remove" => {
                return Ok(self.remove_account(&harness, &account));
            }
            Call::Setup { act, .. } if act == "sign_in_close" => self.sign_in_left(client),
            Call::Setup { act, harness, path, account, .. } => {
                // What is installed is the machine's: no project is needed.
                let to = self.project_of(client).map_or(Viewer::Client(client), Viewer::Project);
                return Ok(self.setup(
                    to,
                    (&act, &harness, &account, &path),
                    Some((client, call_id)),
                ));
            }
            Call::Available => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                // A harness not asked yet is asked now, off the loop: it is
                // offered once it says it is set up.
                let unasked: Vec<String> = {
                    let p = &self.projects[at];
                    p.known
                        .harnesses
                        .iter()
                        .filter(|h| {
                            self.outside.on_path(&h.program)
                                && !p.known.readiness.contains_key(&h.name)
                        })
                        .map(|h| h.name.clone())
                        .collect()
                };
                for name in unasked {
                    self.look_at(at, &name);
                }
                let p = &self.projects[at];
                let found = starts(self.outside.as_ref(), &p.known.harnesses, &p.known.readiness);
                return Ok(Answer::Ok(serde_json::json!({"starts": found})));
            }
            Call::Turbo { on } => {
                // Every project's `turbo` in `config.toml`, the only one;
                // every client is told, a device's tree among them. No
                // project need be open.
                let key = ["turbo".to_string()];
                return Ok(match self.change_config(&key, Some(&serde_json::json!(on))) {
                    Answer::Ok(_) => Answer::Ok(serde_json::json!({"turbo": on})),
                    other => other,
                });
            }
            Call::SkipAdd { file, line } => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                return Ok(self.add_skip_line(at, &weft_core::skip::Fix { file, line }));
            }
            Call::ConfigGet => return Ok(Answer::Ok(self.config_json())),
            Call::ConfigSet { scope, key, value } => {
                return Ok(self.set_config((client, call_id), &scope, key, value));
            }
            Call::ConfigRetire => return Ok(self.retire_projects()),
            Call::PutAway { notices } => self.put_away(notices),
            Call::Voice(act) => return Ok(self.voice(client, act)),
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
            Call::Resolve { pending, yes } => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                // Taken, not read: whoever answers first answers for everyone,
                // and a second answer finds nothing to answer.
                let Some(i) = self.projects[at].waiting.iter().position(|w| w.id == pending) else {
                    return Ok(Answer::No("gone", "that was already answered".into()));
                };
                let w = self.projects[at].waiting.remove(i);
                self.clients.broadcast(at, &Out::Resolved { id: pending, yes });
                if !yes {
                    // Its words go back to the person who declined it.
                    if w.stop.is_some() || w.hidden {
                        return Ok(Answer::nothing());
                    }
                    let text = String::from_utf8_lossy(&w.payload);
                    return Ok(Answer::Ok(serde_json::json!({"text": text})));
                }
                if let Some(eval_id) = w.stop {
                    return Ok(self.stop_eval((client, call_id), at, eval_id));
                }
                // Yes is the confirmation: sent at once, whatever the
                // agent's state.
                self.send_waiting(at, w);
                return Ok(Answer::nothing());
            }
            // A client leaving is not the session ending. That is the point.
            // What it is done with is when its connection ends (`left`).
            Call::Weave { pane, token, verb } => {
                return Ok(self.weave((client, call_id), pane, token, verb));
            }
            Call::Detach => {}
            Call::Update { version, program } => return Ok(self.update_to(version, program)),
            Call::Dismiss | Call::CloseProject => {
                let Some(at) = self.project_of(client) else { return Ok(Answer::no_project()) };
                if call == Call::CloseProject {
                    self.close_project(at);
                }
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
            account: String::new(),
            light: false,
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
                account: String::new(),
                light: false,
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
            account: String::new(),
            light: false,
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
        call(
            2,
            Call::Setup {
                act: "look".into(),
                harness: String::new(),
                path: String::new(),
                account: String::new(),
                light: false,
            },
        );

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
    /// reads.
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
        assert_eq!(config["effective"]["turbo"], false);
        let set = Call::ConfigSet {
            scope: "machine".into(),
            key: vec!["turbo".into()],
            value: Some(serde_json::json!(true)),
        };
        let config = ask(3, set).unwrap();
        assert_eq!(config["effective"]["turbo"], true);
        assert!(std::fs::read_to_string(&cfg).unwrap().contains("turbo = true"));

        let read = |what: &str, unit: &str| Call::Read {
            what: what.into(),
            unit: unit.into(),
            pane: None,
            before: None,
            after: None,
            q: None,
        };
        // RingFrame answers, or refuses in its own words: never for want of a project.
        assert_ne!(ask(5, read("rules", "machine")).err().as_deref(), Some("no_project"));
        let _ = UnixStream::connect(&sock).map(|mut s| {
            weft_proto::send(&mut s, &Line::Call { id: 1, call: Call::Shutdown }.encode())
        });
    }
}
