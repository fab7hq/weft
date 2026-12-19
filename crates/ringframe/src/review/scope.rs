//! The frozen scope examples (`weftd/tests/fixtures/baseline/scope`), made
//! again as units of work, with what each Eval takes in now: the whole
//! session, or the item. Two more are added: a pull between two turns, and
//! one file changed by two sessions.

use super::*;
use crate::testing::{
    change_of, commit, eval_bench, head, message, own, reply, review, session, settled,
};
use crate::unit::{Kind, OwnFile};

/// What an Eval took in: its messages, what was read before, its replies and
/// the files it reads as changed.
#[derive(Debug, PartialEq)]
struct Scope {
    asked: Vec<String>,
    asked_before: Vec<String>,
    replies: Vec<String>,
    changed: Vec<String>,
}

fn scope(ws: &Workspace, eval_id: &str) -> Scope {
    let brief = evaluate::load_brief(ws, eval_id).unwrap();
    let said = |list: &str, before: bool| -> Vec<String> {
        let all = array_of(&brief["unit"], list).iter().filter(|m| m["before"] == before);
        all.map(|m| str_of(m, "text")).collect()
    };
    Scope {
        asked: said("messages", false),
        asked_before: said("messages", true),
        replies: said("replies", false),
        changed: change_of(ws, eval_id).into_keys().collect(),
    }
}

fn expect(asked: &[&str], asked_before: &[&str], replies: &[&str], changed: &[&str]) -> Scope {
    let owned = |all: &[&str]| all.iter().map(|s| s.to_string()).collect();
    Scope {
        asked: owned(asked),
        asked_before: owned(asked_before),
        replies: owned(replies),
        changed: owned(changed),
    }
}

/// One turn of a session: what the person said, what it committed, its reply.
fn turn(ws: &Workspace, unit: &mut Unit, said: &str, file: Option<(&str, &str)>, replied: &str) {
    unit.start.commit.get_or_insert_with(|| head(&ws.root));
    unit.messages.push(message(said));
    unit.replies.push(reply(replied));
    if let Some((path, text)) = file {
        commit(&ws.root, &[(path, Some(text))], path);
        if !unit.files.iter().any(|f| f.path == path) {
            unit.files.push(own(path));
        }
    }
}

#[test]
fn selected_reply_is_the_whole_session() {
    eval_bench(|ws| {
        let mut s = session("s1");
        turn(ws, &mut s, "Say what README.md is for.", None, "It names the project.");
        turn(ws, &mut s, "Add b.txt.", Some(("b.txt", "b\n")), "Added b.txt.");
        let want = expect(
            &["Say what README.md is for.", "Add b.txt."],
            &[],
            &["It names the project.", "Added b.txt."],
            &["b.txt"],
        );
        assert_eq!(scope(ws, &review(ws, &s)), want);
    });
}

#[test]
fn corrected_request_holds_the_request_and_its_correction() {
    eval_bench(|ws| {
        let mut s = session("s1");
        turn(ws, &mut s, "Add a.txt saying A.", Some(("a.txt", "A\n")), "Added a.txt.");
        turn(ws, &mut s, "No: it says B.", Some(("a.txt", "B\n")), "It says B.");
        let id = review(ws, &s);
        assert_eq!(scope(ws, &id).asked, ["Add a.txt saying A.", "No: it says B."]);
        assert_eq!(scope(ws, &id).changed, ["a.txt"]);
        assert!(change_of(ws, &id)["a.txt"].contains("+B"), "as it is at the cutoff");
    });
}

#[test]
fn two_goals_in_one_session_are_read_together_and_an_eval_between_them_splits_the_changes() {
    eval_bench(|ws| {
        let mut s = session("s1");
        turn(ws, &mut s, "Add one.txt.", Some(("one.txt", "1\n")), "Added one.txt.");
        let mut between = s.clone();
        turn(ws, &mut s, "Add two.txt.", Some(("two.txt", "2\n")), "Added two.txt.");
        let both = review(ws, &s);
        let want = expect(
            &["Add one.txt.", "Add two.txt."],
            &[],
            &["Added one.txt.", "Added two.txt."],
            &["one.txt", "two.txt"],
        );
        assert_eq!(scope(ws, &both), want);

        between.id = "s2".into();
        settled(ws, &review(ws, &between), true);
        turn(ws, &mut between, "Add two.txt.", Some(("two.txt", "22\n")), "Added two.txt.");
        let want = expect(&["Add two.txt."], &["Add one.txt."], &["Added two.txt."], &["two.txt"]);
        assert_eq!(scope(ws, &review(ws, &between)), want);
    });
}

#[test]
fn one_change_across_panes_leaves_the_other_panes_file_out() {
    eval_bench(|ws| {
        let mut first = session("s1");
        turn(ws, &mut first, "Write p1.txt.", None, "Wrote p1.txt.");
        // The other pane commits both files whole.
        commit(&ws.root, &[("p1.txt", Some("p1\n")), ("p2.txt", Some("p2\n"))], "both");
        first.files = vec![own("p1.txt")];
        let want = expect(&["Write p1.txt."], &[], &["Wrote p1.txt."], &["p1.txt"]);
        assert_eq!(scope(ws, &review(ws, &first)), want);
    });
}

/// The item "write plan.txt", done in these steps: what each worker's turn
/// wrote, if anything, and reported.
fn item(ws: &Workspace, id: &str, steps: &[(&str, Option<&str>)]) -> Unit {
    let mut item = Unit { kind: Kind::Item, ..session(id) };
    item.start.commit = Some(head(&ws.root));
    item.messages = vec![message("plan.txt holds the plan.")];
    for (worker, wrote) in steps {
        if let Some(text) = wrote {
            commit(&ws.root, &[("plan.txt", Some(text))], "plan.txt");
        }
        let mut report = reply(if wrote.is_some() { "Wrote plan.txt." } else { "It failed." });
        report.by = worker.to_string();
        item.replies.push(report);
    }
    item.files = vec![own("plan.txt")];
    item
}

#[test]
fn a_team_item_is_one_scope_however_many_workers_and_retries_it_took() {
    let a = Some("approach A\n");
    let b = Some("approach B\n");
    let strategies: [&[(&str, Option<&str>)]; 3] = [
        &[("helper", a), ("helper", b)],
        &[("helper", a), ("checker", b)],
        &[("helper", None), ("helper", a), ("helper", b)],
    ];
    for steps in strategies {
        eval_bench(|ws| {
            let item = item(ws, "i1", steps);
            let id = review(ws, &item);
            let got = scope(ws, &id);
            assert_eq!(got.asked, ["plan.txt holds the plan."], "a step is no request");
            assert_eq!(got.changed, ["plan.txt"]);
            let change = &change_of(ws, &id)["plan.txt"];
            assert!(change.contains("+approach B") && !change.contains("approach A"), "{change}");
        });
    }
}

#[test]
fn reply_without_request_takes_the_typed_question_as_the_sessions_request() {
    eval_bench(|ws| {
        let mut s = session("s1");
        turn(ws, &mut s, "Add x.txt.", Some(("x.txt", "x\n")), "Added x.txt.");
        turn(ws, &mut s, "What does x.txt hold?", None, "An x.");
        let want = expect(
            &["Add x.txt.", "What does x.txt hold?"],
            &[],
            &["Added x.txt.", "An x."],
            &["x.txt"],
        );
        assert_eq!(scope(ws, &review(ws, &s)), want);
    });
}

#[test]
fn a_reply_then_its_correction_holds_both_and_the_file() {
    eval_bench(|ws| {
        let mut s = session("s1");
        turn(ws, &mut s, "Say what the project lacks.", None, "A LICENSE file.");
        turn(ws, &mut s, "Then add it.", Some(("LICENSE", "MIT\n")), "Added LICENSE.");
        let want = expect(
            &["Say what the project lacks.", "Then add it."],
            &[],
            &["A LICENSE file.", "Added LICENSE."],
            &["LICENSE"],
        );
        assert_eq!(scope(ws, &review(ws, &s)), want);
    });
}

#[test]
fn panes_with_separate_commits_hold_their_own_file() {
    eval_bench(|ws| {
        let (mut first, mut second) = (session("s1"), session("s2"));
        turn(ws, &mut first, "Add q1.txt.", Some(("q1.txt", "q1\n")), "Added q1.txt.");
        turn(ws, &mut second, "Add q2.txt.", Some(("q2.txt", "q2\n")), "Added q2.txt.");
        assert_eq!(scope(ws, &review(ws, &first)).changed, ["q1.txt"]);
        assert_eq!(scope(ws, &review(ws, &second)).changed, ["q2.txt"]);
    });
}

#[test]
fn a_dropped_approachs_file_stays_in_the_item() {
    eval_bench(|ws| {
        let mut item = item(ws, "i1", &[]);
        commit(&ws.root, &[("a.txt", Some("A\n"))], "a.txt");
        commit(&ws.root, &[("b.txt", Some("B\n"))], "b.txt");
        item.files = vec![own("a.txt"), own("b.txt")];
        assert_eq!(scope(ws, &review(ws, &item)).changed, ["a.txt", "b.txt"]);
    });
}

#[test]
fn a_pull_between_two_turns_is_nobodys_in_the_session() {
    eval_bench(|ws| {
        let mut s = session("s1");
        turn(ws, &mut s, "Add one.txt.", Some(("one.txt", "1\n")), "Added one.txt.");
        commit(&ws.root, &[("pulled.txt", Some("theirs\n")), ("README.md", None)], "a pull");
        turn(ws, &mut s, "Add two.txt.", Some(("two.txt", "2\n")), "Added two.txt.");
        s.unattributed = vec!["notes.txt".into()];
        let id = review(ws, &s);
        assert_eq!(scope(ws, &id).changed, ["one.txt", "two.txt"]);
        let limits = evaluate::load_brief(ws, &id).unwrap()["limitations"].to_string();
        assert!(limits.contains("changed by nobody known, and not judged: notes.txt"), "{limits}");
    });
}

#[test]
fn a_file_two_sessions_changed_is_in_both_and_marked() {
    eval_bench(|ws| {
        let (mut first, mut second) = (session("s1"), session("s2"));
        turn(ws, &mut first, "Add a line.", Some(("log.txt", "one\n")), "Added it.");
        turn(ws, &mut second, "Add another.", Some(("log.txt", "one\ntwo\n")), "Added it.");
        for unit in [&mut first, &mut second] {
            unit.files = vec![OwnFile { path: "log.txt".into(), shared: true }];
        }
        for unit in [&first, &second] {
            let id = review(ws, unit);
            assert_eq!(scope(ws, &id).changed, ["log.txt"]);
            let brief = evaluate::load_brief(ws, &id).unwrap();
            assert_eq!(brief["unit"]["files"][0]["shared"], true);
        }
    });
}
