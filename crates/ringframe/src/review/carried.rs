//! What an Eval left open, in the next Eval of the same unit.

use super::*;
use crate::testing::{
    answer_task, commit, eval_bench, head, message, own, review, session, settled, task_parts,
};

/// A session that added two files nobody asked for, and its first Eval, which
/// found both and the request not done.
fn faulted(ws: &Workspace) -> (Unit, String) {
    let mut unit = session("s1");
    unit.start.commit = Some(head(&ws.root));
    unit.messages = vec![message("Add the uptime export.")];
    let files = [("extra.txt", Some("an extra line\n")), ("other.txt", Some("another line\n"))];
    commit(&ws.root, &files, "work");
    unit.files = vec![own("extra.txt"), own("other.txt")];
    let id = review(ws, &unit);
    settled(ws, &id, false);
    (unit, id)
}

fn record(ws: &Workspace, eval_id: &str) -> Value {
    evaluate::load_record(ws, eval_id).unwrap().unwrap()
}

/// What the Eval says of each earlier finding: its file or request, and how
/// it is now.
fn earlier(record: &Value) -> Vec<(String, String)> {
    array_of(&record["report"], "earlier")
        .iter()
        .map(|f| (str_of(f, "text"), str_of(f, "now")))
        .collect()
}

/// Answer every task until the reading, and return its brief.
fn reading(ws: &Workspace, eval_id: &str) -> (String, String) {
    loop {
        let task = tasks::take(ws, eval_id, None).unwrap()["task"].clone();
        let id = str_of(&task, "task_id");
        if task["kind"] == "read" {
            return (id, std::fs::read_to_string(str_of(&task, "brief")).unwrap());
        }
        answer_task(ws, &id);
        assert_eq!(tasks::submit(ws, &id).unwrap().0, 0);
    }
}

/// The `F` number of the finding that names `text`.
fn number(brief: &str, text: &str) -> String {
    let line = brief.lines().find(|l| l.starts_with("- `F") && l.contains(text)).expect(text);
    line.split('`').nth(1).unwrap().to_string()
}

/// Answer the reading, its findings as given, and settle the Eval.
fn settle_with(ws: &Workspace, task: &str, findings: Value) -> (i32, Value) {
    answer_task(ws, task);
    let (file, _) = task_parts(ws, task);
    let path = str_of(&file, "output");
    let mut answer: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    answer["findings"] = findings;
    std::fs::write(&path, answer.to_string()).unwrap();
    tasks::submit(ws, task).unwrap()
}

#[test]
fn a_finding_fixed_and_one_left_come_back_linked_to_the_eval_that_found_them() {
    eval_bench(|ws| {
        let (mut unit, first) = faulted(ws);
        let kept = std::fs::read(ws.rf_dir().join(format!("evals/{first}/record.json"))).unwrap();
        assert_eq!(array_of(&record(ws, &first)["report"], "faults").len(), 3);

        unit.messages.push(message("Take the extra file out."));
        commit(&ws.root, &[("extra.txt", None)], "fixed");
        let second = review(ws, &unit);
        let (task, brief) = reading(ws, &second);
        assert!(brief.contains("+an extra line"), "the change it was about is shown: {brief}");
        let f = |text: &str| number(&brief, text);
        let window = brief.lines().find_map(|l| l.strip_prefix("=== w_")).unwrap();
        let window = format!("w_{}", window.split(' ').next().unwrap());
        let gone = json!([{"window": window, "quote": "an extra line"}]);
        let findings = json!([
            {"id": f("extra.txt"), "now": "settled", "reason": "the file is gone", "citations": gone},
            {"id": f("other.txt"), "now": "still_open", "reason": "the file is still there"},
            {"id": f("asked for"), "now": "cant_tell", "reason": "nothing shows it"}]);
        assert_eq!(settle_with(ws, &task, findings).0, 0);
        settled(ws, &second, true);

        let now = record(ws, &second);
        let by = |text: &str| {
            let all = array_of(&now["report"], "earlier");
            all.iter().find(|f| str_of(f, "text").contains(text)).unwrap().clone()
        };
        assert_eq!(by("extra.txt")["now"], "settled");
        assert_eq!(by("other.txt")["now"], "still_open");
        assert_eq!(by("asked for")["now"], "cant_tell");
        for text in ["extra.txt", "other.txt", "asked for"] {
            assert_eq!(by(text)["eval_id"], first.as_str());
        }
        let report = evaluate::show_eval(ws, &second).unwrap();
        assert!(report.contains("## From earlier Evals"), "{report}");
        // Those still open are asked; the one settled is not.
        let asked = now["questions"].to_string();
        assert!(asked.contains(&format!("e|{}", str_of(&by("other.txt"), "id"))), "{asked}");
        assert!(!asked.contains(&format!("e|{}", str_of(&by("extra.txt"), "id"))), "{asked}");
        let same = std::fs::read(ws.rf_dir().join(format!("evals/{first}/record.json"))).unwrap();
        assert_eq!(kept, same, "the earlier Eval is as it was");

        // The third still names the Eval that found them, and not the settled one.
        let third = review(ws, &unit);
        settled(ws, &third, false);
        let left = record(ws, &third);
        let left: Vec<&Value> = array_of(&left["report"], "earlier")
            .iter()
            .filter(|f| f["eval_id"] == first.as_str())
            .collect();
        assert_eq!(left.len(), 2, "{left:?}");
    });
}

#[test]
fn a_finding_is_settled_only_with_a_citation_and_unanswered_it_cannot_be_told() {
    eval_bench(|ws| {
        let (mut unit, _) = faulted(ws);
        unit.messages.push(message("Take the extra file out."));
        commit(&ws.root, &[("extra.txt", None)], "fixed");
        let second = review(ws, &unit);
        let (task, brief) = reading(ws, &second);
        let claim =
            json!([{"id": number(&brief, "extra.txt"), "now": "settled", "reason": "gone"}]);
        for _ in 0..2 {
            let (code, out) = settle_with(ws, &task, claim.clone());
            assert_eq!(code, 2);
            let errors = out["errors"].to_string();
            assert!(errors.contains("settled needs at least one citation"), "{errors}");
            assert!(errors.contains("no answer for F"), "{errors}");
        }
        assert_eq!(settle_with(ws, &task, claim).0, 0, "the last try keeps what checked");
        settled(ws, &second, true);
        let all = earlier(&record(ws, &second));
        assert_eq!(all.len(), 3);
        assert!(all.iter().all(|(_, now)| now == "cant_tell"), "{all:?}");
    });
}

#[test]
fn what_an_eval_could_not_check_is_carried() {
    eval_bench(|ws| {
        let mut unit = session("s1");
        unit.start.commit = Some(head(&ws.root));
        unit.messages = vec![message("Add one.txt, please.")];
        commit(&ws.root, &[("one.txt", Some("a line\n"))], "work");
        unit.files = vec![own("one.txt")];
        let first = review(ws, &unit);
        // The reading never checks, and the two after it cannot tell whether
        // the request is done.
        let (task, _) = reading(ws, &first);
        for _ in 0..3 {
            let path = ws.rf_dir().join("tmp/answer.json");
            std::fs::write(&path, "not an answer").unwrap();
            tasks::submit_from(ws, &task, &path).unwrap();
        }
        settled(ws, &first, true);
        assert_eq!(array_of(&record(ws, &first)["report"], "cannot_settle").len(), 1);
        let second = review(ws, &unit);
        let (task, brief) = reading(ws, &second);
        assert!(brief.contains("not checked"), "{brief}");
        answer_task(ws, &task);
        assert_eq!(tasks::submit(ws, &task).unwrap().0, 0);
        settled(ws, &second, true);
        assert_eq!(earlier(&record(ws, &second)).len(), 1);
    });
}

#[test]
fn a_finding_the_person_answered_in_a_seal_is_not_carried() {
    eval_bench(|ws| {
        let (unit, first) = faulted(ws);
        let faults = array_of(&record(ws, &first)["report"], "faults").to_vec();
        let window = |path: &str| {
            let all = record(ws, &first);
            let unit = array_of(&all, "units").iter().find(|u| u["path"] == path).unwrap().clone();
            str_of(&unit, "id")
        };
        assert_eq!(faults.len(), 3);
        let answered = |answer: &str, path: &str| {
            json!({"id": format!("sel_1/{answer}"), "ask": "did_you_want", "answer": answer,
                   "behaviour": "a file", "windows": [window(path)], "requirements": []})
        };
        let person = json!({"kind": "human", "id": "u", "authority": "interactive"});
        let seal = json!({
            "basis": {"unit": "session:s1"}, "eval": {"eval_id": first}, "subject": {},
            "disposition": "accepted", "authority": person,
            "decisions": [answered("wanted", "extra.txt"), answered("not_sure", "other.txt")],
            "artifact": {"role": "seal_receipt", "path": "seals/sel_1.json", "bytes": 0,
                         "sha256": "0".repeat(64)},
        });
        store::append(ws, &event("seal.created", "sel_1", Some(&person), seal, vec![]).unwrap())
            .unwrap();
        let second = review(ws, &unit);
        settled(ws, &second, true);
        let left: Vec<String> = earlier(&record(ws, &second)).into_iter().map(|f| f.0).collect();
        assert_eq!(left.len(), 2, "{left:?}");
        assert!(left.iter().all(|text| !text.contains("extra.txt")), "{left:?}");
    });
}
