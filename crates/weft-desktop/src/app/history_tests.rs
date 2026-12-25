//! History: what it lists, what a row opens, and the way back.

use std::path::PathBuf;

use serde_json::{Value, json};
use weft_core::sessions::{Row, State};
use weft_core::turns::Turn;
use weft_proto::{Call, Event};

use super::tests::{Wire, pumped, wired_app};
use super::waiting_tests::call_of;
use super::*;
use crate::action::{Focus, SheetAct, TreeAct};
use crate::gpui::Element;

fn weft() -> PathBuf {
    PathBuf::from("/work/weft")
}

fn reads(wire: &mut Wire, name: &str) -> (u64, Call) {
    call_of(wire, |c| matches!(c, Call::Read { what, .. } if what == name))
}

fn row(id: &str, title: &str, by: &str, decided: &str, found: &str) -> Value {
    let clean = found == "nothing found";
    json!({"id": id, "title": title, "by": by, "at": 1, "decided": decided,
           "found": found, "clean": clean})
}

/// History open on what the daemon lists.
fn opened() -> (tempfile::TempDir, WeftDesktopApp, Wire) {
    let (tmp, mut app, mut wire) = wired_app();
    wire.calls();
    app.dispatch(TreeAct::History(weft()));
    let (id, _) = reads(&mut wire, "past");
    let mut old = row("ask_3", "health endpoint", "codex", "rejected · broke something", "1 found");
    old["earlier"] = json!(true);
    let evals = [
        row("evl_3", "login redirect", "claude", "accepted", "nothing found"),
        row("evl_9", "Round · Nov 28", "game research", "no decision", "1 found"),
        old,
    ];
    wire.answer(id, json!({"evals": evals}));
    pumped(&mut app, |a| !a.store.clients[0].read.is_empty());
    (tmp, app, wire)
}

fn side(app: &WeftDesktopApp) -> Element {
    app.render().find_layer("sidebar History").expect("History in the tree's place").clone()
}

fn chosen(side: &Element, layer: &str) -> bool {
    let row = side.find_layer(layer).unwrap_or_else(|| panic!("no {layer}"));
    row.styles.iter().any(|(k, v)| k == "background" && v == palette::SELECTED_BG)
}

#[test]
fn history_lists_the_ended_sessions_and_the_evals() {
    let (_tmp, mut app, mut wire) = opened();
    let shown = side(&app).all_text();
    for said in [
        "‹ weft",
        "History",
        // One ended session carried, 14 earlier ones, three Evals.
        "18",
        "SESSIONS",
        "readme fix",
        "EVALS",
        "login redirect",
        "Round · Nov 28",
        "· game research",
        "rejected · broke something",
    ] {
        assert!(shown.contains(said), "{said} in {shown}");
    }
    assert!(!shown.contains("fix login"), "an agent that runs is in the tree: {shown}");

    let found = |app: &mut WeftDesktopApp, q: &str| {
        app.typing.search.set_text(q);
        side(app).all_text()
    };
    let by = found(&mut app, "broke");
    assert!(by.contains("health endpoint") && !by.contains("login redirect"), "{by}");
    let by = found(&mut app, "game research");
    assert!(by.contains("Round · Nov 28") && !by.contains("health endpoint"), "{by}");

    // The sessions are searched through the daemon, among them all.
    let none = found(&mut app, "zebra");
    app.pump();
    let (id, _) = reads(&mut wire, "sessions");
    assert!(!side(&app).all_text().contains("Nothing here"), "it searches still: {none}");
    wire.answer(id, json!({"rows": [], "total": 0, "next": null}));
    pumped(&mut app, |a| a.store.clients[0].earlier_found.as_ref().is_some_and(|f| !f.asking()));
    assert!(side(&app).all_text().contains("Nothing here matches zebra."));
}

#[test]
fn a_row_opens_beside_history_and_back_leaves_both() {
    let (_tmp, mut app, _wire) = opened();
    app.dispatch(TreeAct::SelectEval { project: weft(), eval: "evl_3".into() });
    assert!(
        matches!(app.places.page(), Some(ActiveSheet::EvalView { eval, .. }) if eval == "evl_3")
    );
    assert!(chosen(&side(&app), "row past login redirect"));

    app.dispatch(TreeAct::SelectWork { project: weft(), unit: "ask_3".into() });
    let shown = app.render().find_layer("sheet Unit").expect("the record").clone();
    assert!(shown.all_text().contains(words::word("unit.earlier")), "{}", shown.all_text());
    assert!(shown.find_layer("btn Close").is_none(), "it stands beside its row");
    assert!(chosen(&side(&app), "row past health endpoint"));
    assert!(!chosen(&side(&app), "row past login redirect"));

    app.dispatch(TreeAct::LeaveHistory);
    let tree = app.render();
    assert!(tree.find_layer("tree").is_some() && tree.find_layer("sheet Unit").is_none());
    // A sheet of another kind is not History's to close.
    app.dispatch(TreeAct::History(weft()));
    app.places.open(ActiveSheet::Updates);
    app.dispatch(TreeAct::LeaveHistory);
    assert_eq!(app.places.page(), Some(&ActiveSheet::Updates));
}

#[test]
fn an_ended_session_is_read_as_it_was_and_resumed() {
    let (_tmp, mut app, mut wire) = opened();
    app.dispatch(TreeAct::SelectAgent { project: weft(), session: "s4".into(), pane: None });
    let (id, call) = reads(&mut wire, "conversation");
    let of = matches!(&call, Call::Read { unit, pane: None, .. } if unit == "claude/s4");
    assert!(of, "by its own name: no pane holds it: {call:?}");
    let sheet =
        |app: &WeftDesktopApp| app.render().find_layer("sheet SessionDetail").unwrap().clone();
    assert!(sheet(&app).find_layer("loading").is_some(), "lines breathe while it is read");
    let said = json!({"id": "0.0", "kind": "person", "text": "Fix the readme", "at": 1});
    wire.answer(
        id,
        json!({"conversation": {"readable": true, "items": [said],
                           "before": "4-2", "after": "9-9"}}),
    );
    pumped(&mut app, |a| !a.store.conversations.is_empty());
    let shown = sheet(&app);
    for said in ["readme fix", "ended", "claude · ", "Fix the readme"] {
        assert!(shown.all_text().contains(said), "{said} in {}", shown.all_text());
    }
    assert_ne!(app.typing.focus, Focus::Message, "there is nothing to write in");
    // It stays while the machine goes on: no pane holds it, and none is needed.
    app.store.clients[0].opened = true;
    app.drop_gone_tabs();
    assert!(sheet(&app).all_text().contains("Fix the readme"));

    // The other ended one is read for itself, not shown the first's words.
    app.dispatch(TreeAct::SelectAgent { project: weft(), session: "old_0".into(), pane: None });
    let (_, call) = reads(&mut wire, "conversation");
    assert!(matches!(&call, Call::Read { unit, .. } if unit == "claude/old_0"), "{call:?}");
    assert!(!sheet(&app).all_text().contains("Fix the readme"));

    app.dispatch(TreeAct::SelectAgent { project: weft(), session: "s4".into(), pane: None });
    let resume = sheet(&app).find_layer("btn Resume").unwrap().action.clone().unwrap();
    app.dispatch(resume);
    call_of(&mut wire, |c| {
        matches!(c, Call::StartSession { harness, session: Some(s), .. }
            if harness == "claude" && s == "s4")
    });
    let shown = app.render();
    assert!(shown.find_layer("tree").is_some(), "it runs: it is in the tree");
}

/// A file an ended session named opens beside it, and in no other's page.
#[test]
fn an_ended_sessions_file_opens_beside_it() {
    let (_tmp, mut app, mut wire) = opened();
    app.dispatch(TreeAct::SelectAgent { project: weft(), session: "s4".into(), pane: None });
    let (id, _) = reads(&mut wire, "conversation");
    let file = json!({"path": "out/report.md", "kind": "markdown", "size": 5, "modified": 1});
    let said = json!({"id": "0.0", "kind": "agent", "text": "Wrote it.", "at": 1, "refs": [file]});
    wire.answer(id, json!({"conversation": {"readable": true, "items": [said]}}));
    pumped(&mut app, |a| !a.store.conversations.is_empty());
    let chip = app.render().find_layer("file").expect("its chip").action.clone().unwrap();
    app.dispatch(chip);
    if !cfg!(target_os = "macos") {
        assert_eq!(app.files.outside.len(), 1, "in the machine's own app");
        return;
    }
    let shown = app.render();
    let beside = shown.find_layer("page with file").expect("beside it");
    assert!(beside.find_layer("sheet SessionDetail").is_some());
    assert!(beside.find_layer("file page").is_some());

    app.dispatch(TreeAct::SelectAgent { project: weft(), session: "old_0".into(), pane: None });
    assert!(app.render().find_layer("page with file").is_none(), "it is not that one's");
}

/// A session that runs somewhere else is one writer's: it has no Resume.
#[test]
fn a_session_that_runs_elsewhere_is_read_and_not_resumed() {
    let (_tmp, mut app, _wire) = opened();
    app.store.clients[0].sessions.push(Row::of(
        "grok",
        "away",
        State::Running,
        Some(Turn::Working),
        9,
    ));
    app.dispatch(TreeAct::SelectAgent { project: weft(), session: "away".into(), pane: None });
    let shown = app.render().find_layer("sheet SessionDetail").unwrap().clone();
    assert!(shown.find_layer("btn Resume").is_none());
    assert!(shown.all_text().contains("grok"), "{}", shown.all_text());
}

/// `total` earlier sessions `old-<n>`, newest first, as the daemon answers
/// a page of them from row `from`; a search's finds are named for it.
pub(super) fn earlier_page(total: usize, from: usize, q: &str) -> Value {
    let end = (from + 50).min(total);
    let rows: Vec<Row> = (from..end)
        .map(|i| {
            let mut r = Row::of("codex", &format!("old-{i}"), State::Ended, None, 1_000 - i as i64);
            r.title = Some(format!("{q} {i}").trim().to_string());
            r
        })
        .collect();
    let next = (end < total).then(|| format!("codex/old-{}", end - 1));
    json!({"rows": rows, "total": total, "next": next})
}

/// The earlier sessions are listed 50 at a time, then those a search finds
/// among them all.
#[test]
fn earlier_sessions_are_read_a_page_at_a_time() {
    let (_tmp, mut app, mut wire) = opened();
    wire.event(Event::Agents { changed: vec![], gone: vec![], earlier: 120, zone: 0 });
    pumped(&mut app, |a| a.store.clients[0].earlier == 120);
    let (id, _) = reads(&mut wire, "sessions");
    wire.answer(id, earlier_page(120, 0, ""));
    pumped(&mut app, |a| a.store.clients[0].earlier_rows.rows.len() == 50);
    let more =
        |app: &WeftDesktopApp| side(app).find_layer("row earlier more").map(|m| m.all_text());
    assert_eq!(more(&app).as_deref(), Some("Show 50 more 50 of 120"));
    assert!(side(&app).find_layer("row past 49").is_some(), "the 50th listed");
    assert!(side(&app).find_layer("row past 50").is_none(), "not the 51st");
    for (from, left) in [(50, Some("Show 20 more 100 of 120")), (100, None)] {
        app.dispatch(TreeAct::MoreEarlier(weft()));
        let (id, call) = reads(&mut wire, "sessions");
        let after = format!("codex/old-{}", from - 1);
        assert!(matches!(&call, Call::Read { after: Some(a), .. } if *a == after), "{call:?}");
        wire.answer(id, earlier_page(120, from, ""));
        pumped(&mut app, |a| a.store.clients[0].earlier_rows.rows.len() == (from + 50).min(120));
        assert_eq!(more(&app).as_deref(), left);
    }

    app.typing.search.set_text("pane resize");
    app.pump();
    let (id, call) = reads(&mut wire, "sessions");
    let of = matches!(&call, Call::Read { after: None, q: Some(q), .. } if q == "pane resize");
    assert!(of, "{call:?}");
    app.pump();
    let again = |(_, c): &(u64, Call)| matches!(c, Call::Read { what, .. } if what == "sessions");
    assert!(!wire.calls().iter().any(again), "asked once for the same words");
    wire.answer(id, earlier_page(70, 0, "pane resize"));
    pumped(&mut app, |a| {
        a.store.clients[0].earlier_found.as_ref().is_some_and(|f| f.rows.len() == 50)
    });
    assert!(side(&app).find_layer("row past pane resize 0").is_some());
    assert_eq!(more(&app).as_deref(), Some("Show 20 more 50 of 70"));

    // Back at the tree nothing is searched among them.
    app.dispatch(TreeAct::LeaveHistory);
    app.typing.search.set_text("pane");
    app.pump();
    assert!(app.store.clients[0].earlier_found.is_none());
    assert!(!wire.calls().iter().any(again));
}

#[test]
fn a_read_that_failed_says_why_with_try_again() {
    let (_tmp, mut app, _wire) = opened();
    app.store.clients[0].earlier_rows.failed = Some("the index is busy".into());
    let failed = side(&app).find_layer("failed").expect("why").all_text();
    assert!(failed.contains("the index is busy"), "{failed}");
    assert!(side(&app).find_action(&TreeAct::EarlierAgain(weft()).into()).is_some());

    app.store.clients[0].read.clear();
    app.store.clients[0].refused.insert(Then::Past, "no record".into());
    let again = SheetAct::TryAgain { project: weft(), then: Then::Past };
    assert!(side(&app).find_action(&again.into()).is_some());
}
