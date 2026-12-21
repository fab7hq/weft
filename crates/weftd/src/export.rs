//! A Seal's record written to Git, when asked for with it: a note on the
//! commit its work is in, under `refs/notes/ringframe`. A note never changes
//! the commit it is on.

use std::path::Path;

use ringframe::api::Committed;
use serde_json::Value;
use weft_core::export;

/// Write the note of the Seal of `title` where its work was committed.
/// Answers with that `commit` and its `repo`, and why the note `failed`, when
/// it did.
pub fn seal(
    work: Option<&Committed>,
    receipt: &Value,
    title: &str,
    judged_by: Option<&str>,
) -> Value {
    let mut said = place(work);
    let failed = match work {
        None => Some("no commit holds the files as this Eval read them".into()),
        Some(at) => {
            let text = export::git_note(receipt, title, judged_by);
            note(&at.root, export::NOTE_REF, &text, &at.commit).err()
        }
    };
    said["failed"] = serde_json::json!(failed);
    said
}

/// A commit as a client is told it: its id, and its repository by name.
pub fn place(at: Option<&Committed>) -> Value {
    let repo = at.and_then(|a| a.root.file_name()).map(|n| n.to_string_lossy());
    serde_json::json!({"commit": at.map(|a| &a.commit), "repo": repo})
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

    fn receipt() -> Value {
        json!({
            "seal_id": "sel_1", "basis": {"unit": "session:s1"},
            "eval": {"eval_id": "evl_1", "report": {"faults": 0, "cannot_settle": 0, "declared": 0,
                     "against_decisions": 0}},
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
        git(&["commit", "-q", "-m", "work"]);
        let head = git(&["rev-parse", "HEAD"]);
        let name = tmp.path().file_name().unwrap().to_string_lossy().into_owned();
        let at = |commit: &str| Committed { root: tmp.path().into(), commit: commit.into() };
        let seal = |at: Option<&Committed>| seal(at, &receipt(), "health endpoint", Some("codex"));

        let written = json!({"commit": head, "repo": name, "failed": null});
        assert_eq!(seal(Some(&at(&head))), written);
        assert_eq!(git(&["rev-parse", "HEAD"]), head, "the commit is unchanged");
        assert_eq!(git(&["status", "--porcelain"]), "", "nothing in the work tree");
        let note = git(&["notes", "--ref", "ringframe", "show", &head]);
        for said in [
            "RingFrame Seal sel_1",
            "Work: health endpoint",
            "Eval: nothing found, read by codex",
            "Decision: accepted",
            "By: local-user",
            "At: 2026-10-25T11:32:04Z",
        ] {
            assert!(note.contains(said), "{said} in {note}");
        }
        // In no commit, or refused by Git: said, with why.
        let failed = |v: Value| v["failed"].as_str().is_some_and(|why| !why.is_empty());
        assert!(failed(seal(None)));
        assert!(failed(seal(Some(&at("no-such-commit")))));
    }
}
