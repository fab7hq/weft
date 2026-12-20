//! Every wait says so: while an answer is owed the window shows the
//! working or loading state with its words, and a failure keeps its reason
//! until the person acts.

use std::path::PathBuf;

use serde_json::json;
use weft_core::onboarding::{Row as SetupRow, State as SetupState, View as SetupView};
use weft_core::turns::Turn;
use weft_proto::{Call, Event};

use super::tests::{Wire, pumped, start, wired_app};
use super::*;
use crate::action::{Answer, BarAct, PaneAct, SheetAct, TreeAct};
use crate::gpui::Element;

pub(super) fn weft() -> PathBuf {
    PathBuf::from("/work/weft")
}

/// The bar while something works, with what it says.
pub(super) fn working_bar(app: &WeftDesktopApp) -> Option<String> {
    app.render().find_layer("working bar").map(Element::all_text)
}

/// The next call the desktop writes that `pick` picks; those before it are
/// passed over.
pub(super) fn call_of(wire: &mut Wire, pick: impl Fn(&Call) -> bool) -> (u64, Call) {
    loop {
        let (id, call) = wire.call();
        if pick(&call) {
            return (id, call);
        }
    }
}

pub(super) fn act_call(wire: &mut Wire, act: &str) -> u64 {
    call_of(wire, |c| matches!(c, Call::Act { act: a, .. } if a == act)).0
}

pub(super) fn resolve_call(wire: &mut Wire) -> u64 {
    call_of(wire, |c| matches!(c, Call::Resolve { yes: true, .. })).0
}

/// A failure is said in the bar, outlasts the why-not's few seconds, and
/// goes once the person acts.
pub(super) fn fails_until_acted(app: &mut WeftDesktopApp, said: &str) {
    pumped(app, |a| a.failed.is_some());
    assert_eq!(app.failed.as_deref(), Some(said));
    assert!(working_bar(app).is_none(), "nothing works any more");
    let shown = app.render().find_layer("failed sentence").expect("said in the bar").all_text();
    assert_eq!(shown, said);
    app.dispatch(TreeAct::SelectProject(weft()));
    assert!(app.failed.is_none(), "the person acted");
}

/// Seal: "Sealing…" with the work and the decision, and its row says so,
/// until the answer comes; a refusal stays.
#[test]
fn a_seal_says_it_is_sealing_until_answered() {
    let (_tmp, mut app, mut wire) = wired_app();
    super::seal_tests::no_questions(&mut app, &mut wire);
    app.dispatch(BarAct::ConfirmSeal {
        project: weft(),
        eval: "evl_3".into(),
        disposition: "accepted".into(),
        reason: None,
    });
    let id = act_call(&mut wire, "seal");
    let bar = working_bar(&app).expect("the bar works");
    assert!(bar.contains(words::word("wait.sealing")), "{bar}");
    assert!(bar.contains("health endpoint · accepted"), "{bar}");
    let row = app.render().find_layer("row unit health endpoint").unwrap().all_text();
    assert!(row.contains(words::word("wait.row_sealing")), "{row}");
    wire.refuse(id, "RingFrame would not seal it.");
    fails_until_acted(&mut app, "RingFrame would not seal it.");
}

/// Each other yes that waits keeps the bar with its own words until its
/// answer comes.
#[test]
fn every_yes_that_waits_says_what_it_does_until_answered() {
    let (_tmp, mut app, mut wire) = wired_app();
    let pane = start(&mut app, &mut wire, "claude");
    app.clients[0].view_mut(pane).unwrap().turn = Some(Turn::Ready);
    app.clients[0].sessions[2].pane = Some(pane);

    // Send.
    wire.event(Event::Pending {
        id: "p1".into(),
        pane,
        what: "Ask Claude?".into(),
        why: String::new(),
        payload: b"Refresh the token.".to_vec(),
        go: None,
    });
    pumped(&mut app, |a| !a.clients[0].waiting.is_empty());
    app.dispatch(BarAct::Resolve { project: weft(), pending: "p1".into(), answer: Answer::Yes });
    let id = resolve_call(&mut wire);
    wire.event(Event::Resolved { id: "p1".into(), yes: true });
    pumped(&mut app, |a| a.clients[0].waiting.is_empty());
    let bar = working_bar(&app).expect("sending");
    assert!(bar.contains(words::word("wait.sending")), "{bar}");
    wire.answer(id, json!({}));
    pumped(&mut app, |a| a.working().is_none());

    // Stop Eval: its dialog made ready, then its yes.
    app.dispatch(SheetAct::StopEval { project: weft(), eval: "evl_3".into() });
    let id = act_call(&mut wire, "stop");
    assert!(working_bar(&app).unwrap().contains(words::word("wait.preparing")));
    wire.event(Event::Pending {
        id: "p2".into(),
        pane: u32::MAX,
        what: words::word("dialog.stop_eval.title").into(),
        why: "health endpoint\nThe judges stop.".into(),
        payload: Vec::new(),
        go: Some(weft_proto::Go { word: "dialog.stop_eval.go".into(), warn: true }),
    });
    wire.answer(id, json!({}));
    pumped(&mut app, |a| !a.clients[0].waiting.is_empty() && a.working().is_none());
    app.dispatch(BarAct::Resolve { project: weft(), pending: "p2".into(), answer: Answer::Yes });
    let id = resolve_call(&mut wire);
    wire.event(Event::Resolved { id: "p2".into(), yes: true });
    pumped(&mut app, |a| a.clients[0].waiting.is_empty());
    let bar = working_bar(&app).expect("stopping");
    assert!(bar.contains(words::word("wait.stopping_eval")), "{bar}");
    assert!(bar.contains("health endpoint"), "{bar}");
    wire.answer(id, json!({}));
    pumped(&mut app, |a| a.working().is_none());

    // Start an agent, and resume one.
    app.dispatch(TreeAct::StartAgent { project: weft(), harness: "codex".into() });
    let id = call_of(&mut wire, |c| matches!(c, Call::StartAgent { .. })).0;
    let starting = words::fill("wait.starting", &[("harness", "codex")]);
    assert!(working_bar(&app).unwrap().contains(&starting));
    wire.refuse(id, "codex would not start");
    fails_until_acted(&mut app, "codex would not start");
    app.clients[0].sessions[3].resumable = true;
    app.dispatch(SheetAct::Resume {
        project: weft(),
        harness: "claude".into(),
        session: "s4".into(),
    });
    let id = call_of(&mut wire, |c| matches!(c, Call::StartAgent { .. })).0;
    assert!(working_bar(&app).unwrap().contains(words::word("wait.resuming")));
    wire.answer(id, json!({"pane": 40}));
    pumped(&mut app, |a| a.working().is_none());

    // A setting saved.
    app.dispatch(crate::action::WindowAct::ToggleTurbo);
    let id = call_of(&mut wire, |c| matches!(c, Call::ConfigSet { .. })).0;
    assert!(working_bar(&app).unwrap().contains(words::word("wait.saving")));
    wire.refuse(id, "RingFrame refused the rule");
    fails_until_acted(&mut app, "RingFrame refused the rule");
}

/// Undo reads its commits, then its yes says "Undoing…"; with no commit
/// where the work started, it says so rather than nothing.
#[test]
fn undo_says_it_is_preparing_and_why_it_cannot() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.dispatch(SheetAct::Undo { project: weft(), eval: "evl_4".into() });
    let (id, _) = call_of(&mut wire, |c| matches!(c, Call::Read { what, .. } if what == "commits"));
    let bar = working_bar(&app).expect("its commits are read");
    assert!(bar.contains(words::word("wait.preparing")), "{bar}");
    let commit = json!({"id": "4f2affff", "short": "4f2a9c1", "subject": "Tidy", "when": "11:02", "start": true});
    wire.answer(id, json!({"commits": [commit]}));
    pumped(&mut app, |a| matches!(a.bottom_bar, BottomBarState::Undo { .. }));
    app.dispatch(BarAct::Undo);
    let id = act_call(&mut wire, "undo");
    wire.refuse(id, "its session is not open");
    fails_until_acted(&mut app, "its session is not open");

    app.dispatch(SheetAct::Undo { project: weft(), eval: "evl_4".into() });
    let (id, _) = call_of(&mut wire, |c| matches!(c, Call::Read { what, .. } if what == "commits"));
    wire.answer(id, json!({"commits": []}));
    fails_until_acted(&mut app, words::word("wait.no_start"));
}

/// A message the daemon would not type is said, not dropped.
#[test]
fn a_message_refused_is_said() {
    let (_tmp, mut app, mut wire) = wired_app();
    let pane = start(&mut app, &mut wire, "claude");
    app.message_field().set_text("hello");
    app.dispatch(PaneAct::SendMessage);
    let (id, _) = call_of(&mut wire, |c| matches!(c, Call::Say { .. }));
    wire.refuse(id, &format!("agent {pane} is not running"));
    fails_until_acted(&mut app, &format!("agent {pane} is not running"));
    // Typed, and refused by the agent: said too.
    app.message_field().set_text("again");
    app.dispatch(PaneAct::SendMessage);
    let (id, _) = call_of(&mut wire, |c| matches!(c, Call::Say { .. }));
    wire.answer(id, json!({}));
    wire.event(Event::Injected {
        pane,
        refusal: Some("Weft did not type it: the agent is working.".into()),
        unrecorded: None,
    });
    fails_until_acted(&mut app, "Weft did not type it: the agent is working.");
}

/// A Details read: lines that breathe while it comes, never "none yet";
/// failed, its reason where it would be, with Try again.
#[test]
fn a_details_read_breathes_while_it_comes_and_says_why_it_failed() {
    let (_tmp, mut app, mut wire) = wired_app();
    // The Seal's receipt.
    app.clients[0].work.record.seals = vec![weft_core::work::Seal {
        id: "sel_4".into(),
        n: 4,
        at: String::new(),
        disposition: "accepted".into(),
        by: "you".into(),
        eval: Some("evl_2".into()),
        reason: None,
    }];
    app.dispatch(TreeAct::SelectSeal { project: weft(), seal: "sel_4".into() });
    let (id, _) = call_of(&mut wire, |c| matches!(c, Call::Read { what, .. } if what == "seal"));
    let sheet = app.render().find_layer("sheet SealDetail").unwrap().clone();
    let checking = sheet.find_layer("receipt checking").expect("checking").all_text();
    assert_eq!(checking, words::word("wait.checking_receipt"));
    wire.refuse(id, "seals/sel_4.json is missing");
    pumped(&mut app, |a| !a.clients[0].refused.is_empty());
    let sheet = app.render().find_layer("sheet SealDetail").unwrap().clone();
    let failed = sheet.find_layer("failed").expect("why, where it would be").all_text();
    let said =
        words::fill("wait.could_not_check_receipt", &[("why", "seals/sel_4.json is missing")]);
    assert!(failed.contains(&said), "{failed}");
    assert!(failed.contains(words::word("wait.try_again")));
    // It stays while the person does other things, until Try again.
    app.dispatch(TreeAct::SelectProject(weft()));
    assert!(app.render().find_layer("failed").is_some());
    app.dispatch(SheetAct::TryAgain {
        project: weft(),
        then: crate::daemon::Then::Seal { seal: "sel_4".into() },
    });
    call_of(&mut wire, |c| matches!(c, Call::Read { what, .. } if what == "seal"));
    let sheet = app.render().find_layer("sheet SealDetail").unwrap().clone();
    assert!(sheet.find_layer("failed").is_none(), "asked again");
    assert!(sheet.find_layer("receipt checking").is_some());
}

#[test]
fn the_eval_view_and_its_lines_breathe_while_read_and_say_why_they_failed() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.dispatch(SheetAct::EvalView { project: weft(), eval: "evl_3".into() });
    let (id, _) = call_of(&mut wire, |c| matches!(c, Call::Read { what, .. } if what == "eval"));
    let sheet = app.render().find_layer("sheet EvalView").unwrap().clone();
    assert!(sheet.find_layer("loading").is_some());
    let text = sheet.all_text();
    assert!(!text.contains(words::word("desktop.eval.not_judged")), "{text}");
    assert!(!text.contains(words::word("desktop.eval.no_record")), "{text}");
    wire.refuse(id, "no record of evl_3");
    pumped(&mut app, |a| !a.clients[0].refused.is_empty());
    let failed = app.render().find_layer("failed").expect("why").all_text();
    assert!(failed.contains("This could not be read: no record of evl_3"), "{failed}");
    app.dispatch(SheetAct::TryAgain {
        project: weft(),
        then: crate::daemon::Then::EvalView { eval: "evl_3".into() },
    });
    call_of(&mut wire, |c| matches!(c, Call::Read { what, .. } if what == "eval"));
    assert!(app.render().find_layer("loading").is_some(), "read again");
}

#[test]
fn what_was_asked_says_why_it_could_not_be_read() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.dispatch(TreeAct::SelectAsk { project: weft(), unit: "ask_1".into() });
    let (source, _) =
        call_of(&mut wire, |c| matches!(c, Call::Read { what, .. } if what == "source"));
    let (wording, _) =
        call_of(&mut wire, |c| matches!(c, Call::Read { what, .. } if what == "wording"));
    wire.refuse(source, "the Ask's record is gone");
    wire.answer(wording, json!({"text": "Fix login."}));
    pumped(&mut app, |a| !a.clients[0].owes_any(|_| true));
    let sheet = app.render().find_layer("sheet WorkDetail").unwrap().clone();
    let failed = sheet.find_layer("failed").expect("why").all_text();
    assert!(failed.contains("the Ask's record is gone"), "{failed}");
    assert!(sheet.all_text().contains("Fix login."));
}

/// A conversation's first page breathes while it comes; failed, it says why
/// with Try again; an older page too.
#[test]
fn a_conversation_breathes_while_read_and_says_why_it_failed() {
    let (_tmp, mut app, mut wire) = wired_app();
    // Each harness's file says how its conversation is read.
    let read = weft_core::harness::fixture::harnesses().iter().find_map(|h| h.conversation.clone());
    assert!(read.is_some());
    for h in app.clients[0].harnesses.0.iter_mut() {
        h.conversation = read.clone();
    }
    let pane = start(&mut app, &mut wire, "claude");
    let group = app.state.panes.focused_group;
    let tab = app.state.panes.groups[group].active_tab;
    app.dispatch(PaneAct::SetView { group, tab, view: PaneViewMode::Conversation });
    let (id, _) =
        call_of(&mut wire, |c| matches!(c, Call::Read { what, .. } if what == "conversation"));
    let shown = app.render().find_layer("pane conversation").unwrap().clone();
    assert!(shown.find_layer("loading").is_some(), "{shown:?}");
    wire.refuse(id, "the transcript is not there");
    pumped(&mut app, |a| !a.clients[0].refused.is_empty());
    let shown = app.render().find_layer("pane conversation").unwrap().clone();
    assert!(shown.find_layer("failed").unwrap().all_text().contains("the transcript is not there"));
    app.dispatch(SheetAct::TryAgain {
        project: weft(),
        then: crate::daemon::Then::Conversation { pane },
    });
    let (id, _) =
        call_of(&mut wire, |c| matches!(c, Call::Read { what, .. } if what == "conversation"));
    wire.answer(id, json!({"conversation": {"items": [], "before": "c1", "after": "c9"}}));
    pumped(&mut app, |a| !a.clients[0].owes_any(|_| true));
    let shown = app.render().find_layer("pane conversation").unwrap().clone();
    assert!(shown.find_layer("failed").is_none() && shown.find_layer("loading").is_none());
    // The page before.
    app.dispatch(PaneAct::Older { project: weft(), pane });
    let (id, _) =
        call_of(&mut wire, |c| matches!(c, Call::Read { what, .. } if what == "conversation"));
    assert!(app.render().find_layer("pane conversation").unwrap().find_layer("loading").is_some());
    wire.refuse(id, "older page gone");
    pumped(&mut app, |a| !a.clients[0].refused.is_empty());
    let shown = app.render().find_layer("pane conversation").unwrap().clone();
    assert!(shown.find_layer("failed").unwrap().all_text().contains("older page gone"));
}

/// Searching earlier sessions says it searches, never "nothing matches",
/// until the daemon answers; a failed read says why with Try again.
#[test]
fn a_search_says_it_searches_until_answered() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.search.set_text("zebra");
    app.pump();
    let (id, _) =
        call_of(&mut wire, |c| matches!(c, Call::Read { what, .. } if what == "sessions"));
    let tree = app.render().find_layer("tree").unwrap().clone();
    assert!(tree.find_layer("search searching").is_some());
    assert!(tree.find_layer("search empty").is_none(), "not nothing yet");
    wire.answer(id, json!({"rows": [], "total": 0, "next": null}));
    pumped(&mut app, |a| a.clients[0].earlier_found.as_ref().is_some_and(|f| !f.asking()));
    let tree = app.render().find_layer("tree").unwrap().clone();
    assert!(tree.find_layer("search empty").is_some());

    // Every earlier session's first page, refused: why, and Try again.
    app.search.set_text("");
    app.dispatch(TreeAct::OpenEarlier(weft()));
    app.clients[0].earlier_rows = Default::default();
    app.clients[0].earlier_rows.total = 14;
    app.clients[0].more_earlier(false);
    let _ = app.clients[0].earlier_rows.restart();
    app.clients[0].earlier_again(false);
    app.clients[0].earlier_rows.failed = Some("the index is busy".into());
    let tree = app.render().find_layer("tree").unwrap().clone();
    let failed = tree.find_layer("failed").expect("why").all_text();
    assert!(failed.contains("the index is busy"), "{failed}");
    assert!(tree.find_action(&TreeAct::EarlierAgain(weft()).into()).is_some());
}

/// Updates: "checking…" while the release is asked, never "could not
/// check"; an update of RingFrame says "Updating…" with its time, its
/// button and Update all rest, and the step that waits says what for.
#[test]
fn updates_say_checking_and_updating_and_rest_the_others() {
    let (_tmp, mut app, mut wire) = wired_app();
    let row = |name: &str, state| SetupRow {
        name: name.into(),
        title: name.into(),
        program: name.into(),
        state,
        version: None,
    };
    let pending = SetupView {
        weft: "0.8.0".into(),
        configuration: "local".into(),
        sense: "0.1.3".into(),
        pending_release: true,
        rows: vec![row("grok", SetupState::Checking)],
        ..Default::default()
    };
    app.clients[0].setup = Some(pending);
    app.active_sheet = Some(ActiveSheet::Updates);
    let sheet = app.render().find_layer("sheet Updates").unwrap().clone();
    for name in ["Weft", "RingFrame", "Sense"] {
        let r = sheet.find_layer(&format!("update row {name}")).unwrap().all_text();
        assert!(r.contains(words::word("wait.checking")), "{r}");
        assert!(!r.contains(words::word("desktop.updates.unknown")), "{r}");
    }
    assert!(sheet.find_layer("update row grok").is_none(), "a harness is Agent apps'");

    let behind = SetupView {
        weft: "0.8.0".into(),
        weft_latest: Some("0.8.0".into()),
        configuration: "local → 0.8.0".into(),
        configuration_behind: true,
        latest: Some("0.8.0".into()),
        sense: "0.1.3 → 0.1.4".into(),
        sense_latest: Some("0.1.4".into()),
        sense_behind: true,
        rows: vec![row("claude", SetupState::Running("claude plugin install rf@fab7".into()))],
        ..Default::default()
    };
    wire.event(Event::Setup { view: serde_json::to_value(&behind).unwrap() });
    pumped(&mut app, |a| a.setup_view().is_some_and(|v| v.configuration_behind));
    app.dispatch(SheetAct::SetupRun("ringframe".into()));
    let (id, _) =
        call_of(&mut wire, |c| matches!(c, Call::Setup { harness, .. } if harness == "ringframe"));
    let sheet = app.render().find_layer("sheet Updates").unwrap().clone();
    let rf = sheet.find_layer("update row RingFrame").unwrap();
    assert!(rf.all_text().contains(words::word("wait.updating")), "{}", rf.all_text());
    assert!(rf.find_layer("working time").is_some() && rf.find_layer("moving bar").is_some());
    assert!(rf.find_layer("btn Update RingFrame").is_none(), "no button while it runs");
    let sense = sheet.find_layer("update row Sense").unwrap();
    let waits = words::fill("wait.waits_for", &[("name", "RingFrame")]);
    assert!(sense.all_text().contains(&waits), "{}", sense.all_text());
    assert!(sense.find_layer("btn Update Sense").unwrap().action.is_none(), "it rests");
    assert!(sheet.find_layer("btn Update all").unwrap().action.is_none(), "Update all waits");
    // In Agent apps, a harness's step runs as it goes, and its act rests.
    app.active_sheet = Some(ActiveSheet::Settings { tab: crate::action::SettingsTab::Apps });
    let apps = app.render();
    let claude = apps.find_layer("harness Claude Code").unwrap();
    assert!(claude.find_layer("breathing dot").is_some());
    assert!(claude.find_layer("working time").is_some(), "{}", claude.all_text());
    app.active_sheet = Some(ActiveSheet::Updates);
    // Pressed again while it runs, nothing more is asked.
    app.dispatch(SheetAct::SetupRun("sense".into()));
    assert!(wire.calls().iter().all(|(_, c)| !matches!(c, Call::Setup { .. })));

    // What is installed, said while it runs, does not end it: the answer does.
    let done = SetupView { configuration: "0.8.0".into(), configuration_behind: false, ..behind };
    wire.event(Event::Setup { view: serde_json::to_value(&done).unwrap() });
    pumped(&mut app, |a| a.setup_view().is_some_and(|v| !v.configuration_behind));
    assert!(app.updating().is_some(), "still owed");
    wire.answer(id, json!({}));
    pumped(&mut app, |a| a.updating().is_none());
    let sheet = app.render().find_layer("sheet Updates").unwrap().clone();
    let sense = sheet.find_layer("update row Sense").unwrap();
    assert!(sense.find_layer("btn Update Sense").unwrap().action.is_some());
}

/// The header's "Connecting" breathes.
#[test]
fn connecting_breathes() {
    let (_tmp, app) = super::tests::sample_app(false);
    let tag = app.render().find_layer("link tag").expect("connecting").clone();
    assert!(tag.find_layer("breathing dot").is_some());
    assert_eq!(tag.all_text(), words::word("web.link.connecting"));
}

/// A Remote act is said at once, until `weft remote` says where it is.
#[test]
fn a_remote_act_is_said_until_its_view_moves() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.dispatch(crate::action::WindowAct::OpenRemote);
    app.dispatch(SheetAct::RemoteOn);
    call_of(&mut wire, |c| matches!(c, Call::Remote { .. }));
    assert!(app.render().find_layer("remote asked").is_some());
    wire.event(Event::Remote { view: json!({"state": "starting"}) });
    pumped(&mut app, |a| a.remote_asked.is_none());
    assert!(app.render().find_layer("remote asked").is_none());
}

/// Said why not while something works: under its working bar, not lost.
#[test]
fn a_why_not_while_something_works_is_said_under_its_bar() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.dispatch(SheetAct::StopEval { project: weft(), eval: "evl_3".into() });
    act_call(&mut wire, "stop");
    let sealed = app.clients[0].work.record.seals.iter().find_map(|s| s.eval.clone()).unwrap();
    app.dispatch(SheetAct::Seal { project: weft(), eval: sealed });
    let bar = app.render().find_layer("working bar").unwrap().clone();
    assert!(bar.find_layer("failed sentence").is_some(), "{}", bar.all_text());
}

/// A program the person found is checked on its row until the daemon says
/// what it found.
#[test]
fn a_program_found_is_checked_on_its_row() {
    let (_tmp, mut app, mut wire) = wired_app();
    let row = |state| SetupRow {
        name: "codex".into(),
        title: "Codex".into(),
        program: "codex".into(),
        state,
        version: None,
    };
    let view = |state| SetupView { rows: vec![row(state)], ..Default::default() };
    app.clients[0].setup = Some(view(SetupState::NotFound));
    app.active_sheet = Some(ActiveSheet::Settings { tab: crate::action::SettingsTab::Apps });
    app.locate("codex", std::path::Path::new("/opt/bin/codex"));
    let (id, _) = call_of(&mut wire, |c| matches!(c, Call::Setup { act, .. } if act == "locate"));
    let r = app.render().find_layer("harness Codex").unwrap().clone();
    assert!(r.find_layer("busy").is_some(), "{}", r.all_text());
    let ready = view(SetupState::Ready { version: None });
    wire.event(Event::Setup { view: serde_json::to_value(&ready).unwrap() });
    wire.answer(id, json!({}));
    pumped(&mut app, |a| a.updating().is_none());
    assert!(app.render().find_layer("harness Codex").unwrap().find_layer("busy").is_none());
}
