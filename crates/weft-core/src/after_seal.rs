//! Undo, which a rejected Seal offers: the commits the work can go back to,
//! and what its agent is asked. A Seal itself records a decision and does
//! nothing more, and Weft runs no Git itself.

use crate::words::fill;

/// A commit Undo can put the code back to.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Commit {
    pub id: String,
    pub short: String,
    pub subject: String,
    /// When it was made: the time today, else the date and time.
    pub when: String,
    /// The commit the work started on.
    pub start: bool,
}

/// Whether `id` is a commit id, as Git writes one: 7 to 64 hex digits. Only
/// such an id reaches a Git command line, never one that reads as an option.
pub fn is_commit_id(id: &str) -> bool {
    (7..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The `git log` format `commits` reads.
pub const LOG_FORMAT: &str = "%H%x1f%h%x1f%ct%x1f%s";

/// The commits Undo offers, as `git log` printed them in `LOG_FORMAT`:
/// newest first, down to `base`, where the work started. `now` is in
/// milliseconds; `zone` is the Mac's offset from UTC.
pub fn commits(log: &str, base: &str, now: i64, zone: i64) -> Vec<Commit> {
    let today = &crate::offers::stamp(now, zone)[..10];
    log.lines()
        .filter_map(|line| {
            let [id, short, at, subject] = line.splitn(4, '\u{1f}').collect::<Vec<_>>()[..] else {
                return None;
            };
            let stamp = crate::offers::stamp(at.parse::<i64>().ok()? * 1000, zone);
            let when = if stamp.starts_with(today) { stamp[11..].to_string() } else { stamp };
            Some(Commit {
                id: id.into(),
                short: short.into(),
                subject: subject.into(),
                when,
                start: id == base,
            })
        })
        .collect()
}

/// What Undo asks its agent: the code back as it was at the commit picked.
pub fn undo_request(title: &str, commit: &str) -> String {
    fill("dialog.undo.request", &[("title", title), ("commit", commit)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_names_the_commit_keeps_history_and_asks_before_discarding_other_changes() {
        let undo = undo_request("health endpoint", "7ab3d10");
        assert!(undo.contains("\"health endpoint\"") && undo.contains("commit 7ab3d10."), "{undo}");
        assert!(undo.contains("Don't rewrite Git history"), "{undo}");
        assert!(undo.contains("ask me before you discard any change"), "{undo}");
    }

    #[test]
    fn only_a_commit_id_reaches_git() {
        assert!(is_commit_id("4f2a9c1") && is_commit_id(&"a".repeat(40)));
        for not in ["", "4f2a9c", "--output=/tmp/x", "HEAD", "4f2a9c1 ", &"a".repeat(65)] {
            assert!(!is_commit_id(not), "{not:?}");
        }
    }

    #[test]
    fn undo_lists_the_commits_newest_first_down_to_where_the_work_started() {
        let log = "e81b7c2aa\u{1f}e81b7c2\u{1f}1792929480\u{1f}Return 503 while the database is down\n\
                   7ab3d10bb\u{1f}7ab3d10\u{1f}1792928520\u{1f}Add a health endpoint\n\
                   4f2a9c1cc\u{1f}4f2a9c1\u{1f}1792845000\u{1f}Tidy the router\n\
                   not a commit line\n";
        let now = 1_792_929_600_000;
        let c = commits(log, "4f2a9c1cc", now, 0);
        let ids: Vec<&str> = c.iter().map(|c| c.short.as_str()).collect();
        assert_eq!(ids, ["e81b7c2", "7ab3d10", "4f2a9c1"]);
        assert_eq!((c[0].when.as_str(), c[0].start), ("11:58", false));
        assert!(c[2].start, "the base commit is where it started");
        assert_eq!(c[2].when, "2026-10-24 12:30", "another day shows its date");
        assert_eq!(c[2].subject, "Tidy the router");
    }
}
