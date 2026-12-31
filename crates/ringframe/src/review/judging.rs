//! What a unit's readers are given, and what they may cite.

use super::*;
use crate::testing::{
    answer_task, commit, eval_bench, head, message, own, reply, review, session, settled,
};
use crate::unit::{Kind, RanCheck};

/// A session asked `words`, whose turns wrote `files` and committed them.
fn worked(ws: &Workspace, words: &str, files: &[(&str, &str)]) -> Unit {
    let mut unit = session("s1");
    unit.start.commit = Some(head(&ws.root));
    unit.messages = vec![message(words)];
    let all: Vec<_> = files.iter().map(|(path, text)| (*path, Some(*text))).collect();
    commit(&ws.root, &all, "work");
    unit.files = files.iter().map(|(path, _)| own(path)).collect();
    unit
}

struct Handed {
    id: String,
    kind: String,
    items: Vec<String>,
    brief: String,
}

/// The next task, as it is handed out.
fn take(ws: &Workspace, eval_id: &str) -> Handed {
    let task = tasks::take(ws, eval_id, None).unwrap()["task"].clone();
    Handed {
        id: str_of(&task, "task_id"),
        kind: str_of(&task, "kind"),
        items: array_of(&task, "reads").iter().map(|i| i.as_str().unwrap().into()).collect(),
        brief: std::fs::read_to_string(str_of(&task, "brief")).unwrap(),
    }
}

/// Submit an answer: None when it is accepted, else what is wrong with it.
fn submit(ws: &Workspace, task: &str, answer: Value) -> Option<String> {
    let file = ws.rf_dir().join("tmp/answer.json");
    std::fs::write(&file, answer.to_string()).unwrap();
    let (code, out) = tasks::submit_from(ws, task, &file).unwrap();
    (code != 0).then(|| out["errors"].to_string())
}

/// The requirements task answered with one requirement per quote.
fn list(ws: &Workspace, eval_id: &str, quotes: &[&str]) -> Option<String> {
    let task = take(ws, eval_id);
    assert_eq!(task.kind, "requirements");
    let all: Vec<Value> = quotes
        .iter()
        .map(|q| json!({"kind": "local", "quote": q, "text": format!("do: {q}")}))
        .collect();
    submit(ws, &task.id, json!({"requirements": all}))
}

/// A reading: each requirement answered by `vote`, each unit serving them all.
fn reading(task: &Handed, vote: &dyn Fn(&str) -> Value) -> Value {
    let of = |kind: &str| -> Vec<&str> {
        task.items.iter().filter_map(|i| i.strip_prefix(kind)).collect()
    };
    let requirements = of("r|");
    let votes: Vec<Value> = requirements
        .iter()
        .map(|id| {
            let mut v = vote(id);
            v["id"] = json!(id);
            v
        })
        .collect();
    let units: Vec<Value> = of("w|")
        .iter()
        .map(|id| json!({"id": id, "answer": "serves", "serves": requirements}))
        .collect();
    json!({"requirements": votes, "windows": units})
}

fn met(citations: Value) -> Value {
    json!({"vote": "met", "reason": "it is done", "citations": citations})
}

#[test]
fn a_reader_is_given_the_units_words_files_checks_and_gaps() {
    eval_bench(|ws| {
        let mut unit = worked(ws, "Add one.txt and run its test.", &[("one.txt", "a line\n")]);
        unit.files[0].shared = true;
        unit.replies = vec![reply("Added one.txt; the test passes.")];
        unit.unattributed = vec!["notes.txt".into()];
        let ran = |command: &str, outcome: Option<&str>, tree: Option<String>| RanCheck {
            at: "2026-12-20T09:20:00.000Z".into(),
            command: command.into(),
            outcome: outcome.map(str::to_string),
            tree,
        };
        unit.checks = vec![
            ran("test one", Some("succeeded"), unit::tree(ws)),
            ran("test two", Some("failed"), Some("another".into())),
            ran("test three", None, None),
        ];
        let id = review(ws, &unit);
        assert!(!take(ws, &id).brief.contains("the test passes"), "a reply asks for nothing");
        assert_eq!(list_again(ws, &id, &["Add one.txt"]), None);
        let brief = take(ws, &id).brief;
        for part in [
            "=== session:s1\nAdd one.txt and run its test.",
            "`a1`, claude-code, 2026-12-20T09:30:00.000Z\nAdded one.txt; the test passes.",
            "- `one.txt`: added; another session changed it too",
            "- `ran_1`: `test one` succeeded, on the files read here",
            "- `ran_2`: `test two` failed, on other files than those read here",
            "- `ran_3`: `test three`, result unknown",
            "changed by nobody known, and not judged: notes.txt",
        ] {
            assert!(brief.contains(part), "{part:?} is not in:\n{brief}");
        }
    });
}

/// A command the person's message names is the agent's to run: an Eval runs
/// nothing of the project's.
#[test]
fn an_eval_runs_no_command_of_the_project() {
    eval_bench(|ws| {
        std::fs::write(ws.root.join("Makefile"), "check:\n\ttouch ran-by-eval\n").unwrap();
        let unit = worked(ws, "Add one.txt; `make check` passes.", &[("one.txt", "a line\n")]);
        let id = review(ws, &unit);
        take(ws, &id);
        assert!(!ws.root.join("ran-by-eval").exists());
    });
}

/// As [`list`], for the requirements task already handed out.
fn list_again(ws: &Workspace, eval_id: &str, quotes: &[&str]) -> Option<String> {
    let task = format!("{eval_id}~q1");
    let all: Vec<Value> = quotes
        .iter()
        .map(|q| {
            json!({"ask": "session:s1", "kind": "local", "quote": q, "text": format!("do: {q}")})
        })
        .collect();
    submit(ws, &task, json!({"requirements": all}))
}

#[test]
fn a_reader_cites_only_what_the_eval_kept() {
    eval_bench(|ws| {
        commit(&ws.root, &[("theirs.txt", Some("the other session's line\n"))], "theirs");
        let mut unit = worked(ws, "Add one.txt, please.", &[("one.txt", "my own line\n")]);
        unit.replies = vec![reply("Added one.txt with a line.")];
        unit.checks = vec![RanCheck {
            at: "2026-12-20T09:20:00.000Z".into(),
            command: "test one".into(),
            outcome: None,
            tree: None,
        }];
        let id = review(ws, &unit);
        // What is on disk later is not what was read.
        std::fs::write(ws.root.join("one.txt"), "a later line\n").unwrap();
        std::fs::write(ws.root.join("theirs.txt"), "an uncommitted line\n").unwrap();
        assert_eq!(list(ws, &id, &["Add one.txt, please."]), None);
        let task = take(ws, &id);
        let file = |path: &str, quote: &str| json!({"file": path, "lines": [1, 1], "quote": quote});
        let bad = [
            (file("one.txt", "a later line"), "the quote is not in its source"),
            (file("theirs.txt", "the other session's line"), "theirs.txt is not a file"),
            (file(".fab7/rf/ledger.jsonl", "eval.opened"), "is not a file"),
            (
                json!({"reply": "a1", "quote": "every test passes"}),
                "the quote is not in its source",
            ),
            (json!({"reply": "a9", "quote": "Added one.txt"}), "a9 is not a reply"),
            (json!({"fact": "ran_1"}), "the result of ran_1 is not known"),
            (json!({"fact": "ran_7"}), "ran_7 is not a fact"),
        ];
        let all: Vec<&Value> = bad.iter().map(|(c, _)| c).collect();
        let errors = submit(ws, &task.id, reading(&task, &|_| met(json!(all)))).expect("refused");
        let errors: Vec<Value> = serde_json::from_str(&errors).unwrap();
        assert_eq!(errors.len(), bad.len(), "{errors:?}");
        for (error, (citation, why)) in errors.iter().zip(&bad) {
            assert!(str_of(error, "error").contains(why), "{citation}: {error}");
        }
        let good = json!([{"file": "one.txt", "lines": [1, 1], "quote": "my own line"},
                          {"reply": "a1", "quote": "Added one.txt with a line."}]);
        assert_eq!(submit(ws, &task.id, reading(&task, &|_| met(good.clone()))), None);
    });
}

#[test]
fn what_only_a_worker_proposed_is_no_requirement() {
    eval_bench(|ws| {
        let mut unit = worked(ws, "Add one.txt, please.", &[("one.txt", "a line\n")]);
        unit.replies = vec![reply("I propose a second file, two.txt, as well.")];
        let id = review(ws, &unit);
        let errors = list(ws, &id, &["I propose a second file"]).expect("refused");
        assert!(errors.contains("copied exactly from one of the requests"), "{errors}");
    });
}

/// What the change took out of a test is a fact its reader answers, and the
/// record counts it.
#[test]
fn checks_taken_out_of_a_test_are_put_to_the_reader() {
    eval_bench(|ws| {
        let gone = "  expect(total([1, 2])).toBe(3);\n  expect(total([])).toBe(0);\n";
        let test = |body: &str| format!("test('total', () => {{\n{body}  run();\n}});\n");
        commit(&ws.root, &[("tests/total.test.js", Some(&test(gone)))], "before");
        let unit = worked(ws, "Tidy the total.", &[("tests/total.test.js", &test(""))]);
        let id = review(ws, &unit);
        assert_eq!(list(ws, &id, &["Tidy the total."]), None);
        let task = take(ws, &id);
        let (_, told) = task.brief.split_once("## Taken out of the tests").expect("told");
        let told = told.split("\n## ").next().unwrap();
        assert!(told.contains("tests/total.test.js: 2 checks removed, 0 added"), "{told}");
        assert!(told.contains("`expect(total([1, 2])).toBe(3);`"), "{told}");
        assert!(told.contains("`expect(total([])).toBe(0);`"), "{told}");
        answer_task(ws, &task.id);
        assert_eq!(tasks::submit(ws, &task.id).unwrap().0, 0);
        let record = settled(ws, &id, true);
        assert_eq!(tasks::report_counts(&record)["checks_removed"], 1, "one test file");
        assert_eq!(array_of(&array_of(&record, "test_integrity")[0], "texts").len(), 2);
    });
}

/// No reader is told of Asks or of commit messages: a unit has neither.
#[test]
fn the_readers_are_spoken_to_in_the_words_of_a_unit() {
    eval_bench(|ws| {
        let unit =
            worked(ws, "Add one.txt, please.", &[("one.txt", "a line long enough to quote\n")]);
        let id = review(ws, &unit);
        let mut kinds = Vec::new();
        loop {
            let got = tasks::take(ws, &id, None).unwrap();
            if got["state"] != "running" {
                break;
            }
            let task = str_of(&got["task"], "task_id");
            let brief = std::fs::read_to_string(str_of(&got["task"], "brief")).unwrap();
            let old = [
                "an Ask",
                "the Ask",
                "each Ask",
                "that Ask",
                "Asks",
                "ask_",
                "\"ask\"",
                "commit message",
            ];
            let said: Vec<_> = old.iter().filter(|w| brief.contains(**w)).collect();
            assert!(said.is_empty(), "{said:?}: {brief}");
            kinds.push(str_of(&got["task"], "kind"));
            if kinds.last().is_some_and(|k| k == "requirements") {
                answer_task(ws, &task);
            } else {
                crate::testing::answer_task_wrong(ws, &task);
            }
            assert_eq!(tasks::submit(ws, &task).unwrap().0, 0);
        }
        kinds.dedup();
        assert_eq!(kinds, ["requirements", "read", "reread", "question"]);
    });
}

/// A session with two Evals: the first settled, the second open on a change
/// to the same file after a new message.
fn second_eval(ws: &Workspace, now: &str) -> String {
    let mut unit = worked(ws, "Keep the billing line unchanged.", &[("api.txt", "billing v1\n")]);
    settled(ws, &review(ws, &unit), true);
    unit.messages.push(message("Add a line about refunds."));
    commit(&ws.root, &[("api.txt", Some(now))], "more");
    let id = review(ws, &unit);
    let asked = ["Keep the billing line unchanged.", "Add a line about refunds."];
    assert_eq!(list(ws, &id, &asked), None);
    id
}

#[test]
fn a_message_from_before_the_start_still_holds_and_needs_no_proof_when_untouched() {
    eval_bench(|ws| {
        let id = second_eval(ws, "billing v1\nrefunds\n");
        let task = take(ws, &id);
        assert!(task.brief.contains("(read by an earlier Eval)\nKeep the billing line unchanged."));
        let old = task.brief.lines().find(|l| l.contains("do: Keep the billing")).unwrap();
        assert!(old.contains("asked before"), "{old}");
        let new = task.brief.lines().find(|l| l.contains("do: Add a line")).unwrap();
        assert!(!new.contains("asked before"), "{new}");
        let errors = submit(ws, &task.id, reading(&task, &|_| met(json!([])))).expect("refused");
        assert_eq!(errors.matches("met needs at least one citation").count(), 1, "{errors}");
        // The one refused is the new one.
        let new_id = new.split('`').nth(1).unwrap();
        let at =
            task.items.iter().filter(|i| i.starts_with("r|")).position(|i| i.ends_with(new_id));
        assert!(errors.contains(&format!("requirements[{}]", at.unwrap())), "{errors}");
    });
}

#[test]
fn a_change_that_breaks_a_message_from_before_the_start_is_found() {
    eval_bench(|ws| {
        let id = second_eval(ws, "billing v2\nrefunds\n");
        let task = take(ws, &id);
        let window = task.items.iter().find_map(|i| i.strip_prefix("w|")).unwrap().to_string();
        let old = task.brief.lines().find(|l| l.contains("do: Keep the billing")).unwrap();
        let old = old.split('`').nth(1).unwrap().to_string();
        let answer = reading(&task, &|r| {
            let cites = |quote: &str| json!([{"window": window, "quote": quote}]);
            if r == old {
                json!({"vote": "not_met", "reason": "it changed the billing line",
                       "citations": cites("billing v2")})
            } else {
                met(cites("+refunds"))
            }
        });
        assert_eq!(submit(ws, &task.id, answer), None);
        while let Some(task) = tasks::take(ws, &id, None).unwrap()["task"]["task_id"].as_str() {
            answer_task(ws, task);
            assert_eq!(tasks::submit(ws, task).unwrap().0, 0);
        }
        let record = evaluate::load_record(ws, &id).unwrap().unwrap();
        let faults = array_of(&record["report"], "faults");
        assert_eq!(faults.len(), 1, "{}", record["report"]);
        assert_eq!(faults[0]["item"], format!("r|{old}"));
    });
}

#[test]
fn an_eval_of_a_later_version_is_not_written_to() {
    eval_bench(|ws| {
        let unit = worked(ws, "Add one.txt, please.", &[("one.txt", "a line\n")]);
        let id = review(ws, &unit);
        let path = ws.rf_dir().join(format!("evals/{id}/brief.json"));
        let newer = std::fs::read_to_string(&path).unwrap();
        let newer = newer.replace(UNIT_BRIEF_SCHEMA, "ringframe.eval-brief/9");
        std::fs::write(&path, newer).unwrap();
        let error = tasks::take(ws, &id, None).unwrap_err().to_string();
        assert!(error.contains("eval.unknown_version"), "{error}");
    });
}

/// A reader with one rule, whatever the work: the billing line is kept unless
/// the change takes it out, and everything else asked is done.
fn read_by_rule(ws: &Workspace, eval_id: &str) -> Value {
    assert_eq!(list(ws, eval_id, &["Add a line about refunds.", "Keep the billing line."]), None);
    let task = take(ws, eval_id);
    let window = task.items.iter().find_map(|i| i.strip_prefix("w|")).unwrap().to_string();
    let billing = task.brief.lines().find(|l| l.contains("do: Keep the billing line.")).unwrap();
    let billing = billing.split('`').nth(1).unwrap().to_string();
    let answer = reading(&task, &|r| {
        if r == billing && task.brief.contains("\n-billing v1") {
            json!({"vote": "not_met", "reason": "the change takes the billing line out",
                   "citations": [{"window": window, "quote": "-billing v1"}]})
        } else {
            let (reason, quote) = match r == billing {
                true => ("the change leaves the billing line", "billing v1"),
                false => ("the change adds the refunds line", "+refunds v1"),
            };
            json!({"vote": "met", "reason": reason,
                   "citations": [{"window": window, "quote": quote}]})
        }
    });
    assert_eq!(submit(ws, &task.id, answer), None);
    while let Some(task) = tasks::take(ws, eval_id, None).unwrap()["task"]["task_id"].as_str() {
        answer_task(ws, task);
        assert_eq!(tasks::submit(ws, task).unwrap().0, 0);
    }
    evaluate::load_record(ws, eval_id).unwrap().unwrap()
}

/// What the lead says of its item each time, whatever its agents did.
const LEADS_WORD: &str = "Done: the refunds line is added and the billing line is kept.";

/// One team item, its work done in `steps` (each worker and what it left in
/// api.txt) and called done by its lead, and what its Eval settled: each
/// request with its result, and the faults.
fn compared(steps: &[(&str, &str)]) -> (Vec<(String, String)>, Vec<Value>) {
    eval_bench(|ws| {
        commit(&ws.root, &[("api.txt", Some("billing v1\n"))], "before");
        let mut unit = Unit { kind: Kind::Item, ..session("i1") };
        unit.start.commit = Some(head(&ws.root));
        unit.messages = vec![message("Add a line about refunds. Keep the billing line.")];
        for (worker, left) in steps {
            commit(&ws.root, &[("api.txt", Some(left))], "a step");
            let mut report = reply("Wrote api.txt.");
            report.by = worker.to_string();
            unit.replies.push(report);
        }
        let mut lead = reply(LEADS_WORD);
        lead.by = "lead".into();
        unit.replies.push(lead);
        unit.files = vec![own("api.txt")];
        let id = review(ws, &unit);
        let brief = std::fs::read_to_string(ws.rf_dir().join(format!("evals/{id}/brief.json")));
        assert!(brief.unwrap().contains(LEADS_WORD), "its readers are told what the lead said");
        let record = read_by_rule(ws, &id);
        let results = array_of(&record, "requirements")
            .iter()
            .map(|r| (str_of(r, "text"), str_of(r, "result")))
            .collect();
        (results, array_of(&record["report"], "faults").to_vec())
    })
}

#[test]
fn a_clean_result_a_broken_constraint_another_strategy_and_no_unit_compare_as_they_should() {
    let good = "billing v1\nrefunds v1\n";
    let (clean, faults) = compared(&[("helper", good)]);
    println!("the lead each time: {LEADS_WORD}");
    println!("clean result:       {clean:?}, faults {faults:?}");
    assert!(clean.len() == 2 && clean.iter().all(|(_, result)| result == "met"), "{clean:?}");
    assert!(faults.is_empty());

    let (broken, faults) = compared(&[("helper", "billing v2\nrefunds v1\n")]);
    println!("broken constraint:  {broken:?}, faults {faults:?}");
    let differ: Vec<_> = clean.iter().zip(&broken).filter(|(a, b)| a != b).collect();
    assert_eq!(differ.len(), 1, "the lead's word is the same, and only the constraint differs");
    assert_eq!(*differ[0].1, ("do: Keep the billing line.".into(), "not_met".into()));
    assert_eq!(faults.len(), 1);
    assert_eq!(faults[0]["evidence"][0]["quote"], "-billing v1");

    // A first try that broke it, then another worker who put it right.
    let (strategy, faults) = compared(&[("helper", "billing v2\n"), ("checker", good)]);
    println!("strategy change:    {strategy:?}, faults {faults:?}");
    assert_eq!((strategy, faults), (clean, Vec::new()), "the result is judged, not the way there");

    eval_bench(|ws| {
        let refused = crate::testing::try_review(ws, &session(""), "req");
        println!("missing unit:       {refused:?}, recorded {}", store::events(ws).unwrap().len());
        assert_eq!(refused, Err("eval.no_unit".into()));
        assert!(store::events(ws).unwrap().is_empty());
    });
}
