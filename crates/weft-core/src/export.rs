//! A Seal's record kept in the project's Git, when the person asked for it
//! with that Seal: a short note on the sealed commit under
//! `refs/notes/ringframe`. A note never changes a commit, and RingFrame's
//! ledger stays ignored by Git.

use serde::Deserialize;
use serde_json::Value;

use crate::words::{fill, word};

/// The notes ref a Seal's note is kept under.
pub const NOTE_REF: &str = "ringframe";

/// The commit a Seal's note would go on, as the read before a Seal names it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct NoteOn {
    commit: String,
    repo: String,
}

impl NoteOn {
    /// None while no commit holds what the Eval read.
    pub fn read(git: &Value) -> Option<NoteOn> {
        serde_json::from_value(git.clone()).ok()
    }

    /// A sentence of the note, with its commit and repository.
    pub fn said(&self, key: &str) -> String {
        let short = self.commit.get(..7).unwrap_or(&self.commit);
        fill(key, &[("commit", short), ("repo", &self.repo)])
    }
}

/// What to say of a note a recorded Seal asked for and did not get, and why;
/// None when it was written, or not asked for.
pub fn note_failed(note: &Value) -> Option<(String, String)> {
    let why = note["failed"].as_str()?.trim().trim_end_matches('.');
    let what = NoteOn::read(note)
        .map_or_else(|| word("seal.note_nowhere").to_string(), |on| on.said("seal.note_failed"));
    Some((what, fill("seal.note_why", &[("why", why)])))
}

/// The note: what the work is called, what its Eval found and who read it,
/// decision, reason, approver and time, one line each.
pub fn git_note(receipt: &Value, title: &str, judged_by: Option<&str>) -> String {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let mut lines = vec![format!("RingFrame Seal {}", text(&receipt["seal_id"]))];
    if !title.is_empty() {
        lines.push(format!("Work: {title}"));
    }
    let eval = &receipt["eval"];
    if !eval.is_null() {
        let found = crate::ledger::Report::of(eval).map(|r| r.plain()).unwrap_or_default();
        let mut said = format!("Eval: {found}");
        if let Some(by) = judged_by.filter(|b| !b.is_empty()) {
            said.push_str(&format!(", read by {by}"));
        }
        lines.push(said);
    }
    lines.push(format!("Decision: {}", text(&receipt["disposition"])));
    if let Some(reason) = receipt["reason"].as_str() {
        lines.push(format!("Reason: {}", reason.replace('_', " ")));
    }
    lines.push(format!("By: {}", text(&receipt["authority"]["id"])));
    lines.push(format!("At: {}", text(&receipt["time"])));
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn receipt() -> Value {
        json!({
            "schema": "ringframe.seal/2", "seal_id": "sel_8k2",
            "basis": {"unit": "session:s1", "revision": "x"},
            "eval": {"eval_id": "evl_2", "report": {"faults": 1, "cannot_settle": 0, "declared": 0,
                     "against_decisions": 0}},
            "disposition": "rejected", "reason": "broke_something",
            "authority": {"kind": "human", "id": "local-user", "authority": "interactive"},
            "time": "2026-10-25T11:32:04Z",
        })
    }

    #[test]
    fn the_note_holds_the_receipt_fields_one_line_each() {
        let note = git_note(&receipt(), "health endpoint", Some("codex"));
        assert_eq!(
            note,
            "RingFrame Seal sel_8k2\nWork: health endpoint\nEval: 1 found, read by codex\n\
             Decision: rejected\nReason: broke something\nBy: local-user\nAt: 2026-10-25T11:32:04Z\n"
        );
        let mut bare = receipt();
        bare["eval"] = Value::Null;
        bare.as_object_mut().unwrap().remove("reason");
        let note = git_note(&bare, "", None);
        assert!(
            !note.contains("Eval") && !note.contains("Reason") && !note.contains("Work"),
            "{note}"
        );
    }

    #[test]
    fn a_note_not_written_is_said_with_its_commit_and_gits_reason() {
        let on = json!({"commit": "3f2a91c0d4", "repo": "weft"});
        let on = NoteOn::read(&on).expect("a commit holds it");
        assert_eq!(on.said("seal.note_on"), "to 3f2a91c in weft");
        assert_eq!(NoteOn::read(&json!({"commit": null, "repo": null})), None);

        let written = json!({"commit": "3f2a91c0d4", "repo": "weft", "failed": null});
        assert_eq!((note_failed(&written), note_failed(&Value::Null)), (None, None));
        let mut failed = written;
        failed["failed"] = json!("fatal: File exists.\n");
        let (what, why) = note_failed(&failed).unwrap();
        assert_eq!(what, "The Git note was not added to 3f2a91c in weft.");
        assert_eq!(why, "fatal: File exists. Your Seal is recorded.");
        failed["commit"] = Value::Null;
        assert_eq!(note_failed(&failed).unwrap().0, "The Git note was not added.");
    }
}
