//! A Seal's record kept in the project's Git, when the person asked for it
//! with that Seal: a short note on the sealed commit under
//! `refs/notes/ringframe`. A note never changes a commit, and RingFrame's
//! ledger stays ignored by Git.

use serde_json::Value;

/// The notes ref a Seal's note is kept under.
pub const NOTE_REF: &str = "ringframe";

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
}
