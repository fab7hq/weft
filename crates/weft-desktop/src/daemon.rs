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
use weft_core::routing::Routing;
use weft_core::session::{Mark, Runs, Session};
use weft_core::steps::Step;
use weft_core::turns::Turn;
use weft_core::work::Work;
use weft_proto::team::TeamView;
use weft_proto::{
    Call, Event, Job, Line, Lines, PROTOCOL, SIGN_IN, clear_dead, is_live, socket_path,
};

mod asks;
mod owed;
mod pane;
mod start;
#[cfg(test)]
mod tests;

pub use owed::*;
pub use pane::*;
pub use start::*;

mod jobs;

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
    /// It takes no more sound.
    pub closed: bool,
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
        match line {
            Line::Event(event) => {
                self.take_event(event);
                None
            }
            Line::Result { id, result } => self.take_result(id, result),
            Line::Error { id, message, code } => self.take_refusal(id, message, code),
            Line::Call { .. } => None,
        }
    }

    /// An answer: kept when a page reads it, else handed on with what it was
    /// for.
    fn take_result(&mut self, id: u64, result: Value) -> Option<Answered> {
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
        Some(Answered { then, act, answer: Ok(result), code: String::new() })
    }

    /// A refusal: kept where it is shown, else handed on with what it was for.
    fn take_refusal(&mut self, id: u64, message: String, code: String) -> Option<Answered> {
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
        if then.is_kept() || matches!(then, Then::Conversation { .. } | Then::Older { .. }) {
            self.refused.insert(then.clone(), said);
        }
        if then.is_kept() {
            return None;
        }
        Some(Answered { then, act, answer: Err(message), code })
    }

    /// What the daemon says of the project, copied as it is.
    fn take_event(&mut self, event: Event) {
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
            Event::Heard { listening, text, open, closed, done, fault } => {
                let words = weft_core::voice::Heard { text, open };
                self.heard.push(Heard { listening, words, closed, done, fault });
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
            Event::Weave { state } => self.take_team(TeamView::read(&state)),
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
    }

    /// A team as it stands now, in its place among the others, or gone.
    fn take_team(&mut self, state: TeamView) {
        match self.weaves.iter_mut().find(|w| w.weave == state.weave) {
            _ if state.gone => self.weaves.retain(|w| w.weave != state.weave),
            Some(kept) => *kept = state,
            None => {
                self.weaves.push(state);
                self.weaves.sort_by(|a, b| a.weave.cmp(&b.weave));
            }
        }
    }
}
