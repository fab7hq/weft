//! Units of a change, their links and what they show.

use super::*;
use crate::evidence::gather;
use crate::testing::{commit, kept_between, repo};

fn units_between(root: &std::path::Path, anchor: &str, subject: &str) -> Vec<Unit> {
    units(&gather(&[kept_between(root, anchor, subject)]).unwrap())
}

#[test]
fn a_function_added_and_called_elsewhere_is_a_uses_edge_and_a_test_calling_it_tests() {
    let dir = repo();
    let a = commit(
        dir.path(),
        &[
            ("src/lib.rs", Some(LIB)),
            ("src/main.rs", Some("fn main() {\n    run();\n}\n")),
            ("tests/it.rs", Some("#[test]\nfn works() {\n    assert!(true);\n}\n")),
        ],
        "a",
    );
    let b = commit(
        dir.path(),
        &[
            (
                "src/lib.rs",
                Some(&format!("{LIB}\npub fn tell_the_person(n: u32) -> u32 {{\n    n + 1\n}}\n")),
            ),
            ("src/main.rs", Some("fn main() {\n    run();\n    tell_the_person(2);\n}\n")),
            (
                "tests/it.rs",
                Some("#[test]\nfn works() {\n    assert_eq!(lib::tell_the_person(1), 2);\n}\n"),
            ),
        ],
        "b",
    );
    let us = units_between(dir.path(), &a, &b);
    let es = hints(&us);
    let got: Vec<(&str, &str, &str)> =
        es.iter().map(|e| (e.kind, e.to.split('#').next().unwrap(), e.via.as_str())).collect();
    assert!(got.contains(&("uses", "src/main.rs", "tell_the_person")), "{got:?}");
    assert!(got.contains(&("tests", "tests/it.rs", "tell_the_person")), "{got:?}");
    assert!(es.iter().all(|e| e.from.starts_with("src/lib.rs#")), "{es:?}");
}

fn ob(id: &str, ask: &str, text: &str, done: &str) -> crate::documents::Obligation {
    crate::documents::Obligation {
        id: id.into(),
        document: "d_x".into(),
        part: "Phase 1".into(),
        row: id.rsplit('/').next().unwrap().into(),
        text: text.into(),
        done_when: done.into(),
        line: 1,
        ask_id: ask.into(),
        as_built: String::new(),
    }
}

fn unit(path: &str, lines: &[&str]) -> Unit {
    Unit {
        key: format!("{path}#<top>"),
        repo: ".".into(),
        path: path.into(),
        item: "<top>".into(),
        hash: String::new(),
        also: vec![],
        windows: vec![],
        bytes: 100,
        class: "code".into(),
        lines: lines.iter().map(|l| (b'+', l.to_string())).collect(),
    }
}

#[test]
fn sentences_get_their_kinds_and_the_scope_sentence_is_no_requirement() {
    let prompts = vec![(
        "session:s1".to_string(),
        "/goal Build Phase 1 of plans/app/plan.md: steps 1 to 3. \
                 Commit as the owner with no co-author, messages describing the change only. \
                 Repositories: this workspace and ../fab7. \
                 Keep keys, words on screen and file locations as they are. \
                 The status bar shows the pane's harness and its model name."
            .to_string(),
    )];
    let obs = vec![ob(
        "plans/app/plan.md#Phase 1/1",
        "session:s1",
        "Add `uptime_seconds`.",
        "A test calls it.",
    )];
    let (reqs, _) = requirements(&prompts, &obs);
    let kind = |start: &str| reqs.iter().find(|r| r.text.starts_with(start)).map(|r| r.kind);
    assert_eq!(kind("Add `uptime_seconds`"), Some("local"));
    assert_eq!(kind("Commit as the owner"), Some("process"));
    assert_eq!(kind("Repositories:"), Some("scope"));
    assert_eq!(kind("Keep keys"), Some("cross"));
    assert_eq!(kind("The status bar"), Some("local"));
    assert!(kind("Build Phase 1").is_none(), "the scope sentence is not a requirement");
}

#[test]
fn a_step_naming_a_file_links_to_it_and_a_long_step_does_not_win_on_length() {
    let obs = vec![
        ob(
            "p.md#Phase 1/1",
            "a",
            "**Big files split**: `app.rs` into input and notices.",
            "Each file is smaller.",
        ),
        ob(
            "p.md#Phase 1/2",
            "a",
            "Rename `render_status_bar` to `draw_status`.",
            "No `render_status_bar` left.",
        ),
        ob(
            "p.md#Phase 1/3",
            "a",
            "Rewrite the whole status area: `render_status_bar`, the colours, the spacing, the \
                 borders, the alignment, the truncation, the tooltips, the clock, the counters, the \
                 badges, the icons, the margins and the padding of every widget.",
            "Everything looks right.",
        ),
    ];
    let (reqs, names) = requirements(&[], &obs);
    // Enough unrelated units for names to be rare, as in real work.
    let filler: Vec<Unit> = (0..30)
        .map(|i| {
            unit(
                &format!("crates/core/src/f{i}.rs"),
                &[&format!("fn helper_{i}(value_{i}: u32) {{}}")],
            )
        })
        .collect();
    let mut units = vec![
        unit("crates/tui/src/app.rs", &["fn handle_input(key: Key) {}"]),
        unit(
            "crates/tui/src/bar.rs",
            &["pub fn draw_status(frame: &mut Frame) {", "    // was render_status_bar"],
        ),
        unit("crates/tui/src/other.rs", &["fn unrelated() {}", "fn more_unrelated() {}"]),
    ];
    units.extend(filler);
    let ls = links(&reqs, &names, &units);
    let home = |path: &str| {
        ls.homes.iter().find(|l| l.unit.starts_with(path)).map(|l| l.requirement.as_str())
    };
    assert_eq!(home("crates/tui/src/app.rs"), Some("p.md#Phase 1/1"), "{:?}", ls.homes);
    assert_eq!(
        home("crates/tui/src/bar.rs"),
        Some("p.md#Phase 1/2"),
        "the short step, not the long one"
    );
    assert_eq!(home("crates/tui/src/other.rs"), None, "no shared code name, no link");
    assert!(ls.evidence["p.md#Phase 1/1"][0].via.contains(&"path"));
}

#[test]
fn each_finding_on_a_fixture_made_for_it() {
    let dir = repo();
    let test_file = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn counts() {\n        let n = 3;\n        \
                         assert_eq!(n, 3);\n        assert!(n > 0);\n    }\n}\n";
    let anchor =
        commit(dir.path(), &[("src/lib.rs", Some(LIB)), ("src/check.rs", Some(test_file))], "base");
    let b = commit(
        dir.path(),
        &[
            (
                "src/lib.rs",
                Some(&format!("{LIB}\npub fn stray() {{\n    dbg!(1);\n    // TODO remove\n}}\n")),
            ),
            ("src/check.rs", Some(&test_file.replace("        assert_eq!(n, 3);\n", ""))),
            ("scratch_notes.txt", Some("zzz\n")),
        ],
        "Follow-up work",
    );
    let ev = gather(&[kept_between(dir.path(), &anchor, &b)]).unwrap();
    let us = units(&ev);
    let obs = vec![
        ob("p.md#Phase 1/2", "x", "Document it in `docs/guide.md`.", "The guide says so."),
        ob("p.md#Phase 1/3", "x", "Make the zebra gallop.", "It gallops."),
    ];
    let (reqs, names) = requirements(&[], &obs);
    let ls = links(&reqs, &names, &us);
    let fs = findings(&ev, &us, &reqs, &ls);
    let kinds = |k: &str| fs.iter().filter(|f| f.kind == k).collect::<Vec<_>>();
    assert!(kinds("untouched_path").iter().any(|f| f.requirements == ["p.md#Phase 1/2"]), "{fs:?}");
    assert!(kinds("no_link").iter().any(|f| f.requirements == ["p.md#Phase 1/3"]), "{fs:?}");
    let sc = kinds("scaffolding");
    assert!(sc.iter().any(|f| f.detail.contains("dbg!") && f.detail.contains("TODO")), "{sc:?}");
    assert!(sc.iter().any(|f| f.detail.contains("scratch_notes.txt")), "{sc:?}");
    assert!(
        kinds("unlinked")
            .iter()
            .any(|f| f.units.iter().any(|u| u.starts_with("scratch_notes.txt"))),
        "{fs:?}"
    );
    let ti = kinds("test_integrity");
    assert!(
        ti.iter().any(|f| f.detail.contains("assert_eq!(n, 3)") && !f.units.is_empty()),
        "{ti:?}"
    );
}

#[test]
fn a_second_eval_marks_what_it_already_judged_and_what_changed_again() {
    use crate::testing::{asked, eval_bench, review, works};
    let plan = "## Phase 1\n\n| # | Step | Done when |\n| --- | --- | --- |\n\
                    | 1 | Add `uptime_seconds` to the server. | A test calls `uptime_seconds`. |\n\
                    | 2 | Add `notes_line` for the notes. | `notes_line` returns a line. |\n";
    eval_bench(|ws| {
        commit(&ws.root, &[("plans/plan.md", Some(plan))], "plan");
        let mut unit = asked(ws, "s1", "Build Phase 1 of plans/plan.md, steps 1 to 2.");
        let uptime =
            "pub fn uptime_seconds() -> u64 {\n    let started = 1;\n    started * 60\n}\n";
        let notes =
            "pub fn notes_line() -> String {\n    let line = \"up\";\n    line.to_string()\n}\n";
        // Enough other code for names to be rare, as in real work.
        let mut files: Vec<(String, String)> = (0..30)
            .map(|i| {
                (
                    format!("src/f{i}.rs"),
                    format!("pub fn helper_{i}(value_{i}: u32) -> u32 {{\n    value_{i}\n}}\n"),
                )
            })
            .collect();
        files.push(("src/uptime.rs".into(), uptime.into()));
        files.push(("src/notes.rs".into(), notes.into()));
        let refs: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
        works(ws, &mut unit, &refs);
        let first = review(ws, &unit);
        crate::evaluate::void_eval(ws, &first, "not now", None).unwrap();
        commit(
            &ws.root,
            &[("src/uptime.rs", Some(&uptime.replace("started * 60", "started * 3600")))],
            "more",
        );
        let e = review(ws, &unit);
        let doc: Value = serde_json::from_slice(
            &std::fs::read(ws.rf_dir().join(format!("evals/{e}/changes.json"))).unwrap(),
        )
        .unwrap();
        let r = &doc["reuse"];
        assert_eq!(r["previous"], first.as_str(), "{r}");
        let has = |k: &str, prefix: &str| {
            r[k].as_array().unwrap().iter().any(|v| v.as_str().unwrap().starts_with(prefix))
        };
        assert!(has("unchanged", "src/notes.rs#"), "{r}");
        assert!(has("changed_again", "src/uptime.rs#"), "{r}");
        assert!(!has("changed_again", "src/notes.rs#"), "{r}");
        assert_eq!(r["stale_requirements"], json!(["plans/plan.md#Phase 1/1"]), "{r}");
        assert!(
            doc["units"]
                .as_array()
                .unwrap()
                .iter()
                .any(|u| u["key"].as_str().unwrap().contains("uptime_seconds"))
        );
    });
}

const LIB: &str = "pub fn alpha() -> u32 {\n    let a = 1;\n    let b = 2;\n    a + b\n}\n\n\
        pub fn beta() -> u32 {\n    let c = 3;\n    let d = 4;\n    c * d\n}\n";

#[test]
fn a_hunk_in_a_rust_function_names_it_and_an_unknown_extension_is_top() {
    let dir = repo();
    let a = commit(
        dir.path(),
        &[("src/lib.rs", Some(LIB)), ("notes.xyz", Some("one\ntwo\nthree\n"))],
        "a",
    );
    let b = commit(
        dir.path(),
        &[
            ("src/lib.rs", Some(&LIB.replace("let b = 2;", "let b = 20;"))),
            ("notes.xyz", Some("one\n2\nthree\n")),
        ],
        "b",
    );
    let us = units_between(dir.path(), &a, &b);
    let keys: Vec<&str> = us.iter().map(|u| u.key.as_str()).collect();
    assert!(keys.contains(&"src/lib.rs#pub fn alpha() -> u32 {"), "{keys:?}");
    assert!(keys.contains(&"notes.xyz#<top>"), "{keys:?}");
}

#[test]
fn a_toml_change_names_its_table() {
    let dir = repo();
    let before = "[roles]\nintent = 1\ncoverage = 2\n\n[eval]\nparallel = 8\n";
    let a = commit(dir.path(), &[("c.toml", Some(before))], "a");
    let b = commit(dir.path(), &[("c.toml", Some(&before.replace("= 8", "= 3")))], "b");
    let keys: Vec<String> = units_between(dir.path(), &a, &b).into_iter().map(|u| u.key).collect();
    assert_eq!(keys, ["c.toml#[eval]"]);
}

#[test]
fn hunks_in_one_function_are_one_unit_and_in_two_functions_two() {
    let dir = repo();
    let long = format!(
        "pub fn alpha() -> u32 {{\n{}    0\n}}\n\npub fn beta() -> u32 {{\n    1\n}}\n",
        (0..20).map(|i| format!("    let v{i} = {i};\n")).collect::<String>()
    );
    let a = commit(dir.path(), &[("src/lib.rs", Some(&long))], "a");
    let changed = long
        .replace("let v2 = 2;", "let v2 = 200;")
        .replace("let v17 = 17;", "let v17 = 1700;")
        .replace("    1\n}", "    10\n}");
    let b = commit(dir.path(), &[("src/lib.rs", Some(&changed))], "b");
    let us = units_between(dir.path(), &a, &b);
    let alpha: Vec<&Unit> = us.iter().filter(|u| u.item.contains("alpha")).collect();
    assert_eq!(
        alpha.len(),
        1,
        "two hunks in alpha are one unit: {:?}",
        us.iter().map(|u| &u.key).collect::<Vec<_>>()
    );
    assert_eq!(alpha[0].lines.len(), 4, "both hunks' lines");
    assert!(us.iter().any(|u| u.item.contains("beta")), "beta is its own unit");
}

#[test]
fn a_moved_function_and_its_origin_are_one_unit_and_a_shift_keeps_the_hash() {
    let dir = repo();
    let body = "pub fn render_status_bar(frame: &mut Frame, area: Rect) {\n    \
            let line = Line::from(status_text(area.width));\n    \
            frame.render_widget(Paragraph::new(line), area);\n    frame.flush();\n}\n";
    let a = commit(
        dir.path(),
        &[
            ("src/ui.rs", Some(&format!("pub fn keep() {{}}\n\n{body}"))),
            ("src/bar.rs", Some("pub fn other() {}\n")),
        ],
        "a",
    );
    let b = commit(
        dir.path(),
        &[
            ("src/ui.rs", Some("pub fn keep() {}\n")),
            ("src/bar.rs", Some(&format!("pub fn other() {{}}\n\n{body}"))),
        ],
        "b",
    );
    let us = units_between(dir.path(), &a, &b);
    let moved: Vec<&Unit> = us.iter().filter(|u| !u.also.is_empty()).collect();
    assert_eq!(moved.len(), 1, "{:?}", us.iter().map(|u| (&u.key, &u.also)).collect::<Vec<_>>());
    assert!(moved[0].path.ends_with("bar.rs"), "named where the code is now: {}", moved[0].key);
    assert!(moved[0].also[0].starts_with("src/ui.rs#"), "{:?}", moved[0].also);

    // The same edit, three lines lower: key and hash stay.
    let dir2 = repo();
    let pad = "pub fn pad0() {}\npub fn pad1() {}\npub fn pad2() {}\n";
    let a2 = commit(dir2.path(), &[("src/lib.rs", Some(&format!("{pad}{LIB}")))], "a");
    let b2 = commit(
        dir2.path(),
        &[("src/lib.rs", Some(&format!("{pad}{}", LIB.replace("let b = 2;", "let b = 20;"))))],
        "b",
    );
    let a1 = commit(dir.path(), &[("src/lib.rs", Some(LIB))], "c");
    let b1 =
        commit(dir.path(), &[("src/lib.rs", Some(&LIB.replace("let b = 2;", "let b = 20;")))], "d");
    let one = units_between(dir.path(), &a1, &b1);
    let two = units_between(dir2.path(), &a2, &b2);
    let pick = |us: &[Unit]| {
        us.iter().find(|u| u.item.contains("alpha")).map(|u| (u.key.clone(), u.hash.clone()))
    };
    assert_eq!(pick(&one), pick(&two));
    assert!(pick(&one).is_some());
}
