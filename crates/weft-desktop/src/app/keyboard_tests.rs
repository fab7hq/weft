//! The window worked by its keys alone: what Tab reaches, what Enter does,
//! and where the keyboard is after each.

use serde_json::{Value, json};
use weft_proto::SessionVerb;

use super::session_tests::{asked, does, eval_asked, eval_page, review, talking, told, with};
use super::*;
use crate::action::{Focus, FootMenu, SessionAct, WindowAct};
use crate::keys::Shortcut;

fn press(app: &mut WeftDesktopApp, keys: &[&str]) {
    for key in keys {
        match app.pressed(key) {
            Some(act) => app.dispatch(act),
            None => drop(app.key(key)),
        }
    }
}

/// The layer of what the keyboard is on.
fn on(app: &WeftDesktopApp) -> Option<String> {
    fn marked(el: &crate::gpui::Element) -> Option<String> {
        match el.marked {
            true => el.layer_name.clone(),
            false => el.children.iter().find_map(marked),
        }
    }
    marked(&app.render())
}

fn files_to_check() -> Value {
    with(json!({"eval": {"is": "check", "files": 3}}))
}

fn a_question() -> Value {
    with(
        json!({"asks": [{"id": 1, "child": null, "questions": [{"text": "Which way?", "many": false,
        "options": [{"label": "North", "about": ""}, {"label": "South", "about": ""}]}]}]}),
    )
}

#[test]
fn tab_goes_from_the_message_field_through_the_eval_line_and_back_to_it() {
    let (_tmp, mut app, _wire) = talking(files_to_check());
    assert_eq!(app.typing.focus, Focus::Message);
    press(&mut app, &["tab"]);
    assert_eq!((app.typing.focus, on(&app).as_deref()), (Focus::Button, Some("inbox button")));
    press(&mut app, &["tab"]);
    assert_eq!(on(&app).as_deref(), Some("Eval"));
    press(&mut app, &["shift-tab", "shift-tab"]);
    assert_eq!((app.typing.focus, on(&app)), (Focus::Message, None));
    // Escape gives the keyboard back to the message.
    press(&mut app, &["tab", "escape"]);
    assert_eq!(app.typing.focus, Focus::Message);
}

#[test]
fn a_menu_opens_with_enter_moves_with_the_arrows_and_gives_the_keyboard_back() {
    let (_tmp, mut app, mut wire) = talking(with(json!({})));
    press(&mut app, &["tab", "tab"]);
    press(&mut app, &["enter"]);
    assert_eq!(app.dialogs.menu, Some(Menu::Foot(FootMenu::Models)));
    assert_eq!(on(&app).as_deref(), Some("pick Opus 5.5"), "on the one in use");
    press(&mut app, &["down", "enter"]);
    let picked = SessionVerb::Pick { model: Some("haiku".into()), effort: None };
    assert_eq!(asked(&mut wire), [picked]);
    assert_eq!((app.dialogs.menu.clone(), on(&app).as_deref()), (None, Some("Model")));

    press(&mut app, &["enter", "escape"]);
    assert_eq!((app.dialogs.menu.clone(), on(&app).as_deref()), (None, Some("Model")));
    assert_eq!(asked(&mut wire), []);
}

#[test]
fn a_request_that_arrives_leaves_the_keyboard_and_the_arrows_and_proceed_answer_it() {
    let (_tmp, mut app, mut wire) = talking(with(json!({})));
    app.message_field().type_text("and then");
    told(&mut app, &mut wire, a_question());
    assert_eq!(app.typing.focus, Focus::Message, "a key meant for the draft never answers");

    let (running, waits) = (weft_core::sessions::State::Running, weft_core::turns::Turn::Waiting);
    let mut row = weft_core::sessions::Row::of("claude", "s7", running, Some(waits), 1);
    row.pane = Some(7);
    app.store.clients[0].sessions.push(row);
    app.shortcut(Shortcut::NextWaiting);
    assert_eq!(on(&app).as_deref(), Some("option North"));
    press(&mut app, &["down"]);
    assert_eq!(on(&app).as_deref(), Some("option South"));
    press(&mut app, &["tab"]);
    assert_eq!(app.typing.focus, Focus::Request(0));
    press(&mut app, &["tab", "tab"]);
    assert_eq!(on(&app).as_deref(), Some("btn Proceed"));
    press(&mut app, &["enter"]);
    assert!(matches!(asked(&mut wire).as_slice(), [SessionVerb::Answer { ask: 1, .. }]));
    told(&mut app, &mut wire, with(json!({"turn": true})));
    assert_eq!((app.typing.focus, app.message_text()), (Focus::Message, "and then"));
}

#[test]
fn the_eval_shortcut_is_its_button_and_the_dialog_gives_the_keyboard_back_to_it() {
    let (_tmp, mut app, mut wire) = talking(files_to_check());
    app.shortcut(Shortcut::Eval);
    eval_asked(&mut app, &mut wire, Ok(review()));
    assert!(matches!(app.dialogs.bar, BottomBarState::EvalAsk(_)));
    let window = app.render();
    assert!(
        window.children.iter().any(|c| c.layer_name.as_deref() == Some("Eval dialog")),
        "as wide"
    );
    assert_eq!(on(&app).as_deref(), Some("btn Close"), "on what changes nothing");
    press(&mut app, &["escape"]);
    assert!(matches!(app.dialogs.bar, BottomBarState::None));
    assert_eq!(on(&app).as_deref(), Some("Eval"));

    // With nothing to check the button is off, and so is its shortcut.
    told(&mut app, &mut wire, with(json!({})));
    assert_eq!(app.typing.focus, Focus::Message);
    app.shortcut(Shortcut::Eval);
    assert!(matches!(app.dialogs.bar, BottomBarState::None));
}

#[test]
fn a_dialog_the_person_opens_has_the_keyboard_on_what_changes_nothing() {
    let (_tmp, mut app, _wire) = talking(with(json!({"turn": true})));
    app.dispatch(WindowAct::RequestQuit);
    assert_eq!(on(&app).as_deref(), Some("btn Close"));
    press(&mut app, &["enter"]);
    assert!(matches!(app.dialogs.bar, BottomBarState::None) && !app.quit_requested);
    assert_eq!(app.typing.focus, Focus::Message);
}

#[test]
fn the_terminal_s_shortcut_opens_and_closes_it_and_it_takes_every_other_key() {
    let (_tmp, mut app, mut wire) = talking(with(json!({})));
    // Drawn on the light sheet, the terminal is told so.
    app.light = true;
    app.shortcut(Shortcut::Terminal);
    let opened = asked(&mut wire);
    assert!(matches!(opened.as_slice(), [SessionVerb::Terminal { light: true, .. }]), "{opened:?}");
    told(&mut app, &mut wire, with(json!({"runs": "terminal"})));
    assert_eq!(app.typing.focus, Focus::Terminal);
    for key in ["tab", "enter", "escape", "up"] {
        assert!(!app.key(key), "{key} is the terminal's");
    }
    app.shortcut(Shortcut::Terminal);
    assert_eq!(asked(&mut wire), [SessionVerb::Back]);
    told(&mut app, &mut wire, with(json!({})));
    assert_eq!(app.typing.focus, Focus::Message);
}

#[test]
fn an_evals_items_move_with_the_arrows_and_escape_leaves_its_page() {
    let (_tmp, mut app, _wire) = eval_page(None);
    let first = app.render();
    let picked = |el: &crate::gpui::Element| {
        let items = el.find_layer("eval items").expect("its items");
        fn find(el: &crate::gpui::Element) -> Option<String> {
            let own = el.layer_name.as_deref().filter(|l| l.ends_with(" picked"));
            own.map(String::from).or_else(|| el.children.iter().find_map(find))
        }
        find(items)
    };
    press(&mut app, &["down"]);
    assert_ne!(picked(&app.render()), picked(&first));
    press(&mut app, &["up"]);
    assert_eq!(picked(&app.render()), picked(&first));
    // In a draft the arrows are the caret's.
    app.message_field().type_text("no");
    assert!(!app.key("down"));
    press(&mut app, &["escape"]);
    assert!(app.places.page().is_none());
    assert_eq!(app.message_text(), "no");
}

#[test]
fn the_pointer_takes_the_keyboard_off_a_button() {
    let (_tmp, mut app, _wire) = talking(files_to_check());
    press(&mut app, &["tab"]);
    app.clicked();
    does(&mut app, SessionAct::Menu(FootMenu::Inbox));
    assert_eq!((app.typing.focus, on(&app)), (Focus::Message, None));
}
