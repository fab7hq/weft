//! The agents that run with no terminal, as their cards draw them: the
//! conversation, its requests, the foot and what each act sends.

use std::path::PathBuf;

use serde_json::{Value, json};
use weft_core::conversation::{Item, Kind};
use weft_core::sessions::{Row, State};
use weft_proto::{Call, Event, SessionVerb};

use super::tests::{Wire, pumped, wired_app};
use super::*;
use crate::action::{
    Action, Answer, BarAct, Focus, FootMenu, PaneAct, SessionAct, SettingsTab, SheetAct,
};
use crate::added::Given;
use crate::eval_dialog::EvalMenu;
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

pub(super) fn with(changes: Value) -> Value {
    let mut state = at_rest();
    for (k, v) in changes.as_object().unwrap() {
        state[k] = v.clone();
    }
    state
}

/// The sample app with that agent in front.
pub(super) fn talking(state: Value) -> (tempfile::TempDir, WeftDesktopApp, Wire) {
    let (tmp, mut app, mut wire) = wired_app();
    wire.event(Event::Session { state });
    pumped(&mut app, |a| a.store.clients[0].agent(7).is_some());
    app.ensure_tab_in_active_pane(SavedPaneTab { project: weft(), pane: 7 });
    app.settle();
    wire.calls();
    (tmp, app, wire)
}

/// What claude's app offers to run on.
pub(super) fn offered(app: &mut WeftDesktopApp) {
    let model = |id: &str, name: &str, efforts: [&str; 2]| json!({"id": id, "name": name, "efforts": efforts.map(|e| json!({"id": e, "name": e}))});
    let models = [
        model("opus", "Opus 5.5", ["low", "high"]),
        model("haiku", "Haiku 5.5", ["low", "medium"]),
    ];
    let claude = json!({"model": "haiku", "effort": null, "models": models});
    app.store.clients[0].config = Some(json!({"models": {"claude": claude}}));
}

pub(super) fn told(app: &mut WeftDesktopApp, wire: &mut Wire, state: Value) {
    let now: weft_core::session::Session = serde_json::from_value(state.clone()).unwrap();
    wire.event(Event::Session { state });
    pumped(app, |a| a.store.clients[0].agent(7) == Some(&now));
}

pub(super) fn does(app: &mut WeftDesktopApp, act: SessionAct) {
    app.dispatch(PaneAct::Session { project: weft(), pane: 7, act });
}

/// What the window asked of the session, reads left out.
/// Each answered, as the daemon does once it acted.
pub(super) fn asked(wire: &mut Wire) -> Vec<SessionVerb> {
    let calls = wire.calls().into_iter();
    calls
        .filter_map(|(id, c)| match c {
            Call::Session { pane: 7, verb } => {
                wire.answer(id, serde_json::json!({}));
                Some(verb)
            }
            _ => None,
        })
        .collect()
}

pub(super) fn text(tree: &Element, layer: &str) -> String {
    tree.find_layer(layer).unwrap_or_else(|| panic!("no {layer}")).all_text()
}

pub(super) fn act(tree: &Element, layer: &str) -> Action {
    let el = tree.find_layer(layer).unwrap_or_else(|| panic!("no {layer}"));
    el.action.clone().unwrap_or_else(|| panic!("{layer} does nothing"))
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
    assert_eq!(said, Some("Message claude…"));
    assert!(field.all_text().contains("Opus 5.5 high"));
    assert_eq!(app.typing.focus, Focus::Message, "the keyboard starts in its field");

    app.message_field().set_text("fix the login");
    app.dispatch(PaneAct::SendMessage);
    let prompt = SessionVerb::Prompt { text: "fix the login".into(), step: None, files: vec![] };
    assert_eq!(asked(&mut wire), vec![prompt]);
    assert_eq!(app.message_field().text(), "");
}

/// The terminal would end it: the button, the box that ends the agent and the
/// one that closes the project each say what it is.
#[test]
fn what_an_agent_left_running_keeps_its_terminal_closed_and_is_named() {
    let test = json!({"id": "t1", "kind": "command", "name": "cargo test", "since": 1});
    let (_tmp, mut app, mut wire) = talking(with(json!({"running": [test]})));
    let button = app.render().find_layer("terminal button").unwrap().clone();
    let said = button.aria_label.as_deref();
    assert_eq!(said, Some("cargo test still runs. The terminal would end it."));
    // Pressed, it opens no terminal: it says so, and leads to what runs.
    app.dispatch(button.action.unwrap());
    assert_eq!(asked(&mut wire), vec![]);
    let why = text(&app.render(), "terminal waits");
    assert!(why.contains("cargo test still runs. The terminal would end it."), "{why}");
    let show = app.render().find_layer("btn Show what is running").unwrap().clone();
    app.dispatch(show.action.unwrap());
    let tree = app.render();
    assert!(tree.find_layer("terminal waits").is_none());
    assert!(text(&tree, "side pane").contains("cargo test"));
    app.dispatch(PaneAct::ToggleSide(0));

    let end = PaneAct::AskEnd { project: weft(), pane: 7 };
    app.dispatch(end);
    let bar = text(&app.render(), "End agent bar");
    assert!(bar.contains("cargo test still runs: that stops too."), "{bar}");
    app.dispatch(BarAct::Cancel);

    told(&mut app, &mut wire, at_rest());
    let button = app.render().find_layer("terminal button").unwrap().clone();
    assert!(button.action.is_some());
    assert_eq!(button.aria_label.as_deref(), Some("Terminal"));
}

/// The same the other way: going back ends the terminal, and all in it.
#[test]
fn what_runs_in_an_agents_terminal_keeps_it_open_and_is_named() {
    let test = json!({"id": "t1", "kind": "command", "name": "cargo test", "since": 1});
    let mut state = json!({"runs": "terminal", "running": [test]});
    let (_tmp, mut app, mut wire) = talking(with(state.clone()));
    let button = app.render().find_layer("terminal button").unwrap().clone();
    let said = button.aria_label.as_deref();
    assert_eq!(said, Some("cargo test still runs. Going back would end it."));
    app.dispatch(button.action.unwrap());
    assert_eq!(asked(&mut wire), vec![]);
    state["running"] = json!([]);
    told(&mut app, &mut wire, with(state));
    let button = app.render().find_layer("terminal button").unwrap().clone();
    app.dispatch(button.action.unwrap());
    assert_eq!(asked(&mut wire), vec![SessionVerb::Back]);
}

#[test]
fn the_side_pane_shows_what_runs_and_stops_one_thing_alone() {
    let running = json!([
        {"id": "a1", "kind": "agent", "name": "Find other callers", "since": 1, "stops": true},
        {"id": "t1", "kind": "command", "name": "cargo test", "since": 1, "printed": "ok"},
        {"id": "w1", "kind": "wake", "name": "Look again", "since": 1},
    ]);
    let (_tmp, mut app, mut wire) = talking(with(json!({"running": running})));
    assert!(app.render().find_layer("side pane").is_none());
    let button = app.render().find_layer("side pane button").unwrap().clone();
    assert_eq!(button.aria_label.as_deref(), Some("Side pane, 2 running"));
    app.dispatch(button.action.unwrap());
    let tree = app.render();
    assert!(text(&tree, "side row cargo test").ends_with("ok"));
    assert!(tree.find_layer("side row Look again").is_some());
    assert!(tree.find_layer("stop cargo test").is_none(), "its app cannot stop it alone");
    app.dispatch(tree.find_layer("stop Find other callers").unwrap().action.clone().unwrap());
    assert_eq!(asked(&mut wire), vec![SessionVerb::Stop { id: "a1".into() }]);

    // It stays open, and is kept with the layout.
    told(&mut app, &mut wire, at_rest());
    assert_eq!(text(&app.render(), "side pane"), "Nothing running");
    assert!(app.state.panes.groups[0].side);
    app.dispatch(PaneAct::ToggleSide(0));
    assert!(app.render().find_layer("side pane").is_none());
}

/// In a narrow pane it lies over the conversation, and so over what is asked.
#[test]
fn the_side_pane_over_a_request_closes_once_for_it() {
    let asks = |id: u64| {
        with(
            json!({"turn": true, "asks": [{"id": id, "tool": "Bash", "command": "ls", "input": {}, "for_session": true}]}),
        )
    };
    let side = |app: &WeftDesktopApp| app.state.panes.groups[0].side;
    let (_tmp, mut app, mut wire) = talking(at_rest());
    app.dispatch(PaneAct::ToggleSide(0));
    told(&mut app, &mut wire, asks(1));
    assert!(side(&app), "beside it, both are seen");

    app.set_window_bounds(0.0, 0.0, 560.0, 700.0);
    app.state.settings.sidebar_open = false;
    told(&mut app, &mut wire, asks(2));
    assert!(!side(&app));
    app.dispatch(PaneAct::ToggleSide(0));
    assert!(side(&app), "opened again, it stays");
    told(&mut app, &mut wire, asks(3));
    assert!(!side(&app), "the next one closes it too");
}

/// Its conversation is read by its own id, takes what it changes in place, and
/// leaves nothing to write in until its lead is back.
#[test]
fn a_sub_agent_opens_in_place_of_its_agent_and_takes_no_words() {
    let runs = json!({"id": "a1", "kind": "agent", "name": "Find other callers", "since": 1});
    let (_tmp, mut app, mut wire) = talking(with(json!({"running": [runs]})));
    app.dispatch(PaneAct::ToggleSide(0));
    let open = app.render().find_layer("side row Find other callers").unwrap().action.clone();
    app.dispatch(open.unwrap());
    let (id, call) = wire.call();
    let Call::Read { what, unit, pane, .. } = call else { panic!("{call:?}") };
    assert_eq!((what.as_str(), unit.as_str(), pane), ("child", "a1", Some(7)));
    let item =
        |id: &str, kind: &str, text: &str| json!({"id": id, "kind": kind, "at": 1, "text": text});
    let page = |items: Value, after: &str| json!({"conversation": {"readable": true, "items": items, "before": null, "after": after}});
    let first = json!([item("0.0", "person", "Find them."), item("1.0", "agent", "Look")]);
    wire.answer(id, page(first, "9-2"));
    pumped(&mut app, |a| a.render().find_layer("msg find other callers").is_some());

    let tree = app.render();
    let head = text(&tree, "sub agent head");
    assert!(head.starts_with("‹ claude Find other callers working · "), "{head}");
    assert!(text(&tree, "msg you").starts_with("CLAUDE ASKED"));
    assert!(tree.find_layer("Send").is_none(), "it takes no words");
    assert_eq!(app.typing.focus, Focus::Terminal);

    app.follow_conversations(std::time::Instant::now() + std::time::Duration::from_secs(5));
    let calls = wire.calls().into_iter();
    let mut reads = calls.filter(|(_, c)| matches!(c, Call::Read { what, .. } if what == "child"));
    let (id, call) = reads.next().expect("what it adds is read while it is open");
    assert!(matches!(call, Call::Read { after: Some(after), .. } if after == "9-2"));
    wire.answer(id, page(json!([item("1.0", "agent", "Looking.")]), "9-3"));
    pumped(&mut app, |a| text(&a.render(), "msg find other callers").ends_with("Looking."));

    // Over, it stays open; nothing told of it any more, its agent is back.
    let done = json!({"id": "a1", "name": "Find other callers", "since": 1, "at": 61_001, "how": "finished"});
    told(&mut app, &mut wire, with(json!({"done": [done]})));
    assert!(text(&app.render(), "sub agent head").ends_with("finished · 1 min"));
    let back = app.render().find_layer("back to its agent").unwrap().action.clone().unwrap();
    app.dispatch(back);
    let tree = app.render();
    assert!(tree.find_layer("sub agent head").is_none());
    assert_eq!(app.typing.focus, Focus::Message);

    let open = tree.find_layer("side row Find other callers").unwrap().action.clone();
    app.dispatch(open.unwrap());
    assert!(app.render().find_layer("sub agent head").is_some());
    told(&mut app, &mut wire, at_rest());
    assert!(app.render().find_layer("sub agent head").is_none());
}

#[test]
fn while_it_works_the_button_stops_the_turn_and_sends_once_words_are_typed() {
    let (_tmp, mut app, mut wire) = talking(with(json!({"turn": true, "eval": {"is": "works"}})));
    let tree = app.render();
    assert_eq!(text(&tree, "eval line said"), "Eval when claude finishes");
    assert!(off(&tree, "terminal button"), "its terminal opens once no turn runs");
    assert!(tree.find_layer("Send").is_none());
    let stop = tree
        .find_layer("The agent works. Stop everything it runs")
        .unwrap()
        .action
        .clone()
        .unwrap();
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
            json!({"is": "found", "eval": "evl_2", "found": "5 to look at, 1 not checked"}),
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
    assert_eq!(app.typing.focus, Focus::Terminal, "a request never takes the keyboard");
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
    let waits = Some(weft_core::turns::Turn::Waiting);
    let mut row = Row::of("claude", "s7", State::Running, waits, 41_460_000);
    row.pane = Some(7);
    app.store.clients[0].sessions.push(row);
    assert!(text(&app.render(), "request").contains("11:31"), "and since when it waits");
    assert!(off(&tree, "btn Proceed"), "nothing is chosen");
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
    app.store.conversations.insert((weft(), 7), vec![]);
    let kept = text(&app.render(), "answered");
    assert!(kept.starts_with("You allowed cargo publish --dry-run once, "), "{kept}");
}

#[test]
fn a_turn_nobody_prompted_says_over_it_what_began_it() {
    let woken = json!([
        {"at": 2_000, "kind": "command", "name": "cargo test\necho", "how": "failed"},
        {"at": 4_000, "kind": "wake", "name": "Look at the build again"},
        {"at": 6_000, "kind": "agent", "name": ""},
    ]);
    let (_tmp, mut app, _wire) = talking(with(json!({"woken": woken})));
    let said = |id: &str, at: i64| json!({"id": id, "kind": "agent", "at": at, "text": format!("said {id}")});
    let step = json!({"id": "s", "kind": "step", "at": 4_500, "tool": "Read", "arg": "a.rs"});
    let items = json!([said("1", 1_000), said("2", 3_000), step, said("3", 5_000)]);
    app.store.conversations.insert((weft(), 7), serde_json::from_value(items).unwrap());
    let all = text(&app.render(), "pane conversation");
    let at = |what: &str| all.find(what).unwrap_or_else(|| panic!("{what}: {all}"));
    let order = [
        "said 1",
        "cargo test",
        "failed",
        "said 2",
        "Timer · Look at the build again",
        "Read",
        "said 3",
        "Sub agent",
        "ended",
    ];
    assert!(order.windows(2).all(|w| at(w[0]) < at(w[1])), "{all}");
}

#[test]
fn words_in_place_of_a_yes_deny_and_go_to_the_agent() {
    let ask = json!([{"id": 4, "child": null, "tool": "Bash", "input": {},
                      "command": "rm it", "for_session": true}]);
    let (_tmp, mut app, mut wire) = talking(with(json!({"turn": true, "asks": ask})));
    app.typing.focus = Focus::Request(0);
    app.request_field(0).unwrap().set_text("move it instead");
    app.typed();
    does(&mut app, SessionAct::Proceed);
    let no = SessionVerb::Answer { ask: 4, allow: false, for_session: false, picked: vec![] };
    let words = SessionVerb::Prompt { text: "move it instead".into(), step: None, files: vec![] };
    assert_eq!(asked(&mut wire), vec![no, words]);
    told(&mut app, &mut wire, with(json!({"turn": true})));
    assert_eq!(app.typing.focus, Focus::Message, "the keyboard goes back to the message field");
}

#[test]
fn a_yes_to_a_plan_shows_what_else_it_allows() {
    let ask = json!([{"id": 4, "child": null, "plan": "# The plan",
                      "also": {"allowedPrompts": [{"tool": "Bash", "prompt": "run tests"}]}}]);
    let (_tmp, app, _wire) = talking(with(json!({"turn": true, "asks": ask})));
    let tree = app.render();
    assert_eq!(text(&tree, "request plan"), "The plan");
    let also = text(&tree, "request also");
    assert!(also.contains("allowedPrompts") && also.contains("run tests"), "{also}");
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

/// The person cannot put a question away, nor write past it: the field of its
/// agent keeps what they wrote and takes nothing, until it is answered or its
/// turn is stopped.
#[test]
fn a_question_stays_until_it_is_answered_and_its_agent_takes_no_words() {
    let ask = |id: u64, command: &str| {
        json!([{"id": id, "child": null, "tool": "Bash", "input": {},
                "command": command, "for_session": true}])
    };
    let (_tmp, mut app, mut wire) = talking(at_rest());
    app.message_field().set_text("then push");
    told(&mut app, &mut wire, with(json!({"turn": true, "asks": ask(4, "rm it")})));
    let tree = app.render();
    assert!(tree.find_layer("btn Close request").is_none());
    let foot = text(&tree, "composer");
    assert!(foot.contains("then push") && foot.contains("Answer claude first"), "{foot}");
    for layer in ["steps", "attach a file"] {
        assert!(off(&tree, layer), "{layer}");
    }
    assert_ne!(app.typing.focus, Focus::Message);
    app.dispatch(PaneAct::SendMessage);
    app.give(&weft(), 7, vec![Given::File("/w/a.log".into())]);
    assert_eq!(asked(&mut wire), vec![], "nothing goes past it");
    assert!(app.added(&weft(), 7).is_empty());
    let stop = act(&tree, "The agent works. Stop everything it runs");
    app.dispatch(stop);
    assert_eq!(asked(&mut wire), vec![SessionVerb::Cancel]);
    // Another request is asked afresh.
    does(&mut app, SessionAct::Choose { part: 0, option: 1, many: false });
    told(&mut app, &mut wire, with(json!({"turn": true, "asks": ask(5, "rm that")})));
    let tree = app.render();
    assert!(text(&tree, "request").contains("rm that") && off(&tree, "btn Proceed"));
    // Answered, the field is the person's again, with their draft.
    told(&mut app, &mut wire, at_rest());
    assert_eq!((app.typing.focus, app.message_text()), (Focus::Message, "then push"));
}

/// One agent's question is its own: the field of another takes words.
#[test]
fn an_agent_that_asks_keeps_no_other_from_a_message() {
    let ask = json!([{"id": 4, "child": null, "tool": "Bash", "input": {},
                      "command": "rm it", "for_session": true}]);
    let (_tmp, mut app, mut wire) = talking(with(json!({"turn": true, "asks": ask})));
    let other = with(json!({"pane": 8, "harness": "codex", "session": "s8"}));
    wire.event(Event::Session { state: other });
    pumped(&mut app, |a| a.store.clients[0].agent(8).is_some());
    app.ensure_tab_in_active_pane(SavedPaneTab { project: weft(), pane: 8 });
    app.settle();
    wire.calls();
    assert_eq!(app.typing.focus, Focus::Message);
    app.message_field().set_text("go on");
    app.dispatch(PaneAct::SendMessage);
    let sent = wire.calls().into_iter().map(|(_, c)| c);
    let verb = SessionVerb::Prompt { text: "go on".into(), step: None, files: vec![] };
    assert!(sent.collect::<Vec<_>>().contains(&Call::Session { pane: 8, verb }));
}

/// An answer that could not be taken, or whose daemon went, leaves the
/// question there, as it was chosen.
#[test]
fn a_question_is_back_when_its_answer_was_not_taken() {
    let ask = json!([{"id": 4, "child": null, "tool": "Bash", "input": {},
                      "command": "rm it", "for_session": true}]);
    let (_tmp, mut app, mut wire) = talking(with(json!({"turn": true, "asks": ask})));
    let answer = |app: &mut WeftDesktopApp| {
        does(app, SessionAct::Choose { part: 0, option: 0, many: false });
        does(app, SessionAct::Proceed);
        assert!(app.render().find_layer("request").is_none(), "it is on its way");
    };
    answer(&mut app);
    let (id, _) = wire.call();
    wire.refuse(id, "no");
    pumped(&mut app, |a| a.render().find_layer("request").is_some());
    assert!(!off(&app.render(), "btn Proceed"), "as it was chosen");

    answer(&mut app);
    drop(wire);
    pumped(&mut app, |a| !a.store.clients[0].is_connected());
    app.settle();
    assert!(app.render().find_layer("request").is_some());
}

#[test]
fn what_the_app_asks_for_itself_opens_its_terminal() {
    for (state, title, field) in [
        (json!({"runs": "untrusted"}), "claude needs to know you trust this folder", false),
        (json!({"hooks_to_review": 2}), "claude has 2 hooks to review", true),
        (json!({"servers_to_review": 1}), "claude has 1 MCP server to review", true),
    ] {
        let (_tmp, mut app, mut wire) = talking(with(state));
        let tree = app.render();
        assert!(text(&tree, "request").starts_with(title), "{title}");
        // It says which folder it asks about.
        let folder = tree.find_layer("request folder").map(Element::all_text);
        assert_eq!(folder.as_deref(), (!field).then_some("/work/weft"), "{title}");
        assert_eq!(tree.find_layer("composer").is_some(), field, "{title}");
        assert_eq!(tree.find_layer("eval line").is_some(), field, "{title}: it asks nothing of it");
        assert_eq!(
            app.typing.focus == Focus::Message,
            field,
            "nothing is typed where nothing shows"
        );
        does(&mut app, SessionAct::Proceed);
        assert!(matches!(asked(&mut wire)[..], [SessionVerb::Terminal { .. }]), "{title}");
    }
}

#[test]
fn the_terminal_says_which_session_it_is() {
    let (_tmp, mut app, _wire) = talking(with(json!({"runs": "terminal"})));
    let mut row = Row::of("claude", "s7", State::Running, None, 41_460_000);
    (row.pane, row.title) = (Some(7), Some("fix login".into()));
    app.store.clients[0].sessions.push(row);
    assert_eq!(text(&app.render(), "terminal head"), "claude fix login");
}

#[test]
fn an_agent_making_a_team_has_no_eval_line() {
    let (_tmp, mut app, _wire) = talking(with(json!({})));
    assert!(app.render().find_layer("eval line").is_some());
    app.store.clients[0].weaves.push(crate::team::TeamView::read(&json!({
        "weave": "research", "draft": true, "agents": [],
        "making": {"pane": 7, "kind": "new", "files": {}}})));
    let tree = app.render();
    assert!(tree.find_layer("eval line").is_none() && tree.find_layer("composer").is_some());
}

#[test]
fn the_terminal_stands_in_place_of_the_line_and_the_field() {
    let (_tmp, mut app, mut wire) = talking(with(json!({"runs": "terminal"})));
    let tree = app.render();
    assert_eq!(text(&tree, "terminal head"), "claude weft", "a session with no title yet");
    assert!(tree.find_layer("terminal").is_some() && tree.find_layer("composer").is_none());
    assert!(tree.find_layer("eval line").is_none());
    assert!(tree.find_layer("pane conversation").is_some(), "the conversation stays");
    assert_eq!(app.typing.focus, Focus::Terminal, "it has every key");
    app.message_field().set_text("a draft");
    does(&mut app, SessionAct::Terminal);
    assert_eq!(asked(&mut wire), vec![SessionVerb::Back]);
    told(&mut app, &mut wire, at_rest());
    assert_eq!(app.typing.focus, Focus::Message);
    assert!(app.render().find_layer("composer").unwrap().all_text().contains("a draft"));
}

#[test]
fn only_what_an_agent_at_work_said_since_it_was_asked_has_its_circle() {
    let (_tmp, mut app, _wire) = talking(with(json!({"turn": true})));
    let mut items = vec![
        json!({"id": "1.0", "kind": "person", "text": "Fix it"}),
        json!({"id": "2.0", "kind": "agent", "text": "Done."}),
    ];
    let mut circled = |items: &Vec<Value>| {
        let items = serde_json::from_value(json!(items)).unwrap();
        app.store.conversations.insert((weft(), 7), items);
        text(&app.render(), "msg claude").contains('●')
    };
    assert!(circled(&items));
    items.push(json!({"id": "3.0", "kind": "person", "text": "Now the docs"}));
    assert!(!circled(&items));
}

/// An agent in front whose every name and word is longer than its place.
pub(crate) fn long_words(app: &mut WeftDesktopApp, wire: &mut Wire, asks: bool) {
    let word = "a-name-with-no-space-in-it-".repeat(12);
    let questions = json!([{"text": word, "many": false,
                            "options": [{"label": word, "about": word}]}]);
    let state = with(json!({
        "model": word, "models": [{"id": word, "name": word}],
        "asks": if asks { json!([{"id": 1, "child": null, "questions": questions}]) } else { json!([]) },
        "inbox": [{"id": "a", "text": word, "at": 1_700_000_000_000_i64, "state": "not_sent"}]}));
    told(app, wire, state);
    app.ensure_tab_in_active_pane(SavedPaneTab { project: weft(), pane: 7 });
    app.settle();
    let said = |id: &str, kind: Kind, tool: Option<&str>| Item {
        command: None,
        id: id.into(),
        kind,
        at: None,
        text: Some(word.clone()),
        tool: tool.map(str::to_string),
        arg: tool.map(|_| word.clone()),
        call: None,
        failed: None,
        files: Vec::new(),
        refs: vec![],
        sent: None,
        mentions: vec![],
    };
    let items = vec![said("1:0", Kind::Person, None), said("2:0", Kind::Agent, None)];
    app.store.conversations.insert((weft(), 7), items);
    app.message_field().set_text(&word);
}

#[test]
fn one_terminal_is_shown_and_moving_to_another_pane_leaves_it_as_it_is() {
    let (_tmp, mut app, mut wire) = talking(with(json!({"runs": "terminal"})));
    let other = with(json!({"pane": 8, "harness": "codex", "session": "s8", "runs": "terminal"}));
    wire.event(Event::Session { state: other });
    pumped(&mut app, |a| a.store.clients[0].agent(8).is_some());
    app.ensure_tab_in_active_pane(SavedPaneTab { project: weft(), pane: 8 });
    app.dispatch(PaneAct::SplitRight(0));
    app.settle();
    wire.calls();
    let drawn = |app: &mut WeftDesktopApp| {
        let tree = app.render();
        let all = super::tests::every(&tree);
        let heads = all.iter().filter(|e| e.layer_name.as_deref() == Some("terminal head"));
        heads.map(|e| e.all_text()).collect::<Vec<_>>()
    };
    assert_eq!(drawn(&mut app), ["codex weft"]);
    app.dispatch(PaneAct::Focus(0));
    assert_eq!(drawn(&mut app), ["claude weft"]);
    let sent = wire.calls().into_iter().map(|(_, c)| c);
    let wrote = |c: &Call| matches!(c, Call::Session { .. } | Call::Input { .. });
    assert_eq!(sent.filter(wrote).count(), 0, "neither is ended or written to");
}

/// A size given while the terminal still opened reached no terminal.
#[test]
fn a_terminal_that_has_opened_is_told_its_size() {
    let (_tmp, mut app, mut wire) = talking(with(json!({"runs": "opening"})));
    app.resize_pane(&weft(), 7, 13, 100);
    told(&mut app, &mut wire, with(json!({"runs": "terminal"})));
    wire.calls();
    app.resize_pane(&weft(), 7, 13, 100);
    let sizes = wire.calls().into_iter().filter(|(_, c)| matches!(c, Call::Resize { .. })).count();
    assert_eq!(sizes, 1);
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

/// What did not reach its agent stands at the end of the conversation, each
/// with why and what can be done, and in the bell where the person has to act.
#[test]
fn what_its_agent_does_not_have_stands_in_the_conversation_until_the_person_acts() {
    let one = |id: &str, text: &str, state: &str| json!({"id": id, "text": text, "at": 1_700_000_000_000_i64, "state": state});
    let mut gone = one("a", "run the tests", "not_sent");
    gone["gone"] = json!("colours.png");
    let inbox =
        json!([gone, one("b", "then push", "unconfirmed"), one("c", "and rest", "waiting")]);
    let (_tmp, mut app, mut wire) = talking(with(json!({"inbox": inbox, "runs": "terminal"})));
    let shown = |app: &WeftDesktopApp| {
        let tree = app.render();
        let all = super::tests::every(&tree);
        let of = |e: &&&Element| {
            e.layer_name.as_deref() == Some("msg you") && e.find_layer("message state").is_some()
        };
        all.iter().filter(of).map(|e| e.all_text()).collect::<Vec<_>>()
    };
    let all = shown(&app);
    for (at, words, why) in [
        (0, "run the tests", "! Not sent · colours.png is gone"),
        (1, "then push", "? Unconfirmed · claude may have it"),
        (2, "and rest", "○ Waiting · goes when claude’s terminal closes"),
    ] {
        assert!(all[at].contains(words) && all[at].contains(why), "{:?}", all[at]);
    }
    let of = |n: &crate::notices::Notice| n.id.starts_with("message ");
    let told_of: Vec<_> =
        app.notices().into_iter().filter(of).map(|n| (n.title, n.state)).collect();
    use weft_core::notice::State as Is;
    let send_again = ("Send your message again?".to_string(), Is::Asks);
    let not_sent = ("Your message was not sent".to_string(), Is::Failed);
    assert!(told_of.contains(&send_again) && told_of.contains(&not_sent), "{told_of:?}");
    assert_eq!(told_of.len(), 2, "one that waits asks nothing: {told_of:?}");

    // Sent again only by the person, and only where a session takes it.
    assert!(off(&app.render(), "Send again"));
    told(&mut app, &mut wire, with(json!({"inbox": inbox})));
    let again = act(&app.render(), "Send again");
    app.dispatch(again);
    let send = SessionVerb::Inbox { id: "b".into(), act: "send".into() };
    assert_eq!(asked(&mut wire), vec![send]);

    // Back in the field, before what is typed there.
    app.message_field().set_text("typed since");
    does(&mut app, SessionAct::Message { id: "b".into(), act: "edit" });
    let (id, call) = wire.call();
    assert!(matches!(call, Call::Session { verb: SessionVerb::Inbox { .. }, .. }));
    wire.answer(id, json!({"text": "then push", "files": ["/w/a.log"]}));
    pumped(&mut app, |a| a.message_text().starts_with("then push"));
    assert_eq!(app.message_field().text(), "then push\ntyped since");
    assert_eq!(app.added(&weft(), 7)[0].name, "a.log");

    // Delete asks first: what was not sent is gone for good.
    does(&mut app, SessionAct::Message { id: "a".into(), act: "delete" });
    let sure = app.render().find_layer("Sure dialog").expect("asked first").all_text();
    assert!(sure.contains("Delete this message?"), "{sure}");
    app.dispatch(crate::action::BarAct::Proceed);
    assert_eq!(asked(&mut wire), vec![SessionVerb::Inbox { id: "a".into(), act: "delete".into() }]);
}

#[test]
fn a_staged_send_that_is_declined_is_back_in_its_field() {
    let (_tmp, mut app, mut wire) = talking(at_rest());
    wire.event(Event::Pending {
        id: "pnd_1".into(),
        pane: 7,
        what: "Ready to send to claude".into(),
        why: String::new(),
        payload: b"ship it".to_vec(),
        go: None,
    });
    pumped(&mut app, |a| !a.store.clients[0].waiting.is_empty());
    app.message_field().set_text("typed since");
    wire.calls();
    app.dispatch(BarAct::Resolve { project: weft(), pending: "pnd_1".into(), answer: Answer::No });
    let (id, call) = wire.call();
    assert!(matches!(call, Call::Resolve { yes: false, .. }));
    wire.answer(id, json!({"text": "ship it"}));
    pumped(&mut app, |a| a.message_text().starts_with("ship it"));
    assert_eq!(app.message_field().text(), "ship it\ntyped since");
}

#[test]
fn a_message_that_was_refused_is_back_in_its_field() {
    let (_tmp, mut app, mut wire) = talking(at_rest());
    app.message_field().set_text("hello");
    app.dispatch(PaneAct::SendMessage);
    let (id, _) = wire.call();
    wire.refuse(id, "the agent takes nothing now");
    pumped(&mut app, |a| a.acts.failed.is_some());
    assert_eq!(app.message_field().text(), "hello");
}

#[test]
fn a_message_shows_from_the_moment_it_is_sent_and_once() {
    let at = 1_700_000_000_000_i64;
    let sending = json!([{"id": "a", "text": "fix it", "at": at, "state": "handed"}]);
    let (_tmp, mut app, mut wire) = talking(with(json!({"sending": sending})));
    let key = (weft(), 7);
    app.store.conversations.insert(key.clone(), vec![]);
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
        files: Vec::new(),
        refs: vec![],
        sent: None,
        mentions: vec![],
    };
    app.store.conversations.insert(key, vec![said]);
    app.landed(&weft(), 7);
    assert_eq!(mine(&app), 1, "its record has it");
}

/// Two messages a moment apart: the record has the first, and the second waits
/// for its turn. The first is not taken for it, and it stays shown.
#[test]
fn a_message_sent_right_after_another_shows_while_it_waits_for_its_turn() {
    let at = 1_700_000_000_000_i64;
    let sending = json!([{"id": "b", "text": "and the tests", "at": at + 900, "state": "handed"}]);
    let (_tmp, mut app, mut wire) = talking(with(json!({"turn": true, "sending": sending})));
    let page = |app: &mut WeftDesktopApp, said: &[(i64, &str)]| {
        let item = |(n, (at, t)): (usize, &(i64, &str))| json!({"id": format!("{n}.0"), "kind": "person", "at": at, "text": t});
        let items: Vec<_> = said.iter().enumerate().map(item).collect();
        let page = json!({"conversation": {"before": null, "after": "99", "items": items}});
        let then = crate::daemon::Then::Conversation { pane: 7 };
        app.take_answer(
            &weft(),
            crate::daemon::Answered { then, act: None, answer: Ok(page), code: String::new() },
        );
        app.render().all_text().matches("and the tests").count()
    };
    assert_eq!(page(&mut app, &[(at, "fix it")]), 1, "on its way");
    told(&mut app, &mut wire, with(json!({"turn": true})));
    assert_eq!(page(&mut app, &[(at, "fix it")]), 1, "taken, and not in the record yet");
    // The app's clock is a little behind.
    assert_eq!(page(&mut app, &[(at, "fix it"), (at + 600, "and the tests")]), 1);
    assert!(app.store.clients[0].view(7).unwrap().landed.is_empty(), "the record has it");
}

/// A long stretch of work after a message: the newest page starts after it,
/// and an older one has it. It is not shown again under what came since.
#[test]
fn a_message_from_before_the_page_that_is_read_is_not_put_at_its_end() {
    let at = 1_700_000_000_000_i64;
    let sending = json!([{"id": "a", "text": "fix it", "at": at, "state": "handed"}]);
    let (_tmp, mut app, mut wire) = talking(with(json!({"turn": true, "sending": sending})));
    told(&mut app, &mut wire, with(json!({"turn": true})));
    assert_eq!(app.store.clients[0].view(7).unwrap().landed.len(), 1, "taken");
    let page = json!({"conversation": {"before": "90", "after": "99", "items": [
        {"id": "95.0", "kind": "agent", "at": at + 600_000, "text": "Still at it."}]}});
    let then = crate::daemon::Then::Conversation { pane: 7 };
    let read = crate::daemon::Answered { then, act: None, answer: Ok(page), code: String::new() };
    app.take_answer(&weft(), read);
    let shown = app.render().all_text();
    assert!(shown.contains("Still at it.") && !shown.contains("fix it"), "{shown}");
}

/// An app that says it took a message only once its record has it: shown
/// once from then on, before its conversation is read again.
#[test]
fn a_message_its_record_had_before_it_was_taken_shows_once() {
    let at = 1_700_000_000_000_i64;
    let sending = json!([{"id": "a", "text": "fix it", "at": at, "state": "handed"}]);
    let (_tmp, mut app, mut wire) = talking(with(json!({"turn": true, "sending": sending})));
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
        files: Vec::new(),
        refs: vec![],
        sent: None,
        mentions: vec![],
    };
    app.store.conversations.insert((weft(), 7), vec![said]);
    let mine = |app: &WeftDesktopApp| app.render().all_text().matches("fix it").count();
    assert_eq!(mine(&app), 1);
    told(&mut app, &mut wire, with(json!({"turn": false})));
    assert_eq!(app.store.clients[0].view(7).unwrap().landed.len(), 1, "taken");
    assert_eq!(mine(&app), 1, "and its record has it");
}

/// An app whose record has no times: what was said there before is not taken
/// for a message it has not written yet, and the message is, once it is there.
#[test]
fn a_message_stays_until_a_record_without_times_has_its_words() {
    let at = 1_700_000_000_000_i64;
    let sending = json!([{"id": "a", "text": "/plan fix it", "at": at, "state": "handed"}]);
    let (_tmp, mut app, mut wire) = talking(with(json!({"turn": true, "sending": sending})));
    told(&mut app, &mut wire, with(json!({"turn": true})));
    let page = |app: &mut WeftDesktopApp, said: &[&str]| {
        let item = |(n, t): (usize, &&str)| json!({"id": format!("{n}.0"), "kind": "person", "at": null, "text": t});
        let items: Vec<_> = said.iter().enumerate().map(item).collect();
        let page = json!({"conversation": {"before": null, "after": "99", "items": items}});
        let then = crate::daemon::Then::Conversation { pane: 7 };
        app.take_answer(
            &weft(),
            crate::daemon::Answered { then, act: None, answer: Ok(page), code: String::new() },
        );
        app.render().all_text().matches("fix it").count()
    };
    assert_eq!(page(&mut app, &["hello", "and then"]), 1, "still to be written");
    assert_eq!(page(&mut app, &["hello", "and then", "fix it"]), 1, "its record has it");
    assert!(app.store.clients[0].view(7).unwrap().landed.is_empty());
}

/// Some apps say that they took a message only as its turn ends, with it in
/// their record all along.
#[test]
fn a_message_its_conversation_has_is_not_shown_as_sending_too() {
    let at = 1_700_000_000_000_i64;
    let sending = json!([{"id": "a", "text": "fix it", "at": at, "state": "handed"},
        {"id": "b", "text": "then that", "at": at, "state": "waiting"}]);
    let (_tmp, mut app, _wire) = talking(with(json!({"turn": true, "sending": sending})));
    let said = |text: &str, at| Item {
        command: None,
        id: format!("{at}:0"),
        kind: Kind::Person,
        at: Some(at),
        text: Some(text.into()),
        tool: None,
        arg: None,
        call: None,
        failed: None,
        files: Vec::new(),
        refs: vec![],
        sent: None,
        mentions: vec![],
    };
    let key = (weft(), 7);
    let count = |app: &WeftDesktopApp, text| app.render().all_text().matches(text).count();
    app.store.conversations.insert(key.clone(), vec![said("before", at - 60_000)]);
    assert_eq!((count(&app, "fix it"), count(&app, "sending")), (1, 2));
    app.store.conversations.get_mut(&key).unwrap().push(said("fix it", at + 500));
    assert_eq!((count(&app, "fix it"), count(&app, "sending")), (1, 1));
    assert_eq!(count(&app, "then that"), 1, "not handed over, so it is not in there");
}

#[test]
fn a_model_is_picked_from_the_apps_own_list() {
    let (_tmp, mut app, mut wire) = talking(at_rest());
    does(&mut app, SessionAct::Menu(FootMenu::Model));
    let panel = "CLAUDE’S MODELS Opus 5.5 ✓ Haiku 5.5 EFFORT low high";
    assert_eq!(text(&app.render(), "model panel"), panel);
    assert_eq!(asked(&mut wire), [SessionVerb::Limits], "looked at, they are asked again");
    does(&mut app, SessionAct::Model("haiku".into()));
    let pick = |model: Option<&str>, effort: Option<&str>| SessionVerb::Pick {
        model: model.map(Into::into),
        effort: effort.map(Into::into),
    };
    assert_eq!(asked(&mut wire), vec![pick(Some("haiku"), None)]);
    assert!(app.render().find_layer("model panel").is_none(), "picked, the panel goes");
    let level = |app: &WeftDesktopApp, id: &str| {
        app.render().find_layer(&format!("effort {id}")).unwrap().aria_selected == Some(true)
    };
    does(&mut app, SessionAct::Menu(FootMenu::Model));
    assert!(level(&app, "high"));
    asked(&mut wire);
    does(&mut app, SessionAct::Effort("low".into()));
    assert_eq!(asked(&mut wire), vec![pick(None, Some("low"))]);
    assert!(level(&app, "low"), "the slider stays where it was let go");

    // A model with no levels shows none; one with no list is words.
    told(&mut app, &mut wire, with(json!({"models": [], "effort": null, "efforts": []})));
    let tree = app.render();
    assert!(off(&tree, "Model"));
    assert_eq!(text(&tree, "Model"), "opus");
}

#[test]
fn how_full_the_conversation_is_and_the_limits_stand_with_the_model() {
    let resets = crate::tree_view::now_millis() + 24 * 3_600_000;
    let used = json!({"context": {"used": 124_000, "size": 200_000},
        "limits": [
            {"minutes": 300, "percent": 41, "resets": null},
            {"minutes": 10_080, "model": "Fable"},
            {"group": "Gemini models", "minutes": 10_080, "percent": 20, "resets": resets}],
        "models": [], "efforts": [], "effort": null});
    let (_tmp, mut app, mut wire) = talking(with(used));
    assert_eq!(text(&app.render(), "Model"), "opus 62%");
    does(&mut app, SessionAct::Menu(FootMenu::Model));
    let panel = text(&app.render(), "model panel");
    let said = "CONTEXT This conversation 62% full LIMITS 5-hour limit 59% left \
                Week · Fable not known Gemini models Week 80% left · resets ";
    assert!(panel.starts_with(said), "{panel}");
    // None of it told, there is nothing to open.
    told(&mut app, &mut wire, with(json!({"models": [], "efforts": [], "effort": null})));
    assert!(off(&app.render(), "Model"));
}

#[test]
fn while_the_machine_is_not_heard_from_the_draft_stays_and_nothing_goes() {
    let (_tmp, mut app, wire) = talking(with(json!({"eval": {"is": "check", "files": 2}})));
    app.message_field().set_text("a draft");
    wire.hang_up();
    pumped(&mut app, |a| !a.store.clients[0].is_connected());
    let tree = app.render();
    assert_eq!(text(&tree, "eval line state"), "not known yet");
    assert!(off(&tree, "Eval") && off(&tree, "Send") && off(&tree, "terminal button"));
    assert!(tree.find_layer("composer").unwrap().all_text().contains("a draft"));
}

/// What an Eval of this session would read, as weftd answers it.
pub(super) fn review() -> Value {
    json!({"unit": "session:s7", "agent": "claude", "works": false, "review": {
        "open": null, "completed": null, "unit": "session:s7", "revision": "r1",
        "start": {"from": "unit", "eval_id": null, "at": "2026-10-08T09:00:00Z"},
        "cutoff": "2026-10-08T11:24:00Z", "files": {}, "unattributed": ["notes.md"],
        "gaps": ["No test covers the sign-in page."],
        "to_read": {"files": 3, "not_read": 1}, "messages": 2, "decisions": 2}})
}

fn eval_calls(wire: &mut Wire) -> Vec<Call> {
    let calls = wire.calls().into_iter().map(|(_, c)| c);
    calls.filter(|c| matches!(c, Call::EvalOpen { .. })).collect()
}

/// Eval pressed on the line, and its read answered with `read`.
pub(super) fn eval_asked(app: &mut WeftDesktopApp, wire: &mut Wire, read: Result<Value, &str>) {
    does(app, SessionAct::Eval);
    let (id, _) = super::waiting_tests::call_of(
        wire,
        |c| matches!(c, Call::Read { what, unit, .. } if what == "review" && unit == "session:s7"),
    );
    match read {
        Ok(v) => wire.answer(id, v),
        Err(why) => wire.refuse(id, why),
    }
    pumped(app, |a| matches!(&a.dialogs.bar, BottomBarState::EvalAsk(ask) if ask.reads.is_some()));
}

#[test]
fn the_eval_dialog_says_what_is_read_and_proceed_sends_what_it_showed() {
    let ready = with(json!({"eval": {"is": "check", "files": 3}}));
    let (_tmp, mut app, mut wire) = talking(ready);
    offered(&mut app);
    app.message_field().set_text("a draft");
    does(&mut app, SessionAct::Eval);
    let dialog = app.render().find_layer("Eval dialog").unwrap().clone();
    assert!(off(&dialog, "btn Proceed"), "nothing to send until it is read");
    assert!(dialog.all_text().contains(words::word("wait.opening_eval_line")));
    app.dispatch(BarAct::Cancel);

    eval_asked(&mut app, &mut wire, Ok(review()));
    let dialog = app.render().find_layer("Eval dialog").unwrap().clone();
    let said = dialog.all_text();
    for line in [
        "Eval this session?",
        "claude’s work to",
        "3 files",
        "changed since the session began",
        "your 2 messages here",
        "and 2 earlier decisions in weft",
        "No test covers the sign-in page.",
        "notes.md",
        // The session's model; with no medium it keeps the session's effort.
        "Opus 5.5 high",
    ] {
        assert!(said.contains(line), "{line} in {said}");
    }
    assert!(eval_calls(&mut wire).is_empty(), "nothing starts before Proceed");

    // Another reader has its own model; this one's can be picked.
    app.dispatch(BarAct::EvalMenu(EvalMenu::Readers));
    let list = text(&app.render(), "pick list");
    assert!(list.contains("this session’s"), "{list}");
    app.dispatch(BarAct::EvalMenu(EvalMenu::Models));
    app.dispatch(BarAct::EvalModel("haiku".into()));
    let dialog = app.render().find_layer("Eval dialog").unwrap().clone();
    assert!(dialog.all_text().contains("Haiku 5.5"));
    assert_eq!(text(&dialog, "eval effort"), "medium", "Balanced's, which haiku has");
    app.dispatch(BarAct::EvalMenu(EvalMenu::Efforts));
    assert!(text(&app.render(), "pick list").contains("low"), "the efforts are haiku's");
    app.dispatch(BarAct::EvalEffort("medium".into()));
    app.dispatch(BarAct::EvalProceed);
    let sent = eval_calls(&mut wire);
    let [Call::EvalOpen { unit, harness, model, effort, .. }] = &sent[..] else {
        panic!("one Eval: {sent:?}")
    };
    assert_eq!(
        (unit.as_str(), harness.as_deref(), model.as_deref(), effort.as_deref()),
        ("session:s7", Some("claude"), Some("haiku"), Some("medium"))
    );
    let tree = app.render();
    assert!(tree.find_layer("Eval dialog").is_none());
    // Its page opens at once, its steps under way, until it has an id.
    let page = tree.find_layer("sheet EvalOpening").expect("its page");
    assert!(page.all_text().contains(words::word("wait.opening_eval_line")), "{}", page.all_text());
    assert!(page.find_layer("arc 0 now").is_some());
    // Its session goes on under it, as under any Eval's page.
    assert!(page.find_layer("eval line state").is_some());
    app.dispatch(BarAct::EvalProceed);
    assert!(eval_calls(&mut wire).is_empty(), "no dialog, nothing sent again");
    let opening = app.store.clients[0].owed_calls().find_map(|(id, then, _)| {
        matches!(then, Then::Working(w) if w.doing == Doing::Opening).then_some(id)
    });
    wire.answer(opening.expect("opening"), json!({"eval": "evl_1"}));
    pumped(
        &mut app,
        |a| matches!(a.places.page(), Some(ActiveSheet::EvalView { eval, .. }) if eval == "evl_1"),
    );
    // Back to the session, as it was.
    app.dispatch(SheetAct::Back);
    assert!(app.places.page().is_none());
    assert_eq!(app.message_field().text(), "a draft");
}

#[test]
fn an_eval_that_cannot_be_read_or_has_nothing_to_read_does_not_start() {
    let (_tmp, mut app, mut wire) = talking(with(json!({"eval": {"is": "check", "files": 3}})));
    eval_asked(&mut app, &mut wire, Err("Git answered nothing"));
    let dialog = app.render().find_layer("Eval dialog").unwrap().clone();
    assert!(dialog.find_layer("failed").unwrap().all_text().contains("Git answered nothing"));
    assert!(off(&dialog, "btn Proceed"));
    app.dispatch(BarAct::EvalProceed);
    assert!(eval_calls(&mut wire).is_empty(), "nothing read, nothing opened");

    let mut none = review();
    none["review"]["to_read"]["files"] = json!(0);
    app.dispatch(BarAct::Cancel);
    eval_asked(&mut app, &mut wire, Ok(none));
    assert!(off(&app.render(), "btn Proceed"));
    app.dispatch(BarAct::Cancel);
    assert!(app.render().find_layer("Eval dialog").is_none());
    assert!(eval_calls(&mut wire).is_empty(), "Close starts nothing");
}

/// The page of evl_3, an Eval of this session, its Seal as given.
pub(super) fn eval_page(sealed: Option<&str>) -> (tempfile::TempDir, WeftDesktopApp, Wire) {
    let found = json!({"is": "found", "eval": "evl_3", "found": "5 to look at"});
    let (tmp, mut app, mut wire) = talking(with(json!({"eval": found})));
    let record = &mut app.store.clients[0].work.record;
    let e = record.evals.iter_mut().find(|e| e.id == "evl_3").unwrap();
    e.of = Some(serde_json::from_value(json!({"unit": "session:s7", "revision": "r"})).unwrap());
    if let Some(d) = sealed {
        let mut seal = super::tests::seal("sel_9", 9, Some("evl_3"));
        seal.disposition = d.into();
        record.seals.push(seal);
    }
    does(&mut app, SessionAct::OpenEval("evl_3".into()));
    let mut view = super::tests::an_eval_view();
    view.agent = "claude".into();
    super::tests::answer_view(&mut app, &mut wire, &view);
    (tmp, app, wire)
}

#[test]
fn an_evals_page_keeps_the_agents_foot_and_quotes_into_its_field() {
    let (_tmp, mut app, mut wire) = eval_page(None);
    let tree = app.render();
    let page = tree.find_layer("sheet EvalView").unwrap();
    assert!(text(page, "eval scope").starts_with("claude’s work to"));
    assert_eq!(text(page, "fact eval.seal"), "SEAL none yet");
    assert!(page.find_layer("btn Undo").is_none());
    assert!(page.find_layer("composer").is_some(), "its session's field is under it");
    assert!(off(page, "eval line said"), "its page is open already");

    app.message_field().set_text("Look at this");
    let quote = page.find_layer("link quote").unwrap().action.clone().unwrap();
    app.dispatch(quote);
    let field = app.message_field().text().to_string();
    assert!(field.starts_with("Look at this\n\n> "), "{field}");
    assert_eq!(app.typing.focus, Focus::Message);
    assert!(asked(&mut wire).is_empty(), "quoted, not sent");

    let seal = app.render().find_layer("btn Seal").unwrap().action.clone().unwrap();
    app.dispatch(seal);
    assert!(matches!(app.dialogs.bar, BottomBarState::SealDisposition { .. }));
}

#[test]
fn only_rejected_work_offers_to_be_put_back() {
    let (_tmp, app, wire) = eval_page(Some("accepted"));
    let page = app.render().find_layer("sheet EvalView").unwrap().clone();
    assert!(page.find_layer("btn Seal").is_none() && page.find_layer("btn Undo").is_none());
    drop((app, wire));

    let (_tmp, mut app, mut wire) = eval_page(Some("rejected"));
    let undo = app.render().find_layer("btn Undo").unwrap().action.clone().unwrap();
    app.dispatch(undo);
    super::waiting_tests::call_of(
        &mut wire,
        |c| matches!(c, Call::Read { what, unit, .. } if what == "commits" && unit == "evl_3"),
    );
}

/// The sample app with that agent in front of codex's, on a wire.
fn two_tabs(state: Value) -> (tempfile::TempDir, WeftDesktopApp, Wire) {
    let (tmp, mut app, mut wire) = talking(state);
    app.state.panes.groups[0].tabs.retain(|t| t.pane == 7);
    app.state.panes.groups[0].active_tab = 0;
    let codex = json!({"pane": 8, "harness": "codex", "folder": "/work/weft", "runs": "headless",
                       "turn": true});
    wire.event(Event::Session { state: codex });
    pumped(&mut app, |a| a.store.clients[0].agent(8).is_some());
    app.ensure_tab_in_active_pane(SavedPaneTab { project: weft(), pane: 8 });
    app.dispatch(PaneAct::SelectTab { group: 0, tab: 0 });
    wire.calls();
    (tmp, app, wire)
}

#[test]
fn a_tabs_menu_ends_its_agent_once_the_person_says_so() {
    let (_tmp, mut app, mut wire) = two_tabs(at_rest());
    let menu = |app: &mut WeftDesktopApp, tab: usize| {
        app.dispatch(PaneAct::TabMenu { group: 0, tab });
        app.render().find_layer("tab menu").unwrap().clone()
    };
    let shown = menu(&mut app, 0);
    let rows: Vec<String> =
        shown.children.iter().map(Element::all_text).filter(|t| !t.is_empty()).collect();
    assert_eq!(
        rows,
        [
            "New claude session",
            "Close tab",
            "Close other tabs",
            "Close tabs to the right",
            "End claude…"
        ]
    );
    app.dispatch(act(&shown, "tab menu End"));
    let bar = app.render().find_layer("End agent bar").unwrap().clone();
    assert!(bar.all_text().starts_with("End claude? Its conversation stays here"));
    assert!(asked(&mut wire).is_empty(), "asked first");
    app.dispatch(act(&bar, "btn End"));
    assert_eq!(asked(&mut wire), vec![SessionVerb::End]);
    assert!(app.render().find_layer("End agent bar").is_none());

    told(&mut app, &mut wire, with(json!({"runs": "ended"})));
    let ended = menu(&mut app, 0);
    assert!(ended.find_layer("tab menu End").is_none());
    assert!(ended.find_layer("tab menu Review").is_none());
    assert!(ended.find_layer("tab menu New session").is_some());
}

#[test]
fn a_tab_has_the_shape_its_agent_stands_by_and_an_agent_at_work_its_name_so() {
    let (_tmp, mut app, mut wire) = two_tabs(at_rest());
    let tabs = |app: &WeftDesktopApp| text(&app.render(), "tabs");
    assert_eq!(tabs(&app), "○ claude ✕ ● codex ✕", "{}", tabs(&app));
    told(&mut app, &mut wire, with(json!({"signed_out": true})));
    assert!(tabs(&app).starts_with('■'), "{}", tabs(&app));
}

/// Side by side, an ended agent and a running one each keep their place, and
/// what sits under them is for the one in front.
#[test]
fn an_ended_agent_splits_as_any_other_and_the_foot_follows_the_pane_in_front() {
    let (_tmp, mut app, _wire) = two_tabs(with(json!({"runs": "ended"})));
    app.dispatch(PaneAct::SplitRight(0));
    assert_eq!(app.state.panes.groups.len(), 2, "split off");
    let foot = |app: &mut WeftDesktopApp, pane: usize| {
        app.dispatch(PaneAct::Focus(pane));
        let shown = app.render();
        (shown.find_layer("btn Resume").is_some(), shown.find_layer("composer").is_some())
    };
    let ended = app.state.panes.focused_group;
    assert_eq!(foot(&mut app, ended), (true, false), "Resume and no field");
    assert_eq!(foot(&mut app, 1 - ended), (false, true), "the field and no Resume");
    assert_eq!(foot(&mut app, ended), (true, false));
}

/// Named as the list names it: in its tab, over the panes and in the field.
#[test]
fn an_agent_is_called_by_its_title_and_by_its_app_while_it_has_none() {
    let (_tmp, mut app, _wire) = two_tabs(at_rest());
    let long = "Bring the readme up to date with every change since May";
    let mut row = Row::of("claude", "s7", State::Running, None, 41_460_000);
    (row.pane, row.title) = (Some(7), Some(format!("{long}\nand more")));
    app.store.clients[0].sessions.push(row);
    let shown = app.render();
    assert_eq!(text(&shown, "tabs"), format!("○ {long} ✕ ● codex ✕"));
    let field = shown.find_layer("composer").unwrap();
    let said = field.children[0].children[1].children[0].placeholder.as_deref();
    assert_eq!(said, Some(format!("Message {long}…").as_str()));
    // A title already shortened ends once.
    app.store.clients[0].sessions.last_mut().unwrap().title = Some(format!("{long}…"));
    let shown = app.render();
    let field = shown.find_layer("composer").unwrap();
    let said = field.children[0].children[1].children[0].placeholder.as_deref();
    assert_eq!(said, Some(format!("Message {long}…").as_str()));
    // The pointer shows the whole sentence, on its tab and in the list.
    let sentence = format!("{long} 2026, and say who made it");
    app.store.clients[0].sessions.last_mut().unwrap().whole = Some(sentence.clone());
    let shown = app.render();
    let pointed = |el: &Element| {
        let of = |e: &Element| e.attrs.iter().find(|(k, _)| k == "title").map(|(_, v)| v.clone());
        el.children.iter().find_map(of)
    };
    let tab = &shown.find_layer("tabs").unwrap().children[0];
    assert_eq!(pointed(tab).as_ref(), Some(&sentence));
    let row = shown.find_layer(&format!("row agent claude {long}…")).unwrap();
    let name = row.find_layer("agent name").unwrap();
    assert!(name.attrs.contains(&("title".into(), sentence)), "{:?}", name.attrs);
    app.dispatch(PaneAct::SplitRight(0));
    let bar = text(&app.render(), "split toolbar");
    assert!(bar.starts_with(&format!("2 PANES · ACTIVE: {long}")), "{bar}");
}

#[test]
fn quitting_names_what_goes_on_and_close_quits_nothing() {
    let (_tmp, mut app, mut wire) = two_tabs(at_rest());
    app.dispatch(crate::action::WindowAct::RequestQuit);
    let bar = app.render().find_layer("Quit Weft bar").unwrap().clone();
    assert!(bar.all_text().starts_with("Quit Weft? codex is still running"), "{}", bar.all_text());
    app.dispatch(bar.find_layer("btn Close").unwrap().action.clone().unwrap());
    assert!(!app.quit_requested && app.dialogs.bar == BottomBarState::None);

    told(&mut app, &mut wire, with(json!({"turn": true})));
    app.dispatch(crate::action::WindowAct::RequestQuit);
    let bar = text(&app.render(), "Quit Weft bar");
    assert!(bar.contains("claude and codex are still running"), "{bar}");
}

#[test]
fn while_the_machine_is_not_heard_from_nothing_is_said_to_stand_as_it_did() {
    let (_tmp, mut app, wire) = two_tabs(with(json!({"eval": {"is": "check", "files": 3}})));
    app.message_field().set_text("now show it on the account page");
    assert!(app.render().find_layer("last heard").is_none());
    wire.hang_up();
    pumped(&mut app, |a| !a.store.clients[0].is_connected());

    let tree = app.render();
    let said = text(&tree, "last heard");
    assert!(said.starts_with("Last heard from at "), "{said}");
    assert!(said.ends_with("What happened since is not shown yet. Your draft stays here."));
    assert_eq!(text(&tree, "eval line said"), "Eval not known yet");
    assert!(off(&tree, "Eval") && off(&tree, "Send") && off(&tree, "terminal button"));
    assert_eq!(text(&tree, "tabs").matches('?').count(), 2, "{}", text(&tree, "tabs"));
    app.message_field().type_text(", too");
    app.dispatch(PaneAct::SendMessage);
    assert_eq!(app.message_field().text(), "now show it on the account page, too");
}

/// A login that is asked for, and the number its call goes by.
fn login_asked(wire: &mut Wire) -> Option<(u64, String)> {
    wire.calls().into_iter().find_map(|(id, call)| match call {
        Call::Setup { act, harness, .. } if act == "sign_in" => Some((id, harness)),
        _ => None,
    })
}

#[test]
fn an_agent_signed_out_is_signed_in_with_its_app_s_login_under_settings() {
    let (_tmp, mut app, mut wire) = talking(at_rest());
    app.message_field().set_text("my draft");
    told(&mut app, &mut wire, with(json!({"signed_out": true})));
    app.dispatch(act(&app.render(), "btn Proceed"));
    let (id, harness) = login_asked(&mut wire).expect("its login");
    assert_eq!(harness, "claude");

    let page = app.render();
    assert_eq!(
        text(&page, "harness Claude Code"),
        "● Claude Code Signing in, in the terminal below Close"
    );
    assert_eq!(text(&page, "terminal head"), "claude login sign-in");
    assert!(page.find_layer("tree").is_none(), "Settings has the window");
    assert!(page.find_layer("bell").is_none());

    // What it prints is shown, and the keyboard is its.
    wire.event(Event::Output { pane: weft_proto::SIGN_IN, seq: 1, bytes: b"code?".to_vec() });
    pumped(&mut app, |a| {
        a.signing_in().is_some_and(|(_, p)| p.screen()[0].iter().any(|c| c.text.starts_with('?')))
    });
    app.send_active_pane_input(b"1234\r");
    let typed = wire
        .calls()
        .into_iter()
        .any(|(_, c)| c == Call::Input { pane: weft_proto::SIGN_IN, bytes: b"1234\r".to_vec() });
    assert!(typed);

    // An older login's end is not this one's.
    app.dispatch(SheetAct::SignIn { app: "claude".into(), account: String::new() });
    let (newer, _) = login_asked(&mut wire).unwrap();
    wire.answer(id, json!({}));
    wire.event(Event::Turbo { on: true });
    pumped(&mut app, |a| a.store.clients[0].turbo);
    assert!(app.signing_in().is_some());

    // It is over: the terminal goes, what is typed then goes to no agent
    // behind the page, and Back is the agent with its draft.
    wire.answer(newer, json!({}));
    pumped(&mut app, |a| a.signing_in().is_none());
    wire.calls();
    app.send_active_pane_input(b"5678\r");
    let typed = wire.calls().into_iter().any(|(_, c)| matches!(c, Call::Input { .. }));
    assert!(!typed, "typed into a terminal nobody sees");
    assert!(app.render().find_layer("docked terminal").is_none());
    app.dispatch(act(&app.render(), "settings back"));
    assert_eq!(app.message_field().text(), "my draft");
}

#[test]
fn leaving_settings_or_close_ends_the_login() {
    for close in ["btn Close sign-in", "settings back"] {
        let (_tmp, mut app, mut wire) = talking(at_rest());
        app.dispatch(SheetAct::SignIn { app: "codex".into(), account: String::new() });
        assert!(login_asked(&mut wire).is_some());
        app.dispatch(act(&app.render(), close));
        let ended = wire.calls().into_iter();
        let ended =
            ended.filter(|(_, c)| matches!(c, Call::Setup { act, .. } if act == "sign_in_close"));
        assert_eq!((ended.count(), app.signing_in().is_none()), (1, true), "{close}");
    }
}

/// The reader closes when the Eval is done with it: the person is on the
/// page they watched it from, not in an empty project.
#[test]
fn a_watched_reader_that_closes_goes_back_to_its_evals_page() {
    let (_tmp, mut app, mut wire) = talking(at_rest());
    app.store.clients[0].opened = true;
    let page = ActiveSheet::EvalView { project: weft(), eval: "evl_3".into(), at: Vec::new() };
    for (reader, own_tab_stays) in [(20, true), (21, false)] {
        let state = with(json!({"pane": reader, "session": "r", "judge": "evl_3"}));
        wire.event(Event::Session { state: state.clone() });
        pumped(&mut app, |a| a.store.clients[0].agent(reader).is_some());
        if !own_tab_stays {
            // The reader's is the only tab there is.
            app.state.panes.groups.clear();
        }
        app.places.open(page.clone());
        app.dispatch(SheetAct::WatchJudge { project: weft(), pane: reader });
        assert_eq!(app.active_tab().map(|t| t.pane), Some(reader), "it is watched");
        assert!(app.places.page().is_none(), "with the panes in front");
        assert!(app.back_name().is_some(), "and a way back");

        let mut closed = state;
        closed["runs"] = json!("closed");
        wire.event(Event::Session { state: closed });
        pumped(&mut app, |a| a.store.clients[0].agent(reader).is_none());
        assert_eq!(app.places.page(), Some(&page), "tab stays: {own_tab_stays}");
        let read = wire.calls().into_iter().find(|(_, c)| {
            matches!(c, Call::Read { what, unit, .. } if what == "eval" && unit == "evl_3")
        });
        let (id, _) = read.expect("read again: it may be done");
        wire.answer(id, json!({}));
        let then = Then::EvalView { eval: "evl_3".into() };
        pumped(&mut app, |a| a.store.clients[0].read.contains_key(&then));
        app.store.clients[0].read.clear();
    }
}

/// The ring picks a step for one message and closes; the step then has its
/// place, and a press on it takes it off. The field is as it was after the send.
#[test]
fn a_step_picked_on_the_ring_goes_with_one_message() {
    use weft_core::steps::Step;
    let (_tmp, mut app, mut wire) = talking(at_rest());
    let said = |app: &WeftDesktopApp| {
        let tree = app.render();
        tree.find_layer("step picked").map(Element::all_text)
    };
    assert!(app.render().find_layer("ring").is_none());
    app.message_field().set_text("Move the parser");
    app.dispatch(act(&app.render(), "steps"));
    app.dispatch(act(&app.render(), "step review"));
    assert!(app.render().find_layer("ring").is_none(), "one press picks");
    assert_eq!(said(&app).as_deref(), Some("Review"));
    assert!(app.render().find_layer("steps").is_none(), "in the ring's place");
    app.dispatch(act(&app.render(), "step picked"));
    assert_eq!((app.message_text(), said(&app)), ("Move the parser", None), "the words stay");

    // A click beside the ring closes it with none, and so does typing.
    for closes in ["popover backdrop", ""] {
        app.dispatch(act(&app.render(), "steps"));
        assert!(app.render().find_layer("ring").is_some());
        match closes {
            "" => app.typed(),
            layer => app.dispatch(act(&app.render(), layer)),
        }
        assert!(app.render().find_layer("ring").is_none());
        assert_eq!(said(&app), None);
    }
    app.dispatch(act(&app.render(), "steps"));
    app.dispatch(act(&app.render(), "step plan"));
    assert!(asked(&mut wire).is_empty());

    app.dispatch(PaneAct::SendMessage);
    let (id, call) = wire.call();
    let text = "Move the parser".to_string();
    let verb = SessionVerb::Prompt { text, step: Some(Step::Plan), files: vec![] };
    assert_eq!(call, Call::Session { pane: 7, verb });
    assert_eq!((app.message_text(), said(&app)), ("", None), "a normal message again");
    wire.refuse(id, "/goal takes 4000 characters");
    pumped(&mut app, |a| a.acts.failed.is_some());
    assert_eq!((app.message_text(), said(&app).as_deref()), ("Move the parser", Some("Plan")));
}

/// A message sent with a step shows the person's words, and all that was sent
/// once they open it.
#[test]
fn a_steps_message_shows_the_words_and_opens_to_all_that_was_sent() {
    let sent = json!({"step": "plan", "command": "/plan", "rules": ["Keep it short.", "Stop."]});
    let sending = json!([{"id": "a", "text": "Move it", "at": 1_700_000_000_000_i64,
        "state": "handed", "sent": sent}]);
    let (_tmp, mut app, _wire) = talking(with(json!({"sending": sending})));
    let item = json!({"id": "1:0", "kind": "person", "text": "Fix it", "sent": sent});
    let item: Item = serde_json::from_value(item).unwrap();
    app.store.conversations.insert((weft(), 7), vec![item]);
    for (n, words) in [(0, "Fix it"), (1, "Move it")] {
        let message = |app: &WeftDesktopApp| {
            let tree = app.render();
            let talk = tree.find_layer("pane conversation").unwrap();
            let said = |el: &&Element| el.layer_name.as_deref() == Some("msg you");
            talk.children.iter().filter(said).nth(n).unwrap().clone()
        };
        let folded = message(&app).all_text();
        assert!(folded.contains("YOU Plan") && folded.contains("▸ 2 rules"), "{folded}");
        assert!(folded.contains(words) && !folded.contains("/plan"), "{folded}");
        app.dispatch(act(&message(&app), "step sent"));
        let whole = text(&message(&app), "step sent whole");
        assert_eq!(whole, format!("/plan {words}\n\nKeep it short.\nStop."));
    }
}

/// Settings › Steps changes one rule or one app's command through the daemon,
/// and shows what the app will get as it is typed.
#[test]
fn settings_change_a_steps_rules_and_commands() {
    let (_tmp, mut app, mut wire) = talking(at_rest());
    let rules = json!([{"text": "Keep it short.", "on": true}, {"text": "Stop.", "on": false}]);
    let codex = json!({"command": "/x", "only": ["/plan", "/goal"]});
    let plan = json!({"step": "plan", "rules": rules, "changed": true,
        "commands": {"claude": {"command": "/plan"}, "codex": codex}});
    app.store.clients[0].config = Some(json!({"machine": {}, "steps": [plan]}));
    app.places.open(ActiveSheet::Settings { tab: SettingsTab::Steps });
    let mut set = |app: &mut WeftDesktopApp| match wire.call() {
        (id, Call::ConfigSet { key, value, .. }) => {
            wire.answer(id, json!({}));
            app.settle();
            (key.join("."), value)
        }
        (_, other) => panic!("{other:?}"),
    };
    app.dispatch(SheetAct::StepApp("claude".into()));
    assert_eq!(text(&app.render(), "step gets"), "/plan your message Keep it short.");
    app.dispatch(act(app.render().find_layer("rule 1").unwrap(), "setting switch"));
    let on = json!([{"text": "Keep it short.", "on": true}, {"text": "Stop.", "on": true}]);
    assert_eq!(set(&mut app), ("steps.plan.rules".into(), Some(on)));

    app.dispatch(act(&app.render(), "edit rule"));
    assert_eq!(app.settings.field.text(), "Keep it short.");
    app.settings.field.set_text("Two lines.");
    assert_eq!(text(&app.render(), "step gets"), "/plan your message Two lines.");
    app.dispatch(SheetAct::CommitSetting);
    let edited = json!([{"text": "Two lines.", "on": true}, {"text": "Stop.", "on": false}]);
    assert_eq!(set(&mut app).1, Some(edited));
    app.dispatch(act(&app.render(), "add rule"));
    app.settings.field.set_text("Say why.");
    app.dispatch(SheetAct::CommitSetting);
    assert_eq!(set(&mut app).1.unwrap()[2], json!({"text": "Say why.", "on": true}));
    app.dispatch(act(&app.render(), "edit rule"));
    app.settings.field.set_text("");
    app.dispatch(SheetAct::CommitSetting);
    assert_eq!(set(&mut app).1, Some(json!([{"text": "Stop.", "on": false}])), "emptied, it goes");

    app.dispatch(act(&app.render(), "step command"));
    app.settings.field.set_text("");
    app.dispatch(SheetAct::CommitSetting);
    let command = ("steps.plan.commands.claude".to_string(), Some(json!("")));
    assert_eq!(set(&mut app), command, "no command: the rules alone");
    app.dispatch(SheetAct::StepApp("codex".into()));
    let only = text(&app.render(), "step command only");
    assert_eq!(only, "Codex takes /plan, /goal here. It reads anything else as words.");
    app.dispatch(act(&app.render(), "reset step"));
    assert_eq!(set(&mut app), ("steps.plan".into(), None));
}

/// Files show at once over the words and go with them once all are ready.
#[test]
fn files_added_to_a_message_go_with_it_once_they_are_ready() {
    let (_t, mut app, mut wire) = talking(at_rest());
    let given = |path: &str| Given::File(path.into());
    app.give(&weft(), 7, vec![given("/w/shot.png"), given("/w/a.log"), given("/w/gone")]);
    let tree = app.render();
    assert_eq!(text(&tree, "added files"), "shot.png a.log gone");
    let add = act(&tree, "attach a file");
    assert_eq!(add, Action::Pane(PaneAct::AttachFile));
    assert_eq!(app.typing.focus, Focus::Message);
    app.message_field().set_text("Why?");
    assert_eq!(app.render().find_layer("Send").unwrap().action, None, "none of them is ready");
    app.dispatch(PaneAct::SendMessage);
    assert_eq!(asked(&mut wire), vec![]);

    let ids: Vec<u64> = std::mem::take(&mut app.to_make_ready).iter().map(|(id, _)| *id).collect();
    app.made_ready(ids[0], Ok(("/w/shot.png".into(), None)));
    app.made_ready(ids[2], Err(std::io::ErrorKind::NotFound.into()));
    assert_eq!(app.acts.failed.as_deref(), Some("gone: No such file"));
    app.made_ready(ids[1], Ok(("/w/a.log".into(), None)));
    let off = act(&app.render(), "take off a.log");
    app.dispatch(off);
    app.dispatch(PaneAct::SendMessage);
    let (id, call) = wire.call();
    let files = vec![PathBuf::from("/w/shot.png")];
    let verb = SessionVerb::Prompt { text: "Why?".into(), step: None, files };
    assert_eq!(call, Call::Session { pane: 7, verb });
    assert!(app.added(&weft(), 7).is_empty() && app.message_text().is_empty());

    // Refused, it is back whole.
    wire.refuse(id, "not_running");
    pumped(&mut app, |a| a.message_text() == "Why?");
    assert_eq!(app.added(&weft(), 7)[0].name, "shot.png");

    // It goes with no words too.
    let ids: Vec<u64> = std::mem::take(&mut app.to_make_ready).iter().map(|(id, _)| *id).collect();
    ids.into_iter().for_each(|id| app.made_ready(id, Ok(("/w/shot.png".into(), None))));
    app.message_field().set_text("");
    app.dispatch(PaneAct::SendMessage);
    let files = vec![PathBuf::from("/w/shot.png")];
    let verb = SessionVerb::Prompt { text: String::new(), step: None, files };
    assert_eq!(asked(&mut wire), vec![verb]);
}

#[test]
fn an_agent_that_takes_no_message_takes_no_file() {
    let (_t, mut app, _wire) = talking(with(json!({"runs": "ended"})));
    app.give(&weft(), 7, vec![Given::File("/w/a.log".into())]);
    assert!(app.added(&weft(), 7).is_empty() && app.to_make_ready.is_empty());
}
