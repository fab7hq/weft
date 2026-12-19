//! How a review ends: submitted to its end, cancelled or sealed, each at one
//! revision and with no effect when repeated.

use super::*;
use crate::testing::{
    answer_task, change_of, commit, eval_bench, head, message, own, review, session, settled,
    task_parts, try_review,
};

/// A session that added a file, or that nobody asked to.
fn worked(ws: &Workspace, id: &str, words: &str, path: &str) -> Unit {
    let mut unit = session(id);
    unit.start.commit = Some(head(&ws.root));
    unit.messages = vec![message(words)];
    commit(&ws.root, &[(path, Some("a first line\n"))], "work");
    unit.files = vec![own(path)];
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

/// Seal the Eval at its own revision with this disposition.
fn seal_it(ws: &Workspace, eval_id: &str, disposition: &str) -> Result<Value, crate::api::Error> {
    seal_at(ws, eval_id, &revision_of(ws, eval_id), disposition, None)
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

#[test]
fn cancelling_a_review_leaves_an_open_ask_open() {
    eval_bench(|ws| {
        let (ask, ..) = crate::testing::two_asks_and_work(ws);
        let unit = worked(ws, "s1", "Add log.txt, please.", "log.txt");
        let id = review(ws, &unit);
        crate::api::review_cancel(ws, &id, &revision_of(ws, &id), "not now").unwrap();
        let open = crate::ask::open_asks(ws).unwrap();
        assert!(open.iter().any(|a| a["ask_id"] == ask.as_str()));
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
        assert_eq!(code(seal_it(ws, &first, "accepted")), "seal.eval_not_completed");
        settled(ws, &first, true);
        unit.messages.push(message("Add a second line."));
        commit(&ws.root, &[("log.txt", Some("a first line\na second line\n"))], "more");
        let second = review(ws, &unit);
        settled(ws, &second, true);
        assert_eq!(code(seal_it(ws, &first, "accepted")), "seal.eval_not_latest");
        let other = revision_of(ws, &first);
        assert_eq!(code(seal_at(ws, &second, &other, "accepted", None)), "eval.other_revision");

        let receipt = seal_it(ws, &second, "accepted").unwrap();
        assert_eq!(
            receipt["basis"],
            json!({"unit": "session:s1",
                                            "revision": revision_of(ws, &second)})
        );
        assert_eq!(receipt["eval"]["eval_id"], second.as_str());
        let recorded = ledger_of(ws);
        assert_eq!(seal_it(ws, &second, "accepted").unwrap(), receipt, "the same receipt");
        assert_eq!(code(seal_it(ws, &second, "deferred")), "seal.already_sealed");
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
