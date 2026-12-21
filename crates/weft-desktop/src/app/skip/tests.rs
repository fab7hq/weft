//! Files an Eval should skip: the Eval dialog's findings and the line each
//! writes; and what an opened Eval counted and did not read, in its Details.

use serde_json::{Value, json};
use weft_core::skip::NotRead;
use weft_proto::Call;

use super::session_tests::{eval_asked, review, talking, with};
use super::tests::{pumped, wired_app};
use super::waiting_tests::call_of;
use super::*;
use crate::action::BarAct;
use crate::daemon::Then;
use crate::gpui::Element;

const EVIDENCE: &str = "research/papers/to-err-is-agentic/evidence/";

fn output() -> Value {
    json!({"kind": "untracked_bulk", "path": "output/", "files": 329,
           "fix": {"file": ".gitignore", "line": "/output/"}})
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

/// The Eval dialog lists what this work may not need read, each with its line
/// and a button named for the file it goes in; a nested repository has none.
/// Writing one reads the work again, and what is picked here stays.
#[test]
fn the_dialog_offers_the_lines_that_skip_files_and_counts_again() {
    let (_tmp, mut app, mut wire) = talking(with(json!({"eval": {"is": "check", "files": 3}})));
    let mut read = review();
    read["review"]["skip"] = json!([output(), evidence(), homepage()]);
    eval_asked(&mut app, &mut wire, Ok(read.clone()));
    app.dispatch(BarAct::EvalModel("haiku".into()));
    let dialog = |app: &WeftDesktopApp| app.render().find_layer("Eval dialog").unwrap().clone();
    let shown = dialog(&app);
    drawn(&shown);
    let skips = shown.find_layer("eval skip").expect("Skip?");
    let said = skips.all_text();
    assert!(said.contains("14,037 files it may not need to read"), "{said}");
    assert!(!said.contains("homepage/"), "never a nested repository");
    let finding = skips.find_layer("finding output/").unwrap();
    assert_eq!(finding.find_layer("line").unwrap().all_text(), "/output/");
    let other = skips.find_layer(&format!("finding {EVIDENCE}")).unwrap();
    assert!(other.find_layer("btn Add to .gitattributes").is_some());

    let add = finding.find_layer("btn Add to .gitignore").unwrap().action.clone().unwrap();
    app.dispatch(add.clone());
    let (id, call) = call_of(&mut wire, |c| matches!(c, Call::SkipAdd { .. }));
    assert_eq!(call, Call::SkipAdd { file: ".gitignore".into(), line: "/output/".into() });
    let shown = dialog(&app);
    let writing = shown.find_layer("finding output/").unwrap();
    assert!(writing.find_layer("breathing dot").is_some());
    wire.refuse(id, "read-only");
    pumped(&mut app, |a| a.clients[0].skip_refused.is_some());
    assert_eq!(dialog(&app).find_layer("skip refused").unwrap().all_text(), "read-only");

    app.dispatch(add);
    let (id, _) = call_of(&mut wire, |c| matches!(c, Call::SkipAdd { .. }));
    wire.answer(id, json!({"findings": []}));
    pumped(&mut app, |a| a.clients[0].owes(&Then::Review { unit: "session:s7".into() }));
    let (id, _) = call_of(&mut wire, |c| matches!(c, Call::Read { what, .. } if what == "review"));
    read["review"]["skip"] = json!([]);
    wire.answer(id, read);
    pumped(&mut app, |a| !a.clients[0].owes(&Then::Review { unit: "session:s7".into() }));
    let shown = dialog(&app);
    assert!(shown.find_layer("eval skip").is_none(), "nothing left to skip");
    assert!(shown.find_layer("skip refused").is_none());
    assert!(shown.all_text().contains("Haiku 5.5"), "what is picked stays");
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
