//! What runs under an agent's harness, told by the processes themselves: a
//! command often outlives the call that ran it, and the harness too. A process is an agent's when it was seen under its
//! harness, when it shares a process session with one that was, or when the
//! mark is in its environment, which macOS hides for its own programs
//! (`bash`, `sleep`).
//!
//! A process is always meant with the time it started: the system gives the
//! number of one that is gone to another, which may be anybody's. Those seen
//! are kept in a file, for a weftd that starts after one that crashed.
//!
//! Every harness runs a command in a process session of its own, led by the
//! shell that runs it. Once that shell is gone and something still runs in its
//! session, the command left it there (`server &`), and no harness tells of it.
//! Nor of one that took a session of its own (`setsid server &`), once the
//! shell that started it is gone.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::sync::{Arc, Mutex};

use weft_core::sessions::Process;

use crate::process::{Life, life};

/// The variable that marks every process of one agent's session.
pub(super) const MARK: &str = "WEFT_AGENT";

/// The processes of one agent's session that are known to run.
pub(super) struct Seen {
    mark: String,
    file: PathBuf,
    /// The harness, which leads a process session of its own.
    leader: Option<Process>,
    processes: Vec<Process>,
    /// Those of them whose starter was gone at the last look while the harness
    /// ran: the system gave them to a process of nobody's agent.
    orphans: BTreeSet<u32>,
    /// The process sessions its processes led, and each process that may have
    /// led one: a shell is often gone before it is looked at.
    led: BTreeSet<u32>,
    /// What starts the commands, for the thread that notes each as it starts.
    #[cfg(target_os = "macos")]
    near: Arc<Mutex<Near>>,
    /// Those whose environment was read for the mark.
    read: BTreeSet<(u32, String)>,
    /// The process sessions the person had stopped.
    stopped: BTreeSet<u32>,
}

/// The harness and those nearest under it, and what they started since the
/// last look.
#[cfg(target_os = "macos")]
#[derive(Default)]
struct Near {
    pids: Vec<u32>,
    started: Vec<u32>,
}

/// What still runs in a process session of the agent's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Left {
    /// The process session.
    pub session: u32,
    /// The words of the first process of it that still runs.
    pub name: String,
    /// When the first of it that still runs began.
    pub began: Option<i64>,
    /// What started it is gone: no harness knows of it.
    pub alone: bool,
    /// The process session that it was started from: a sandbox runs its
    /// command in one more.
    pub under: Option<u32>,
}

impl Seen {
    /// Of the harness `leader`, kept under `folder`.
    pub(super) fn new(leader: u32, mark: &str, folder: &Path) -> Self {
        let file = folder.join(format!("{mark}.json"));
        let leader = life(leader).map(|l| Process { pid: leader, start: l.start });
        let mut seen = Seen { leader, ..Seen::kept(mark, file, Vec::new()) };
        #[cfg(target_os = "macos")]
        seen.nearest(&BTreeMap::new());
        seen.listen();
        seen.look();
        seen
    }

    fn kept(mark: &str, file: PathBuf, processes: Vec<Process>) -> Self {
        Seen {
            mark: mark.into(),
            file,
            leader: None,
            processes,
            orphans: BTreeSet::new(),
            led: BTreeSet::new(),
            #[cfg(target_os = "macos")]
            near: Default::default(),
            read: BTreeSet::new(),
            stopped: BTreeSet::new(),
        }
    }

    /// Note every process that is the agent's now.
    pub(super) fn look(&mut self) {
        // Those that started first: each, or what it left, is among all.
        #[cfg(target_os = "macos")]
        self.led.extend(std::mem::take(&mut self.near.lock().expect("near").started));
        let all: BTreeMap<u32, Life> =
            pids().into_iter().filter_map(|p| Some((p, life(p)?))).collect();
        let marked = self.marked(&all);
        let still = |p: &&Process| all.get(&p.pid).is_some_and(|l| l.start == p.start);
        // A harness that ended and is not waited for yet still has its number.
        let leader = self.leader.iter().filter(still).map(|p| p.pid);
        let known: Vec<u32> = self.processes.iter().filter(still).map(|p| p.pid).collect();
        let held: BTreeSet<u32> = all.keys().copied().filter_map(session).collect();
        self.led.retain(|s| all.contains_key(s) || held.contains(s));
        let mut sessions: BTreeSet<u32> = leader.clone().collect();
        sessions.extend(known.iter().copied().filter_map(session));
        sessions.extend(&self.led);
        // A command that shares weftd's own session is told by its mark alone.
        if let Some(own) = session(std::process::id()) {
            sessions.remove(&own);
        }
        let mut agents: BTreeSet<u32> = leader.chain(known).chain(marked).collect();
        agents.extend(all.keys().filter(|p| session(**p).is_some_and(|s| sessions.contains(&s))));
        loop {
            let under = |(p, l): (&u32, &Life)| agents.contains(&l.parent).then_some(*p);
            let more: Vec<u32> =
                all.iter().filter_map(under).filter(|p| !agents.contains(p)).collect();
            if more.is_empty() {
                break;
            }
            agents.extend(more);
        }
        agents.remove(&std::process::id());
        self.led.extend(agents.iter().copied().filter_map(session));
        self.led.remove(&session(std::process::id()).unwrap_or_default());
        #[cfg(target_os = "macos")]
        self.nearest(&all);
        let of = |pid: u32| all.get(&pid).filter(|l| !l.zombie).map(|l| (pid, l.start.clone()));
        let harness = self.leader.as_ref().map(|p| p.pid);
        let runs = harness.is_some_and(|p| agents.contains(&p) && !all[&p].zombie);
        let given = |p: &u32| runs && Some(*p) != harness && !agents.contains(&all[p].parent);
        self.orphans = agents.iter().copied().filter(given).collect();
        let now: Vec<Process> =
            agents.into_iter().filter_map(of).map(|(pid, start)| Process { pid, start }).collect();
        if now != self.processes {
            self.processes = now;
            self.keep();
        }
    }

    /// Those started with the mark, each read once.
    fn marked(&mut self, all: &BTreeMap<u32, Life>) -> Vec<u32> {
        let wanted = format!("{MARK}={}", self.mark);
        self.read.retain(|(p, start)| all.get(p).is_some_and(|l| l.start == *start));
        let new: Vec<_> = all.iter().map(|(p, l)| (*p, l.start.clone())).collect();
        let new = new.into_iter().filter(|one| self.read.insert(one.clone()));
        new.map(|(p, _)| p)
            .filter(|p| *p != std::process::id() && environment(*p, &wanted))
            .collect()
    }

    /// Note who starts its commands now.
    #[cfg(target_os = "macos")]
    fn nearest(&self, all: &BTreeMap<u32, Life>) {
        let mut near: Vec<u32> = self.leader.iter().map(|p| p.pid).collect();
        for _ in 0..2 {
            let under = |(p, l): (&u32, &Life)| near.contains(&l.parent).then_some(*p);
            let more: Vec<u32> =
                all.iter().filter_map(under).filter(|p| !near.contains(p)).collect();
            near.extend(more);
        }
        self.near.lock().expect("near").pids = near;
    }

    /// Note each process that the harness starts as it does, for as long as
    /// this is held. The system tells of a start at once, and a shell may be
    /// gone a moment later; that macOS hides whose it was.
    #[cfg(target_os = "macos")]
    fn listen(&self) {
        let near = Arc::downgrade(&self.near);
        std::thread::spawn(move || {
            let starts = Starts::new();
            while let Some(held) = near.upgrade() {
                let pids = held.lock().expect("near").pids.clone();
                drop(held);
                if !starts.wait(&pids, std::time::Duration::from_secs(1)) {
                    continue;
                }
                let new: Vec<u32> = pids.iter().flat_map(|p| under(*p)).collect();
                if let Some(held) = near.upgrade() {
                    held.lock().expect("near").started.extend(new);
                }
            }
        });
    }

    #[cfg(not(target_os = "macos"))]
    fn listen(&self) {}

    /// The processes of each process session that is not the harness's own,
    /// from the first one started.
    fn sessions(&self) -> BTreeMap<u32, Vec<&Process>> {
        let own = self.leader.as_ref().map(|p| p.pid);
        let mut found: BTreeMap<u32, Vec<&Process>> = BTreeMap::new();
        for p in &self.processes {
            if let Some(of) = session(p.pid).filter(|s| Some(*s) != own && self.led.contains(s)) {
                found.entry(of).or_default().push(p);
            }
        }
        for members in found.values_mut() {
            let started = |p: &&Process| p.start.parse::<f64>().map_or(0, |s| (s * 1e6) as u64);
            members.sort_by_key(|p| (started(p), p.pid));
        }
        found
    }

    /// What runs in each process session that is not the harness's own.
    pub(super) fn left(&self) -> Vec<Left> {
        let sessions = self.sessions();
        let left = sessions.iter().filter_map(|(session, members)| {
            // Named by the command, where a sandbox runs it in one more.
            let inner = sessions.iter().filter(|(s, _)| above(**s) == Some(*session));
            let all: Vec<_> = members.iter().chain(inner.flat_map(|(_, m)| m)).copied().collect();
            Some(Left {
                session: *session,
                name: name(&all)?,
                began: members.first().and_then(|p| crate::process::began(&p.start)),
                alone: !members.iter().any(|p| p.pid == *session) || self.orphans.contains(session),
                under: above(*session).filter(|up| sessions.contains_key(up)),
            })
        });
        left.collect()
    }

    /// The process session of the command `id`, of `all` that its harness
    /// runs: the one that runs those words, or the only one of nobody else's.
    pub(super) fn runs(&self, id: &str, all: &[(String, String)]) -> Option<u32> {
        let mut sessions = self.sessions();
        let inner: Vec<u32> = sessions
            .keys()
            .copied()
            .filter(|s| above(*s).is_some_and(|up| sessions.contains_key(&up)))
            .collect();
        let mut others = 0;
        for (of, command) in all {
            let is = |members: &Vec<&Process>| members.iter().any(|p| runs(p.pid, command));
            match sessions.iter().find(|(_, members)| is(members)).map(|(s, _)| *s) {
                Some(found) if of == id => return Some(found),
                Some(found) => drop(sessions.remove(&found)),
                None => others += usize::from(of != id),
            }
        }
        sessions.retain(|s, _| !inner.contains(s));
        let only = sessions.len() == 1 && others == 0;
        sessions.into_keys().next().filter(|_| only)
    }

    /// The processes of this process session, which the person has stopped;
    /// none of the harness's own.
    pub(super) fn stops(&mut self, of: u32) -> Vec<u32> {
        self.look();
        if !self.led.contains(&of) || self.leader.as_ref().is_some_and(|l| l.pid == of) {
            return Vec::new();
        }
        self.stopped.insert(of);
        let all = self.sessions();
        let (mut ends, mut at) = (vec![of], 0);
        while let Some(up) = ends.get(at).copied() {
            ends.extend(
                all.keys()
                    .filter(|s| above(**s) == Some(up) && !ends.contains(s))
                    .copied()
                    .collect::<Vec<_>>(),
            );
            at += 1;
        }
        ends.iter().filter_map(|s| all.get(s)).flatten().map(|p| p.pid).collect()
    }

    /// Whether what ran in this process session was stopped by the person.
    pub(super) fn was_stopped(&mut self, of: u32) -> bool {
        self.stopped.remove(&of)
    }

    fn keep(&self) {
        if let Ok(text) = serde_json::to_string(&self.processes) {
            let _ = crate::kept::write(&self.file, &text);
        }
    }

    /// End every process that is still there, and forget them.
    pub(super) fn end(&mut self) {
        self.look();
        let wanted = format!("{MARK}={}", self.mark);
        let marked = |p: &u32| *p != std::process::id() && environment(*p, &wanted);
        let mut left: BTreeSet<u32> = self.processes.iter().map(|p| p.pid).collect();
        left.extend(pids().into_iter().filter(marked));
        crate::pane::end_now(&left.into_iter().collect::<Vec<_>>());
        let _ = std::fs::remove_file(&self.file);
        self.processes.clear();
    }
}

/// End what the agents of a weftd that is gone left running, as it kept them
/// under `folder`.
pub fn end_all(folder: &Path) {
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()) {
        let Some(mark) = file.file_name().and_then(|n| n.to_str()?.strip_suffix(".json")) else {
            continue;
        };
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let processes = serde_json::from_str(&text).unwrap_or_default();
        Seen::kept(mark, file.clone(), processes).end();
    }
}

/// What a process was started with, as a person would type it.
fn words(pid: u32) -> Option<String> {
    let me = crate::process::info(pid)?;
    Some(me.argv0.into_iter().chain(me.args).collect::<Vec<_>>().join(" "))
}

/// Whether a process runs exactly this command: a shell that was given it, or
/// what the shell became.
fn runs(pid: u32, command: &str) -> bool {
    let shell = || crate::process::info(pid).is_some_and(|i| i.args.iter().any(|a| a == command));
    let plain = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (program, rest) = command.trim().split_once(' ').unwrap_or((command.trim(), ""));
    let program = program.rsplit('/').next().unwrap_or(program);
    shell() || words(pid).is_some_and(|w| plain(&w) == plain(&format!("{program} {rest}")))
}

/// What to call what runs in a process session, `members` from the first one
/// started: past the shells and the sandbox it was started through.
fn name(members: &[&Process]) -> Option<String> {
    const FITS: usize = 300;
    let through = |words: &String| words.len() > FITS || words.split(' ').any(|w| w == "-c");
    let all: Vec<String> = members.iter().filter_map(|p| words(p.pid)).collect();
    let named = all.iter().find(|w| !through(w)).or(all.first())?;
    Some(named.chars().take(FITS).collect())
}

/// The children of `pid`.
#[cfg(target_os = "macos")]
fn under(pid: u32) -> Vec<u32> {
    let mut pids = [0 as libc::pid_t; 256];
    let size = std::mem::size_of_val(&pids) as libc::c_int;
    // SAFETY: `pids` is `size` bytes, and the kernel writes at most that many.
    let got =
        unsafe { libc::proc_listchildpids(pid as libc::pid_t, pids.as_mut_ptr().cast(), size) };
    let got = usize::try_from(got).unwrap_or(0).min(pids.len());
    pids[..got].iter().filter_map(|p| u32::try_from(*p).ok()).filter(|p| *p > 0).collect()
}

/// Waits for the processes it is told of to start another: the system says so
/// as it happens, and a shell may be gone a moment later.
#[cfg(target_os = "macos")]
struct Starts(libc::c_int);

#[cfg(target_os = "macos")]
impl Starts {
    fn new() -> Self {
        // SAFETY: a new descriptor, closed as this is dropped.
        Starts(unsafe { libc::kqueue() })
    }

    /// Whether one of `pids` started another within `most`.
    fn wait(&self, pids: &[u32], most: std::time::Duration) -> bool {
        let most = libc::timespec {
            tv_sec: most.as_secs() as libc::time_t,
            tv_nsec: libc::c_long::from(most.subsec_nanos()),
        };
        let now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        let of = |pid: u32| libc::kevent {
            ident: pid as usize,
            filter: libc::EVFILT_PROC,
            flags: libc::EV_ADD | libc::EV_CLEAR,
            fflags: libc::NOTE_FORK,
            data: 0,
            udata: std::ptr::null_mut(),
        };
        for pid in pids {
            // One that is gone is refused, and that is all.
            // SAFETY: one change is read, and no event is asked for.
            unsafe { libc::kevent(self.0, &of(*pid), 1, std::ptr::null_mut(), 0, &now) };
        }
        let mut told = of(0);
        // SAFETY: at most one event is written, to `told`.
        unsafe { libc::kevent(self.0, std::ptr::null(), 0, &mut told, 1, &most) > 0 }
    }
}

#[cfg(target_os = "macos")]
impl Drop for Starts {
    fn drop(&mut self) {
        // SAFETY: its own descriptor.
        unsafe { libc::close(self.0) };
    }
}

/// The process session that the leader of this one was started from.
fn above(of: u32) -> Option<u32> {
    session(life(of)?.parent).filter(|up| *up != of)
}

/// The process session `pid` is in.
fn session(pid: u32) -> Option<u32> {
    // SAFETY: asks the kernel about a process id; no memory is touched.
    u32::try_from(unsafe { libc::getsid(pid as libc::pid_t) }).ok().filter(|s| *s > 0)
}

#[cfg(target_os = "linux")]
fn pids() -> Vec<u32> {
    let all = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    all.filter_map(|e| e.file_name().to_str()?.parse().ok()).collect()
}

#[cfg(target_os = "macos")]
fn pids() -> Vec<u32> {
    // SAFETY: with no buffer it only counts.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    // Some room for those that start in between.
    let mut pids = vec![0 as libc::pid_t; usize::try_from(count).unwrap_or(0) + 64];
    let size = std::mem::size_of_val(pids.as_slice()) as libc::c_int;
    // SAFETY: `pids` is `size` bytes, and the kernel writes at most that many.
    let got = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), size) };
    pids.truncate(usize::try_from(got).unwrap_or(0));
    pids.into_iter().filter_map(|p| u32::try_from(p).ok()).collect()
}

/// Whether `pid` runs with the variable `wanted` (`NAME=value`), as far as
/// the system shows it.
fn environment(pid: u32, wanted: &str) -> bool {
    crate::process::environment(pid)
        .is_some_and(|e| e.split(|b| *b == 0).any(|v| v == wanted.as_bytes()))
}
