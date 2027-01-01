//! The window without a screen.

use super::*;
use crate::app::tests::{Wire, start, wired_app};
use crate::daemon::PaneView;
use ::gpui::{ClipboardString, FileDropEvent, TestAppContext, VisualTestContext};
use weft_core::state::SavedPaneTab;
use weft_core::text_keys::Edit;

/// A Linux desktop binds the window to Weft's entry, and its icon, by the
/// window's app id.
#[test]
fn the_window_is_known_by_the_desktop_entrys_name() {
    let entry = include_str!("../../../../assets/linux/weft.desktop");
    assert!(entry.lines().any(|l| l == format!("StartupWMClass={APP_ID}")), "{entry}");
}

#[test]
fn a_newer_app_opens_to_this_one_s_state_written() {
    let (tmp, mut app, _wire) = wired_app();
    app.state.folded_projects.push(PathBuf::from("/work/folded"));
    let _ = app.save_state();
    let want = app.state.clone();
    let shared = Mutex::new(SharedState {
        app,
        dirty: false,
        grids: HashMap::new(),
        instance: None,
        raise: false,
        output: Vec::new(),
    });
    let opened = hand_over(&shared, || {
        assert_eq!(crate::app::load_state_from_home(tmp.path()), want, "written before");
        true
    });
    assert!(opened && shared.lock().unwrap().app.quit_requested);
}

/// The desktop's view in a window without a screen, a pane open and the message row focused.
fn opened(
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, Arc<Mutex<SharedState>>, &mut VisualTestContext) {
    let (tmp, shared, _view, _wire, cx) = opened_view(cx);
    (tmp, shared, cx)
}

/// The same, with the view, for what the window's text input hands it.
fn opened_view(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Arc<Mutex<SharedState>>,
    ::gpui::Entity<GpuiDesktopView>,
    Wire,
    &mut VisualTestContext,
) {
    let (tmp, mut app, mut wire) = wired_app();
    start(&mut app, &mut wire, "claude");
    app.typing.focus = Focus::Message;
    let shared = Arc::new(Mutex::new(SharedState {
        app,
        dirty: true,
        grids: HashMap::new(),
        instance: None,
        raise: false,
        output: Vec::new(),
    }));
    let view_shared = Arc::clone(&shared);
    let (view, cx) = cx.add_window_view(|window, cx| GpuiDesktopView::new(view_shared, window, cx));
    cx.run_until_parked();
    (tmp, shared, view, wire, cx)
}

/// Run `test` with a window context, on a thread with a main thread's stack:
/// the screen's element tree is deep.
fn windowed(test: impl FnOnce(&mut TestAppContext) + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(move || test(&mut TestAppContext::single()))
        .unwrap()
        .join()
        .unwrap();
}

/// This system's key for `edit`, as a test types it.
fn key(edit: Edit) -> &'static str {
    weft_core::text_keys::keys(System::this()).find(|(_, e)| *e == edit).expect("a key").0
}

/// The agent in `pane` with its app's own terminal open.
fn in_terminal(wire: &mut Wire, pane: u32) {
    let state = serde_json::json!({"pane": pane, "harness": "claude", "folder": "/work/weft",
                                       "runs": "terminal", "turn": false});
    wire.event(weft_proto::Event::Session { state });
}

/// Take what the daemon sent until something is to be drawn.
fn pumped(shared: &Arc<Mutex<SharedState>>) -> crate::daemon::Redraw {
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        let redraw = shared.lock().unwrap().app.pump();
        if redraw.window || !redraw.terminals.is_empty() {
            return redraw;
        }
        assert!(std::time::Instant::now() < deadline, "nothing came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A pane's output draws its terminal again and nothing else: the tree
/// is not built again and no part of the window is laid out or drawn
/// again. Anything else builds and draws all of it, as before.
#[test]
fn a_panes_output_draws_its_terminal_and_not_the_window() {
    windowed(|cx| {
        let (_tmp, shared, view, mut wire, cx) = opened_view(cx);
        let key = {
            let g = shared.lock().unwrap();
            let tab = &g.app.state.panes.groups[0].tabs[0];
            (tab.project.clone(), tab.pane)
        };
        in_terminal(&mut wire, key.1);
        pumped(&shared);
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let counts = |cx: &mut VisualTestContext| {
            view.read_with(cx, |v, cx| {
                let parts: usize = v.parts.borrow().values().map(|p| p.read(cx).drawn).sum();
                let terminal = v.terminals.borrow()[&key].read(cx).drawn;
                (v.builds, parts, terminal)
            })
        };
        let (builds, parts, terminal) = counts(cx);
        assert!(parts > 0, "the tree and the bars are parts of their own");

        wire.event(weft_proto::Event::Output {
            pane: key.1,
            seq: 1_000,
            bytes: b"hello from the agent".to_vec(),
        });
        let redraw = pumped(&shared);
        assert_eq!(
            redraw,
            crate::daemon::Redraw { window: false, terminals: vec![key.clone()] },
            "output alone redraws its terminal"
        );
        view.update(cx, |v, cx| v.draw_terminals(&redraw.terminals, cx));
        cx.run_until_parked();
        let after = counts(cx);
        assert_eq!((after.0, after.1), (builds, parts), "nothing built or laid out again");
        assert!(after.2 > terminal, "the terminal drew again");
        let shown = shared.lock().unwrap().app.pane_view(&key.0, key.1).unwrap().contents();
        assert!(shown.contains("hello from the agent"), "{shown}");

        // Told of anything else, the tree is built again; a part drawn
        // as it was is not drawn again, and one that changed is.
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let told = counts(cx);
        assert!(told.0 > after.0, "built again: {after:?} then {told:?}");
        assert_eq!(told.1, after.1, "no part changed, none drawn again");
        let each = |cx: &mut VisualTestContext| {
            view.read_with(cx, |v, cx| {
                v.parts
                    .borrow()
                    .iter()
                    .map(|(k, p)| (k.clone(), p.read(cx).drawn))
                    .collect::<HashMap<_, _>>()
            })
        };
        let before = each(cx);
        shared.lock().unwrap().app.state.settings.sidebar_open = false;
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let again =
            each(cx).into_iter().filter(|(k, n)| before.get(k).is_some_and(|was| n > was)).count();
        assert!(again > 0, "the parts it moved drawn again");
    });
}

/// A part drawn as it was says no names, so with a screen reader connected
/// every part is drawn each time, in the same place.
#[test]
fn a_screen_reader_is_told_every_part_on_every_draw() {
    windowed(|cx| {
        let (_tmp, _shared, view, _wire, cx) = opened_view(cx);
        let each = |cx: &mut VisualTestContext| {
            view.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            view.read_with(cx, |v, cx| {
                let parts = v.parts.borrow();
                parts.iter().map(|(k, p)| (k.clone(), p.read(cx).drawn)).collect::<HashMap<_, _>>()
            })
        };
        each(cx);
        let (before, after) = (each(cx), each(cx));
        assert_eq!(before, after, "with no reader, what did not change is not drawn again");
        view.update(cx, |v, _| v.reader = true);
        let (before, after) = (each(cx), each(cx));
        assert!(!before.is_empty());
        for (part, drawn) in &before {
            assert!(after[part] > *drawn, "{part} is told again");
        }
    });
}

fn message(shared: &Arc<Mutex<SharedState>>) -> String {
    shared.lock().unwrap().app.message_field().text().to_string()
}

#[test]
fn typing_goes_into_the_message_row_shift_enter_adds_a_line_and_enter_sends() {
    windowed(|cx| {
        let (_tmp, shared, _view, _wire, cx) = opened_view(cx);
        cx.simulate_input("fix 日本");
        cx.simulate_keystrokes("shift-enter");
        cx.simulate_input("then test it");
        assert_eq!(message(&shared), "fix 日本\nthen test it");
        cx.simulate_keystrokes(&format!("{} {}", key(Edit::WordLeft), key(Edit::DeleteWordBack)));
        assert_eq!(message(&shared), "fix 日本\nthen it");
        cx.simulate_keystrokes(key(Edit::Undo));
        assert_eq!(message(&shared), "fix 日本\nthen test it");
        cx.simulate_keystrokes("enter");
        assert_eq!(message(&shared), "", "sent");
    });
}

#[test]
fn a_pasted_message_keeps_its_lines_and_a_pasted_search_does_not() {
    windowed(|cx| {
        let (_tmp, shared, cx) = opened(cx);
        cx.write_to_clipboard(ClipboardItem::new_string("one\ntwo".into()));
        cx.simulate_keystrokes(key(Edit::Paste));
        assert_eq!(message(&shared), "one\ntwo");
        shared.lock().unwrap().app.typing.search.paste("one\ntwo");
        assert_eq!(shared.lock().unwrap().app.typing.search.text(), "one two");
    });
}

#[test]
fn tab_types_nothing_into_the_message_field() {
    windowed(|cx| {
        let (_tmp, shared, _view, _wire, cx) = opened_view(cx);
        cx.simulate_input("run the");
        cx.simulate_keystrokes("tab");
        assert_eq!(message(&shared), "run the");
    });
}

/// Escape in the message takes the step picked for it off, and the person goes
/// on with the words they had.
#[test]
fn escape_takes_the_step_off_and_keeps_the_words() {
    use crate::action::{PaneAct, SessionAct};
    windowed(|cx| {
        let (_tmp, shared, cx) = opened(cx);
        cx.simulate_input("Plan the");
        let picked = |shared: &Arc<Mutex<SharedState>>| {
            shared.lock().unwrap().app.render().find_layer("step picked").is_some()
        };
        {
            let app = &mut shared.lock().unwrap().app;
            let (project, pane) = app.front().unwrap();
            let act = SessionAct::Step(Some(weft_core::steps::Step::Plan));
            app.dispatch(PaneAct::Session { project, pane, act });
        }
        assert!(picked(&shared));
        cx.simulate_keystrokes("escape");
        assert!(!picked(&shared));
        cx.simulate_input(" refresh");
        assert_eq!(message(&shared), "Plan the refresh");
    });
}

/// An input method asks where its window goes as soon as it marks a
/// draft, before the field is painted again: past what was painted, it is
/// told the end of the last painted line, never nothing.
#[test]
fn an_input_method_is_told_a_place_past_what_was_painted() {
    windowed(|cx| {
        let (_tmp, _shared, view, _wire, cx) = opened_view(cx);
        cx.simulate_input("say ");
        cx.run_until_parked();
        let (end, past) = view.update_in(cx, |v, window, cx| {
            let any = Bounds::default();
            let end = v.bounds_for_range(4..4, any, window, cx);
            v.replace_and_mark_text_in_range(None, "nihao", None, window, cx);
            (end, v.bounds_for_range(9..9, any, window, cx))
        });
        assert!(end.is_some(), "the field was painted");
        assert_eq!(past, end, "the end of what was painted");
    });
}

/// What an input method does, as macOS hands it over: a composing draft,
/// marked and replaced as it changes, then the committed characters.
/// A field in a row is as wide as its box: with no width it draws no words.
#[test]
fn the_words_typed_to_find_a_language_are_drawn() {
    windowed(|cx| {
        let (_tmp, shared, view, _wire, cx) = opened_view(cx);
        {
            let mut g = shared.lock().unwrap();
            g.app.store.clients[0].voice = Some(Default::default());
            let tab = crate::action::SettingsTab::Voice;
            g.app.places.open(crate::app::ActiveSheet::Settings { tab });
            let find = vec!["voice".to_string(), "find".to_string()];
            g.app.dispatch(SheetAct::EditSetting(find));
            g.app.setting_field_mut().unwrap().set_text("engl");
        }
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let drawn = view.read_with(cx, |v, _| v.painted.borrow().bounds);
        assert!(drawn.is_some_and(|b| b.size.width > px(200.)), "{drawn:?}");
    });
}

#[test]
fn an_input_method_composes_in_the_message_field_and_enter_meanwhile_is_its_own() {
    windowed(|cx| {
        let (_tmp, shared, view, mut wire, cx) = opened_view(cx);
        cx.simulate_input("say ");
        view.update_in(cx, |v, window, cx| {
            v.replace_and_mark_text_in_range(None, "n", None, window, cx);
            v.replace_and_mark_text_in_range(None, "ni", None, window, cx);
            v.replace_and_mark_text_in_range(None, "nihao", None, window, cx);
        });
        assert_eq!(message(&shared), "say nihao");
        let marked = view.update_in(cx, |v, window, cx| v.marked_text_range(window, cx));
        assert_eq!(marked, Some(4..9), "the draft is marked, in UTF-16 units");
        // The commit takes the draft's place, unmarked.
        view.update_in(cx, |v, window, cx| v.replace_text_in_range(None, "你好", window, cx));
        assert_eq!(message(&shared), "say 你好");
        assert_eq!(view.update_in(cx, |v, window, cx| v.marked_text_range(window, cx)), None);
        cx.simulate_input("!");
        assert_eq!(message(&shared), "say 你好!");
        // Enter while composing is the input method's: Weft sends nothing.
        wire.calls();
        view.update_in(cx, |v, window, cx| {
            v.replace_and_mark_text_in_range(None, "a", None, window, cx)
        });
        cx.simulate_keystrokes("enter");
        let sent =
            wire.calls().into_iter().filter(|(_, c)| matches!(c, weft_proto::Call::Input { .. }));
        assert_eq!(sent.count(), 0, "not sent while composing");
    });
}

/// Two agents' conversations in one pane: each opens at its end and
/// keeps where the person left it while the other is shown.
#[test]
fn each_tab_keeps_its_own_place_in_its_conversation() {
    windowed(|cx| {
        let (_tmp, shared, view, _wire, cx) = opened_view(cx);
        let panes = {
            let mut g = shared.lock().unwrap();
            let app = &mut g.app;
            let root = app.store.clients[0].root.clone();
            app.state.panes.groups[0].tabs.clear();
            let mut panes = Vec::new();
            for n in 0..2u32 {
                let pane = 200 + n;
                let mut shown = PaneView::new(pane, "claude".into());
                shown.session = Some(weft_core::session::Session {
                    pane,
                    harness: "claude".into(),
                    ..Default::default()
                });
                app.store.clients[0].panes.push(shown);
                app.ensure_tab_in_active_pane(SavedPaneTab { project: root.clone(), pane });
                let items = (0..40)
                    .map(|i| weft_core::conversation::Item {
                        sent: None,
                        command: None,
                        id: format!("{n}.{i}"),
                        kind: weft_core::conversation::Kind::Person,
                        at: None,
                        text: Some(format!("message {i} of agent {n}")),
                        tool: None,
                        arg: None,
                        call: None,
                        failed: None,
                        files: Vec::new(),
                        refs: Vec::new(),
                        mentions: Vec::new(),
                    })
                    .collect();
                app.store.conversations.insert((root.clone(), pane), items);
                panes.push(pane);
            }
            g.dirty = true;
            panes
        };
        let show = |cx: &mut VisualTestContext, tab: Option<usize>| {
            if let Some(tab) = tab {
                let mut g = shared.lock().unwrap();
                g.app.dispatch(PaneAct::SelectTab { group: 0, tab });
                g.dirty = true;
            }
            for _ in 0..3 {
                cx.update(|window, _| window.refresh());
                cx.run_until_parked();
            }
        };
        let key = |pane: u32| {
            let root = shared.lock().unwrap().app.store.clients[0].root.clone();
            let id = crate::panes_view::conversation_id(&root, pane);
            crate::gpui::scroll_key("pane conversation", &id)
        };
        let handle = |cx: &mut VisualTestContext, pane: u32| {
            view.read_with(cx, |v, _| {
                let lists = v.lists.borrow();
                let mine = lists.get(&key(pane));
                assert!(mine.is_some(), "a list for pane {pane}: {:?}", lists.keys());
                mine.unwrap().state.clone()
            })
        };
        let at_end = |cx: &mut VisualTestContext, pane: u32| {
            view.read_with(cx, |v, _| v.at_its_end(&key(pane)))
        };

        show(cx, None);
        let (first, second) = (panes[0], panes[1]);
        assert_eq!(shared.lock().unwrap().app.state.panes.groups[0].active_tab, 1);
        assert!(at_end(cx, second), "the conversation opens at its end");
        assert!(cx.debug_bounds("scroll to end").is_none(), "at its end, no button");
        // Read further up the second, then show the first.
        let wheel = |cx: &mut VisualTestContext, dy: f32| {
            let delta = ::gpui::ScrollDelta::Pixels(point(px(0.0), px(dy)));
            let position = point(px(640.0), px(300.0));
            cx.simulate_event(ScrollWheelEvent { position, delta, ..Default::default() });
            cx.run_until_parked();
        };
        wheel(cx, 200.0);
        assert!(!at_end(cx, second), "the wheel scrolls it up");
        assert!(cx.debug_bounds("scroll to end").is_some(), "scrolled up, the button");
        let up = ::gpui::ListOffset { item_ix: 10, offset_in_item: px(0.0) };
        handle(cx, second).scroll_to(up);
        show(cx, Some(0));
        assert!(at_end(cx, first), "the first opens at its own end");
        show(cx, Some(1));
        assert_eq!(
            handle(cx, second).logical_scroll_top().item_ix,
            10,
            "the second is where it was left"
        );
        // Away from its end, the way back to it; one press, and it is gone.
        assert!(cx.debug_bounds("scroll to end").is_some(), "scrolled up, the button");
        let project = shared.lock().unwrap().app.store.clients[0].root.clone();
        view.update_in(cx, |v, window, cx| {
            v.dispatch_action(PaneAct::ToEnd { project, pane: second }.into(), window, cx)
        });
        shared.lock().unwrap().dirty = true;
        show(cx, None);
        assert!(at_end(cx, second), "at its end");
        assert!(cx.debug_bounds("scroll to end").is_none(), "at its end, no button");
        // Scrolled up again, a message sent is seen.
        handle(cx, second).scroll_to(up);
        show(cx, None);
        assert!(!at_end(cx, second), "scrolled up");
        {
            let mut g = shared.lock().unwrap();
            let app = &mut g.app;
            app.message_field().set_text("And the docs");
            app.dispatch(PaneAct::SendMessage);
            g.dirty = true;
        }
        show(cx, None);
        assert!(at_end(cx, second), "where the message stands");
    });
}

/// One thing said or done in a conversation.
fn an_item(id: &str, kind: weft_core::conversation::Kind, text: &str) -> Item {
    let step = kind == weft_core::conversation::Kind::Step;
    Item {
        sent: None,
        command: None,
        id: id.into(),
        kind,
        at: None,
        text: (!step).then(|| text.to_string()),
        tool: step.then(|| "Read".to_string()),
        arg: step.then(|| text.to_string()),
        call: None,
        failed: None,
        files: Vec::new(),
        refs: Vec::new(),
        mentions: Vec::new(),
    }
}

use weft_core::conversation::{Item, Kind};

const ANSWER: &str = "It tries **once** more, then signs out.\n\n```\nat = expires - 60\n```";

/// An agent in front whose conversation is `items`, drawn.
fn talking(
    shared: &Arc<Mutex<SharedState>>,
    items: Vec<Item>,
    cx: &mut VisualTestContext,
) -> (PathBuf, u32) {
    let key = {
        let mut g = shared.lock().unwrap();
        let app = &mut g.app;
        let root = app.store.clients[0].root.clone();
        app.state.panes.groups[0].tabs.clear();
        let mut shown = PaneView::new(200, "claude".into());
        shown.session = Some(weft_core::session::Session {
            pane: 200,
            harness: "claude".into(),
            runs: weft_core::session::Runs::Headless,
            ..Default::default()
        });
        app.store.clients[0].panes.push(shown);
        app.ensure_tab_in_active_pane(SavedPaneTab { project: root.clone(), pane: 200 });
        app.store.conversations.insert((root.clone(), 200), items);
        (root, 200)
    };
    drawn(cx);
    key
}

fn drawn(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

/// Pressed, a slider shows the level under the pointer and follows it,
/// past its end too; the level is picked once, as it is let go.
#[test]
fn a_slider_follows_the_pointer_and_picks_as_it_is_let_go() {
    use crate::action::{FootMenu, SessionAct};
    windowed(|cx| {
        let (_tmp, shared, view, mut wire, cx) = opened_view(cx);
        let (project, pane) = talking(&shared, a_talk(), cx);
        {
            let mut g = shared.lock().unwrap();
            let agent = g.app.store.clients[0].panes.iter_mut().find(|p| p.id == pane);
            let s = agent.unwrap().session.as_mut().unwrap();
            let named = |n: &str| weft_core::session::Named { id: n.into(), name: n.into() };
            s.runs = weft_core::session::Runs::Headless;
            (s.model, s.effort) = ("opus".into(), Some("high".into()));
            s.efforts = ["low", "medium", "high", "max"].map(named).to_vec();
            let act = SessionAct::Menu(FootMenu::Model);
            g.app.dispatch(PaneAct::Session { project, pane, act });
        }
        view.update(cx, |_, cx| cx.notify());
        drawn(cx);
        wire.calls();
        let level = || shared.lock().unwrap().app.dialogs.level;
        let low = left(cx, "effort low", 5.0);
        press(cx, low);
        cx.run_until_parked();
        assert_eq!(level(), Some(0));
        let medium = left(cx, "effort medium", 5.0);
        drag(cx, medium);
        assert_eq!(level(), Some(1));
        assert!(wire.calls().is_empty(), "nothing is picked while it is held");
        let past = left(cx, "effort max", 2000.0);
        drag(cx, past);
        assert_eq!(level(), Some(3));
        let_go(cx, past);
        assert_eq!(level(), None);
        let asked = wire.calls();
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert!(format!("{asked:?}").contains("max"), "{asked:?}");
    });
}

/// The person's message, the answer with code in it, and the steps.
fn a_talk() -> Vec<Item> {
    vec![
        an_item("1", Kind::Person, "Refresh the token"),
        an_item("2", Kind::Agent, ANSWER),
        an_item("3", Kind::Step, "src/login.rs"),
    ]
}

fn left(cx: &mut VisualTestContext, name: &'static str, dx: f32) -> Point<Pixels> {
    let b = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} was not drawn"));
    point(b.left() + px(dx), b.top() + b.size.height / 2.0)
}

fn press(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_down(at, MouseButton::Left, Default::default());
}

fn drag(cx: &mut VisualTestContext, to: Point<Pixels>) {
    cx.simulate_mouse_move(to, MouseButton::Left, Default::default());
    cx.run_until_parked();
}

fn let_go(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_up(at, MouseButton::Left, Default::default());
    cx.run_until_parked();
}

/// What this system's copy key puts on the clipboard.
fn copied(cx: &mut VisualTestContext) -> Option<String> {
    cx.write_to_clipboard(ClipboardItem::new_string("nothing".into()));
    cx.simulate_keystrokes(key(Edit::Copy));
    cx.read_from_clipboard().and_then(|c| c.text()).filter(|t| t != "nothing")
}

/// Dragged from the start of the answer into the steps under it, its words
/// go to the clipboard as they read, the message field having the
/// keyboard; the window's tree is not built again for it, nor any part
/// drawn again.
#[test]
fn a_drag_over_blocks_picks_their_words_and_redraws_nothing_else() {
    windowed(|cx| {
        let (_tmp, shared, view, _wire, cx) = opened_view(cx);
        talking(&shared, a_talk(), cx);
        let from = left(cx, "md paragraph", -4.0);
        let to = left(cx, "tool steps folded", 4000.0);
        press(cx, from);
        drag(cx, point(from.x + px(30.0), from.y));
        let counts = |cx: &mut VisualTestContext| {
            view.read_with(cx, |v, cx| {
                let parts: usize = v.parts.borrow().values().map(|p| p.read(cx).drawn).sum();
                (v.builds, parts)
            })
        };
        let before = counts(cx);
        for x in [60.0, 90.0, 120.0, 150.0] {
            drag(cx, point(from.x + px(x), from.y));
        }
        assert_eq!(counts(cx), before, "only what is picked drew again");
        drag(cx, to);
        let_go(cx, to);
        let words = "It tries once more, then signs out.\n\nat = expires - 60\n\n▸ 1 tool step · Read src/login.rs";
        assert_eq!(copied(cx).as_deref(), Some(words));
        assert!(cx.debug_bounds("tool steps folded").is_some(), "a drag opens no step");
        // A press elsewhere puts it away.
        press(cx, from);
        let_go(cx, from);
        assert_eq!(copied(cx), None);
    });
}

/// More is said, a page is read in above and the conversation is
/// scrolled away: the same words are picked, though none is in sight.
#[test]
fn what_is_picked_stays_while_the_agent_writes_and_the_conversation_scrolls() {
    windowed(|cx| {
        let (_tmp, shared, view, _wire, cx) = opened_view(cx);
        let at = talking(&shared, a_talk(), cx);
        let from = left(cx, "md paragraph", -4.0);
        let to = left(cx, "md code", 4000.0);
        press(cx, from);
        drag(cx, to);
        let say = |cx: &mut VisualTestContext, items: Vec<Item>| {
            shared.lock().unwrap().app.store.conversations.insert(at.clone(), items);
            view.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
        };
        // Still dragged, more comes.
        let mut items = a_talk();
        items.extend((4..60).map(|n| an_item(&n.to_string(), Kind::Agent, "and more")));
        say(cx, items.clone());
        let_go(cx, to);
        let words = "It tries once more, then signs out.\n\nat = expires - 60";
        assert!(cx.debug_bounds("md code").is_none(), "scrolled out of sight");
        assert_eq!(copied(cx).as_deref(), Some(words));
        let mut older: Vec<_> =
            (0..5).map(|n| an_item(&format!("o{n}"), Kind::Person, "before")).collect();
        older.extend(items);
        say(cx, older);
        assert_eq!(copied(cx).as_deref(), Some(words));
    });
}

/// A file let go of over the conversation, one copied, and a picture
/// copied are added to its message; words copied go in the field, whatever
/// else of them was copied too.
#[test]
fn files_and_pictures_dropped_and_pasted_are_added_to_the_message() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: nextest gives each test its own process.
    unsafe { std::env::set_var("HOME", home.path()) };
    let log = home.path().join("login.log");
    std::fs::write(&log, "401").unwrap();
    windowed(move |cx| {
        let (_tmp, shared, _view, _wire, cx) = opened_view(cx);
        let (project, pane) = talking(&shared, a_talk(), cx);
        let paths = || ExternalPaths([log.clone()].into_iter().collect());
        let over = left(cx, "md paragraph", 20.0);
        cx.simulate_event(FileDropEvent::Entered { position: over, paths: paths() });
        cx.simulate_event(FileDropEvent::Submit { position: over });
        let paste = |cx: &mut VisualTestContext, entries: Vec<ClipboardEntry>| {
            cx.write_to_clipboard(ClipboardItem { entries });
            cx.simulate_keystrokes(key(Edit::Paste));
        };
        let words = |t: &str| ClipboardEntry::String(ClipboardString::new(t.into()));
        let picture = || {
            let bytes = b"as copied".to_vec();
            ClipboardEntry::Image(::gpui::Image::from_bytes(::gpui::ImageFormat::Png, bytes))
        };
        paste(cx, vec![ClipboardEntry::ExternalPaths(paths()), words("login.log")]);
        paste(cx, vec![picture()]);
        paste(cx, vec![words("a cell of a sheet"), picture()]);
        cx.executor().allow_parking();
        for _ in 0..200 {
            cx.run_until_parked();
            let guard = shared.lock().unwrap();
            if guard.app.added(&project, pane).iter().all(|a| a.file.is_some()) {
                break;
            }
            drop(guard);
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut guard = shared.lock().unwrap();
        let all = guard.app.added(&project, pane).to_vec();
        let names: Vec<_> = all.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["login.log", "login.log", "Screenshot"]);
        assert_eq!(all[0].file.as_ref(), Some(&log), "its own path");
        let kept = all[2].file.as_ref().expect("kept");
        assert!(kept.starts_with(home.path().join(".fab7/weft/files")), "{kept:?}");
        assert_eq!(std::fs::read(kept).unwrap(), b"as copied");
        assert_eq!(guard.app.message_field().text(), "a cell of a sheet");
    });
}

#[test]
fn a_click_still_opens_a_step_and_two_and_three_pick_a_word_and_a_paragraph() {
    windowed(|cx| {
        let (_tmp, shared, _view, _wire, cx) = opened_view(cx);
        talking(&shared, a_talk(), cx);
        let at = left(cx, "md paragraph", 4.0);
        let times = |cx: &mut VisualTestContext, click_count: usize| {
            let (button, modifiers) = (MouseButton::Left, Default::default());
            cx.simulate_event(MouseDownEvent {
                position: at,
                modifiers,
                button,
                click_count,
                first_mouse: false,
            });
            cx.simulate_event(MouseUpEvent { position: at, modifiers, button, click_count });
            cx.run_until_parked();
        };
        times(cx, 2);
        assert_eq!(copied(cx).as_deref(), Some("It"));
        times(cx, 3);
        assert_eq!(copied(cx).as_deref(), Some("It tries once more, then signs out."));
        let step = left(cx, "tool steps folded", 60.0);
        press(cx, step);
        let_go(cx, step);
        drawn(cx);
        assert!(cx.debug_bounds("tool steps open").is_some(), "a click opens it");
    });
}

/// Held past the conversation's top, a drag scrolls it and goes on
/// picking.
#[test]
fn a_drag_held_past_the_edge_scrolls_the_conversation() {
    windowed(|cx| {
        let (_tmp, shared, view, _wire, cx) = opened_view(cx);
        let items = (0..30)
            .map(|n| an_item(&n.to_string(), Kind::Person, &format!("message {n} of the talk")));
        talking(&shared, items.collect(), cx);
        let list = cx.debug_bounds("pane conversation").expect("the conversation");
        let from = point(list.center().x, list.bottom() - px(40.0));
        press(cx, from);
        drag(cx, point(from.x, list.top() - px(30.0)));
        for _ in 0..100 {
            cx.executor().advance_clock(Duration::from_millis(30));
            cx.run_until_parked();
        }
        let top = view.read_with(cx, |v, _| {
            let lists = v.lists.borrow();
            let talk = lists.values().find(|l| l.state.item_count() == 30);
            talk.expect("the conversation").state.logical_scroll_top().item_ix
        });
        assert_eq!(top, 0, "scrolled to its top");
        let_go(cx, point(from.x, list.top() - px(30.0)));
        let words = copied(cx).expect("words");
        assert!(words.contains("message 1 of the talk"), "{words}");
        assert!(words.contains("message 28 of the talk"), "{words}");
    });
}

/// The sign on a message copies it as its app wrote it, not as drawn.
#[test]
fn a_messages_sign_copies_it_as_it_was_written() {
    windowed(|cx| {
        let (_tmp, shared, view, _wire, cx) = opened_view(cx);
        talking(&shared, vec![an_item("2", Kind::Agent, ANSWER)], cx);
        let at = left(cx, "btn Copy", 13.0);
        press(cx, at);
        let_go(cx, at);
        let text = cx.read_from_clipboard().and_then(|c| c.text());
        assert_eq!(text.as_deref(), Some(ANSWER));
        // It says so for a moment, from the last time.
        let says = || shared.lock().unwrap().app.files.copied.is_some();
        assert!(says());
        cx.executor().advance_clock(Duration::from_millis(1000));
        view.update(cx, |v, cx| v.says_copied(ANSWER.into(), cx));
        cx.executor().advance_clock(Duration::from_millis(1000));
        cx.run_until_parked();
        assert!(says());
        cx.executor().advance_clock(Duration::from_millis(600));
        cx.run_until_parked();
        assert!(!says());
    });
}

/// Twelve agents in one pane of a 960-px window: the strip scrolls
/// rather than squeezing them, and the tab in front is in view.
#[test]
fn twelve_tabs_keep_their_labels_whole_and_the_controls_inside_the_pane() {
    windowed(|cx| {
        let (_tmp, shared, cx) = opened(cx);
        let labels: Vec<String> = {
            let mut g = shared.lock().unwrap();
            let app = &mut g.app;
            let root = app.store.clients[0].root.clone();
            for n in 1..=11 {
                let pane = 100 + n;
                let harness = format!("agent-{n:02}");
                app.store.clients[0].panes.push(PaneView::new(pane, harness));
                app.ensure_tab_in_active_pane(SavedPaneTab { project: root.clone(), pane });
            }
            g.dirty = true;
            let strip = g.app.render().find_layer("tabs").expect("the tabs").clone();
            strip.children.iter().filter_map(|t| t.layer_name.clone()).collect()
        };
        assert_eq!(labels.len(), 12);
        cx.simulate_resize(size(px(960.0), px(640.0)));
        for _ in 0..2 {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
        let mut at = |name: &str| {
            let name: &'static str = Box::leak(name.to_string().into_boxed_str());
            cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} was not drawn"))
        };
        let (pane, tabs, controls) = (at("pane group 0"), at("tabs"), at("view controls"));
        assert!(controls.right() <= pane.right(), "{controls:?} inside {pane:?}");
        assert!(controls.left() >= tabs.right(), "the tabs end where the controls begin");
        let mut width = px(0.0);
        for label in &labels {
            let tab = at(label);
            let close = at(&label.replacen("tab ", "close ", 1));
            assert!(close.right() <= tab.right(), "{label}: its ✕ is inside it, its label whole");
            width += tab.size.width;
        }
        assert!(width > tabs.size.width, "twelve tabs are wider than the strip");
        let front = at(labels.last().unwrap());
        assert!(
            front.left() >= tabs.left() && front.right() <= tabs.right(),
            "the tab in front {front:?} is in view in {tabs:?}"
        );
    });
}

/// An agent opened from a page over the panes, in a tab at the end of a
/// strip too long to show it: drawn once, its tab is in view.
#[test]
fn a_tab_opened_from_a_page_over_the_panes_is_in_view_at_once() {
    windowed(|cx| {
        let (_tmp, shared, view, _wire, cx) = opened_view(cx);
        cx.simulate_resize(size(px(960.0), px(640.0)));
        let draw = |cx: &mut VisualTestContext| {
            view.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
        };
        draw(cx);
        let page = crate::app::ActiveSheet::Settings { tab: crate::action::SettingsTab::General };
        {
            let mut g = shared.lock().unwrap();
            g.app.places.push(page);
            g.dirty = true;
        }
        draw(cx);
        {
            let mut g = shared.lock().unwrap();
            let app = &mut g.app;
            let root = app.store.clients[0].root.clone();
            for n in 1..=11 {
                let pane = 100 + n;
                app.store.clients[0].panes.push(PaneView::new(pane, format!("agent-{n:02}")));
                app.ensure_tab_in_active_pane(SavedPaneTab { project: root.clone(), pane });
            }
            app.places.push_agent(root, 111);
            g.dirty = true;
        }
        draw(cx);
        let label = {
            let g = shared.lock().unwrap();
            let strip = g.app.render().find_layer("tabs").expect("the tabs").clone();
            strip.children.last().unwrap().layer_name.clone().unwrap()
        };
        let tabs = cx.debug_bounds("tabs").expect("the strip");
        let front = cx.debug_bounds(Box::leak(label.into_boxed_str())).expect("the front tab");
        assert!(
            front.left() >= tabs.left() && front.right() <= tabs.right(),
            "the tab in front {front:?} is in view in {tabs:?}"
        );
    });
}

/// An agent is called by its app until its first message names it: its tab,
/// wider then, stays whole in view. The empty field ends in an ellipsis
/// where its agent's name has no room.
#[test]
fn a_tab_that_gets_a_longer_name_stays_in_view_and_the_field_says_it_is_cut() {
    windowed(|cx| {
        let (_tmp, shared, view, _wire, cx) = opened_view(cx);
        cx.simulate_resize(size(px(960.0), px(640.0)));
        let draw = |cx: &mut VisualTestContext| {
            for _ in 0..2 {
                view.update(cx, |_, cx| cx.notify());
                cx.run_until_parked();
            }
        };
        let named = |title: Option<&str>| {
            let mut g = shared.lock().unwrap();
            let front = g.app.active_tab().expect("the tab in front").pane;
            let rows = &mut g.app.store.clients[0].sessions;
            let row = rows.iter_mut().find(|r| r.pane == Some(front)).expect("its row");
            row.title = title.map(String::from);
            g.dirty = true;
        };
        named(None);
        {
            let mut g = shared.lock().unwrap();
            let app = &mut g.app;
            let root = app.store.clients[0].root.clone();
            let tabs: Vec<SavedPaneTab> =
                (101..=111).map(|pane| SavedPaneTab { project: root.clone(), pane }).collect();
            for tab in &tabs {
                let harness = format!("agent-{}", tab.pane);
                app.store.clients[0].panes.push(PaneView::new(tab.pane, harness));
            }
            let group = &mut app.state.panes.groups[0];
            group.active_tab = tabs.len();
            group.tabs.splice(0..0, tabs);
        }
        draw(cx);
        let long = "Bring the readme up to date with every change since May, ".repeat(4);
        named(Some(&long));
        draw(cx);
        let label = {
            let g = shared.lock().unwrap();
            let strip = g.app.render().find_layer("tabs").expect("the tabs").clone();
            strip.children.last().unwrap().layer_name.clone().unwrap()
        };
        assert!(label.contains("Bring the readme"), "{label}");
        let tabs = cx.debug_bounds("tabs").expect("the strip");
        let tab = cx.debug_bounds(Box::leak(label.into_boxed_str())).expect("the front tab");
        assert!(tab.left() >= tabs.left() && tab.right() <= tabs.right(), "{tab:?} in {tabs:?}");
        let said = view.read_with(cx, |v, _| v.painted.borrow().said());
        assert!(said.starts_with("Message Bring the readme") && said.ends_with('…'), "{said}");
        assert!(said.len() < long.len(), "{said}");
    });
}

/// A tab's name has the pointer over it, and its press, its drag and its ✕
/// are the tab's.
#[test]
fn a_tab_is_pressed_dragged_and_closed_by_the_pointer() {
    windowed(|cx| {
        let (_tmp, shared, view, _wire, cx) = opened_view(cx);
        let first = {
            let mut g = shared.lock().unwrap();
            let app = &mut g.app;
            let first = app.active_tab().unwrap();
            app.store.clients[0].panes.push(PaneView::new(101, "other".into()));
            let tab = SavedPaneTab { project: first.project.clone(), pane: 101 };
            app.ensure_tab_in_active_pane(tab);
            g.dirty = true;
            first.pane
        };
        let draw = |cx: &mut VisualTestContext| {
            for _ in 0..2 {
                view.update(cx, |_, cx| cx.notify());
                cx.run_until_parked();
            }
        };
        let order = || -> (Vec<u32>, usize) {
            let g = shared.lock().unwrap();
            let group = &g.app.state.panes.groups[0];
            (group.tabs.iter().map(|t| t.pane).collect(), group.active_tab)
        };
        draw(cx);
        assert_eq!(order(), (vec![first, 101], 1));
        let tab = cx.debug_bounds("tab fix login").expect("the first tab");
        let other = cx.debug_bounds("tab other").expect("the other tab");
        cx.simulate_click(tab.center(), Default::default());
        draw(cx);
        assert_eq!(order().1, 0, "pressed on its name, it is in front");
        cx.simulate_mouse_down(tab.center(), MouseButton::Left, Default::default());
        cx.simulate_mouse_move(other.center(), MouseButton::Left, Default::default());
        cx.simulate_mouse_move(
            other.center() + point(px(2.), px(0.)),
            MouseButton::Left,
            Default::default(),
        );
        cx.simulate_mouse_up(other.center(), MouseButton::Left, Default::default());
        draw(cx);
        assert_eq!(order().0, [101, first], "dragged by its name, it moves");
        let close = cx.debug_bounds("close other").expect("its ✕");
        cx.simulate_click(close.center(), Default::default());
        draw(cx);
        assert_eq!(order().0, [first], "its ✕ closes it");
    });
}

/// Settings in a window narrower than its page: the page gives way, and what
/// is set in it stays in reach.
#[test]
fn settings_fit_a_narrow_window() {
    windowed(|cx| {
        let (_tmp, shared, _view, _wire, cx) = opened_view(cx);
        {
            let mut g = shared.lock().unwrap();
            let tab = crate::action::SettingsTab::General;
            g.app.places.push(crate::app::ActiveSheet::Settings { tab });
            g.dirty = true;
        }
        for (wide, page) in [(720.0, None), (1400.0, Some(px(600.0)))] {
            cx.simulate_resize(size(px(wide), px(480.0)));
            for _ in 0..2 {
                cx.update(|window, _| window.refresh());
                cx.run_until_parked();
            }
            let shown = cx.debug_bounds("settings shown").expect("the page");
            let nav = cx.debug_bounds("settings sections").expect("its list");
            assert!(nav.left() >= px(0.0) && shown.right() <= px(wide), "{nav:?} {shown:?}");
            assert!(page.is_none_or(|w| shown.size.width == w), "{shown:?}");
        }
    });
}

/// A split with less room than the name of the agent in front takes: the name
/// gives way, and what is pressed beside it stays in reach.
#[test]
fn the_controls_over_a_split_stay_in_a_narrow_window() {
    windowed(|cx| {
        let (_tmp, shared, view, mut wire, cx) = opened_view(cx);
        {
            let mut g = shared.lock().unwrap();
            start(&mut g.app, &mut wire, "claude");
            g.app.dispatch(PaneAct::SplitRight(0));
            g.app.state.settings.sidebar_open = true;
            g.dirty = true;
        }
        cx.simulate_resize(size(px(600.0), px(480.0)));
        for _ in 0..2 {
            view.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
        }
        let bar = cx.debug_bounds("split toolbar").expect("two panes");
        let side = cx.debug_bounds("side pane button").expect("the side pane's button");
        assert!(bar.right() <= px(600.0), "{bar:?}");
        assert!(side.right() <= bar.right(), "{side:?} is in {bar:?}");
    });
}

/// A command longer than a pane is wide: each choice is read to its end, so
/// one is told from the other.
#[test]
fn a_choice_longer_than_the_pane_goes_on_below() {
    windowed(|cx| {
        let (_tmp, shared, _view, mut wire, cx) = opened_view(cx);
        let command = "npm install --save-dev vitest happy-dom @testing-library/preact ".repeat(3);
        let allow = weft_core::words::fill("request.once", &[("command", command.trim())]);
        let allow: &'static str = format!("option {allow}").leak();
        {
            let mut g = shared.lock().unwrap();
            let pane = start(&mut g.app, &mut wire, "claude");
            let ask = serde_json::json!([{"id": 4, "child": null, "tool": "Bash", "input": {},
                              "command": command.trim(), "for_session": true}]);
            let state = serde_json::json!({"pane": pane, "harness": "claude", "folder": "/work/weft",
                               "runs": "headless", "turn": true, "asks": ask});
            wire.event(weft_proto::Event::Session { state });
            crate::app::tests::pumped(&mut g.app, |a| {
                a.store.clients[0].agent(pane).is_some_and(|s| !s.asks.is_empty())
            });
            g.dirty = true;
        }
        let drawn = laid_out(cx, allow);
        assert!(drawn.size.height > px(50.0), "it goes on below: {drawn:?}");
    });
}

/// Two panes, one over the other: a press in the one behind brings it to the
/// front, and the layout's menu opens under its button for either.
#[test]
fn a_press_in_a_pane_behind_brings_it_to_the_front() {
    windowed(|cx| {
        let (_tmp, shared, _view, mut wire, cx) = opened_view(cx);
        {
            let mut g = shared.lock().unwrap();
            start(&mut g.app, &mut wire, "claude");
            start(&mut g.app, &mut wire, "codex");
            g.app.dispatch(PaneAct::SplitDown(0));
            g.app.dispatch(PaneAct::ToggleLayoutMenu(1));
            g.dirty = true;
        }
        let menu = laid_out(cx, "layout menu");
        let button = cx.debug_bounds("layout button").expect("the layout's button");
        assert!(menu.top() - button.bottom() < px(24.0), "{menu:?} is under {button:?}");
        {
            let mut g = shared.lock().unwrap();
            g.app.dispatch(PaneAct::ToggleLayoutMenu(1));
            assert_eq!(g.app.state.panes.focused_group, 1);
            g.dirty = true;
        }
        let behind = laid_out(cx, "pane body 0");
        press(cx, behind.center());
        assert_eq!(shared.lock().unwrap().app.state.panes.focused_group, 0);
    });
}

/// What was answered, with a command longer than the pane is wide, is read
/// to its end.
#[test]
fn a_long_answer_kept_goes_on_below() {
    windowed(|cx| {
        let (_tmp, shared, _view, _wire, cx) = opened_view(cx);
        let key = talking(&shared, a_talk(), cx);
        {
            let mut g = shared.lock().unwrap();
            let said = format!("You denied {}, 17:39", "npm install --save-dev vitest ".repeat(8));
            g.app.talks.entry(key).or_default().answered.push((1, said));
            g.dirty = true;
        }
        let kept = laid_out(cx, "answered");
        assert!(kept.size.height > px(26.0), "it goes on below: {kept:?}");
    });
}

/// Lay the window out at 960 by 640 and give `name`'s bounds.
fn laid_out(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.simulate_resize(size(px(960.0), px(640.0)));
    for _ in 0..2 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
    cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} was not drawn"))
}

/// A change in the Eval view with more to say than the window holds: its
/// detail ends inside the window, so it scrolls instead of running off.
#[test]
fn a_long_change_scrolls_inside_the_eval_view() {
    windowed(|cx| {
        let (_tmp, shared, _view, mut wire, cx) = opened_view(cx);
        {
            let mut g = shared.lock().unwrap();
            let mut view = crate::app::tests::an_eval_view();
            view.items[0].why = (0..80).map(|n| format!("Reason {n} it is here.")).collect();
            crate::app::tests::open_view(&mut g.app, &mut wire, &view);
            g.dirty = true;
        }
        let detail = laid_out(cx, "eval detail");
        assert!(detail.bottom() <= px(640.0), "{detail:?} ends inside the window");
        let list = laid_out(cx, "eval items");
        assert!(list.bottom() <= px(640.0), "{list:?} ends inside the window");
    });
}

/// A change's lines, more than the window holds: they scroll inside the
/// window instead of being cut off.
#[test]
fn a_changes_long_lines_scroll_inside_the_eval_view() {
    windowed(|cx| {
        let (_tmp, shared, _view, mut wire, cx) = opened_view(cx);
        let block = {
            let mut g = shared.lock().unwrap();
            let mut view = crate::app::tests::an_eval_view();
            let at = view.items.iter().position(|i| !i.windows.is_empty()).expect("lines");
            let window = view.items[at].windows[0].clone();
            view.items[at].windows.truncate(1);
            let key = view.items[at].key.clone();
            crate::app::tests::open_view(&mut g.app, &mut wire, &view);
            let text: String = (1..=200).map(|n| format!("line {n}\n")).collect();
            let then = crate::daemon::Then::Window { eval: "evl_3".into(), window: window.clone() };
            g.app.store.clients[0].read.insert(then, serde_json::json!({ "text": text }));
            if let Some(crate::app::ActiveSheet::EvalView { at, .. }) = g.app.places.page_mut() {
                *at = vec![key, "lines".into()];
            }
            g.dirty = true;
            Box::leak(format!("lines {window}").into_boxed_str()) as &'static str
        };
        let pane = laid_out(cx, "eval lines");
        assert!(pane.bottom() <= px(640.0), "{pane:?} ends inside the window");
        let code = cx.debug_bounds(block).expect("the lines drawn");
        assert!(code.size.height >= px(200.0 * 22.0), "every line keeps its height: {code:?}");
    });
}

/// Every sheet in a window too short for what it says: each of its
/// scrolls ends inside the window, so what does not fit scrolls instead
/// of running off its foot.
#[test]
fn every_sheets_scrolls_end_inside_a_short_window() {
    use crate::action::SettingsTab;
    use crate::app::ActiveSheet;
    windowed(|cx| {
        let (_tmp, shared, _view, mut wire, cx) = opened_view(cx);
        let root = shared.lock().unwrap().app.store.clients[0].root.clone();
        {
            let mut g = shared.lock().unwrap();
            let view = crate::app::tests::an_eval_view();
            crate::app::tests::open_view(&mut g.app, &mut wire, &view);
        }
        let p = || root.clone();
        let sheets = vec![
            ActiveSheet::Settings { tab: SettingsTab::General },
            ActiveSheet::Settings { tab: SettingsTab::Eval },
            ActiveSheet::Settings { tab: SettingsTab::Apps },
            ActiveSheet::Unit { project: p(), unit: "ask_4".into() },
            ActiveSheet::WorkDetail { project: p(), unit: "ask_4".into() },
            ActiveSheet::EvalView { project: p(), eval: "evl_3".into(), at: Vec::new() },
            ActiveSheet::SealDetail { project: p(), seal: "sel_4".into() },
            ActiveSheet::SessionDetail { project: p(), session: "s1".into() },
            ActiveSheet::Updates,
            ActiveSheet::Remote,
        ];
        for sheet in sheets {
            let scrolls = {
                let mut g = shared.lock().unwrap();
                g.app.places.open(sheet.clone());
                g.dirty = true;
                let mut names = Vec::new();
                scrolls_in(&g.app.render(), &mut names);
                names
            };
            cx.simulate_resize(size(px(960.0), px(360.0)));
            for _ in 0..2 {
                cx.update(|window, _| window.refresh());
                cx.run_until_parked();
            }
            let mut measured = 0;
            for name in scrolls {
                let name: &'static str = Box::leak(name.into_boxed_str());
                let Some(b) = cx.debug_bounds(name) else { continue };
                measured += 1;
                assert!(b.bottom() <= px(360.0), "{sheet:?}: {name} {b:?} ends inside");
            }
            assert!(measured > 0, "{sheet:?}: a scroll of it was drawn");
        }
    });
}

/// Settings has the window: its sections and the one shown stand in the
/// middle of it, and both fit a small one.
#[test]
fn settings_stand_in_the_middle_of_the_window() {
    use crate::action::SettingsTab;
    use crate::app::ActiveSheet;
    windowed(|cx| {
        let (_tmp, shared, _view, _wire, cx) = opened_view(cx);
        {
            let mut g = shared.lock().unwrap();
            g.app.settings.each_reader = true;
            g.app.places.open(ActiveSheet::Settings { tab: SettingsTab::Eval });
            g.dirty = true;
        }
        for wide in [1600.0, 960.0] {
            cx.simulate_resize(size(px(wide), px(900.0)));
            for _ in 0..2 {
                cx.update(|window, _| window.refresh());
                cx.run_until_parked();
            }
            let at = |cx: &mut VisualTestContext, name: &'static str| {
                cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} was not drawn"))
            };
            let list = at(cx, "settings sections");
            let section = at(cx, "settings section Eval");
            assert_eq!((list.size.width, section.size.width), (px(210.0), px(600.0)));
            let (left, right) = (list.left(), px(wide) - section.right());
            assert!((left - right).abs() <= px(1.0), "{left} and {right} beside them");
        }
    });
}

/// The dialogs over the window, each with more than a short window
/// holds, by the scroll each has: the Seal's, an Eval's with many
/// findings, an Ask's long prompt. Each of their scrolls ends inside the
/// window.
#[test]
fn every_dialogs_scrolls_end_inside_a_short_window() {
    windowed(|cx| {
        let (_tmp, shared, _view, mut wire, cx) = opened_view(cx);
        let staged = |id: &str, what: &str, payload: Vec<u8>| crate::daemon::Staged {
            id: id.into(),
            pane: u32::MAX,
            what: what.into(),
            why: String::new(),
            payload,
            go: None,
        };
        let long_prompt: String =
            (0..120).map(|n| format!("- rule {n}: keep it plain\n")).collect();
        type Open = Box<dyn Fn(&mut crate::app::WeftDesktopApp, &mut crate::app::tests::Wire)>;
        let dialogs: Vec<(&str, Open)> = vec![
            ("Seal dialog", Box::new(crate::app::seal_tests::many_questions)),
            (
                "payload",
                Box::new(move |app, _| {
                    app.store.clients[0].waiting =
                        vec![staged("p2", "Ask Codex?", long_prompt.clone().into_bytes())]
                }),
            ),
        ];
        for (dialog, open) in dialogs {
            let scrolls = {
                let mut g = shared.lock().unwrap();
                g.app.dialogs.bar = crate::app::BottomBarState::None;
                g.app.store.clients[0].waiting.clear();
                open(&mut g.app, &mut wire);
                g.dirty = true;
                let mut names = Vec::new();
                scrolls_in(&g.app.render(), &mut names);
                names
            };
            cx.simulate_resize(size(px(960.0), px(360.0)));
            for _ in 0..2 {
                cx.update(|window, _| window.refresh());
                cx.run_until_parked();
            }
            assert!(scrolls.iter().any(|s| s == dialog), "{dialog} open: {scrolls:?}");
            for name in scrolls {
                let name: &'static str = Box::leak(name.into_boxed_str());
                let Some(b) = cx.debug_bounds(name) else {
                    assert_ne!(name, dialog, "{dialog} was drawn");
                    continue;
                };
                assert!(b.bottom() <= px(360.0), "{dialog}: {name} {b:?} ends inside");
            }
        }
    });
}

/// The names of the scrolls in `el`, every one named.
fn scrolls_in(el: &Element, names: &mut Vec<String>) {
    if scroll_axes(&el.styles).1 {
        let name = el.layer_name.clone();
        names.push(name.unwrap_or_else(|| panic!("a scroll with no name: {:?}", el.styles)));
    }
    for c in &el.children {
        scrolls_in(c, names);
    }
}

/// A session whose model, messages and question have names longer
/// than their place: each stays inside the window, and so do its buttons.
#[test]
fn long_names_and_words_stay_inside_their_session() {
    windowed(|cx| {
        let (_tmp, shared, _view, mut wire, cx) = opened_view(cx);
        for (asks, places) in [
            (false, &["composer", "message state", "msg you", "Edit", "Model", "Send"][..]),
            (true, &["request", "request options"][..]),
        ] {
            {
                let mut g = shared.lock().unwrap();
                crate::app::session_tests::long_words(&mut g.app, &mut wire, asks);
                g.dirty = true;
            }
            for place in places {
                let at = laid_out(cx, place);
                assert!(
                    at.left() >= px(0.0) && at.right() <= px(960.0),
                    "{place} {at:?} inside the window"
                );
            }
        }
    });
}

/// The Seal's review with answers longer than their column: each wraps
/// beside its question, never over it.
#[test]
fn a_long_answer_stays_beside_its_question_in_the_seals_review() {
    windowed(|cx| {
        let (_tmp, shared, _view, mut wire, cx) = opened_view(cx);
        {
            let mut g = shared.lock().unwrap();
            crate::app::seal_tests::long_answers(&mut g.app, &mut wire);
            g.dirty = true;
        }
        for (text, pill, change) in [
            ("review text 0", "answer pill 0", "btn Change 0"),
            ("review text 1", "answer pill 1", "btn Change 1"),
        ] {
            let (text, pill, change) =
                (laid_out(cx, text), laid_out(cx, pill), laid_out(cx, change));
            assert!(text.right() <= pill.left(), "{text:?} ends before {pill:?}");
            assert!(pill.right() <= change.left(), "{pill:?} ends before {change:?}");
            assert!(change.right() <= px(960.0), "{change:?} inside the window");
        }
    });
}

/// Each child of a scrolling column keeps its height, one clipped with
/// `overflow: hidden` among them; one that says its own shrink keeps it,
/// and a column that does not scroll squeezes as before.
#[test]
fn what_a_scroll_holds_keeps_its_size() {
    let clipped = || crate::gpui::div().style("overflow", "hidden").text("x");
    let mut tree = crate::gpui::div()
        .flex_col()
        .child(
            crate::gpui::div()
                .flex_col()
                .style("overflow-y", "auto")
                .child(clipped())
                .child(clipped().style("flex-shrink", "1")),
        )
        .child(clipped());
    keep_whole_in_scrolls(&mut tree);
    let shrink = |el: &Element| {
        el.styles
            .iter()
            .filter(|(k, _)| k == "flex-shrink")
            .map(|(_, v)| v.clone())
            .collect::<Vec<_>>()
    };
    let scroll = &tree.children[0];
    assert_eq!(shrink(&scroll.children[0]), ["0"], "kept whole");
    assert_eq!(shrink(&scroll.children[1]), ["1"], "its own say stands");
    assert!(shrink(&tree.children[1]).is_empty(), "not in a scroll");
    assert!(shrink(scroll).is_empty(), "the scroll itself is the column's to size");
}

#[test]
fn overflow_auto_or_scroll_scrolls_on_its_axis() {
    let axes = |k: &str, v: &str| scroll_axes(&[(k.to_string(), v.to_string())]);
    assert_eq!(axes("overflow-x", "auto"), (true, false), "a horizontal scroll");
    assert_eq!(axes("overflow-x", "scroll"), (true, false));
    assert_eq!(axes("overflow-y", "auto"), (false, true));
    assert_eq!(axes("overflow-x", "hidden"), (false, false));
}

#[test]
fn every_style_in_the_list_is_drawn() {
    for k in STYLES {
        assert!(style(gpui_div(), k, "0").is_ok(), "{k}");
    }
    assert!(style(gpui_div(), "letter-spacing", "0").is_err(), "one it cannot draw");
}

/// One side's padding, a resting control's opacity and a border's own
/// colour are drawn, not dropped.
#[test]
fn a_sides_padding_opacity_and_a_border_colour_are_drawn() {
    for (k, v) in [
        ("padding-top", "14px"),
        ("padding-right", "8px"),
        ("padding-bottom", "2px"),
        ("padding-left", "28px"),
        ("opacity", "0.45"),
        ("border-color", crate::gpui::palette::AMBER),
    ] {
        assert!(style(gpui_div(), k, v).is_ok(), "{k}: {v}");
        assert!(STYLES.contains(&k), "{k} is listed");
    }
}

#[test]
fn prose_of_several_lines_wraps_each_line() {
    assert_eq!(text_lines("one line", false, false), None);
    assert_eq!(
        text_lines("first\n\nthird", false, false),
        Some(vec![("first", false), ("", false), ("third", false)])
    );
    assert_eq!(text_lines("a\nb", false, true), Some(vec![("a", true), ("b", true)]));
}
