//! The link to the daemon, its auto-start (`weft --serve`), and each opened
//! project as the daemon last said it (`ProjectClient` and its `PaneView`s).
//!
//! Nothing here waits for the daemon but connecting, which runs on a thread of
//! its own: a call is written by the link's writer thread, and its answer is
//! taken when it comes, with what it was for.

use std::collections::HashMap;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use serde_json::Value;
use weft_core::board::PaneInfo;
use weft_core::harness::Harnesses;
use weft_core::ledger::Unit;
use weft_core::queue::Message;
use weft_core::readiness::Readiness;
use weft_core::routing::Routing;
use weft_core::session::{Mark, Runs, Session};
use weft_core::steps::Step;
use weft_core::turns::Turn;
use weft_core::work::Work;
use weft_proto::team::TeamView;
use weft_proto::{
    Call, Event, Job, Line, Lines, PROTOCOL, SIGN_IN, clear_dead, is_live, socket_path,
};

/// The jobs whose failure the bar says when no wait of this window shows
/// it: a work's, and a folder's preparing. Updates, Remote and a Seal's
/// receipt say theirs in place.
const SAID_IN_THE_BAR: [&str; 7] =
    ["eval_open", "readers", "seal", "send", "ask", "undo", "prepare"];

/// One agent, as `weft-desktop` sees it, with its app's own terminal while
/// that is open; or the app's own login.
pub struct PaneView {
    /// What weftd last told of it; none for the app's own login.
    pub session: Option<Session>,
    /// What its agent took that its conversation does not show yet.
    pub landed: Vec<Message>,
    pub id: u32,
    pub harness: String,
    pub running: bool,
    /// The Eval it judges, for a judge pane: shown under that Eval.
    pub judge: Option<String>,
    pub turn: Option<Turn>,
    term: weft_term::Term,
    /// The number of the last chunk the terminal holds: a chunk numbered no
    /// higher is already on the screen the daemon gave.
    seq: u64,
    /// The rows the window paints, each brought up to date only when the
    /// terminal says it changed.
    screen: Vec<Vec<weft_term::Cell>>,
}

impl PaneView {
    pub fn new(id: u32, harness: String) -> Self {
        let mut v = Self {
            session: None,
            landed: Vec::new(),
            id,
            harness,
            running: true,
            judge: None,
            turn: None,
            term: Self::terminal(24, 80),
            seq: 0,
            screen: Vec::new(),
        };
        v.repaint();
        v
    }

    /// It as weftd tells it now.
    fn tell(&mut self, s: Session) {
        let was = self.session.take();
        let in_terminal = |s: &Session| s.runs == Runs::Terminal;
        // Its app's terminal is a new one each time it opens.
        if in_terminal(&s) && !was.as_ref().is_some_and(in_terminal) {
            let (rows, cols) = self.term.size();
            (self.term, self.seq) = (Self::terminal(rows, cols), 0);
            self.repaint();
        }
        for m in was.iter().flat_map(|was| &was.sending) {
            let still = s.sending.iter().chain(&s.inbox).any(|now| now.id == m.id);
            if !still && s.here() {
                self.landed.push(m.clone());
            }
        }
        self.harness.clone_from(&s.harness);
        (self.running, self.turn, self.judge) = (s.here(), s.turn_now(), s.judge.clone());
        self.session = Some(s);
    }

    /// The daemon answers what a harness asks about its terminal; this copy
    /// of it never does.
    fn terminal(rows: u16, cols: u16) -> weft_term::Term {
        weft_term::Term::new(rows, cols, 10_000, |_| {})
    }

    /// Bring the rows the window paints up to date with the terminal.
    fn repaint(&mut self) {
        match self.term.changed_rows() {
            None => self.screen = self.term.cells(),
            Some(rows) => {
                for r in rows {
                    if let Some(row) = self.screen.get_mut(r as usize) {
                        *row = self.term.row(r);
                    }
                }
            }
        }
    }

    /// Start from the screen the daemon gave when the project was opened.
    pub fn show(&mut self, screen: &weft_proto::OpenScreen) {
        self.term = Self::terminal(screen.rows, screen.cols);
        self.term.feed(&screen.bytes);
        self.seq = screen.seq;
        self.repaint();
    }

    /// A chunk the pane printed, unless the screen already holds it.
    pub fn output(&mut self, seq: u64, bytes: &[u8]) {
        if seq > self.seq {
            self.seq = seq;
            self.feed(bytes);
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.term.feed(bytes);
        self.repaint();
    }

    pub fn contents(&self) -> String {
        self.term.contents()
    }

    /// The rows on view, a cell per column, as last brought up to date.
    pub fn screen(&self) -> &[Vec<weft_term::Cell>] {
        &self.screen
    }

    pub fn cursor(&self) -> (u16, u16) {
        self.term.cursor()
    }

    pub fn cursor_visible(&self) -> bool {
        self.term.cursor_visible()
    }

    pub fn modes(&self) -> weft_term::Modes {
        self.term.modes()
    }

    pub fn bracketed_paste(&self) -> bool {
        self.term.bracketed_paste()
    }

    pub fn select_from(&mut self, at: (u16, u16)) {
        self.term.select_from(at);
        self.repaint();
    }

    pub fn select_to(&mut self, at: (u16, u16)) {
        self.term.select_to(at);
        self.repaint();
    }

    pub fn clear_selection(&mut self) {
        self.term.clear_selection();
        self.repaint();
    }

    pub fn selection_text(&self) -> Option<String> {
        self.term.selection_text()
    }

    pub fn scroll(&mut self, delta: i32) {
        self.term.scroll(delta);
        self.repaint();
    }

    pub fn scroll_offset(&self) -> usize {
        self.term.scroll_offset()
    }

    pub fn scroll_to_bottom(&mut self) {
        self.term.scroll_to_bottom();
        self.repaint();
    }

    pub fn size(&self) -> (u16, u16) {
        self.term.size()
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        if (rows, cols) != self.term.size() {
            self.term.resize(rows, cols);
            self.repaint();
        }
    }

    pub fn info(&self) -> PaneInfo {
        PaneInfo {
            pane: self.id,
            harness: self.harness.clone(),
            running: self.running,
            turbo: false,
            judge: self.judge.clone(),
        }
    }
}

/// A staged prompt waiting on the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staged {
    pub id: String,
    pub pane: u32,
    pub what: String,
    pub why: String,
    pub payload: Vec<u8>,
    /// Its yes button, when not Send.
    pub go: Option<weft_proto::Go>,
}

impl Staged {
    /// What a dialog that types nothing says of itself in its payload: an
    /// Eval's, what it will read (`reads`).
    pub fn data(&self) -> Option<Value> {
        if self.payload.first() != Some(&b'{') {
            return None;
        }
        let v: Value = serde_json::from_slice(&self.payload).ok()?;
        v.get("reads").is_some_and(Value::is_object).then_some(v)
    }

    /// The bytes its yes types: none for a dialog whose payload says what it is.
    pub fn typed(&self) -> &[u8] {
        if self.data().is_some() { &[] } else { &self.payload }
    }
}

/// What a call's answer is for, kept until the answer comes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Then {
    /// What an Eval of `unit` would read, for its dialog.
    Review {
        unit: String,
    },
    /// An agent of `harness` started: show its pane; it resumes `session`
    /// when it names one.
    Started {
        harness: String,
        session: Option<String>,
    },
    /// An app's own login, until it is over.
    SignIn,
    /// A pane's conversation, read again.
    Conversation {
        pane: u32,
    },
    /// The page before a pane's conversation's first item.
    Older {
        pane: u32,
    },
    /// An Eval's record, when the board's records do not hold it.
    Judges {
        eval: String,
    },
    /// An Eval's view: its parts, steps and changes.
    EvalView {
        eval: String,
    },
    /// One change of an Eval, as lines.
    Window {
        eval: String,
        window: String,
    },
    /// A Seal's receipt, checked by RingFrame.
    Seal {
        seal: String,
    },
    /// What the person typed for an Ask, and the prompt composed from it.
    Source {
        unit: String,
    },
    Wording {
        unit: String,
    },
    /// The Evals with what was decided on them, and the work from before 0.9.
    Past,
    /// Nothing but a refusal, which the person is shown.
    Refusal,
    /// A Seal of an Eval, on what the bar says meanwhile: refused, or
    /// recorded with or without its Git note.
    Sealed {
        eval: String,
        about: String,
    },
    /// A message for the agent in this pane: refused, its words go back to
    /// its field.
    Said {
        pane: u32,
        text: String,
        step: Option<Step>,
        files: Vec<PathBuf>,
    },
    /// A recording begun: its number, which its sound goes with.
    Listening,
    /// The answer to what the agent in this pane asks: refused, it asks still.
    Answered {
        pane: u32,
    },
    /// A message its agent does not have, back to its pane's field.
    Draft {
        pane: u32,
    },
    /// A line a finding proposed, written into its file.
    SkipAdd {
        file: String,
        line: String,
    },
    /// The project's files, for the message field's `@`.
    Files,
    /// What judges must not do, as RingFrame says it.
    Rules,
    /// The commits Undo offers for rejected work.
    Commits {
        eval: String,
    },
    /// The questions an Eval left for its Seal.
    Questions {
        eval: String,
    },
    /// A page of the earlier sessions: every one, or what a search for `q`
    /// finds.
    Sessions {
        q: String,
    },
    /// A step of Updates (`look`, `run`, `all`, `locate`) for `target`: the
    /// daemon answers once it has ended.
    Setup {
        act: String,
        target: String,
    },
    /// A yes that waits on the machine: said in the bar, and on its work's
    /// row, until its answer comes; a refusal is said where it was.
    Working(Working),
    /// A team's verb (`start`, `stop`, `make`, `test`, `apply`, `delete`),
    /// for the team `name` (none yet for a new team's `make`), and the
    /// making pane `apply` names.
    Weave {
        name: String,
        verb: &'static str,
        pane: Option<u32>,
    },
}

impl Then {
    /// Whether it only reads: a button whose act reads waits for nothing.
    pub fn reads(&self) -> bool {
        matches!(
            self,
            Then::Review { .. }
                | Then::Conversation { .. }
                | Then::Older { .. }
                | Then::Judges { .. }
                | Then::EvalView { .. }
                | Then::Window { .. }
                | Then::Seal { .. }
                | Then::Source { .. }
                | Then::Wording { .. }
                | Then::Past
                | Then::Files
                | Then::Rules
                | Then::Commits { .. }
                | Then::Questions { .. }
                | Then::Sessions { .. }
        )
    }

    /// What Settings asks RingFrame: asked again
    /// each time they open, so a refusal of them is forgotten then.
    pub fn is_settings(&self) -> bool {
        matches!(self, Then::Rules)
    }

    /// A read whose answer is kept in [`ProjectClient::read`], or its
    /// refusal in [`ProjectClient::refused`].
    fn is_kept(&self) -> bool {
        self.is_settings()
            || matches!(
                self,
                Then::Judges { .. }
                    | Then::EvalView { .. }
                    | Then::Window { .. }
                    | Then::Seal { .. }
                    | Then::Source { .. }
                    | Then::Wording { .. }
                    | Then::Files
                    | Then::Past
            )
    }
}

/// What a yes waits on the machine for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Doing {
    /// A dialog being made ready: an Eval's, a stop's, a send's.
    Preparing,
    /// RingFrame opening an Eval, then its readers starting.
    Opening,
    Sending,
    Stopping,
    Undoing,
}

impl Doing {
    /// What the bar says while it works.
    pub fn said(self) -> &'static str {
        weft_core::words::word(match self {
            Doing::Preparing => "wait.preparing",
            Doing::Opening => "wait.opening_eval",
            Doing::Sending => "wait.sending",
            Doing::Stopping => "wait.stopping_eval",
            Doing::Undoing => "wait.undoing",
        })
    }

    /// The kind of job the machine runs for it, when it runs one.
    pub fn job(self) -> Option<&'static str> {
        match self {
            Doing::Opening => Some("eval_open"),
            Doing::Sending => Some("send"),
            Doing::Undoing => Some("undo"),
            Doing::Preparing | Doing::Stopping => None,
        }
    }
}

/// A yes waiting on the machine: what it does, what about, and the work it
/// is for, by its root Ask.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Working {
    pub doing: Doing,
    pub about: String,
    pub work: Option<String>,
}

/// An answer the daemon gave, with what it was for.
#[derive(Debug, Clone, PartialEq)]
pub struct Answered {
    pub then: Then,
    /// The id of the act it answers, when it was one.
    pub act: Option<String>,
    pub answer: std::result::Result<Value, String>,
    /// A refusal's code, which a program branches on; empty for an answer.
    pub code: String,
}

/// The connection to the daemon: lines in from its reader thread, and lines
/// out to its writer thread.
struct Link {
    out: Sender<Vec<u8>>,
    inbox: Receiver<Line>,
    writer: Option<std::thread::JoinHandle<()>>,
    stream: UnixStream,
}

/// What a pump took: whether something other than a pane's terminal
/// changed, whether an event moved the project (not only a pane's output),
/// the panes whose terminal output came, and the answers.
#[derive(Debug, Default)]
pub struct Pumped {
    pub changed: bool,
    pub moved: bool,
    pub output: Vec<u32>,
    pub answered: Vec<Answered>,
}

/// What the window redraws after a pump: all of it, or only the terminals
/// of these panes.
#[derive(Debug, Default, PartialEq)]
pub struct Redraw {
    pub window: bool,
    pub terminals: Vec<(PathBuf, u32)>,
}

impl Link {
    fn over(stream: UnixStream) -> Result<Link> {
        let reading = stream.try_clone()?;
        let kept = stream.try_clone()?;
        let (tx, inbox) = channel();
        std::thread::spawn(move || {
            let mut lines = Lines::new(reading);
            while let Ok(Some(line)) = lines.next() {
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        let (out, queued) = channel::<Vec<u8>>();
        let mut writing = stream;
        let writer = std::thread::spawn(move || {
            for bytes in queued {
                if writing.write_all(&bytes).and_then(|()| writing.flush()).is_err() {
                    return;
                }
            }
        });
        Ok(Link { out, inbox, writer: Some(writer), stream: kept })
    }

    /// Close at once: the reader thread ends, and the daemon sees the client go.
    fn cut(&self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }

    /// Hand over what is queued and close: the writer thread finishes first.
    fn close(mut self) {
        let Link { out, writer, .. } = &mut self;
        drop(std::mem::replace(out, channel().0));
        if let Some(w) = writer.take() {
            let _ = w.join();
        }
        self.cut();
    }
}

/// A call still unanswered: what it is for, since when, and its act's id when
/// it changes something.
struct Owed {
    then: Then,
    since: Instant,
    act: Option<String>,
}

/// Whose login runs: an account's, by its id and with none the app's own, or
/// that of a new one of this name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whose {
    Account(String),
    New(String),
}

impl Default for Whose {
    fn default() -> Self {
        Whose::Account(String::new())
    }
}

/// One opened project, as the daemon last said it.
pub struct ProjectClient {
    pub root: PathBuf,
    pub name: String,
    link: Option<Link>,
    /// What each call still unanswered is for, and since when.
    owed: HashMap<u64, Owed>,
    /// Each act sent, by its id: the call that last asked for it.
    sent: HashMap<String, u64>,
    /// The acts the connection dropped under: what became of each is asked
    /// once it is back.
    unsettled: Vec<Owed>,
    /// The jobs the daemon says run here, and those that failed, until the
    /// person acts on them again.
    pub jobs: Vec<crate::waiting::Progress>,
    /// What failed of a job no wait of this window shows: said once, in
    /// the bar.
    pub jobs_failed: Vec<String>,
    /// How many times the daemon has said what `weft remote` is at.
    pub remotes: u64,
    told: HashMap<u32, (u16, u16)>,
    /// The app's own login that runs, when this window opened one.
    pub sign_in: Option<PaneView>,
    /// Whose login that is.
    pub signs_in: Whose,
    pub panes: Vec<PaneView>,
    pub units: Vec<Unit>,
    pub readiness: Value,
    pub setup: Option<weft_core::onboarding::View>,
    /// Each harness's last answer that was not "being asked": while it is
    /// asked again, it stays offered or greyed as it was.
    pub settled: HashMap<String, weft_core::onboarding::State>,
    pub remote: Option<Value>,
    /// Which of the bell's notifications were put away, on any device.
    pub away: weft_core::notice::Away,
    /// What reads the person's speech here; none from a daemon without it.
    pub voice: Option<weft_core::voice::View>,
    /// What was heard, not taken by the window yet.
    pub heard: Vec<Heard>,
    pub records: Value,
    pub work: Work,
    /// The daemon has said which panes the project has: a tab of any other is
    /// gone.
    pub opened: bool,
    pub boards: u64,
    pub routing: Routing,
    pub needs: Option<weft_core::workspace::Needs>,
    pub waiting: Vec<Staged>,
    /// Why the last line asked for was not written.
    pub skip_refused: Option<String>,
    /// The sessions the daemon carries as they are (the running, those
    /// panes hold, and the newest ended), how many earlier ones it
    /// lists a page at a time, the pages of those read, and the pages a
    /// search through them found.
    pub sessions: Vec<weft_core::sessions::Row>,
    pub earlier: usize,
    pub earlier_rows: crate::earlier::Pages,
    pub earlier_found: Option<crate::earlier::Pages>,
    pub zone: i64,
    pub notify: bool,
    pub turbo: bool,
    pub start_at_login: bool,
    /// This project's settings, as the daemon last told them (`config`).
    pub config: Option<serde_json::Value>,
    /// What the daemon called this machine when it answered.
    pub machine_name: Option<String>,
    pub update: Option<String>,
    pub reopened_since: Option<i64>,
    /// The daemon said that the project closed.
    pub closed: bool,
    /// The daemon's own version; none from one before 0.9.1.
    pub version: Option<String>,
    pub harnesses: Harnesses,
    pub unread: Vec<String>,
    /// It was connected and the daemon went: when it was last heard from.
    pub lost: Option<i64>,
    /// What was read from RingFrame's record through the daemon, by what it
    /// was read for: an Eval's record, a Seal's checked receipt, an Ask's
    /// wording. What was not read, or could not be, is not here.
    pub read: HashMap<Then, Value>,
    /// What RingFrame would not say for Settings, by what it was asked for:
    /// its reason. Not asked again until a Settings sheet opens.
    pub refused: HashMap<Then, String>,
    /// The project's teams, running or not, as the daemon last said each.
    pub weaves: Vec<TeamView>,
}

/// A daemon that speaks another protocol: another version of Weft.
#[derive(Debug)]
pub struct OtherVersion(String);

impl std::fmt::Display for OtherVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Another version of Weft is running ({}). `weft stop` ends it and its agents.",
            self.0
        )
    }
}

impl std::error::Error for OtherVersion {}

/// What became of a project whose daemon went, looked at again.
pub enum Again {
    /// Nothing listens.
    Waiting,
    /// A daemon listens, and the project is open on it again.
    Back(Box<ProjectClient>),
    /// A daemon of another protocol listens: a newer Weft. What it said.
    Newer(String),
    /// A daemon listens and would not open the project: why.
    Refused(String),
}

/// What was put away, as the daemon's answer says it.
fn away_of(said: &Value) -> weft_core::notice::Away {
    serde_json::from_value(said["notices"].clone()).unwrap_or_default()
}

fn voice_of(said: &Value) -> Option<weft_core::voice::View> {
    serde_json::from_value(said.get("voice")?.clone()).ok()
}

/// What the daemon heard so far in a recording of this window's.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub listening: u64,
    pub words: weft_core::voice::Heard,
    /// It is all that was said.
    pub done: bool,
    /// Why not all of it was read, by its code.
    pub fault: Option<String>,
}

impl ProjectClient {
    /// A project not connected to the daemon (yet, or any more): it shows what
    /// it last knew, and every call is refused until it is connected.
    pub fn disconnected(root: impl Into<PathBuf>, name: impl Into<String>) -> Self {
        Self {
            root: root.into(),
            name: name.into(),
            link: None,
            owed: HashMap::new(),
            sent: HashMap::new(),
            unsettled: Vec::new(),
            jobs: Vec::new(),
            jobs_failed: Vec::new(),
            remotes: 0,
            told: HashMap::new(),
            sign_in: None,
            signs_in: Whose::default(),
            panes: Vec::new(),
            units: Vec::new(),
            readiness: serde_json::json!({}),
            setup: None,
            settled: HashMap::new(),
            remote: None,
            away: Default::default(),
            voice: None,
            heard: Vec::new(),
            records: serde_json::json!({}),
            work: Default::default(),
            opened: false,
            boards: 0,
            routing: Routing::default(),
            needs: None,
            waiting: Vec::new(),
            skip_refused: None,
            sessions: Vec::new(),
            earlier: 0,
            earlier_rows: Default::default(),
            earlier_found: None,
            zone: 0,
            notify: true,
            turbo: false,
            start_at_login: false,
            config: None,
            machine_name: None,
            update: None,
            reopened_since: None,
            closed: false,
            version: None,
            harnesses: Default::default(),
            unread: Vec::new(),
            lost: None,
            read: HashMap::new(),
            refused: HashMap::new(),
            weaves: Vec::new(),
        }
    }

    /// The project's name: its folder's.
    pub fn name_of(root: &Path) -> String {
        root.file_name().and_then(|n| n.to_str()).unwrap_or("project").to_string()
    }

    /// Connect to `weftd` at the default socket, starting or joining it with
    /// `weft --daemon` if none is listening. It waits for the daemon: never call it on
    /// the window's thread or under the shared lock.
    pub fn open(root: &Path, rows: u16, cols: u16) -> Result<Self> {
        let socket = socket_path();
        if !is_live(&socket) {
            clear_dead(&socket);
            start_server()?;
        } else if let Some(weft) = own_weft() {
            // A daemon an older Weft started starts again on this one once no
            // agent runs; one as new or newer ignores it.
            let _ = weft_proto::tell_update(&socket, env!("CARGO_PKG_VERSION"), &weft);
        }
        Self::connect(&socket, root, rows, cols)
    }

    /// Weft's own link to the daemon, with no project: what is installed is
    /// the machine's. It starts the daemon when `start` and none listens.
    pub fn machine(socket: &Path, start: bool) -> Result<Self> {
        if !is_live(socket) {
            if !start {
                return Err(anyhow!("no session at {}", socket.display()));
            }
            clear_dead(socket);
            start_server()?;
        }
        let stream = UnixStream::connect(socket)
            .map_err(|e| anyhow!("no session at {}: {e}", socket.display()))?;
        let mut client = Self::disconnected(PathBuf::new(), String::new());
        client.link = Some(Link::over(stream)?);
        let hello = client.send(Call::Hello {
            client: concat!("weft-desktop/", env!("CARGO_PKG_VERSION")).to_string(),
            protocol: PROTOCOL,
        })?;
        match client.wait(hello)? {
            Ok(said) => {
                client.machine_name = said["name"].as_str().map(String::from);
                // What Settings shows with no project open: the machine's
                // harness files and settings.
                client.harnesses = said
                    .get("harnesses")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                client.start_at_login = said["start_at_login"].as_bool().unwrap_or(false);
                client.remote = said.get("remote").filter(|v| !v.is_null()).cloned();
                client.away = away_of(&said);
                client.voice = voice_of(&said);
                client.update = said["update"].as_str().map(str::to_string);
                let config = client.send(Call::ConfigGet)?;
                client.config = client.wait(config)?.ok();
                Ok(client)
            }
            Err(no) => {
                if let Some(link) = client.link.take() {
                    link.cut();
                }
                Err(OtherVersion(no).into())
            }
        }
    }

    /// Open `root` again on whatever daemon listens at `socket` now, starting
    /// none: the one this project was on went, and the person may have
    /// stopped it.
    pub fn again(socket: &Path, root: &Path, rows: u16, cols: u16) -> Again {
        if !is_live(socket) {
            return Again::Waiting;
        }
        match Self::connect(socket, root, rows, cols) {
            Ok(client) => Again::Back(Box::new(client)),
            Err(e) if e.is::<OtherVersion>() => Again::Newer(e.to_string()),
            Err(e) => Again::Refused(e.to_string()),
        }
    }

    /// Connect to a daemon listening at `socket` and open `root`. It waits for
    /// the daemon, as [`ProjectClient::open`].
    pub fn connect(socket: &Path, root: &Path, rows: u16, cols: u16) -> Result<Self> {
        let stream = UnixStream::connect(socket)
            .map_err(|e| anyhow!("no session at {}: {e}", socket.display()))?;
        Self::over(stream, root, rows, cols)
    }

    /// Open `root` over a connection already made.
    pub fn over(stream: UnixStream, root: &Path, rows: u16, cols: u16) -> Result<Self> {
        let mut client = Self::disconnected(root.to_path_buf(), Self::name_of(root));
        client.link = Some(Link::over(stream)?);
        let opened = client.handshake(root, rows, cols);
        if opened.is_err()
            && let Some(link) = client.link.take()
        {
            link.cut();
        }
        opened.map(|()| client)
    }

    fn handshake(&mut self, root: &Path, rows: u16, cols: u16) -> Result<()> {
        let client = self;

        let hello = client.send(Call::Hello {
            client: concat!("weft-desktop/", env!("CARGO_PKG_VERSION")).to_string(),
            protocol: PROTOCOL,
        })?;
        match client.wait(hello)? {
            Ok(said) => client.machine_name = said["name"].as_str().map(String::from),
            Err(no) => return Err(OtherVersion(no).into()),
        }
        let open = client.send(Call::Open {
            rows,
            cols,
            path: root.to_string_lossy().into_owned(),
            raw: true,
        })?;
        let opened = client.wait(open)?.map_err(|e| anyhow!(e))?;
        client.take_opened(&opened);
        let config = client.send(Call::ConfigGet)?;
        client.config = client.wait(config)?.ok();
        Ok(())
    }

    /// The answer to call `id`, taking every line before it as it comes.
    /// Only connecting waits so.
    fn wait(&mut self, id: u64) -> Result<std::result::Result<Value, String>> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = self
                .link
                .as_ref()
                .ok_or_else(|| anyhow!("not connected"))?
                .inbox
                .recv_timeout(left)
                .map_err(|_| anyhow!("the session did not answer"))?;
            match line {
                Line::Result { id: got, result } if got == id => return Ok(Ok(result)),
                Line::Error { id: got, message, .. } if got == id => return Ok(Err(message)),
                other => {
                    self.take(other);
                }
            }
        }
    }

    pub(crate) fn take_opened(&mut self, opened: &Value) {
        self.opened = true;
        self.version = opened["version"].as_str().map(str::to_string);
        for s in opened["sessions"].as_array().into_iter().flatten() {
            self.take_session(s);
        }
        if let Some(weaves) = opened.get("weaves").and_then(Value::as_array) {
            self.weaves = weaves.iter().map(TeamView::read).collect();
        }
        if let Some(units) = opened.get("units").cloned() {
            self.units = serde_json::from_value(units).unwrap_or_default();
        }
        self.readiness = opened.get("readiness").cloned().unwrap_or_else(|| serde_json::json!({}));
        self.records = opened.get("records").cloned().unwrap_or_else(|| serde_json::json!({}));
        self.work = serde_json::from_value(opened.get("work").cloned().unwrap_or_default())
            .unwrap_or_default();
        if let Some(agents) = opened.get("agents") {
            self.take_agents(agents);
        }
        self.harnesses = opened
            .get("harnesses")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        self.unread = opened
            .get("unread")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        self.notify = opened.get("notify").and_then(|v| v.as_bool()).unwrap_or(true);
        self.turbo = opened.get("turbo").and_then(|v| v.as_bool()).unwrap_or(false);
        self.start_at_login =
            opened.get("start_at_login").and_then(|v| v.as_bool()).unwrap_or(false);
        self.update = opened.get("update").and_then(|v| v.as_str()).map(str::to_string);
        self.needs =
            opened.get("setup").and_then(|v| serde_json::from_value(v.clone()).ok()).flatten();
        self.remote = opened.get("remote").filter(|v| !v.is_null()).cloned();
        self.away = away_of(opened);
        self.voice = voice_of(opened);
        if let Some(r) = opened.get("routing") {
            self.routing = Routing::opened(r);
        }
        // The jobs running, and those that ended a moment ago or failed.
        self.jobs.clear();
        let jobs: Vec<Job> = opened
            .get("jobs")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        for job in jobs {
            self.take_job(job);
        }
        for p in opened.get("pendings").and_then(|v| v.as_array()).into_iter().flatten() {
            if let Some(Event::Pending { id, pane, what, why, payload, go }) =
                weft_proto::pending_of(p)
            {
                self.stage(Staged { id, pane, what, why, payload, go });
            }
        }
        for screen in opened.get("screens").and_then(|v| v.as_array()).into_iter().flatten() {
            if let Some(s) = weft_proto::screen_of(screen)
                && let Some(p) = self.view_mut(s.pane)
            {
                p.show(&s);
            }
        }
    }

    /// An agent with no terminal, as weftd tells it now.
    fn take_session(&mut self, state: &Value) {
        let Ok(s) = serde_json::from_value::<Session>(state.clone()) else { return };
        if s.runs == Runs::Closed {
            return self.panes.retain(|p| p.id != s.pane);
        }
        if self.view(s.pane).is_none() {
            self.panes.push(PaneView::new(s.pane, s.harness.clone()));
        }
        // A size given before its terminal was there reached none.
        if self.agent(s.pane).is_none_or(|was| was.runs != s.runs) {
            self.told.remove(&s.pane);
        }
        if let Some(view) = self.view_mut(s.pane) {
            view.tell(s);
        }
    }

    /// The session of the agent in this pane.
    pub fn agent(&self, pane: u32) -> Option<&Session> {
        self.view(pane)?.session.as_ref()
    }

    /// Whether an Eval of this unit opens, asked for here or anywhere.
    pub fn opens_eval(&self, unit: Option<&str>) -> bool {
        let asked = |then: &Then| {
            matches!(then, Then::Working(w)
                if w.doing == Doing::Opening && w.work.as_deref() == unit)
        };
        let opens = |j: &weft_proto::Job| j.kind == "eval_open" && j.on.work.as_deref() == unit;
        unit.is_some()
            && (self.owed_calls().any(|(_, then, _)| asked(then)) || self.job(opens).is_some())
    }

    /// Something for the agent in this pane.
    pub fn session_act(&mut self, pane: u32, verb: weft_proto::SessionVerb) -> Result<u64> {
        self.tell(Call::Session { pane, verb }, Then::Refusal)
    }

    /// A dialog staged, in the place of the one with its id, which the
    /// daemon says again once what it shows has moved.
    fn stage(&mut self, staged: Staged) {
        match self.waiting.iter_mut().find(|w| w.id == staged.id) {
            Some(w) => *w = staged,
            None => self.waiting.push(staged),
        }
    }

    /// Write the line a finding proposed; once while it is being written.
    pub fn skip_add(&mut self, file: &str, line: &str) -> Result<Option<u64>> {
        let then = Then::SkipAdd { file: file.to_string(), line: line.to_string() };
        if self.owes(&then) {
            return Ok(None);
        }
        self.skip_refused = None;
        let call = Call::SkipAdd { file: file.to_string(), line: line.to_string() };
        self.tell(call, then).map(Some)
    }

    pub fn is_connected(&self) -> bool {
        self.link.is_some()
    }

    /// How an agent stands as far as is known now: once the daemon went, only
    /// one that had ended still stands as it did.
    pub fn stands(&self, pane: u32) -> Option<(Mark, String)> {
        let (mark, said) = self.agent(pane)?.stands();
        Some(match self.lost.is_some() && mark != Mark::Ended {
            true => (Mark::Unknown, weft_core::words::word("session.unknown").to_string()),
            false => (mark, said),
        })
    }

    /// Link this project over `stream` as it is, without opening it: for a
    /// test that plays the daemon on the other end.
    #[cfg(test)]
    pub fn wire(&mut self, stream: UnixStream) {
        self.link = Some(Link::over(stream).expect("a link"));
    }

    fn take_agents(&mut self, agents: &Value) {
        let field = |k: &str| agents.get(k).cloned().unwrap_or_default();
        self.sessions = serde_json::from_value(field("sessions")).unwrap_or_default();
        self.zone = field("zone").as_i64().unwrap_or(0);
        self.earlier_moved(field("earlier").as_u64().unwrap_or(0) as usize);
    }

    /// How many earlier sessions there are now: the pages read of them, and
    /// of a search through them, are read again when that moved.
    fn earlier_moved(&mut self, earlier: usize) {
        let was = std::mem::replace(&mut self.earlier, earlier);
        if earlier == 0 {
            self.earlier_rows = Default::default();
            self.earlier_found = None;
            return;
        }
        let unread = self.earlier_rows.rows.is_empty() && !self.earlier_rows.asking();
        if was != earlier || unread {
            let after = self.earlier_rows.restart();
            self.read_sessions(String::new(), after);
            if let Some(found) = &mut self.earlier_found {
                let (q, after) = (found.q.clone(), found.restart());
                self.read_sessions(q, after);
            }
        }
    }

    /// The row of the session a pane is on.
    pub fn row_of(&self, pane: u32) -> Option<&weft_core::sessions::Row> {
        self.sessions.iter().find(|r| r.pane == Some(pane))
    }

    /// A session by its id: one carried as it is, or an earlier one read.
    pub fn session(&self, id: &str) -> Option<&weft_core::sessions::Row> {
        let found = self.earlier_found.iter().flat_map(|f| &f.rows);
        self.sessions.iter().chain(&self.earlier_rows.rows).chain(found).find(|r| r.id == id)
    }

    /// Search the earlier sessions for `q` through the daemon, among them
    /// all; nothing to search for drops what was found.
    pub fn search_earlier(&mut self, q: &str) {
        let q = q.trim();
        if q.is_empty() || self.earlier == 0 {
            self.earlier_found = None;
            return;
        }
        if self.earlier_found.as_ref().is_some_and(|f| f.q == q) {
            return;
        }
        let mut found = crate::earlier::Pages::new(q);
        let after = found.restart();
        self.earlier_found = Some(found);
        self.read_sessions(q.to_string(), after);
    }

    /// A page more of the earlier sessions, or of what the search found.
    pub fn more_earlier(&mut self, found: bool) {
        let pages = if found { self.earlier_found.as_mut() } else { Some(&mut self.earlier_rows) };
        if let Some(pages) = pages {
            let (q, after) = (pages.q.clone(), pages.more());
            self.read_sessions(q, after);
        }
    }

    /// The read of earlier sessions that failed, or of what the search
    /// found, sent again.
    pub fn earlier_again(&mut self, found: bool) {
        let pages = if found { self.earlier_found.as_mut() } else { Some(&mut self.earlier_rows) };
        if let Some(pages) = pages {
            let (q, after) = (pages.q.clone(), pages.again());
            self.read_sessions(q, after);
        }
    }

    /// The pages of earlier sessions a search for `q` reads, or every
    /// earlier session's when `q` is empty.
    fn earlier_pages(&mut self, q: &str) -> Option<&mut crate::earlier::Pages> {
        if q.is_empty() {
            Some(&mut self.earlier_rows)
        } else {
            self.earlier_found.as_mut().filter(|f| f.q == q)
        }
    }

    /// Read the page of earlier sessions after `after`, when one is to be
    /// read, for the pages a search for `q` reads.
    fn read_sessions(&mut self, q: String, after: Option<crate::earlier::After>) {
        let Some(after) = after else { return };
        let call = Call::Read {
            what: "sessions".into(),
            unit: String::new(),
            pane: None,
            before: None,
            after,
            q: (!q.is_empty()).then(|| q.clone()),
        };
        let id = self.tell(call, Then::Sessions { q: q.clone() }).ok();
        if let Some(pages) = self.earlier_pages(&q) {
            pages.sent(id);
        }
    }

    pub fn view(&self, id: u32) -> Option<&PaneView> {
        self.panes.iter().chain(&self.sign_in).find(|p| p.id == id)
    }

    pub fn view_mut(&mut self, id: u32) -> Option<&mut PaneView> {
        self.panes.iter_mut().chain(&mut self.sign_in).find(|p| p.id == id)
    }

    /// The judge panes of an Eval, listed under it.
    pub fn judges(&self, eval: &str) -> Vec<&PaneView> {
        self.panes.iter().filter(|p| p.judge.as_deref() == Some(eval)).collect()
    }

    pub fn pane_infos(&self) -> Vec<PaneInfo> {
        self.panes.iter().map(PaneView::info).collect()
    }

    pub fn pane_turns(&self) -> Vec<Option<Turn>> {
        self.panes.iter().map(|p| p.turn).collect()
    }

    /// Why a new agent of this harness is not offered, as a words key, by
    /// this link's setup view: only one installed with Weft's plugin in it
    /// is. One being asked again keeps its last answer meanwhile.
    pub fn not_ready(&self, harness: &str) -> Option<&'static str> {
        use weft_core::onboarding::State;
        let Some(view) = &self.setup else { return Some("settings.apps.checking") };
        match view.rows.iter().find(|r| r.name == harness).map(|r| &r.state) {
            Some(State::Checking) => {
                self.settled.get(harness).map_or(Some("settings.apps.checking"), State::not_ready)
            }
            _ => view.not_ready(harness),
        }
    }

    pub fn readiness_of(&self, harness: &str) -> Readiness {
        match self.readiness.get(harness).and_then(Value::as_str) {
            Some(w) => Readiness::of_word(Some(w)),
            None => Readiness::Ready,
        }
    }

    /// Write `call` to the daemon; its answer is taken by [`ProjectClient::pump`].
    pub(crate) fn send(&mut self, call: Call) -> Result<u64> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let link = self.link.as_ref().ok_or_else(|| anyhow!("{}", not_connected()))?;
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        link.out
            .send(Line::Call { id, call }.encode())
            .map_err(|_| anyhow!("{}", not_connected()))?;
        Ok(id)
    }

    /// Write `call`, keeping what its answer is for.
    pub fn tell(&mut self, call: Call, then: Then) -> Result<u64> {
        let call = call.once();
        let act = match &call {
            Call::Once { act, .. } => Some(act.clone()),
            _ => None,
        };
        self.owe(call, Owed { then, since: Instant::now(), act })
    }

    fn owe(&mut self, call: Call, owed: Owed) -> Result<u64> {
        let id = self.send(call)?;
        if let Some(act) = &owed.act {
            self.sent.insert(act.clone(), id);
        }
        self.owed.insert(id, owed);
        Ok(id)
    }

    /// Connected again in the place of `before`: ask what became of each act
    /// it was not answered. None is sent again.
    pub fn ask_after(&mut self, before: &mut ProjectClient) {
        before.lose();
        for owed in std::mem::take(&mut before.unsettled) {
            let act = owed.act.clone().unwrap_or_default();
            let _ = self.owe(Call::Became { act }, owed);
        }
    }

    /// The acts sent and not answered, by their ids.
    pub fn owed_acts(&self) -> impl Iterator<Item = &String> {
        self.owed.values().filter_map(|o| o.act.as_ref())
    }

    /// Whether an act goes on: its answer is to come, or a job it began runs.
    pub fn works(&self, act: &str) -> bool {
        let is = |o: &Owed| o.act.as_deref() == Some(act);
        self.owed.values().any(is)
            || self.unsettled.iter().any(is)
            || self.sent.get(act).is_some_and(|id| self.job_of_call(*id).is_some())
    }

    /// The answer to call `id`, still to come, is for `then`: a yes that
    /// waits says what it does.
    pub fn owed_for(&mut self, id: u64, then: Then) {
        if let Some(owed) = self.owed.get_mut(&id) {
            owed.then = then;
        }
    }

    /// Whether an answer for `then` is still to come.
    pub fn owes(&self, then: &Then) -> bool {
        self.owed.values().any(|o| o.then == *then)
    }

    /// Whether any answer still to come is for something `kind` picks.
    pub fn owes_any(&self, kind: impl Fn(&Then) -> bool) -> bool {
        self.owed.values().any(|o| kind(&o.then))
    }

    /// Every answer still to come: what it is for, and since when.
    pub fn owed(&self) -> impl Iterator<Item = (&Then, Instant)> {
        self.owed.values().map(|o| (&o.then, o.since))
    }

    /// Every answer still to come, by its call: what it is for, and since
    /// when.
    pub fn owed_calls(&self) -> impl Iterator<Item = (u64, &Then, Instant)> {
        self.owed.iter().map(|(id, o)| (*id, &o.then, o.since))
    }

    /// A job as the daemon says it now: kept by its id, in the place of one
    /// that failed on the same thing. One that ended well goes, its result
    /// shown where it was; one that failed stays, and is said in the bar
    /// when no wait of this window shows it.
    fn take_job(&mut self, mut job: Job) {
        let now = Instant::now();
        let at = match self.jobs.iter().position(|p| p.job.id == job.id) {
            Some(i) => {
                let p = &mut self.jobs[i];
                if job.call.is_none() {
                    job.call = p.job.call;
                }
                if p.failed().is_some() {
                    return;
                }
                p.job = job;
                p.got = now;
                i
            }
            None => {
                self.jobs.retain(|p| {
                    p.failed().is_none() || p.job.kind != job.kind || p.job.on != job.on
                });
                self.jobs.push(crate::waiting::Progress::of(job, now));
                self.jobs.len() - 1
            }
        };
        let p = &self.jobs[at];
        if p.job.end.as_ref().is_some_and(|e| e.ok) {
            self.jobs.remove(at);
            return;
        }
        // A refusal of this window's own call says it, where it was asked.
        let asked_here = p.job.call.is_some_and(|id| self.owed.contains_key(&id));
        if !asked_here
            && SAID_IN_THE_BAR.contains(&p.job.kind.as_str())
            && let Some(said) = p.failure()
        {
            self.jobs_failed.push(said);
        }
    }

    /// The job running that the call `id` began.
    pub fn job_of_call(&self, id: u64) -> Option<&crate::waiting::Progress> {
        self.jobs.iter().find(|p| p.running() && p.job.call == Some(id))
    }

    /// The first job running that `pick` picks.
    pub fn job(&self, pick: impl Fn(&Job) -> bool) -> Option<&crate::waiting::Progress> {
        self.jobs.iter().find(|p| p.running() && pick(&p.job))
    }

    /// The job that failed that `pick` picks, still shown.
    pub fn job_failed(&self, pick: impl Fn(&Job) -> bool) -> Option<&crate::waiting::Progress> {
        self.jobs.iter().find(|p| p.failed().is_some() && pick(&p.job))
    }

    /// The person acted again on what failed: its failure goes.
    pub fn forget_failed(&mut self, pick: impl Fn(&Job) -> bool) {
        self.jobs.retain(|p| p.failed().is_none() || !pick(&p.job));
    }

    /// The folder being made ready for RingFrame, while it is.
    pub fn preparing(&self) -> Option<&crate::waiting::Progress> {
        self.job(|j| j.kind == "prepare")
    }

    /// Whether a job runs here.
    pub fn jobs_run(&self) -> bool {
        self.jobs.iter().any(crate::waiting::Progress::running)
    }

    /// Take every line the daemon sent since: events change this project, a
    /// read is kept in [`ProjectClient::read`], and every other answer is
    /// handed back with what it was for. What changed, the panes whose
    /// output came, and the answers. A link that broke is dropped, so the
    /// project is connected again.
    pub fn pump(&mut self) -> Pumped {
        let mut p = Pumped::default();
        loop {
            let next = match &self.link {
                Some(link) => link.inbox.try_recv(),
                None => return p,
            };
            match next {
                // Output redraws its pane's terminal, not the window.
                Ok(Line::Event(Event::Output { pane, seq, bytes })) => {
                    self.take(Line::Event(Event::Output { pane, seq, bytes }));
                    if !p.output.contains(&pane) {
                        p.output.push(pane);
                    }
                }
                Ok(line) => {
                    // What an agent says comes in pieces, and is read whole.
                    if !matches!(&line, Line::Event(Event::Said { .. })) {
                        p.changed = true;
                        let voice =
                            matches!(&line, Line::Event(Event::Voice { .. } | Event::Heard { .. }));
                        p.moved |= matches!(&line, Line::Event(_)) && !voice;
                    }
                    if let Some(a) = self.take(line) {
                        p.answered.push(a);
                    }
                }
                Err(TryRecvError::Empty) => return p,
                Err(TryRecvError::Disconnected) => {
                    self.lose();
                    p.changed = true;
                    return p;
                }
            }
        }
    }

    /// The daemon went: no answer it owed will come over this link. What it
    /// was asked to change is asked after on the next.
    fn lose(&mut self) {
        self.lost = Some(crate::tree_view::now_millis());
        (self.link, self.sign_in) = (None, None);
        self.unsettled.extend(self.owed.drain().map(|(_, o)| o).filter(|o| o.act.is_some()));
        self.jobs.clear();
        self.told.clear();
        self.earlier_rows.sent(None);
        if let Some(found) = &mut self.earlier_found {
            found.sent(None);
        }
    }

    /// One line from the daemon; an answer, with what it was for.
    pub fn take(&mut self, line: Line) -> Option<Answered> {
        let event = match line {
            Line::Event(e) => e,
            Line::Result { id, result } => {
                let Owed { then, act, .. } = self.owed.remove(&id)?;
                if let Then::Sessions { q } = then {
                    let after = self.earlier_pages(&q).and_then(|p| p.answered(id, &result));
                    self.read_sessions(q, after);
                    return None;
                }
                self.refused.remove(&then);
                if then.is_kept() {
                    self.read.insert(then, result);
                    return None;
                }
                return Some(Answered { then, act, answer: Ok(result), code: String::new() });
            }
            Line::Error { id, message, code } => {
                let Owed { then, act, .. } = self.owed.remove(&id)?;
                // What is shown of a refusal is a few words, by its code.
                let said = weft_core::words::refused(&code).to_string();
                if matches!(then, Then::SkipAdd { .. }) {
                    self.skip_refused = Some(said);
                    return None;
                }
                if let Then::Sessions { q } = &then {
                    if let Some(pages) = self.earlier_pages(q) {
                        pages.refused(id, &said);
                    }
                    return None;
                }
                // A read that failed says why where it would be shown, until
                // it is read again.
                if then.is_kept() || matches!(then, Then::Conversation { .. } | Then::Older { .. })
                {
                    self.refused.insert(then.clone(), said);
                }
                if then.is_kept() {
                    return None;
                }
                return Some(Answered { then, act, answer: Err(message), code });
            }
            Line::Call { .. } => return None,
        };
        match event {
            Event::Session { state } => self.take_session(&state),
            Event::Output { pane, seq, bytes } => {
                if let Some(p) = self.view_mut(pane) {
                    p.output(seq, &bytes);
                }
            }
            Event::Turbo { on } => self.turbo = on,
            Event::Config { config } => {
                self.config = Some(config);
                // What RingFrame said of the rules may no longer hold.
                self.read.retain(|then, _| *then != Then::Rules);
                self.refused.retain(|then, _| !then.is_settings());
            }
            Event::StartAtLogin { on } => self.start_at_login = on,
            Event::Reopened { since } => self.reopened_since = since,
            Event::Closed => self.closed = true,
            Event::Update { version } => self.update = version,
            Event::Notices { away } => self.away = away,
            Event::Presence { .. } | Event::RemoteAct { .. } | Event::Signal(_) => {}
            Event::Voice { view } => self.voice = Some(view),
            Event::Heard { listening, text, open, done, fault } => {
                let words = weft_core::voice::Heard { text, open };
                self.heard.push(Heard { listening, words, done, fault });
            }
            Event::Remote { view } => {
                self.remote = Some(view);
                self.remotes += 1;
            }
            Event::Units { units, records, work } => {
                self.units = units;
                self.records = records;
                self.work = work;
                self.boards += 1;
            }
            Event::Pending { id, pane, what, why, payload, go } => {
                self.stage(Staged { id, pane, what, why, payload, go });
            }
            Event::Progress { job } => self.take_job(job),
            Event::Resolved { id, .. } => self.waiting.retain(|w| w.id != id),
            Event::Readiness { states } => self.readiness = states,
            Event::Weave { state } => {
                let state = TeamView::read(&state);
                match self.weaves.iter_mut().find(|w| w.weave == state.weave) {
                    _ if state.gone => self.weaves.retain(|w| w.weave != state.weave),
                    Some(kept) => *kept = state,
                    None => {
                        self.weaves.push(state);
                        self.weaves.sort_by(|a, b| a.weave.cmp(&b.weave));
                    }
                }
            }
            Event::Setup { view } => {
                self.setup = serde_json::from_value(view).ok();
                let answered = self.setup.iter().flat_map(|v| &v.rows);
                for r in answered.filter(|r| r.state != weft_core::onboarding::State::Checking) {
                    self.settled.insert(r.name.clone(), r.state.clone());
                }
            }
            Event::Workspace { setup } => self.needs = setup,
            Event::Agents { changed, gone, earlier, zone } => {
                weft_core::sessions::apply(&mut self.sessions, &changed, &gone);
                self.zone = zone;
                self.earlier_moved(earlier);
            }
            // What the daemon no longer sends, or does not send to a window.
            #[allow(unreachable_patterns)]
            _ => {}
        }
        None
    }

    /// Start a new agent (or resume `session`); its pane comes in the answer.
    pub fn spawn(
        &mut self,
        harness: &str,
        account: Option<&str>,
        session: Option<&str>,
    ) -> Result<u64> {
        let (name, session_id) = (harness.to_string(), session.map(str::to_string));
        let account = account.map(str::to_string);
        let call = Call::StartSession { harness: name, session: session_id, folder: None, account };
        let then =
            Then::Started { harness: harness.to_string(), session: session.map(str::to_string) };
        self.tell(call, then)
    }

    pub fn input(&mut self, pane: u32, bytes: &[u8]) -> Result<()> {
        if let Some(p) = self.view_mut(pane) {
            p.scroll_to_bottom();
        }
        self.send(Call::Input { pane, bytes: bytes.to_vec() }).map(|_| ())
    }

    /// A message the person wrote, for the agent in this pane.
    pub fn say(
        &mut self,
        pane: u32,
        text: &str,
        step: Option<Step>,
        files: Vec<PathBuf>,
    ) -> Result<()> {
        if let Some(p) = self.view_mut(pane) {
            p.scroll_to_bottom();
        }
        let text = text.to_string();
        let verb =
            weft_proto::SessionVerb::Prompt { text: text.clone(), step, files: files.clone() };
        self.tell(Call::Session { pane, verb }, Then::Said { pane, text, step, files }).map(|_| ())
    }

    pub fn scroll(&mut self, pane: u32, delta: i32) {
        if let Some(p) = self.view_mut(pane) {
            p.scroll(delta);
        }
    }

    /// Give `pane` the size its place on screen holds, telling the daemon
    /// once per size.
    pub fn resize(&mut self, pane: u32, rows: u16, cols: u16) -> Result<()> {
        if let Some(p) = self.view_mut(pane) {
            p.resize(rows, cols);
        }
        if self.told.get(&pane) == Some(&(rows, cols)) {
            return Ok(());
        }
        self.send(Call::Resize { pane, rows, cols })?;
        self.told.insert(pane, (rows, cols));
        Ok(())
    }

    pub fn close_pane(&mut self, pane: u32) -> Result<()> {
        self.tell(Call::CloseAgent { pane }, Then::Refusal).map(|_| ())
    }

    /// One of the machine's settings set, or taken out; every client is told
    /// the settings that follow.
    pub fn set_config(&mut self, key: &[impl AsRef<str>], value: Option<Value>) -> Result<u64> {
        let key = key.iter().map(|k| k.as_ref().to_string()).collect();
        self.tell(Call::ConfigSet { scope: "machine".into(), key, value }, Then::Refusal)
    }

    /// The machine's turbo, as `config.toml` says: off until it is turned on.
    pub fn machine_turbo(&self) -> bool {
        self.config.as_ref().and_then(|c| c["machine"]["turbo"].as_bool()).unwrap_or(false)
    }

    /// Notifications opened or cleared here, gone on every device.
    pub fn put_away(&mut self, notices: Vec<(String, i64)>) -> Result<u64> {
        self.tell(Call::PutAway { notices }, Then::Refusal)
    }

    pub fn set_start_at_login(&mut self, on: bool, program: &str, path: &str) -> Result<u64> {
        let call = Call::StartAtLogin { on, program: program.to_string(), path: path.to_string() };
        self.tell(call, Then::Refusal)
    }

    pub fn act(
        &mut self,
        act: &str,
        unit: Option<&str>,
        text: Option<&str>,
        eval: Option<&str>,
    ) -> Result<u64> {
        let call = Call::Act {
            act: act.to_string(),
            unit: unit.map(str::to_string),
            text: text.map(str::to_string),
            eval: eval.map(str::to_string),
            draft: None,
        };
        self.tell(call, Then::Refusal)
    }

    /// One of a team's verbs, from the person: never a lead's.
    pub fn weave(&mut self, verb: weft_proto::WeaveVerb, name: &str) -> Result<u64> {
        use weft_proto::WeaveVerb as V;
        let (said, pane) = match &verb {
            V::Start { .. } => ("start", None),
            V::Stop { .. } => ("stop", None),
            V::StopTest { .. } => ("stop_test", None),
            V::Make { .. } => ("make", None),
            V::Test { .. } => ("test", None),
            V::Apply { pane, .. } => ("apply", Some(*pane)),
            V::Delete { .. } => ("delete", None),
            V::Run { .. } => ("run", None),
            _ => ("other", None),
        };
        let then = Then::Weave { name: name.to_string(), verb: said, pane };
        self.tell(Call::Weave { pane: None, token: None, verb }, then)
    }

    /// Seal the work an Eval judged, as decided in the Seal's dialog, with
    /// the person's answers to the Eval's questions, when it asked any, and
    /// a Git note when they ticked it.
    pub fn seal(
        &mut self,
        eval: &str,
        disposition: &str,
        reason: Option<&str>,
        answers: Option<Vec<weft_core::ask::SealAnswer>>,
        git_note: bool,
    ) -> Result<u64> {
        let call = Call::Act {
            act: "seal".into(),
            unit: None,
            text: Some(disposition.to_string()),
            eval: Some(eval.to_string()),
            draft: Some(weft_core::ask::Draft {
                reason: reason.map(str::to_string),
                answers,
                git_note,
            }),
        };
        self.tell(call, Then::Refusal)
    }

    /// Read `what` of `unit` (or of `pane`), once: asked again only after the
    /// last one is answered.
    pub fn read(&mut self, what: &str, unit: &str, pane: Option<u32>, then: Then) -> Result<()> {
        if self.owes(&then) {
            return Ok(());
        }
        // What was read before may no longer hold: nothing is shown until it is read again.
        self.read.remove(&then);
        self.refused.remove(&then);
        let call = Call::Read {
            what: what.to_string(),
            unit: unit.to_string(),
            pane,
            before: None,
            after: None,
            q: None,
        };
        self.tell(call, then).map(|_| ())
    }

    /// Read a pane's conversation, or a `session`'s that no pane holds: its
    /// newest page, the page before `before`, or what was added after
    /// `after`; once, until answered.
    pub fn conversation(
        &mut self,
        pane: u32,
        whose: Option<crate::store::Apart>,
        before: Option<String>,
        after: Option<String>,
    ) -> Result<()> {
        let then =
            if before.is_some() { Then::Older { pane } } else { Then::Conversation { pane } };
        if self.owes(&then) {
            return Ok(());
        }
        use crate::store::Apart;
        let (what, pane, unit) = match whose {
            None => ("conversation", Some(pane), String::new()),
            Some(Apart::Past(key)) => ("conversation", None, key),
            Some(Apart::Child { pane, id }) => ("child", Some(pane), id),
        };
        let call = Call::Read { what: what.to_string(), pane, unit, before, after, q: None };
        self.tell(call, then).map(|_| ())
    }

    /// Read `what` of `unit` again, keeping what was read before until the
    /// answer comes: for what moves while it is shown.
    pub fn reread(&mut self, what: &str, unit: &str, then: Then) -> Result<()> {
        if self.owes(&then) {
            return Ok(());
        }
        let call = Call::Read {
            what: what.to_string(),
            unit: unit.to_string(),
            pane: None,
            before: None,
            after: None,
            q: None,
        };
        self.tell(call, then).map(|_| ())
    }

    pub fn resolve(&mut self, pending: &str, yes: bool, then: Then) -> Result<u64> {
        let call = Call::Resolve { pending: pending.to_string(), yes };
        self.tell(call, then)
    }

    pub fn setup(&mut self, act: &str, harness: &str, account: &str, path: &str) -> Result<()> {
        let call = Call::Setup {
            act: act.to_string(),
            harness: harness.to_string(),
            path: path.to_string(),
            account: account.to_string(),
            light: false,
        };
        // An account's name or its leaving is no update.
        let then = match act {
            "account_rename" | "account_remove" => Then::Refusal,
            _ => Then::Setup { act: act.to_string(), target: harness.to_string() },
        };
        self.tell(call, then).map(|_| ())
    }

    /// Open `harness`'s own login: what it prints, and what the person types,
    /// go through a pane of its own, on the light sheet when `light`.
    pub fn sign_in(&mut self, harness: &str, whose: Whose, light: bool) -> Result<()> {
        let (act, account, path) = match &whose {
            Whose::Account(id) => ("sign_in", id.clone(), String::new()),
            Whose::New(name) => ("account_add", String::new(), name.clone()),
        };
        let (act, harness_name) = (act.to_string(), harness.to_string());
        let call = Call::Setup { act, harness: harness_name, path, account, light };
        self.told.remove(&SIGN_IN);
        self.tell(call, Then::SignIn)?;
        self.sign_in = Some(PaneView::new(SIGN_IN, harness.to_string()));
        self.signs_in = whose;
        Ok(())
    }

    pub fn end_sign_in(&mut self) -> Result<()> {
        let act = "sign_in_close".to_string();
        let call = Call::Setup {
            act,
            harness: String::new(),
            path: String::new(),
            account: String::new(),
            light: false,
        };
        self.sign_in = None;
        self.tell(call, Then::Refusal).map(|_| ())
    }

    /// A login is over: the one that shows, unless a newer one took its place.
    pub fn signed_in(&mut self) {
        if !self.owes_any(|then| *then == Then::SignIn) {
            self.sign_in = None;
        }
    }

    pub fn remote_act(&mut self, act: Value) -> Result<()> {
        self.tell(Call::Remote { act }, Then::Refusal).map(|_| ())
    }

    /// The folder the person picked, made ready if it has no Git.
    pub fn prepare(&mut self) -> Result<()> {
        self.tell(Call::Prepare, Then::Refusal).map(|_| ())
    }

    /// Close the project everywhere. A daemon from before it could, until it
    /// updates, answers nothing: it is not asked.
    pub fn close_project(&mut self) -> Result<()> {
        if self.version.is_none() {
            let about = [("project", self.name.as_str())];
            return Err(anyhow!(weft_core::words::fill("why.close_older", &about)));
        }
        self.tell(Call::CloseProject, Then::Refusal).map(|_| ())
    }

    pub fn stop_agents(&mut self) {
        let ids: Vec<u32> = self.panes.iter().map(|p| p.id).collect();
        for pane in ids.into_iter().rev() {
            let _ = self.close_pane(pane);
        }
    }

    /// Leave the daemon, without stopping anything, once every call queued
    /// has been written.
    pub fn detach(&mut self) {
        let _ = self.send(Call::Detach);
        if let Some(link) = self.link.take() {
            link.close();
        }
        self.owed.clear();
    }
}

/// Why a call could not be made.
fn not_connected() -> &'static str {
    weft_core::words::word("desktop.not_connected")
}

/// Start or join the daemon when none is listening: `weft --daemon`, which
/// goes through Weft's service when "Start at login" installed it.
fn start_server() -> Result<()> {
    let mut cmd = detached(&find_weft_exe()?, &["--daemon"]);
    let mut child = cmd.stdout(std::process::Stdio::piped()).spawn()?;
    let out = child.stdout.take().ok_or_else(|| anyhow!("the session server said nothing"))?;
    let (said, heard) = channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = std::io::BufRead::read_line(&mut std::io::BufReader::new(out), &mut line);
        let _ = said.send(line);
    });
    reaped(child);
    match heard.recv_timeout(Duration::from_secs(5)) {
        Ok(line) if line.contains("listening") => Ok(()),
        _ => Err(anyhow!("the session server did not come up")),
    }
}

/// Wait for a `weft` this app started, off every thread that draws, so it
/// does not linger as a zombie once it ends.
fn reaped(mut child: std::process::Child) {
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

/// `weft` run with `args` in a session of its own, so it outlives this app,
/// saying nothing.
fn detached(weft: &Path, args: &[&str]) -> std::process::Command {
    use std::os::unix::process::CommandExt;
    let mut cmd = std::process::Command::new(weft);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    unsafe {
        cmd.pre_exec(|| {
            libc_setsid();
            Ok(())
        });
    }
    cmd
}

/// The installed `weft` under `home` when it is another version than this
/// app: `~/.local/bin/weft` links into `~/.fab7/weft/versions/<version>`.
pub fn newer_weft(home: &Path) -> Option<PathBuf> {
    let link = home.join(".local/bin/weft");
    let real = link.canonicalize().ok()?;
    let versions = home.join(".fab7/weft/versions").canonicalize().ok()?;
    let version = real.strip_prefix(&versions).ok()?.components().next()?;
    (version.as_os_str() != env!("CARGO_PKG_VERSION")).then_some(link)
}

/// Open the app `weft` came with, in place of this one.
pub fn open_app_of(weft: &Path) -> Result<()> {
    reaped(detached(weft, &[]).spawn()?);
    Ok(())
}

/// The `weft` beside this app, by its real path: the one of its version.
fn own_weft() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let weft = exe.with_file_name("weft");
    weft.is_file().then_some(weft)
}

/// The `weft` this app came with: beside it, else where Weft installs it.
pub fn find_weft_exe() -> Result<PathBuf> {
    if let Ok(cur) = std::env::current_exe() {
        let sibling = cur.with_file_name("weft");
        if sibling.is_file() {
            return Ok(sibling);
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        for rel in [".local/bin/weft", ".fab7/bin/weft"] {
            let candidate = home.join(rel);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Ok(PathBuf::from("weft"))
}

fn libc_setsid() {
    unsafe extern "C" {
        fn setsid() -> i32;
    }
    unsafe {
        setsid();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(id: &str, kind: &str, work: &str, age_ms: u64) -> Job {
        serde_json::from_value(serde_json::json!({
            "id": id, "kind": kind, "on": {"work": work}, "age_ms": age_ms,
            "steps": [{"key": "step.reading_change", "state": "now", "ms": 1000,
                       "done": 38, "total": 103, "unit": "files"}],
        }))
        .unwrap()
    }

    /// Opening a project, the daemon names the jobs that run: they show at
    /// once, timed from their age, and each keeps its time as it moves.
    #[test]
    fn the_jobs_come_with_the_project_and_keep_their_time() {
        let mut c = ProjectClient::disconnected("/work/weft", "weft");
        c.take_opened(&serde_json::json!({"jobs": [job("job_1", "eval_open", "ask_1", 18_000)]}));
        let first = c.jobs[0].since;
        assert!(first.elapsed() >= Duration::from_secs(18), "begun 18 s ago");
        assert!(c.opens_eval(Some("ask_1")));
        c.take(Line::Event(Event::Progress { job: job("job_1", "eval_open", "ask_1", 19_000) }));
        c.take(Line::Event(Event::Progress { job: job("job_2", "seal", "ask_3", 500) }));
        assert_eq!(c.jobs.len(), 2);
        assert_eq!(c.jobs[0].since, first, "the same job keeps its time");
        // Ended well: it goes.
        let mut done = job("job_1", "eval_open", "ask_1", 20_000);
        done.end = Some(weft_proto::JobEnd { ok: true, why: None });
        c.take(Line::Event(Event::Progress { job: done }));
        assert!(!c.opens_eval(Some("ask_1")));
        assert!(c.jobs_failed.is_empty());
    }

    /// A job that failed stays, said once in the bar when no wait here
    /// asked for it, until one on the same thing begins or the person acts.
    #[test]
    fn a_failed_job_stays_and_is_said_once() {
        let mut c = ProjectClient::disconnected("/work/weft", "weft");
        let mut failed = job("job_1", "eval_open", "ask_1", 3_000);
        failed.end = Some(weft_proto::JobEnd { ok: false, why: Some("git exited 128".into()) });
        c.take_opened(&serde_json::json!({"jobs": [failed.clone()]}));
        let said = weft_core::words::fill("wait.could_not_open_eval", &[("why", "git exited 128")]);
        assert_eq!(c.jobs_failed, vec![said]);
        c.take(Line::Event(Event::Progress { job: failed }));
        assert_eq!(c.jobs_failed.len(), 1, "said once");
        assert!(c.job_failed(|j| j.kind == "eval_open").is_some());
        assert!(!c.opens_eval(Some("ask_1")), "it no longer runs");
        // Opened again: the new job takes the failed one's place.
        c.take(Line::Event(Event::Progress { job: job("job_2", "eval_open", "ask_1", 400) }));
        assert!(c.job_failed(|j| j.kind == "eval_open").is_none());
        assert_eq!(c.jobs.len(), 1);
        // Acted on: forgotten.
        let mut again = job("job_2", "eval_open", "ask_1", 900);
        again.end = Some(weft_proto::JobEnd { ok: false, why: Some("no".into()) });
        c.take(Line::Event(Event::Progress { job: again }));
        c.forget_failed(|j| j.on.work.as_deref() == Some("ask_1"));
        assert!(c.jobs.is_empty());
    }

    /// An Eval dialog's payload says what it will read; it types nothing.
    #[test]
    fn an_eval_dialogs_payload_says_what_it_reads_and_types_nothing() {
        let staged = |payload: &[u8]| Staged {
            id: "p1".into(),
            pane: 0,
            what: String::new(),
            why: String::new(),
            payload: payload.to_vec(),
            go: None,
        };
        let eval = staged(br#"{"reads": {"commits": 3, "files": 14}}"#);
        assert_eq!(eval.data().unwrap()["reads"]["files"], 14);
        assert!(eval.typed().is_empty());
        let prompt = staged(b"{ not json, a prompt");
        assert!(prompt.data().is_none());
        assert_eq!(prompt.typed(), b"{ not json, a prompt");
    }

    /// A dialog the daemon says again, under the same id, takes the place of
    /// the one it was: it is never shown twice.
    #[test]
    fn a_dialog_said_again_replaces_the_one_with_its_id() {
        let pending = |id: &str, files: u64| {
            Line::Event(Event::Pending {
                id: id.into(),
                pane: u32::MAX,
                what: "Eval this work?".into(),
                why: String::new(),
                payload: serde_json::to_vec(&serde_json::json!({"reads": {"files": files}}))
                    .unwrap(),
                go: None,
            })
        };
        let mut c = ProjectClient::disconnected("/work/weft", "weft");
        c.take(pending("p1", 14_181));
        c.take(pending("p2", 3));
        c.take(pending("p1", 13_852));
        let ids: Vec<&str> = c.waiting.iter().map(|w| w.id.as_str()).collect();
        assert_eq!(ids, ["p1", "p2"], "once each, in its place");
        assert_eq!(c.waiting[0].data().unwrap()["reads"]["files"], 13_852, "as said again");
        // Said again as a project opens: the same.
        let again = weft_proto::pending_json("p2", u32::MAX, "Eval", "", b"x", None);
        c.take_opened(&serde_json::json!({ "pendings": [again] }));
        assert_eq!(c.waiting.len(), 2);
        assert_eq!(c.waiting[1].payload, b"x");
    }

    /// A line is asked for once while it is written, and one refused says why
    /// until another is asked for.
    #[test]
    fn a_line_refused_says_why() {
        let mut c = ProjectClient::disconnected("/work/weft", "weft");
        c.owed.insert(
            7,
            Owed {
                then: Then::SkipAdd { file: ".gitignore".into(), line: "/a/".into() },
                since: Instant::now(),
                act: None,
            },
        );
        assert!(c.skip_add(".gitignore", "/a/").unwrap().is_none(), "once while it is written");
        c.take(Line::Error { id: 7, code: "refused".into(), message: "read-only".into() });
        assert_eq!(c.skip_refused.as_deref(), Some("RingFrame said no"));
    }

    /// A `weft` this app starts is waited for once it ends, so none lingers
    /// as a zombie: one that found a daemon already listening ends at once.
    #[test]
    fn a_weft_this_app_started_is_reaped_when_it_ends() {
        let child = std::process::Command::new("/bin/sh").args(["-c", "exit 0"]).spawn().unwrap();
        let pid = child.id().to_string();
        reaped(child);
        let gone = || {
            !std::process::Command::new("/bin/kill")
                .args(["-0", &pid])
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap()
                .success()
        };
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while !gone() {
            assert!(std::time::Instant::now() < until, "{pid} is still there, unreaped");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_newer_weft_is_the_installed_one_of_another_version() {
        let home = std::env::temp_dir().join(format!("weft-newer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let bin = home.join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        assert_eq!(newer_weft(&home), None, "nothing installed");
        let link = bin.join("weft");
        for (version, newer) in [(env!("CARGO_PKG_VERSION"), false), ("99.0.0", true)] {
            let folder = home.join(".fab7/weft/versions").join(version);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("weft"), "").unwrap();
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(folder.join("weft"), &link).unwrap();
            assert_eq!(newer_weft(&home), newer.then(|| link.clone()), "{version}");
        }
        let _ = std::fs::remove_dir_all(&home);
    }
}
