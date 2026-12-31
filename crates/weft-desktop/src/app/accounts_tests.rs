//! The person's accounts of an app: picked at the start of an agent, named,
//! signed in to, set up and taken out of Weft in Settings.

use serde_json::{Value, json};
use weft_core::onboarding::View;
use weft_proto::{Call, Event};

use super::session_tests::{act, talking, text, with};
use super::tests::{Wire, pumped, wired_app};
use super::*;
use crate::action::{BarAct, SettingsTab, SheetAct, TreeAct};

fn weft() -> std::path::PathBuf {
    "/work/weft".into()
}

/// Claude with these accounts, and Codex, which can have none here.
fn setup(accounts: Value) -> View {
    let ready = json!({"ready": {"version": null}});
    let state = if accounts == json!([]) { json!("no_account") } else { ready.clone() };
    serde_json::from_value(json!({
        "last": {"/work/weft": {"claude": "x"}},
        "rows": [
            {"name": "claude", "title": "Claude Code", "program": "claude", "state": state,
             "accounts": accounts},
            {"name": "codex", "title": "Codex", "program": "codex", "state": ready},
        ],
        "configuration": "",
    }))
    .unwrap()
}

fn two() -> Value {
    json!([
        {"id": "own", "name": "Personal", "email": "ada@home.com",
         "state": {"ready": {"version": null}}},
        {"id": "x", "name": "Work", "email": "ada@studio.com",
         "state": {"ready": {"version": null}}},
    ])
}

fn with_accounts(accounts: Value) -> (tempfile::TempDir, WeftDesktopApp, Wire) {
    let (tmp, mut app, wire) = wired_app();
    app.store.clients[0].setup = Some(setup(accounts));
    (tmp, app, wire)
}

/// The act on an account that was asked: which, on which, and its text.
fn asked(wire: &mut Wire) -> (String, String, String) {
    let call = wire.calls().into_iter().find_map(|(_, call)| match call {
        Call::Setup { act, account, path, .. } if act != "look" => Some((act, account, path)),
        _ => None,
    });
    call.expect("a setup act")
}

#[test]
fn an_agent_starts_as_the_account_used_last_or_the_one_picked() {
    let (_tmp, mut app, mut wire) = with_accounts(two());
    let mut started = |app: &mut WeftDesktopApp| {
        app.dispatch(act(&app.render(), "btn Start"));
        match wire.call().1 {
            Call::StartSession { account, .. } => account,
            other => panic!("{other:?}"),
        }
    };
    let page = |app: &mut WeftDesktopApp| {
        app.dispatch(TreeAct::NewAgent(weft()));
        app.dispatch(SheetAct::PickStart { app: "claude".into(), account: None });
    };
    page(&mut app);
    let shown = app.render();
    assert_eq!(text(&shown, "accounts claude"), "Personal Work + Add an account");
    assert!(shown.find_layer("accounts codex").is_none());
    assert_eq!(started(&mut app).as_deref(), Some("x"), "used last");

    page(&mut app);
    app.dispatch(act(&app.render(), "start claude Personal"));
    assert_eq!(started(&mut app).as_deref(), Some("own"));

    // An app that has none to choose from.
    page(&mut app);
    app.dispatch(act(&app.render(), "start codex"));
    assert!(app.render().find_layer("accounts claude").is_none());
    assert_eq!(started(&mut app), None);
}

#[test]
fn an_account_that_cannot_start_says_why_and_is_not_picked() {
    let mut accounts = two();
    accounts[1]["state"] = json!("not_set_up");
    let (_tmp, mut app, _wire) = with_accounts(accounts);
    app.dispatch(TreeAct::NewAgent(weft()));
    app.dispatch(SheetAct::PickStart { app: "claude".into(), account: None });
    let page = app.render();
    assert_eq!(text(&page, "start claude Work"), "Work needs setting up");
    assert!(page.find_layer("start claude Work").unwrap().action.is_none());
    let start = act(&page, "btn Start");
    let own = Some("own".to_string());
    assert_eq!(
        start,
        TreeAct::StartAgent { project: weft(), harness: "claude".into(), account: own }.into()
    );
}

#[test]
fn a_new_account_is_named_then_signed_in_to_in_settings() {
    let (_tmp, mut app, mut wire) = with_accounts(two());
    app.dispatch(TreeAct::NewAgent(weft()));
    app.dispatch(SheetAct::PickStart { app: "claude".into(), account: None });
    app.dispatch(act(&app.render(), "add account"));

    // With no name nothing is asked.
    app.dispatch(act(&app.render(), "btn Name account"));
    assert!(wire.calls().is_empty());
    app.dispatch(act(&app.render(), "add account"));
    app.setting_field_mut().unwrap().set_text(" Studio ");
    app.dispatch(act(&app.render(), "btn Name account"));
    assert_eq!(asked(&mut wire), ("account_add".into(), String::new(), "Studio".into()));

    // Its login is in the terminal of Settings, and its row says so.
    let page = app.render();
    assert_eq!(text(&page, "account Studio"), "Studio Signing in, in the terminal below Close");
    assert_eq!(text(&page, "terminal head"), "claude login sign-in");
    app.dispatch(act(&page, "btn Close sign-in"));
    assert_eq!(asked(&mut wire).0, "sign_in_close");
    assert!(app.render().find_layer("account Studio").is_none());
}

#[test]
fn settings_say_how_each_account_stands_and_change_each_alone() {
    let mut accounts = two();
    accounts[1]["state"] = json!("not_set_up");
    let (_tmp, mut app, mut wire) = with_accounts(accounts);
    app.places.open(ActiveSheet::Settings { tab: SettingsTab::Apps });
    let page = app.render();
    assert_eq!(text(&page, "account Personal"), "Personal ada@home.com Ready");
    assert_eq!(
        text(&page, "account Work"),
        "Work ada@studio.com · Weft's plugin is not in it yet Set up"
    );
    app.dispatch(act(&page, "btn Set up claude"));
    assert_eq!(asked(&mut wire), ("run".into(), "x".into(), String::new()));

    // Another name, starting from the one it has.
    app.dispatch(act(&app.render(), "rename Work"));
    let field = app.setting_field_mut().unwrap();
    assert_eq!(field.text(), "Work");
    field.set_text("Studio");
    app.dispatch(SheetAct::CommitSetting);
    assert_eq!(asked(&mut wire), ("account_rename".into(), "x".into(), "Studio".into()));
    app.dispatch(act(&app.render(), "rename Work"));
    app.dispatch(act(&app.render(), "drop account name"));
    assert!(wire.calls().is_empty(), "left as it was");

    // Out of Weft, once the person said yes.
    app.dispatch(act(&app.render(), "remove Work"));
    let said = text(&app.render(), "Sure dialog");
    assert!(said.starts_with("Remove Work from Weft?"), "{said}");
    assert!(wire.calls().is_empty());
    app.dispatch(BarAct::Proceed);
    assert_eq!(asked(&mut wire), ("account_remove".into(), "x".into(), String::new()));
}

#[test]
fn an_app_with_no_account_left_says_so_and_offers_to_add_one() {
    let (_tmp, mut app, mut wire) = with_accounts(json!([]));
    assert_eq!(app.not_ready("claude"), Some("settings.apps.no_account"));
    app.places.open(ActiveSheet::Settings { tab: SettingsTab::Apps });
    let page = app.render();
    assert_eq!(text(&page, "harness Claude Code"), "■ Claude Code No account Add an account");
    app.dispatch(act(&page, "btn Add an account claude"));
    app.setting_field_mut().unwrap().set_text("Home");
    app.dispatch(SheetAct::CommitSetting);
    assert_eq!(asked(&mut wire), ("account_add".into(), String::new(), "Home".into()));
}

#[test]
fn an_agent_is_called_by_its_account_and_signs_in_to_that_one() {
    let work = json!({"id": "x", "name": "Work"});
    let (_tmp, mut app, mut wire) = talking(with(json!({"account": work})));
    app.store.clients[0].setup = Some(setup(two()));
    let page = app.render();
    assert!(text(&page, "tabs").contains("weft · claude Work"), "{}", text(&page, "tabs"));

    let state = with(json!({"account": work, "signed_out": true}));
    wire.event(Event::Session { state });
    pumped(&mut app, |a| a.store.clients[0].agent(7).is_some_and(|s| s.signed_out));
    app.dispatch(act(&app.render(), "btn Proceed"));
    assert_eq!(asked(&mut wire), ("sign_in".into(), "x".into(), String::new()));
    let row = text(&app.render(), "account Work");
    assert_eq!(row, "Work Signing in, in the terminal below Close");
}
