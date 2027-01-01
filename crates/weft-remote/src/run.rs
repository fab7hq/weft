//! The loop (remote.md §5): it owns all state and is fed by one channel, from
//! the daemon's clients, the WebSockets, the tunnel and the account thread.
//! Nothing it does waits on the network.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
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

mod conns;
mod projects;
mod pushes;
mod way;

use way::*;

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
    /// Of the sign-in with this number: an older one says nothing any more.
    SignIn(u64, SignIn),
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
struct Conn {
    outbox: Outbox,
    /// When it opened.
    since: Instant,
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
    /// The number of the sign-in that counts.
    sign_ins: u64,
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

/// Run until told to stop, or the daemon goes.
pub fn serve(settings: Settings) -> anyhow::Result<()> {
    // Before the daemon hears of it: the daemon listens to the last that spoke.
    let _only = store::only_one(&store::remote_dir(&settings.weft)?)?;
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
            sign_ins: 0,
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
                Wake::SignIn(number, step) => {
                    if number == self.sign_ins {
                        self.signed_in(step);
                    }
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

    /// The machine's `update` (remote.md §6): null, or `{version}`.
    fn update_json(&self) -> Value {
        self.update.as_ref().map_or(Value::Null, |v| json!({"version": v}))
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
                let its = |c: &&mut Conn| c.device.as_deref() == Some(&device);
                for conn in self.conns.values_mut().filter(its) {
                    // What it sent and nobody has read yet is a stranger's.
                    conn.device = None;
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
                    // One that is there and cannot be read is not written over.
                    let text = match std::fs::read_to_string(&config) {
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                            eprintln!("weft remote: {} cannot be read: {e}", config.display());
                            return true;
                        }
                        read => read.unwrap_or_default(),
                    };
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
                self.sign_ins += 1;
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
        // One that never says who it is, but for the one the person is asked
        // about.
        let asking = self.asking.as_ref().map(|a| a.conn);
        for (id, c) in &self.conns {
            let late = c.since.elapsed() >= socket::HANDSHAKE;
            if c.device.is_none() && late && asking != Some(*id) {
                c.outbox.close();
            }
        }
        self.open_projects();
        self.push_due();
        self.read_followed();
        self.jobs_due();
    }
}
