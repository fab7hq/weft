//! Everything the ledger records of a project's Asks, Evals and Seals, old
//! and new side by side, each under the ids and links it was recorded with.
//! An Ask's Eval names the Asks it covered, a unit's its unit and revision:
//! neither is worked out again. Reading it writes nothing.

use serde_json::{Value, json};

use crate::ask::AskError;
use crate::evaluate::{array_of, str_of};
use crate::workspace::Workspace;
use crate::{ask, evaluate, store};

pub const SCHEMA: &str = "ringframe.history/1";

pub(crate) fn read(ws: &Workspace) -> Result<Value, AskError> {
    let events = store::events(ws)?;
    let of = |kind: &'static str| events.iter().filter(move |e| e["type"] == kind);
    let mut evals = Vec::new();
    for opened in of("eval.opened") {
        let ended = |kind| of(kind).find(|e| e["id"] == opened["id"]);
        let (done, voided) = (ended("eval.completed"), ended("eval.voided"));
        evals.push(eval(ws, opened, done, voided, ended("eval.failed"))?);
    }
    Ok(json!({
        "schema": SCHEMA, "asks": ask::list_asks(ws)?, "evals": evals,
        "seals": of("seal.created").map(seal).collect::<Vec<_>>(),
    }))
}

fn eval(
    ws: &Workspace,
    opened: &Value,
    completed: Option<&Value>,
    voided: Option<&Value>,
    failed: Option<&Value>,
) -> Result<Value, AskError> {
    let eval_id = str_of(opened, "id");
    let state = match (voided, completed, failed) {
        (Some(_), _, _) => "voided",
        (_, Some(_), _) => "completed",
        (_, _, Some(_)) => "failed",
        _ => "opened",
    };
    // The report in full, its citations with it, is in the record.
    let record = evaluate::load_record(ws, &eval_id)?.unwrap_or_default();
    Ok(json!({
        "eval_id": eval_id, "schema": record["schema"], "state": state,
        "basis": opened["data"]["basis"], "links": opened["links"], "opened_at": opened["time"],
        "completed_at": completed.map(|e| &e["time"]), "report": record["report"],
        "questions": array_of(&record, "questions"),
        "voided": voided.map(|e| json!({"at": e["time"], "reason": e["data"]["reason"]})),
        "failed": failed.map(|e| json!({"at": e["time"], "why": e["data"]["why"]})),
    }))
}

fn seal(created: &Value) -> Value {
    let data = &created["data"];
    json!({
        "seal_id": created["id"], "basis": data["basis"], "eval_id": data["eval"]["eval_id"],
        "links": created["links"], "at": created["time"], "actor": created["actor"],
        "disposition": data["disposition"], "reason": data["reason"], "note": data["note"],
        "decisions": array_of(data, "decisions"),
    })
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::testing::{
        commit, files_under, head, message, own, review, session, settled, ws_for,
    };

    /// The projects weftd's baseline keeps, as two builds left them.
    fn recorded() -> Vec<PathBuf> {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../weftd/tests/fixtures/baseline/state");
        ["v0.8.5/settled", "v0.8.5/active", "dev/settled", "dev/active"]
            .map(|state| root.join(state).join("state.tar.gz"))
            .to_vec()
    }

    /// Each recorded project, unpacked.
    fn each_recorded(check: impl Fn(&Workspace)) {
        for archive in recorded() {
            let dir = tempfile::tempdir().unwrap();
            crate::testing::run(&[
                "tar",
                "-xzf",
                &archive.to_string_lossy(),
                "-C",
                &dir.path().to_string_lossy(),
            ]);
            crate::testing::with_config_home(|_| check(&ws_for(&dir.path().join("ws"))));
        }
    }

    /// The ledger as JSON, read by nothing of RingFrame's.
    fn raw(ws: &Workspace) -> Vec<Value> {
        let text = std::fs::read_to_string(ws.rf_dir().join("ledger.jsonl")).unwrap();
        text.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    #[test]
    fn what_earlier_releases_recorded_reads_back_under_its_own_ids() {
        each_recorded(|ws| {
            let before = files_under(&ws.rf_dir());
            let history = read(ws).unwrap();
            let raw = raw(ws);
            let of = |kind: &'static str| raw.iter().filter(move |e| e["type"] == kind);
            let chains: Vec<_> = of("ask.compiled").map(|e| (&e["id"], &e["links"])).collect();
            let asks = array_of(&history, "asks").iter();
            assert_eq!(asks.map(|a| (&a["ask_id"], &a["links"])).collect::<Vec<_>>(), chains);

            let opened: Vec<_> =
                of("eval.opened").map(|e| (&e["id"], &e["data"]["basis"])).collect();
            let evals = array_of(&history, "evals");
            assert_eq!(
                evals.iter().map(|e| (&e["eval_id"], &e["basis"])).collect::<Vec<_>>(),
                opened
            );
            let cited =
                |e: &Value| !array_of(&array_of(&e["report"], "faults")[0], "evidence").is_empty();
            assert!(evals.iter().any(cited), "a finding comes with what it cites");
            for e in evals {
                let path = ws.rf_dir().join(format!("evals/{}/record.json", str_of(e, "eval_id")));
                let record: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
                assert_eq!(e["report"], record["report"]);
            }

            let sealed: Vec<_> = of("seal.created")
                .map(|e| (&e["id"], &e["data"]["eval"]["eval_id"], &e["data"]["decisions"]))
                .collect();
            assert!(!sealed.is_empty());
            let seals = array_of(&history, "seals").iter();
            assert_eq!(
                seals.map(|s| (&s["seal_id"], &s["eval_id"], &s["decisions"])).collect::<Vec<_>>(),
                sealed
            );
            assert_eq!(read(&ws_for(&ws.root)).unwrap(), history, "opened again");
            assert_eq!(files_under(&ws.rf_dir()), before, "reading wrote nothing");
        });
    }

    #[test]
    fn a_new_review_leaves_the_old_records_as_they_were() {
        each_recorded(|ws| {
            let (old, kept) = (read(ws).unwrap(), files_under(&ws.rf_dir()));
            let mut unit = session("s1");
            unit.start.commit = Some(head(&ws.root));
            unit.messages = vec![message("Add a history note.")];
            commit(&ws.root, &[("history-note.txt", Some("a note\n"))], "a note");
            unit.files = vec![own("history-note.txt")];
            let id = review(ws, &unit);
            let record = settled(ws, &id, true);
            let sealed = crate::api::ReviewSeal {
                eval_id: &id,
                revision: record["basis"]["revision"].as_str().unwrap(),
                disposition: "accepted",
                reason: None,
                note: None,
                answers: None,
                actor_detail: Vec::new(),
            };
            crate::api::review_seal(ws, sealed).unwrap();

            let now = read(ws).unwrap();
            assert_eq!(now["asks"], old["asks"], "no Ask opened, closed or changed");
            for list in ["evals", "seals"] {
                let (now, old) = (array_of(&now, list), array_of(&old, list));
                assert_eq!(now[..old.len()], *old);
                assert_eq!(now.len(), old.len() + 1);
                assert_eq!(now[old.len()]["basis"]["unit"], "session:s1");
            }
            let ledger = ws.rf_dir().join("ledger.jsonl");
            let after = files_under(&ws.rf_dir());
            for (path, bytes) in &kept {
                if *path == ledger {
                    assert!(after[path].starts_with(bytes), "the ledger is only added to");
                } else if path.starts_with(ws.rf_dir().join("evals"))
                    || path.starts_with(ws.rf_dir().join("seals"))
                    || path.starts_with(ws.rf_dir().join("asks"))
                {
                    assert_eq!(after.get(path), Some(bytes), "{}", path.display());
                }
            }
        });
    }

    /// An Eval an earlier release opened on Asks is read, never worked on: not
    /// judged further, voided, cancelled or sealed, finished or not.
    #[test]
    fn an_old_evals_records_are_never_written_to() {
        use crate::api;
        each_recorded(|ws| {
            let done = raw(ws).into_iter().rfind(|e| e["type"] == "eval.completed").unwrap();
            let id = str_of(&done, "id");
            let answer = ws.root.join("answer.json");
            std::fs::write(&answer, "{}").unwrap();
            let code = |e: api::Error| e.code().to_string();
            let refused = || {
                let before = files_under(&ws.rf_dir());
                let submitted = api::eval_submit(ws, &format!("{id}~rd1"), &answer);
                assert_eq!(code(submitted.unwrap_err()), "eval.of_asks");
                assert_eq!(code(api::eval_void(ws, &id, "why").unwrap_err()), "eval.of_asks");
                let cancelled = api::review_cancel(ws, &id, "", "why");
                assert_eq!(code(cancelled.unwrap_err()), "eval.missing");
                let sealed = crate::testing::seal_with(ws, &id, "accepted", None);
                assert_eq!(code(sealed.unwrap_err()), "eval.missing");
                assert_eq!(files_under(&ws.rf_dir()), before);
            };
            refused();
            assert!(matches!(api::eval_task(ws, &id, None), Ok(api::EvalStep::Settled { .. })));
            // One the earlier release left half read.
            let ledger = ws.rf_dir().join("ledger.jsonl");
            let text = std::fs::read_to_string(&ledger).unwrap();
            let left: Vec<&str> = text
                .lines()
                .filter(|l| {
                    let e: Value = serde_json::from_str(l).unwrap();
                    !(e["type"] == "eval.completed" && e["id"] == id.as_str())
                })
                .collect();
            std::fs::write(&ledger, left.join("\n") + "\n").unwrap();
            std::fs::remove_file(ws.rf_dir().join(format!("evals/{id}/record.json"))).unwrap();
            refused();
            assert_eq!(code(api::eval_task(ws, &id, None).unwrap_err()), "eval.of_asks");
        });
    }
}
