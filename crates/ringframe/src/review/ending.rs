//! How a review ends: submitted to its end, cancelled or sealed, each at one
//! revision and with no effect when repeated.

use super::*;
use crate::testing::{
    answer_task, asked, change_of, commit, eval_bench, message, own, review, seal_with, settled,
    task_parts, try_review, works,
};

/// A session that added a file, or that nobody asked to.
fn worked(ws: &Workspace, id: &str, words: &str, path: &str) -> Unit {
    let mut unit = asked(ws, id, words);
    works(ws, &mut unit, &[(path, "a first line\n")]);
    unit
}

fn revision_of(ws: &Workspace, eval_id: &str) -> String {
    str_of(&evaluate::load_brief(ws, eval_id).unwrap()["unit"], "revision")
}

fn ledger_of(ws: &Workspace) -> Vec<u8> {
    std::fs::read(ws.rf_dir().join("ledger.jsonl")).unwrap()
}

fn code<T: std::fmt::Debug>(result: Result<T, crate::api::Error>) -> String {
    result.unwrap_err().code().to_string()
}

fn seal_at(
    ws: &Workspace,
    eval_id: &str,
    revision: &str,
    disposition: &str,
    answers: Option<Value>,
) -> Result<Value, crate::api::Error> {
    let req = crate::api::ReviewSeal {
        eval_id,
        revision,
        disposition,
        reason: None,
        note: None,
        answers,
        actor_detail: Vec::new(),
    };
    Ok(crate::api::review_seal(ws, req)?.receipt)
}

#[test]
fn two_reviews_of_one_file_cannot_close_one_another() {
    eval_bench(|ws| {
        let first = worked(ws, "s1", "Add log.txt, please.", "log.txt");
        let mut second = worked(ws, "s2", "Add a second line.", "other.txt");
        commit(&ws.root, &[("log.txt", Some("a first line\na second line\n"))], "both");
        second.files.push(own("log.txt"));
        let (a, b) = (review(ws, &first), review(ws, &second));
        let (at_a, at_b) = (revision_of(ws, &a), revision_of(ws, &b));
        let task = str_of(&tasks::take(ws, &a, None).unwrap()["task"], "task_id");
        answer_task(ws, &task);
        let answer = str_of(&task_parts(ws, &task).0, "output");
        let submit = |eval: &str, at: &str| {
            crate::api::review_submit(ws, eval, at, &task, Path::new(&answer))
        };
        assert_eq!(code(submit(&b, &at_b)), "eval.task_unknown", "another review's task");
        assert_eq!(code(submit(&a, &at_b)), "eval.other_revision");
        assert_eq!(submit(&a, &at_a).unwrap().outcome, crate::api::Outcome::Accepted);
        let recorded = ledger_of(ws);
        assert_eq!(submit(&a, &at_a).unwrap().outcome, crate::api::Outcome::Accepted);
        assert_eq!(ledger_of(ws), recorded, "sent again, it changes nothing");
        std::fs::write(&answer, r#"{"requirements": []}"#).unwrap();
        assert_eq!(code(submit(&a, &at_a)), "eval.task_done");

        // The file changes after both were opened, then one is cancelled.
        std::fs::write(ws.root.join("log.txt"), "rewritten\n").unwrap();
        let cancel = |eval: &str, at: &str| crate::api::review_cancel(ws, eval, at, "not now");
        assert_eq!(code(cancel(&b, &at_a)), "eval.other_revision");
        let late = str_of(&tasks::take(ws, &b, None).unwrap()["task"], "task_id");
        cancel(&b, &at_b).unwrap();
        let late = crate::api::review_submit(ws, &b, &at_b, &late, Path::new(&answer));
        assert_eq!(code(late), "eval.voided", "an answer after the cancellation");
        let recorded = ledger_of(ws);
        cancel(&b, &at_b).unwrap();
        assert_eq!(ledger_of(ws), recorded, "cancelled again, it changes nothing");
        let refused = tasks::take(ws, &b, None).unwrap_err().to_string();
        assert!(refused.contains("eval.voided"), "{refused}");
        assert!(!change_of(ws, &a)["log.txt"].contains("rewritten"));
        settled(ws, &a, true);
        assert_eq!(code(cancel(&a, &at_a)), "eval.completed");
        assert_eq!(evaluate::load_record(ws, &b).unwrap(), None);
    });
}

/// Every task still open answered with nothing that checks, or by nobody.
/// The requirements are listed first, so only the readings are lost.
fn nothing_read(ws: &Workspace, eval_id: &str, answers: bool) -> Value {
    for _ in 0..40 {
        let got = tasks::take(ws, eval_id, None).unwrap();
        if got["state"] != "running" {
            return got;
        }
        let task = str_of(&got["task"], "task_id");
        if got["task"]["kind"] == "requirements" {
            answer_task(ws, &task);
            assert_eq!(tasks::submit(ws, &task).unwrap().0, 0);
        } else if answers {
            let answer = str_of(&task_parts(ws, &task).0, "output");
            std::fs::write(answer, r#"{"windows": [], "requirements": []}"#).unwrap();
            assert_ne!(tasks::submit(ws, &task).unwrap().0, 0);
            tasks::hand_back(ws, &task).unwrap();
        } else {
            tasks::hand_back(ws, &task).unwrap();
        }
    }
    panic!("the Eval did not end");
}

/// With no reading there is no result: it is said as failed, with why and how
/// much there was to read, and the next review starts where this one did.
#[test]
fn a_review_nothing_was_read_in_fails_and_moves_nothing() {
    eval_bench(|ws| {
        let long = "one more line of the log\n".repeat(10_000);
        for (answers, why) in [(true, "refused"), (false, "no_answer")] {
            let session = format!("s_{why}");
            let path = format!("{why}.txt");
            let mut unit = asked(ws, &session, "Write the log.");
            works(ws, &mut unit, &[(&path, &long)]);
            let id = review(ws, &unit);
            let ended = nothing_read(ws, &id, answers);
            assert_eq!((&ended["state"], &ended["why"]), (&json!("failed"), &json!(why)));
            assert_eq!(evaluate::load_record(ws, &id).unwrap(), None, "nothing is found");
            let events = store::events(ws).unwrap();
            let of =
                |kind: &str| events.iter().filter(|e| e["type"] == kind && e["id"] == *id).count();
            assert_eq!((of("eval.failed"), of("eval.completed")), (1, 0));
            let failed = events.iter().find(|e| e["type"] == "eval.failed" && e["id"] == *id);
            assert!(failed.unwrap()["data"]["size"]["lines"].as_u64().unwrap() > 10_000);

            let recorded = ledger_of(ws);
            assert_eq!(tasks::take(ws, &id, None).unwrap()["state"], "failed", "asked again");
            crate::api::review_cancel(ws, &id, &revision_of(ws, &id), "not now").unwrap();
            assert_eq!(ledger_of(ws), recorded, "it stays as it ended");
            let listed = evaluate::list_records(ws).unwrap();
            let row = listed.iter().find(|e| e["eval_id"] == *id).unwrap();
            assert_eq!(row["state"], "failed");

            let next = review(ws, &unit);
            assert_ne!(next, id);
            assert_eq!(change_of(ws, &next), change_of(ws, &id), "the same work is read again");
            settled(ws, &next, true);
        }
        assert_eq!(store::verify(ws).unwrap(), Vec::<Value>::new());
    });
}

#[test]
fn cancelling_a_review_leaves_an_open_ask_open() {
    eval_bench(|ws| {
        crate::testing::recorded_ask(ws, "ask_old", "Fix login.\n", &[]);
        let unit = worked(ws, "s1", "Add log.txt, please.", "log.txt");
        let id = review(ws, &unit);
        crate::api::review_cancel(ws, &id, &revision_of(ws, &id), "not now").unwrap();
        let open = crate::ask::open_asks(ws).unwrap();
        assert!(open.iter().any(|a| a["ask_id"] == "ask_old"));
    });
}

#[test]
fn evidence_that_changed_on_disk_stops_the_review() {
    eval_bench(|ws| {
        let id = review(ws, &worked(ws, "s1", "Add log.txt, please.", "log.txt"));
        let task = str_of(&tasks::take(ws, &id, None).unwrap()["task"], "task_id");
        answer_task(ws, &task);
        let kept = ws.rf_dir().join(format!("evals/{id}/files/0/b/log.txt"));
        std::fs::remove_file(&kept).unwrap();
        std::fs::write(&kept, "another line\n").unwrap();
        let refused = tasks::submit(ws, &task).unwrap_err().to_string();
        assert!(refused.contains("eval.evidence_changed"), "{refused}");
    });
}

#[test]
fn a_seal_covers_the_latest_completed_review_at_its_revision_only() {
    eval_bench(|ws| {
        let mut unit = worked(ws, "s1", "Add log.txt, please.", "log.txt");
        let first = review(ws, &unit);
        assert_eq!(code(seal_with(ws, &first, "accepted", None)), "seal.eval_not_completed");
        settled(ws, &first, true);
        unit.messages.push(message("Add a second line."));
        commit(&ws.root, &[("log.txt", Some("a first line\na second line\n"))], "more");
        let second = review(ws, &unit);
        settled(ws, &second, true);
        assert_eq!(code(seal_with(ws, &first, "accepted", None)), "seal.eval_not_latest");
        let other = revision_of(ws, &first);
        assert_eq!(code(seal_at(ws, &second, &other, "accepted", None)), "eval.other_revision");

        let receipt = seal_with(ws, &second, "accepted", None).unwrap();
        assert_eq!(
            receipt["basis"],
            json!({"unit": "session:s1",
                                            "revision": revision_of(ws, &second)})
        );
        assert_eq!(receipt["eval"]["eval_id"], second.as_str());
        let recorded = ledger_of(ws);
        assert_eq!(seal_with(ws, &second, "accepted", None).unwrap(), receipt, "the same receipt");
        assert_eq!(code(seal_with(ws, &second, "deferred", None)), "seal.already_sealed");
        assert_eq!(ledger_of(ws), recorded);
        assert_eq!(store::verify(ws).unwrap(), Vec::<Value>::new());

        // Work after it is not sealed.
        let check = |ws: &Workspace| {
            crate::api::seal_check(ws, receipt["seal_id"].as_str().unwrap()).unwrap()
        };
        assert!(check(ws).fresh && check(ws).subject_matches);
        commit(&ws.root, &[("log.txt", Some("a third\n"))], "later");
        assert!(check(ws).fresh && !check(ws).subject_matches);
        let status = status(ws, &unit).unwrap();
        assert_eq!(status["completed"]["current"], false, "{status}");
        assert_eq!(status["completed"]["seal"]["disposition"], "accepted");
    });
}

/// Turned down, left for later or dropped, with why: the choice is kept as it
/// was made, on the result it was made on, and the next result has its own.
#[test]
fn each_result_keeps_the_decision_made_on_it() {
    eval_bench(|ws| {
        crate::testing::recorded_ask(ws, "ask_old", "Fix login.\n", &[]);
        let mut unit = worked(ws, "s1", "Add log.txt, please.", "log.txt");
        let choices = [
            ("rejected", Some("wrong_approach")),
            ("deferred", Some("finish_later")),
            ("abandoned", Some("not_needed")),
            ("accepted", None),
        ];
        let mut kept: Vec<(std::path::PathBuf, Vec<u8>)> = Vec::new();
        for (n, (disposition, reason)) in choices.into_iter().enumerate() {
            commit(&ws.root, &[("log.txt", Some(&format!("version {n}\n")))], "more");
            let id = review(ws, &unit);
            settled(ws, &id, true);
            let revision = revision_of(ws, &id);
            let before = store::events(ws).unwrap().len();
            let choice = crate::api::ReviewSeal {
                eval_id: &id,
                revision: &revision,
                disposition,
                reason,
                note: Some("as I said"),
                answers: None,
                actor_detail: Vec::new(),
            };
            let sealed = crate::api::review_seal(ws, choice).unwrap().receipt;
            assert_eq!(sealed["disposition"], disposition);
            assert_eq!(sealed["reason"].as_str(), reason);
            let events = store::events(ws).unwrap();
            assert_eq!(events.len(), before + 1, "one decision, and nothing else follows it");
            assert_eq!(events[before]["type"], "seal.created");
            assert_eq!(events[before]["data"]["disposition"], disposition);
            assert_eq!(status(ws, &unit).unwrap()["completed"]["seal"]["disposition"], disposition);

            let at = ws.rf_dir().join(format!("seals/{}.json", str_of(&sealed, "seal_id")));
            kept.push((at.clone(), std::fs::read(at).unwrap()));
            for (at, bytes) in &kept {
                assert_eq!(&std::fs::read(at).unwrap(), bytes, "an earlier decision stands");
            }
            unit.messages.push(message("Once more, please."));
        }
        let open = crate::ask::open_asks(ws).unwrap();
        assert!(open.iter().any(|a| a["ask_id"] == "ask_old"), "no decision here is of it");
        assert_eq!(store::verify(ws).unwrap(), Vec::<Value>::new());
    });
}

#[test]
fn only_a_person_seals_a_review() {
    eval_bench(|ws| {
        let id = review(ws, &worked(ws, "s1", "Add log.txt, please.", "log.txt"));
        settled(ws, &id, true);
        let revision = revision_of(ws, &id);
        let choice = Choice {
            eval_id: &id,
            revision: &revision,
            disposition: "accepted",
            reason: None,
            note: None,
            answers: None,
            actor: json!({"kind": "policy", "id": "team"}),
        };
        let refused = seal(ws, &choice).unwrap_err().to_string();
        assert!(refused.contains("seal.not_a_person"), "{refused}");
    });
}

#[test]
fn an_answer_about_a_file_is_kept_at_what_the_review_read() {
    eval_bench(|ws| {
        let unit = worked(ws, "s1", "Fix the uptime export.", "extra.txt");
        let id = review(ws, &unit);
        let record = settled(ws, &id, false);
        let question = array_of(&record, "questions")
            .iter()
            .find(|q| q["ask"] == "did_you_want")
            .expect("the file is asked about");
        std::fs::write(ws.root.join("extra.txt"), "a later line\n").unwrap();
        let answers = json!({"answers": [{"question": question["id"], "answer": "wanted"}]});
        let receipt = seal_at(ws, &id, &revision_of(ws, &id), "accepted", Some(answers)).unwrap();
        let wanted =
            array_of(&receipt, "decisions").iter().find(|d| d["answer"] == "wanted").unwrap();
        let read = crate::digest::sha256_bytes(b"a first line\n");
        assert_eq!(wanted["pins"][0]["sha256"], read.as_str());
        let limits = receipt["limitations"].to_string();
        assert!(limits.contains("changed after the Eval"), "{limits}");
    });
}

#[test]
fn a_units_status_names_its_open_and_its_last_completed_review() {
    eval_bench(|ws| {
        let unit = worked(ws, "s1", "Add log.txt, please.", "log.txt");
        let none = status(ws, &unit).unwrap();
        assert_eq!((&none["open"], &none["completed"]), (&Value::Null, &Value::Null));
        let id = review(ws, &unit);
        let revision = revision_of(ws, &id);
        let named = json!({"eval_id": id, "revision": revision});
        assert_eq!(status(ws, &unit).unwrap()["open"], named);
        settled(ws, &id, true);
        let done = status(ws, &unit).unwrap();
        assert_eq!(done["open"], Value::Null);
        assert_eq!(done["completed"]["eval_id"], id.as_str());
        assert_eq!(done["completed"]["current"], true);
        assert_eq!(done["completed"]["seal"], Value::Null);
        // Another of the same work can be opened while nothing is.
        assert!(try_review(ws, &unit, "again").is_ok());
    });
}

/// A Git note goes on the commit that holds what was read, and on no other.
#[test]
fn a_review_names_the_commit_its_files_are_in_only_as_it_read_them() {
    eval_bench(|ws| {
        let at = |id: &str| crate::api::review_commit(ws, id).unwrap();
        let mut unit = asked(ws, "s1", "Add log.txt, please.");
        std::fs::write(ws.root.join("log.txt"), "a first line\n").unwrap();
        unit.files.push(own("log.txt"));
        let id = review(ws, &unit);
        assert_eq!(at(&id), None, "nothing is committed");

        let work = commit(&ws.root, &[], "the work");
        assert_eq!(at(&id).map(|c| c.commit), Some(work.clone()));
        commit(&ws.root, &[("other.txt", Some("someone else's\n"))], "not this work");
        let found = at(&id).unwrap();
        assert_eq!((found.commit, found.root), (work, ws.root.clone()));

        std::fs::write(ws.root.join("log.txt"), "a second line\n").unwrap();
        assert!(at(&id).is_some(), "what is sealed is still in that commit");
        commit(&ws.root, &[], "moved on");
        assert_eq!(at(&id), None, "HEAD holds another text");
    });
}

#[test]
fn a_review_of_words_alone_is_in_no_commit() {
    eval_bench(|ws| {
        let mut unit = asked(ws, "s1", "What does it do?");
        unit.replies = vec![crate::testing::reply("It counts.")];
        let id = review(ws, &unit);
        assert_eq!(crate::api::review_commit(ws, &id).unwrap(), None);
    });
}
