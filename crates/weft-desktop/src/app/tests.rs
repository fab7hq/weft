use std::io::Write as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use weft_core::conversation::{Item, Kind};
use weft_core::harness::{Harness, Harnesses};
use weft_core::ledger::{Check, Report, Sent, Unit};
use weft_core::onboarding::{Row as SetupRow, State as SetupState, View as SetupView};
use weft_core::sessions::{Row, State};
use weft_core::state::{SavedPaneTab, SavedTabGroup, SplitLayout, WeftState, WindowBounds};
use weft_core::turns::Turn;
use weft_core::words;
use weft_proto::{Call, Event, Line, Lines};

use super::*;
use crate::action::{
    Action, BarAct, Focus, Notified, PaneAct, Setting, SettingsTab, SheetAct, TreeAct, WindowAct,
};
use crate::gpui::{Element, palette};

/// The daemon's end of a project's link, played by the test: it reads the
/// calls the desktop writes and writes answers and events back.
pub(crate) struct Wire {
    lines: Lines<UnixStream>,
    out: UnixStream,
}

/// What an act asks, without its id.
fn bare(call: Call) -> Call {
    match call {
        Call::Once { call, .. } => *call,
        call => call,
    }
}

impl Wire {
    pub(crate) fn on(client: &mut ProjectClient) -> Wire {
        let (ours, theirs) = UnixStream::pair().expect("a socket pair");
        client.wire(ours);
        theirs.set_read_timeout(Some(Duration::from_millis(50))).expect("timeout");
        let out = theirs.try_clone().expect("a second handle");
        Wire { lines: Lines::new(theirs), out }
    }

    /// Every call written since, once the writer has had a moment.
    pub(crate) fn calls(&mut self) -> Vec<(u64, Call)> {
        let mut got = Vec::new();
        while let Ok(Some(line)) = self.lines.next() {
            if let Line::Call { id, call } = line {
                got.push((id, bare(call)));
            }
        }
        got
    }

    /// The next call the desktop writes.
    pub(crate) fn call(&mut self) -> (u64, Call) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if let Ok(Some(Line::Call { id, call })) = self.lines.next() {
                return (id, bare(call));
            }
        }
        panic!("the desktop made no call");
    }

    /// The id of the next act the desktop asks.
    pub(crate) fn act_id(&mut self) -> String {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if let Ok(Some(Line::Call { call: Call::Once { act, .. }, .. })) = self.lines.next() {
                return act;
            }
        }
        panic!("the desktop asked no act");
    }

    pub(crate) fn answer(&mut self, id: u64, result: Value) {
        self.out.write_all(&Line::Result { id, result }.encode()).expect("written");
    }

    pub(crate) fn refuse(&mut self, id: u64, message: &str) {
        let line = Line::Error { id, code: "refused".into(), message: message.into() };
        self.out.write_all(&line.encode()).expect("written");
    }

    /// A refusal with the daemon's own code.
    pub(crate) fn refuse_as(&mut self, id: u64, code: &str, message: &str) {
        let line = Line::Error { id, code: code.into(), message: message.into() };
        self.out.write_all(&line.encode()).expect("written");
    }

    pub(crate) fn event(&mut self, event: Event) {
        self.out.write_all(&Line::Event(event).encode()).expect("written");
    }

    /// The daemon goes.
    pub(crate) fn hang_up(self) {
        let _ = self.out.shutdown(std::net::Shutdown::Both);
    }
}

/// Take what the daemon sent until `done` holds.
#[track_caller]
pub(crate) fn pumped(app: &mut WeftDesktopApp, done: impl Fn(&WeftDesktopApp) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        app.pump();
        if done(app) {
            return;
        }
        assert!(Instant::now() < deadline, "the desktop never took what the daemon sent");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Start an agent of `harness` from the `+` and answer as the daemon does:
/// its session told, then its pane's id. Its pane.
pub(crate) fn start(app: &mut WeftDesktopApp, wire: &mut Wire, harness: &str) -> u32 {
    let root = app.store.clients[0].root.clone();
    app.dispatch(TreeAct::StartAgent { project: root, harness: harness.into(), account: None });
    // What an agent started before it asked meanwhile is not this start.
    let (id, h) = loop {
        if let (id, Call::StartSession { harness, .. }) = wire.call() {
            break (id, harness);
        }
    };
    let pane = app.store.clients[0].panes.iter().map(|p| p.id + 1).max().unwrap_or(0);
    let state = json!({"pane": pane, "harness": h, "folder": "/work/weft",
                       "runs": "headless", "turn": false});
    wire.event(Event::Session { state });
    wire.answer(id, json!({"pane": pane}));
    pumped(app, |a| a.active_tab().is_some_and(|t| t.pane == pane));
    pane
}

/// The agent in `pane` as the daemon tells it: at work, waiting on its
/// person, or at rest.
pub(crate) fn turn_of(pane: u32, harness: &str, turn: Option<Turn>) -> Event {
    let (works, asks) = match turn {
        Some(Turn::Working) => (json!(true), 0),
        Some(Turn::Waiting) => (json!(false), 1),
        None => (Value::Null, 0),
        _ => (json!(false), 0),
    };
    let state = json!({"pane": pane, "harness": harness, "folder": "/work/weft",
                       "runs": "headless", "turn": works, "hooks_to_review": asks});
    Event::Session { state }
}

fn sample_harnesses() -> Harnesses {
    let mk = |name: &str, title: &str, prog: &str| Harness {
        name: name.to_string(),
        title: title.to_string(),
        program: prog.to_string(),
        limits: None,
        verified: Some("2.1.300".into()),
        args: Vec::new(),
        config_env: None,
        config_default: format!(".{name}"),
        home: None,
        list: vec!["list".into()],
        add_marketplace: None,
        install_plugin: None,
        update_marketplace: None,
        update_plugin: None,
        uninstall_plugin: None,
        remove_marketplace: None,
        listing: None,
        manifest: None,
        skills: None,
        native: None,
        resume: vec!["--resume".into()],
        unset_env: Vec::new(),
        signal: None,
        listen: None,
        server_args: Vec::new(),
        trust: None,
        servers: None,
        headless: weft_core::headless::Headless::of(
            &json!({"speaks": "stream-json", "command": []}),
        )
        .expect("headless"),
        sign_in: Some(weft_core::harness::SignIn {
            command: vec!["login".into()],
            ..Default::default()
        }),
        conversation: None,
        eval: None,
        steps: Default::default(),
    };
    // Codex says what a judge there takes, as its harness file does.
    let codex = Harness {
        eval: weft_core::harness::fixture::harnesses().find("codex").and_then(|h| h.eval.clone()),
        ..mk("codex", "Codex", "codex")
    };
    Harnesses(vec![
        mk("antigravity", "Antigravity", "agy"),
        mk("claude", "Claude Code", "claude"),
        codex,
        mk("grok", "Grok Build", "grok"),
    ])
}

/// Every sample harness installed with Weft's plugin in it: each can be started.
pub(crate) fn all_ready(harnesses: &Harnesses) -> SetupView {
    let rows = harnesses
        .iter()
        .map(|h| SetupRow {
            name: h.name.clone(),
            title: h.title.clone(),
            program: h.program.clone(),
            state: SetupState::Ready { version: None },
            version: None,
            accounts: None,
            limits: Vec::new(),
        })
        .collect();
    SetupView { rows, ..Default::default() }
}

fn populate_sample_project(c: &mut ProjectClient) {
    c.harnesses = sample_harnesses();
    c.setup = Some(all_ready(&c.harnesses));
    let u1 = Unit {
        ask_id: "ask_1".into(),
        title: "fix login".into(),
        harness: "antigravity".into(),
        confirmed: true,
        sent: Sent::TakenByAgent,
        ..Default::default()
    };
    let u2 = Unit {
        ask_id: "ask_2".into(),
        title: "telemetry".into(),
        harness: "claude".into(),
        confirmed: false,
        sent: Sent::TakenByAgent,
        requested_only: true,
        ..Default::default()
    };
    let check = Check { eval_id: "evl_3".into(), report: Report::default(), judged_by: None };
    let u3 = Unit {
        ask_id: "ask_3".into(),
        title: "health endpoint".into(),
        harness: "codex".into(),
        confirmed: true,
        sent: Sent::TakenByAgent,
        check: Some(check.clone()),
        ..Default::default()
    };
    let u4 = Unit {
        ask_id: "ask_4".into(),
        title: "build number".into(),
        harness: "codex".into(),
        confirmed: true,
        sent: Sent::TakenByAgent,
        check: Some(Check { eval_id: "evl_2".into(), ..check }),
        sealed: Some("accepted".into()),
        seal_id: Some("sel_4".into()),
        ..Default::default()
    };
    c.units = vec![u1, u2, u3, u4];
    for (u, minute) in c.units.iter_mut().zip([29, 20, 10, 5]) {
        u.asked_at = format!("2026-10-08T11:{minute:02}:00Z");
    }

    let mut r1 = Row::of("antigravity", "s1", State::Running, Some(Turn::Waiting), 1124);
    r1.title = Some("fix login".into());
    r1.pane = Some(0);
    let mut r2 = Row::of("codex", "s2", State::Running, Some(Turn::Working), 1131);
    r2.pane = Some(1);
    let mut r3 = Row::of("claude", "s3", State::Running, Some(Turn::TurnEnded), 1052);
    r3.title = Some("health endpoint".into());
    r3.pane = Some(2);
    let mut r4 = Row::of("claude", "s4", State::Ended, None, 912);
    r4.title = Some("readme fix".into());
    c.sessions = vec![r1, r2, r3, r4];
    // Earlier ones the daemon counts, and the first page of them read.
    c.earlier = 14;
    c.earlier_rows.rows = (0..14)
        .map(|i| Row::of("claude", &format!("old_{i}"), State::Ended, None, 800 - i))
        .collect();
    c.earlier_rows.total = 14;

    // health endpoint judged by Eval 3; build number sealed by Seal 4 on Eval 2.
    let record = weft_core::work::record(&[
        json!({"type": "eval.opened", "id": "evl_2", "time": "2026-10-08T11:06:00Z",
               "data": {"basis": {"asks": ["ask_4"]}}}),
        json!({"type": "eval.completed", "id": "evl_2", "time": "2026-10-08T11:07:00Z",
               "data": {"basis": {"asks": ["ask_4"]}, "report": {"faults": 0}}}),
        json!({"type": "seal.created", "id": "sel_4", "time": "2026-10-08T11:08:00Z",
               "actor": {"kind": "human"}, "links": [{"rel": "seals", "id": "evl_2"}],
               "data": {"disposition": "accepted"}}),
        json!({"type": "eval.opened", "id": "evl_3", "time": "2026-10-08T11:11:00Z",
               "data": {"basis": {"asks": ["ask_3"]}}}),
        json!({"type": "eval.completed", "id": "evl_3", "time": "2026-10-08T11:12:00Z",
               "data": {"basis": {"asks": ["ask_3"]}, "report": {"faults": 0}}}),
    ]);
    c.work = weft_core::work::work(&c.units, &record);
}

fn home_with(state: WeftState) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    save_state_to_home(tmp.path(), &state).unwrap();
    tmp
}

#[test]
fn a_state_that_cannot_be_read_is_kept_beside_the_next_one() {
    let tmp = home_with(WeftState::default());
    let weft = tmp.path().join(".fab7/weft");
    std::fs::write(weft.join("state.json"), "{\"open_projects\": [").unwrap();
    save_state_to_home(tmp.path(), &load_state_from_home(tmp.path())).unwrap();
    let aside = std::fs::read_to_string(weft.join("state.json.unreadable")).unwrap();
    assert_eq!(aside, "{\"open_projects\": [");
}

pub(crate) fn sample_app(turbo: bool) -> (tempfile::TempDir, WeftDesktopApp) {
    let tmp = home_with(WeftState {
        open_projects: vec![PathBuf::from("/work/weft")],
        ..Default::default()
    });
    let mut app = WeftDesktopApp::new(tmp.path().to_path_buf(), "studio");
    app.store.clients[0].turbo = turbo;
    app.store.clients[0].config = Some(serde_json::json!({"machine": {"turbo": turbo}}));
    populate_sample_project(&mut app.store.clients[0]);
    (tmp, app)
}

/// The sample app, linked to a wire the test answers on.
pub(crate) fn wired_app() -> (tempfile::TempDir, WeftDesktopApp, Wire) {
    let (tmp, mut app) = sample_app(false);
    let wire = Wire::on(&mut app.store.clients[0]);
    (tmp, app, wire)
}

pub(crate) fn seal(id: &str, n: usize, eval: Option<&str>) -> weft_core::work::Seal {
    weft_core::work::Seal {
        id: id.into(),
        n,
        at: String::new(),
        disposition: "accepted".into(),
        by: "you".into(),
        eval: eval.map(str::to_string),
        reason: None,
    }
}

/// What the window writes, written: the state as `state.json` now holds it.
fn saved(app: &mut WeftDesktopApp) -> WeftState {
    if let Some((home, state)) = app.unsaved_state() {
        save_state_to_home(&home, &state).unwrap();
    }
    load_state_from_home(&app.home)
}

fn weft() -> PathBuf {
    PathBuf::from("/work/weft")
}

/// Every element of a tree, depth first.
pub(super) fn every(el: &Element) -> Vec<&Element> {
    let mut out = vec![el];
    for c in &el.children {
        out.extend(every(c));
    }
    out
}

fn style<'a>(el: &'a Element, k: &str) -> Option<&'a str> {
    el.styles.iter().find(|(ek, _)| ek == k).map(|(_, v)| v.as_str())
}

fn item(id: &str, kind: Kind, at: Option<i64>, text: Option<&str>) -> Item {
    Item {
        command: None,
        id: id.into(),
        kind,
        at,
        text: text.map(str::to_string),
        tool: None,
        arg: None,
        call: None,
        failed: None,
        files: Vec::new(),
        refs: Vec::new(),
        sent: None,
        mentions: Vec::new(),
    }
}

#[test]
fn restores_window_bounds_and_open_projects_from_durable_state_json() {
    let mut initial = WeftState {
        open_projects: vec![PathBuf::from("/work/weft"), PathBuf::from("/work/docs")],
        folded_projects: vec![PathBuf::from("/work/docs")],
        ..Default::default()
    };
    initial.settings.sidebar_open = true;
    initial.settings.window_bounds =
        Some(WindowBounds { x: 120.0, y: 80.0, width: 1440.0, height: 900.0 });
    let tmp = home_with(initial);
    let home = tmp.path().to_path_buf();

    let mut app = WeftDesktopApp::new(home, "studio");
    assert_eq!(app.store.clients.len(), 2);
    assert_eq!(app.store.clients[0].name, "weft");
    assert_eq!(app.store.clients[1].name, "docs");
    assert_eq!(
        app.state.settings.window_bounds,
        Some(WindowBounds { x: 120.0, y: 80.0, width: 1440.0, height: 900.0 })
    );
    let projects = app.tree_projects();
    assert!(!projects[0].project.folded);
    assert!(projects[1].project.folded, "docs was folded in state.json");

    app.dispatch(TreeAct::CloseProject(PathBuf::from("/work/docs")));
    app.dispatch(BarAct::Proceed);
    assert_eq!(saved(&mut app).open_projects, vec![weft()]);
}

#[test]
fn renders_header_and_collapsible_tree() {
    let (_tmp, mut app) = sample_app(true);
    app.selection = Some(TreeSelection::Agent { project: weft(), session: "s1".into() });
    // The list hides only beside an agent or a page: with neither it is the
    // page.
    app.state.settings.sidebar_open = false;
    let alone = app.render();
    assert!(alone.find_layer("the list's toggle").is_none());
    assert!(alone.find_layer("tree").is_some());
    app.places.open(ActiveSheet::Team { project: weft(), weave: "delivery".into() });
    let page = app.render();
    assert!(page.find_layer("the list's toggle").is_some());
    assert!(page.find_layer("tree").is_none(), "hidden beside a page");
    app.places.close();
    app.state.settings.sidebar_open = true;
    app.ensure_tab_in_active_pane(SavedPaneTab { project: weft(), pane: 2 });
    let root = app.render();
    assert!(root.find_layer("the list's toggle").is_some());
    // Turbo is on the agents' titles and Updates in ☰, never in the bar.
    assert!(root.find_layer("turbo pill").is_none());
    assert!(root.find_layer("updates pill").is_none());
    // The bell, amber, counts what is unread.
    assert_eq!(root.find_layer("bell count").expect("the bell's count").all_text(), "1");

    let tree = root.find_layer("tree").expect("tree open");
    for layer in [
        "search",
        "row weft",
        "section AGENTS",
        "row agent antigravity fix login",
        "row agent claude readme fix",
        "section TEAMS",
        "row new team",
        "section HISTORY",
        "row history",
    ] {
        assert!(tree.find_layer(layer).is_some(), "{layer}");
    }

    app.typing.search.set_text("login");
    let searched = app.render();
    let stree = searched.find_layer("tree").unwrap();
    assert!(stree.all_text().contains("1 match"));
    assert!(stree.find_layer("row agent antigravity fix login").is_some());
    assert!(stree.find_layer("row agent codex").is_none());
    app.dispatch(TreeAct::ClearSearch);
    assert!(app.typing.search.text().is_empty());

    app.dispatch(WindowAct::ToggleSidebar);
    assert!(!app.state.settings.sidebar_open);
    let collapsed = app.render();
    assert!(collapsed.find_layer("tree").is_none());
    let toggle = collapsed.find_layer("the list's toggle").unwrap();
    assert_eq!(toggle.aria_label.as_deref(), Some("Show the list"));
    assert!(!saved(&mut app).settings.sidebar_open);
}

#[test]
fn a_harness_not_ready_is_greyed_on_the_start_page_and_starts_nothing() {
    let (_tmp, mut app, mut wire) = wired_app();
    let row = |name: &str, state| SetupRow {
        name: name.into(),
        title: name.into(),
        program: name.into(),
        state,
        version: None,
        accounts: None,
        limits: Vec::new(),
    };
    app.store.clients[0].setup = Some(SetupView {
        rows: vec![
            row("antigravity", SetupState::NotFound),
            row("claude", SetupState::Ready { version: None }),
            row("codex", SetupState::NotSetUp),
            row("grok", SetupState::Unknown),
        ],
        ..Default::default()
    });
    app.dispatch(TreeAct::NewAgent(weft()));
    let root = app.render();
    let page = root.find_layer("sheet Start").expect("its page");
    let row = |name: &str| page.find_layer(&format!("start {name}")).unwrap();
    // One that would not say is not known to have the plugin: greyed too.
    for (name, why) in [
        ("antigravity", "settings.apps.missing"),
        ("codex", "settings.apps.setup"),
        ("grok", "settings.apps.unknown"),
    ] {
        assert!(row(name).action.is_none(), "{name} is not picked");
        let said = row(name).all_text();
        assert!(said.contains(&words::word(why).to_lowercase()), "{said}");
    }
    // Only the one installed with the plugin in it starts, picked already.
    assert!(row("claude").action.is_some());
    let bg = row("claude").styles.iter().find(|(k, _)| k == "background").map(|(_, v)| v.as_str());
    assert_eq!(bg, Some(palette::SELECTED_BG), "the first that can start");
    let start = page.find_layer("btn Start").unwrap().action.clone().unwrap();
    let claude = TreeAct::StartAgent { project: weft(), harness: "claude".into(), account: None };
    assert_eq!(start, claude.into());

    // Asked for anyway, it says why and asks the daemon nothing.
    app.dispatch(TreeAct::StartAgent {
        project: weft(),
        harness: "antigravity".into(),
        account: None,
    });
    assert!(wire.calls().is_empty(), "no StartSession");
    let sentence = app.acts.failed.clone().expect("why not");
    assert!(sentence.contains("Antigravity is not ready to start: not installed"), "{sentence}");
}

#[test]
fn an_agent_starts_from_the_plus_and_its_tab_opens_when_the_daemon_gives_its_pane() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.state.panes.groups.clear();
    app.dispatch(TreeAct::NewAgent(weft()));
    let root = app.render();
    let page = root.find_layer("sheet Start").expect("its page");
    assert!(page.all_text().contains("Start an agent in weft"));
    for h in ["antigravity", "claude", "codex", "grok"] {
        assert!(page.find_layer(&format!("start {h}")).is_some(), "{h}");
    }

    app.dispatch(SheetAct::PickStart { app: "antigravity".into(), account: None });
    let start = app.render().find_layer("btn Start").unwrap().action.clone().unwrap();
    app.dispatch(start);
    assert!(app.places.page().is_none(), "the page closes on start");
    let (id, call) = wire.call();
    assert!(matches!(call, Call::StartSession { ref harness, .. } if harness == "antigravity"));
    assert!(app.state.panes.groups.is_empty(), "no tab before the daemon says which pane");
    wire.answer(id, json!({"pane": 7}));
    pumped(&mut app, |a| !a.state.panes.groups.is_empty());

    let saved = saved(&mut app);
    assert_eq!(saved.panes.groups[0].tabs[0].pane, 7);
    assert_eq!(saved.panes.groups[0].tabs[0].project, weft());
}

#[test]
fn splits_up_to_four_panes_and_restores_layout_across_restarts() {
    let (tmp, mut app, mut wire) = wired_app();
    app.state.panes.groups.clear();
    for h in ["claude", "codex", "grok", "antigravity"] {
        start(&mut app, &mut wire, h);
    }
    assert_eq!(app.state.panes.groups.len(), 1);
    assert_eq!(app.state.panes.groups[0].tabs.len(), 4);

    app.dispatch(PaneAct::ToggleLayoutMenu(0));
    assert!(app.render().find_layer("layout menu").is_some());
    app.dispatch(PaneAct::SplitRight(0));
    assert_eq!(app.state.panes.layout, SplitLayout::TwoColumns);
    app.dispatch(PaneAct::SplitDown(0));
    assert_eq!(app.state.panes.layout, SplitLayout::ThreeRight);
    app.dispatch(PaneAct::SplitRight(0));
    assert_eq!(app.state.panes.layout, SplitLayout::FourGrid);
    app.dispatch(PaneAct::SplitRight(0));
    assert_eq!(app.state.panes.groups.len(), 4);
    assert_eq!(app.acts.failed.as_deref(), Some(words::word("web.why.four_panes")));

    saved(&mut app);
    let restarted = WeftDesktopApp::new(tmp.path().to_path_buf(), "studio");
    assert_eq!(restarted.state.panes.layout, SplitLayout::FourGrid);

    app.dispatch(PaneAct::JoinAll);
    assert_eq!(app.state.panes.groups.len(), 1);
    assert_eq!(app.state.panes.groups[0].tabs.len(), 4);
    assert_eq!(app.state.panes.layout, SplitLayout::Single);
}

#[test]
fn the_conversation_is_read_through_the_daemon_and_drawn() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.state.panes.groups.clear();
    let pane = start(&mut app, &mut wire, "antigravity");
    let (id, call) = wire.call();
    assert_eq!(
        call,
        Call::Read {
            what: "conversation".into(),
            unit: String::new(),
            pane: Some(pane),
            before: None,
            after: None,
            q: None,
        }
    );
    let mut step = item("20.0", Kind::Step, Some(1121), None);
    step.tool = Some("Read".into());
    step.arg = Some("src/login.rs".into());
    step.failed = Some(false);
    let items = vec![
        item("0.0", Kind::Person, Some(1118), Some("fix login")),
        item("10.0", Kind::Agent, None, Some("I'll update src/login.rs.\nThen run the tests.")),
        step,
        item("50.0", Kind::Agent, Some(1124), Some("Should a failed refresh retry once?")),
    ];
    wire.answer(id, json!({"conversation": {"items": items}}));
    pumped(&mut app, |a| a.store.conversations.contains_key(&(weft(), pane)));

    let dom = app.render();
    assert!(dom.find_layer("msg you").is_some());
    let first = dom.find_layer("msg antigravity").expect("its first reply");
    assert!(first.all_text().contains("I'll update src/login.rs.\nThen run the tests."));
    assert!(!first.all_text().contains("11:20"), "no time where none was given");
    let folded = dom.find_layer("tool steps folded").unwrap().all_text();
    assert_eq!(folded, "▸ 1 tool step · Read src/login.rs", "folded, it says what they were");

    app.dispatch(PaneAct::ToggleSteps { project: weft(), pane, block: 0 });
    assert!(app.render().find_layer("step Read").is_some());
}

#[test]
fn a_restored_split_keeps_each_agent_in_its_own_pane() {
    let tab = |pane| SavedPaneTab { project: weft(), pane };
    let mut initial = WeftState { open_projects: vec![weft()], ..Default::default() };
    initial.panes.layout = SplitLayout::TwoColumns;
    initial.panes.groups = vec![
        SavedTabGroup { tabs: vec![tab(0)], ..Default::default() },
        SavedTabGroup { tabs: vec![tab(1)], ..Default::default() },
    ];
    let tmp = home_with(initial.clone());
    let mut app = WeftDesktopApp::new(tmp.path().to_path_buf(), "studio");
    let mut client = ProjectClient::disconnected(weft(), "weft");
    client.panes = vec![PaneView::new(0, "sh".into()), PaneView::new(1, "sh".into())];
    app.integrate_connected_client(client);
    assert_eq!(app.state.panes.groups, initial.panes.groups, "nothing shown twice, nothing moved");
}

#[test]
fn a_judge_pane_is_listed_under_its_eval_and_never_as_an_agent() {
    let tmp = home_with(WeftState { open_projects: vec![weft()], ..Default::default() });
    let mut app = WeftDesktopApp::new(tmp.path().to_path_buf(), "studio");
    let mut client = ProjectClient::disconnected(weft(), "weft");
    client.notify = true;
    let judge = |id, eval: &str| {
        let mut p = PaneView::new(id, "codex".into());
        (p.judge, p.turn) = (Some(eval.into()), Some(Turn::Waiting));
        p
    };
    client.panes = vec![PaneView::new(0, "sh".into()), judge(1, "evl_1"), judge(2, "evl_2")];
    app.integrate_connected_client(client);
    let tabs: Vec<u32> =
        app.state.panes.groups.iter().flat_map(|g| &g.tabs).map(|t| t.pane).collect();
    assert_eq!(tabs, [0], "a judge opens no tab of its own");
    let under = |eval| app.store.clients[0].judges(eval).iter().map(|p| p.id).collect::<Vec<_>>();
    assert_eq!((under("evl_1"), under("evl_2")), (vec![1], vec![2]));
    app.notice_waiting();
    assert!(app.notices.is_empty(), "a judge waiting is not the person's agent waiting");
}

#[test]
fn four_panes_each_tell_the_daemon_their_own_size_once() {
    let (_tmp, mut app, mut wire) = wired_app();
    let sizes = [(1, 22, 97), (2, 22, 69), (3, 17, 97), (4, 17, 69)];
    for (pane, rows, cols) in sizes {
        app.resize_pane(&weft(), pane, rows, cols);
        app.resize_pane(&weft(), pane, rows, cols);
    }
    let told: Vec<_> = wire
        .calls()
        .into_iter()
        .filter_map(|(_, c)| match c {
            Call::Resize { pane, rows, cols } => Some((pane, rows, cols)),
            _ => None,
        })
        .collect();
    assert_eq!(told, sizes, "one each, and never twice for the same size");
}

/// WORK is a row per unit of work with one status; a unit opens as its
/// workflow, and its Eval and Seal name it.
#[test]
fn work_from_before_opens_as_its_workflow_and_offers_nothing() {
    let (_tmp, mut app, _wire) = wired_app();
    app.dispatch(TreeAct::SelectWork { project: weft(), unit: "ask_3".into() });
    let dom = app.render();
    let sheet = dom.find_layer("sheet Unit").expect("the unit's Details");
    let text = sheet.all_text();
    for said in ["health endpoint", "codex · ", "EVAL 2", "not sealed yet"] {
        assert!(text.contains(said), "{said} in {text}");
    }
    assert!(sheet.find_layer("step 3").is_some(), "Ask, Eval, not sealed");
    for act in ["btn Ask", "btn Follow up", "btn Eval", "btn Seal", "btn Undo"] {
        assert!(sheet.find_layer(act).is_none(), "{act}: it is there to be read");
    }
}

#[test]
fn a_seal_records_the_decision_and_the_reason_picked() {
    let (_tmp, mut app, mut wire) = wired_app();
    super::seal_tests::no_questions(&mut app, &mut wire);
    let dialog = app.render().find_layer("Seal disposition bar").expect("the Seal").all_text();
    for said in ["Seal this work?", "DECISION", "Nothing is sent to its agent."] {
        assert!(dialog.contains(said), "{said} in {dialog}");
    }
    let (project, eval) = (weft(), "evl_3".to_string());
    app.dispatch(BarAct::PickDisposition {
        project: project.clone(),
        eval: eval.clone(),
        disposition: "rejected".into(),
    });
    assert!(app.render().find_layer("reason not_what_i_asked").is_some(), "a reject's reasons");
    let (disposition, reason) = ("rejected".to_string(), Some("not_what_i_asked".to_string()));
    app.dispatch(BarAct::ConfirmSeal { project, eval, disposition, reason });
    let sealed = wire.calls().into_iter().rev().find_map(|(_, c)| match c {
        Call::Act { act, text, draft, .. } if act == "seal" => Some((text, draft)),
        _ => None,
    });
    let (text, draft) = sealed.expect("a Seal");
    assert_eq!(text.as_deref(), Some("rejected"));
    assert_eq!(draft.and_then(|d| d.reason).as_deref(), Some("not_what_i_asked"));
}

#[test]
fn a_sealed_eval_says_why_it_cannot_be_sealed_again() {
    let (_tmp, mut app, _wire) = wired_app();
    let sealed =
        app.store.clients[0].work.record.seals.iter().find_map(|s| s.eval.clone()).unwrap();
    app.dispatch(SheetAct::Seal { project: weft(), eval: sealed });
    assert!(app.acts.failed.is_some());
    assert_eq!(app.dialogs.bar, BottomBarState::None);
}

/// The last act the desktop asked of the daemon, past any reads.
fn acted(wire: &mut Wire) -> Call {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some((_, call)) =
            wire.calls().into_iter().rev().find(|(_, c)| matches!(c, Call::Act { .. }))
        {
            return call;
        }
        assert!(Instant::now() < deadline, "no act was asked");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Accepted work offers nothing after its Seal: no Keep a rule, no Commit.
#[test]
fn accepted_work_offers_nothing() {
    let (_tmp, mut app, _wire) = wired_app();
    app.dispatch(TreeAct::SelectWork { project: weft(), unit: "ask_4".into() });
    let unit = app.render().find_layer("sheet Unit").expect("the unit").all_text();
    for gone in ["AFTER THE SEAL", "Keep a rule", "Commit", "Undo"] {
        assert!(!unit.contains(gone), "no {gone}: {unit}");
    }
    // Nor the acts of open work: sealed, it is done with.
    let sheet = app.render().find_layer("sheet Unit").unwrap().clone();
    for gone in ["btn Follow up", "btn Eval", "btn Seal"] {
        assert!(sheet.find_layer(gone).is_none(), "no {gone} on accepted work");
    }
}

/// Undo is one dialog: it reads the commits from where the work started up
/// to now, newest first, that one picked already; the person may pick a
/// later one, and Undo sends the one picked.
#[test]
fn undo_puts_the_work_back_to_the_commit_picked() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.dispatch(SheetAct::Undo { project: weft(), eval: "evl_4".into() });
    let (id, call) = wire.call();
    assert!(
        matches!(&call, Call::Read { what, unit, .. } if what == "commits" && unit == "evl_4"),
        "{call:?}"
    );
    let commit = |id: &str, subject: &str, start: bool| json!({"id": format!("{id}ffff"), "short": id, "subject": subject, "when": "11:02", "start": start});
    wire.answer(
        id,
        json!({"commits": [
            commit("e81b7c2", "Return 503 while the database is down", false),
            commit("7ab3d10", "Add a health endpoint", false),
            commit("4f2a9c1", "Tidy the router", true),
        ]}),
    );
    pumped(&mut app, |a| matches!(a.dialogs.bar, BottomBarState::Undo { .. }));
    let bar = app.render().find_layer("Undo bar").expect("its dialog").all_text();
    for said in
        ["Undo this work?", "PUT BACK TO", "3 commits", "Tidy the router", "where it started"]
    {
        assert!(bar.contains(said), "{said} in {bar}");
    }
    assert!(!bar.contains("puts your files back"), "no sentence: {bar}");
    // The list takes the dialog's width, and its acts sit at the right (17.17).
    let dom = app.render();
    let stretched = |layer: &str| {
        dom.find_layer(layer)
            .unwrap_or_else(|| panic!("{layer}"))
            .styles
            .iter()
            .any(|(k, v)| k == "align-self" && v == "stretch")
    };
    assert!(stretched("undo list") && stretched("undo acts"), "both stretch across the dialog");
    assert!(matches!(app.dialogs.bar, BottomBarState::Undo { picked: 2, .. }), "where it started");

    app.dispatch(BarAct::PickCommit(1));
    app.dispatch(BarAct::Undo);
    let call = acted(&mut wire);
    assert!(
        matches!(&call, Call::Act { act, eval, text, .. }
            if act == "undo" && eval.as_deref() == Some("evl_4") && text.as_deref() == Some("7ab3d10ffff")),
        "{call:?}"
    );
    assert_eq!(app.dialogs.bar, BottomBarState::None, "Undo closes it");
}

/// A step row opens its stage, and the stage leads back to its unit; so
/// does the Eval view opened from it.
#[test]
fn a_units_stage_opens_from_its_row_and_leads_back_to_it() {
    let (_tmp, mut app) = sample_app(false);
    app.dispatch(TreeAct::SelectWork { project: weft(), unit: "ask_3".into() });
    let dom = app.render();
    let step = dom.find_layer("step 1").expect("the Ask's step");
    assert!(step.action.is_some(), "the whole row opens it");
    assert!(dom.find_layer("step 2").and_then(|s| s.action.clone()).is_some(), "the Eval's too");
    app.dispatch(TreeAct::SelectAsk { project: weft(), unit: "ask_3".into() });
    let back = app.render().find_layer("sheet back").expect("a way back").all_text();
    assert_eq!(back, "‹ health endpoint");
    app.dispatch(SheetAct::Back);
    assert!(matches!(app.places.page(), Some(ActiveSheet::Unit { unit, .. }) if unit == "ask_3"));
    assert!(app.render().find_layer("sheet back").is_none(), "the unit is where it began");

    app.dispatch(SheetAct::EvalView { project: weft(), eval: "evl_3".into() });
    assert!(app.render().all_text().contains("‹ health endpoint"));
    app.dispatch(SheetAct::Back);
    assert!(matches!(app.places.page(), Some(ActiveSheet::Unit { .. })));
    // Chosen from the tree, a unit starts again: nothing to go back to.
    app.dispatch(TreeAct::SelectSeal { project: weft(), seal: "sel_4".into() });
    app.dispatch(TreeAct::SelectWork { project: weft(), unit: "ask_1".into() });
    assert_eq!(app.places.depth(), 1);
}

/// A tab is an agent of its project: once the daemon has said which panes a
/// project has, a tab of a pane it does not have (one from before the daemon
/// started again) goes, and the project's own agents stay.
#[test]
fn a_tab_of_a_pane_the_daemon_does_not_have_goes() {
    let (_tmp, mut app) = sample_app(false);
    app.state.panes.groups.clear();
    app.store.clients[0].panes = vec![PaneView::new(1, "claude".into())];
    for pane in [1, 7] {
        app.ensure_tab_in_active_pane(SavedPaneTab { project: weft(), pane });
    }
    app.drop_gone_tabs();
    assert_eq!(app.state.panes.groups[0].tabs.len(), 2, "kept until the daemon has said");
    app.store.clients[0].opened = true;
    app.drop_gone_tabs();
    let panes: Vec<u32> = app.state.panes.groups[0].tabs.iter().map(|t| t.pane).collect();
    assert_eq!(panes, [1]);
}

/// What the app keeps per agent, its conversation and draft, leaves with the
/// agent or its project.
#[test]
fn what_is_kept_for_a_gone_agent_or_a_closed_project_goes() {
    let (_tmp, mut app) = sample_app(false);
    app.store.clients[0].panes = vec![PaneView::new(1, "claude".into())];
    app.store.clients[0].opened = true;
    let elsewhere = PathBuf::from("/work/closed");
    for key in [(weft(), 1), (weft(), 7), (elsewhere, 1)] {
        app.store.conversations.insert(key.clone(), Vec::new());
        app.typing.messages.insert(key, TextField::new(Shape::Line));
    }
    app.drop_gone_tabs();
    let kept = [(weft(), 1)];
    assert_eq!(app.store.conversations.keys().cloned().collect::<Vec<_>>(), kept);
    assert_eq!(app.typing.messages.keys().cloned().collect::<Vec<_>>(), kept);
    app.close_project(&weft());
    assert!(app.store.conversations.is_empty() && app.typing.messages.is_empty());
}

#[test]
fn what_was_asked_is_read_through_the_daemon_and_nothing_is_shown_until_it_is() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.dispatch(TreeAct::SelectAsk { project: weft(), unit: "ask_1".into() });
    let reads: Vec<_> = (0..2)
        .map(|_| wire.call())
        .map(|(id, c)| match c {
            Call::Read { what, unit, .. } => (id, what, unit),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(reads[0].1, "source");
    assert_eq!(reads[1].1, "wording");
    let before = app.render().find_layer("sheet WorkDetail").unwrap().clone();
    assert!(!before.all_text().contains("fix the login flow"), "nothing typed before it is read");
    assert!(before.find_layer("loading").is_some(), "lines breathe while it is read");
    wire.answer(reads[0].0, json!({"text": "fix the login flow"}));
    wire.answer(reads[1].0, json!({"text": "Fix login: the token refresh."}));
    pumped(&mut app, |a| a.store.clients[0].read.len() == 2);
    let after = app.render().find_layer("sheet WorkDetail").unwrap().all_text();
    assert!(after.contains("fix the login flow"));
    assert!(after.contains("The prompt antigravity composed:"));
    assert!(after.contains("Fix login: the token refresh."));
}

#[test]
fn a_seals_receipt_is_checked_through_the_daemon_and_not_claimed_before() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.store.clients[0].work.record.seals = vec![seal("sel_4", 4, Some("evl_2"))];
    app.dispatch(TreeAct::SelectSeal { project: weft(), seal: "sel_4".into() });
    let (id, call) = wire.call();
    assert!(
        matches!(call, Call::Read { ref what, ref unit, .. } if what == "seal" && unit == "sel_4")
    );
    let sheet = app.render().find_layer("sheet SealDetail").unwrap().all_text();
    assert!(sheet.contains(words::word("wait.checking_receipt")), "{sheet}");
    assert!(!sheet.contains(words::word("web.seal.holds")));
    wire.answer(id, json!({"seal_id": "sel_4", "codes": ["receipt_hash_mismatch"]}));
    pumped(&mut app, |a| !a.store.clients[0].read.is_empty());
    let sheet = app.render().find_layer("sheet SealDetail").unwrap().all_text();
    assert!(sheet.contains(words::word("web.seal.broken")), "{sheet}");
    assert!(!sheet.contains(words::word("web.seal.holds")));
}

#[test]
fn updates_with_no_project_shows_what_weft_s_own_link_was_told() {
    let tmp = home_with(WeftState::default());
    let mut app = WeftDesktopApp::new(tmp.path().to_path_buf(), "studio");
    assert!(app.store.clients.is_empty());
    assert_eq!(app.wants_own_link(), Some(true), "made, starting the daemon");
    app.dispatch(WindowAct::OpenUpdates);
    let asking = app.render().find_layer("sheet Updates").unwrap().all_text();
    assert!(asking.contains(words::word("desktop.updates.asking")), "{asking}");

    let mut own = ProjectClient::disconnected(PathBuf::new(), String::new());
    own.harnesses = sample_harnesses();
    own.setup = Some(SetupView {
        weft: "0.8.0".into(),
        rows: vec![SetupRow {
            name: "claude".into(),
            title: "Claude Code".into(),
            program: "claude".into(),
            state: SetupState::NotSetUp,
            version: Some("2.1.316".into()),
            accounts: None,
            limits: Vec::new(),
        }],
        ..Default::default()
    });
    app.integrate_own_link(own);
    let upd = app.render().find_layer("sheet Updates").unwrap().clone();
    assert!(upd.all_text().contains("0.8.0"), "{}", upd.all_text());
    // Updates is Weft's versions: a harness is set up in Agent apps.
    assert!(upd.find_layer("update row Claude Code").is_none());
    assert!(upd.find_layer("btn Set up claude").is_none());
    app.places.open(ActiveSheet::Settings { tab: SettingsTab::Apps });
    let apps = app.render();
    let row = apps.find_layer("harness Claude Code").unwrap();
    assert!(row.all_text().contains("plugin is not in it yet"), "{}", row.all_text());
    assert!(row.all_text().contains("2.1.316 · verified on 2.1.300"), "{}", row.all_text());
    assert!(row.find_layer("btn Set up claude").is_some());
    // This one is not connected: it is made again, without starting a daemon
    // the person may have stopped.
    assert_eq!(app.wants_own_link(), Some(false));
}

/// The desktop opens its projects on a daemon already running: what is
/// installed is asked through the first, else every agent app would read as
/// being checked until Updates opens; once it is known, no other asks again.
#[test]
fn a_project_connecting_asks_what_is_installed_while_no_link_knows() {
    let tmp = home_with(WeftState { open_projects: vec![weft()], ..Default::default() });
    let mut app = WeftDesktopApp::new(tmp.path().to_path_buf(), "studio");
    let mut client = ProjectClient::disconnected(weft(), "weft");
    let mut wire = Wire::on(&mut client);
    assert_eq!(app.not_ready("claude"), Some("settings.apps.checking"));
    app.integrate_connected_client(client);
    let (_, call) = wire.call();
    assert!(matches!(&call, Call::Setup { act, .. } if act == "look"), "asked at once: {call:?}");

    app.store.clients[0].setup = Some(weft_core::onboarding::View::default());
    let other = PathBuf::from("/tmp/other");
    app.store.clients.push(ProjectClient::disconnected(other.clone(), "other"));
    let mut second = ProjectClient::disconnected(other, "other");
    let mut second_wire = Wire::on(&mut second);
    app.integrate_connected_client(second);
    let asked = second_wire.calls().into_iter().filter(|(_, c)| matches!(c, Call::Setup { .. }));
    assert_eq!(asked.count(), 0, "known already: not asked again");
}

/// An app's plugin is the machine's, whatever projects are open: Set up is
/// asked once, through the link whose view is shown, never once per project.
#[test]
fn set_up_is_asked_of_the_machine_once_however_many_projects_are_open() {
    let tmp = home_with(WeftState { open_projects: vec![weft()], ..Default::default() });
    let mut app = WeftDesktopApp::new(tmp.path().to_path_buf(), "studio");
    let mut wires = Vec::new();
    for (i, root) in
        [weft(), PathBuf::from("/tmp/other"), PathBuf::from("/tmp/third")].into_iter().enumerate()
    {
        let mut client = ProjectClient::disconnected(root, format!("p{i}"));
        wires.push(Wire::on(&mut client));
        app.store.clients.push(client);
    }
    let shown = app.store.clients.iter_mut().find(|c| c.name == "p1").unwrap();
    shown.setup = Some(weft_core::onboarding::View::default());
    app.dispatch(SheetAct::SetupRun { target: "antigravity".into(), account: String::new() });
    let asked: Vec<usize> = wires
        .iter_mut()
        .map(|w| w.calls().into_iter().filter(|(_, c)| matches!(c, Call::Setup { .. })).count())
        .collect();
    assert_eq!(asked, [0, 1, 0], "once, through the link shown");
}

/// A new machine, no project open: Settings reads and writes through Weft's
/// own link. Agent apps lists the machine's harness files, General its
/// settings, Rules asks RingFrame, and a switch is written.
#[test]
fn settings_work_with_no_project_open_through_weft_s_own_link() {
    let tmp = home_with(WeftState::default());
    let mut app = WeftDesktopApp::new(tmp.path().to_path_buf(), "studio");
    let mut own = ProjectClient::disconnected(PathBuf::new(), String::new());
    own.harnesses = weft_core::harness::fixture::harnesses();
    own.config = Some(json!({"machine": {"sessions": {"keep_days": 7}}, "project": null,
        "effective": {"name": "studio", "turbo": false, "keep_days": 7}}));
    let mut wire = Wire::on(&mut own);
    app.integrate_own_link(own);
    assert!(matches!(wire.call().1, Call::Setup { .. }), "what is installed, asked at once");
    assert!(app.store.clients.is_empty());

    app.dispatch(WindowAct::OpenSettings);
    app.dispatch(SheetAct::SettingsTab(SettingsTab::Apps));
    let apps = app.render().find_layer("sheet Settings").unwrap().all_text();
    for h in weft_core::harness::fixture::harnesses().iter() {
        assert!(apps.contains(&h.title), "{} listed: {apps}", h.title);
    }

    app.dispatch(WindowAct::ToggleTurbo);
    let set = std::iter::from_fn(|| Some(wire.call().1))
        .take(4)
        .find(|c| matches!(c, Call::ConfigSet { .. }))
        .expect("the switch written");
    assert!(
        matches!(&set, Call::ConfigSet { scope, key, value }
            if scope == "machine" && key == &["turbo"] && value == &Some(json!(true))),
        "{set:?}"
    );
}

#[test]
fn updates_says_each_state_with_cores_own_mark_and_words() {
    let (_tmp, mut app) = sample_app(false);
    app.store.clients[0].setup = None;
    app.dispatch(WindowAct::OpenUpdates);
    let asking = app.render().find_layer("sheet Updates").unwrap().all_text();
    assert!(asking.contains(words::word("desktop.updates.asking")), "no view yet: {asking}");
    assert!(!asking.contains("Ready"), "{asking}");

    let row = |name: &str, state| SetupRow {
        name: name.into(),
        title: name.into(),
        program: name.into(),
        state,
        version: None,
        accounts: None,
        limits: Vec::new(),
    };
    app.store.clients[0].setup = Some(SetupView {
        weft: "0.4.3 → 0.4.4".into(),
        weft_latest: Some("0.4.4".into()),
        weft_behind: true,
        configuration: "local → 0.4.4".into(),
        configuration_behind: true,
        latest: Some("0.4.4".into()),
        rows: vec![
            row("claude", SetupState::Behind { have: "0.4.1".into(), latest: "0.4.4".into() }),
            row("codex", SetupState::NotFound),
            row("grok", SetupState::CannotInstall),
            row("agy", SetupState::Unknown),
        ],
        ..Default::default()
    });
    let dom = app.render();
    let upd = dom.find_layer("sheet Updates").unwrap();
    // The daemon's line once, never the latest added again.
    let weft_row = upd.find_layer("update row Weft").unwrap().all_text();
    assert!(weft_row.contains("0.4.3 → 0.4.4 · update available"), "{weft_row}");
    assert!(!weft_row.contains("0.4.4 → 0.4.4"), "{weft_row}");
    // RingFrame's row says where it stands, as Weft's does.
    let rf_row = upd.find_layer("update row RingFrame").unwrap().all_text();
    assert!(rf_row.contains("local → 0.4.4 · update available"), "{rf_row}");
    assert!(upd.find_layer("btn Update all").is_some());
    // Weft is updated the way it was installed: its row says so, with no act.
    assert!(upd.find_layer("btn Update Weft").is_none());
    assert!(upd.find_layer("btn Update RingFrame").is_some());
    // Only Weft's own versions: no harness is listed here.
    for name in ["claude", "codex", "grok", "agy"] {
        assert!(upd.find_layer(&format!("update row {name}")).is_none(), "{name}");
    }
    assert!(upd.find_layer("btn Find app… codex").is_none());
    // The header counts Weft's rows behind: Weft and RingFrame, not a plugin.
    assert_eq!(app.updates_available_count(), 2);
    for forbidden in ["sha256:", "/Users/"] {
        assert!(!upd.all_text().contains(forbidden), "{forbidden}");
    }

    // Each harness, and what it needs, is in Settings › Agent apps.
    app.places.open(ActiveSheet::Settings { tab: SettingsTab::Apps });
    let dom = app.render();
    let apps = dom.find_layer("harnesses").unwrap();
    let claude = apps.find_layer("harness Claude Code").unwrap();
    assert!(claude.find_layer("btn Update claude").is_some(), "its plugin behind");
    let codex = apps.find_layer("harness Codex").unwrap();
    assert!(codex.find_layer("btn Find app… codex").is_some(), "not found");
    let grok = apps.find_layer("harness Grok Build").unwrap();
    assert!(grok.find_layer("btn Set up grok").is_none(), "set up by hand: no act");
}

#[test]
fn the_allow_bar_names_the_login_weft_remote_gave_and_no_other() {
    let (_tmp, mut app) = sample_app(false);
    app.dialogs.bar = BottomBarState::AllowDevice {
        device_id: "d_1".into(),
        device_name: "iPad".into(),
        login: Some("octo".into()),
    };
    let bar = app.render().find_layer("Allow a device bar").unwrap().all_text();
    assert!(bar.contains("Allow \"iPad\" to connect to studio?"));
    assert!(bar.contains("Signed in as octo"));
    assert!(!bar.contains("0xnairb"));
    app.dialogs.bar = BottomBarState::AllowDevice {
        device_id: "d_1".into(),
        device_name: "iPad".into(),
        login: None,
    };
    let bar = app.render().find_layer("Allow a device bar").unwrap().all_text();
    assert!(!bar.contains("Signed in as"), "{bar}");
}

#[test]
fn remote_lists_only_what_weft_remote_said_and_changes_nothing_itself() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.store.clients[0].remote = Some(json!({
        "state": "on",
        "devices": [{"id": "d_1"}, {"id": "d_2", "name": "Mac · Chrome", "login": "octo"}]
    }));
    app.dispatch(WindowAct::OpenRemote);
    let dom = app.render();
    let rem = dom.find_layer("sheet Remote").unwrap();
    // A device that gave no name is shown by its id; nothing says it is online.
    assert!(rem.find_layer("device row d_1").is_some());
    let text = rem.all_text();
    for invented in ["iPhone", "dev-1", "Connected now", "Last seen recently"] {
        assert!(!text.contains(invented), "{invented}");
    }
    app.dispatch(SheetAct::AskRemoveDevice { device: "d_2".into(), name: "Mac · Chrome".into() });
    let asked = app.render().find_layer("Sure dialog").expect("asked first").all_text();
    assert!(asked.contains("Mac · Chrome"), "{asked}");
    app.dispatch(BarAct::Proceed);
    let (_, call) = wire.call();
    assert_eq!(call, Call::Remote { act: json!({"act": "remove", "device": "d_2"}) });
    assert_eq!(
        app.store.clients[0].remote.as_ref().unwrap()["devices"].as_array().unwrap().len(),
        2,
        "the list changes when weft remote says it did"
    );
    app.dispatch(SheetAct::RemoteOff);
    let (_, call) = wire.call();
    assert_eq!(call, Call::Remote { act: json!({"act": "off"}) });
    assert_eq!(app.store.clients[0].remote.as_ref().unwrap()["state"], "on");
    app.dispatch(BarAct::AllowDevice { device: "d_3".into(), yes: true });
    let (_, call) = wire.call();
    assert_eq!(call, Call::Remote { act: json!({"act": "allow", "device": "d_3", "yes": true}) });
}

/// Every popover is drawn over the backdrop that closes them, so a click on
/// one is its own: a layout menu in a pane as much as ☰.
#[test]
fn a_popover_is_drawn_over_the_backdrop_that_closes_it() {
    let (_tmp, mut app) = sample_app(false);
    app.store.clients[0].panes.push(PaneView::new(0, "claude".into()));
    app.ensure_tab_in_active_pane(SavedPaneTab { project: weft(), pane: 0 });
    fn order(e: &crate::gpui::Element, out: &mut Vec<String>) {
        if let Some(l) = &e.layer_name {
            out.push(l.clone());
        }
        for c in &e.children {
            order(c, out);
        }
    }
    for (open, popover) in [
        (Action::from(PaneAct::ToggleLayoutMenu(0)), "layout menu"),
        (WindowAct::ToggleMenu.into(), "menu popover"),
        (WindowAct::ToggleNotices.into(), "notifications"),
    ] {
        app.dispatch(open);
        let mut drawn = Vec::new();
        order(&app.render(), &mut drawn);
        let at = |l: &str| drawn.iter().position(|d| d == l);
        let (backdrop, menu) = (at("popover backdrop"), at(popover));
        assert!(backdrop.is_some() && menu.is_some(), "{popover}: {drawn:?}");
        assert!(backdrop < menu, "{popover} is under the backdrop");
        app.dispatch(WindowAct::ClosePopovers);
    }
}

#[test]
fn the_menu_and_quit() {
    let (_tmp, mut app) = sample_app(true);
    app.store.clients[0].panes.push(PaneView::new(0, "claude".into()));
    app.dispatch(WindowAct::ToggleMenu);
    let dom = app.render();
    assert!(dom.find_layer("popover backdrop").is_some());
    let menu = dom.find_layer("menu popover").expect("menu popover");
    for layer in [
        "menu Open project",
        "menu Turbo",
        "menu Start at login",
        "menu Remote",
        "menu Updates",
        "menu Quit Weft",
    ] {
        assert!(menu.find_layer(layer).is_some(), "{layer}");
    }
    assert!(
        menu.find_layer("menu Remote")
            .unwrap()
            .all_text()
            .contains(words::word("web.link.connecting")),
        "no daemon has said anything yet"
    );
    app.dispatch(WindowAct::ClosePopovers);
    assert!(app.dialogs.menu.is_none());
    app.dispatch(WindowAct::RequestQuit);
    assert_eq!(app.dialogs.bar, BottomBarState::QuitConfirm);
    let quit = app.render();
    let bar = quit.find_layer("Quit Weft bar").expect("Quit Weft bar");
    assert!(bar.find_layer("btn Stop agents and quit").is_some());
    app.dispatch(BarAct::LeaveRunningAndQuit);
    assert!(app.quit_requested);
}

/// What each button of the quit question asks of the daemon: Close and Leave
/// running nothing, Stop that all in the project ends.
#[test]
fn quitting_stops_everything_or_nothing_as_picked() {
    for (act, quits, stops) in [
        (BarAct::Cancel, false, false),
        (BarAct::LeaveRunningAndQuit, true, false),
        (BarAct::StopAgentsAndQuit, true, true),
    ] {
        let (_tmp, mut app, mut wire) = wired_app();
        start(&mut app, &mut wire, "claude");
        wire.calls();
        app.dispatch(WindowAct::RequestQuit);
        assert!(!app.quit_requested && wire.calls().is_empty(), "asked first");
        app.dispatch(act.clone());
        assert_eq!((app.quit_requested, &app.dialogs.bar), (quits, &BottomBarState::None));
        // The window goes at once: what was asked is written before.
        for c in &mut app.store.clients {
            c.detach();
        }
        let asked: Vec<Call> = wire.calls().into_iter().map(|(_, c)| c).collect();
        assert_eq!(asked.contains(&Call::StopProject), stops, "{act:?}: {asked:?}");
        assert_eq!(asked.last(), Some(&Call::Detach), "{act:?}: {asked:?}");
        assert_eq!(asked.len(), if stops { 3 } else { 1 }, "{act:?}: {asked:?}");
    }
}

#[test]
fn opening_a_project_lists_it_at_once_for_the_window_to_connect() {
    let (_tmp, mut app) = sample_app(false);
    app.open_project_path(PathBuf::from("/work/new-repo"));
    assert!(app.state.open_projects.contains(&PathBuf::from("/work/new-repo")));
    assert!(app.disconnected().contains(&(PathBuf::from("/work/new-repo"), false)));
    assert!(saved(&mut app).open_projects.contains(&PathBuf::from("/work/new-repo")));
}

/// Only the person's pick of a folder makes it ready: a project opened
/// otherwise asks nothing, and a picked one already connected asks at once.
#[test]
fn a_picked_folder_is_asked_to_be_made_ready_and_one_opened_otherwise_is_not() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.open_project_path(weft());
    assert!(!wire.calls().iter().any(|(_, c)| matches!(c, Call::Prepare)), "not picked");
    app.pick_project_path(weft());
    assert!(wire.calls().iter().any(|(_, c)| matches!(c, Call::Prepare)), "picked");
}

#[test]
fn nothing_is_asked_of_a_daemon_not_connected_and_the_bar_says_so() {
    let (_tmp, mut app) = sample_app(false);
    app.dispatch(TreeAct::StartAgent { project: weft(), harness: "claude".into(), account: None });
    assert_eq!(app.acts.failed.as_deref(), Some(words::word("desktop.not_connected")));
    assert!(app.store.clients[0].panes.is_empty(), "no pane made up");
}

#[test]
fn a_lost_daemon_is_noticed_and_the_project_is_connected_again() {
    let (_tmp, mut app, wire) = wired_app();
    assert!(app.disconnected().is_empty());
    wire.hang_up();
    pumped(&mut app, |a| !a.store.clients[0].is_connected());
    assert_eq!(app.disconnected(), vec![(weft(), true)], "the window's thread connects it again");
}

#[test]
fn answers_are_taken_once_and_none_is_kept() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.dispatch(TreeAct::StartAgent { project: weft(), harness: "claude".into(), account: None });
    let (id, _) = wire.call();
    // An answer nothing waits for is dropped.
    wire.answer(id + 1000, json!({"pane": 3}));
    wire.answer(id, json!({"pane": 3}));
    pumped(&mut app, |a| a.active_tab().is_some_and(|t| t.pane == 3));
    assert!(!app.store.clients[0].owes_any(|_| true), "nothing is owed once answered");
}

#[test]
fn two_projects_of_the_same_folder_name_stay_two() {
    let tmp = home_with(WeftState {
        open_projects: vec![PathBuf::from("/a/app"), PathBuf::from("/b/app:x")],
        ..Default::default()
    });
    let mut app = WeftDesktopApp::new(tmp.path().to_path_buf(), "studio");
    let mut wire = Wire::on(&mut app.store.clients[1]);
    for c in &mut app.store.clients {
        c.harnesses = sample_harnesses();
        c.setup = Some(all_ready(&c.harnesses));
    }
    app.store.clients[1].name = "app".into();
    let listed = app.tree_projects();
    assert_eq!(listed.len(), 2);
    assert_ne!(listed[0].root, listed[1].root);
    // A path with a colon in it reaches its own project.
    app.dispatch(TreeAct::StartAgent {
        project: PathBuf::from("/b/app:x"),
        harness: "codex".into(),
        account: None,
    });
    let (_, call) = wire.call();
    assert!(matches!(call, Call::StartSession { ref harness, .. } if harness == "codex"));
    app.dispatch(TreeAct::ToggleProject(PathBuf::from("/a/app")));
    let listed = app.tree_projects();
    assert!(listed[0].project.folded && !listed[1].project.folded);
}

#[test]
fn harness_files_are_the_daemons_and_never_read_from_disk_to_draw() {
    let (tmp, mut app) = sample_app(false);
    let dir = tmp.path().join(".fab7/weft/harnesses");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("x.toml"), "name = \"x\"\ntitle = \"X\"\nprogram = \"x\"\n").unwrap();
    app.store.clients[0].harnesses = Harnesses::default();
    assert!(app.harnesses().0.is_empty());
}

#[test]
fn every_word_the_views_use_is_in_the_table() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![src];
    let mut missing = Vec::new();
    while let Some(p) = files.pop() {
        if p.is_dir() {
            files.extend(std::fs::read_dir(&p).unwrap().flatten().map(|e| e.path()));
            continue;
        }
        let text = std::fs::read_to_string(&p).unwrap();
        for call in ["word(\"", "fill(\"", "say(\""] {
            for (at, _) in text.match_indices(call) {
                let rest = &text[at + call.len()..];
                let key = &rest[..rest.find('"').unwrap()];
                if !words::WORDS.iter().any(|(k, _)| *k == key) {
                    missing.push(format!("{}: {key}", p.display()));
                }
            }
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}

#[test]
fn every_sheet_closes_with_the_same_button() {
    let (_tmp, mut app) = sample_app(false);
    let mut closes = Vec::new();
    for a in [
        Action::from(TreeAct::SelectAsk { project: weft(), unit: "ask_1".into() }),
        TreeAct::SelectSeal { project: weft(), seal: "sel_4".into() }.into(),
        WindowAct::OpenUpdates.into(),
        WindowAct::OpenRemote.into(),
    ] {
        app.dispatch(a);
        let dom = app.render();
        closes.push(dom.find_layer("btn Close").expect("a Close").clone());
    }
    assert!(closes.windows(2).all(|w| w[0] == w[1]), "{closes:#?}");
}

/// Each agent row is two lines (card 11.12): its status shape and name, then
/// its harness, state and time. An agent nothing has named shows its harness,
/// and its second line leaves the harness out.
#[test]
fn the_agent_rows_are_the_name_then_harness_state_and_time() {
    let (_tmp, app) = sample_app(true);
    let dom = app.render();
    let tree = dom.find_layer("tree").expect("tree");
    assert_eq!(style(tree, "width"), Some("340px"));
    for (layer, shape, name, about) in [
        ("row agent antigravity fix login", "■", "fix login", "antigravity · asks you · "),
        ("row agent codex", "●", "codex", "running · "),
        ("row agent claude health endpoint", "●", "health endpoint", "claude · running · "),
        ("row agent claude readme fix", "□", "readme fix", "claude · ended · "),
    ] {
        let row = tree.find_layer(layer).unwrap_or_else(|| panic!("{layer}"));
        assert_eq!(style(row, "height"), Some("52px"), "{layer}");
        assert_eq!(row.children[0].all_text(), shape, "{layer}");
        assert_eq!(row.find_layer("agent name").unwrap().all_text(), name, "{layer}");
        let said = row.find_layer("agent about").unwrap().all_text();
        assert!(said.starts_with(about), "{layer}: {said}");
        assert!(said.ends_with(|c: char| c.is_ascii_digit()), "{layer} ends with its time: {said}");
    }
    assert!(tree.find_layer("row agent codex").unwrap().all_text().contains('⚡'));
    assert!(!tree.find_layer("row agent claude readme fix").unwrap().all_text().contains('⚡'));
    assert_eq!(tree.find_layer("section AGENTS").unwrap().all_text(), "AGENTS");
}

fn tab_panes(app: &WeftDesktopApp) -> Vec<u32> {
    app.state.panes.groups.iter().flat_map(|g| &g.tabs).map(|t| t.pane).collect()
}

#[test]
fn every_tab_has_a_close_and_it_hides_the_tab_while_its_agent_runs_on() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.state.panes.groups.clear();
    let claude = start(&mut app, &mut wire, "claude");
    let codex = start(&mut app, &mut wire, "codex");
    let strip = app.render().find_layer("tab strip").expect("tab strip").clone();
    let closes = every(&strip)
        .into_iter()
        .filter(|e| e.layer_name.as_deref().is_some_and(|n| n.starts_with("close ")))
        .count();
    assert_eq!(closes, 2, "a ✕ on every tab, not only the one in front");

    wire.calls();
    app.dispatch(PaneAct::CloseTab { group: 0, tab: 1 });
    assert_eq!(tab_panes(&app), [claude]);
    let calls = wire.calls();
    assert!(
        !calls.iter().any(|(_, c)| matches!(c, Call::CloseAgent { .. })),
        "the ✕ stops no agent: {calls:?}"
    );
    assert!(app.store.clients[0].panes.iter().any(|p| p.id == codex && p.running), "it runs on");

    let root = app.store.clients[0].root.clone();
    app.dispatch(TreeAct::SelectAgent { project: root, session: String::new(), pane: Some(codex) });
    assert_eq!(tab_panes(&app), [claude, codex], "selected in the tree, its tab shows again");
    assert!(app.state.panes.hidden.is_empty());
}

#[test]
fn a_hidden_tab_stays_hidden_when_its_project_connects_again() {
    let tab = |pane| SavedPaneTab { project: weft(), pane };
    let mut initial = WeftState { open_projects: vec![weft()], ..Default::default() };
    initial.panes.groups = vec![SavedTabGroup { tabs: vec![tab(0)], ..Default::default() }];
    initial.panes.hidden = vec![tab(1), tab(7)];
    let tmp = home_with(initial);
    let mut app = WeftDesktopApp::new(tmp.path().to_path_buf(), "studio");
    let mut client = ProjectClient::disconnected(weft(), "weft");
    client.panes = vec![
        PaneView::new(0, "sh".into()),
        PaneView::new(1, "sh".into()),
        PaneView::new(2, "sh".into()),
    ];
    app.integrate_connected_client(client);
    assert_eq!(tab_panes(&app), [0, 2], "the hidden one stays hidden, a new one shows");
    assert_eq!(app.state.panes.hidden, [tab(1)], "an agent no longer running is forgotten");
}

#[test]
fn a_tab_whose_agent_is_gone_leads_with_the_ended_shape() {
    let (_tmp, mut app) = sample_app(false);
    app.state.panes.groups.clear();
    app.ensure_tab_in_active_pane(SavedPaneTab { project: weft(), pane: 99 });
    let strip = app.render().find_layer("tab strip").expect("tab strip").clone();
    assert!(strip.all_text().starts_with('□'), "{}", strip.all_text());
    assert!(!strip.all_text().contains("agent"), "no harness made up");
}

#[test]
fn each_agent_keeps_its_own_draft_and_switching_never_carries_one_across() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.state.panes.groups.clear();
    let first = start(&mut app, &mut wire, "claude");
    start(&mut app, &mut wire, "codex");
    app.message_field().type_text("fix the lint");
    app.dispatch(PaneAct::SelectTab { group: 0, tab: 0 });
    assert_eq!(app.message_field().text(), "", "claude's own field");
    app.message_field().type_text("run the tests");
    app.dispatch(PaneAct::SelectTab { group: 0, tab: 1 });
    assert_eq!(app.message_field().text(), "fix the lint");
    app.dispatch(PaneAct::SendMessage);
    assert_eq!(app.message_field().text(), "", "sent");
    let sent: Vec<_> =
        wire.calls().into_iter().filter(|(_, c)| matches!(c, Call::Session { .. })).collect();
    assert_eq!(sent.len(), 1);
    app.dispatch(PaneAct::SelectTab { group: 0, tab: 0 });
    assert_eq!(app.message_field().text(), "run the tests");
    assert_eq!(app.active_tab().unwrap().pane, first);
}

#[test]
fn an_at_word_in_the_message_lists_the_projects_files_and_a_pick_takes_its_place() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.state.panes.groups.clear();
    start(&mut app, &mut wire, "claude");
    app.typing.focus = crate::action::Focus::Message;
    app.message_field().type_text("read @");
    app.message_changed();
    let project = app.active_tab().unwrap().project;
    let asked = wire
        .calls()
        .into_iter()
        .any(|(_, c)| matches!(c, Call::Read { what, .. } if what == "files"));
    assert!(asked, "the daemon lists the project's files");
    // What the daemon said the project held when the word started.
    let files = json!({"files": ["README.md", "src/main.rs", "src/domain.rs"]});
    app.client_mut(&project).unwrap().read.insert(crate::daemon::Then::Files, files);
    app.message_field().type_text("ma");
    app.message_changed();
    assert_eq!(app.file_matches(), Some((vec!["src/main.rs", "src/domain.rs"], 0)));
    app.dispatch(PaneAct::MoveFilePick(1));
    assert_eq!(app.file_matches().map(|(_, c)| c), Some(1));
    app.dispatch(PaneAct::MoveFilePick(1));
    assert_eq!(app.file_matches().map(|(_, c)| c), Some(0), "round to the first");
    let list = app.render().find_layer("file list").expect("over the message row").clone();
    assert!(list.find_layer("file src/main.rs").is_some_and(|r| r.all_text() == "main.rs src"));

    app.dispatch(PaneAct::PickFile("src/main.rs".into()));
    assert_eq!(app.message_field().text(), "read @src/main.rs ");
    assert_eq!(app.file_matches(), None);
    assert!(app.render().find_layer("file list").is_none());

    app.message_field().type_text("@");
    app.message_changed();
    let project = app.active_tab().unwrap().project;
    let files = json!({"files": ["README.md"]});
    app.client_mut(&project).unwrap().read.insert(crate::daemon::Then::Files, files);
    assert!(app.file_matches().is_some(), "a new word, listed again");
    app.dispatch(PaneAct::CloseFilePick);
    assert_eq!(app.file_matches(), None, "Escape closed it");
    app.typing.focus = crate::action::Focus::Terminal;
    app.message_field().type_text(" @");
    app.message_changed();
    assert_eq!(app.file_matches(), None, "not while the field is left");
}

#[test]
fn with_no_project_open_the_window_offers_to_open_one() {
    let tmp = tempfile::tempdir().unwrap();
    let window = WeftDesktopApp::new(tmp.path().to_path_buf(), "studio").render();
    let grid = window.find_layer("empty panes").expect("the empty workspace");
    assert_eq!(grid.find_layer("woven said").unwrap().all_text(), words::word("workspace.empty"));
    assert!(grid.find_action(&Action::Window(WindowAct::OpenProject)).is_some());
    assert!(window.find_layer("tree").is_none(), "no list of nothing");
}

/// The last tab closed, or the last project: the window is as it was first.
#[test]
fn with_the_last_tab_or_project_gone_the_workspace_is_empty_again() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.state.panes.groups.clear();
    start(&mut app, &mut wire, "claude");
    app.dispatch(PaneAct::CloseTab { group: 0, tab: 0 });
    assert!(app.render().find_layer("woven mark").is_some());
    start(&mut app, &mut wire, "codex");
    for root in app.state.open_projects.clone() {
        app.forget_project(&root);
    }
    let window = app.render();
    assert!(window.find_layer("layout button").is_none(), "no panes to lay out");
    assert_eq!(window.find_layer("woven said").unwrap().all_text(), words::word("workspace.empty"));
    // Kept by an earlier Weft with one pane and no tab in it.
    let panes = weft_core::state::SavedPanesLayout {
        groups: vec![Default::default()],
        ..Default::default()
    };
    let tmp = home_with(WeftState { panes, ..Default::default() });
    let app = WeftDesktopApp::new(tmp.path().to_path_buf(), "studio");
    assert!(app.render().find_layer("woven said").is_some());
}

#[test]
fn the_workspace_is_edge_to_edge_panes_or_the_blueprint_grid() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.state.panes.groups.clear();
    let empty = app.render();
    let grid = empty.find_layer("empty panes").expect("the empty workspace");
    assert_eq!(style(grid, "background"), Some(palette::TERMINAL_BG));
    assert!(grid.find_layer("hairline grid").is_some());
    assert!(grid.find_layer("woven mark").is_some());
    assert!(grid.find_layer("woven said").is_none(), "its project is open");

    start(&mut app, &mut wire, "claude");
    start(&mut app, &mut wire, "codex");
    let one = app.render();
    let strip = one.find_layer("tab strip").expect("tab strip");
    assert_eq!(style(strip, "height"), Some("38px"));
    assert!(strip.find_layer("layout button").is_some());
    assert!(one.find_layer("split toolbar").is_none());
    let pane = one.find_layer("pane conversation").expect("the pane");
    assert_eq!(style(pane, "border"), None);
    assert!(one.find_layer("focused pane").is_none(), "alone, no frame");

    app.dispatch(PaneAct::SplitRight(0));
    let two = app.render();
    let bar = two.find_layer("split toolbar").expect("one bar for the split");
    assert!(bar.all_text().starts_with("2 PANES · ACTIVE: codex"), "{}", bar.all_text());
    let buttons = every(&two).into_iter();
    let buttons = buttons.filter(|e| e.layer_name.as_deref() == Some("layout button")).count();
    assert_eq!(buttons, 1, "the layout button once, not per pane");
    let frames = every(&two).into_iter();
    let frames: Vec<_> =
        frames.filter(|e| e.layer_name.as_deref() == Some("focused pane")).collect();
    assert_eq!(frames.len(), 1, "only the focused pane is framed");
    assert_eq!(style(frames[0], "border"), Some("2px solid #58a6ff"));
}

/// Every screen the sample app shows, one after another.
fn screens(app: &mut WeftDesktopApp) -> Vec<Element> {
    let mut out = vec![app.render()];
    app.store.clients[0].panes.push(PaneView::new(0, "claude".into()));
    app.ensure_tab_in_active_pane(SavedPaneTab { project: weft(), pane: 0 });
    for a in [
        Action::from(WindowAct::ToggleMenu),
        WindowAct::ClosePopovers.into(),
        WindowAct::ToggleNotices.into(),
        WindowAct::ClosePopovers.into(),
        TreeAct::NewAgent(weft()).into(),
        WindowAct::ClosePopovers.into(),
        TreeAct::SelectAsk { project: weft(), unit: "ask_1".into() }.into(),
        TreeAct::SelectEval { project: weft(), eval: "evl_3".into() }.into(),
        SheetAct::EvalView { project: weft(), eval: "evl_3".into() }.into(),
        TreeAct::SelectSeal { project: weft(), seal: "sel_4".into() }.into(),
        WindowAct::OpenUpdates.into(),
        WindowAct::OpenRemote.into(),
        SheetAct::Back.into(),
        SheetAct::Seal { project: weft(), eval: "evl_3".into() }.into(),
        WindowAct::RequestQuit.into(),
    ] {
        app.dispatch(a);
        out.push(app.render());
    }
    out
}

#[test]
fn corners_are_the_guidelines_two_radii_and_every_button_is_flat() {
    let (_tmp, mut app) = sample_app(false);
    let radii = [format!("{}px", palette::RADIUS_CONTROL), format!("{}px", palette::RADIUS_PANEL)];
    for screen in screens(&mut app) {
        for el in every(&screen) {
            if el.styles.iter().any(|(k, v)| k == "border" && v.starts_with("1px")) {
                assert!(
                    style(el, "border-radius").is_some(),
                    "{:?} is boxed but square",
                    el.layer_name
                );
            }
            for (k, v) in &el.styles {
                assert!(
                    k != "border-radius" || radii.contains(v),
                    "{:?} rounds by {v}",
                    el.layer_name
                );
                assert!(k != "box-shadow", "{:?} casts a shadow ({v})", el.layer_name);
            }
        }
    }
}

#[test]
fn every_style_the_views_use_is_one_the_window_draws() {
    let (_tmp, mut app) = sample_app(false);
    for screen in screens(&mut app) {
        for el in every(&screen) {
            for (k, v) in &el.styles {
                assert!(
                    crate::window::STYLES.contains(&k.as_str()),
                    "{:?} uses {k}: {v}",
                    el.layer_name
                );
            }
        }
    }
}

#[test]
fn a_conversation_is_read_again_when_the_agent_moves_not_when_its_read_is_answered() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.state.panes.groups.clear();
    let pane = start(&mut app, &mut wire, "claude");
    let (id, _) = wire.call();
    wire.answer(id, json!({"conversation": {"items": []}}));
    pumped(&mut app, |a| a.store.conversations.contains_key(&(weft(), pane)));
    for _ in 0..5 {
        app.pump();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(wire.calls().is_empty(), "its own answer asks nothing again");
    wire.event(Event::Agents { changed: Vec::new(), gone: Vec::new(), earlier: 0, zone: 0 });
    pumped(&mut app, |a| a.store.clients[0].owes(&Then::Conversation { pane }));
    let (_, call) = wire.call();
    assert!(matches!(call, Call::Read { ref what, .. } if what == "conversation"));
}

#[test]
fn the_conversation_of_an_agent_brought_to_the_front_is_read() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.state.panes.groups.clear();
    let first = start(&mut app, &mut wire, "claude");
    let read_of = |app: &mut WeftDesktopApp, wire: &mut Wire, pane| {
        let (id, call) = wire.call();
        assert!(matches!(call, Call::Read { .. }), "{call:?}");
        wire.answer(id, json!({"conversation": {"items": []}}));
        pumped(app, |a| a.store.conversations.contains_key(&(weft(), pane)));
    };
    read_of(&mut app, &mut wire, first);
    let second = start(&mut app, &mut wire, "codex");
    read_of(&mut app, &mut wire, second);
    // As after a restart: the first was not read here, and does not move.
    app.store.conversations.remove(&(weft(), first));
    app.store.conversation_cursors.remove(&(weft(), first));

    let tab = SavedPaneTab { project: weft(), pane: first };
    let at = app.state.panes.groups[0].tabs.iter().position(|t| *t == tab).unwrap();
    app.dispatch(PaneAct::SelectTab { group: 0, tab: at });
    let mut now = std::time::Instant::now() + Duration::from_secs(5);
    app.follow_conversations(now);
    let read = |wire: &mut Wire| {
        let of =
            |(id, c)| matches!(c, Call::Read { pane: Some(p), .. } if p == first).then_some(id);
        wire.calls().into_iter().find_map(of)
    };
    let id = read(&mut wire).expect("its conversation is read as it is shown");
    wire.refuse(id, "not on disk");
    pumped(&mut app, |a| !a.store.clients[0].owes(&Then::Conversation { pane: first }));
    now += Duration::from_secs(5);
    app.follow_conversations(now);
    assert!(read(&mut wire).is_none(), "one that could not be read is read again by the person");
}

#[test]
fn a_conversation_reads_its_older_pages_and_what_comes_after_the_newest() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.state.panes.groups.clear();
    let pane = start(&mut app, &mut wire, "claude");
    let key = (weft(), pane);
    let ids = |a: &WeftDesktopApp| {
        a.store.conversations[&key].iter().map(|i| i.id.clone()).collect::<Vec<_>>()
    };
    let read = |wire: &mut Wire| match wire.call() {
        (id, Call::Read { before, after, .. }) => (id, before, after),
        (_, call) => panic!("{call:?}"),
    };

    let (id, before, after) = read(&mut wire);
    assert_eq!((before, after), (None, None), "the newest page first");
    let newest = vec![item("50.0", Kind::Person, None, Some("two"))];
    wire.answer(id, json!({"conversation": {"items": newest, "before": "1:50", "after": "1:90"}}));
    pumped(&mut app, |a| a.store.conversations.contains_key(&key));

    app.dispatch(PaneAct::Older { project: weft(), pane });
    let (id, before, after) = read(&mut wire);
    assert_eq!((before.as_deref(), after), (Some("1:50"), None));
    let older = vec![item("0.0", Kind::Person, None, Some("one"))];
    wire.answer(id, json!({"conversation": {"items": older, "before": null, "after": "1:90"}}));
    pumped(&mut app, |a| a.store.conversations[&key].len() == 2);
    assert_eq!(ids(&app), ["0.0", "50.0"]);
    app.dispatch(PaneAct::Older { project: weft(), pane });
    assert!(wire.calls().is_empty(), "nothing is older than the file's start");

    app.refresh_active_conversations();
    let (id, before, after) = read(&mut wire);
    assert_eq!((before, after.as_deref()), (None, Some("1:90")), "only what was added");
    let added = vec![item("90.0", Kind::Agent, None, Some("three"))];
    wire.answer(id, json!({"conversation": {"items": added, "after": "1:120"}}));
    pumped(&mut app, |a| a.store.conversations[&key].len() == 3);
    assert_eq!(ids(&app), ["0.0", "50.0", "90.0"]);
}

#[test]
fn a_read_refused_leaves_the_bar_and_a_refusal_never_covers_a_question() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.dispatch(TreeAct::SelectAsk { project: weft(), unit: "ask_2".into() });
    let (id, _) = wire.call();
    wire.refuse(id, "what was asked is not on disk");
    pumped(&mut app, |a| !a.store.clients[0].owes(&Then::Source { unit: "ask_2".into() }));
    assert_eq!(app.dialogs.bar, BottomBarState::None);
    app.dispatch(SheetAct::StopEval { project: weft(), eval: "evl_3".into() });
    app.dialogs.bar = BottomBarState::QuitConfirm;
    let (id, _) = wire.calls().into_iter().find(|(_, c)| matches!(c, Call::Act { .. })).unwrap();
    wire.refuse(id, "no agent can run it");
    pumped(&mut app, |a| !a.store.clients[0].owes(&Then::Refusal));
    assert_eq!(app.dialogs.bar, BottomBarState::QuitConfirm, "the question stays");
}

#[test]
fn a_seal_opened_again_claims_nothing_until_checked_again() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.store.clients[0].work.record.seals = vec![seal("sel_4", 4, None)];
    app.dispatch(TreeAct::SelectSeal { project: weft(), seal: "sel_4".into() });
    let (id, _) = wire.call();
    wire.answer(id, json!({"seal_id": "sel_4", "codes": []}));
    pumped(&mut app, |a| !a.store.clients[0].read.is_empty());
    assert!(app.render().all_text().contains(words::word("web.seal.holds")));
    app.dispatch(SheetAct::Back);
    app.dispatch(TreeAct::SelectSeal { project: weft(), seal: "sel_4".into() });
    let text = app.render().all_text();
    assert!(!text.contains(words::word("web.seal.holds")), "the old check is not shown");
    assert!(text.contains(words::word("wait.checking_receipt")));
}

/// The machine goes by what the daemon calls it: its settings' name once
/// they are told, what it said when it answered before that, and the name
/// the window started with until it answers.
#[test]
fn the_machine_is_named_by_the_daemon_once_it_answers() {
    let (_tmp, mut app, _wire) = wired_app();
    app.store.clients[0].config = None;
    app.store.clients[0].machine_name = None;
    assert_eq!(app.machine_name(), "studio", "before the daemon answers");
    app.store.clients[0].machine_name = Some("Ada’s MacBook Pro".into());
    assert_eq!(app.machine_name(), "Ada’s MacBook Pro", "as it said when it answered");
    app.store.clients[0].config = Some(json!({"machine": {}, "effective": {"name": "Lab"}}));
    assert_eq!(app.machine_name(), "Lab", "as its settings say now");
}

/// Settings › General names the machine: the Name field says
/// what the daemon calls it; the field starts as that name, and what is
/// typed is set through the daemon, emptied as nothing set.
#[test]
fn settings_name_the_machine_and_its_name_is_set_through_the_daemon() {
    let (_tmp, mut app, mut wire) = wired_app();
    let long = "Ada’s MacBook Pro with a name far longer than any field it is shown in";
    app.store.clients[0].config = Some(json!({"machine": {}, "effective": {"name": long}}));
    app.dispatch(WindowAct::OpenSettings);
    let dom = app.render();
    let sheet = dom.find_layer("sheet Settings").expect("the Settings sheet");
    assert!(sheet.find_layer("settings sections").unwrap().all_text().starts_with("Settings"));
    let row = sheet.find_layer("setting Name").expect("the Name row");
    assert_eq!(row.find_layer("setting value").unwrap().all_text(), long);

    let typed = |app: &mut WeftDesktopApp, text: &str| {
        app.dispatch(SheetAct::EditSetting(vec!["name".into()]));
        assert_eq!(app.settings.field.text(), long, "it starts as the name now");
        app.settings.field.set_text(text);
        app.dispatch(SheetAct::CommitSetting);
    };
    typed(&mut app, "  Studio ");
    let set = |value| Call::ConfigSet { scope: "machine".into(), key: vec!["name".into()], value };
    assert_eq!(wire.call().1, set(Some(json!("Studio"))));
    typed(&mut app, "   ");
    assert_eq!(wire.call().1, set(None), "emptied: the system's own name again");
}

/// Keep finished sessions: 3 days, a week, a month, Custom or Keep forever,
/// each set through the daemon as a number of days, 0 keeping them all;
/// Custom types the days, and days no choice names show as Custom.
#[test]
fn settings_keep_finished_sessions_as_chosen_or_typed() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.store.clients[0].config = Some(json!({"machine": {}, "effective": {"keep_days": 7}}));
    app.dispatch(WindowAct::OpenSettings);
    let dom = app.render();
    let row = dom.find_layer("setting Keep finished sessions").expect("the row");
    assert_eq!(row.find_layer("setting value").unwrap().all_text(), "A week ▾");
    assert!(row.find_layer("setting days").is_none(), "no field of days");
    let key = vec!["sessions".to_string(), "keep_days".to_string()];
    let set = |value| Call::ConfigSet { scope: "machine".into(), key: key.clone(), value };
    app.dispatch(SheetAct::OpenChoice(key.clone()));
    let dom = app.render();
    let list = dom.find_layer("choices sessions.keep_days").expect("the choices");
    for option in ["3 days", "A week", "A month", "Custom", "Keep forever"] {
        assert!(list.find_layer(&format!("choice {option}")).is_some(), "{option}");
    }
    let forever = list.find_layer("choice Keep forever").unwrap().action.clone().unwrap();
    app.dispatch(forever);
    assert_eq!(wire.call().1, set(Some(json!(0))), "0 keeps them all");

    app.dispatch(SheetAct::KeepCustom(key.clone()));
    assert_eq!(app.typing.focus, Focus::Setting, "Custom's field takes the keyboard");
    assert_eq!(app.settings.field.text(), "7", "it starts as the days now");
    let dom = app.render();
    let row = dom.find_layer("setting Keep finished sessions").unwrap();
    assert_eq!(row.find_layer("setting value").unwrap().all_text(), "Custom ▾");
    app.settings.field.set_text(" 12 ");
    app.dispatch(SheetAct::CommitSetting);
    assert_eq!(wire.call().1, set(Some(json!(12))));

    app.store.clients[0].config = Some(json!({"machine": {}, "effective": {"keep_days": 12}}));
    app.dispatch(WindowAct::OpenSettings);
    let dom = app.render();
    let row = dom.find_layer("setting Keep finished sessions").unwrap();
    assert_eq!(row.find_layer("setting value").unwrap().all_text(), "Custom ▾");
    assert_eq!(row.find_layer("setting days").unwrap().all_text(), "12");
}

/// Keep files you send has the same choices, for its own days.
#[test]
fn settings_keep_the_files_that_were_sent_as_chosen_or_typed() {
    let (_tmp, mut app, mut wire) = wired_app();
    let effective = json!({"keep_days": 30, "keep_files_days": 7});
    app.store.clients[0].config = Some(json!({"machine": {}, "effective": effective}));
    app.dispatch(WindowAct::OpenSettings);
    let key = vec!["files".to_string(), "keep_days".to_string()];
    let set = |value| Call::ConfigSet { scope: "machine".into(), key: key.clone(), value };
    let said = |app: &WeftDesktopApp, row: &str| {
        let dom = app.render();
        dom.find_layer(&format!("setting {row}"))
            .unwrap()
            .find_layer("setting value")
            .unwrap()
            .all_text()
    };
    assert_eq!(said(&app, "Keep files you send"), "A week ▾");
    app.dispatch(SheetAct::OpenChoice(key.clone()));
    let dom = app.render();
    let list = dom.find_layer("choices files.keep_days").expect("the choices");
    let month = list.find_layer("choice A month").unwrap().action.clone().unwrap();
    app.dispatch(month);
    assert_eq!(wire.call().1, set(Some(json!(30))));
    app.dispatch(SheetAct::KeepCustom(key.clone()));
    assert_eq!(app.settings.field.text(), "7", "its own days, not a session's");
    assert_eq!(said(&app, "Keep files you send"), "Custom ▾");
    assert_eq!(said(&app, "Keep finished sessions"), "A month ▾", "as it was");
    app.settings.field.set_text("14");
    app.dispatch(SheetAct::CommitSetting);
    assert_eq!(wire.call().1, set(Some(json!(14))));
}

/// A switch as Settings draws it: on or off.
fn switched(row: &crate::gpui::Element) -> bool {
    let switch = row.find_layer("setting switch").expect("a switch");
    assert!(switch.find_layer("switch on").is_some() || switch.find_layer("switch off").is_some());
    switch.find_layer("switch on").is_some()
}

/// The daemon carries the newest sessions and counts the earlier ones: the tree
/// follows what moved, counts them, and the first page of them is read.
#[test]
fn the_tree_follows_what_moved_and_counts_the_earlier_sessions() {
    let (_tmp, mut app, mut wire) = wired_app();
    let kept: Vec<String> = app.store.clients[0].sessions.iter().map(Row::key).collect();
    let mut s1 = app.store.clients[0].sessions[0].clone();
    s1.turn = Some(Turn::Working);
    let today = Row::of("codex", "s-new", State::Ended, None, 1200);
    wire.event(Event::Agents {
        changed: vec![s1, today],
        gone: vec![kept[3].clone()],
        earlier: 1_204,
        zone: 0,
    });
    pumped(&mut app, |a| a.store.clients[0].earlier == 1_204);
    let ids: Vec<_> = app.store.clients[0].sessions.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["s2", "s1", "s3", "s-new"], "s4 went; s1 moved in place");
    let (id, call) = wire.call();
    assert!(matches!(&call, Call::Read { what, after: None, q: None, .. } if what == "sessions"));
    wire.answer(id, super::history_tests::earlier_page(1_204, 0, ""));
    pumped(&mut app, |a| a.store.clients[0].earlier_rows.rows.len() == 50);
}

#[test]
fn the_state_is_written_once_by_whoever_takes_it() {
    let (tmp, mut app) = sample_app(false);
    app.dispatch(WindowAct::ToggleSidebar);
    let (home, state) = app.unsaved_state().expect("changed");
    assert_eq!(home, tmp.path());
    assert!(!state.settings.sidebar_open);
    assert!(app.unsaved_state().is_none(), "taken once");
}

/// An Eval's view as the daemon reads it: the record of an Eval of "fix
/// login", with a question carried from an earlier Seal, changes and a
/// requirement to look at, one the readings could not settle, and the rest
/// settled.
pub(crate) fn an_eval_view() -> weft_core::eval_view::EvalView {
    let record: serde_json::Value =
        serde_json::from_str(include_str!("../../../weft-core/tests/fixtures/eval-v4/record.json"))
            .unwrap();
    let mut v = weft_core::eval_view::EvalView::of_record("evl_3", &record);
    v.title = "fix login".into();
    v
}

/// The colour an item's shape is drawn in, in the list.
fn mark_colour_of(sheet: &crate::gpui::Element, key: &str) -> String {
    let row = sheet
        .find_layer(&format!("eval item {key}"))
        .or_else(|| sheet.find_layer(&format!("eval item {key} picked")))
        .expect(key);
    style(row.find_layer("mark").expect("its shape"), "color").unwrap_or_default().to_string()
}

/// Open the Eval view and answer its read with `view`.
pub(crate) fn open_view(
    app: &mut WeftDesktopApp,
    wire: &mut Wire,
    view: &weft_core::eval_view::EvalView,
) {
    app.dispatch(SheetAct::EvalView { project: weft(), eval: "evl_3".into() });
    answer_view(app, wire, view);
}

/// Answer the Eval view's newest read with `view`.
pub(crate) fn answer_view(
    app: &mut WeftDesktopApp,
    wire: &mut Wire,
    view: &weft_core::eval_view::EvalView,
) {
    let (id, call) = wire
        .calls()
        .into_iter()
        .rev()
        .find(|(_, c)| matches!(c, Call::Read { what, .. } if what == "eval"))
        .expect("read");
    assert!(matches!(call, Call::Read { ref unit, .. } if unit == "evl_3"));
    wire.answer(id, serde_json::to_value(view).unwrap());
    pumped(app, |a| !a.store.clients[0].owes_any(|t| matches!(t, Then::EvalView { .. })));
}

/// Checks a change took out of a test are shown as its lines, with no dots:
/// no read said it. An Eval nothing was read in says why, and has no item.
#[test]
fn an_eval_shows_the_checks_taken_out_and_why_nothing_was_read() {
    let (_tmp, mut app, mut wire) = wired_app();
    let mut view = an_eval_view();
    let it = &mut view.items[0];
    (it.key, it.dots, it.sure) = ("gone|a.test.js".into(), vec![], String::new());
    it.gone = vec!["expect(rows).toHaveLength(3)".into(), "expect(day).toBe(1)".into()];
    open_view(&mut app, &mut wire, &view);
    let el = app.render();
    let detail = el.find_layer("eval detail").unwrap();
    assert_eq!(
        detail.find_layer("removed").unwrap().text.as_deref(),
        Some("- expect(rows).toHaveLength(3)\n- expect(day).toBe(1)")
    );
    assert!(detail.find_layer("dots").is_none() && detail.find_layer("how sure").is_none());

    let reader =
        weft_core::eval_view::Failed { refused: true, lines: Some(10_412), ..Default::default() };
    let failed = weft_core::eval_view::EvalView {
        title: "fix login".into(),
        failed: Some(reader.by("Claude Code")),
        ..Default::default()
    };
    app.dispatch(SheetAct::Back);
    open_view(&mut app, &mut wire, &failed);
    let el = app.render();
    let said = el.find_layer("eval detail").unwrap().all_text();
    assert_eq!(
        said,
        "■ Failed Nothing was read. Claude Code answered, but its answers did not match the files. \
         It had 10,412 lines to read."
    );
}

/// Sealed work is not sealed again: its Eval view offers no Seal….
#[test]
fn a_sealed_evals_view_offers_no_seal() {
    let (_tmp, mut app, mut wire) = wired_app();
    open_view(&mut app, &mut wire, &an_eval_view());
    let e = app.store.clients[0].work.record.evals.iter_mut().find(|e| e.id == "evl_3").unwrap();
    e.of = Some(serde_json::from_value(json!({"unit": "session:a", "revision": "r"})).unwrap());
    assert!(app.render().find_layer("sheet EvalView").unwrap().find_layer("btn Seal").is_some());
    app.store.clients[0].work.record.seals = vec![seal("sel_4", 4, Some("evl_3"))];
    let sheet = app.render().find_layer("sheet EvalView").unwrap().clone();
    assert!(sheet.find_layer("btn Seal").is_none(), "{}", sheet.all_text());
}

#[test]
fn the_eval_view_lists_its_items_and_shows_the_one_picked_in_plain_prose() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.dispatch(SheetAct::EvalView { project: weft(), eval: "evl_3".into() });
    let before = app.render().find_layer("sheet EvalView").unwrap().clone();
    assert!(before.find_layer("loading").is_some(), "it breathes while it is read");
    assert!(!before.all_text().contains(words::word("desktop.eval.no_record")));
    open_view(&mut app, &mut wire, &an_eval_view());

    let sheet = app.render().find_layer("sheet EvalView").unwrap().clone();
    let text = sheet.all_text();
    for said in [
        "‹ fix login",
        "To look at",
        "Settled",
        "3 other changes your messages explain",
        "the reads differ",
    ] {
        assert!(text.contains(said), "{said} in {text}");
    }
    for gone in ["By file", "By step", "verdict", "aligned", "%"] {
        assert!(!text.contains(gone), "{gone} in {text}");
    }
    assert!(sheet.find_layer("by file").is_none() && sheet.find_layer("by step").is_none());
    // Each kind has its colour, on its shape only.
    assert_eq!(mark_colour_of(&sheet, "c|sel_1/d2"), palette::TEAL, "asked before");
    assert_eq!(mark_colour_of(&sheet, "w|w_sess"), palette::AMBER_BORDER, "to look at");
    assert_eq!(mark_colour_of(&sheet, "r|ask_1/f0"), palette::BLUE_BORDER, "the reads differ");
    assert_eq!(mark_colour_of(&sheet, "r|ask_1/f1"), palette::MUTED, "settled");
    // The question from an earlier Seal is on top, and picked first.
    let list = sheet.find_layer("eval items").unwrap();
    let first = list.all_text().find("↺").unwrap();
    assert!(list.all_text()[..first].find('■').is_none(), "{}", list.all_text());
    let picked = sheet.find_layer("eval item c|sel_1/d2 picked").expect("picked first");
    assert_eq!(style(picked, "background"), Some(palette::SELECTED_BG));
    assert!(picked.find_layer("picked bar").is_some(), "a bar on its left edge");
    let detail = sheet.find_layer("eval detail").unwrap().all_text();
    assert!(detail.contains("↺ Asked before · not sure at your Seal of 10 Nov"), "{detail}");

    // Picking another shows it: against a decision, with what the agent said.
    app.dispatch(SheetAct::EvalOpen("w|w_log".into()));
    let sheet = app.render().find_layer("sheet EvalView").unwrap().clone();
    assert!(sheet.find_layer("eval item c|sel_1/d2 picked").is_none());
    let row = sheet.find_layer("eval item w|w_log picked").expect("picked");
    let words =
        row.children.iter().find(|c| c.text.as_deref().is_some_and(|t| t.starts_with("A failed")));
    assert_eq!(words.and_then(|w| style(w, "font-weight")), Some("600"), "bold");
    let detail = sheet.find_layer("eval detail").unwrap();
    let said = detail.all_text();
    assert!(said.contains("■ To look at · against your decision of 3 Nov"), "{said}");
    assert!(said.contains("read twice, both agree"), "{said}");
    assert!(said.contains("The agent said: “Failed sign-ins"), "{said}");
    let how = detail.find_layer("how sure").unwrap().find_layer("dots").unwrap();
    assert_eq!(how.children.len(), 2, "a dot per reading");

    // What each read said opens in place.
    app.dispatch(SheetAct::EvalOpen("reads".into()));
    let reads = app.render().find_layer("reads").expect("open").all_text();
    assert!(reads.contains("First read · A failed sign-in"), "{reads}");
    app.dispatch(SheetAct::Back);
    assert!(app.render().find_layer("reads").is_none());

    // Its lines, the ones a reading quoted brighter.
    app.dispatch(SheetAct::EvalOpen("lines".into()));
    let (id, call) = wire
        .calls()
        .into_iter()
        .find(|(_, c)| matches!(c, Call::Read { what, .. } if what == "window"))
        .expect("its lines");
    assert!(matches!(call, Call::Read { ref unit, .. } if unit == "evl_3/w_log"));
    // While they come, lines breathe in their place, never "not come yet".
    let coming = app.render().find_layer("eval lines").unwrap().clone();
    assert!(coming.find_layer("loading").is_some());
    assert!(!coming.all_text().contains(words::word("desktop.eval.no_lines")));
    wire.answer(id, json!({"text": "@@ -40,1 +40,2 @@\n fail() {\n+  log.warn(email)\n"}));
    pumped(&mut app, |a| !a.store.clients[0].owes_any(|t| matches!(t, Then::Window { .. })));
    let lines = app.render().find_layer("eval lines").unwrap().clone();
    assert!(lines.all_text().contains("■ To look at · the lines that show it"));
    assert!(lines.all_text().contains("src/auth/login.ts"), "{}", lines.all_text());
    let lit = lines.find_layer("line lit").expect("the quoted line is brighter");
    assert!(lit.all_text().contains("log.warn(email)"));
    // Read again and refused: why, where the lines would be, with Try again.
    app.dispatch(SheetAct::Back);
    app.dispatch(SheetAct::EvalOpen("lines".into()));
    let (id, _) = wire
        .calls()
        .into_iter()
        .find(|(_, c)| matches!(c, Call::Read { what, .. } if what == "window"))
        .expect("its lines again");
    wire.refuse(id, "the diff is gone");
    pumped(&mut app, |a| !a.store.clients[0].owes_any(|t| matches!(t, Then::Window { .. })));
    let lines = app.render().find_layer("eval lines").unwrap().clone();
    let failed = lines.find_layer("failed").expect("why").all_text();
    assert!(failed.contains("This could not be read: RingFrame said no"), "{failed}");
    assert!(failed.contains(words::word("wait.try_again")));
    // Back to the item, then to where it was opened from.
    app.dispatch(SheetAct::Back);
    assert!(app.render().find_layer("eval detail").is_some());
    app.dispatch(SheetAct::Back);
    assert_eq!(app.places.page(), None);
}

#[test]
fn a_running_eval_is_one_ring_an_arc_per_reading_and_its_steps() {
    use weft_core::eval_view::{EvalView, Sources};
    let (_tmp, mut app, mut wire) = wired_app();
    let rd1 = json!({"kind": "read", "task_id": "evl_3~rd1",
        "windows": [{"id": "w1", "answer": "unexplained", "quote": "x", "reason": "Sessions end after an hour."}],
        "requirements": []});
    let evidence = json!({"windows": [{"id": "w1", "path": "src/a.ts", "class": "code"}]});
    let brief = json!({"asks": [{"ask_id": "a", "title": "fix login"}]});
    let (planned, done) =
        (["evl_3~rd1".to_string(), "evl_3~rr1".to_string()], ["evl_3~rd1".to_string()]);
    let running = EvalView::build(Sources {
        eval_id: "evl_3",
        changes: &json!({}),
        evidence: &evidence,
        brief: &brief,
        record: None,
        failed: None,
        outputs: &[rd1],
        planned: &planned,
        done: &done,
    });
    let mut judge = PaneView::new(9, "claude".into());
    (judge.judge, judge.turn) = (Some("evl_3".into()), Some(Turn::Working));
    app.store.clients[0].panes.push(judge);
    open_view(&mut app, &mut wire, &running);

    let sheet = app.render().find_layer("sheet EvalView").unwrap().clone();
    let text = sheet.all_text();
    let ring = sheet.find_layer("progress ring").expect("one ring");
    assert!(ring.find_layer("arc 0 done").is_some(), "{ring:?}");
    let now = ring.find_layer("arc 1 now").expect("the second reading under way");
    assert_eq!(style(now, "animation"), Some("pulse"), "it breathes");
    assert!(ring.find_layer("arc 2 next").is_some());
    assert!(ring.find_layer("ring label").unwrap().all_text().contains("2nd read"));
    for said in [
        "✓ What you asked",
        "✓ Read the change",
        "Reading again where unsure",
        "Questions for your Seal, if needed",
        "claude is reading · Watch ›",
    ] {
        assert!(text.contains(said), "{said} in {text}");
    }
    let row = sheet.find_layer("eval item w|w1").expect("the list fills in");
    assert!(row.all_text().contains("reading again"), "{}", row.all_text());
    app.dispatch(SheetAct::WatchJudge { project: weft(), pane: 9 });
    assert_eq!(app.active_tab().map(|t| t.pane), Some(9), "the reader opens to be watched");

    app.dispatch(SheetAct::StopEval { project: weft(), eval: "evl_3".into() });
    let asked = wire.calls().into_iter().any(|(_, c)| {
        matches!(c, Call::Act { ref act, ref eval, .. } if act == "stop" && eval.as_deref() == Some("evl_3"))
    });
    assert!(asked, "Stop asks the daemon for its one dialog");
}

#[test]
fn the_header_says_while_weft_is_connecting_or_reconnecting() {
    let (_tmp, mut app) = sample_app(false);
    let tag = |app: &WeftDesktopApp| app.render().find_layer("link tag").map(|t| t.all_text());
    assert_eq!(tag(&app), Some(words::word("web.link.connecting").to_string()));
    app.not_opened(&weft(), "its folder is gone");
    assert_eq!(tag(&app), None, "the bell says why it did not open");
    let wire = Wire::on(&mut app.store.clients[0]);
    assert_eq!(tag(&app), None, "connected: nothing to say");
    wire.hang_up();
    pumped(&mut app, |a| !a.store.clients[0].is_connected());
    assert_eq!(tag(&app), Some(words::word("web.link.reconnecting").to_string()));
}

#[test]
fn an_agent_that_starts_waiting_off_screen_is_told_once() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.state.panes.groups.clear();
    let first = start(&mut app, &mut wire, "claude");
    let second = start(&mut app, &mut wire, "codex");
    // codex is in front: its own wait is not told; claude's is, once.
    let turns = |wire: &mut Wire, a: Option<Turn>, b: Option<Turn>| {
        wire.event(turn_of(first, "claude", a));
        wire.event(turn_of(second, "codex", b));
    };
    turns(&mut wire, Some(Turn::Working), Some(Turn::Waiting));
    pumped(&mut app, |a| {
        a.store.clients[0].view(second).is_some_and(|v| v.turn == Some(Turn::Waiting))
    });
    assert!(app.take_notices().is_empty(), "the agent in front is seen");
    turns(&mut wire, Some(Turn::Waiting), Some(Turn::Waiting));
    pumped(&mut app, |a| {
        a.store.clients[0].view(first).is_some_and(|v| v.turn == Some(Turn::Waiting))
    });
    let told = app.take_notices();
    assert_eq!(told.len(), 1);
    assert_eq!(
        told[0].title,
        words::fill("desktop.notice.waiting", &[("harness", "claude"), ("project", "weft")])
    );
    turns(&mut wire, Some(Turn::Waiting), Some(Turn::Working));
    pumped(&mut app, |a| {
        a.store.clients[0].view(second).is_some_and(|v| v.turn == Some(Turn::Working))
    });
    assert!(app.take_notices().is_empty(), "told once while it waits");
    // A notice opens its agent.
    app.open_notice(&told[0].tag);
    assert_eq!(app.active_tab().map(|t| t.pane), Some(first));
    // Notifications off for the project: none.
    app.store.clients[0].notify = false;
    turns(&mut wire, Some(Turn::Working), Some(Turn::Working));
    turns(&mut wire, Some(Turn::Working), Some(Turn::Waiting));
    pumped(&mut app, |a| {
        a.store.clients[0].view(second).is_some_and(|v| v.turn == Some(Turn::Waiting))
    });
    assert!(app.take_notices().is_empty());
}

/// A window that lost the daemon and has it back tells nothing again of an
/// agent that waited all along.
#[test]
fn an_agent_still_waiting_as_the_window_connects_again_is_not_told_again() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.state.panes.groups.clear();
    let first = start(&mut app, &mut wire, "claude");
    start(&mut app, &mut wire, "codex");
    wire.event(turn_of(first, "claude", Some(Turn::Waiting)));
    pumped(&mut app, |a| {
        a.store.clients[0].view(first).is_some_and(|v| v.turn == Some(Turn::Waiting))
    });
    assert_eq!(app.take_notices().len(), 1);
    wire.hang_up();
    pumped(&mut app, |a| !a.store.clients[0].is_connected());
    let mut again = ProjectClient::disconnected(weft(), "weft");
    let _wire = Wire::on(&mut again);
    again.panes = std::mem::take(&mut app.store.clients[0].panes);
    app.integrate_connected_client(again);
    app.pump();
    assert!(app.store.clients[0].is_connected());
    assert!(app.take_notices().is_empty(), "told once while it waits");
}

#[test]
fn a_project_that_will_not_open_is_told_once_with_why() {
    let (_tmp, mut app, wire) = wired_app();
    wire.hang_up();
    pumped(&mut app, |a| !a.store.clients[0].is_connected());
    let why = "Another version of Weft is running. `weft stop` ends it and its agents.";
    app.not_opened(&weft(), why);
    app.not_opened(&weft(), why);
    let told = app.take_notices();
    assert_eq!(told.len(), 1, "told once while the reason stays the same");
    assert_eq!(
        told[0].title,
        words::fill("desktop.notice.not_opened", &[("project", "weft"), ("why", why)])
    );
    app.not_opened(&weft(), "no session");
    assert_eq!(app.take_notices().len(), 1, "a new reason is told");
    // Closed and opened again: the same reason is told again.
    app.close_project(&weft());
    app.open_project_path(weft());
    app.not_opened(&weft(), "no session");
    assert_eq!(app.take_notices().len(), 1, "told again after a close");
}

#[test]
fn a_session_that_ended_is_told_and_the_window_goes() {
    let (_tmp, mut app, _wire) = wired_app();
    app.session_ended();
    let told = app.take_notices();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].title, words::word("desktop.notice.ended"));
    assert!(app.quit_requested, "as `weft stop` asked");
}

#[test]
fn a_tab_dragged_onto_a_pane_moves_or_splits_there() {
    use crate::panes_view::DropTarget;
    let (_tmp, mut app, mut wire) = wired_app();
    app.state.panes.groups.clear();
    for h in ["claude", "codex", "grok"] {
        start(&mut app, &mut wire, h);
    }
    // Every tab can be dragged, and every pane's body takes a drop three ways.
    let shown = app.render();
    let tab = shown.find_layer("tab fix login").expect("its tab");
    assert_eq!(tab.drag.as_ref().map(|d| (d.group, d.tab)), Some((0, 0)));
    let zones: Vec<_> = ["drop here", "drop right", "drop down"]
        .iter()
        .map(|z| shown.find_layer(z).and_then(|e| e.drop))
        .collect();
    assert_eq!(
        zones,
        [
            Some(DropTarget::TabBar { group: 0, index: usize::MAX }),
            Some(DropTarget::EdgeRight { group: 0 }),
            Some(DropTarget::EdgeDown { group: 0 }),
        ]
    );

    app.dispatch(PaneAct::DropTab { group: 0, tab: 0, target: DropTarget::EdgeRight { group: 0 } });
    assert_eq!(app.state.panes.groups.len(), 2, "split, the tab on the right");
    assert_eq!(app.state.panes.groups[1].tabs.len(), 1);
    // Onto the other pane's tab: moved in beside it.
    app.dispatch(PaneAct::DropTab {
        group: 1,
        tab: 0,
        target: DropTarget::TabBar { group: 0, index: 0 },
    });
    assert_eq!(app.state.panes.groups.len(), 1, "its pane emptied and went");
    assert_eq!(app.state.panes.groups[0].tabs.len(), 3);
}

/// Remote's sheet, in the state `view` says, with what it says.
fn remote_sheet(app: &mut WeftDesktopApp, view: Option<Value>) -> Element {
    app.store.clients[0].remote = view;
    app.dispatch(WindowAct::OpenRemote);
    app.render().find_layer("sheet Remote").expect("the Remote sheet").clone()
}

/// While the tunnel's provider is late to publish its address, Remote says so
/// on its sheet, in ☰ and in the bell, whose row opens the sheet; not after.
#[test]
fn a_late_address_is_said_in_remote_and_in_the_bell() {
    let (_tmp, mut app, _wire) = wired_app();
    let mut view = json!({"state": "on", "login": "octo", "tunnel": "late", "late_since": 1_000,
                          "address": "https://a.example", "tunnel_title": "Cloudflare Tunnel",
                          "devices": []});
    app.store.clients[0].remote = Some(view.clone());
    let told = app.notices().pop().expect("a notice");
    assert_eq!((told.place.as_str(), &told.about), ("Cloudflare Tunnel", &Notified::Remote));
    app.dispatch(WindowAct::ToggleNotices);
    let row = app.render().find_layer("notice Cloudflare Tunnel").unwrap().clone();
    let why = "Cloudflare Tunnel has not published this machine's address yet";
    assert!(row.all_text().contains(words::word("notice.remote_late")), "{}", row.all_text());
    app.dispatch(row.action.unwrap());
    let sheet = app.render().find_layer("sheet Remote").expect("the row opens it").all_text();
    assert!(sheet.contains(why) && sheet.contains(words::word("desktop.remote.starting")));
    assert!(!sheet.contains("https://a.example"), "nothing is there: {sheet}");

    view["tunnel"] = json!("up");
    view.as_object_mut().unwrap().remove("late_since");
    app.store.clients[0].remote = Some(view);
    assert!(app.notices().iter().all(|n| n.about != Notified::Remote));
}

/// Until a tunnel gives its address, the sheet says what its program said,
/// under its name; with two tunnels, Change tunnel goes back to the list with
/// the current one picked, and the person switches one way and back.
#[test]
fn remote_says_why_its_tunnel_has_not_started_and_changes_tunnel() {
    let (_tmp, mut app, mut wire) = wired_app();
    let said = |e: &Element| e.all_text();
    let on = |tunnel: &str, why: Option<&str>| {
        let mut v = json!({"state": "on", "login": "octo", "tunnel": "starting",
                           "tunnel_title": tunnel, "can_change_tunnel": true, "devices": []});
        if let Some(why) = why {
            v["tunnel_why"] = json!(why);
        }
        v
    };
    let why = remote_sheet(
        &mut app,
        Some(on("Tailscale Funnel", Some("Funnel is not enabled on your tailnet."))),
    );
    assert!(said(&why).contains(words::word("desktop.remote.tunnel_starting")));
    assert!(said(&why).contains("TAILSCALE FUNNEL SAID"), "{}", said(&why));
    assert!(said(&why).contains("Funnel is not enabled on your tailnet."));
    let up = remote_sheet(&mut app, Some(on("Tailscale Funnel", None)));
    assert!(!said(&up).contains("SAID"), "nothing said, nothing shown");

    let tunnels = json!([{"id": "cloudflared", "title": "Cloudflare Tunnel"},
                         {"id": "tailscale", "title": "Tailscale Funnel"}]);
    // What the desktop asks weft remote next, answered.
    let asks = |app: &mut WeftDesktopApp, wire: &mut Wire| {
        let (id, call) = wire.call();
        wire.answer(id, json!({}));
        pumped(app, |a| a.acts.is_empty());
        let Call::Remote { act } = call else { panic!("{call:?}") };
        act
    };
    for (from, to) in [("cloudflared", "tailscale"), ("tailscale", "cloudflared")] {
        assert!(up.find_layer("btn Change tunnel").is_some());
        app.dispatch(SheetAct::RemoteChangeTunnel);
        assert_eq!(asks(&mut app, &mut wire), json!({"act": "change_tunnel"}));
        remote_sheet(
            &mut app,
            Some(json!({"state": "choose", "tunnels": tunnels, "chosen": from})),
        );
        app.dispatch(SheetAct::RemoteUse);
        let current = asks(&mut app, &mut wire);
        assert_eq!(current, json!({"act": "choose", "tunnel": from}), "the current one is picked");
        app.dispatch(SheetAct::RemotePick(to.into()));
        app.dispatch(SheetAct::RemoteUse);
        assert_eq!(asks(&mut app, &mut wire), json!({"act": "choose", "tunnel": to}));
    }

    let one = remote_sheet(
        &mut app,
        Some(json!({"state": "on", "login": "octo",
        "tunnel": "up", "address": "https://a.trycloudflare.com", "devices": []})),
    );
    assert!(one.find_layer("btn Change tunnel").is_none(), "one tunnel: nothing to change to");
}

#[test]
fn remote_says_every_state_weft_remote_can_be_in_and_acts_on_it() {
    let (_tmp, mut app, mut wire) = wired_app();
    let said = |e: &Element| e.all_text();

    // Off: what it is, and Turn on.
    let off = remote_sheet(&mut app, None);
    assert!(said(&off).contains(words::word("desktop.remote.off_what")), "{}", said(&off));
    app.dispatch(SheetAct::RemoteOn);
    assert_eq!(wire.call().1, Call::Remote { act: json!({"act": "on"}) });
    let starting = remote_sheet(&mut app, Some(json!({"state": "starting"})));
    assert!(said(&starting).contains(words::word("desktop.remote.starting")));

    // Choose a tunnel: each with its note and guide; picking is a choice,
    // Check sends it.
    let guide = "https://github.com/fab7hq/fab7/blob/main/products/weft/tools/tailscale.md";
    let tunnels = json!([{"id": "cloudflared", "title": "Cloudflare Tunnel",
                          "note": "traffic is decrypted at Cloudflare's edge", "guide": null},
                         {"id": "tailscale", "title": "Tailscale Funnel", "note": null,
                          "guide": guide}]);
    let choose = remote_sheet(&mut app, Some(json!({"state": "choose", "tunnels": tunnels})));
    assert!(said(&choose).contains("traffic is decrypted at Cloudflare's edge"));
    assert!(choose.find_layer("guide cloudflared").is_none(), "no guide, no link");
    assert_eq!(
        choose.find_layer("guide tailscale").and_then(|g| g.action.clone()),
        Some(SheetAct::OpenGuide(guide.into()).into()),
        "the guide opens in the browser"
    );
    app.dispatch(SheetAct::RemotePick("tailscale".into()));
    assert!(wire.calls().is_empty(), "a pick sends nothing");
    assert!(choose.find_layer("btn Check").is_some());
    app.dispatch(SheetAct::RemoteUse);
    assert_eq!(
        wire.call().1,
        Call::Remote { act: json!({"act": "choose", "tunnel": "tailscale"}) }
    );

    // Its program is not found: its guide, and Check again. Weft installs nothing.
    let tunnel = json!({"id": "tailscale", "title": "Tailscale Funnel", "program": "tailscale",
                        "guide": guide});
    let missing = remote_sheet(&mut app, Some(json!({"state": "not_installed", "tunnel": tunnel})));
    assert!(said(&missing).contains(words::word("desktop.remote.not_found")));
    assert!(said(&missing).contains("Tailscale Funnel needs tailscale"), "{}", said(&missing));
    assert!(missing.find_layer("guide tailscale").is_some());
    assert!(missing.find_layer("btn Run it").is_none(), "nothing to run");
    app.dispatch(SheetAct::RemoteLook);
    assert_eq!(wire.call().1, Call::Remote { act: json!({"act": "look"}) });

    // Signing in: the code and where; Cancel stops it.
    let signing = remote_sheet(
        &mut app,
        Some(json!({"state": "signing_in", "code": "7F3K-29QD",
        "url": "github.com/login/device"})),
    );
    assert!(
        said(&signing).contains("7F3K-29QD") && said(&signing).contains("github.com/login/device")
    );
    let code = signing.find_layer("sign-in code").unwrap();
    let copy = code.find_layer("btn Copy").unwrap().action.clone();
    assert_eq!(copy, Some(WindowAct::Copy("7F3K-29QD".into()).into()));
    app.dispatch(SheetAct::RemoteCancel);
    assert_eq!(wire.call().1, Call::Remote { act: json!({"act": "cancel"}) });
    let out =
        remote_sheet(&mut app, Some(json!({"state": "signed_out", "failed": "the code expired"})));
    assert!(said(&out).contains("the code expired"));
    app.dispatch(SheetAct::RemoteSignIn);
    assert_eq!(wire.call().1, Call::Remote { act: json!({"act": "sign_in"}) });

    // On: where, the tunnel, the devices; the Start at login warning only while it is off.
    let on = json!({"state": "on", "login": "octo", "address": "https://tide.trycloudflare.com",
        "tunnel": "up", "devices": []});
    app.store.clients[0].start_at_login = false;
    let shown = remote_sheet(&mut app, Some(on.clone()));
    assert!(
        said(&shown).contains("octo") && said(&shown).contains("https://tide.trycloudflare.com")
    );
    assert!(shown.find_layer("start at login warning").is_some());
    app.store.clients[0].start_at_login = true;
    assert!(remote_sheet(&mut app, Some(on)).find_layer("start at login warning").is_none());
}

#[test]
fn a_device_asking_opens_the_allow_bar_and_it_goes_with_the_request() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.dialogs.bar = BottomBarState::QuitConfirm;
    let asking = json!({"state": "on", "devices": [],
        "asking": {"device": "d_9", "name": "iPad", "login": "octo"}});
    wire.event(Event::Remote { view: asking });
    pumped(&mut app, |a| matches!(a.dialogs.bar, BottomBarState::AllowDevice { .. }));
    assert_eq!(
        app.dialogs.bar,
        BottomBarState::AllowDevice {
            device_id: "d_9".into(),
            device_name: "iPad".into(),
            login: Some("octo".into())
        }
    );
    // Answered elsewhere: the bar goes, and what was there comes back.
    wire.event(Event::Remote { view: json!({"state": "on", "devices": []}) });
    pumped(&mut app, |a| !matches!(a.dialogs.bar, BottomBarState::AllowDevice { .. }));
    assert_eq!(app.dialogs.bar, BottomBarState::QuitConfirm);
}

#[test]
fn a_failed_step_shows_its_own_last_lines_under_its_row() {
    let (_tmp, mut app) = sample_app(false);
    let said = "Error: Plugin \"rf\" not found in marketplace \"fab7\"\nRun it again.";
    app.store.clients[0].setup = Some(SetupView {
        rows: vec![SetupRow {
            name: "claude".into(),
            title: "Claude Code".into(),
            program: "claude".into(),
            state: SetupState::Failed {
                step: "claude plugin install rf@fab7".into(),
                said: said.into(),
            },
            version: None,
            accounts: None,
            limits: Vec::new(),
        }],
        ..Default::default()
    });
    app.places.open(ActiveSheet::Settings { tab: SettingsTab::Apps });
    let dom = app.render();
    let out = dom.find_layer("failed step output").expect("its lines").all_text();
    assert!(out.contains("not found in marketplace") && out.contains("Run it again."), "{out}");
    let row = dom.find_layer("harness Claude Code").unwrap();
    assert!(row.find_layer("btn Set up claude").is_some(), "Set up runs it again");
}

#[test]
fn agent_apps_opens_by_itself_once_when_nothing_is_set_up_and_something_could_be() {
    let (_tmp, mut app, mut wire) = wired_app();
    let row = |state| SetupRow {
        name: "claude".into(),
        title: "Claude Code".into(),
        program: "claude".into(),
        state,
        version: None,
        accounts: None,
        limits: Vec::new(),
    };
    let view = |state| SetupView { rows: vec![row(state)], ..Default::default() };
    // Ready: nothing opens.
    wire.event(Event::Setup {
        view: serde_json::to_value(view(SetupState::Ready { version: None })).unwrap(),
    });
    pumped(&mut app, |a| a.store.clients[0].setup.is_some());
    assert!(app.places.page().is_none());
    // Nothing ready and it could be set up: Settings › Agent apps opens,
    // where it is set up.
    wire.event(Event::Setup { view: serde_json::to_value(view(SetupState::NotSetUp)).unwrap() });
    pumped(&mut app, |a| a.places.page().is_some());
    assert_eq!(app.places.page(), Some(&ActiveSheet::Settings { tab: SettingsTab::Apps }));
    // Closed: it does not open again by itself.
    app.dispatch(SheetAct::Back);
    wire.event(Event::Setup { view: serde_json::to_value(view(SetupState::NotSetUp)).unwrap() });
    pumped(&mut app, |a| a.store.clients[0].setup.is_some());
    std::thread::sleep(Duration::from_millis(50));
    app.pump();
    assert!(app.places.page().is_none(), "once");
}

/// Closing says what stops with the project, on every device; the daemon
/// closes it, and it goes from the window once it has.
#[test]
fn closing_a_project_lists_what_stops_and_waits_for_the_daemon() {
    let (_tmp, mut app, mut wire) = wired_app();
    let c = &mut app.store.clients[0];
    c.version = Some("0.9.1".into());
    let next = crate::tree_view::now_millis() + 600_000;
    let team = |v: serde_json::Value| crate::team::TeamView::read(&v);
    c.weaves = vec![
        team(json!({"weave": "daily-poem", "running": true, "team": {"on": [
            {"every": "1d", "say": "a poem", "next": next}]}})),
        team(json!({"weave": "by-hand", "running": true})),
        team(json!({"weave": "a-draft"})),
    ];
    app.dispatch(TreeAct::CloseProject(weft()));
    let dom = app.render();
    let asked = dom.find_layer("Sure dialog").expect("asked first");
    let list = asked.find_layer("what stops").expect("what stops").all_text();
    assert!(list.contains("daily poem") && list.contains("next in 10 min"), "{list}");
    assert!(!list.contains("by hand") && !list.contains("a draft"), "{list}");
    let said = asked.all_text();
    for key in ["desktop.close.stops", "desktop.close.after_teams", "desktop.close.stop_yes"] {
        assert!(said.contains(words::word(key)), "{key}: {said}");
    }
    app.dispatch(BarAct::Cancel);
    assert!(wire.calls().is_empty(), "nothing is asked before the yes");

    app.dispatch(TreeAct::CloseProject(weft()));
    app.dispatch(BarAct::Proceed);
    let (id, call) = wire.call();
    assert_eq!(call, Call::CloseProject);
    wire.answer(id, json!({}));
    pumped(&mut app, |a| a.store.clients[0].owed().count() == 0);
    assert!(app.state.open_projects.contains(&weft()), "its agents still end");
    wire.event(Event::Closed);
    pumped(&mut app, |a| a.store.clients.is_empty());
    assert!(!app.state.open_projects.contains(&weft()));
}

/// A daemon from before a project could be closed everywhere is not asked:
/// it would never answer.
#[test]
fn a_project_on_an_older_daemon_is_not_closed_and_says_why() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.dispatch(TreeAct::CloseProject(weft()));
    app.dispatch(BarAct::Proceed);
    assert!(wire.calls().is_empty());
    let why = words::fill("why.close_older", &[("project", "weft")]);
    assert_eq!(app.acts.failed.as_deref(), Some(why.as_str()));
    assert!(app.state.open_projects.contains(&weft()));
}

/// The list of open projects is the daemon's: this window's own list never
/// takes one off it that something else still uses. With no daemon, closing
/// one takes only that one off.
#[test]
fn what_the_window_shows_does_not_change_the_daemon_s_list() {
    let (tmp, mut app) = sample_app(false);
    let file = tmp.path().join(".fab7/weft/projects.json");
    let opened = |p: &str| weft_core::projects::Opened { path: p.into(), opened: 1 };
    let list = || {
        let read = weft_core::projects::read(&std::fs::read_to_string(&file).unwrap());
        read.into_iter().map(|p| p.path).collect::<Vec<_>>()
    };
    let text = weft_core::projects::write(&[opened("/work/weft"), opened("/work/teams")]);
    std::fs::write(&file, text).unwrap();
    app.save_state().unwrap();
    saved(&mut app);
    assert_eq!(list(), [weft(), PathBuf::from("/work/teams")]);
    app.close_project(&weft());
    saved(&mut app);
    assert_eq!(list(), [PathBuf::from("/work/teams")]);
}

/// Two agents, each waiting on its person; the second's row says it works.
fn two_waiting(app: &mut WeftDesktopApp, wire: &mut Wire) -> (u32, u32) {
    app.state.panes.groups.clear();
    let (a, b) = (start(app, wire, "claude"), start(app, wire, "codex"));
    let mut hooked = Row::of("claude", "s-a", State::Running, Some(Turn::Waiting), 2);
    hooked.pane = Some(a);
    let mut read = Row::of("codex", "s-b", State::Running, Some(Turn::Working), 1);
    read.pane = Some(b);
    // The sample's sessions went: only these two are carried.
    let gone = app.store.clients[0].sessions.iter().map(Row::key).collect();
    wire.event(turn_of(a, "claude", Some(Turn::Waiting)));
    wire.event(turn_of(b, "codex", Some(Turn::Waiting)));
    wire.event(Event::Agents { changed: vec![hooked, read], gone, earlier: 0, zone: 0 });
    pumped(app, |a| a.store.clients[0].sessions.len() == 2);
    (a, b)
}

/// Each notification's place, whether it is read, in the list's order.
fn listed(app: &WeftDesktopApp) -> Vec<String> {
    app.notices().into_iter().map(|n| n.place).collect()
}

/// A team's agent whose app asks its person is named by its team and says
/// so, as the bell's card draws it.
#[test]
fn the_bell_names_a_team_agent_whose_app_asks_its_person() {
    let (_tmp, mut app, mut wire) = wired_app();
    let (a, _) = two_waiting(&mut app, &mut wire);
    app.store.clients[0].weaves = vec![crate::team::TeamView::read(&serde_json::json!({
        "weave": "game-research", "agents": [{"name": "analyst", "panes": [a]}]}))];
    let notices = app.notices();
    let team = notices.iter().find(|n| n.place.contains("analyst"));
    let said = team.map(|n| (n.place.as_str(), n.title.clone()));
    let asks = words::word("notice.asks_setup").to_string();
    assert_eq!(said, Some(("game research · analyst", asks)));
}

#[test]
fn the_bell_lists_each_waiting_agent_until_it_waits_no_more() {
    let (_tmp, mut app, mut wire) = wired_app();
    let (a, b) = two_waiting(&mut app, &mut wire);
    assert_eq!(listed(&app), ["weft · claude", "weft · codex"], "newest first");
    assert_eq!(app.notices()[0].title, words::word("notice.asks_setup"));
    let count = |app: &WeftDesktopApp| app.render().find_layer("bell count").map(Element::all_text);
    assert_eq!(count(&app).as_deref(), Some("2"));

    // The bell opens the list, and again closes it.
    assert!(app.render().find_layer("notifications").is_none());
    app.dispatch(WindowAct::ToggleNotices);
    assert!(app.render().find_layer("notifications").is_some());
    app.dispatch(WindowAct::ToggleNotices);
    assert!(app.render().find_layer("notifications").is_none());

    // A row opened: its pane in front, the list closed, and it waits on.
    assert_eq!(app.active_tab().map(|t| t.pane), Some(b), "codex in front");
    app.dispatch(WindowAct::ToggleNotices);
    let row = app.render().find_layer("notice weft · claude").unwrap().action.clone().unwrap();
    app.dispatch(row);
    assert_eq!(app.active_tab().map(|t| t.pane), Some(a));
    assert!(app.dialogs.menu.is_none());
    assert!(!wire.calls().iter().any(|(_, c)| matches!(c, Call::Act { .. })), "only shown");
    assert_eq!(count(&app).as_deref(), Some("2"), "looked at is not answered");
}

/// An agent with no terminal says in the bell what it asks.
#[test]
fn the_bell_says_what_an_agent_asks() {
    use weft_core::session::{Ask, Runs, Session, What};
    let (_tmp, mut app, mut wire) = wired_app();
    let (a, _) = two_waiting(&mut app, &mut wire);
    let mut s =
        Session { pane: a, harness: "claude".into(), runs: Runs::Headless, ..Default::default() };
    let questions =
        serde_json::json!({"questions": [{"text": "Which store?", "options": [], "many": false}]});
    let command = serde_json::json!({"tool": "Bash", "input": {}, "command": "cargo publish\n--dry-run", "for_session": false});
    for (what, title) in [
        (serde_json::from_value::<What>(command).unwrap(), "Run cargo publish?"),
        (serde_json::from_value::<What>(questions).unwrap(), "Which store?"),
    ] {
        s.asks = vec![Ask { id: 1, child: None, what }];
        app.store.clients[0].panes.iter_mut().find(|p| p.id == a).unwrap().session =
            Some(s.clone());
        assert_eq!(app.notices()[0].title, title);
    }
    s.signed_out = true;
    app.store.clients[0].panes.iter_mut().find(|p| p.id == a).unwrap().session = Some(s);
    assert_eq!(app.notices()[0].title, "Sign in to Claude Code again?", "what stops it first");
}

/// What asks stays; what happened goes when it is opened, when Clear is
/// pressed, or when another device put it away. The list goes by type.
#[test]
fn the_bell_tells_what_happened_until_it_is_put_away() {
    use weft_core::notice::{Kind, State as Is};
    let (_tmp, mut app, mut wire) = wired_app();
    let (_, _) = two_waiting(&mut app, &mut wire);
    let ended = |id: &str, unit: &str, minute: u32| {
        let time = |m: u32| format!("2026-12-29T10:{m:02}:00Z");
        [
            json!({"type": "eval.opened", "id": id, "time": time(minute),
                   "data": {"basis": {"unit": unit, "revision": "r"}}}),
            json!({"type": "eval.completed", "id": id, "time": time(minute + 1),
                   "data": {"report": {"faults": 2}}}),
        ]
    };
    let events = [ended("evl_1", "session:s-1", 1), ended("evl_2", "session:gone", 3)].concat();
    app.store.clients[0].work.record = weft_core::work::record(&events);
    app.store.clients[0].remote =
        Some(json!({"state": "on", "asking": {"device": "d", "name": "iPhone", "at": 5}}));
    app.not_opened(Path::new("/w/docs"), "no session");
    let listed = |app: &WeftDesktopApp| -> Vec<(Kind, Is)> {
        app.notices().into_iter().map(|n| (n.kind, n.state)).collect()
    };
    let asks = [(Kind::Agent, Is::Asks), (Kind::Agent, Is::Asks), (Kind::Remote, Is::Asks)];
    assert_eq!(
        listed(&app),
        [
            asks[0],
            asks[1],
            (Kind::Eval, Is::Done),
            (Kind::Eval, Is::Done),
            asks[2],
            (Kind::Project, Is::Failed)
        ]
    );
    let docs = app.notices().pop().unwrap();
    assert_eq!(docs.title, "Did not open: its folder is gone");

    // Put away on a phone.
    let away =
        weft_core::notice::Away { ids: [("eval evl_2".into(), 0)].into(), ..Default::default() };
    wire.event(Event::Notices { away });
    pumped(&mut app, |a| a.notices().len() == 5);
    let eval = app.notices().into_iter().find(|n| n.kind == Kind::Eval).unwrap();
    assert_eq!(eval.about, Notified::Eval { project: weft(), eval: "evl_1".into() });

    app.dispatch(WindowAct::ToggleNotices);
    app.dispatch(app.render().find_layer("btn Clear").unwrap().action.clone().unwrap());
    assert_eq!(listed(&app), asks);
    assert!(app.render().find_layer("btn Clear").is_none());
    let put = wire.calls().into_iter().find_map(|(_, c)| match c {
        Call::PutAway { notices } => Some(notices.len()),
        _ => None,
    });
    assert_eq!(put, Some(2));
}

/// An update is told from when it was first seen, by its version.
#[test]
fn the_bell_tells_of_an_update_until_updates_is_opened() {
    let (_tmp, mut app, _wire) = wired_app();
    app.store.clients[0].setup = Some(SetupView {
        configuration: "0.9.1 → 0.9.2".into(),
        configuration_behind: true,
        ..Default::default()
    });
    let told = |app: &WeftDesktopApp| {
        app.notices().into_iter().find(|n| n.kind == weft_core::notice::Kind::Update)
    };
    assert_eq!(told(&app), None, "until the machine says when it saw it");
    app.store.clients[0].away.seen = [("update RingFrame 0.9.2".into(), 7)].into();
    let one = told(&app).expect("a notice");
    assert_eq!((one.place.as_str(), one.title.as_str()), ("RingFrame", "0.9.2, you have 0.9.1"));
    app.dispatch(WindowAct::OpenNotice(one.about));
    assert!(matches!(app.places.page(), Some(ActiveSheet::Updates)));
    assert_eq!(told(&app), None);
}

#[test]
fn an_agent_waiting_in_another_program_is_not_in_the_bell() {
    let (_tmp, mut app, _wire) = wired_app();
    // The only one waiting runs in a program Weft does not show.
    app.store.clients[0].sessions =
        vec![Row::of("codex", "s-x", State::Running, Some(Turn::Waiting), 1)];
    assert_eq!(app.tree_projects()[0].project.needs, 1, "counted in the tree");
    assert!(app.notices().is_empty());
    let el = app.render();
    assert!(el.find_layer("bell count").is_none());
    app.dispatch(WindowAct::ToggleNotices);
    let list = app.render().find_layer("notifications").unwrap().all_text();
    assert!(list.contains(words::word("notice.none")), "{list}");
}

#[test]
fn a_selected_project_says_in_plain_words_where_its_acts_go() {
    let (_tmp, mut app) = sample_app(false);
    app.store.clients[0].routing =
        weft_core::routing::Routing::opened(&json!({"acts": {"ask": "claude", "eval": "codex"}}));
    assert!(app.render().find_layer("routing line").is_none(), "only while selected");
    app.dispatch(TreeAct::SelectProject(weft()));
    let line = app.render().find_layer("routing line").expect("said").all_text();
    assert_eq!(line, "Asks go to claude; Evals go to codex.");
}

#[test]
fn updates_does_not_open_on_a_view_still_being_asked() {
    let (_tmp, mut app, mut wire) = wired_app();
    let row = |name: &str, state| SetupRow {
        name: name.into(),
        title: name.into(),
        program: name.into(),
        state,
        version: None,
        accounts: None,
        limits: Vec::new(),
    };
    // The first look: one harness still answering, one not on this machine.
    let asking = SetupView {
        rows: vec![row("claude", SetupState::Checking), row("grok", SetupState::NotFound)],
        ..Default::default()
    };
    wire.event(Event::Setup { view: serde_json::to_value(asking).unwrap() });
    pumped(&mut app, |a| a.store.clients[0].setup.is_some());
    assert!(app.places.page().is_none(), "not until each has answered");
    let answered = SetupView {
        rows: vec![
            row("claude", SetupState::Ready { version: None }),
            row("grok", SetupState::NotFound),
        ],
        ..Default::default()
    };
    wire.event(Event::Setup { view: serde_json::to_value(answered).unwrap() });
    pumped(&mut app, |a| {
        a.store.clients[0].setup.as_ref().is_some_and(|v| v.rows[0].state != SetupState::Checking)
    });
    assert!(app.places.page().is_none(), "claude is ready");
}

#[test]
fn remotes_start_at_login_button_turns_it_on_as_the_daemon_has_it() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.state.settings.start_at_login = true;
    app.store.clients[0].start_at_login = false;
    let _ = remote_sheet(&mut app, Some(json!({"state": "on", "login": "octo", "devices": []})));
    app.dispatch(WindowAct::ToggleStartAtLogin);
    let (_, call) = wire.call();
    assert!(matches!(call, Call::StartAtLogin { on: true, .. }), "{call:?}");
}

#[test]
fn a_dialog_that_stops_an_eval_says_stop_eval_in_amber() {
    let (_tmp, mut app, mut wire) = wired_app();
    wire.event(Event::Pending {
        id: "p1".into(),
        pane: u32::MAX,
        what: words::word("dialog.stop_eval.title").into(),
        why: "The judges of Build account erasure stop, and the Eval is voided.".into(),
        payload: Vec::new(),
        go: Some(weft_proto::Go { word: "dialog.stop_eval.go".into(), warn: true }),
    });
    pumped(&mut app, |a| !a.store.clients[0].waiting.is_empty());
    let dom = app.render();
    let go = dom.find_layer("btn Stop Eval").expect("its own button");
    assert_eq!(go.all_text(), "Stop Eval");
    assert!(go.styles.iter().any(|(k, v)| k == "color" && v == palette::AMBER), "amber: {go:?}");
    assert!(dom.find_layer("btn Send").is_none(), "no Send on a dialog that types nothing");
    // It types into no agent, so it names none, and it is amber as its yes is.
    assert!(
        dom.find_layer("send to choice").is_none(),
        "no SEND TO on a dialog that types nothing"
    );
    let bar = dom.find_layer("Cancel / Send bar").unwrap();
    assert!(
        bar.styles.iter().any(|(k, v)| k == "border-top" && v.contains(palette::AMBER)),
        "{bar:?}"
    );
}

/// A dialog that types nothing names its work in its head, beside its
/// title, and says the rest in one line.
#[test]
fn a_dialog_that_types_nothing_names_its_work_in_its_head() {
    let (_tmp, mut app, mut wire) = wired_app();
    let why = "health endpoint · 2 Asks\nclaude checks the change against what you asked.\n\
               Nothing is typed into the agent's pane.";
    wire.event(Event::Pending {
        id: "p1".into(),
        pane: u32::MAX,
        what: words::word("dialog.eval.title").into(),
        why: why.into(),
        payload: Vec::new(),
        go: Some(weft_proto::Go { word: "act.eval".into(), warn: false }),
    });
    pumped(&mut app, |a| !a.store.clients[0].waiting.is_empty());
    let dom = app.render();
    let head = dom.find_layer("dialog head").expect("its head").all_text();
    assert_eq!(head, "Eval this work? health endpoint · 2 Asks");
    let bar = dom.find_layer("Cancel / Send bar").unwrap();
    let lines: Vec<&Element> = bar.children.iter().filter(|c| c.text.is_some()).collect();
    assert_eq!(lines.len(), 1, "the rest in one line: {lines:?}");
    assert_eq!(
        lines[0].text.as_deref(),
        Some(
            "claude checks the change against what you asked. Nothing is typed into the agent's pane."
        )
    );
}

/// The exact prompt reads from its first line, each line wrapped in the box,
/// the route's command marked: one run of text, not words laid side by side.
#[test]
fn the_exact_prompt_reads_from_its_first_line_and_wraps() {
    let (_tmp, mut app, mut wire) = wired_app();
    let pane = start(&mut app, &mut wire, "claude");
    let typed =
        "/goal Read the build number\n\nRules:\n- KISS: keep it plain and short so anyone reads it";
    wire.event(Event::Pending {
        id: "p1".into(),
        pane,
        what: "Ask Claude Code?".into(),
        why: String::new(),
        payload: typed.as_bytes().to_vec(),
        go: None,
    });
    pumped(&mut app, |a| !a.store.clients[0].waiting.is_empty());
    app.store.clients[0].view_mut(pane).unwrap().turn = Some(Turn::Ready);
    let dom = app.render();
    let payload = dom.find_layer("payload").expect("the prompt");
    assert!(
        payload.children.iter().all(|c| c.tag != "span"),
        "no spans laid in a row: {payload:?}"
    );
    let text = payload.children.iter().find(|c| c.tag == "rich").expect("one run of text");
    assert_eq!(text.text.as_deref(), Some(typed));
    assert_eq!(text.runs.first().map(|(r, _)| r.clone()), Some(0..5), "/goal marked");
}

#[test]
fn a_device_asking_shows_over_a_staged_send() {
    let (_tmp, mut app, mut wire) = wired_app();
    let pane = start(&mut app, &mut wire, "claude");
    wire.event(Event::Pending {
        id: "p1".into(),
        pane,
        what: "/rf:ask".into(),
        why: String::new(),
        payload: b"x".to_vec(),
        go: None,
    });
    pumped(&mut app, |a| !a.store.clients[0].waiting.is_empty());
    app.dialogs.bar = BottomBarState::AllowDevice {
        device_id: "d_9".into(),
        device_name: "iPad".into(),
        login: None,
    };
    assert!(app.render().find_layer("Allow a device bar").is_some());
}

#[test]
fn remote_says_nothing_of_its_own_before_the_daemon_has_spoken() {
    let (_tmp, mut app) = sample_app(false);
    app.dispatch(WindowAct::OpenRemote);
    let sheet = app.render().find_layer("sheet Remote").unwrap().all_text();
    assert!(sheet.contains(words::word("web.link.connecting")), "{sheet}");
    assert!(!sheet.contains(words::word("desktop.remote.off")), "{sheet}");
    assert!(!sheet.contains(words::word("desktop.remote.turn_on")), "{sheet}");
}

/// ☰ › Turbo turns the machine's turbo in `config.toml`, through the daemon;
/// the switch shows what the daemon then says, not what the window kept.
#[test]
fn the_turbo_switch_sets_the_machine_s_turbo_through_the_daemon() {
    let (_tmp, mut app, mut wire) = wired_app();
    assert!(!app.turbo());
    app.dispatch(WindowAct::ToggleTurbo);
    let (_, call) = wire.call();
    assert_eq!(
        call,
        Call::ConfigSet {
            scope: "machine".into(),
            key: vec!["turbo".into()],
            value: Some(json!(true))
        }
    );
    assert!(!app.turbo(), "not until the daemon says so");
    wire.event(Event::Config { config: json!({"machine": {"turbo": true}}) });
    pumped(&mut app, |a| a.turbo());
}

/// ☰ › Settings… and its shortcut open Settings on General; each switch is
/// the machine's, set through the daemon, and shows what the daemon says.
#[test]
fn settings_opens_on_general_and_its_switches_set_the_machine_s_settings() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.store.clients[0].config = Some(json!({"machine": {"turbo": false}}));
    app.dispatch(WindowAct::ToggleMenu);
    assert!(app.render().find_layer("menu Settings").is_some(), "in ☰");
    app.dispatch(WindowAct::OpenSettings);
    assert!(matches!(app.places.page(), Some(ActiveSheet::Settings { tab: SettingsTab::General })));
    let dom = app.render();
    let sheet = dom.find_layer("sheet Settings").expect("the Settings sheet");
    for tab in ["General", "Eval", "Agent apps"] {
        assert!(sheet.find_layer(&format!("settings tab {tab}")).is_some(), "{tab}");
    }
    let on = |row: &str| switched(sheet.find_layer(row).unwrap_or_else(|| panic!("{row}")));
    assert!(sheet.find_layer("setting Turbo").is_none(), "it is in ☰ and where an agent starts");
    assert!(!on("setting Start at login"));
    assert!(on("setting Notifications"), "on until turned off");
    assert!(sheet.find_layer("setting Suggestions").is_none(), "no prompt suggestions");

    app.dispatch(SheetAct::Toggle(Setting::Notify));
    let (_, call) = wire.call();
    assert_eq!(
        call,
        Call::ConfigSet {
            scope: "machine".into(),
            key: vec!["notify".into()],
            value: Some(json!(false))
        }
    );
    wire.event(Event::Config { config: json!({"machine": {"notify": false}}) });
    pumped(&mut app, |a| {
        a.store.clients[0].config.as_ref().is_some_and(|c| c["machine"]["notify"] == false)
    });
    let dom = app.render();
    let sheet = dom.find_layer("sheet Settings").unwrap();
    assert!(!switched(sheet.find_layer("setting Notifications").unwrap()));
}

/// Appearance is this device's own: chosen in General, it is kept in the
/// desktop's state and says which is chosen.
#[test]
fn appearance_is_kept_on_this_device() {
    use weft_core::state::Appearance;
    let (_tmp, mut app, _wire) = wired_app();
    app.dispatch(WindowAct::OpenSettings);
    let shown = |app: &mut WeftDesktopApp, name: &str| {
        app.render().find_layer(&format!("appearance {name}")).and_then(|e| e.aria_selected)
    };
    assert_eq!(shown(&mut app, "System"), Some(true), "System at first");
    let light = app.render().find_layer("appearance Light").unwrap().action.clone().unwrap();
    app.dispatch(light);
    assert_eq!(app.state.settings.appearance, Appearance::Light);
    assert_eq!(shown(&mut app, "Light"), Some(true));
    assert_eq!(shown(&mut app, "System"), Some(false));
    let (_, kept) = app.unsaved_state().expect("written");
    assert_eq!(kept.settings.appearance, Appearance::Light);
}

/// Each reader's model and effort open in place, under how carefully both
/// read; nothing else in Settings is kept back.
#[test]
fn each_reader_s_model_and_effort_open_in_place() {
    let (_tmp, mut app, _wire) = wired_app();
    app.store.clients[0].config =
        Some(json!({"machine": {"eval": {"debate": {"harness": "codex"}}}}));
    app.dispatch(WindowAct::OpenSettings);
    assert!(app.render().find_layer("setting Advanced settings").is_none());
    app.dispatch(SheetAct::SettingsTab(SettingsTab::Eval));
    let dom = app.render();
    assert!(dom.find_layer("setting Readers run in").is_some());
    assert!(dom.find_layer("setting Read effort").is_none());
    let readers = dom.find_layer("setting Each reader").unwrap().action.clone().unwrap();
    app.dispatch(readers.clone());
    assert!(app.render().find_layer("setting Read effort").is_some());
    app.dispatch(readers);
    assert!(app.render().find_layer("setting Read effort").is_none());
}

/// Projects' own settings that stop are said once, over Settings: nothing is
/// taken out before Proceed, and Close leaves them as they are.
#[test]
fn what_stops_with_projects_own_settings_waits_for_the_person() {
    let (_tmp, mut app, mut wire) = wired_app();
    let stops = json!([{"name": "Git notes", "said": "weft added one to every Seal."}]);
    let config = json!({"machine": {}, "retired": [{"project": "/w/weft"}], "what_stops": stops});
    app.store.clients[0].config = Some(config);
    app.dispatch(WindowAct::OpenSettings);
    let dom = app.render();
    let bar = dom.find_layer("project settings stop").expect("said").all_text();
    assert!(bar.contains("weft added one to every Seal."), "{bar}");
    assert!(dom.find_layer("settings sections").is_none(), "one thing at a time");
    app.dispatch(dom.find_layer("btn Close").unwrap().action.clone().unwrap());
    assert!(app.places.page().is_none());

    app.dispatch(WindowAct::OpenSettings);
    let go = app.render().find_layer("btn Proceed").unwrap().action.clone().unwrap();
    app.dispatch(go);
    let call = loop {
        match wire.call().1 {
            Call::Read { .. } => continue,
            call => break call,
        }
    };
    assert_eq!(call, Call::ConfigRetire);
    wire.event(Event::Config { config: json!({"machine": {}, "retired": []}) });
    pumped(&mut app, |a| a.store.clients[0].config.as_ref().unwrap()["retired"] == json!([]));
    let dom = app.render();
    assert!(dom.find_layer("project settings stop").is_none());
    assert!(dom.find_layer("settings sections").is_some());
}

/// An Eval refused until that is seen opens it.
#[test]
fn an_eval_held_by_projects_own_settings_opens_what_stops() {
    let (_tmp, mut app, mut wire) = wired_app();
    let call = Call::ConfigGet;
    let working =
        crate::daemon::Working { doing: Doing::Opening, about: String::new(), work: None };
    app.client_mut(&weft()).unwrap().tell(call, Then::Working(working)).unwrap();
    let (id, _) = wire.call();
    wire.refuse_as(id, "settings_review", "look at Settings first");
    pumped(&mut app, |a| a.places.page().is_some());
    assert_eq!(app.places.page(), Some(&ActiveSheet::Settings { tab: SettingsTab::Eval }));
}

/// Eval: the app that reads and each reader, every
/// project's; a choice lists "The agent’s own app" and each harness; a
/// reader's model is typed and kept on Enter.
#[test]
fn eval_sets_every_project_s_readers() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.store.clients[0].config = Some(json!({"machine": {"routing": {"eval": "claude"},
        "eval": {"debate": {"harness": "codex", "read": {"effort": "low"}}}}}));
    app.dispatch(WindowAct::OpenSettings);
    app.dispatch(SheetAct::SettingsTab(SettingsTab::Eval));
    let (_, call) = wire.call();
    assert!(matches!(call, Call::Read { what, .. } if what == "rules"), "what Eval never does");
    app.dispatch(SheetAct::EachReader);
    let dom = app.render();
    let sheet = dom.find_layer("sheet Settings").unwrap();
    let value = |row: &str| {
        sheet
            .find_layer(row)
            .unwrap_or_else(|| panic!("{row}"))
            .find_layer("setting value")
            .unwrap()
            .all_text()
    };
    assert_eq!(value("setting Readers run in"), "Codex ▾");
    assert_eq!(value("setting Read effort"), "low ▾");

    let key = |k: &[&str]| k.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    app.dispatch(SheetAct::OpenChoice(key(&["eval", "debate", "harness"])));
    let dom = app.render();
    let list = dom.find_layer("choices eval.debate.harness").expect("the choices");
    for option in [
        "choice The agent’s own app",
        "choice Antigravity",
        "choice Claude Code",
        "choice Codex",
        "choice Grok Build",
    ] {
        assert!(list.find_layer(option).is_some(), "{option}");
    }
    app.dispatch(SheetAct::Choose {
        key: key(&["eval", "debate", "harness"]),
        value: Some(json!("codex")),
    });
    let (_, call) = wire.call();
    assert_eq!(
        call,
        Call::ConfigSet {
            scope: "machine".into(),
            key: key(&["eval", "debate", "harness"]),
            value: Some(json!("codex"))
        }
    );
    assert!(app.render().find_layer("choices eval.debate.harness").is_none(), "closed once chosen");
    app.dispatch(SheetAct::Choose { key: key(&["eval", "debate", "harness"]), value: None });
    let (_, call) = wire.call();
    assert_eq!(
        call,
        Call::ConfigSet {
            scope: "machine".into(),
            key: key(&["eval", "debate", "harness"]),
            value: None
        }
    );

    app.dispatch(SheetAct::EditSetting(key(&["eval", "debate", "question", "model"])));
    assert_eq!(app.typing.focus, Focus::Setting);
    app.settings.field.paste("gpt-6-luna");
    app.dispatch(SheetAct::CommitSetting);
    let (_, call) = wire.call();
    assert_eq!(
        call,
        Call::ConfigSet {
            scope: "machine".into(),
            key: key(&["eval", "debate", "question", "model"]),
            value: Some(json!("gpt-6-luna"))
        }
    );
    assert_eq!(app.typing.focus, Focus::Terminal);
}

/// Eval's readers: how hard they look is one choice for both, what an
/// effort changes is the harness's, and each judge, once opened, shows its
/// default effort by its value.
#[test]
fn eval_s_judges_look_as_hard_as_chosen_and_show_their_defaults() {
    let (_tmp, mut app, mut wire) = wired_app();
    let efforts = |e: &str| json!({"read": {"effort": e}, "question": {"effort": e}});
    let mut debate = efforts("low");
    debate["harness"] = json!("codex");
    app.store.clients[0].config = Some(json!({"machine": {"eval": {"debate": debate}}}));
    app.dispatch(WindowAct::OpenSettings);
    app.dispatch(SheetAct::SettingsTab(SettingsTab::Eval));
    let (_, call) = wire.call();
    assert!(matches!(call, Call::Read { what, .. } if what == "rules"), "what Eval never does");
    let dom = app.render();
    let hard = dom.find_layer("setting How hard").expect("how hard");
    assert!(hard.find_layer("how hard on").unwrap().all_text().starts_with("Quick"));
    assert!(dom.find_layer("setting Read effort").is_none(), "folded at first");

    app.dispatch(SheetAct::HowHard("thorough".into()));
    for role in ["read", "question"] {
        let (_, call) = wire.call();
        let key = ["eval", "debate", role, "effort"].map(String::from).to_vec();
        assert_eq!(
            call,
            Call::ConfigSet { scope: "machine".into(), key, value: Some(json!("high")) }
        );
    }
    app.dispatch(SheetAct::HowHard("balanced".into()));
    let (_, call) = wire.call();
    assert!(
        matches!(&call, Call::ConfigSet { value: Some(v), .. } if v == "medium"),
        "Balanced reads at medium: {call:?}"
    );

    app.store.clients[0].config =
        Some(json!({"machine": {"eval": {"debate": {"harness": "codex"}}}}));
    app.dispatch(SheetAct::EachReader);
    let dom = app.render();
    let value = |row: &str| {
        dom.find_layer(row)
            .unwrap_or_else(|| panic!("{row}"))
            .find_layer("setting value")
            .unwrap()
            .all_text()
    };
    let on = dom.find_layer("setting How hard").unwrap().find_layer("how hard on").unwrap();
    assert!(on.all_text().starts_with("Balanced"), "{}", on.all_text());
    assert_eq!(value("setting Questions effort"), "medium ▾", "Balanced's");
    assert_eq!(
        value("setting Read model"),
        words::word("desktop.settings.default"),
        "typed in Codex"
    );
}

/// Once the app has said what it offers, a reader's model is one of its own,
/// by name, and its efforts are that model's.
#[test]
fn a_reader_s_model_and_effort_are_chosen_from_what_its_app_offers() {
    let (_tmp, mut app, _wire) = wired_app();
    let level = |id: &str| json!({"id": id, "name": id});
    app.store.clients[0].config = Some(json!({
        "machine": {"eval": {"debate": {"harness": "codex",
            "read": {"model": "luna"}, "question": {"model": "gone"}}}},
        "models": {"codex": {"model": "sol", "effort": "high", "models": [
            {"id": "sol", "name": "GPT Sol", "efforts": [level("high"), level("max")]},
            {"id": "luna", "name": "GPT Luna", "efforts": [level("low")]},
        ]}},
    }));
    app.dispatch(WindowAct::OpenSettings);
    app.dispatch(SheetAct::SettingsTab(SettingsTab::Eval));
    app.dispatch(SheetAct::EachReader);
    let value = |app: &mut WeftDesktopApp, row: &str| {
        app.render().find_layer(row).unwrap().find_layer("setting value").unwrap().all_text()
    };
    assert_eq!(value(&mut app, "setting Read model"), "GPT Luna ▾");
    assert_eq!(value(&mut app, "setting Questions model"), "gone ▾", "set, and not offered now");

    let mut open = |role: &str, field: &str| {
        let key = ["eval", "debate", role, field].map(String::from).to_vec();
        let layer = format!("choices {}", key.join("."));
        app.dispatch(SheetAct::OpenChoice(key));
        app.render().find_layer(&layer).expect("the choices").all_text()
    };
    let models = open("read", "model");
    assert!(models.contains("GPT Sol") && models.contains("GPT Luna"), "{models}");
    let efforts = open("read", "effort");
    assert!(efforts.contains("low") && !efforts.contains("max"), "luna's alone: {efforts}");

    // With nothing set, each reads as what its app starts on, listed once.
    let debate = |d: serde_json::Value| json!({"eval": {"debate": d}});
    app.store.clients[0].config.as_mut().unwrap()["machine"] = debate(json!({"harness": "codex"}));
    assert_eq!(value(&mut app, "setting Read model"), "GPT Sol ▾");
    assert_eq!(value(&mut app, "setting Read effort"), "high ▾");
    let list = app.render().find_layer("choices eval.debate.read.effort").unwrap().all_text();
    assert_eq!(list.matches("high").count(), 1, "{list}");

    // The work's own app reads as it starts: there is nothing to choose.
    app.store.clients[0].config.as_mut().unwrap()["machine"] = debate(json!({}));
    let dom = app.render();
    assert!(dom.find_layer("setting Each reader").is_none());
    assert!(dom.find_layer("setting Read model").is_none());
}

/// A project's ⋯ holds one thing: closing it, which asks first.
#[test]
fn a_project_s_menu_only_closes_it() {
    let (_tmp, mut app, _wire) = wired_app();
    app.dispatch(TreeAct::ToggleProjectMenu(weft()));
    let dom = app.render();
    let menu = dom.find_layer("project menu").expect("the menu");
    assert_eq!(menu.all_text(), "Close weft…");
    app.dispatch(menu.find_layer("project menu Close").unwrap().action.clone().unwrap());
    assert!(matches!(&app.dialogs.bar, BottomBarState::Sure { .. }));
    assert!(app.render().find_layer("project menu").is_none(), "closed once used");
}

#[test]
fn a_shown_conversation_reads_what_its_file_added_each_second_one_read_at_a_time() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.state.panes.groups.clear();
    let pane = start(&mut app, &mut wire, "claude");
    let key = (weft(), pane);
    let (id, _) = wire.call();
    wire.answer(id, json!({"conversation": {"readable": false, "items": []}}));
    pumped(&mut app, |a| a.store.conversations.contains_key(&key));

    // A new session's file comes after its first message.
    app.follow_conversations(std::time::Instant::now() + Duration::from_secs(1));
    let (id, _) = wire.call();
    wire.answer(id, json!({"conversation": {"items": [], "after": "1:10"}}));
    pumped(&mut app, |a| a.store.conversation_cursors.contains_key(&key));

    // The person's message reaches the file after the agent moved: with
    // nothing else asking, the shown conversation reads what was added.
    let later = std::time::Instant::now() + Duration::from_secs(2);
    app.follow_conversations(later);
    let (id, call) = wire.call();
    assert!(matches!(call, Call::Read { ref after, .. } if after.as_deref() == Some("1:10")));
    app.follow_conversations(later + Duration::from_secs(5));
    assert!(wire.calls().is_empty(), "one read at a time");
    let said = vec![item("10.0", Kind::Person, None, Some("also add a test"))];
    wire.answer(id, json!({"conversation": {"items": said, "after": "1:40"}}));
    pumped(&mut app, |a| a.store.conversations[&key].len() == 1);
    app.follow_conversations(later + Duration::from_millis(5500));
    assert!(wire.calls().is_empty(), "not again within the second");
    app.follow_conversations(later + Duration::from_secs(6));
    let (_, call) = wire.call();
    assert!(matches!(call, Call::Read { ref after, .. } if after.as_deref() == Some("1:40")));

    // Its tab closed, nothing is read.
    app.dispatch(PaneAct::CloseTab { group: 0, tab: 0 });
    wire.calls();
    app.follow_conversations(later + Duration::from_secs(20));
    assert!(wire.calls().is_empty(), "a conversation not shown is not read");
}

/// An item that names a rule of the project shows it under why, before its
/// lines: the rule's file, then its words in quotes. One without a rule shows
/// none.
#[test]
fn an_eval_item_against_a_rule_shows_the_rule_under_why() {
    let (_tmp, mut app, mut wire) = wired_app();
    let mut view = an_eval_view();
    let item = view.items.iter_mut().find(|i| i.key == "w|w_log").expect("an item to look at");
    item.head = words::word("eval_view.head.rule").into();
    item.why = vec![words::word("eval_view.rule_why").into()];
    item.rule = Some(weft_core::eval_view::Rule {
        label: "AGENTS.md".into(),
        quote: "Never write a person’s email or password to a log.".into(),
    });
    open_view(&mut app, &mut wire, &view);
    let sheet = app.render().find_layer("sheet EvalView").unwrap().clone();
    assert!(sheet.find_layer("the rule").is_none(), "the item picked first names no rule");

    app.dispatch(SheetAct::EvalOpen("w|w_log".into()));
    let sheet = app.render().find_layer("sheet EvalView").unwrap().clone();
    let detail = sheet.find_layer("eval detail").unwrap();
    let rule = detail.find_layer("the rule").expect("the rule");
    assert_eq!(rule.all_text(), "AGENTS.md “Never write a person’s email or password to a log.”");
    // In order: why, the rule, then the lines that show it.
    let said = detail.all_text();
    let at = |s: &str| said.find(s).unwrap_or_else(|| panic!("{s} in {said}"));
    assert!(at(words::word("eval_view.rule_why")) < at("AGENTS.md"), "{said}");
    assert!(at("AGENTS.md") < at(words::word("eval_view.lines")), "{said}");
    assert!(said.starts_with("■ Against a rule of this project"), "{said}");
}

/// A tab's right click opens its menu at the pointer: close it, the others,
/// or those after it, each hiding while the agents run on.
#[test]
fn a_tabs_right_click_menu_closes_it_the_others_or_those_after_it() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.state.panes.groups.clear();
    let panes: Vec<u32> = ["claude", "codex", "grok"].map(|h| start(&mut app, &mut wire, h)).into();
    let tab = app.render().find_layer("tab codex").cloned().expect("codex tab");
    assert_eq!(tab.menu, Some(PaneAct::TabMenu { group: 0, tab: 1 }.into()));

    app.pointer = (300.0, 40.0);
    app.dispatch(PaneAct::TabMenu { group: 0, tab: 1 });
    let root = app.render();
    let menu = root.find_layer("tab menu").expect("tab menu");
    assert!(menu.styles.contains(&("left".into(), "300px".into())));
    assert!(menu.styles.contains(&("top".into(), "40px".into())));
    assert!(root.find_layer("popover backdrop").is_some());
    let right = menu.find_layer("tab menu Close tabs to the right").unwrap().action.clone();
    app.dispatch(right.expect("a tab after it"));
    assert!(app.dialogs.menu.is_none(), "the menu closes");
    let tabs = |app: &WeftDesktopApp| -> Vec<u32> {
        app.state.panes.groups[0].tabs.iter().map(|t| t.pane).collect()
    };
    assert_eq!(tabs(&app), panes[..2]);
    assert_eq!(app.state.panes.hidden.last().map(|t| t.pane), Some(panes[2]));

    app.dispatch(PaneAct::TabMenu { group: 0, tab: 0 });
    app.dispatch(PaneAct::CloseOtherTabs { group: 0, tab: 0 });
    assert_eq!(tabs(&app), panes[..1]);

    // One tab left: only Close, as nothing else would close anything.
    app.dispatch(PaneAct::TabMenu { group: 0, tab: 0 });
    let root = app.render();
    let menu = root.find_layer("tab menu").unwrap();
    assert!(menu.find_layer("tab menu Close other tabs").is_none());
    assert!(menu.find_layer("tab menu Close tabs to the right").is_none());
    assert!(menu.find_layer("tab menu Close").is_some());
    app.dispatch(WindowAct::ClosePopovers);
    assert!(app.dialogs.menu.is_none());
}

/// A tab closed beside the one in front, or in another pane, leaves it in
/// front.
#[test]
fn closing_another_tab_leaves_the_one_in_front() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.state.panes.groups.clear();
    let panes = ["claude", "codex", "grok"].map(|h| start(&mut app, &mut wire, h));
    app.dispatch(PaneAct::SelectTab { group: 0, tab: 1 });
    app.dispatch(PaneAct::CloseTab { group: 0, tab: 0 });
    assert_eq!(app.active_tab().map(|t| t.pane), Some(panes[1]));

    app.dispatch(PaneAct::SplitRight(0));
    let shown = app.active_tab().unwrap();
    let at = app.state.panes.groups.iter().position(|g| !g.tabs.contains(&shown)).unwrap();
    app.dispatch(PaneAct::CloseTab { group: at, tab: 0 });
    assert_eq!(app.active_tab(), Some(shown));
}

/// The tree selects the agent in front, however it came to the front: a
/// notice, a tab, a pane.
#[test]
fn the_tree_selects_the_agent_in_front() {
    let (_tmp, mut app, mut wire) = wired_app();
    let (a, b) = two_waiting(&mut app, &mut wire);
    let agent = |s: &str| Some(TreeSelection::Agent { project: weft(), session: s.into() });
    app.dispatch(TreeAct::SelectAgent { project: weft(), session: "s-b".into(), pane: Some(b) });
    assert_eq!(app.selection, agent("s-b"));

    app.dispatch(WindowAct::OpenNotice(Notified::Agent { project: weft(), pane: a }));
    assert_eq!(app.active_tab().map(|t| t.pane), Some(a));
    assert_eq!(app.selection, agent("s-a"), "a notice's agent is selected");

    let at = app.state.panes.groups[0].tabs.iter().position(|t| t.pane == b).unwrap();
    app.dispatch(PaneAct::SelectTab { group: 0, tab: at });
    assert_eq!(app.selection, agent("s-b"), "a tab's agent is selected");

    // The system's notice too.
    app.open_notice(&format!("{}#{a}", weft().display()));
    assert_eq!(app.selection, agent("s-a"));

    // A tab closed brings another to the front, and the tree follows.
    let at = app.state.panes.groups[0].tabs.iter().position(|t| t.pane == a).unwrap();
    app.dispatch(PaneAct::CloseTab { group: 0, tab: at });
    assert_eq!(app.selection, agent("s-b"));
}

/// A double click does what one click does, once; the next click after a
/// moment is a click again.
#[test]
fn a_double_click_is_one_click() {
    let (_tmp, mut app) = sample_app(true);
    let send = Action::from(PaneAct::SendMessage);
    assert!(!app.clicked_again(&send), "the first");
    assert!(app.clicked_again(&send), "the second at once");
    assert!(!app.clicked_again(&Action::from(WindowAct::ToggleSidebar)), "another button");
    app.acts.last_click =
        app.acts.last_click.take().map(|(a, at)| (a, at - std::time::Duration::from_secs(1)));
    assert!(!app.clicked_again(&Action::from(WindowAct::ToggleSidebar)), "a moment later");
}

#[test]
fn a_button_waits_for_its_own_act_and_no_other() {
    let (_tmp, mut app) = sample_app(true);
    let mut wire = Wire::on(&mut app.store.clients[0]);
    let root = app.store.clients[0].root.clone();
    let start = Action::from(TreeAct::StartAgent {
        project: root.clone(),
        harness: "codex".into(),
        account: None,
    });
    let other = Action::from(TreeAct::StartAgent {
        project: root.clone(),
        harness: "claude".into(),
        account: None,
    });
    let drawn = |app: &WeftDesktopApp, act: &Action, late: Duration| {
        let mut el =
            crate::ui::button("b", "Go", act.clone(), crate::ui::Tone::Plain, crate::ui::Size::Row);
        app.bind_acting(&mut el, Instant::now() + late);
        el
    };
    app.dispatch(start.clone());
    let (id, _) = wire.call();
    assert!(drawn(&app, &start, Duration::ZERO).action.is_none(), "no second press");
    assert!(
        drawn(&app, &start, Duration::ZERO).find_layer("busy bar").is_none(),
        "unchanged at first"
    );
    assert!(
        drawn(&app, &start, Duration::from_secs(1)).find_layer("busy bar").is_some(),
        "then its bar"
    );
    assert_eq!(
        drawn(&app, &other, Duration::from_secs(1)).action,
        Some(other.clone()),
        "another waits for nothing"
    );
    wire.answer(id, json!({"pane": 7}));
    pumped(&mut app, |a| a.store.clients[0].owed().next().is_none());
    assert_eq!(
        drawn(&app, &start, Duration::from_secs(1)).action,
        Some(start.clone()),
        "answered, it presses again"
    );
    assert!(app.acts.is_empty(), "and is forgotten");
    // What only reads holds no button.
    let read = Action::from(SheetAct::TryAgain { project: root, then: Then::Past });
    app.dispatch(read);
    assert!(app.acts.is_empty(), "a read is no act");
}
