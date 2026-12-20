//! What an agent's harness leaves running when it ends: a command it started
//! often outlives it. Three signs tell such a process, for none is enough
//! alone: the mark in its environment, which macOS hides for its own
//! programs (`bash`, `sleep`); the harness's own process session, which a
//! command may leave; and the sessions its commands were seen to open.

use std::collections::BTreeSet;

/// The variable that marks every process of one agent's session.
pub const MARK: &str = "WEFT_AGENT";

/// The process sessions of one harness: its own, and those seen under it.
#[derive(Debug, Default, Clone)]
pub struct Seen {
    sessions: BTreeSet<u32>,
}

impl Seen {
    /// `leader` is the harness, started as the leader of a session.
    pub fn new(leader: u32) -> Self {
        Seen { sessions: BTreeSet::from([leader]) }
    }

    /// Note the session of every process now under the harness.
    pub fn look(&mut self, leader: u32) {
        let all: Vec<(u32, u32)> =
            pids().into_iter().filter_map(|p| Some((p, parent(p)?))).collect();
        let mut under = vec![leader];
        let mut at = 0;
        while let Some(&of) = under.get(at) {
            under.extend(all.iter().filter(|(p, up)| *up == of && *p != of).map(|(p, _)| *p));
            at += 1;
        }
        self.sessions.extend(under.into_iter().filter_map(session));
        // A command that shares weftd's own session is told by its mark alone.
        if let Some(own) = session(std::process::id()) {
            self.sessions.remove(&own);
        }
    }

    /// Every process still there of the session marked `mark`.
    pub fn left(&self, mark: &str) -> Vec<u32> {
        let wanted = format!("{MARK}={mark}");
        let of = |p: &u32| {
            session(*p).is_some_and(|s| self.sessions.contains(&s)) || environment(*p, &wanted)
        };
        pids().into_iter().filter(|p| *p != std::process::id()).filter(of).collect()
    }
}

/// The process session `pid` is in.
fn session(pid: u32) -> Option<u32> {
    // SAFETY: asks the kernel about a process id; no memory is touched.
    u32::try_from(unsafe { libc::getsid(pid as libc::pid_t) }).ok().filter(|s| *s > 0)
}

fn parent(pid: u32) -> Option<u32> {
    crate::process::info(pid).filter(|i| !i.zombie).map(|i| i.parent)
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
