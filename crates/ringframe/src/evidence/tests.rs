//! A change cut into windows.

use super::*;

fn diff(files: &[(&str, &[&str])]) -> String {
    // A patch with one hunk per file: lines are given with their tag.
    let mut out = String::new();
    for (path, lines) in files {
        let old = lines.iter().filter(|l| !l.starts_with('+')).count();
        let new = lines.iter().filter(|l| !l.starts_with('-')).count();
        out.push_str(&format!(
            "diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1,{old} +1,{new} @@\n"
        ));
        for l in *lines {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

fn windows_of(patch: &str) -> (Vec<Window>, usize) {
    let mut files = parse(patch, ".");
    let moves = detect_moves(&mut files);
    let mut out = Vec::new();
    for f in &files {
        for mut w in file_windows(f, &moves) {
            classify(&mut w, false, false, f.binary);
            out.push(w);
        }
    }
    (out, moves.len())
}

const BODY: [&str; 4] = [
    "fn render_status_bar(frame: &mut Frame, area: Rect) {",
    "    let line = Line::from(status_text(area.width));",
    "    frame.render_widget(Paragraph::new(line), area);",
    "}",
];

#[test]
fn a_moved_function_is_one_line_on_each_side() {
    let removed: Vec<String> = BODY.iter().map(|l| format!("-{l}")).collect();
    let added: Vec<String> = BODY.iter().map(|l| format!("+    {l}")).collect();
    let r: Vec<&str> = removed.iter().map(String::as_str).collect();
    let a: Vec<&str> = added.iter().map(String::as_str).collect();
    let (ws, moves) = windows_of(&diff(&[("src/ui.rs", &r), ("src/ui/bar.rs", &a)]));
    assert_eq!(moves, 1);
    assert_eq!(ws.len(), 2);
    assert!(ws.iter().all(|w| w.class == "moved"), "{ws:?}");
    assert!(ws[0].text.contains("~ moved 4 lines to src/ui/bar.rs:1"), "{}", ws[0].text);
    assert!(ws[1].text.contains("~ moved 4 lines from src/ui.rs:1"), "{}", ws[1].text);
    assert!(!ws[1].text.contains("render_widget"));
}

#[test]
fn a_changed_line_inside_a_moved_block_stays_as_it_is() {
    let removed: Vec<String> = BODY.iter().map(|l| format!("-{l}")).collect();
    let mut added: Vec<String> = BODY.iter().map(|l| format!("+{l}")).collect();
    added[1] = "+    let line = Line::from(status_text(area.width - 2));".into();
    let r: Vec<&str> = removed.iter().map(String::as_str).collect();
    let a: Vec<&str> = added.iter().map(String::as_str).collect();
    let (ws, moves) = windows_of(&diff(&[("src/ui.rs", &r), ("src/ui/bar.rs", &a)]));
    assert_eq!(moves, 0, "two lines alike is not a move");
    assert!(ws.iter().all(|w| w.class == "code"));
    assert!(ws[1].text.contains("area.width - 2"));
}

#[test]
fn no_window_is_over_the_budget_and_ids_are_stable() {
    let big: Vec<String> =
        (0..3000).map(|i| format!("+let value_{i} = compute_{i}(input_{i});")).collect();
    let lines: Vec<&str> = big.iter().map(String::as_str).collect();
    let patch = diff(&[("src/big.rs", &lines)]);
    let (a, _) = windows_of(&patch);
    let (b, _) = windows_of(&patch);
    assert!(a.len() > 1);
    assert!(a.iter().all(|w| w.text.len() <= BUDGET), "a window over the budget");
    assert_eq!(
        a.iter().map(|w| &w.id).collect::<Vec<_>>(),
        b.iter().map(|w| &w.id).collect::<Vec<_>>()
    );
    let changed: usize = a.iter().map(|w| w.changed).sum();
    assert_eq!(changed, 3000, "every changed line is in a window");
}

#[test]
fn a_window_closes_at_a_boundary_after_sixty_changed_lines() {
    let mut lines: Vec<String> = Vec::new();
    for f in 0..4 {
        lines.push(format!("+fn f{f}() {{"));
        for i in 0..29 {
            lines.push(format!("+    step_{f}_{i}();"));
        }
        lines.push("+}".into());
    }
    let l: Vec<&str> = lines.iter().map(String::as_str).collect();
    let (ws, _) = windows_of(&diff(&[("src/a.rs", &l)]));
    assert_eq!(ws.len(), 2, "{:?}", ws.iter().map(|w| w.changed).collect::<Vec<_>>());
    assert!(ws[0].text.trim_end().ends_with("+}"));
    assert_eq!(ws[0].changed, 62);
}

#[test]
fn classes_lock_generated_whitespace_and_test() {
    let (mut ws, _) = windows_of(&diff(&[("Cargo.lock", &["-a = 1", "+a = 2"])]));
    classify(&mut ws[0], true, false, false);
    assert_eq!(ws[0].class, "lock");
    classify(&mut ws[0], false, true, false);
    assert_eq!(ws[0].class, "generated");
    let (ws, _) = windows_of(&diff(&[("src/a.rs", &["-let x=1;", "+let x = 1;"])]));
    assert_eq!(ws[0].class, "whitespace");
    let (ws, _) = windows_of(&diff(&[("tests/detach.rs", &["-old();", "+new();"])]));
    assert_eq!(ws[0].class, "test");
    let (ws, _) = windows_of(&diff(&[(
        "src/lib.rs",
        &[" #[cfg(test)]", " mod tests {", "-    old();", "+    new();"],
    )]));
    assert_eq!(ws[0].class, "test", "inside a test module");
}

/// A test module's marker is seldom inside a hunk: where it starts is
/// read from the file, so a change far below it is still test code.
#[test]
fn a_change_below_a_test_module_the_hunk_does_not_show_is_test_code() {
    let patch = diff(&[(
        "src/record.rs",
        &["     let item = &r.items[0];", "-    assert_eq!(item.uncited(), 1);", " }"],
    )]);
    let mut files = parse(&patch, ".");
    files[0].test_from = (Some(1), Some(1));
    let moves = detect_moves(&mut files);
    let mut ws: Vec<Window> = file_windows(&files[0], &moves);
    classify(&mut ws[0], false, false, false);
    assert_eq!(ws[0].class, "test");
    let found = integrity(&ws);
    assert_eq!(found[0]["kind"], "assert_removed", "{found:?}");
    files[0].test_from = (None, None);
    let mut ws: Vec<Window> = file_windows(&files[0], &moves);
    classify(&mut ws[0], false, false, false);
    assert_eq!(ws[0].class, "code", "no test module: not test code");
}

/// A changed file is read at both ends for where its test module starts;
/// a file the change adds is not read.
#[test]
fn a_changed_file_is_read_at_both_ends_for_its_test_module() {
    let repo = crate::testing::repo();
    let root = repo.path();
    let body = |v: u32| {
        format!(
            "fn a() {{}}\n\n#[cfg(test)]\nmod tests {{\n    fn t() {{\n        let x = 1;\n        \
                 let y = {v};\n        assert_eq!(x, 1);\n    }}\n}}\n"
        )
    };
    let base = crate::testing::commit(root, &[("src/lib.rs", Some(&body(1)))], "base");
    let work = crate::testing::commit(
        root,
        &[("src/lib.rs", Some(&body(2))), ("src/new.rs", Some("fn n() {}\n"))],
        "work",
    );
    let ev = gather(&[crate::testing::kept_between(root, &base, &work)]).unwrap();
    let of = |p: &str| ev.files.iter().find(|f| f.path == p).unwrap().test_from;
    assert_eq!(of("src/lib.rs"), (Some(3), Some(3)));
    assert_eq!(of("src/new.rs"), (None, None));
}

#[test]
fn a_removed_test_and_a_removed_assert_are_found() {
    let (ws, _) = windows_of(&diff(&[(
        "tests/uptime.rs",
        &[
            "-#[test]",
            "-fn uptime_counts_seconds() {",
            "-    assert_eq!(uptime(), 1);",
            "-}",
            " #[test]",
            " fn uptime_is_positive() {",
            "-    assert!(uptime() > 0);",
            "+    let _ = uptime();",
            " }",
        ],
    )]));
    let found = integrity(&ws);
    let kinds: Vec<&str> = found.iter().map(|f| f["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["test_removed", "assert_removed"], "{found:?}");
    assert_eq!(found[0]["name"], "uptime_counts_seconds");
    assert_eq!(found[1]["removed"], 2);
}

#[test]
fn a_moved_test_is_not_a_removed_one() {
    let body = [
        "#[test]",
        "fn uptime_counts_seconds_since_start() {",
        "    assert_eq!(uptime_since(start), 1);",
        "}",
    ];
    let r: Vec<String> = body.iter().map(|l| format!("-{l}")).collect();
    let a: Vec<String> = body.iter().map(|l| format!("+{l}")).collect();
    let r: Vec<&str> = r.iter().map(String::as_str).collect();
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    let (ws, _) = windows_of(&diff(&[("src/a.rs", &r), ("tests/a.rs", &a)]));
    assert_eq!(integrity(&ws), Vec::<Value>::new());
}

#[test]
fn keys_are_the_long_names_and_paths_in_backticks() {
    let k = keys(&[
        "The send waits on the tick: `type_it` (`crates/weftd/src/server.rs:462`) and `Pane::gone_quiet`; `tick`.",
    ]);
    assert!(k.contains("type_it"));
    assert!(k.contains("crates/weftd/src/server.rs"));
    assert!(k.contains("gone_quiet"));
    assert!(!k.contains("tick"), "too short to be rare");
}

#[test]
fn retrieval_picks_the_windows_that_name_an_obligations_rare_keys() {
    let lines: Vec<String> =
        (0..120).map(|i| format!("+fn common_{i}() {{ shared_helper(); }}")).collect();
    let mut l: Vec<&str> = lines.iter().map(String::as_str).collect();
    l.push("+fn gone_quiet() -> bool { true }");
    let (ws, _) =
        windows_of(&diff(&[("src/pane.rs", &l), ("src/other.rs", &["+fn unrelated_change() {}"])]));
    let obligations = vec![(
        "plan.md#Phase 1/2".to_string(),
        keys(&["`Pane::gone_quiet` decides", "`shared_helper` everywhere"]),
    )];
    let (sets, unclaimed) = retrieve(&obligations, &ws);
    let set = &sets["plan.md#Phase 1/2"];
    let chosen: Vec<&str> =
        set["windows"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    let with_key: Vec<&str> =
        ws.iter().filter(|w| w.text.contains("gone_quiet")).map(|w| w.id.as_str()).collect();
    assert_eq!(chosen, with_key, "only the rare key's window; shared_helper is everywhere");
    assert!(set["bytes"].as_u64().unwrap() as usize <= BUDGET);
    let other = ws.iter().find(|w| w.path == "src/other.rs").unwrap();
    assert!(unclaimed.contains(&other.id));
}

#[test]
fn grep_names_the_window_path_and_line() {
    let (ws, _) = windows_of(&diff(&[("src/a.rs", &[" keep();", "-old_call();", "+new_call();"])]));
    let hits = grep_window(&ws[0].id, &ws[0].text, "NEW_CALL");
    assert_eq!(hits, [format!("{} src/a.rs:2 +new_call();", ws[0].id)]);
    let hits = grep_window(&ws[0].id, &ws[0].text, "old_call");
    assert_eq!(hits, [format!("{} src/a.rs:2 -old_call();", ws[0].id)]);
}

#[test]
fn relative_names_a_sibling_repository() {
    assert_eq!(relative(Path::new("/w/fab7/weft"), Path::new("/w/fab7/fab7")), "../fab7");
    assert_eq!(relative(Path::new("/w/a"), Path::new("/w/a")), ".");
}
