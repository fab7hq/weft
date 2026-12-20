//! What an agent's harness leaves running when it ends: a command it started
//! often outlives it. A process is an agent's when it was seen under its
//! harness, when it shares a process session with one that was, or when the
//! mark is in its environment, which macOS hides for its own programs
//! (`bash`, `sleep`).
//!
//! A process is always meant with the time it started: the system gives the
//! number of one that is gone to another, which may be anybody's. Those seen
//! are kept in a file, for a weftd that starts after one that crashed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use weft_core::sessions::Process;

use crate::process::{Life, life};

/// The variable that marks every process of one agent's session.
pub const MARK: &str = "WEFT_AGENT";

/// The processes of one agent's session that are known to run.
pub struct Seen {
    mark: String,
    file: PathBuf,
    /// The harness, which leads a process session of its own.
    leader: Option<Process>,
    processes: Vec<Process>,
}

impl Seen {
    /// Of the harness `leader`, kept under `folder`.
    pub fn new(leader: u32, mark: &str, folder: &Path) -> Self {
        let file = folder.join(format!("{mark}.json"));
        let leader = life(leader).map(|l| Process { pid: leader, start: l.start });
        let mut seen = Seen { mark: mark.into(), file, leader, processes: Vec::new() };
        seen.look();
        seen
    }

    /// Note every process that is the agent's now.
    pub fn look(&mut self) {
        let all: BTreeMap<u32, Life> =
            pids().into_iter().filter_map(|p| Some((p, life(p)?))).collect();
        let still = |p: &&Process| all.get(&p.pid).is_some_and(|l| l.start == p.start);
        // A harness that ended and is not waited for yet still has its number.
        let leader = self.leader.iter().filter(still).map(|p| p.pid);
        let known: Vec<u32> = self.processes.iter().filter(still).map(|p| p.pid).collect();
        let mut sessions: BTreeSet<u32> = leader.clone().collect();
        sessions.extend(known.iter().copied().filter_map(session));
        // A command that shares weftd's own session is told by its mark alone.
        if let Some(own) = session(std::process::id()) {
            sessions.remove(&own);
        }
        let mut agents: BTreeSet<u32> = leader.chain(known).collect();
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
        let of = |pid: u32| all.get(&pid).filter(|l| !l.zombie).map(|l| (pid, l.start.clone()));
        let now: Vec<Process> =
            agents.into_iter().filter_map(of).map(|(pid, start)| Process { pid, start }).collect();
        if now != self.processes {
            self.processes = now;
            self.keep();
        }
    }

    fn keep(&self) {
        if let Ok(text) = serde_json::to_string(&self.processes) {
            let _ = crate::state::write_atomic(&self.file, &text);
        }
    }

    /// End every process that is still there, and forget them.
    pub fn end(&mut self) {
        self.look();
        let wanted = format!("{MARK}={}", self.mark);
        let marked = |p: &u32| *p != std::process::id() && environment(*p, &wanted);
        let mut left: BTreeSet<u32> = self.processes.iter().map(|p| p.pid).collect();
        left.extend(pids().into_iter().filter(marked));
        crate::pane::end_now(&left.into_iter().collect::<Vec<_>>());
        let _ = std::fs::remove_file(&self.file);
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
        Seen { mark: mark.into(), file: file.clone(), leader: None, processes }.end();
    }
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
