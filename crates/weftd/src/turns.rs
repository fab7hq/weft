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
    // SAFETY: `localtime_r` writes only the `tm` it is given.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let t = now as libc::time_t;
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return 0;
    }
    tm.tm_gmtoff as i64 * 1000
}

/// Now, as receipts count time.
pub fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// The `[HOOK:<hook_state>]` label for a hook `Turn`.
pub fn turn_hook_name(turn: Option<Turn>) -> Option<&'static str> {
    match turn {
        Some(Turn::Ready) => Some("ready"),
        Some(Turn::Working) => Some("working"),
        Some(Turn::Waiting) => Some("waiting"),
        Some(Turn::TurnEnded) => Some("turn_ended"),
        Some(Turn::Ended) => Some("ended"),
        None => None,
    }
}

/// How long a pane must be still before Sense may let Weft type into it, or
/// cover a gap its harness names: a harness that shows work moves its screen
/// (a spinner, a timer).
pub const GAP_QUIET: std::time::Duration = std::time::Duration::from_secs(5);

/// A pane's turn. Sense reads the screen as a person's eyes would; the hooks
/// are the harness telling the machine, so where both speak the hook wins.
/// - No hook has spoken: Sense's reading of the screen as it is now is the
///   state. Ready and ended, which let Weft type, wait until the pane has
///   been still for [`GAP_QUIET`].
/// - A hook has: it decides, except for the moves the harness file names as
///   its gaps, once the pane has been still for [`GAP_QUIET`]. There Sense
///   never starts work, and the next hook replaces what it said.
pub fn pane_turn(
    hook: Option<Turn>,
    read: Option<weft_sense::SurfaceState>,
    quiet: std::time::Duration,
    gaps: &[weft_core::signal::Gap],
) -> Option<Turn> {
    use weft_core::signal::Gap;
    use weft_sense::SurfaceState::*;
    let still = quiet >= GAP_QUIET;
    let named = |gap: Gap| still && gaps.contains(&gap);
    match (hook, read) {
        (None, Some(Working | WorkingPostHook)) => Some(Turn::Working),
        (None, Some(WaitingPermission | WaitingQuestion | WaitingTrustOrAuth)) => {
            Some(Turn::Waiting)
        }
        (None, Some(IdleReady)) if still => Some(Turn::Ready),
        (None, Some(ErrorOrLimit)) if still => Some(Turn::TurnEnded),
        (Some(Turn::Working), Some(IdleReady)) if named(Gap::Interrupt) => Some(Turn::TurnEnded),
        (Some(Turn::Working), Some(WaitingPermission | WaitingQuestion))
            if named(Gap::Permission) =>
        {
            Some(Turn::Waiting)
        }
        (Some(Turn::Working), Some(ErrorOrLimit)) if named(Gap::Error) => Some(Turn::TurnEnded),
        (
            Some(Turn::Ready | Turn::TurnEnded),
            Some(WaitingPermission | WaitingQuestion | WaitingTrustOrAuth),
        ) if named(Gap::Dialog) => Some(Turn::Waiting),
        (hook, _) => hook,
    }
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

    /// A harness that said it is ready, then shows a dialog of its own: with
    /// the gap named, Sense's reading of the dialog makes the pane wait for
    /// its person; without it, the hook decides.
    #[test]
    fn a_dialog_after_ready_waits_for_the_person_where_the_harness_names_it() {
        use weft_core::signal::Gap;
        use weft_sense::SurfaceState::*;
        let still = GAP_QUIET;
        for hook in [Turn::Ready, Turn::TurnEnded] {
            for read in [WaitingPermission, WaitingQuestion, WaitingTrustOrAuth] {
                let turn = pane_turn(Some(hook), Some(read), still, &[Gap::Dialog]);
                assert_eq!(turn, Some(Turn::Waiting), "{hook:?} {read:?}");
                assert_eq!(pane_turn(Some(hook), Some(read), still, &[]), Some(hook));
            }
            let idle = pane_turn(Some(hook), Some(IdleReady), still, &[Gap::Dialog]);
            assert_eq!(idle, Some(hook), "no dialog");
        }
        let moving = GAP_QUIET - std::time::Duration::from_millis(1);
        let drawing =
            pane_turn(Some(Turn::Ready), Some(WaitingTrustOrAuth), moving, &[Gap::Dialog]);
        assert_eq!(drawing, Some(Turn::Ready), "a screen still drawing says nothing yet");
    }

    #[test]
    fn a_hook_decides_sense_covers_its_gaps_and_without_a_hook_sense_decides() {
        use std::time::Duration;
        use weft_core::signal::Gap;
        use weft_sense::SurfaceState::*;
        let (still, moving) = (GAP_QUIET, GAP_QUIET - Duration::from_millis(1));
        let every = [Gap::Interrupt, Gap::Permission, Gap::Error];
        // A harness that names no gap: whatever the screen reads as, the hook decides.
        for hook in [Turn::Ready, Turn::Working, Turn::Waiting, Turn::TurnEnded, Turn::Ended] {
            for read in [IdleReady, WorkingPostHook, Working, WaitingPermission, ErrorOrLimit] {
                assert_eq!(
                    pane_turn(Some(hook), Some(read), still, &[]),
                    Some(hook),
                    "{hook:?} {read:?}"
                );
            }
        }
        // Where a hook has spoken, Sense never starts work, nor moves a turn it ended.
        for read in [Working, WorkingPostHook] {
            assert_eq!(
                pane_turn(Some(Turn::TurnEnded), Some(read), still, &every),
                Some(Turn::TurnEnded)
            );
            assert_eq!(pane_turn(Some(Turn::Ready), Some(read), still, &every), Some(Turn::Ready));
        }
        // An interrupt no hook reported: a still, idle screen ends the turn.
        assert_eq!(
            pane_turn(Some(Turn::Working), Some(IdleReady), still, &[Gap::Interrupt]),
            Some(Turn::TurnEnded)
        );
        assert_eq!(
            pane_turn(Some(Turn::Working), Some(IdleReady), moving, &[Gap::Interrupt]),
            Some(Turn::Working)
        );
        assert_eq!(
            pane_turn(Some(Turn::Working), Some(IdleReady), still, &[Gap::Permission]),
            Some(Turn::Working)
        );
        // A permission prompt or a question no hook reported waits for the person.
        for read in [WaitingPermission, WaitingQuestion] {
            assert_eq!(
                pane_turn(Some(Turn::Working), Some(read), still, &[Gap::Permission]),
                Some(Turn::Waiting)
            );
        }
        assert_eq!(
            pane_turn(Some(Turn::Working), Some(ErrorOrLimit), still, &[Gap::Error]),
            Some(Turn::TurnEnded)
        );
        assert_eq!(
            pane_turn(Some(Turn::Working), Some(ErrorOrLimit), still, &[Gap::Interrupt]),
            Some(Turn::Working)
        );
        // Unsure, Sense says nothing.
        assert_eq!(pane_turn(Some(Turn::Working), None, still, &every), Some(Turn::Working));
        // No hook has spoken: Sense's reading is the state, on every harness.
        // Work and a prompt for the person at once; ready or ended, which let
        // Weft type, once the screen has been still.
        for read in [Working, WorkingPostHook] {
            assert_eq!(pane_turn(None, Some(read), moving, &[]), Some(Turn::Working));
        }
        for read in [WaitingQuestion, WaitingPermission, WaitingTrustOrAuth] {
            assert_eq!(pane_turn(None, Some(read), moving, &[]), Some(Turn::Waiting));
        }
        assert_eq!(pane_turn(None, Some(IdleReady), still, &[]), Some(Turn::Ready));
        assert_eq!(pane_turn(None, Some(IdleReady), moving, &[]), None);
        assert_eq!(pane_turn(None, Some(ErrorOrLimit), still, &[]), Some(Turn::TurnEnded));
        assert_eq!(pane_turn(None, Some(ErrorOrLimit), moving, &[]), None);
        // Unsure, nothing.
        assert_eq!(pane_turn(None, None, still, &every), None);
    }
}
