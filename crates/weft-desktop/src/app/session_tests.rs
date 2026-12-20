//! The agents that run with no terminal, as their cards draw them: the
//! conversation, its requests, the foot and what each act sends.

use std::path::PathBuf;

use serde_json::{Value, json};
use weft_core::conversation::{Item, Kind};
use weft_proto::{Call, Event, SessionVerb};

use super::tests::{Wire, pumped, wired_app};
use super::*;
use crate::action::{FootMenu, PaneAct, SessionAct};
use crate::gpui::Element;

fn weft() -> PathBuf {
    PathBuf::from("/work/weft")
}

/// An agent of claude's at rest, as weftd tells it.
fn at_rest() -> Value {
    json!({"pane": 7, "harness": "claude", "folder": "/work/weft", "session": "s7",
           "runs": "headless", "turn": false, "model": "opus", "effort": "high",
           "models": [{"id": "opus", "name": "Opus 5.5"}, {"id": "haiku", "name": "Haiku 5.5"}],
           "efforts": [{"id": "low", "name": "low"}, {"id": "high", "name": "high"}],
           "unit": "session:s7", "eval": {"is": "nothing"}})
}

fn with(changes: Value) -> Value {
    let mut state = at_rest();
    for (k, v) in changes.as_object().unwrap() {
        state[k] = v.clone();
    }
    state
}

/// The sample app with that agent in front.
fn talking(state: Value) -> (tempfile::TempDir, WeftDesktopApp, Wire) {
    let (tmp, mut app, mut wire) = wired_app();
    wire.event(Event::Session { state });
    pumped(&mut app, |a| a.clients[0].agent(7).is_some());
    app.ensure_tab_in_active_pane(SavedPaneTab {
        project: weft(),
        pane: 7,
        view: PaneViewMode::Terminal,
    });
    app.settle();
    wire.calls();
    (tmp, app, wire)
}

fn told(app: &mut WeftDesktopApp, wire: &mut Wire, state: Value) {
    let now: weft_core::session::Session = serde_json::from_value(state.clone()).unwrap();
    wire.event(Event::Session { state });
    pumped(app, |a| a.clients[0].agent(7) == Some(&now));
}

fn does(app: &mut WeftDesktopApp, act: SessionAct) {
    app.dispatch(PaneAct::Session { project: weft(), pane: 7, act });
}

/// What the window asked of the session, reads left out.
fn asked(wire: &mut Wire) -> Vec<SessionVerb> {
    let calls = wire.calls().into_iter();
    calls
        .filter_map(|(_, c)| match c {
            Call::Session { pane: 7, verb } => Some(verb),
            _ => None,
        })
        .collect()
}

fn text(tree: &Element, layer: &str) -> String {
    tree.find_layer(layer).unwrap_or_else(|| panic!("no {layer}")).all_text()
}

fn off(tree: &Element, layer: &str) -> bool {
    tree.find_layer(layer).unwrap_or_else(|| panic!("no {layer}")).action.is_none()
}

#[test]
fn an_agent_at_rest_has_its_conversation_its_eval_line_and_its_field() {
    let (_tmp, mut app, mut wire) = talking(at_rest());
    let tree = app.render();
    assert!(tree.find_layer("pane conversation").is_some());
    assert!(tree.find_layer("view switch").is_none() && tree.find_layer("terminal").is_none());
    assert_eq!(text(&tree, "eval line said"), "Eval nothing to check yet");
    assert!(off(&tree, "Eval") && !off(&tree, "terminal button") && !off(&tree, "Send"));
    let field = tree.find_layer("composer").unwrap();
    let said = field.children[0].children[1].children[0].placeholder.as_deref();
    assert_eq!(said, Some("Message weft · claude…"));
    assert!(field.all_text().contains("Opus 5.5 high"));
    assert_eq!(app.focus, Focus::Message, "the keyboard starts in its field");

    app.message_field().set_text("fix the login");
    app.dispatch(PaneAct::SendMessage);
    let prompt = SessionVerb::Prompt { text: "fix the login".into() };
    assert_eq!(asked(&mut wire), vec![prompt]);
    assert_eq!(app.message_field().text(), "");
}

#[test]
fn while_it_works_the_button_stops_the_turn_and_sends_once_words_are_typed() {
    let (_tmp, mut app, mut wire) = talking(with(json!({"turn": true, "eval": {"is": "works"}})));
    let tree = app.render();
    assert_eq!(text(&tree, "eval line said"), "Eval when claude finishes");
    assert!(off(&tree, "terminal button"), "its terminal opens once no turn runs");
    assert!(tree.find_layer("Send").is_none());
    let stop = tree.find_layer("The agent works. Stop this turn").unwrap().action.clone().unwrap();
    app.dispatch(stop);
    assert_eq!(asked(&mut wire), vec![SessionVerb::Cancel]);
    app.message_field().set_text("and the tests");
    assert!(!off(&app.render(), "Send"), "a message goes during a turn too");
}

#[test]
fn the_eval_line_says_and_opens_what_the_card_does() {
    let (_tmp, mut app, mut wire) = talking(at_rest());
    let eval = |v: Value| with(json!({"eval": v}));
    for (line, said, starts, opens) in [
        (json!({"is": "check", "files": 3}), "3 files to check", true, false),
        (
            json!({"is": "found", "eval": "evl_2", "faults": 5, "unchecked": 1}),
            "5 to look at, 1 not checked",
            false,
            true,
        ),
        (
            json!({"is": "more", "eval": "evl_2", "files": 2}),
            "2 files changed since the last",
            true,
            true,
        ),
        (Value::Null, "not known yet", false, false),
    ] {
        told(&mut app, &mut wire, eval(line));
        let tree = app.render();
        assert_eq!(text(&tree, "eval line state"), said);
        assert_eq!(!off(&tree, "Eval"), starts, "{said}");
        assert_eq!(!off(&tree, "eval line said"), opens, "{said}");
    }
    let since = crate::tree_view::now_millis() - 78_000;
    let reading = json!({"is": "reading", "eval": "evl_9", "files": 3, "since": since});
    told(&mut app, &mut wire, eval(reading));
    let tree = app.render();
    assert_eq!(text(&tree, "eval line state"), "reading 3 files · 1:18");
    assert!(tree.find_layer("Eval reads. Stop it").is_some());
}

#[test]
fn a_command_is_asked_in_the_conversation_and_answered_once() {
    let ask = json!([{"id": 4, "child": null, "tool": "Bash", "input": {},
                      "command": "cargo publish --dry-run", "for_session": true}]);
    let (_tmp, mut app, mut wire) = talking(with(json!({"turn": true, "asks": ask})));
    assert_eq!(app.focus, Focus::Message, "a request never takes the keyboard");
    let tree = app.render();
    let shown = text(&tree, "request");
    for said in [
        "claude asks to run this in weft",
        "cargo publish --dry-run",
        "Allow cargo publish --dry-run once",
        "Allow cargo publish --dry-run for this session",
        "Deny",
    ] {
        assert!(shown.contains(said), "{said}: {shown}");
    }
    assert!(off(&tree, "btn Proceed"), "nothing is chosen");
    assert!(tree.find_layer("Send").is_some(), "it waits: there is no turn to stop");
    does(&mut app, SessionAct::Proceed);
    does(&mut app, SessionAct::Choose { part: 0, option: 0, many: false });
    assert_eq!(asked(&mut wire), vec![], "choosing sends nothing");
    assert!(!off(&app.render(), "btn Proceed"));
    does(&mut app, SessionAct::Proceed);
    does(&mut app, SessionAct::Proceed);
    let yes = SessionVerb::Answer { ask: 4, allow: true, for_session: false, picked: vec![] };
    assert_eq!(asked(&mut wire), vec![yes], "answered once");
    let tree = app.render();
    assert!(tree.find_layer("request").is_none());
    told(&mut app, &mut wire, at_rest());
    app.conversations.insert((weft(), 7), vec![]);
    let kept = text(&app.render(), "answered");
    assert!(kept.starts_with("You allowed cargo publish --dry-run once, "), "{kept}");
}

#[test]
fn words_in_place_of_a_yes_deny_and_go_to_the_agent() {
    let ask = json!([{"id": 4, "child": null, "tool": "Bash", "input": {},
                      "command": "rm it", "for_session": true}]);
    let (_tmp, mut app, mut wire) = talking(with(json!({"turn": true, "asks": ask})));
    app.focus = Focus::Request(0);
    app.request_field(0).unwrap().set_text("move it instead");
    app.typed();
    does(&mut app, SessionAct::Proceed);
    let no = SessionVerb::Answer { ask: 4, allow: false, for_session: false, picked: vec![] };
    let words = SessionVerb::Prompt { text: "move it instead".into() };
    assert_eq!(asked(&mut wire), vec![no, words]);
    assert_eq!(app.focus, Focus::Message, "the keyboard goes back to the message field");
}

#[test]
fn a_yes_to_a_command_shows_all_that_it_allows() {
    let ask = json!([{"id": 4, "child": null, "tool": "command", "input": {}, "command": "ls",
                      "folder": "/etc", "also": {"additionalPermissions": {"network": true}},
                      "for_session": true}]);
    let (_tmp, app, _wire) = talking(with(json!({"turn": true, "asks": ask})));
    let shown = text(&app.render(), "request");
    for said in [
        "claude asks to run this in /etc",
        r#"additionalPermissions: {"network":true}"#,
        "Allow all of this once",
        "Allow all of this for this session",
    ] {
        assert!(shown.contains(said), "{said}: {shown}");
    }
}

#[test]
fn a_request_put_away_still_waits_and_is_back_with_its_agent() {
    let ask = json!([{"id": 4, "child": null, "tool": "Bash", "input": {},
                      "command": "rm it", "for_session": true}]);
    let (_tmp, mut app, mut wire) = talking(with(json!({"turn": true, "asks": ask})));
    does(&mut app, SessionAct::Choose { part: 0, option: 1, many: false });
    does(&mut app, SessionAct::Close);
    assert!(app.render().find_layer("request").is_none());
    assert_eq!(asked(&mut wire), vec![], "Close answers nothing");
    assert_eq!(app.clients[0].view(7).unwrap().turn, Some(weft_core::turns::Turn::Waiting));
    app.dispatch(PaneAct::SelectTab { group: 0, tab: 0 });
    let tree = app.render();
    assert!(!off(&tree, "btn Proceed"), "as it was chosen");
    // Another request is asked afresh.
    let next = json!([{"id": 5, "child": null, "tool": "Bash", "input": {},
                       "command": "rm that", "for_session": true}]);
    does(&mut app, SessionAct::Close);
    told(&mut app, &mut wire, with(json!({"turn": true, "asks": next})));
    let tree = app.render();
    assert!(text(&tree, "request").contains("rm that") && off(&tree, "btn Proceed"));
}

#[test]
fn what_the_app_asks_for_itself_opens_its_terminal() {
    for (state, title, field) in [
        (json!({"runs": "untrusted"}), "claude needs to know you trust this folder", false),
        (json!({"signed_out": true}), "claude is signed out", false),
        (json!({"hooks_to_review": 2}), "claude has 2 hooks to review", true),
    ] {
        let (_tmp, mut app, mut wire) = talking(with(state));
        let tree = app.render();
        assert!(text(&tree, "request").starts_with(title), "{title}");
        assert_eq!(tree.find_layer("composer").is_some(), field, "{title}");
        assert!(tree.find_layer("eval line").is_none(), "{title}");
        assert_eq!(app.focus == Focus::Message, field, "nothing is typed where nothing shows");
        does(&mut app, SessionAct::Proceed);
        assert!(matches!(asked(&mut wire)[..], [SessionVerb::Terminal { .. }]), "{title}");
    }
}

#[test]
fn the_terminal_stands_in_place_of_the_line_and_the_field() {
    let (_tmp, mut app, mut wire) = talking(with(json!({"runs": "terminal"})));
    let tree = app.render();
    assert_eq!(text(&tree, "terminal head"), "claude weft");
    assert!(tree.find_layer("terminal").is_some() && tree.find_layer("composer").is_none());
    assert!(tree.find_layer("eval line").is_none());
    assert!(tree.find_layer("pane conversation").is_some(), "the conversation stays");
    assert_eq!(app.focus, Focus::Terminal, "it has every key");
    app.message_field().set_text("a draft");
    does(&mut app, SessionAct::Terminal);
    assert_eq!(asked(&mut wire), vec![SessionVerb::Back]);
    told(&mut app, &mut wire, at_rest());
    assert_eq!(app.focus, Focus::Message);
    assert!(app.render().find_layer("composer").unwrap().all_text().contains("a draft"));
}

#[test]
fn a_session_that_does_not_run_has_resume_alone() {
    let stopped = json!({"runs": "ended", "stopped": 1_700_000_000_000_i64});
    let (_tmp, mut app, mut wire) = talking(with(stopped));
    app.message_field().set_text("a draft");
    let tree = app.render();
    assert!(text(&tree, "agent stopped").starts_with("✗ claude stopped before this turn finished"));
    assert!(tree.find_layer("composer").is_none() && tree.find_layer("eval line").is_none());
    assert!(off(&tree, "terminal button"));
    let resume = tree.find_layer("btn Resume").unwrap().action.clone().unwrap();
    app.dispatch(resume);
    assert_eq!(asked(&mut wire), vec![SessionVerb::Resume]);
    told(&mut app, &mut wire, at_rest());
    let tree = app.render();
    assert!(tree.find_layer("composer").unwrap().all_text().contains("a draft"));
    assert!(tree.find_layer("agent stopped").is_none());
}

#[test]
fn the_inbox_holds_what_did_not_arrive_until_the_person_acts() {
    let inbox = json!([
        {"id": "a", "text": "run the tests", "at": 1_700_000_000_000_i64, "state": "not_sent"},
        {"id": "b", "text": "then push", "at": 1_700_000_060_000_i64, "state": "unconfirmed"}]);
    let (_tmp, mut app, mut wire) = talking(with(json!({"inbox": inbox})));
    let tree = app.render();
    assert_eq!(text(&tree, "inbox count"), "2");
    assert!(tree.find_layer("inbox").is_none());
    does(&mut app, SessionAct::Menu(FootMenu::Inbox));
    let tree = app.render();
    let shown = text(&tree, "inbox");
    for said in ["Inbox 2", "run the tests", "Not sent", "then push", "Unconfirmed"] {
        assert!(shown.contains(said), "{said}: {shown}");
    }
    assert!(tree.find_layer("Send now").is_some() && tree.find_layer("Send again").is_some());
    does(&mut app, SessionAct::Inbox { id: "a".into(), act: "send" });
    let send = SessionVerb::Inbox { id: "a".into(), act: "send".into() };
    assert_eq!(asked(&mut wire), vec![send]);

    // Back in the field, before what is typed there.
    app.message_field().set_text("typed since");
    does(&mut app, SessionAct::Inbox { id: "b".into(), act: "edit" });
    let (id, call) = wire.call();
    assert!(matches!(call, Call::Session { verb: SessionVerb::Inbox { .. }, .. }));
    wire.answer(id, json!({"text": "then push"}));
    pumped(&mut app, |a| a.message_text().starts_with("then push"));
    assert_eq!(app.message_field().text(), "then push\ntyped since");
}

#[test]
fn a_message_that_was_refused_is_back_in_its_field() {
    let (_tmp, mut app, mut wire) = talking(at_rest());
    app.message_field().set_text("hello");
    app.dispatch(PaneAct::SendMessage);
    let (id, _) = wire.call();
    wire.refuse(id, "the agent takes nothing now");
    pumped(&mut app, |a| a.failed.is_some());
    assert_eq!(app.message_field().text(), "hello");
}

#[test]
fn a_message_shows_from_the_moment_it_is_sent_and_once() {
    let at = 1_700_000_000_000_i64;
    let sending = json!([{"id": "a", "text": "fix it", "at": at, "state": "handed"}]);
    let (_tmp, mut app, mut wire) = talking(with(json!({"sending": sending})));
    let key = (weft(), 7);
    app.conversations.insert(key.clone(), vec![]);
    let mine = |app: &WeftDesktopApp| app.render().all_text().matches("fix it").count();
    assert!(text(&app.render(), "msg you").contains("sending"));
    told(&mut app, &mut wire, with(json!({"turn": true})));
    assert_eq!(mine(&app), 1, "taken, and not in its record yet");
    assert!(!text(&app.render(), "msg you").contains("sending"));
    let said = Item {
        command: None,
        id: "1:0".into(),
        kind: Kind::Person,
        at: Some(at + 500),
        text: Some("fix it".into()),
        tool: None,
        arg: None,
        call: None,
        failed: None,
        refs: vec![],
        mentions: vec![],
    };
    app.conversations.insert(key, vec![said]);
    app.landed(&weft(), 7);
    assert_eq!(mine(&app), 1, "its record has it");
}

#[test]
fn a_model_is_picked_from_the_apps_own_list() {
    let (_tmp, mut app, mut wire) = talking(at_rest());
    does(&mut app, SessionAct::Menu(FootMenu::Models));
    assert_eq!(text(&app.render(), "pick list"), "CLAUDE’S MODELS Opus 5.5 Haiku 5.5");
    does(&mut app, SessionAct::Model("haiku".into()));
    let pick = |model: Option<&str>, effort: Option<&str>| SessionVerb::Pick {
        model: model.map(Into::into),
        effort: effort.map(Into::into),
    };
    assert_eq!(asked(&mut wire), vec![pick(Some("haiku"), None)]);
    assert!(app.render().find_layer("pick list").is_none(), "picked, the list goes");
    does(&mut app, SessionAct::Menu(FootMenu::Efforts));
    assert_eq!(text(&app.render(), "pick list"), "OPUS 5.5’S EFFORT low high");
    does(&mut app, SessionAct::Effort("low".into()));
    assert_eq!(asked(&mut wire), vec![pick(None, Some("low"))]);

    // A model with no levels shows none; one with no list is words.
    told(&mut app, &mut wire, with(json!({"models": [], "effort": null, "efforts": []})));
    let tree = app.render();
    assert!(off(&tree, "Model") && tree.find_layer("Effort").is_none());
}

#[test]
fn while_the_machine_is_not_heard_from_the_draft_stays_and_nothing_goes() {
    let (_tmp, mut app, wire) = talking(with(json!({"eval": {"is": "check", "files": 2}})));
    app.message_field().set_text("a draft");
    wire.hang_up();
    pumped(&mut app, |a| !a.clients[0].is_connected());
    let tree = app.render();
    assert_eq!(text(&tree, "eval line state"), "not known yet");
    assert!(off(&tree, "Eval") && off(&tree, "Send") && off(&tree, "terminal button"));
    assert!(tree.find_layer("composer").unwrap().all_text().contains("a draft"));
}
