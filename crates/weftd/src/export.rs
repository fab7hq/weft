//! A Seal's record written to the project's Git, when asked for with it: a note
//! on the sealed commit, under `refs/notes/ringframe`. A note never changes
//! the commit it is on.

use std::path::Path;

use serde_json::Value;
use weft_core::export;

/// Write the note on the commit this receipt sealed. Answers with that
/// `commit`, none when the work was not committed when it was sealed, and why
/// the note `failed`, when it did.
pub fn seal(root: &Path, receipt: &Value, judged_by: Option<&str>) -> Value {
    let commit = export::sealed_commit(receipt);
    let text = export::git_note(receipt, judged_by);
    let failed = commit.and_then(|c| note(root, export::NOTE_REF, &text, c).err());
    serde_json::json!({"commit": commit, "failed": failed})
}

/// One note on `commit` under `refs/notes/<reference>`, replacing any.
fn note(root: &Path, reference: &str, text: &str, commit: &str) -> Result<(), String> {
    git(root, &["notes", "--ref", reference, "add", "-f", "-m", text, commit]).map(|_| ())
}

pub(crate) fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|e| format!("git did not run: {e}"))?;
    if !out.status.success() {
        return Err(format!("git {}: {}", args[0], String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn repo() -> (tempfile::TempDir, impl Fn(&[&str]) -> String) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let run = move |args: &[&str]| -> String {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        (tmp, run)
    }

    fn receipt(commit: &str) -> Value {
        json!({
            "seal_id": "sel_1", "asks": [{"ask_id": "ask_1", "title": "health endpoint"}],
            "eval": {"eval_id": "evl_1", "report": {"faults": 0, "cannot_settle": 0, "declared": 0,
                     "against_decisions": 0}},
            "subject": {"kind": "git_commit", "ref": commit},
            "disposition": "accepted",
            "authority": {"kind": "human", "id": "local-user"},
            "time": "2026-10-25T11:32:04Z",
        })
    }

    #[test]
    fn a_seals_note_holds_the_receipt_and_leaves_the_commit_as_it_was() {
        let (tmp, git) = repo();
        git(&["init", "-q"]);
        std::fs::write(tmp.path().join("a.rs"), "one\n").unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "base"]);
        std::fs::write(tmp.path().join("a.rs"), "one\ntwo\nthree\n").unwrap();
        git(&["commit", "-q", "-am", "work"]);
        let head = git(&["rev-parse", "HEAD"]);

        let written = json!({"commit": head, "failed": null});
        assert_eq!(seal(tmp.path(), &receipt(&head), Some("codex")), written);
        assert_eq!(git(&["rev-parse", "HEAD"]), head, "the commit is unchanged");
        assert_eq!(git(&["status", "--porcelain"]), "", "nothing in the work tree");
        let note = git(&["notes", "--ref", "ringframe", "show", &head]);
        for said in [
            "RingFrame Seal sel_1",
            "Ask: health endpoint",
            "Eval: nothing found, read by codex",
            "Decision: accepted",
            "By: local-user",
            "At: 2026-10-25T11:32:04Z",
        ] {
            assert!(note.contains(said), "{said} in {note}");
        }
        // With nothing committed to note, nothing is written.
        let (other, git) = repo();
        git(&["init", "-q"]);
        git(&["commit", "-q", "--allow-empty", "-m", "base"]);
        let head = git(&["rev-parse", "HEAD"]);
        let mut dirty = receipt(&head);
        dirty["subject"] = json!({"kind": "worktree", "ref": "/p"});
        assert_eq!(seal(other.path(), &dirty, None), json!({"commit": null, "failed": null}));
        assert_eq!(git(&["notes", "--ref", "ringframe", "list"]), "");
        // Git's own reason, when it would not write it.
        let gone = receipt("no-such-commit");
        assert!(
            seal(other.path(), &gone, None)["failed"].as_str().is_some_and(|why| !why.is_empty())
        );
    }
}
