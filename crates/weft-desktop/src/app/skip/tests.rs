//! Files an Eval should skip: the Eval dialog's findings and the line each
//! writes, a project's settings with Check again, and what an opened Eval
//! counted and did not read, in its Details.

use serde_json::{Value, json};
use weft_core::skip::NotRead;
use weft_proto::{Call, Event};

use super::tests::{pumped, wired_app};
use super::waiting_tests::{call_of, weft};
use super::*;
use crate::action::{SheetAct, TreeAct};
use crate::gpui::Element;

const EVIDENCE: &str = "research/papers/to-err-is-agentic/evidence/";

fn output(added: bool) -> Value {
    let mut f = json!({"kind": "untracked_bulk", "path": "output/", "files": 329,
                       "fix": {"file": ".gitignore", "line": "/output/"}});
    if added {
        f["added"] = json!(true);
    }
    f
}

fn evidence() -> Value {
    json!({"kind": "data_bulk", "path": EVIDENCE, "files": 13_708,
           "kinds_of_files": [["json", 13_708]],
           "fix": {"file": ".gitattributes",
                   "line": "research/papers/*/evidence/** linguist-generated=true"}})
}

fn homepage() -> Value {
    json!({"kind": "sub_repo", "path": "homepage/", "files": 12, "commits": 3})
}

/// Every element of a tree, depth first.
fn every(el: &Element) -> Vec<&Element> {
    let mut out = vec![el];
    for c in &el.children {
        out.extend(every(c));
    }
    out
}

fn style<'a>(el: &'a Element, k: &str) -> Option<&'a str> {
    el.styles.iter().find(|(ek, _)| ek == k).map(|(_, v)| v.as_str())
}

/// Text that never runs past its box: one line, cut with an ellipsis.
fn cut(el: &Element) -> bool {
    style(el, "white-space") == Some("nowrap")
        && style(el, "text-overflow") == Some("ellipsis")
        && style(el, "min-width") == Some("0")
}

/// Every style is one the window draws, and every corner one of the two.
fn drawn(screen: &Element) {
    let radii = [format!("{}px", palette::RADIUS_CONTROL), format!("{}px", palette::RADIUS_PANEL)];
    for el in every(screen) {
        for (k, v) in &el.styles {
            assert!(crate::window::STYLES.contains(&k.as_str()), "{:?} uses {k}", el.layer_name);
            assert!(k != "border-radius" || radii.contains(v), "{:?} rounds by {v}", el.layer_name);
        }
    }
}

/// A project's settings list the files an Eval should skip, each with its
/// line and button, never a nested repository; Check again looks again,
/// and with none left they say every file to skip is already ignored.
#[test]
fn a_projects_settings_list_the_files_to_skip_and_check_again() {
    let (_tmp, mut app, mut wire) = wired_app();
    let media = json!({"kind": "committed_media", "path": "marketing/weft/assets/final/",
                       "files": 24, "fix": {"file": ".gitattributes",
                       "line": "marketing/weft/assets/final/** linguist-generated=true"}});
    let built = json!({"kind": "committed_build", "path": "web/dist/", "files": 7,
                       "fix": {"file": ".gitattributes", "line": "web/dist/** linguist-generated=true"}});
    let dump = json!({"kind": "large_text", "path": "data/dump.sql", "files": 1,
                      "bytes": 48_000_000,
                      "fix": {"file": ".gitattributes", "line": "data/dump.sql linguist-generated=true"}});
    let findings = vec![output(false), evidence(), media, built, dump, homepage()];
    wire.event(Event::Skip { findings: serde_json::from_value(json!(findings)).unwrap() });
    pumped(&mut app, |a| !a.clients[0].skip.is_empty());
    app.dispatch(TreeAct::OpenProjectSettings(weft()));
    let sheet =
        |app: &WeftDesktopApp| app.render().find_layer("sheet Project settings").unwrap().clone();
    let s = sheet(&app);
    let section = s.find_layer("files to skip").expect("the section");
    drawn(section);
    let head = section.find_layer("skip head").unwrap().all_text();
    assert_eq!(head, "FILES AN EVAL SHOULD SKIP Check again");
    let said: Vec<String> = every(section)
        .iter()
        .filter(|e| e.layer_name.as_deref() == Some("finding said"))
        .map(|e| e.all_text())
        .collect();
    assert_eq!(
        said,
        [
            "output/ — 329 files Git does not track".to_string(),
            format!("{EVIDENCE} — 13,708 data files (json)"),
            "marketing/weft/assets/final/ — 24 images and videos".into(),
            "web/dist/ — 7 files a build wrote".into(),
            "data/dump.sql — 48 MB of text".into(),
        ],
        "never a nested repository"
    );
    let buttons = every(section)
        .iter()
        .filter_map(|e| e.layer_name.clone())
        .filter(|l| l.starts_with("btn "))
        .collect::<Vec<_>>();
    assert_eq!(buttons.len(), 5);
    assert_eq!(buttons[0], "btn Add to .gitignore");
    assert!(buttons[1..].iter().all(|b| b == "btn Mark as generated"), "{buttons:?}");
    assert!(section.find_layer("skip none").is_none());

    // Its button writes its line.
    app.dispatch(SheetAct::SkipAdd {
        project: weft(),
        file: ".gitignore".into(),
        line: "/output/".into(),
    });
    let (id, call) = call_of(&mut wire, |c| matches!(c, Call::SkipAdd { .. }));
    assert_eq!(call, Call::SkipAdd { file: ".gitignore".into(), line: "/output/".into() });
    let rest: Vec<Value> = vec![evidence()];
    wire.answer(id, json!({"findings": rest}));
    pumped(&mut app, |a| a.clients[0].skip.len() == 1);
    assert!(sheet(&app).find_layer("finding output/").is_none(), "gone once written");

    // Check again: it breathes until the check answers, then none is left.
    let again = sheet(&app).find_layer("check again").unwrap().action.clone().unwrap();
    assert_eq!(again, SheetAct::SkipCheck(weft()).into());
    app.dispatch(again);
    let (id, call) = call_of(&mut wire, |c| matches!(c, Call::SkipCheck | Call::SkipAdd { .. }));
    assert_eq!(call, Call::SkipCheck);
    assert!(sheet(&app).find_layer("files to skip").unwrap().find_layer("breathing dot").is_some());
    wire.answer(id, json!({"findings": []}));
    pumped(&mut app, |a| a.clients[0].skip.is_empty());
    let s = sheet(&app);
    let section = s.find_layer("files to skip").unwrap();
    assert!(section.find_layer("breathing dot").is_none());
    let none = section.find_layer("skip none").expect("the empty state").all_text();
    assert_eq!(none, format!("✓ {}", words::word("skip.none")));
    assert!(every(section).iter().all(|e| e.layer_name.as_deref() != Some("finding said")));
    drawn(section);
}

/// An Eval's Details list what its readers counted and did not read, by
/// kind and folder, and how many files that is; one that read every file
/// says nothing of it.
#[test]
fn an_evals_details_say_what_it_did_not_read_by_kind_and_folder() {
    let (_tmp, mut app, mut wire) = wired_app();
    super::tests::open_view(&mut app, &mut wire, &super::tests::an_eval_view());
    let group = |kind: &str, folder: &str, files: usize| NotRead {
        kind: kind.into(),
        folder: folder.into(),
        files,
    };
    let e = app.clients[0].work.record.evals.iter_mut().find(|e| e.id == "evl_3").unwrap();
    e.not_read = vec![
        group("generated", EVIDENCE, 13_708),
        group("binary", "marketing/weft/assets/final/", 15),
        group("binary", "assets/", 2),
        group("binary", "logo.png", 1),
        group("binary", "icon.png", 1),
        group("lock", "weft/Cargo.lock", 1),
        group("lock", "weft-app/package-lock.json", 1),
        group("vendored", "third_party/", 4),
        group("vendored", "vendor/", 2),
    ];
    let sheet = app.render().find_layer("sheet EvalView").unwrap().clone();
    let section = sheet.find_layer("not read").expect("Not read");
    drawn(section);
    assert_eq!(
        section.find_layer("not read head").unwrap().all_text(),
        "Not read · 13,735 files counted"
    );
    let rows: Vec<String> = section.children[1..].iter().map(Element::all_text).collect();
    assert_eq!(
        rows,
        [
            format!("13,708 generated {EVIDENCE}"),
            "6 vendored third_party/ and 1 other folder".into(),
            "19 binary marketing/weft/assets/final/ and 3 other folders".into(),
            "2 lock weft/Cargo.lock · weft-app/package-lock.json".into(),
        ]
    );
    assert!(!section.all_text().contains("ignored"), "what is ignored is not counted");
    let path = every(section.children.last().unwrap())
        .into_iter()
        .find(|e| e.text.as_deref() == Some("weft/Cargo.lock · weft-app/package-lock.json"))
        .unwrap();
    assert!(cut(path), "a long path ends in an ellipsis");

    // One file.
    let e = app.clients[0].work.record.evals.iter_mut().find(|e| e.id == "evl_3").unwrap();
    e.not_read = vec![group("lock", "Cargo.lock", 1)];
    let sheet = app.render().find_layer("sheet EvalView").unwrap().clone();
    let head = sheet.find_layer("not read head").unwrap().all_text();
    assert_eq!(
        head,
        format!("{} · {}", words::word("not_read.title"), words::word("not_read.counted_one"))
    );
    // Every file read: nothing said.
    let e = app.clients[0].work.record.evals.iter_mut().find(|e| e.id == "evl_3").unwrap();
    e.not_read.clear();
    assert!(app.render().find_layer("not read").is_none());
}

/// A project's settings read the person's decisions each time they open,
/// and list them under its settings, before the files to skip: each with its
/// answer, day and files, a stale one with what changed and its tag. With
/// none, or none read, there is no section.
#[test]
fn a_projects_settings_list_your_decisions() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.dispatch(TreeAct::OpenProjectSettings(weft()));
    let (id, _) = call_of(&mut wire, |c| matches!(c, Call::Decisions));
    let sheet =
        |app: &WeftDesktopApp| app.render().find_layer("sheet Project settings").unwrap().clone();
    assert!(sheet(&app).find_layer("your decisions").is_none(), "nothing until it is read");
    let view = json!({"decisions": [
        {"id": "sel_2/d1", "behaviour": "The sign-in button is off while it sends.",
         "answer": "wanted", "date": "2026-11-10T10:00:00Z", "stale": false,
         "pins": [{"repo": ".", "path": "src/login.rs"}]},
        {"id": "sel_1/d1", "behaviour": "Emails are written to the server log.",
         "answer": "not_wanted", "date": "2026-11-03T09:00:00Z", "stale": false,
         "pins": [{"repo": ".", "path": "src/log.rs"}, {"repo": ".", "path": "AGENTS.md"}]},
        {"id": "sel_1/d2", "behaviour": "A session ends after 1 hour without activity.",
         "answer": "wanted", "date": "2026-11-03T08:00:00Z", "stale": true,
         "changed": ["src/session.rs"], "pins": [{"repo": ".", "path": "src/session.rs"}]},
    ]});
    let decisions = weft_core::decisions::of_view(&view);
    wire.answer(id, serde_json::to_value(&decisions).unwrap());
    pumped(&mut app, |a| a.clients[0].read.contains_key(&crate::daemon::Then::Decisions));

    let s = sheet(&app);
    let section = s.find_layer("your decisions").expect("the section");
    drawn(section);
    assert_eq!(
        section.find_layer("decisions head").unwrap().all_text(),
        "YOUR DECISIONS 3 · 1 to ask again"
    );
    let rows: Vec<String> = section
        .children
        .iter()
        .filter(|c| c.layer_name.as_deref().is_some_and(|l| l.starts_with("a decision")))
        .map(Element::all_text)
        .collect();
    assert_eq!(
        rows,
        [
            "The sign-in button is off while it sends. Wanted · 10 Nov · src/login.rs",
            "Emails are written to the server log. Not wanted · 3 Nov · src/log.rs, AGENTS.md",
            "A session ends after 1 hour without activity. Wanted · 3 Nov · src/session.rs has \
             changed since; the next Eval that touches it asks again changed since",
        ]
    );
    let stale = section.find_layer("a decision gone stale").unwrap();
    assert_eq!(stale.find_layer("decision changed").unwrap().all_text(), "changed since");
    let said = stale.find_layer("decision said").unwrap();
    let text = said.text.clone().unwrap();
    let mono: Vec<&str> =
        said.runs.iter().filter(|(_, r)| r.mono).map(|(r, _)| &text[r.clone()]).collect();
    assert_eq!(mono, ["src/session.rs"], "a file is set as a path is");
    assert_eq!(
        section.children.iter().filter(|c| c.find_layer("decision changed").is_some()).count(),
        1,
        "only the stale one is tagged"
    );
    assert!(every(section).iter().all(|e| e.action.is_none()), "nothing is pressable");
    // Under the project's settings, before the files to skip.
    let text = s.all_text();
    let at = |t: &str| text.find(t).unwrap_or_else(|| panic!("{t} in {text}"));
    assert!(at(words::word("desktop.project.add")) < at("YOUR DECISIONS"), "{text}");
    assert!(at("YOUR DECISIONS") < at(words::word("skip.title")), "{text}");

    // Opened again, it is read again; none decided, no section.
    app.dispatch(SheetAct::Close);
    app.dispatch(TreeAct::OpenProjectSettings(weft()));
    let (id, _) = call_of(&mut wire, |c| matches!(c, Call::Decisions));
    wire.answer(id, serde_json::to_value(weft_core::decisions::of_view(&json!({}))).unwrap());
    pumped(&mut app, |a| a.clients[0].read.contains_key(&crate::daemon::Then::Decisions));
    assert!(sheet(&app).find_layer("your decisions").is_none());
    assert!(sheet(&app).find_layer("files to skip").is_some());
}
