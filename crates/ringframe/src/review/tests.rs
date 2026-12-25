use super::*;
use crate::testing::{
    asked, change_of, commit, eval_bench, message, own, reply, review, session, settled, tmp_dir,
    try_review, ws_for,
};
use crate::unit::{Kind, StartFile};

fn write(ws: &Workspace, path: &str, text: &str) {
    let path = ws.root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn files_of(ws: &Workspace, eval_id: &str) -> Vec<String> {
    change_of(ws, eval_id).into_keys().collect()
}

fn brief_of(ws: &Workspace, eval_id: &str) -> Value {
    evaluate::load_brief(ws, eval_id).unwrap()
}

fn cancel(ws: &Workspace, eval_id: &str) {
    evaluate::void_eval(ws, eval_id, "not now", None).unwrap();
}

// ---- where a unit starts ------------------------------------------------------

#[test]
fn only_a_completed_eval_moves_the_start() {
    eval_bench(|ws| {
        let mut unit = asked(ws, "s1", "Write one.txt and two.txt.");
        commit(&ws.root, &[("one.txt", Some("one\n"))], "one");
        unit.files = vec![own("one.txt")];
        let stopped = review(ws, &unit);
        cancel(ws, &stopped);

        commit(&ws.root, &[("two.txt", Some("two\n"))], "two");
        unit.files.push(own("two.txt"));
        let second = review(ws, &unit);
        assert_eq!(files_of(ws, &second), ["one.txt", "two.txt"], "a stopped Eval moved nothing");
        settled(ws, &second, true);

        commit(&ws.root, &[("three.txt", Some("three\n"))], "three");
        unit.files.push(own("three.txt"));
        let third = review(ws, &unit);
        assert_eq!(files_of(ws, &third), ["three.txt"]);
        assert_eq!(brief_of(ws, &third)["unit"]["start"]["eval_id"], second.as_str());
        settled(ws, &third, true);
        // Withdrawn after it completed, it moves the start back.
        cancel(ws, &third);
        assert_eq!(files_of(ws, &review(ws, &unit)), ["three.txt"]);
    });
}

#[test]
fn uncommitted_work_an_eval_read_is_not_read_again_as_new() {
    eval_bench(|ws| {
        let mut unit = asked(ws, "s1", "Write notes.txt, a line at a time.");
        write(ws, "notes.txt", "first line\n");
        unit.files = vec![own("notes.txt")];
        settled(ws, &review(ws, &unit), true);

        write(ws, "notes.txt", "first line\nsecond line\n");
        let next = review(ws, &unit);
        let change = change_of(ws, &next);
        assert!(change["notes.txt"].contains("+second line"), "{change:?}");
        assert!(!change["notes.txt"].contains("+first line"), "{change:?}");
        settled(ws, &next, true);

        // Committing what was read changes nothing.
        commit(&ws.root, &[], "both lines");
        assert!(files_of(ws, &review(ws, &unit)).is_empty());
    });
}

#[test]
fn a_file_already_changed_when_the_session_began_starts_at_what_it_held_then() {
    eval_bench(|ws| {
        write(ws, "README.md", "fixture\nsomeone's line\n");
        let mut unit = asked(ws, "s1", "Add my line to the README.");
        unit.start.files = vec![StartFile {
            path: "README.md".into(),
            content: Some(b"fixture\nsomeone's line\n".to_vec()),
        }];
        write(ws, "README.md", "fixture\nsomeone's line\nmy line\n");
        unit.files = vec![own("README.md")];
        let change = change_of(ws, &review(ws, &unit));
        assert!(change["README.md"].contains("+my line"));
        assert!(!change["README.md"].contains("+someone's line"), "{change:?}");
    });
}

#[test]
fn a_missing_start_claims_nothing_about_changes() {
    let dir = tmp_dir();
    crate::testing::with_config_home(|_| {
        let ws = ws_for(dir.path());
        let mut unit = session("s1");
        unit.messages = vec![message("Write a LICENSE file.")];
        unit.replies = vec![reply("Wrote LICENSE.")];
        write(&ws, "LICENSE", "MIT\n");
        unit.files = vec![own("LICENSE")];
        let id = review(&ws, &unit);
        assert!(files_of(&ws, &id).is_empty(), "no change is claimed");
        let brief = brief_of(&ws, &id);
        assert_eq!(brief["unit"]["files"][0]["status"], "start_unknown");
        let limits = brief["limitations"].to_string();
        assert!(limits.contains("nothing is claimed about what changed in them: LICENSE"));
        // Once read, it has a start: outside Git too, the next change is known.
        settled(&ws, &id, true);
        write(&ws, "LICENSE", "MIT\nCopyright\n");
        assert!(change_of(&ws, &review(&ws, &unit))["LICENSE"].contains("+Copyright"));
    });
}

#[test]
fn a_start_commit_that_is_gone_is_a_gap_not_the_current_file() {
    eval_bench(|ws| {
        let mut unit = asked(ws, "s1", "Change the README.");
        unit.start.commit = Some("0".repeat(40));
        write(ws, "README.md", "changed\n");
        unit.files = vec![own("README.md")];
        let id = review(ws, &unit);
        assert!(files_of(ws, &id).is_empty());
        assert!(brief_of(ws, &id)["limitations"].to_string().contains("is not in the project"));
    });
}

// ---- what a unit holds --------------------------------------------------------

#[test]
fn a_file_of_another_repository_is_read_in_its_own() {
    eval_bench(|ws| {
        let other = crate::testing::repo();
        let path = other.path().canonicalize().unwrap().join("lib.txt");
        std::fs::write(&path, "new\n").unwrap();
        let mut unit = asked(ws, "s1", "Write lib.txt in the library.");
        unit.start.files = vec![StartFile { path: path.to_string_lossy().into(), content: None }];
        unit.files = vec![own(&path.to_string_lossy())];
        let files = files_of(ws, &review(ws, &unit));
        assert_eq!(files.len(), 1);
        assert!(files[0].starts_with("../") && files[0].ends_with("/lib.txt"), "{files:?}");
    });
}

/// A folder of repositories, whose own ignores them.
#[test]
fn a_file_of_a_repository_inside_the_project_is_read_in_its_own() {
    eval_bench(|ws| {
        let git = |args: &[&str]| {
            let done = std::process::Command::new("git")
                .current_dir(ws.root.join("lib"))
                .args(args)
                .output();
            assert!(done.unwrap().status.success(), "{args:?}");
        };
        write(ws, ".gitignore", "/lib/\n");
        write(ws, "lib/x.txt", "old\n");
        git(&["init", "-q"]);
        git(&["add", "-A"]);
        git(&["-c", "user.name=p", "-c", "user.email=p@x", "commit", "-qm", "first"]);
        write(ws, "lib/x.txt", "new\n");
        let mut unit = asked(ws, "s1", "Change x.txt in the library.");
        unit.start.files =
            vec![StartFile { path: "lib/x.txt".into(), content: Some(b"old\n".to_vec()) }];
        unit.files = vec![own("lib/x.txt")];
        let id = review(ws, &unit);
        assert_eq!(files_of(ws, &id), ["lib/x.txt"]);
        assert_eq!(brief_of(ws, &id)["unit"]["files"][0]["repo"], "lib");
        assert!(change_of(ws, &id)["lib/x.txt"].contains("+new"));
        // One whose settings name a program is not looked at.
        let ran = ws.root.join("ran");
        git(&["config", "core.fsmonitor", &format!("touch {}; false", ran.display())]);
        let mut unit = asked(ws, "s2", "Change x.txt in the library.");
        unit.files = vec![own("lib/x.txt")];
        let brief = brief_of(ws, &review(ws, &unit));
        assert!(!ran.exists());
        assert_eq!(brief["unit"]["files"], serde_json::json!([]));
        assert!(brief["limitations"].to_string().contains("settings may start a program"));
    });
}

#[test]
fn a_path_with_a_space_or_another_alphabet_keeps_its_name() {
    eval_bench(|ws| {
        let mut unit = asked(ws, "s1", "Write the notes.");
        write(ws, "né w/my notes.txt", "a line\n");
        unit.files = vec![own("né w/my notes.txt")];
        assert_eq!(files_of(ws, &review(ws, &unit)), ["né w/my notes.txt"]);
    });
}

#[test]
fn every_file_an_eval_keeps_is_on_record() {
    eval_bench(|ws| {
        let mut unit = asked(ws, "s1", "Change the README.");
        write(ws, "README.md", "changed\n");
        unit.files = vec![own("README.md")];
        settled(ws, &review(ws, &unit), true);
        assert_eq!(store::verify(ws).unwrap(), Vec::<Value>::new());
    });
}

// ---- asking for one -----------------------------------------------------------

#[test]
fn a_request_sent_again_returns_its_eval_and_another_is_refused() {
    eval_bench(|ws| {
        let mut unit = asked(ws, "s1", "Change the README.");
        write(ws, "README.md", "changed\n");
        unit.files = vec![own("README.md")];
        let id = try_review(ws, &unit, "req_1").unwrap();
        assert_eq!(try_review(ws, &unit, "req_1"), Ok(id.clone()), "the same request");
        assert_eq!(try_review(ws, &unit, "req_2"), Err("eval.already_open".into()));
        let more = Unit { messages: vec![message("Something else.")], ..unit.clone() };
        assert_eq!(try_review(ws, &more, "req_1"), Err("eval.request_conflict".into()));
        // A refused one leaves nothing behind.
        assert_eq!(std::fs::read_dir(ws.rf_dir().join("evals")).unwrap().count(), 1);
        settled(ws, &id, true);
        assert_eq!(try_review(ws, &unit, "req_1"), Ok(id.clone()));
        assert_ne!(try_review(ws, &unit, "req_2").unwrap(), id, "a new request reads it again");
    });
}

#[test]
fn a_teams_setting_opens_one_eval_of_a_revision() {
    eval_bench(|ws| {
        let mut item = Unit { kind: Kind::Item, ..asked(ws, "i1", "Write plan.txt.") };
        write(ws, "plan.txt", "A\n");
        item.files = vec![own("plan.txt")];
        let open = |item: &Unit| {
            let args = Open {
                unit: item,
                request: Request::Automatic,
                agents: None,
                deny: None,
                actor: json!({"kind": "policy", "id": "team"}),
            };
            str_of(&super::open(ws, &args, &|_| {}).unwrap(), "id")
        };
        let first = open(&item);
        item.cutoff = "2026-12-20T12:00:00.000Z".into();
        assert_eq!(open(&item), first, "the same result");
        settled(ws, &first, true);
        assert_eq!(open(&item), first);
        write(ws, "plan.txt", "B\n");
        // One the person asked for is that result's, though they stopped it.
        let theirs = try_review(ws, &item, "req_1").unwrap();
        assert_eq!(open(&item), theirs);
        let revision = str_of(&brief_of(ws, &theirs)["unit"], "revision");
        let person = json!({"kind": "human", "id": "local"});
        super::cancel(ws, &theirs, &revision, "not now", &person).unwrap();
        assert_eq!(open(&item), theirs, "a stopped one is not started again");
        assert_ne!(try_review(ws, &item, "req_2").unwrap(), theirs, "the person may");
    });
}

#[test]
fn opening_twice_at_once_opens_one() {
    eval_bench(|ws| {
        let mut unit = asked(ws, "s1", "Change the README.");
        write(ws, "README.md", "changed\n");
        unit.files = vec![own("README.md")];
        let (ws, unit) = (ws, &unit);
        let results: Vec<Result<String, String>> = std::thread::scope(|s| {
            let all: Vec<_> = (0..3)
                .map(|n| s.spawn(move || try_review(ws, unit, &format!("req_{n}"))))
                .collect();
            all.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1, "{results:?}");
        assert_eq!(std::fs::read_dir(ws.rf_dir().join("evals")).unwrap().count(), 1);
    });
}

#[test]
fn what_a_unit_gives_an_eval_to_read_is_counted_before_it_opens() {
    eval_bench(|ws| {
        commit(&ws.root, &[(".gitattributes", Some("gen/* linguist-generated\n"))], "marks");
        let mut unit = asked(ws, "s1", "Write one.txt.");
        unit.messages.push(message("And two.txt."));
        for path in ["one.txt", "two.txt", "gen/out.txt", "Cargo.lock"] {
            write(ws, path, "text\n");
            unit.files.push(own(path));
        }
        std::fs::write(ws.root.join("a.bin"), [0, 1]).unwrap();
        // It was never there, and is not now.
        unit.files.extend([own("a.bin"), own("never.txt")]);
        let now = |unit: &Unit| super::status(ws, unit).unwrap();
        let first = now(&unit);
        assert_eq!(first["to_read"], json!({"files": 2, "not_read": 3}));
        assert_eq!((&first["messages"], &first["decisions"]), (&json!(2), &json!(0)));

        let eval = review(ws, &unit);
        let opened = store::events(ws).unwrap().into_iter().find(|e| e["id"] == eval.as_str());
        assert_eq!(opened.unwrap()["data"]["files"], 2);
        settled(ws, &eval, true);
        let after = now(&unit);
        assert_eq!(after["to_read"], json!({"files": 0, "not_read": 0}));
        assert_eq!(after["messages"], 2, "it stands against all that was asked");
        write(ws, "two.txt", "other text\n");
        assert_eq!(now(&unit)["to_read"], json!({"files": 1, "not_read": 0}));
    });
}
