//! The recovery targets (remote.md §11a), each a scenario on a
//! clock of the test's own: the machine's own rules (`Recovery`, the tunnel's
//! `Backoff` and its time to give an address) against a modelled tunnel
//! program, Cloudflare, the network and Weft's service. A target missed is a
//! failed test.
//!
//! "The phone works" is the machine's side done: the service holds an address
//! that Cloudflare carries to this machine's running tunnel. The phone then
//! has `PHONE` to reach it (it asks the service again at least every 10 s,
//! web `machine.ts`), so the machine's budget is each target less that.
//! What a real tunnel and network do is not tested here.

use std::collections::HashSet;
use std::time::{Duration, Instant, SystemTime};

use weft_remote::account::Probe;
use weft_remote::health::{Act, Recovery};
use weft_remote::names::Lookup;
use weft_remote::tunnel::{ADDRESS_WITHIN, Backoff};

const PHONE: Duration = Duration::from_secs(10);
/// A target in which the tunnel comes back at a new address is this much
/// longer: the name is told only once its provider has published it.
const NEW_ADDRESS: Duration = Duration::from_secs(10);
/// Its provider's name servers answer a new name this long after the
/// program gives it (1.7 to 25.7 s measured; the targets take a middle case).
const NAME_PUBLISHED: Duration = Duration::from_secs(6);
/// A tunnel's program gives its address this long after it starts.
const ADDRESS_AFTER: Duration = Duration::from_secs(3);
/// A look or a report is answered this long after it is made.
const ANSWER: Duration = Duration::from_secs(1);
/// weftd starts `weft remote` again this long after it crashes (its first
/// wait, `server/remote.rs`; `the_daemon_keeps_weft_remote_running…`).
const REMOTE_AGAIN: Duration = Duration::from_secs(2);
/// launchd starts a crashed agent again within this (its throttle); systemd
/// with `RestartSec=2`, sooner. The platform's, not tested here.
const SERVICE_AGAIN: Duration = Duration::from_secs(10);

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// A tunnel: what its thread is doing (`tunnel.rs`), and its waits.
struct Tunnel {
    program: Program,
    backoff: Backoff,
}

impl Tunnel {
    fn started(at: Duration) -> Self {
        let program = Program::Running { since: at, address: None };
        Tunnel { program, backoff: Backoff::default() }
    }

    fn address(&self) -> Option<&str> {
        match &self.program {
            Program::Running { address, .. } => address.as_deref(),
            Program::Waiting { .. } => None,
        }
    }

    fn ended(&mut self, at: Duration) {
        self.program = Program::Waiting { until: at + self.backoff.wait() };
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Program {
    /// Running since `since`, with the address it gave, if it gave one.
    Running { since: Duration, address: Option<String> },
    /// Ended; started again at `until` unless the network's return is told.
    Waiting { until: Duration },
}

struct World {
    t: Duration,
    /// Time the machine slept: the monotonic clock stood still through it.
    slept: Duration,
    mono: Instant,
    wall: SystemTime,
    network: bool,
    /// What Cloudflare carries to this machine.
    carried: HashSet<String>,
    first: Tunnel,
    /// The one beside it, when the rules opened it.
    second: Option<Tunnel>,
    /// The most tunnels that ran at once, and how many were started.
    most: usize,
    started: u32,
    /// How long after each name is given it is published, in their order;
    /// `NAME_PUBLISHED` for the rest.
    published: Vec<Duration>,
    /// The provider refuses every new tunnel.
    refuses: bool,
    /// The program ends this long after the network goes, if it does.
    exits_offline: Option<Duration>,
    offline_since: Option<Duration>,
    names: u32,
    /// When each name was given.
    given: std::collections::HashMap<String, (usize, Duration)>,
    recovery: Recovery,
    /// Answers on their way: when they arrive, and what they answer.
    answers: Vec<(Duration, Answer)>,
    /// The address the service holds.
    service: Option<String>,
}

#[derive(Debug, Clone)]
enum Answer {
    Probe(String),
    Network,
    Report(String),
    Name(String),
}

impl World {
    /// `weft remote` starting now, its tunnel with it, on a network or not.
    fn start(network: bool) -> Self {
        let (mono, wall) = (Instant::now(), SystemTime::now());
        let mut w = World {
            t: Duration::ZERO,
            slept: Duration::ZERO,
            mono,
            wall,
            network,
            carried: HashSet::new(),
            first: Tunnel::started(Duration::ZERO),
            second: None,
            most: 1,
            started: 1,
            published: Vec::new(),
            refuses: false,
            exits_offline: None,
            offline_since: None,
            names: 0,
            given: Default::default(),
            recovery: Recovery::new(mono, wall),
            answers: Vec::new(),
            service: None,
        };
        w.recovery.may_open_second = true;
        w.tick();
        w
    }

    /// Up, reported and carried, as it is long after a start.
    fn settled() -> Self {
        let mut w = World::start(true);
        w.run_for(secs(300));
        assert!(w.works(), "it never settled");
        w
    }

    fn mono(&self) -> Instant {
        self.mono + self.t - self.slept
    }

    fn wall(&self) -> SystemTime {
        self.wall + self.t
    }

    fn address(&self) -> Option<&str> {
        self.first.address()
    }

    /// Whether this address's name is published.
    fn is_published(&self, address: &str) -> bool {
        let Some((n, at)) = self.given.get(address) else { return false };
        let after = self.published.get(*n).copied().unwrap_or(NAME_PUBLISHED);
        self.t >= *at + after
    }

    /// The machine's side is done: the phone can reach it.
    fn works(&self) -> bool {
        let up = self.address();
        self.network
            && up.is_some()
            && self.service.as_deref() == up
            && self.carried.contains(up.unwrap())
    }

    fn ended(&mut self) {
        self.first.ended(self.t);
    }

    /// One second of a tunnel's program: the address it gave now, if it did.
    fn runs(&mut self, tunnel: &mut Tunnel) -> Option<String> {
        match tunnel.program.clone() {
            Program::Running { since, address: None } => {
                if self.refuses && self.t > since {
                    tunnel.ended(self.t);
                } else if self.network && self.t >= since + ADDRESS_AFTER {
                    let name = format!("https://run-{}.trycloudflare.com", self.names + 1);
                    self.carried.insert(name.clone());
                    self.given.insert(name.clone(), (self.names as usize, self.t));
                    self.names += 1;
                    tunnel.program = Program::Running { since, address: Some(name.clone()) };
                    tunnel.backoff.reset();
                    return Some(name);
                } else if self.t >= since + ADDRESS_WITHIN {
                    tunnel.ended(self.t);
                }
            }
            Program::Running { .. } => {
                let gone_for = self.offline_since.map(|s| self.t - s);
                if self.exits_offline.zip(gone_for).is_some_and(|(after, gone)| gone >= after) {
                    tunnel.ended(self.t);
                }
            }
            Program::Waiting { until } if self.t >= until => {
                self.started += 1;
                tunnel.program = Program::Running { since: self.t, address: None };
            }
            Program::Waiting { .. } => {}
        }
        None
    }

    /// One second of the world, then the loop's tick.
    fn tick(&mut self) {
        // The tunnels' programs.
        let mut first = std::mem::replace(&mut self.first, Tunnel::started(self.t));
        if self.runs(&mut first).is_some() {
            self.recovery.health.new_name(self.mono());
        }
        self.first = first;
        if let Some(mut second) = self.second.take() {
            let had = second.address().is_some();
            let gave = self.runs(&mut second);
            if gave.is_some() || had && second.address().is_none() {
                self.recovery.second_is(self.mono(), gave);
            }
            self.second = Some(second);
        }
        self.most = self.most.max(1 + usize::from(self.second.is_some()));
        // Answers that arrived.
        let (now, later): (Vec<_>, Vec<_>) =
            self.answers.drain(..).partition(|(at, _)| *at <= self.t);
        self.answers = later;
        for (_, answer) in now {
            let acts = match answer {
                Answer::Probe(address) => {
                    let probe = if !self.network {
                        Probe::Offline
                    } else if self.carried.contains(&address) && self.address() == Some(&address) {
                        Probe::Up
                    } else {
                        Probe::Gone
                    };
                    self.recovery.seen(self.mono(), probe)
                }
                Answer::Network => self.recovery.network(self.mono(), self.network),
                Answer::Name(address) => {
                    let lookup = match (self.network, self.is_published(&address)) {
                        (false, _) => Lookup::CannotAsk,
                        (true, true) => Lookup::Found,
                        (true, false) => Lookup::NotYet,
                    };
                    let first = self.address().map(str::to_string);
                    self.recovery.named(self.mono(), &address, first.as_deref(), lookup);
                    Vec::new()
                }
                Answer::Report(address) => {
                    if self.network {
                        assert!(self.is_published(&address), "a phone is told no such name");
                        self.service = Some(address.clone());
                        self.recovery.reported.taken(&address, self.mono());
                    } else {
                        self.recovery.reported.failed(self.mono());
                    }
                    Vec::new()
                }
            };
            self.perform(acts);
        }
        let address = self.address().map(str::to_string);
        let acts = self.recovery.tick(self.mono(), self.wall(), address.as_deref(), true, true);
        self.perform(acts);
    }

    fn perform(&mut self, acts: Vec<Act>) {
        for act in acts {
            let at = self.t + ANSWER;
            match act {
                Act::LookAtTunnel(a) => self.answers.push((at, Answer::Probe(a))),
                Act::LookAtNetwork => self.answers.push((at, Answer::Network)),
                Act::Report(a) => self.answers.push((at, Answer::Report(a))),
                Act::LookUpName(a) => self.answers.push((at, Answer::Name(a))),
                // A poke wakes a thread waiting to start again; one that runs
                // drops pokes from before it ended.
                Act::PokeTunnel => {
                    for tunnel in std::iter::once(&mut self.first).chain(&mut self.second) {
                        if let Program::Waiting { .. } = tunnel.program {
                            self.started += 1;
                            *tunnel = Tunnel::started(self.t);
                        }
                    }
                }
                Act::Recycle => {
                    if let Program::Running { .. } = self.first.program {
                        self.ended();
                    }
                }
                Act::RecycleSecond => self.second.as_mut().unwrap().ended(self.t),
                Act::OpenSecond => {
                    assert!(self.second.is_none());
                    self.started += 1;
                    self.second = Some(Tunnel::started(self.t));
                }
                Act::CloseSecond => self.second = None,
                Act::TakeSecond(address) => {
                    self.first = self.second.take().unwrap();
                    assert_eq!(self.address(), Some(address.as_str()));
                }
            }
        }
    }

    fn run_for(&mut self, d: Duration) {
        let until = self.t + d;
        while self.t < until {
            self.t += secs(1);
            self.tick();
        }
    }

    /// How long until the phone could work again, from now; panics past
    /// `most`, the machine's budget, and `NEW_ADDRESS` more once the tunnel
    /// has a new address.
    fn works_within(&mut self, most: Duration) -> Duration {
        let (from, names) = (self.t, self.names);
        while !self.works() {
            let most = if self.names > names { most + NEW_ADDRESS } else { most };
            assert!(
                self.t - from <= most,
                "not working {:?} after; the budget is {most:?}",
                self.t - from
            );
            self.t += secs(1);
            self.tick();
        }
        self.t - from
    }

    fn network_down(&mut self) {
        self.network = false;
        self.offline_since = Some(self.t);
    }

    fn network_up(&mut self) {
        self.network = true;
        self.offline_since = None;
    }

    /// The machine sleeps for `d`: nothing runs, the monotonic clock stands
    /// still, the wall clock does not.
    fn sleep(&mut self, d: Duration) {
        self.t += d;
        self.slept += d;
    }
}

fn budget(target: u64) -> Duration {
    secs(target) - PHONE
}

/// Network drops, then returns: within 60 s of its return. A tunnel that
/// lived through it, one whose program gave up, and one Cloudflare dropped.
#[test]
fn the_network_returning_after_30_s_or_10_min_works_within_60_s() {
    for (outage, exits, dropped) in [
        (secs(30), None, false),
        (secs(600), None, false),
        (secs(600), Some(secs(10)), false),
        (secs(600), None, true),
        (secs(30), Some(secs(10)), true),
    ] {
        let mut w = World::settled();
        w.exits_offline = exits;
        w.network_down();
        w.run_for(outage);
        if dropped {
            w.carried.clear();
        }
        w.network_up();
        let took = w.works_within(budget(60));
        eprintln!("outage {outage:?}, exits {exits:?}, dropped {dropped}: {took:?}");
    }
}

/// cloudflared exits, or Cloudflare drops its tunnel while the network is
/// fine: within 60 s.
#[test]
fn the_tunnel_ending_or_dropped_works_within_60_s() {
    let mut w = World::settled();
    w.ended();
    w.works_within(budget(60));
    // Dropped at any moment between two looks.
    for at in 0..20 {
        let mut w = World::settled();
        w.run_for(secs(at));
        w.carried.clear();
        w.works_within(budget(60));
    }
}

/// The Mac wakes: within 60 s, whether Cloudflare kept the tunnel or not,
/// and whether the network is there at once or a little later.
#[test]
fn waking_works_within_60_s_of_waking() {
    for (dropped, network_after) in [(false, 0), (true, 0), (true, 20)] {
        let mut w = World::settled();
        w.network_down();
        w.sleep(secs(600));
        if dropped {
            w.carried.clear();
        }
        w.run_for(secs(network_after));
        w.network_up();
        w.works_within(budget(60));
    }
}

/// `weft remote` crashes: weftd starts it again after its first wait, and a
/// new tunnel is up and reported, within 30 s.
#[test]
fn weft_remote_crashing_works_within_30_s() {
    let mut w = World::start(true);
    w.works_within(budget(30) - REMOTE_AGAIN);
}

/// weftd crashes with Start at login on: the service starts it, which
/// starts `weft remote`: within 30 s.
#[test]
fn weftd_crashing_with_start_at_login_works_within_30_s() {
    let mut w = World::start(true);
    w.works_within(budget(30) - SERVICE_AGAIN);
}

/// After a restart, the service starts Weft at login, often before the
/// network is up: within 60 s of login, with the network up in its first
/// 20 s.
#[test]
fn logging_in_works_within_60_s() {
    for network_after in [0, 5, 20] {
        let mut w = World::start(network_after == 0);
        w.run_for(secs(network_after));
        w.network_up();
        w.works_within(budget(60) - secs(network_after));
    }
}

/// Cloudflare publishes a name late, as in December 2026: the phone is told
/// of no address before it exists, and a second tunnel stands beside the
/// first until one of them has a name.
#[test]
fn a_name_published_late_is_waited_for_beside_a_second() {
    for (names, within) in [
        // The second's name is there first.
        (vec![secs(600), secs(5)], 30 + 15),
        // The first's is, while the second waits.
        (vec![secs(400), secs(600)], 400 + 10),
        // Neither for long: both are given up after 15 minutes.
        (vec![secs(9000), secs(9000)], 15 * 60 + 30),
    ] {
        let mut w = World::start(true);
        w.published = names.clone();
        let took = w.works_within(secs(within));
        assert_eq!(w.most, 2, "{names:?}");
        assert!(w.started <= 4, "{names:?}: {} started", w.started);
        w.run_for(secs(300));
        assert!(w.works() && w.second.is_none(), "{names:?}: one is left, and it is kept");
        eprintln!("{names:?}: {took:?}");
    }
}

/// Where a machine has one address, a second tunnel would take the first's.
#[test]
fn no_second_is_opened_where_the_address_is_the_machines() {
    let mut w = World::start(true);
    w.recovery.may_open_second = false;
    w.published = vec![secs(500)];
    w.works_within(secs(500 + 20));
    assert_eq!((w.most, w.started), (1, 1));
}

/// A provider that refuses for too many asks is asked less and less.
#[test]
fn a_provider_that_refuses_is_not_asked_on_and_on() {
    let mut w = World::settled();
    w.refuses = true;
    w.ended();
    let before = w.started;
    w.run_for(secs(600));
    assert!(w.started - before <= 9, "{} in ten minutes", w.started - before);
    w.refuses = false;
    w.works_within(secs(5 * 60 + 30));
}

/// The scenarios fail when a target is missed: a tunnel never carried again
/// is never "working".
#[test]
#[should_panic(expected = "not working")]
fn a_missed_target_is_a_failed_test() {
    let mut w = World::settled();
    w.carried.clear();
    w.recovery = Recovery::new(w.mono(), w.wall());
    // Nothing looks: the tunnel is never found gone.
    w.recovery.health.new_name(w.mono() + secs(3600));
    w.works_within(budget(60));
}
