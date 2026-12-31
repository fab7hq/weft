//! The loop (remote.md §5): it owns all state and is fed by one channel, from
//! the daemon's clients, the WebSockets, the tunnel and the account thread.
//! Nothing it does waits on the network.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use ed25519_dalek::VerifyingKey;
use serde_json::{Value, json};
use weft_proto::{Call, Event};

use crate::account::{Account, Probe, Report, SignIn};
use crate::agents;
use crate::daemon::{self, CONTROL, Heard};
use crate::devices::{self, Devices, Gate};
use crate::health::{Act, Recovery};
use crate::socket::{self, Outbox, Socket};
use crate::store::{self, Machine};
use crate::tool::Tool;
use crate::tunnel::{self, Tunnel, TunnelEvent};
use crate::view::View;

mod protocol;

/// The remote protocol's version.
pub const VERSION: u64 = 3;
/// The most conversations a device may follow at once: one to each of its
/// panes.
pub const PANES: usize = 4;
/// How long the person has to answer a device asking to be allowed.
const ASK_WITHIN: Duration = Duration::from_secs(120);

/// Where everything is, and who is trusted.
pub struct Settings {
    /// `~/.fab7/weft`: `config.toml`, `projects.json`, `remote/`.
    pub weft: PathBuf,
    /// The daemon's socket.
    pub socket: PathBuf,
    pub account: Account,
    /// Fab7's assertion key.
    pub key: VerifyingKey,
    /// Whether a new tunnel name is published at its own name servers.
    pub names: fn(&str) -> crate::names::Lookup,
}

impl Settings {
    /// This machine's.
    pub fn here() -> Self {
        Settings {
            weft: store::weft_dir(),
            socket: weft_proto::socket_path(),
            account: Account::new(),
            key: devices::fab7_key(),
            names: crate::names::published,
        }
    }
}

pub enum Wake {
    Daemon(Heard),
    Socket(Socket),
    /// What the tunnel of this number did.
    Tunnel(u32, TunnelEvent),
    SignIn(SignIn),
    Tick,
    /// A push service said a device's subscription is gone.
    PushGone(crate::push::Gone),
    /// The service said this machine is no longer on an account.
    Left,
    /// What became of a report of this address.
    Reported(String, Result<Report, String>),
    /// What this address answered from outside.
    Probed(String, Probe),
    /// Whether the network answered, with no tunnel up to look at.
    Network(bool),
    /// What this address's own name servers said of its name.
    Named(String, crate::names::Lookup),
}

impl From<crate::push::Gone> for Wake {
    fn from(g: crate::push::Gone) -> Self {
        Wake::PushGone(g)
    }
}

impl From<Heard> for Wake {
    fn from(h: Heard) -> Self {
        Wake::Daemon(h)
    }
}

impl From<Socket> for Wake {
    fn from(s: Socket) -> Self {
        Wake::Socket(s)
    }
}

/// One WebSocket.
#[derive(Default)]
struct Conn {
    outbox: Outbox,
    /// The device it is, once it said hello with its token.
    device: Option<String>,
    /// What it last said it shows: in the foreground, and which agent.
    seen: Option<(bool, Option<String>)>,
    /// The agents whose Conversation it shows, one to each of its panes, and
    /// the cursor each has been read to.
    following: Vec<Following>,
}

/// An agent a device follows: what was added after `after` is read once a
/// second, and only one read at a time.
struct Following {
    whose: Whose,
    after: String,
    reading: bool,
}

/// A conversation: an agent's, or that of one of its subagents.
#[derive(Clone, PartialEq)]
struct Whose {
    at: usize,
    pane: u32,
    child: Option<String>,
}

/// A call made for a device's request, waiting for the daemon's answer.
struct Asked {
    conn: u64,
    req: Value,
    /// What the answer carries back: nothing, a pending, or a read.
    carries: Carries,
}

#[derive(Clone, PartialEq)]
enum Carries {
    Nothing,
    /// An act on an Eval: the dialog a stop puts up, or how the Git note
    /// asked for with a Seal went.
    Acted,
    /// The agent `start` made, by its id.
    Agent,
    /// What can be started: the machine's own call, answered to no device.
    Starts,
    /// One part of a read being gathered, by its gathering.
    Part(u64, Part),
    /// A page of a conversation, by the agent's id, and the subagent's when it
    /// is one's.
    Conversation(String, Option<String>),
    /// A file an agent's conversation pointed at, located: given a link.
    File,
    /// A project's files, by name: those that match what is sought.
    Files(String),
    /// What a followed conversation grew by, for this device.
    Follow(u64, Whose),
    /// The number of the recording a device began.
    Listening,
    /// The machine's settings, as `config.get` answers them.
    Settings,
    /// What the daemon answered a read, whole, under the read's name.
    Read(&'static str),
    /// A page of a project's earlier sessions.
    Sessions,
    /// Whether a Seal's receipt still holds, by the Seal's id, as RingFrame
    /// checked it.
    Receipt(String),
    /// What the daemon answered, whole: a Save's hash, or a message's words
    /// taken out of an inbox.
    Answer,
}

/// The daemon's reads one device read is gathered from.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Source,
    Prompt,
    View,
    /// The hunk of the view's change at this index.
    Hunk(usize),
}

/// What a read gathers parts for: a work's Details, or an Eval's view.
enum Gather {
    Work(Box<weft_core::ledger::Unit>),
    EvalView,
}

/// A device's read (remote.md §6), answered once every part the daemon was
/// asked for is in. A part that did not come back is said where it would
/// be, as the desktop app says it.
struct Gathering {
    conn: u64,
    req: Value,
    at: usize,
    of: Gather,
    left: usize,
    source: Option<String>,
    prompt: Option<String>,
    /// The Eval view, for `read eval_view`.
    view: Option<weft_core::eval_view::EvalView>,
    hunks: BTreeMap<String, String>,
}

/// A device waiting for the person's yes on this machine.
struct Asking {
    conn: u64,
    device: String,
    name: String,
    login: String,
    since: Instant,
    /// When it asked, in milliseconds.
    at: i64,
}

/// A project open in the daemon.
struct Open {
    client: daemon::Project,
    agents: agents::Project,
    /// What takes a while there, as weftd last said.
    jobs: crate::jobs::Jobs,
}

impl Open {
    /// What a device that connects is told of the jobs in this project.
    fn jobs_message(&self) -> Value {
        json!({"type": "jobs", "project": self.agents.name, "jobs": self.jobs.all()})
    }

    /// What a device is told when a weave here moves.
    fn weave_message(&self, view: &Value) -> Value {
        json!({"type": "weave", "project": self.agents.name, "weave": view})
    }

    /// What a device is told of the weaves here, running or not, and the
    /// templates a new one can be written from.
    fn weaves_message(&self) -> Value {
        json!({"type": "weaves", "project": self.agents.name, "weaves": self.agents.weaves(),
               "templates": self.agents.templates()})
    }
}

struct Remote {
    settings: Settings,
    tx: Sender<Wake>,
    dir: PathBuf,
    epoch: String,
    machine: Option<Machine>,
    devices: Devices,
    gate: Gate,
    asking: Option<Asking>,
    conns: HashMap<u64, Conn>,
    control: daemon::Project,
    /// How each harness stands, as the machine's own link was last told.
    control_setup: Value,
    /// Which of the bell's notifications were put away, as the daemon says.
    away_notices: Value,
    /// What reads speech, as the daemon says; null from one that reads none.
    voice: Value,
    /// Whose each recording is, by the daemon's number of it, and the project
    /// it is heard through.
    listening: HashMap<u64, (u64, usize)>,
    projects: Vec<Option<Open>>,
    view: View,
    shown: Value,
    /// The tree devices were last sent.
    told_tree: Value,
    /// When to look at the tunnel and the network, and to tell the service
    /// the address (remote.md §11a).
    recovery: Recovery,
    cancel: Arc<AtomicBool>,
    tunnel: Option<Running>,
    /// The tunnel beside it while its address has no name yet.
    second: Option<Running>,
    /// How many tunnels were started: each one's number.
    tunnels: u32,
    /// The tunnel adapter chosen, once it is found.
    adapter: Option<Tool>,
    /// The loopback port the tunnel carries.
    port: u16,
    /// The private links to files given to devices.
    links: crate::links::Links,
    /// Calls waiting for the daemon's answer, by project and call id.
    calls: HashMap<(usize, u64), Asked>,
    /// Calls a device made that were answered, for a while: a job a call
    /// began goes on after its answer, and is still that device's.
    answered: HashMap<(usize, u64), (u64, Value, Instant)>,
    /// The id the device gave the act it is asking for now.
    act_id: Option<String>,
    /// Reads of a work being gathered, by id.
    gathering: HashMap<u64, Gathering>,
    next_gathering: u64,
    /// What is waiting on the person, by pending id: its project and the
    /// `pending` message devices are sent.
    pendings: BTreeMap<String, (usize, Value)>,
    /// When the person last typed on the machine.
    last_presence: Option<Instant>,
    /// The VAPID public key a device subscribes with.
    vapid: String,
    rules: crate::push::Rules,
    pusher: Sender<crate::push::Job>,
    /// A newer Weft installed on this machine, waiting for no agent
    /// to run.
    update: Option<String>,
}

/// A tunnel started here.
struct Running {
    number: u32,
    tunnel: Tunnel,
    /// The file its program's pid is kept in.
    kept: &'static str,
}

/// Where the pids of the two tunnels that may run are kept.
const KEPT: [&str; 2] = ["tunnel.pid", "tunnel-2.pid"];

/// Where the tunnel stands: ready to start, with no adapter chosen, or with
/// the chosen adapter's program missing (remote.md §7, §7a).
enum Ready {
    Start(Tool, PathBuf),
    Choose(Vec<Tool>),
    Missing(Tool),
}

/// The chosen tunnel, if its program is where `[remote] program` says or on
/// `PATH`.
fn chosen_tunnel(weft: &std::path::Path) -> Ready {
    let config = std::fs::read_to_string(weft.join("config.toml")).unwrap_or_default();
    let config = weft_core::config::read(&config, &Default::default());
    let chosen = config.remote().tunnel.as_deref().and_then(|id| Tool::tunnel(weft, id));
    let Some(tool) = chosen else { return Ready::Choose(Tool::tunnels(weft)) };
    match tunnel::find(config.remote().program.as_deref(), &tool.program) {
        Some(program) => Ready::Start(tool, program),
        None => Ready::Missing(tool),
    }
}

/// The tunnel adapters to choose from, as the Remote view lists them.
fn tunnel_list(tools: &[Tool]) -> Vec<Value> {
    tools
        .iter()
        .map(|t| json!({"id": t.id, "title": t.title, "note": t.note, "guide": t.guide}))
        .collect()
}

/// Run until told to stop, or the daemon goes.
pub fn serve(settings: Settings) -> anyhow::Result<()> {
    let (tx, rx) = channel();
    let mut remote = Remote::start(settings, tx)?;
    remote.run(rx);
    Ok(())
}

impl Remote {
    fn start(settings: Settings, tx: Sender<Wake>) -> anyhow::Result<Self> {
        let dir = store::remote_dir(&settings.weft)?;
        let control = daemon::Project::control(&settings.socket, tx.clone())?;
        let links = crate::links::Links::default();
        let port = socket::listen(tx.clone(), links.clone())?;
        let ticks = tx.clone();
        std::thread::spawn(move || {
            while ticks.send(Wake::Tick).is_ok() {
                std::thread::sleep(Duration::from_secs(1));
            }
        });
        let key = crate::push::vapid(&dir)?;
        let vapid = crate::push::public(&key);
        let pusher = crate::push::sender(key, tx.clone());
        let machine = Machine::load(&dir);
        let view = View { login: machine.as_ref().map(|m| m.login.clone()), ..Default::default() };
        let mut remote = Remote {
            devices: Devices::load(&dir),
            epoch: devices::random_token(),
            settings,
            tx,
            dir,
            machine,
            gate: Gate::default(),
            asking: None,
            conns: HashMap::new(),
            away_notices: control.opened["notices"].clone(),
            voice: control.opened["voice"].clone(),
            listening: HashMap::new(),
            control,
            control_setup: Value::Null,
            projects: Vec::new(),
            view,
            shown: Value::Null,
            told_tree: Value::Null,
            recovery: Recovery::new(Instant::now(), SystemTime::now()),
            cancel: Arc::default(),
            tunnel: None,
            second: None,
            tunnels: 0,
            adapter: None,
            port,
            links,
            calls: HashMap::new(),
            answered: HashMap::new(),
            act_id: None,
            gathering: HashMap::new(),
            next_gathering: 0,
            pendings: BTreeMap::new(),
            last_presence: None,
            vapid,
            rules: Default::default(),
            pusher,
            update: None,
        };
        remote.open_projects();
        // How each harness stands, for Settings with no project open.
        let look = Call::Setup {
            act: "look".into(),
            harness: String::new(),
            path: String::new(),
            account: String::new(),
            light: false,
        };
        let _ = remote.control.call(look);
        remote.look();
        remote.publish();
        Ok(remote)
    }

    fn run(&mut self, rx: Receiver<Wake>) {
        while let Ok(wake) = rx.recv() {
            let go_on = match wake {
                Wake::Daemon(h) => self.daemon(h),
                Wake::Socket(s) => {
                    self.socket(s);
                    true
                }
                Wake::Tunnel(number, e) => {
                    let is = |r: &Option<Running>| r.as_ref().is_some_and(|r| r.number == number);
                    if is(&self.tunnel) {
                        self.tunnel(e);
                    } else if is(&self.second) {
                        self.second(e);
                    }
                    true
                }
                Wake::SignIn(s) => {
                    self.signed_in(s);
                    true
                }
                Wake::Tick => {
                    self.tick();
                    true
                }
                Wake::Reported(address, said) => {
                    self.reported(&address, said);
                    true
                }
                Wake::Probed(address, seen) => {
                    self.probed(&address, seen);
                    true
                }
                Wake::Named(address, lookup) => {
                    let first = self.view.address.as_deref();
                    self.recovery.named(Instant::now(), &address, first, lookup);
                    self.recover();
                    true
                }
                Wake::Network(online) => {
                    let acts = self.recovery.network(Instant::now(), online);
                    self.perform(acts);
                    true
                }
                Wake::PushGone(g) => {
                    if let Some(d) = self.devices.get_mut(&g.device) {
                        d.push = None;
                        let _ = self.devices.save();
                    }
                    true
                }
                Wake::Left => {
                    self.left();
                    true
                }
            };
            if !go_on {
                break;
            }
            self.publish();
        }
        for conn in self.conns.values() {
            conn.outbox.close();
        }
    }

    // --- the daemon ------------------------------------------------------

    /// Open every project `projects.json` lists that is not open yet.
    fn open_projects(&mut self) {
        let open: Vec<PathBuf> =
            self.projects.iter().flatten().map(|o| o.client.path.clone()).collect();
        for path in daemon::projects(&self.settings.weft.join("projects.json")) {
            if open.contains(&path) {
                continue;
            }
            let at = self.projects.len();
            if let Ok(client) =
                daemon::Project::open(&self.settings.socket, &path, at, self.tx.clone())
            {
                let agents = agents::Project::opened(&path, &client.opened);
                if let Some(v) = client.opened["update"].as_str() {
                    self.update = Some(v.to_string());
                }
                let listed: Vec<Value> =
                    client.opened["pendings"].as_array().cloned().unwrap_or_default();
                let jobs = crate::jobs::Jobs::of(&client.opened["jobs"], Instant::now());
                let open = Open { client, agents, jobs };
                if !open.jobs.all().is_empty() {
                    self.to_devices(&open.jobs_message());
                }
                self.to_devices(&open.weaves_message());
                self.projects.push(Some(open));
                self.look_for_starts(at);
                for p in listed.iter().filter_map(weft_proto::pending_of) {
                    self.pending_added(at, p);
                }
                self.tell_agents();
            }
        }
    }

    /// Whether to go on.
    fn daemon(&mut self, heard: Heard) -> bool {
        match heard {
            Heard::Gone(CONTROL) => return false,
            Heard::Gone(at) => {
                if let Some(slot) = self.projects.get_mut(at) {
                    // Nothing goes on in a project that has gone.
                    if let Some(open) = slot.take()
                        && !open.jobs.all().is_empty()
                    {
                        let gone = json!({"type": "jobs", "project": open.agents.name, "jobs": []});
                        self.to_devices(&gone);
                    }
                }
                let lost: Vec<_> = self.calls.keys().filter(|(p, _)| *p == at).copied().collect();
                for key in lost {
                    let asked = self.calls.remove(&key).expect("a call");
                    self.error(asked.conn, &asked.req, "gone", "the project closed");
                }
                self.pendings.retain(|_, (p, _)| *p != at);
                self.tell_agents();
            }
            Heard::Event(CONTROL, Event::RemoteAct { act }) => return self.act(&act),
            Heard::Event(CONTROL, Event::Setup { view }) => self.control_setup = view.clone(),
            // Every link is told of the machine's settings; its own tells
            // the devices, once.
            Heard::Event(CONTROL, Event::Config { config }) => {
                self.to_devices(&json!({"type": "settings", "settings": config}));
            }
            Heard::Event(_, Event::Config { .. }) => {}
            Heard::Event(CONTROL, Event::Notices { away }) => {
                self.away_notices = json!(away);
                self.to_devices(&json!({"type": "notices", "away": self.away_notices}));
            }
            Heard::Event(_, Event::Notices { .. }) => {}
            Heard::Event(CONTROL, Event::Voice { view }) => {
                self.voice = json!(view);
                self.to_devices(&json!({"type": "voice", "voice": self.voice}));
            }
            Heard::Event(_, Event::Voice { .. }) => {}
            Heard::Event(_, Event::Heard { listening, text, open, done, fault }) => {
                self.heard(listening, text, open, done, fault);
            }
            Heard::Event(_, Event::Update { version }) => {
                if version != self.update {
                    self.update = version;
                    let update = self.update_json();
                    self.to_devices(&json!({"type": "update", "update": update}));
                }
            }
            Heard::Event(_, Event::Presence { .. }) => self.last_presence = Some(Instant::now()),
            Heard::Event(CONTROL, _) => {}
            Heard::Answer(at, id, answer) => self.answered(at, id, answer),
            Heard::Event(at, Event::Session { state }) => {
                let open = self.projects.get_mut(at).and_then(Option::as_mut);
                if let Some(told) = open.and_then(|o| o.agents.session_heard(&state)) {
                    self.to_devices(&told);
                    self.tell_agents();
                }
            }
            Heard::Event(at, pending @ Event::Pending { .. }) => self.pending_added(at, pending),
            Heard::Event(at, Event::Progress { job }) => self.progress(at, job),
            Heard::Event(at, Event::Weave { state }) => {
                if let Some(open) = self.projects.get_mut(at).and_then(Option::as_mut) {
                    let name = state["weave"].as_str().unwrap_or_default().to_string();
                    let gone = state.clone();
                    open.agents.heard(&Event::Weave { state });
                    let view = open.agents.weave(&name).unwrap_or(gone);
                    let told = open.weave_message(&view);
                    self.to_devices(&told);
                }
            }
            Heard::Event(_, Event::Resolved { id, yes }) => {
                if self.pendings.remove(&id).is_some() {
                    self.to_devices(&json!({"type": "resolved", "id": id, "yes": yes}));
                }
            }
            Heard::Event(at, event) => {
                if matches!(event, Event::Readiness { .. }) {
                    self.look_for_starts(at);
                }
                let Some(open) = self.projects.get_mut(at).and_then(Option::as_mut) else {
                    return true;
                };
                // What the record says of a session, or of a team's work, is
                // told with it.
                let now = |open: &Open| {
                    let teams = open.agents.weaves();
                    let teams = teams.iter().map(|w| open.weave_message(w));
                    open.agents.sessions_now().into_iter().chain(teams).collect::<Vec<_>>()
                };
                let before = now(open);
                let changed = open.agents.heard(&event);
                let mut told = now(open);
                told.retain(|s| !before.contains(s));
                for session in &told {
                    self.to_devices(session);
                }
                if changed {
                    self.tell_agents();
                }
            }
        }
        true
    }

    /// The machine's `update` (remote.md §6): null, or `{version}`.
    fn update_json(&self) -> Value {
        self.update.as_ref().map_or(Value::Null, |v| json!({"version": v}))
    }

    fn agents_message(&self) -> Value {
        let open: Vec<&agents::Project> =
            self.projects.iter().flatten().map(|o| &o.agents).collect();
        let rows: Vec<Value> = open.iter().flat_map(|p| p.rows()).collect();
        json!({"type": "agents", "agents": rows})
    }

    /// Ask the daemon what this project can start: once it opens, and when a
    /// harness's readiness changes.
    fn look_for_starts(&mut self, at: usize) {
        if let Some(id) = self.call(at, Call::Available) {
            self.calls
                .insert((at, id), Asked { conn: 0, req: Value::Null, carries: Carries::Starts });
        }
    }

    /// What the person can start, across every open project.
    fn harnesses(&self) -> Vec<Value> {
        self.projects.iter().flatten().flat_map(|o| o.agents.harnesses()).collect()
    }

    /// Every open project's rows of the tree (remote.md §6).
    fn tree(&self) -> Value {
        self.projects.iter().flatten().map(|o| o.agents.tree()).collect()
    }

    fn tell_agents(&mut self) {
        let message = self.agents_message();
        self.to_devices(&message);
        let tree = self.tree();
        if tree != self.told_tree {
            self.to_devices(&json!({"type": "tree", "tree": tree}));
            self.told_tree = tree;
        }
        let turns: Vec<(String, &str)> =
            self.projects.iter().flatten().flat_map(|o| o.agents.turns()).collect();
        self.rules.turns(&turns);
        self.push_due();
    }

    /// Send what is due (remote.md §10): to every device with pushes on.
    fn push_due(&mut self) {
        let away = self.away();
        let in_front: HashSet<String> = self
            .conns
            .values()
            .filter_map(|c| match &c.seen {
                Some((true, Some(agent))) => Some(agent.clone()),
                _ => None,
            })
            .collect();
        let count = self.rules.count();
        for agent in self.rules.due(away, &in_front) {
            let Some((at, pane)) = self.find(&agent) else { continue };
            let Some(open) = self.projects[at].as_ref() else { continue };
            let (_, title) = open.agents.harness(pane).unwrap_or_default();
            let payload = crate::push::payload(&agent, title, &open.agents.name, count);
            self.push_to_devices(&agent, &payload);
        }
        self.push_finished(away, count);
        self.push_weaves(away, count);
    }

    /// Each weave's staged step and ready item, once: pushed while the person
    /// is away, and let go while they are here.
    fn push_weaves(&mut self, away: bool, count: usize) {
        let due: Vec<(String, Value)> = self
            .projects
            .iter_mut()
            .flatten()
            .flat_map(|open| open.agents.weave_pushes(count))
            .collect();
        if away {
            for (tag, payload) in due {
                self.push_to_devices(&tag, &payload);
            }
        }
    }

    /// Each Eval that closed since, once: pushed while the person is away,
    /// and let go while they are here.
    fn push_finished(&mut self, away: bool, count: usize) {
        let mut due = Vec::new();
        for open in self.projects.iter_mut().flatten() {
            for done in open.agents.finished() {
                due.push((
                    done.eval.clone(),
                    crate::push::eval_payload(&done, &open.agents.name, count),
                ));
            }
        }
        if away {
            for (eval, payload) in due {
                self.push_to_devices(&eval, &payload);
            }
        }
    }

    /// One push to every device with pushes on.
    fn push_to_devices(&self, topic: &str, payload: &Value) {
        for d in self.devices.list.iter() {
            if let Some(subscription) = &d.push {
                let _ = self.pusher.send(crate::push::Job {
                    device: d.id.clone(),
                    subscription: subscription.clone(),
                    topic: topic.to_string(),
                    payload: payload.clone(),
                });
            }
        }
    }

    /// Nobody has typed on the Mac for a while (remote.md §9, §10).
    fn away(&self) -> bool {
        self.last_presence.is_none_or(|t| t.elapsed() >= crate::push::AWAY)
    }

    /// Publish the view to the desktop app when it changed.
    fn publish(&mut self) {
        self.view.devices = self.devices.shown();
        self.view.asking = self
            .asking
            .as_ref()
            .map(|a| json!({"device": a.device, "name": a.name, "login": a.login, "at": a.at}));
        let view = self.view.json();
        if view != self.shown {
            let _ = self.control.call(Call::RemoteView { view: view.clone() });
            self.shown = view;
        }
    }

    /// An act from the desktop app, through the daemon. Whether to go on.
    fn act(&mut self, act: &Value) -> bool {
        let device = act["device"].as_str().unwrap_or_default().to_string();
        match act["act"].as_str() {
            Some("stop") => return false,
            Some("allow") => self.answer_asking(&device, act["yes"] == true),
            Some("remove") => {
                if self.devices.remove(&device) {
                    let _ = self.devices.save();
                }
                self.links.forget(&device);
                for conn in self.conns.values().filter(|c| c.device.as_deref() == Some(&device)) {
                    conn.outbox.close();
                }
            }
            // Check: its program was missing; look again, and start if the
            // person has installed it.
            Some("look") if self.tunnel.is_none() => self.look(),
            // The tunnel the person picked from the list. Another than the
            // one before forgets where that one's program was.
            Some("choose") if self.tunnel.is_none() => {
                if let Some(tool) =
                    act["tunnel"].as_str().and_then(|id| Tool::tunnel(&self.settings.weft, id))
                {
                    let config = self.settings.weft.join("config.toml");
                    let text = std::fs::read_to_string(&config).unwrap_or_default();
                    let before =
                        weft_core::config::read(&text, &Default::default()).remote().tunnel.clone();
                    let mut set = weft_core::config::set_tunnel(&text, &tool.id);
                    if before.is_some_and(|b| b != tool.id) {
                        set = set.and_then(|t| weft_core::config::set_program(&t, ""));
                    }
                    if let Ok(text) = set {
                        // Whole or not at all, as weftd writes it.
                        let part = config.with_extension("toml.part");
                        let _ = std::fs::write(&part, text)
                            .and_then(|()| std::fs::rename(&part, &config));
                    }
                    self.look();
                }
            }
            // Stop the tunnel and choose again, the current one picked.
            Some("change_tunnel")
                if self.view.can_change_tunnel && self.view.signing_in.is_none() =>
            {
                self.tunnel = None;
                self.second = None;
                self.recovery.stopped();
                self.view.late = None;
                self.view.up = false;
                self.view.address = None;
                self.view.tunnel_why = None;
                self.view.missing = None;
                self.view.note = None;
                self.view.chosen = self.adapter.take().map(|t| t.id);
                self.view.choose = Some(tunnel_list(&Tool::tunnels(&self.settings.weft)));
            }
            Some("cancel") => {
                self.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
                self.view.signing_in = None;
            }
            Some("sign_in") if self.machine.is_none() && self.view.signing_in.is_none() => {
                self.sign_in()
            }
            _ => {}
        }
        true
    }

    // --- the account -----------------------------------------------------

    fn sign_in(&mut self) {
        self.cancel = Arc::default();
        self.view.failed = None;
        let (cancel, tx) = (self.cancel.clone(), self.tx.clone());
        let account = self.settings.account.clone();
        // Named as Settings names it now; the daemon said the system's own
        // name when this connected.
        let system = self.control.opened["system_name"].as_str();
        let name = store::machine_name(&self.settings.weft, system);
        std::thread::spawn(move || {
            account.sign_in(&name, &cancel, |step| {
                let _ = tx.send(Wake::SignIn(step));
            });
        });
    }

    fn signed_in(&mut self, step: SignIn) {
        match step {
            SignIn::Code { code, url } => self.view.signing_in = Some((code, url)),
            SignIn::Joined(machine) => {
                self.view.signing_in = None;
                self.view.login = Some(machine.login.clone());
                let _ = machine.save(&self.dir);
                self.machine = Some(machine);
                self.report();
            }
            SignIn::Failed(why) => {
                self.view.signing_in = None;
                self.view.failed = (why != "cancelled").then_some(why);
            }
        }
    }

    /// Where the tunnel stands, again: start it if it can be, else say what
    /// is missing; sign in once it is up and this machine has not joined.
    fn look(&mut self) {
        self.view.choose = None;
        self.view.chosen = None;
        self.view.missing = None;
        self.view.tunnel_why = None;
        self.view.can_change_tunnel = Tool::tunnels(&self.settings.weft).len() > 1;
        match chosen_tunnel(&self.settings.weft) {
            Ready::Start(tool, program) => {
                self.view.note = tool.note.clone();
                self.view.tunnel_title = Some(tool.title.clone());
                self.recovery.may_open_second = tool.new_address;
                // A tunnel a killed weft remote left running is stopped first.
                for kept in KEPT {
                    tunnel::stop_left(&self.dir.join(kept), &program);
                }
                self.tunnel = Some(self.start_tunnel(&tool, program, KEPT[0]));
                self.adapter = Some(tool);
                if self.machine.is_none() && self.view.signing_in.is_none() {
                    self.sign_in();
                }
            }
            Ready::Choose(tools) => self.view.choose = Some(tunnel_list(&tools)),
            Ready::Missing(tool) => {
                self.view.missing = Some(json!({"id": tool.id, "title": tool.title,
                                                "program": tool.program, "guide": tool.guide}));
                self.adapter = Some(tool);
            }
        }
    }

    /// Start this adapter's tunnel to here; its events go to the loop.
    fn start_tunnel(&mut self, tool: &Tool, program: PathBuf, kept: &'static str) -> Running {
        self.tunnels += 1;
        let (number, tx) = (self.tunnels, self.tx.clone());
        let tunnel = Tunnel::new(program, tool.run.clone(), tool.address.clone())
            .keeping_pid(self.dir.join(kept));
        let events = tunnel.start(self.port);
        std::thread::spawn(move || {
            while let Ok(e) = events.recv() {
                if tx.send(Wake::Tunnel(number, e)).is_err() {
                    return;
                }
            }
        });
        Running { number, tunnel, kept }
    }

    /// The second tunnel is not shown until it takes the first's place.
    fn second(&mut self, event: TunnelEvent) {
        let address = match event {
            TunnelEvent::Address(address) => Some(address),
            TunnelEvent::Ended(_) => None,
            TunnelEvent::Said(_) => return,
        };
        self.recovery.second_is(Instant::now(), address);
        self.recover();
    }

    fn tunnel(&mut self, event: TunnelEvent) {
        match event {
            TunnelEvent::Address(address) => {
                self.view.tunnel_why = None;
                self.view.answers &= self.view.address.as_ref() == Some(&address);
                self.view.address = Some(address);
                self.view.up = true;
                // A new name is looked at once it is known everywhere.
                self.recovery.health.new_name(Instant::now());
                self.report();
            }
            TunnelEvent::Ended(why) => {
                self.view.up = false;
                self.view.tunnel_why.get_or_insert(why);
            }
            TunnelEvent::Said(line) if !self.view.up => self.view.tunnel_why = Some(line),
            TunnelEvent::Said(_) => {}
        }
    }

    /// Tell the service the address when it does not have it, off the loop;
    /// one that did not arrive is tried again.
    fn report(&mut self) {
        let address = self.view.address.clone().filter(|_| self.view.up);
        let joined = self.machine.is_some();
        let act = self.recovery.report(Instant::now(), address.as_deref(), joined);
        self.perform(act.into_iter().collect());
    }

    /// Ask the recovery rules what is due now, and do it.
    fn recover(&mut self) {
        let address = self.view.address.clone().filter(|_| self.view.up);
        let acts = self.recovery.tick(
            Instant::now(),
            SystemTime::now(),
            address.as_deref(),
            self.tunnel.is_some(),
            self.machine.is_some(),
        );
        self.perform(acts);
        let health = &self.recovery.health;
        if self.view.up && health.published(Instant::now()) {
            self.view.late = None;
        } else if self.view.up && self.view.late.is_none() && health.late(Instant::now()) {
            self.view.late = Some(crate::agents::now());
        }
    }

    /// Do what the recovery rules say.
    fn perform(&mut self, acts: Vec<Act>) {
        for act in acts {
            let (account, tx, names) =
                (self.settings.account.clone(), self.tx.clone(), self.settings.names);
            match act {
                Act::LookAtTunnel(address) => {
                    std::thread::spawn(move || {
                        let seen = account.probe(&address);
                        let _ = tx.send(Wake::Probed(address, seen));
                    });
                }
                Act::LookUpName(address) => {
                    std::thread::spawn(move || {
                        let lookup = names(&address);
                        let _ = tx.send(Wake::Named(address, lookup));
                    });
                }
                Act::LookAtNetwork => {
                    std::thread::spawn(move || {
                        let _ = tx.send(Wake::Network(account.online()));
                    });
                }
                Act::Report(address) => {
                    let Some(machine) = self.machine.clone() else { continue };
                    std::thread::spawn(move || {
                        let said = account.report(&machine, &address);
                        let _ = tx.send(Wake::Reported(address, said));
                    });
                }
                Act::PokeTunnel => {
                    for t in self.tunnel.iter().chain(&self.second) {
                        t.tunnel.back();
                    }
                }
                Act::Recycle => {
                    self.view.up = false;
                    if let Some(t) = &self.tunnel {
                        t.tunnel.recycle();
                    }
                }
                Act::RecycleSecond => {
                    if let Some(t) = &self.second {
                        t.tunnel.recycle();
                    }
                }
                Act::CloseSecond => self.second = None,
                Act::OpenSecond => {
                    let first = self.tunnel.as_ref().map(|t| t.kept);
                    let kept = KEPT.into_iter().find(|k| Some(*k) != first).expect("two");
                    if let Ready::Start(tool, program) = chosen_tunnel(&self.settings.weft) {
                        self.second = Some(self.start_tunnel(&tool, program, kept));
                    }
                }
                Act::TakeSecond(address) => {
                    self.tunnel = self.second.take();
                    self.view.address = Some(address);
                    (self.view.up, self.view.answers) = (true, false);
                    self.view.tunnel_why = None;
                    self.report();
                }
            }
        }
    }

    fn reported(&mut self, address: &str, said: Result<Report, String>) {
        match said {
            Ok(Report::Taken) => self.recovery.reported.taken(address, Instant::now()),
            Ok(Report::NotOnAnAccount) => self.left(),
            Err(_) => self.recovery.reported.failed(Instant::now()),
        }
    }

    fn probed(&mut self, address: &str, probe: Probe) {
        let now = Instant::now();
        if self.view.address.as_deref() != Some(address) {
            return self.recovery.health.lost(now);
        }
        let answers = matches!(probe, Probe::Up);
        if self.view.answers != answers {
            self.view.answers = answers;
            self.publish();
        }
        let acts = self.recovery.seen(now, probe);
        self.perform(acts);
    }

    /// Removed from the account on the web (D1.6): forget its place there and
    /// join again as a machine that never had, so W → R shows the code.
    fn left(&mut self) {
        self.machine = None;
        let _ = std::fs::remove_file(self.dir.join("machine.toml"));
        self.view.login = None;
        self.recovery.reported = Default::default();
        if self.tunnel.is_some() && self.view.signing_in.is_none() {
            self.sign_in();
        }
    }

    // --- devices ---------------------------------------------------------

    fn tick(&mut self) {
        // Look at the tunnel from outside now and then, and at once after
        // the machine wakes: a quick tunnel Cloudflare dropped while it slept
        // still runs here and still shows its address, but carries nothing.
        // With no tunnel up, look at the network, so its return is noticed.
        self.recover();
        if self.asking.as_ref().is_some_and(|a| a.since.elapsed() >= ASK_WITHIN) {
            let a = self.asking.take().expect("asking");
            self.refuse(a.conn, "expired");
        }
        self.open_projects();
        self.push_due();
        self.read_followed();
        self.jobs_due();
    }

    fn socket(&mut self, s: Socket) {
        match s {
            Socket::Opened(id, outbox) => {
                self.conns.insert(id, Conn { outbox, ..Conn::default() });
            }
            Socket::Closed(id) => {
                self.conns.remove(&id);
                self.unheard(id);
                if self.asking.as_ref().is_some_and(|a| a.conn == id) {
                    self.asking = None;
                }
            }
            Socket::Message(id, text) => self.message(id, &text),
        }
    }

    fn send(&self, conn: u64, message: Value) {
        if let Some(c) = self.conns.get(&conn) {
            c.outbox.send(message.to_string());
        }
    }

    /// Say why, then close.
    fn refuse(&self, conn: u64, code: &str) {
        if let Some(c) = self.conns.get(&conn) {
            c.outbox.send(json!({"type": "refused", "code": code}).to_string());
            c.outbox.finish();
        }
    }

    fn close(&self, conn: u64) {
        if let Some(c) = self.conns.get(&conn) {
            c.outbox.close();
        }
    }

    /// To every device that said hello.
    fn to_devices(&self, message: &Value) {
        let text = message.to_string();
        for c in self.conns.values().filter(|c| c.device.is_some()) {
            c.outbox.send(text.clone());
        }
    }

    fn message(&mut self, conn: u64, text: &str) {
        let Ok(m) = serde_json::from_str::<Value>(text) else { return self.close(conn) };
        let device = self.conns.get(&conn).and_then(|c| c.device.clone());
        match (m["type"].as_str(), device) {
            (Some("hello"), None) => self.hello(conn, &m),
            (Some("pair"), None) => self.pair(conn, &m),
            // Nothing else before a hello.
            (_, None) => self.close(conn),
            (_, Some(_)) => self.request(conn, &m),
        }
    }

    fn hello(&mut self, conn: u64, m: &Value) {
        let (device, token) =
            (m["device"].as_str().unwrap_or(""), m["token"].as_str().unwrap_or(""));
        // A page from another version is told so, rather than forgotten.
        if m["v"] != VERSION {
            return self.refuse_version(conn, &m["v"]);
        }
        if !self.devices.admits(device, token) {
            return self.refuse(conn, "unknown_device");
        }
        if let Some(d) = self.devices.get_mut(device) {
            d.last_seen = agents::now();
        }
        let _ = self.devices.save();
        if let Some(c) = self.conns.get_mut(&conn) {
            c.device = Some(device.to_string());
        }
        let machine = self.machine.as_ref().map(|m| json!({"id": m.id, "name": m.name}));
        let agents = self.agents_message()["agents"].clone();
        let sessions: Vec<Value> =
            self.projects.iter().flatten().flat_map(|o| o.agents.sessions_now()).collect();
        let pendings: Vec<Value> = self.pendings.values().map(|(_, p)| p.clone()).collect();
        self.send(
            conn,
            json!({"type": "welcome", "v": VERSION, "epoch": self.epoch, "machine": machine,
                   "vapid": self.vapid, "agents": agents, "sessions": sessions,
                   "tree": self.tree(),
                   "harnesses": self.harnesses(), "pendings": pendings,
                   "update": self.update_json(), "notices": self.away_notices,
                   "voice": self.voice,
                   "panes": PANES, "message": ["files"]}),
        );
        // Each open project's jobs, so a device that connects while one
        // runs shows it, and one that missed an Eval that could not open
        // shows why.
        let jobs: Vec<Value> = self.projects.iter().flatten().map(Open::jobs_message).collect();
        for message in jobs {
            self.send(conn, message);
        }
        // And its weaves, running or not.
        let weaves: Vec<Value> = self.projects.iter().flatten().map(Open::weaves_message).collect();
        for message in weaves {
            self.send(conn, message);
        }
    }

    /// Refused for its version, saying which side is the newer, so the page
    /// says what to do: reload it, or update Weft here.
    fn refuse_version(&self, conn: u64, v: &Value) {
        let newer = if v.as_u64().is_some_and(|v| v > VERSION) { "page" } else { "machine" };
        if let Some(c) = self.conns.get(&conn) {
            c.outbox
                .send(json!({"type": "refused", "code": "version", "newer": newer}).to_string());
            c.outbox.finish();
        }
    }

    fn pair(&mut self, conn: u64, m: &Value) {
        if m["v"] != VERSION {
            return self.refuse_version(conn, &m["v"]);
        }
        // Not signed in to Weft's service: only the person here can fix it.
        let Some(machine) = &self.machine else { return self.refuse(conn, "signed_out") };
        let now = agents::now() / 1000;
        let checked = devices::check(
            &self.settings.key,
            m["assertion"].as_str().unwrap_or(""),
            now,
            &machine.id,
            machine.github_id,
        );
        let device = m["device"].as_str().unwrap_or("");
        let name = m["name"].as_str().unwrap_or("").chars().take(64).collect::<String>();
        let Ok(a) =
            checked.and_then(|a| if a.device == device { Ok(a) } else { Err("another device") })
        else {
            // A stranger's request never reaches the person.
            return self.refuse(conn, "not_owner");
        };
        if name.is_empty() || self.asking.is_some() || !self.gate.may_ask(Instant::now()) {
            return self.refuse(conn, "busy");
        }
        self.asking = Some(Asking {
            conn,
            device: a.device,
            name,
            login: a.login,
            since: Instant::now(),
            at: agents::now(),
        });
        self.send(conn, json!({"type": "asking"}));
    }

    fn answer_asking(&mut self, device: &str, yes: bool) {
        if self.asking.as_ref().is_none_or(|a| a.device != device) {
            return;
        }
        let a = self.asking.take().expect("asking");
        if !yes {
            return self.refuse(a.conn, "denied");
        }
        let token = self.devices.allow(&a.device, &a.name, &a.login, agents::now());
        let _ = self.devices.save();
        self.send(a.conn, json!({"type": "paired", "token": token}));
    }
}
