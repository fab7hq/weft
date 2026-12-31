//! When a coach may work, and what it may change.

use super::*;

/// The team's coach, as it stands.
#[derive(Default)]
pub struct Coach {
    /// Its pane, once a round started it; the person may type in it too.
    pub pane: Option<u32>,
    /// A round runs: until its turn ends and what it changed is out of the
    /// team's folder.
    pub round: bool,
    /// The commit the round's changes are made on: the team as the person last
    /// had it, whatever the coach commits meanwhile. Empty: the latest one.
    pub base: String,
    /// Its turn ended, and what it changed could not be taken out yet: when
    /// that was last tried.
    pub over: Option<std::time::Instant>,
    /// A round waits to start; `true` when the person asked for
    /// it, else it also waits while the team changed lately.
    pub due: Option<bool>,
    /// When the latest round started, and what it reads from: the round
    /// before's start, or all of it the first time.
    pub at: i64,
    pub reads_from: i64,
    /// Every change made, oldest first: `{commit, line, at, undone}`.
    pub changes: Vec<serde_json::Value>,
    /// Weft's own defects it named: `{text, at}`.
    pub issues: Vec<serde_json::Value>,
    /// Changes in a row that were refused: the second goes on the bell.
    pub bad: u32,
    /// When what went wrong was last counted for `auto_coach`.
    pub counted: Option<std::time::Instant>,
}

impl Coach {
    /// Whether the round due may start: none runs, and one of its own (not
    /// the person's) keeps to the pace its changes may come at.
    pub fn may_round(&self, persons: bool, now: i64) -> bool {
        !self.round && (persons || coach_may_change(&self.changes, now))
    }

    /// A round starts, and reads what went wrong since the one before.
    pub fn begins(&mut self, now: i64) {
        (self.due, self.round) = (None, true);
        (self.reads_from, self.at) = (self.at, now);
    }
}

pub const HOUR_MS: i64 = 3600 * 1000;

/// Whether the team's coach may make a change of its own now: none in the
/// last hour, and fewer than six in the last day.
pub fn coach_may_change(changes: &[serde_json::Value], now: i64) -> bool {
    let since =
        |ms: i64| changes.iter().filter(|c| now - c["at"].as_i64().unwrap_or(0) < ms).count();
    since(HOUR_MS) == 0 && since(24 * HOUR_MS) < 6
}

/// The person undid the `i`th change. Whether the last two are both undone.
pub fn undone(changes: &mut [Value], i: usize, now: i64) -> bool {
    changes[i]["undone"] = true.into();
    changes[i]["undone_at"] = now.into();
    changes.len() >= 2 && changes.iter().rev().take(2).all(|c| c["undone"] == true)
}
