//! Weft's own session receipts for one project,
//! `~/.fab7/weft/sessions/<project key>/<harness>/<id>.jsonl` ([`crate::receipts`]),
//! kept in memory.
//!
//! weftd writes every receipt itself, so they are read from disk once, when
//! a project opens, and then again only one file at a time, as weftd writes
//! it. What a receipt means lives in [`weft_core::turns`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use weft_core::sessions::{Heard, Process};
pub use weft_core::turns::*;

/// Every session's receipts in one project, as their files last read.
#[derive(Default)]
pub struct Turns {
    dir: PathBuf,
    /// By harness and session id: its latest event, and the process its
    /// receipts name last.
    seen: HashMap<(String, String), (Option<Session>, Option<Process>)>,
    /// How many times what they say has changed: what was built from them
    /// is built again only when this moved.
    moves: u64,
}

impl Turns {
    /// Read every receipt of one project (`dir`), once.
    pub fn load(dir: &Path) -> Self {
        let mut turns = Turns { dir: dir.to_path_buf(), ..Default::default() };
        for harness in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let h = harness.file_name().to_string_lossy().into_owned();
            for session in std::fs::read_dir(harness.path()).into_iter().flatten().flatten() {
                let path = session.path();
                if path.extension().is_none_or(|e| e != "jsonl") {
                    continue;
                }
                let id = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                turns.reread(&h, &id);
            }
        }
        turns
    }

    /// The folder these receipts are in.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Read one session's receipts again, after weftd wrote them. True when
    /// what they say changed.
    pub fn reread(&mut self, harness: &str, id: &str) -> bool {
        let key = (harness.to_string(), id.to_string());
        let path = self.dir.join(harness).join(format!("{id}.jsonl"));
        let now = match std::fs::read_to_string(&path) {
            Ok(text) => Some((read(harness, id, &text), weft_core::sessions::process(&text))),
            Err(_) => None,
        };
        let changed = match now {
            Some(now) => self.seen.insert(key, now.clone()).is_none_or(|was| was != now),
            None => self.seen.remove(&key).is_some(),
        };
        if changed {
            self.moves += 1;
        }
        changed
    }

    /// Forget the sessions whose receipts were removed from disk. True when
    /// one of them was this project's.
    pub fn forget(&mut self, removed: &[PathBuf]) -> bool {
        let mut changed = false;
        for path in removed {
            let (Ok(rest), Some(id)) = (path.strip_prefix(&self.dir), path.file_stem()) else {
                continue;
            };
            let Some(harness) = rest.parent().and_then(Path::to_str) else { continue };
            let key = (harness.to_string(), id.to_string_lossy().into_owned());
            changed |= self.seen.remove(&key).is_some();
        }
        if changed {
            self.moves += 1;
        }
        changed
    }

    /// How many times what the receipts say has changed.
    pub fn moves(&self) -> u64 {
        self.moves
    }

    /// One session's latest event.
    pub fn session(&self, harness: &str, id: &str) -> Option<&Session> {
        self.seen.get(&(harness.to_string(), id.to_string()))?.0.as_ref()
    }

    /// Every session's latest event, in a fixed order, so the same receipts
    /// always make the same answer.
    pub fn sessions(&self) -> Vec<Session> {
        let mut all: Vec<Session> = self.seen.values().filter_map(|(s, _)| s.clone()).collect();
        all.sort_by(|a, b| (&a.harness, &a.id).cmp(&(&b.harness, &b.id)));
        all
    }

    /// Every session's receipts, with the harness process they name last.
    pub fn heard(&self) -> Vec<Heard> {
        self.seen
            .values()
            .filter_map(|(s, p)| {
                Some(Heard { session: s.clone()?, process: p.clone(), streamed: false })
            })
            .collect()
    }
}

/// The Mac's distance from UTC now, in milliseconds: how its clock and its
/// calendar read a time (the earlier sessions' date groups).
pub fn zone() -> i64 {
    let now = now_millis() / 1000;
    // SAFETY: a plain C record, for which all zeroes is a value.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let t = now as libc::time_t;
    // SAFETY: both live through the call, and it writes only the `tm`.
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return 0;
    }
    tm.tm_gmtoff as i64 * 1000
}

/// Now, as receipts count time.
pub fn now_millis() -> i64 {
    #[cfg(test)]
    if let Some(at) = PLAYED.get() {
        return at;
    }
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
thread_local! {
    /// The time in a recording that a test plays.
    pub(crate) static PLAYED: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipts_are_read_when_a_project_opens_and_then_one_file_at_a_time_as_weftd_writes() {
        let base = tempfile::tempdir().unwrap();
        let (base, root) = (base.path(), Path::new("/work/thing"));
        let dir = crate::receipts::project_dir(base, root);
        let signal = |session: &str, state: &str, at: i64| {
            let sent = weft_core::signal::Sent {
                harness: "claude-code".into(),
                session: session.into(),
                state: Some(state.into()),
                ..Default::default()
            };
            crate::receipts::record(base, root, &sent, at).unwrap();
        };
        signal("s1", "ready", 1_000);
        signal("s2", "ended", 1_000);
        let mut turns = Turns::load(&dir);
        assert_eq!(turns.sessions().len(), 2, "every receipt, once");
        assert_eq!(turns.session("claude-code", "s1").map(|s| s.latest), Some(Turn::Ready));
        let moves = turns.moves();
        // Nothing reads the folder again: a file written behind weftd's back
        // is not seen until weftd reads it.
        signal("s1", "working", 2_000);
        assert_eq!(turns.session("claude-code", "s1").map(|s| s.latest), Some(Turn::Ready));
        assert!(turns.reread("claude-code", "s1"), "the receipt weftd wrote");
        assert_eq!(turns.session("claude-code", "s1").map(|s| s.latest), Some(Turn::Working));
        assert!(!turns.reread("claude-code", "s1"), "nothing new");
        assert_eq!(turns.moves(), moves + 1);
        // A daemon started again reads the same state from the same receipts.
        assert_eq!(Turns::load(&dir).sessions(), turns.sessions());
        // Receipts removed from disk are forgotten.
        let gone = dir.join("claude-code/s2.jsonl");
        assert!(turns.forget(std::slice::from_ref(&gone)));
        assert!(turns.session("claude-code", "s2").is_none());
        assert!(!turns.forget(&[gone]), "forgotten once");
        std::fs::remove_dir_all(&dir).ok();
        assert!(turns.reread("claude-code", "s1"), "its file went");
        assert!(turns.sessions().is_empty());
    }
}
