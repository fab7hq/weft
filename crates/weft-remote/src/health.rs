//! The tunnel seen from outside, and the machine's own sleep and network
//! (remote.md §7, §11a). Only rules: the loop gives the time and
//! what each look answered, and does what these say.
//!
//! Sleep is found from the wall clock against the tick: the monotonic clock
//! (`Instant`) does not advance while a Mac sleeps or a Linux machine is
//! suspended, so a tick that comes late by it never shows a sleep. The wall
//! clock does advance.

use std::time::{Duration, Instant, SystemTime};

use crate::account::{Probe, Reported};
use crate::names::Lookup;

/// The wall clock ran this far ahead of the tick: the machine slept.
pub const SLEPT: Duration = Duration::from_secs(15);
/// A new name is not looked at from outside for this long: until it is known
/// everywhere, a lookup of it can say it does not exist.
pub const NEW_NAME: Duration = Duration::from_secs(120);
/// A new name is told to the service once its own name servers answer it
/// (`names::published`). Resolvers learn it only then, and one asked sooner
/// answers that it does not exist and keeps that answer for a minute or more:
/// a phone that looked it up too soon could not reach it for 90 s. Cloudflare
/// published a quick tunnel's name 1.7 to 25.7 s after it was printed (five
/// tunnels, 2026-11-26), and minutes after in December 2026, so no fixed wait
/// fits: one they say does not exist is never told.
/// Between lookups of a new name at its own name servers.
pub const NAME_LOOK_EVERY: Duration = Duration::from_secs(1);
/// Between lookups of one that is late.
pub const LATE_LOOK_EVERY: Duration = Duration::from_secs(5);
/// A name its name servers answer unclearly is told after this.
pub const NAME_WAIT_MOST: Duration = Duration::from_secs(60);
/// A name not published after this is late: a second tunnel is opened beside
/// it, where each has an address of its own.
pub const NAME_LATE: Duration = Duration::from_secs(30);
/// A name not published after this is given up, and its tunnel started again.
/// Most late ones were published within 14 minutes (cloudflared issue 1835).
pub const NAME_GIVEN_UP: Duration = Duration::from_secs(15 * 60);
/// When no name server can be asked at all (no resolver to find them), the
/// name is told this long after it appears, as before the lookup.
pub const PUBLISHED: Duration = Duration::from_secs(11);
/// How often the tunnel is looked at while it answers: often enough that one
/// Cloudflare dropped is found, ended and replaced within the 60 s target
/// (15 + 2 × 10 s of looks, then a new tunnel's few seconds).
pub const LOOK_EVERY: Duration = Duration::from_secs(15);
/// How often the network is looked at while it does not answer.
pub const OFFLINE_EVERY: Duration = Duration::from_secs(5);
/// Between looks that find the tunnel gone.
pub const GONE_EVERY: Duration = Duration::from_secs(10);
/// Looks in a row that find it gone before it is started again.
pub const GONE_TIMES: u32 = 3;

/// What the loop is to look at now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    Nothing,
    /// The tunnel's address, from outside.
    Tunnel,
    /// Whether the network answers at all: there is no tunnel up to look at.
    Network,
}

/// What a look changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Seen {
    /// The network answers again after it did not: tell the service the
    /// address again, and start the tunnel without waiting.
    pub back: bool,
    /// The tunnel runs here but nothing reaches it: end it, so it starts
    /// again with a new address.
    pub recycle: bool,
}

/// A tunnel's new name, from the moment its program gave it until resolvers
/// know it.
struct NewName {
    since: Instant,
    /// What its own name servers last said of it.
    said: Option<Lookup>,
    looking: bool,
    next_look: Instant,
    given_up: bool,
}

impl NewName {
    fn new(mono: Instant) -> Self {
        NewName { since: mono, said: None, looking: false, next_look: mono, given_up: false }
    }

    /// Whether resolvers know it by now: its name servers answer it, or none
    /// could be asked and `PUBLISHED` has passed, or their answer is unclear
    /// and `NAME_WAIT_MOST` has.
    fn published(&self, mono: Instant) -> bool {
        match self.said {
            Some(Lookup::Found) => true,
            Some(Lookup::NotYet) => false,
            Some(Lookup::CannotAsk) => mono >= self.since + PUBLISHED,
            Some(Lookup::Unclear) | None => mono >= self.since + NAME_WAIT_MOST,
        }
    }

    /// Whether its name servers said it does not exist, and nothing since.
    fn missing(&self) -> bool {
        self.said == Some(Lookup::NotYet)
    }

    fn late(&self, mono: Instant) -> bool {
        self.missing() && mono >= self.since + NAME_LATE
    }

    /// Whether to ask its name servers now; noted as on its way when so.
    fn due(&mut self, mono: Instant) -> bool {
        let done = self.published(mono) || self.said == Some(Lookup::CannotAsk);
        if done || self.looking || mono < self.next_look {
            return false;
        }
        self.looking = true;
        true
    }

    fn seen(&mut self, mono: Instant, lookup: Lookup) {
        self.looking = false;
        // Not being able to ask does not make a missing name exist.
        if !(self.missing() && lookup == Lookup::CannotAsk) {
            self.said = Some(lookup);
        }
        self.next_look = mono + if self.late(mono) { LATE_LOOK_EVERY } else { NAME_LOOK_EVERY };
    }

    /// Whether to start its tunnel again, for another name; said once.
    fn give_up(&mut self, mono: Instant) -> bool {
        let due = self.missing() && mono >= self.since + NAME_GIVEN_UP;
        due && !std::mem::replace(&mut self.given_up, true)
    }
}

pub struct Health {
    mono: Instant,
    wall: SystemTime,
    next_look: Instant,
    looking: bool,
    gone: u32,
    offline: bool,
    /// The name the tunnel last gave.
    name: Option<NewName>,
}

impl Health {
    pub fn new(mono: Instant, wall: SystemTime) -> Self {
        Health {
            mono,
            wall,
            next_look: mono + NEW_NAME,
            looking: false,
            gone: 0,
            offline: false,
            name: None,
        }
    }

    /// A tick at these times: whether the machine slept since the last one.
    /// Awake again, perhaps on another network, the next look is now.
    pub fn tick(&mut self, mono: Instant, wall: SystemTime) -> bool {
        let ran = mono.saturating_duration_since(self.mono);
        let passed = wall.duration_since(self.wall).unwrap_or_default();
        (self.mono, self.wall) = (mono, wall);
        let slept = passed.saturating_sub(ran) > SLEPT;
        if slept {
            self.next_look = self.next_look.min(mono);
        }
        slept
    }

    /// What to look at now, if anything; noted as on its way when there is.
    /// A tunnel whose name does not exist yet cannot be reached, and is not
    /// gone for that.
    pub fn due(&mut self, mono: Instant, up: bool) -> Due {
        let unnamed = up && self.name.as_ref().is_some_and(NewName::missing);
        if self.looking || unnamed || mono < self.next_look {
            return Due::Nothing;
        }
        self.looking = true;
        if up { Due::Tunnel } else { Due::Network }
    }

    /// A new address: looked at once it is known everywhere, and asked of its
    /// own name servers until they answer it.
    pub fn new_name(&mut self, mono: Instant) {
        self.take(NewName::new(mono), mono + NEW_NAME);
    }

    fn take(&mut self, name: NewName, look: Instant) {
        self.next_look = look;
        self.gone = 0;
        self.name = Some(name);
    }

    /// Whether resolvers know the tunnel's name by now.
    pub fn published(&self, mono: Instant) -> bool {
        self.name.as_ref().is_none_or(|n| n.published(mono))
    }

    /// Whether the tunnel's name should exist by now and does not.
    pub fn late(&self, mono: Instant) -> bool {
        self.name.as_ref().is_some_and(|n| n.late(mono))
    }

    /// Whether to ask the new name's name servers now; noted as on its way
    /// when so.
    pub fn name_due(&mut self, mono: Instant) -> bool {
        self.name.as_mut().is_some_and(|n| n.due(mono))
    }

    /// What the name servers said of the new name.
    pub fn name_seen(&mut self, mono: Instant, lookup: Lookup) {
        let Some(name) = &mut self.name else { return };
        name.seen(mono, lookup);
        if lookup == Lookup::Found {
            // Published late: not every name server may have it at once.
            self.next_look = self.next_look.max(mono + LOOK_EVERY);
        }
    }

    /// What a look at the tunnel answered.
    pub fn seen(&mut self, mono: Instant, probe: Probe) -> Seen {
        self.looking = false;
        let back = probe != Probe::Offline && std::mem::take(&mut self.offline);
        let mut seen = Seen { back, recycle: false };
        match probe {
            Probe::Up => {
                self.gone = 0;
                self.next_look = mono + LOOK_EVERY;
            }
            Probe::Offline => {
                self.gone = 0;
                self.offline = true;
                self.next_look = mono + OFFLINE_EVERY;
            }
            Probe::Gone => {
                self.gone += 1;
                self.next_look = mono + GONE_EVERY;
                if self.gone >= GONE_TIMES {
                    self.gone = 0;
                    seen.recycle = true;
                }
            }
        }
        seen
    }

    /// What a look at the network answered, with no tunnel up to look at.
    pub fn network(&mut self, mono: Instant, online: bool) -> Seen {
        self.looking = false;
        let back = online && std::mem::take(&mut self.offline);
        self.offline = !online;
        self.next_look = mono + OFFLINE_EVERY;
        Seen { back, recycle: false }
    }

    /// No answer came back at all (the look's thread was lost): look again.
    pub fn lost(&mut self, mono: Instant) {
        self.looking = false;
        self.next_look = mono + OFFLINE_EVERY;
    }
}

/// What the loop is to do, by these rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// Look at the tunnel's address from outside.
    LookAtTunnel(String),
    /// Look at whether the network answers.
    LookAtNetwork,
    /// Ask the address's own name servers whether its name is published.
    LookUpName(String),
    /// Tell the service this address.
    Report(String),
    /// Start a tunnel waiting to start again now.
    PokeTunnel,
    /// End the tunnel's program: it carries nothing.
    Recycle,
    /// Start a second tunnel beside the first, whose name is late.
    OpenSecond,
    /// The second's name is published first: it takes the first's place.
    TakeSecond(String),
    /// The first's name is published: end the second.
    CloseSecond,
    /// End the second's program, so that it gives another name.
    RecycleSecond,
}

/// The tunnel beside the first: no address before its program gives one.
#[derive(Default)]
struct Second(Option<(String, NewName)>);

/// The machine's side of every recovery (remote.md §11a): when to look,
/// when to tell the service, and what a look or a wake changes. The loop
/// does each act; the scenario tests drive the same rules on a clock of
/// their own.
pub struct Recovery {
    pub health: Health,
    pub reported: Reported,
    /// Whether a second tunnel may run beside the first: each start gives an
    /// address of its own.
    pub may_open_second: bool,
    second: Option<Second>,
}

impl Recovery {
    pub fn new(mono: Instant, wall: SystemTime) -> Self {
        Recovery {
            health: Health::new(mono, wall),
            reported: Reported::default(),
            may_open_second: false,
            second: None,
        }
    }

    /// A tick. `address` is the tunnel's while it is up; `tunnel` whether a
    /// tunnel is started at all; `joined` whether this machine is on an
    /// account to report to.
    pub fn tick(
        &mut self,
        mono: Instant,
        wall: SystemTime,
        address: Option<&str>,
        tunnel: bool,
        joined: bool,
    ) -> Vec<Act> {
        let mut acts = Vec::new();
        if self.health.tick(mono, wall) {
            // Awake again, perhaps on another network.
            acts.extend(self.back());
        }
        if tunnel {
            match (self.health.due(mono, address.is_some()), address) {
                (Due::Tunnel, Some(a)) => acts.push(Act::LookAtTunnel(a.to_string())),
                (Due::Network, _) => acts.push(Act::LookAtNetwork),
                _ => {}
            }
        }
        if let Some(a) = address.filter(|_| self.health.name_due(mono)) {
            acts.push(Act::LookUpName(a.to_string()));
        }
        acts.extend(self.names(mono, address));
        if !acts.iter().any(|a| matches!(a, Act::TakeSecond(_))) {
            acts.extend(self.report(mono, address, joined));
        }
        acts
    }

    /// Which of two tunnels to keep, and whether to open the second.
    fn names(&mut self, mono: Instant, address: Option<&str>) -> Vec<Act> {
        let mut acts = Vec::new();
        let first = self.health.name.as_mut().filter(|_| address.is_some());
        let published = first.as_ref().is_some_and(|n| n.published(mono));
        match &mut self.second {
            Some(_) if published => {
                self.second = None;
                acts.push(Act::CloseSecond);
            }
            Some(Second(Some((a, name)))) if name.published(mono) => {
                acts.push(Act::TakeSecond(a.clone()));
                if let Some(Second(Some((_, name)))) = self.second.take() {
                    let look = (name.since + NEW_NAME).max(mono + LOOK_EVERY);
                    self.health.take(name, look);
                }
            }
            Some(Second(Some((a, name)))) => {
                if name.due(mono) {
                    acts.push(Act::LookUpName(a.clone()));
                }
                if name.give_up(mono) {
                    acts.push(Act::RecycleSecond);
                }
            }
            Some(Second(None)) => {}
            None if self.may_open_second && first.as_ref().is_some_and(|n| n.late(mono)) => {
                self.second = Some(Second::default());
                acts.push(Act::OpenSecond);
            }
            None => {}
        }
        let first = self.health.name.as_mut().filter(|_| address.is_some());
        if first.is_some_and(|n| n.give_up(mono)) {
            acts.push(Act::Recycle);
        }
        acts
    }

    /// The second tunnel gave this address, or ended and has none.
    pub fn second_is(&mut self, mono: Instant, address: Option<String>) {
        if let Some(second) = &mut self.second {
            second.0 = address.map(|a| (a, NewName::new(mono)));
        }
    }

    /// What the name servers said of this address's name, the first tunnel's
    /// or the second's.
    pub fn named(&mut self, mono: Instant, of: &str, address: Option<&str>, lookup: Lookup) {
        if address == Some(of) {
            self.health.name_seen(mono, lookup);
        } else if let Some(Second(Some((a, name)))) = &mut self.second
            && a == of
        {
            name.seen(mono, lookup);
        }
    }

    /// The tunnel was stopped, and any beside it.
    pub fn stopped(&mut self) {
        self.second = None;
    }

    /// Tell the service `address` if it is due.
    pub fn report(&mut self, mono: Instant, address: Option<&str>, joined: bool) -> Option<Act> {
        let a = address.filter(|_| joined && self.health.published(mono))?;
        self.reported.due(a, mono).then(|| Act::Report(a.to_string()))
    }

    /// What a look at the tunnel answered.
    pub fn seen(&mut self, mono: Instant, probe: Probe) -> Vec<Act> {
        let seen = self.health.seen(mono, probe);
        let mut acts = if seen.back { self.back() } else { Vec::new() };
        if seen.recycle {
            acts.push(Act::Recycle);
        }
        acts
    }

    /// What a look at the network answered.
    pub fn network(&mut self, mono: Instant, online: bool) -> Vec<Act> {
        if self.health.network(mono, online).back { self.back() } else { Vec::new() }
    }

    /// The network answers again, or the machine woke: tell the service the
    /// address again at once, and start a tunnel waiting to start
    /// now.
    fn back(&mut self) -> Vec<Act> {
        self.reported.again();
        vec![Act::PokeTunnel]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at() -> (Instant, SystemTime) {
        (Instant::now(), SystemTime::now())
    }

    /// The check that never fired on macOS: the tick's own clock stood still
    /// through ten minutes of sleep, and only the wall clock moved.
    #[test]
    fn a_ten_minute_wall_jump_within_one_tick_is_a_wake() {
        let (mono, wall) = at();
        let mut h = Health::new(mono, wall);
        let one = Duration::from_secs(1);
        assert!(!h.tick(mono + one, wall + one), "an ordinary tick");
        let woke = h.tick(mono + one * 2, wall + one + Duration::from_secs(600));
        assert!(woke, "the wall clock ran ten minutes ahead of the tick");
        assert_eq!(h.due(mono + one * 2, true), Due::Tunnel, "looked at at once");
    }

    /// A tick that comes late because the machine was busy is not a sleep:
    /// both clocks moved together.
    #[test]
    fn a_late_tick_on_a_busy_machine_is_not_a_wake() {
        let (mono, wall) = at();
        let mut h = Health::new(mono, wall);
        let late = Duration::from_secs(40);
        assert!(!h.tick(mono + late, wall + late));
        // And a wall clock set back is no sleep either.
        assert!(!h.tick(mono + late * 2, wall));
    }

    /// Offline, then answering: back once, which the loop turns into one
    /// report and a tunnel started without waiting; looked at every 5 s
    /// while offline.
    #[test]
    fn the_network_coming_back_is_noticed_once() {
        let (mono, wall) = at();
        let mut h = Health::new(mono, wall);
        let t = mono + NEW_NAME;
        assert_eq!(h.due(t, true), Due::Tunnel);
        assert_eq!(h.seen(t, Probe::Offline), Seen::default());
        assert_eq!(h.due(t + Duration::from_secs(4), true), Due::Nothing);
        let t = t + OFFLINE_EVERY;
        assert_eq!(h.due(t, true), Due::Tunnel, "looked at again 5 s later");
        assert_eq!(h.seen(t, Probe::Up), Seen { back: true, recycle: false });
        let t = t + LOOK_EVERY;
        assert_eq!(h.due(t, true), Due::Tunnel);
        assert_eq!(h.seen(t, Probe::Up), Seen::default(), "back only once");
    }

    /// Back, the loop tells the service the address it already took once
    /// more, at once, and only once.
    #[test]
    fn coming_back_reports_the_address_once() {
        use crate::account::Reported;
        let now = Instant::now();
        let mut r = Reported::default();
        assert!(r.due("https://a.example", now));
        r.taken("https://a.example", now);
        assert!(!r.due("https://a.example", now), "taken: not sent again");
        r.again();
        assert!(r.due("https://a.example", now), "back: sent again");
        assert!(!r.due("https://a.example", now), "once: it is on its way");
    }

    /// The address the service took is told again every 5 minutes, so the
    /// service's last-heard time is never older than that.
    #[test]
    fn the_service_hears_from_the_machine_every_five_minutes() {
        use crate::account::Reported;
        let now = Instant::now();
        let mut r = Reported::default();
        assert!(r.due("https://a.example", now));
        r.taken("https://a.example", now);
        let almost = now + Duration::from_secs(5 * 60 - 1);
        assert!(!r.due("https://a.example", almost));
        assert!(r.due("https://a.example", now + Duration::from_secs(5 * 60)));
    }

    /// With no tunnel up, the network itself is looked at, so its return
    /// still starts the tunnel without waiting.
    #[test]
    fn with_no_tunnel_up_the_network_is_looked_at() {
        let (mono, wall) = at();
        let mut h = Health::new(mono, wall);
        let t = mono + NEW_NAME;
        assert_eq!(h.due(t, false), Due::Network);
        assert_eq!(h.network(t, false), Seen::default());
        let t = t + OFFLINE_EVERY;
        assert_eq!(h.due(t, false), Due::Network);
        assert_eq!(h.network(t, true), Seen { back: true, recycle: false });
        assert_eq!(h.network(t + OFFLINE_EVERY, true), Seen::default());
    }

    /// Three looks in a row that find it gone, 10 s apart, end the tunnel.
    #[test]
    fn a_tunnel_gone_three_looks_in_a_row_is_started_again() {
        let (mono, wall) = at();
        let mut h = Health::new(mono, wall);
        let mut t = mono + NEW_NAME;
        for n in 1..=GONE_TIMES {
            assert_eq!(h.due(t, true), Due::Tunnel, "look {n}");
            let seen = h.seen(t, Probe::Gone);
            assert_eq!(seen.recycle, n == GONE_TIMES, "look {n}");
            t += GONE_EVERY;
        }
        // An answer between resets the count.
        h.seen(t, Probe::Gone);
        h.seen(t, Probe::Up);
        assert!(!h.seen(t, Probe::Gone).recycle && !h.seen(t, Probe::Gone).recycle);
    }

    /// A new name is told to the service only once its own name servers
    /// answer it: a device that looks it up sooner is told it does not exist,
    /// and keeps that answer for a minute or more.
    #[test]
    fn a_new_name_is_reported_once_its_name_servers_answer_it() {
        let (mono, wall) = at();
        let mut r = Recovery::new(mono, wall);
        r.health.new_name(mono);
        let name = "https://new.example";
        let reports = |acts: &[Act]| acts.iter().filter(|a| matches!(a, Act::Report(_))).count();
        let acts = r.tick(mono, wall, Some(name), true, true);
        assert!(acts.contains(&Act::LookUpName(name.into())), "asked at once: {acts:?}");
        assert_eq!(reports(&acts), 0, "not as it appears");
        let t = mono + Duration::from_millis(400);
        assert!(
            !r.tick(t, wall, Some(name), true, true).contains(&Act::LookUpName(name.into())),
            "one at a time"
        );
        r.health.name_seen(t, Lookup::NotYet);
        let t = mono + Duration::from_secs(25);
        let acts = r.tick(t, wall, Some(name), true, true);
        assert!(acts.contains(&Act::LookUpName(name.into())), "asked again: {acts:?}");
        assert_eq!(reports(&acts), 0, "not yet published, past the old 11 s");
        r.health.name_seen(t, Lookup::Found);
        let acts = r.tick(t, wall, Some(name), true, true);
        assert!(acts.contains(&Act::Report(name.into())), "{acts:?}");
    }

    /// Published in under 2 s, the name is told then, not after a fixed wait.
    #[test]
    fn a_name_published_at_once_is_told_at_once() {
        let (mono, wall) = at();
        let mut r = Recovery::new(mono, wall);
        r.health.new_name(mono);
        let name = "https://new.example";
        r.tick(mono, wall, Some(name), true, true);
        let t = mono + Duration::from_millis(1700);
        r.health.name_seen(t, Lookup::Found);
        assert!(r.tick(t, wall, Some(name), true, true).contains(&Act::Report(name.into())));
    }

    /// An unclear answer keeps the service waiting at most `NAME_WAIT_MOST`;
    /// none to ask, the name is told after `PUBLISHED`.
    #[test]
    fn a_name_nobody_can_confirm_is_told_anyway() {
        let (mono, wall) = at();
        let mut h = Health::new(mono, wall);
        h.new_name(mono);
        h.name_seen(mono, Lookup::Unclear);
        assert!(!h.published(mono + NAME_WAIT_MOST - Duration::from_millis(1)));
        assert!(h.published(mono + NAME_WAIT_MOST));
        h.new_name(mono);
        h.name_seen(mono, Lookup::CannotAsk);
        assert!(!h.published(mono + PUBLISHED - Duration::from_millis(1)));
        assert!(h.published(mono + PUBLISHED));
        assert!(!h.name_due(mono + PUBLISHED), "nothing to ask");
    }

    /// A phone told of a name that does not exist keeps that answer. Losing
    /// the name servers for a moment does not make it exist.
    #[test]
    fn a_name_that_does_not_exist_is_never_told() {
        let (mono, wall) = at();
        let mut h = Health::new(mono, wall);
        h.new_name(mono);
        h.name_seen(mono, Lookup::NotYet);
        let long = mono + NAME_GIVEN_UP * 2;
        assert!(!h.published(long));
        assert_eq!(h.due(long, true), Due::Nothing, "nor looked at from outside");
        h.name_seen(mono, Lookup::CannotAsk);
        assert!(!h.published(long) && h.name_due(long), "asked on");
        h.name_seen(long, Lookup::Found);
        assert!(h.published(long));
    }
}
