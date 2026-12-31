//! A message spoken into the field of the agent in front, and Settings ›
//! Voice.

use std::sync::mpsc::{Sender, channel};

use serde_json::json;
use weft_core::voice::{By, Row, Service, State, View};
use weft_proto::{Call, Event, VoiceAct};

use super::session_tests::{act, does, talking, text, told, with};
use super::tests::{Wire, pumped, wired_app};
use super::*;
use crate::action::{Focus, SessionAct, SettingsTab, SheetAct};
use crate::mic::{Got, Mic, No};

fn view(state: State) -> View {
    let row = |id: &str, name: &str, state| Row {
        id: id.into(),
        name: name.into(),
        size: 33_400_935,
        state,
        got: 13 << 20,
    };
    let packs = vec![
        row("en", "English", state),
        row("lt-lv", "Lithuanian, Latvian", State::None),
        row("vi", "Vietnamese", State::None),
    ];
    let service = Service {
        address: "https://api.openai.com/v1".into(),
        host: "api.openai.com".into(),
        model: "gpt-transcribe".into(),
        ..Default::default()
    };
    View { by: By::Computer, ready: state == State::Here, packs, service }
}

/// The agent in front, a language added, and what its microphone hears.
fn heard_by(draft: &str) -> (tempfile::TempDir, WeftDesktopApp, Wire, Sender<Got>) {
    let (tmp, mut app, mut wire) = talking(with(json!({})));
    wire.event(Event::Voice { view: view(State::Here) });
    pumped(&mut app, |a| a.store.clients[0].voice.is_some());
    let (tx, got) = channel();
    let mut mic = Some(Mic::of(got, channel().0));
    app.speech.open = Box::new(move || mic.take().expect("it opens once"));
    app.message_field().set_text(draft);
    (tmp, app, wire, tx)
}

fn asked(wire: &mut Wire) -> Vec<(u64, VoiceAct)> {
    let calls = wire.calls().into_iter();
    calls.filter_map(|(id, c)| if let Call::Voice(v) = c { Some((id, v)) } else { None }).collect()
}

/// The person presses the microphone, and the daemon gives it number 4.
fn speaks(app: &mut WeftDesktopApp, wire: &mut Wire) {
    app.dispatch(act(&app.render(), "speak"));
    let begun = asked(wire);
    assert!(matches!(begun[..], [(_, VoiceAct::Listen)]), "{begun:?}");
    wire.answer(begun[0].0, json!({"listening": 4}));
}

fn hears(wire: &mut Wire, text: &str, open: &str, done: bool, fault: Option<&str>) {
    let (text, open, fault) = (text.into(), open.into(), fault.map(str::to_string));
    wire.event(Event::Heard { listening: 4, text, open, done, fault });
}

#[test]
fn a_message_has_a_microphone_once_a_language_is_added() {
    let (_tmp, mut app, mut wire) = talking(with(json!({})));
    assert!(app.render().find_layer("speak").is_none(), "a daemon that says nothing of it");
    for (state, there) in [(State::Coming, false), (State::Here, true)] {
        wire.event(Event::Voice { view: view(state) });
        let now = view(state);
        pumped(&mut app, |a| a.store.clients[0].voice.as_ref() == Some(&now));
        assert_eq!(app.render().find_layer("speak").is_some(), there, "{state:?}");
    }
}

#[test]
fn what_is_said_stands_in_the_draft_at_the_caret_and_goes_when_sent() {
    let (_tmp, mut app, mut wire, says) = heard_by("Now and a test");
    app.message_field().select(4..4);
    says.send(Got::Sound(vec![1, 2])).unwrap();
    speaks(&mut app, &mut wire);
    pumped(&mut app, |a| a.speech.now.as_ref().is_some_and(|_| a.speaks_here()));

    // Its sound goes once it has a number, what came before that first.
    says.send(Got::Sound(vec![3, 4])).unwrap();
    hears(&mut wire, "show it", "on the", false, None);
    pumped(&mut app, |a| a.open_words().is_some());
    assert_eq!(app.message_field().text(), "Now show it on the and a test");
    assert_eq!(app.open_words(), Some(12..18), "the words that may change");
    let sound: Vec<u8> = asked(&mut wire)
        .into_iter()
        .flat_map(|(_, v)| match v {
            VoiceAct::Sound { listening: 4, sound } => sound,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(sound, [1, 2, 3, 4]);

    // It takes no keys and does not go while the person speaks.
    let page = app.render();
    assert_eq!(app.typing.focus, Focus::Terminal);
    assert!(page.find_layer("speak").is_none());
    assert!(page.find_layer("Send").unwrap().action.is_none());
    app.dispatch(PaneAct::SendMessage);
    assert_eq!(app.message_field().text(), "Now show it on the and a test");

    // A press on the wave ends it, once all it heard has gone.
    app.dispatch(act(&page, "wave"));
    says.send(Got::Sound(vec![5, 6])).unwrap();
    drop(says);
    app.pump();
    let last = asked(&mut wire);
    assert!(
        matches!(&last[..], [(_, VoiceAct::Sound { sound, .. }), (_, VoiceAct::Stop { listening: 4 })]
            if sound == &[5, 6]),
        "{last:?}"
    );
    assert!(app.render().find_layer("wave").unwrap().action.is_none(), "its last words come");
    hears(&mut wire, "show it on the page", "", true, None);
    pumped(&mut app, |a| a.speech.now.is_none());
    let field = app.message_field();
    assert_eq!((field.text(), field.cursor()), ("Now show it on the page and a test", 23));
    assert_eq!(app.typing.focus, Focus::Message);
    assert!(app.render().find_layer("Send").unwrap().action.is_some());
}

#[test]
fn what_is_said_replaces_the_words_picked_and_nothing_said_leaves_them() {
    for (said, stands) in [("green", "Make it green"), ("", "Make it blue")] {
        let (_tmp, mut app, mut wire, says) = heard_by("Make it blue");
        app.message_field().select(8..12);
        speaks(&mut app, &mut wire);
        pumped(&mut app, |a| a.speaks_here());
        does(&mut app, SessionAct::Speak);
        drop(says);
        hears(&mut wire, said, "", true, None);
        pumped(&mut app, |a| a.speech.now.is_none());
        assert_eq!(app.message_field().text(), stands);
    }
}

#[test]
fn a_question_ends_what_is_said_and_its_words_wait_in_the_draft() {
    let (_tmp, mut app, mut wire, says) = heard_by("");
    speaks(&mut app, &mut wire);
    pumped(&mut app, |a| a.speaks_here());
    let asks = json!([{"id": 4, "child": null, "tool": "Bash", "input": {}, "command": "ls",
                       "for_session": false}]);
    told(&mut app, &mut wire, with(json!({"asks": asks, "turn": true})));
    drop(says);
    app.pump();
    let last = asked(&mut wire);
    assert!(matches!(last[..], [(_, VoiceAct::Stop { listening: 4 })]), "{last:?}");
    hears(&mut wire, "Show it", "", true, None);
    pumped(&mut app, |a| a.speech.now.is_none());
    assert_eq!(app.message_field().text(), "Show it");
}

#[test]
fn a_microphone_that_is_not_allowed_says_so_and_where_to_allow_it() {
    for (no, said) in [
        (No::NotAllowed, "Microphone not allowed Open settings"),
        (No::Gone, "No microphone found"),
    ] {
        let (_tmp, mut app, mut wire, says) = heard_by("Now");
        says.send(Got::No(no)).unwrap();
        speaks(&mut app, &mut wire);
        pumped(&mut app, |a| a.speech.now.is_none());
        assert_eq!(text(&app.render(), "no microphone"), said);
        assert_eq!(app.message_field().text(), "Now");
        // Anything the person does next puts it away.
        app.dispatch(crate::action::WindowAct::ClosePopovers);
        assert!(app.render().find_layer("no microphone").is_none());
    }
}

#[test]
fn what_was_not_read_is_said_by_its_code_and_what_was_stays() {
    let (_tmp, mut app, mut wire, _says) = heard_by("");
    speaks(&mut app, &mut wire);
    hears(&mut wire, "Show it", "", true, Some("limit"));
    pumped(&mut app, |a| a.speech.now.is_none());
    assert_eq!(app.message_field().text(), "Show it");
    assert_eq!(app.acts.failed.as_deref(), Some("The service’s limit is reached"));

    let (_tmp, mut app, mut wire, _says) = heard_by("Now");
    app.dispatch(act(&app.render(), "speak"));
    let id = asked(&mut wire)[0].0;
    wire.refuse_as(id, "not_ready", "no language");
    pumped(&mut app, |a| a.speech.now.is_none());
    assert_eq!(app.acts.failed.as_deref(), Some("Set up Voice in Settings first"));
}

#[test]
fn the_words_read_stay_when_the_daemon_goes() {
    let (_tmp, mut app, mut wire, _says) = heard_by("");
    speaks(&mut app, &mut wire);
    hears(&mut wire, "Show", "it", false, None);
    pumped(&mut app, |a| a.open_words().is_some());
    wire.hang_up();
    pumped(&mut app, |a| a.speech.now.is_none());
    assert_eq!(app.message_field().text(), "Show it");
}

#[test]
fn a_language_is_found_added_and_removed_in_settings() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.store.clients[0].voice = Some(view(State::Here));
    app.places.open(ActiveSheet::Settings { tab: SettingsTab::Voice });
    let page = app.render();
    assert_eq!(text(&page, "where voice goes"), "Your voice stays on your devices.");
    assert_eq!(text(&page, "language en"), "English 32 MB");
    assert!(page.find_layer("language vi").is_none(), "only what was added");

    app.dispatch(act(&page, "add language"));
    app.setting_field_mut().unwrap().set_text("vi");
    let page = app.render();
    assert_eq!(text(&page, "languages found"), "Vietnamese 32 MB Lithuanian, Latvian 32 MB");
    assert!(page.find_layer("add language").is_none());
    app.dispatch(SheetAct::CommitSetting);
    app.dispatch(act(&app.render(), "add vi"));
    assert!(matches!(&asked(&mut wire)[..], [(_, VoiceAct::Add(id))] if id == "vi"));
    assert!(app.render().find_layer("find a language").is_none());

    app.dispatch(act(&app.render(), "remove en"));
    assert!(matches!(&asked(&mut wire)[..], [(_, VoiceAct::Remove(id))] if id == "en"));
    for (state, said) in [
        (State::Coming, "English 13 of 32 MB"),
        (State::Failed, "English Not downloaded Try again"),
    ] {
        app.store.clients[0].voice = Some(view(state));
        assert_eq!(text(&app.render(), "language en"), said);
    }
}

#[test]
fn a_service_is_set_up_in_settings_and_its_key_is_never_a_setting() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.store.clients[0].voice = Some(View { by: By::Service, ..view(State::None) });
    app.places.open(ActiveSheet::Settings { tab: SettingsTab::Voice });
    assert_eq!(text(&app.render(), "where voice goes"), "Your voice is sent to api.openai.com.");
    let set = |wire: &mut Wire| {
        let calls = wire.calls().into_iter().map(|(_, c)| c);
        calls.filter(|c| matches!(c, Call::ConfigSet { .. } | Call::Voice(_))).collect::<Vec<_>>()
    };
    let to = |key: &str, value: &str| Call::ConfigSet {
        scope: "machine".into(),
        key: vec!["voice".into(), key.into()],
        value: Some(json!(value)),
    };

    app.dispatch(act(&app.render(), "voice address field"));
    assert_eq!(app.settings.field.text(), "https://api.openai.com/v1");
    app.settings.field.set_text("http://example.com/v1");
    app.dispatch(SheetAct::CommitSetting);
    assert_eq!(set(&mut wire), [], "a voice does not go there unprotected");
    assert_eq!(app.acts.failed.as_deref(), Some("No such address or model"));
    app.dispatch(act(&app.render(), "voice address field"));
    app.settings.field.set_text("http://localhost:8000/v1/");
    app.dispatch(SheetAct::CommitSetting);
    assert_eq!(set(&mut wire), [to("address", "http://localhost:8000/v1")]);

    app.dispatch(act(&app.render(), "type key"));
    assert!(app.types_a_key());
    app.settings.field.set_text("sk-1");
    // A test keeps what is being typed first.
    app.dispatch(act(&app.render(), "btn Test"));
    let calls = [Call::Voice(VoiceAct::Key(Some("sk-1".into()))), Call::Voice(VoiceAct::Test)];
    assert_eq!(set(&mut wire), calls);
    assert_eq!(app.settings.field.text(), "");

    let v = app.store.clients[0].voice.as_mut().unwrap();
    (v.service.key, v.service.test) = (true, Some("key".into()));
    let page = app.render();
    assert_eq!(text(&page, "voice key"), "Key Saved on this computer Replace");
    assert_eq!(text(&page, "voice tested"), "The service did not accept the key");
    app.dispatch(act(&page, "remove key"));
    assert_eq!(set(&mut wire), [Call::Voice(VoiceAct::Key(None))]);
}
