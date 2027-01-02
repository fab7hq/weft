//! A team's screens through the daemon's wire: the tree's TEAMS, the team's
//! page and the acts of its rows, and making or changing a team with the
//! person's own agent in a pane, its panel beside it.

use std::path::PathBuf;

use serde_json::{Value, json};
use weft_proto::{Call, Event, WeaveVerb};

use weft_core::notice::State;

use super::super::tests::{Wire, pumped, turn_of, wired_app};
use super::*;
use crate::action::{Action, BarAct, FileAct, Notified, TeamAct, TeamSetting, WindowAct};
use crate::daemon::ProjectClient;
use crate::gpui::{Element, palette};
use crate::team::{RowAct, TeamView};

fn root() -> PathBuf {
    PathBuf::from("/work/weft")
}

fn folder() -> String {
    "/work/weft".into()
}

/// A view as the daemon tells it, its rows and work laid out as it lays them.
fn told(mut view: Value) -> Value {
    view["rows"] = weft_core::weave::rows::of(&view);
    view["work"] = weft_core::weave::rows::work(&view).into();
    view
}

/// The same team while a test round runs beside it: `round` is the round's
/// own view, laid out as any team's.
fn testing(mut team: Value, mut round: Value) -> Value {
    (round["trial"], round["running"]) = (true.into(), true.into());
    round["making"] = team["making"].clone();
    team["test"] = told(round);
    told(team)
}

/// A running team as the daemon says it: a staged step, a healing card, its
/// lead gone, and a proposal, which is its coach's; its work with what the
/// lead decided of it.
fn delivery() -> Value {
    told(json!({
        "weave": "delivery", "running": true, "trial": false, "making": null,
        "folder": ".fab7/weaves/delivery",
        "team": {"name": "delivery", "does": "Fixes the bugs on our board", "you_decide": "within_limits",
                 "starts_work": true, "on": [{"watch": "tools/board", "every": "10m", "next": null}],
                 "limits": {"agents_at_once": 2, "steps_per_item": 4, "silent_after": "10m"}},
        "agents": [
            {"name": "lead", "role": "lead", "state": "working", "panes": [1], "file": "agents/lead.md",
             "execution": {"harness": "claude", "title": "Claude Code"}},
            {"name": "builder", "role": null, "state": "silent", "panes": [2], "file": "agents/builder.md",
             "execution": {"harness": "claude", "title": "Claude Code"}}
        ],
        "items": {"ask_1": {"state": "working", "said": "sent it back to builder, the test was missing",
                            "at": 2000, "steps": [{"id": "ask_1", "agent": "builder", "pane": 2, "mark": "silent"}]}},
        "staged": [{"id": "delivery/st-1", "agent": "builder", "item": "ask_1", "text": "Fix it.", "why": "needs_me", "at": 4000}],
        "cards": [
            {"id": "delivery/c-2", "kind": "stalled", "item": "ask_1", "step": "ask_1", "pane": 2, "at": 3000},
            {"id": "delivery/c-3", "kind": "lead_gone", "at": 5000},
            {"id": "delivery/c-4", "kind": "proposal", "at": 1000,
             "line": "builder runs the tests first", "files": ["agents/builder.md"]}
        ],
        "problems": []
    }))
}

fn research() -> Value {
    told(json!({"weave": "research", "running": false, "team": {"does": "Answers"}, "agents": [],
           "staged": [], "cards": [], "making": null}))
}

/// The wired sample app, the project open with these teams.
fn with_teams(teams: Vec<Value>) -> (tempfile::TempDir, WeftDesktopApp, Wire) {
    let (tmp, mut app, wire) = wired_app();
    app.store.clients[0].weaves = teams.iter().map(TeamView::read).collect();
    (tmp, app, wire)
}

fn every(el: &Element) -> Vec<&Element> {
    let mut out = vec![el];
    for c in &el.children {
        out.extend(every(c));
    }
    out
}

fn layer<'a>(el: &'a Element, name: &str) -> Option<&'a Element> {
    every(el).into_iter().find(|e| e.layer_name.as_deref() == Some(name))
}

fn texts(el: &Element) -> Vec<String> {
    every(el).into_iter().filter_map(|e| e.text.clone()).collect()
}

fn style<'a>(el: &'a Element, k: &str) -> Option<&'a str> {
    el.styles.iter().find(|(ek, _)| ek == k).map(|(_, v)| v.as_str())
}

/// The layers under `el` whose names start with one of `prefixes`, in order.
fn layers<'a>(el: &'a Element, prefixes: &[&str]) -> Vec<&'a str> {
    every(el)
        .into_iter()
        .filter_map(|e| e.layer_name.as_deref())
        .filter(|l| prefixes.iter().any(|p| l.starts_with(p)))
        .collect()
}

/// The next weave call the desktop makes, skipping any other.
fn weave_call(wire: &mut Wire) -> (u64, WeaveVerb) {
    loop {
        let (id, call) = wire.call();
        if let Call::Weave { pane: None, token: None, verb } = call {
            return (id, verb);
        }
    }
}

fn act_call(wire: &mut Wire) -> (String, Option<String>, Option<String>) {
    loop {
        let (_, call) = wire.call();
        if let Call::Act { act, unit, text, .. } = call {
            return (act, unit, text);
        }
    }
}

/// The picker's Start, answered as the daemon does: the agent's session
/// told, then its pane. Its pane.
fn make(app: &mut WeftDesktopApp, wire: &mut Wire, harness: &str) -> u32 {
    app.dispatch(TeamAct::Pick(harness.into()));
    app.dispatch(TeamAct::Make);
    let (id, verb) = weave_call(wire);
    let WeaveVerb::Make { name, .. } = &verb else { panic!("{verb:?}") };
    let pane = app.store.clients[0].panes.iter().map(|p| p.id + 1).max().unwrap_or(0).max(10);
    wire.event(turn_of(pane, harness, None));
    wire.answer(id, json!({"pane": pane, "change": name}));
    pumped(app, |a| a.active_tab().is_some_and(|t| t.pane == pane));
    pane
}

#[test]
fn teams_are_listed_under_agents_and_what_they_need_is_counted_in_the_header() {
    let (_tmp, app, _wire) = with_teams(vec![delivery(), research()]);
    let el = app.render();
    let tree = layer(&el, "tree").unwrap_or(&el);
    let order: Vec<&str> = every(tree)
        .into_iter()
        .filter_map(|e| e.layer_name.as_deref())
        .filter(|l| l.starts_with("section ") || l.starts_with("row team") || *l == "row new team")
        .collect();
    assert_eq!(
        order,
        [
            "section AGENTS",
            "section TEAMS",
            "row team delivery",
            "row team research",
            "row new team",
            "section HISTORY"
        ]
    );
    let delivery = texts(layer(&el, "row team delivery").unwrap());
    assert_eq!(delivery, ["■", "delivery", "■ 3"], "its lead gone; a proposal is no need");
    assert_eq!(
        texts(layer(&el, "row team research").unwrap()),
        ["□", "research", "stopped"],
        "a stopped team is ended"
    );
    // The bell counts them with the agents that need you.
    let count = |app: &WeftDesktopApp| -> usize {
        let el = app.render();
        layer(&el, "bell count").and_then(|c| c.text.as_deref()?.parse().ok()).unwrap_or(0)
    };
    let mut without = app;
    let with = count(&without);
    without.store.clients[0].weaves.clear();
    assert_eq!(with, count(&without) + 3);
}

#[test]
fn a_teams_view_is_kept_as_the_daemon_tells_it() {
    let (_tmp, mut app, mut wire) = with_teams(vec![research()]);
    let mut changed = delivery();
    changed["cards"] = json!([]);
    wire.event(Event::Weave { state: changed });
    pumped(&mut app, |a| a.store.clients[0].weaves.len() == 2);
    let names: Vec<&str> = app.store.clients[0].weaves.iter().map(|w| w.weave.as_str()).collect();
    assert_eq!(names, ["delivery", "research"]);
    wire.event(Event::Weave { state: json!({"weave": "research", "running": true}) });
    pumped(&mut app, |a| a.store.clients[0].weaves[1].running);
}

#[test]
fn a_teams_page_has_settings_remove_edit_and_stop_its_rows_its_work_and_no_bar() {
    let (_tmp, mut app, _wire) = with_teams(vec![delivery()]);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    let el = app.render();
    let head = layer(&el, "team head").unwrap();
    assert_eq!(layers(head, &["btn "]), ["btn Settings", "btn Remove", "btn Edit", "btn Stop"]);
    // Its lead gone, it waits for the person: the bell and its rows say so.
    assert!(!texts(head).iter().any(|t| t.starts_with('■')), "{:?}", texts(head));
    assert!(layer(&el, "tree bar").is_none(), "no Ask · Eval · Seal on a team's page");

    // TEAM is there to watch; what needs you is in WORK, a leaf of its
    // work: the builder's step and its silence under that work, the lead
    // stopped, about no work, first; each with one button. A change offered
    // is the coach's.
    let rows = layer(&el, "team rows").unwrap();
    assert_eq!(layers(rows, &["line ", "row "]), ["line lead", "line builder"]);
    assert_eq!(
        layers(layer(&el, "work").unwrap(), &["work ", "row "]),
        ["row delivery/c-3", "work fix login", "row delivery/st-1", "row delivery/c-2"]
    );
    let counted =
        |t: &str| t.ends_with(" asks") && t.chars().nth(2).is_some_and(|c| c.is_ascii_digit());
    let counts: Vec<String> =
        texts(layer(&el, "team").unwrap()).into_iter().filter(|t| counted(t)).collect();
    assert_eq!(counts, ["■ 2 asks"], "no count at a section's head, only builder's own");
    let buttons = |id: &str| layers(layer(&el, &format!("row {id}")).unwrap(), &["btn "]);
    assert_eq!(buttons("delivery/c-3"), ["btn Close", "btn Proceed"], "any card can be dismissed");
    assert_eq!(buttons("delivery/st-1"), ["btn Proceed"]);
    assert_eq!(buttons("delivery/c-2"), ["btn Close", "btn Proceed"]);
    assert!(layer(&el, "btn Dismiss all").is_none(), "each is answered where it is");

    // Its rows: the lead and its agent, their lines beside them, and what starts the team under them. A row with two
    // things under it says how many.
    assert_eq!(
        texts(layer(rows, "line builder").unwrap()),
        ["builder", "↗", "Claude Code", "■ 2 asks"]
    );
    assert_eq!(texts(layer(rows, "starts").unwrap()), ["watches tools/board", "or Start"]);

    // A work says its title and how it stands, not what the lead decided.
    let work = texts(layer(&el, "work").expect("WORK"));
    assert!(!work.iter().any(|t| t.starts_with("lead: ")), "{work:?}");

    // A name with a pane puts it in front, its tab named by its team; the
    // rest of the row opens the agent's page.
    let builder = layer(rows, "line builder").unwrap();
    let page =
        TeamAct::Agent { project: root(), weave: "delivery".into(), agent: "builder".into() };
    assert_eq!(builder.action, Some(page.into()));
    let pane = layer(builder, "pane of builder").unwrap().action.clone().unwrap();
    assert_eq!(
        pane,
        crate::action::SheetAct::OpenAgent(Box::new(
            TeamAct::OpenPane { project: root(), pane: 2 }.into()
        ))
        .into()
    );
    app.dispatch(pane);
    assert_eq!(app.places.page(), None);
    assert!(layer(&app.render(), "tab delivery · builder").is_some());
    // Back to the team, from a line above its agent.
    let back = layer(&app.render(), "pane back").expect("a way back").clone();
    assert_eq!(back.all_text(), "‹ delivery");
    // It stays while any agent of the team is in front: its lead's tab too.
    app.dispatch(TeamAct::OpenPane { project: root(), pane: 1 });
    assert!(layer(&app.render(), "tab delivery · lead").is_some());
    assert_eq!(
        layer(&app.render(), "pane back").map(Element::all_text).as_deref(),
        Some("‹ delivery")
    );
    app.dispatch(back.action.unwrap());
    assert!(matches!(app.places.page(), Some(ActiveSheet::Team { .. })));
    assert!(layer(&app.render(), "pane back").is_none(), "gone with the page back");
}

/// A held team: its failed step a leaf with Resume, which goes on with the
/// whole team; in the bell by its agent.
#[test]
fn proceed_on_a_failed_steps_leaf_goes_on_with_the_held_team() {
    let mut view = delivery();
    view["held"] = true.into();
    view["staged"] = json!([]);
    view["cards"] = json!([{"id": "delivery/c-9", "kind": "failed", "item": "ask_1",
                            "step": "ask_1", "pane": 2, "at": 6000, "why": "builder's step failed"}]);
    let (_tmp, mut app, mut wire) = with_teams(vec![told(view)]);
    let s = |p: &str, t: &str| (p.to_string(), t.to_string());
    assert_eq!(team_notices(&app), [s("delivery · builder", "Stopped, and the team waits for it")]);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    let el = app.render();
    assert!(texts(layer(&el, "team head").unwrap()).iter().any(|t| t == "■ held"));
    let leaf = layer(&el, "row delivery/c-9").unwrap();
    assert_eq!(layers(leaf, &["btn "]), ["btn Close", "btn Proceed"]);
    app.dispatch(TeamAct::Row { act: RowAct::Resume, id: "delivery/c-9".into() });
    assert_eq!(act_call(&mut wire), ("weave.resume".into(), Some("delivery".into()), None));
}

#[test]
fn each_row_answers_through_the_daemon_with_one_confirmation() {
    let (_tmp, mut app, mut wire) = with_teams(vec![delivery()]);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });

    app.dispatch(TeamAct::Row { act: RowAct::Send, id: "delivery/st-1".into() });
    assert_eq!(act_call(&mut wire), ("weave.send".into(), Some("delivery/st-1".into()), None));

    // A click opens the step: its words, Edit and Drop.
    let el = app.render();
    let row = layer(&el, "row delivery/st-1").unwrap();
    assert_eq!(
        row.action,
        Some(TeamAct::Row { act: RowAct::Show, id: "delivery/st-1".into() }.into())
    );
    app.dispatch(row.action.clone().unwrap());
    let el = app.render();
    let row = layer(&el, "row delivery/st-1").unwrap();
    assert_eq!(texts(layer(row, "shown").unwrap()), ["Fix it."]);
    assert_eq!(layers(row, &["btn "]), ["btn Proceed", "btn Edit", "btn Drop"]);

    // Edit opens the step's words; its Send sends them, and nothing goes before.
    app.dispatch(TeamAct::Row { act: RowAct::Edit, id: "delivery/st-1".into() });
    assert!(wire.calls().is_empty(), "opening Edit asks nothing");
    assert_eq!(app.team.row.text(), "Fix it.");
    assert!(layer(&app.render(), "change").is_some());
    app.team.fill_row("Fix it, with a test.");
    app.dispatch(TeamAct::SendRow);
    assert_eq!(
        act_call(&mut wire),
        ("weave.edit".into(), Some("delivery/st-1".into()), Some("Fix it, with a test.".into()))
    );
    assert_eq!(act_call(&mut wire), ("weave.send".into(), Some("delivery/st-1".into()), None));

    app.dispatch(TeamAct::Row { act: RowAct::Dismiss, id: "delivery/c-2".into() });
    assert_eq!(act_call(&mut wire), ("weave.dismiss".into(), Some("delivery/c-2".into()), None));

    // Drop asks first: it cannot be undone.
    app.dispatch(TeamAct::Row { act: RowAct::Drop, id: "delivery/st-1".into() });
    let asked = layer(&app.render(), "Sure dialog").expect("asked first").all_text();
    assert!(asked.contains("Drop this step?"), "{asked}");
    app.dispatch(BarAct::Proceed);
    assert_eq!(act_call(&mut wire), ("weave.drop".into(), Some("delivery/st-1".into()), None));

    app.dispatch(TeamAct::Row { act: RowAct::Restart, id: "delivery/c-3".into() });
    let (_, verb) = weave_call(&mut wire);
    assert_eq!(verb, WeaveVerb::Start { folder: folder(), name: "delivery".into() });

    // Open puts the agent's pane in front.
    app.dispatch(TeamAct::Row { act: RowAct::Open, id: "delivery/c-2".into() });
    assert_eq!(app.places.page(), None);
    assert_eq!(app.active_tab().map(|t| t.pane), Some(2));
}

#[test]
fn settings_switch_eval_and_the_coach_on_their_own_one_at_a_time() {
    let mut team = delivery();
    team["team"]["auto_coach"] = json!(true);
    let (_tmp, mut app, mut wire) = with_teams(vec![team]);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    app.dispatch(TeamAct::Settings);
    let el = app.render();
    let page = layer(&el, "team settings").expect("its Settings");
    let shown = texts(page);
    assert!(shown.contains(&"delivery · Settings".to_string()), "{shown:?}");
    let switches: Vec<(&str, &str)> =
        ["setting Eval it on its own", "setting The coach proposes a change on its own"]
            .into_iter()
            .map(|name| {
                let s = layer(page, name).expect(name);
                let on = if layer(s, "switch on").is_some() { "on" } else { "off" };
                (name, on)
            })
            .collect();
    assert_eq!(
        switches,
        [
            ("setting Eval it on its own", "off"),
            ("setting The coach proposes a change on its own", "on")
        ]
    );
    assert!(
        layer(&el, "row team delivery")
            .is_some_and(|r| style(r, "background") == Some(palette::SELECTED_BG))
    );

    // Each switch sends its one setting, the other way.
    app.dispatch(TeamAct::Switch(TeamSetting::AutoEval));
    let (_, verb) = weave_call(&mut wire);
    let name = "delivery".to_string();
    assert_eq!(
        verb,
        WeaveVerb::Settings {
            folder: folder(),
            name: name.clone(),
            auto_eval: Some(true),
            auto_coach: None
        }
    );
    app.dispatch(TeamAct::Switch(TeamSetting::AutoCoach));
    let (_, verb) = weave_call(&mut wire);
    assert_eq!(
        verb,
        WeaveVerb::Settings { folder: folder(), name, auto_eval: None, auto_coach: Some(false) }
    );

    // Beside the tree: its title in its head, and ✕, back to the team's page.
    assert!(layer(&el, "tree").is_some(), "the tree stays");
    assert!(layer(page, "settings back").is_none(), "no back link");
    let close = layer(page, "btn Close").expect("its Close");
    app.dispatch(close.action.clone().unwrap());
    assert_eq!(app.team_open(), Some((root(), "delivery".to_string())));
    assert!(matches!(app.places.page(), Some(ActiveSheet::Team { .. })));
}

#[test]
fn new_team_greys_an_agent_not_ready_and_never_picks_it() {
    use weft_core::onboarding::{Row, State, View};
    let (_tmp, mut app, mut wire) = with_teams(vec![delivery()]);
    let row = |name: &str, state| Row {
        name: name.into(),
        title: name.into(),
        program: name.into(),
        state,
        version: None,
        accounts: None,
        limits: Vec::new(),
    };
    app.store.clients[0].setup = Some(View {
        rows: vec![
            row("antigravity", State::NotFound),
            row("claude", State::Ready { version: None }),
            row("codex", State::NotSetUp),
            row("grok", State::Unknown),
        ],
        ..Default::default()
    });
    app.dispatch(TeamAct::New(root()));
    // The first, not ready, is passed over: the first that is, is picked.
    app.dispatch(TeamAct::Pick("codex".into()));
    let el = app.render();
    let sheet = layer(&el, "make team").expect("the picker");
    let agy = layer(sheet, "agent antigravity").unwrap();
    assert!(agy.action.is_none(), "not clickable");
    assert!(layer(agy, "agent not ready").is_some());
    assert!(layer(sheet, "agent codex").unwrap().action.is_none());
    assert!(layer(sheet, "agent grok").unwrap().action.is_none(), "not known to be set up");
    let claude = layer(sheet, "agent claude").unwrap();
    assert_eq!(style(claude, "background"), Some(palette::SELECTED_BG));

    app.dispatch(TeamAct::Make);
    let (_, verb) = weave_call(&mut wire);
    assert_eq!(verb, WeaveVerb::Make { folder: folder(), harness: "claude".into(), name: None });
}

#[test]
fn new_team_picks_the_agent_that_makes_it_and_shows_its_pane_with_the_panel_beside() {
    let (_tmp, mut app, mut wire) = with_teams(vec![delivery()]);
    app.dispatch(TeamAct::New(root()));
    let el = app.render();
    let sheet = layer(&el, "make team").expect("the picker");
    let shown = texts(sheet);
    assert!(shown.contains(&"New team in weft".to_string()), "{shown:?}");
    assert!(shown.contains(&weft_core::words::word("team.pick_agent").to_string()));
    let agents: Vec<&str> = every(sheet)
        .into_iter()
        .filter_map(|e| e.layer_name.as_deref()?.strip_prefix("agent "))
        .collect();
    assert_eq!(agents, ["antigravity", "claude", "codex", "grok"]);
    assert_eq!(
        style(layer(sheet, "agent antigravity").unwrap(), "background"),
        Some(palette::SELECTED_BG),
        "the first, picked"
    );
    assert!(layer(&el, "row new team").is_some());
    // Picking asks nothing.
    app.dispatch(TeamAct::Pick("codex".into()));
    assert!(wire.calls().is_empty());

    let pane = {
        app.dispatch(TeamAct::Make);
        let (id, verb) = weave_call(&mut wire);
        assert_eq!(verb, WeaveVerb::Make { folder: folder(), harness: "codex".into(), name: None });
        wire.event(turn_of(10, "codex", None));
        wire.answer(id, json!({"pane": 10, "change": null}));
        pumped(&mut app, |a| a.active_tab().is_some_and(|t| t.pane == 10));
        10
    };
    assert_eq!(app.places.page(), None, "the agent's pane, as Start an agent shows it");

    // No view names the pane yet: TEAM and FILES are empty, Test and Save
    // wait; there is no Cancel.
    let el = app.render();
    let panel = layer(&el, "making").expect("the panel beside the pane");
    assert!(layer(panel, "files").is_none());
    assert_eq!(faint(panel), [("Test", true), ("Save", true)]);
    assert!(layer(panel, "btn Cancel").is_none() && layer(panel, "btn Start").is_none());

    // Its folder written: the team so far, its files, not yet ready; TEAMS
    // lists it as a draft.
    let mut made = json!({"weave": "game-research", "running": false, "trial": false, "draft": true,
        "team": {"does": "Looks at rival games", "on": [{"every": "1d", "say": "Go."}]},
        "agents": [{"name": "lead", "role": "lead", "file": "agents/lead.md", "execution": {"title": "Codex"}}],
        "staged": [], "cards": [], "items": {},
        "making": {"pane": pane, "kind": "new", "ready": false, "testing": false,
                   "files": {"team.md": "new", "agents/lead.md": "new"},
                   "folder": ".fab7/weaves/game-research"}});
    wire.event(Event::Weave { state: told(made.clone()) });
    pumped(&mut app, |a| a.store.clients[0].weaves.len() == 2);
    let el = app.render();
    assert_eq!(
        texts(layer(&el, "row team game-research").unwrap()),
        ["○", "game research", "draft"]
    );
    let panel = layer(&el, "making").unwrap();
    let files: Vec<String> = ["file team.md", "file agents/lead.md"]
        .iter()
        .map(|f| texts(layer(panel, f).expect(f)).join(" "))
        .collect();
    assert_eq!(files, ["team.md ✓", "agents/lead.md ✓"]);
    // Each opens in the viewer beside the pane, as a file its agent named.
    let lead = layer(panel, "file agents/lead.md").unwrap().action.clone();
    let Some(Action::File(FileAct::Open { project, pane: beside, file })) = lead else {
        panic!("a file row opens its file: {lead:?}");
    };
    assert_eq!((project, beside), (root(), pane));
    assert_eq!(
        (file.path.as_str(), file.kind),
        (".fab7/weaves/game-research/agents/lead.md", weft_core::files::FileKind::Markdown)
    );
    assert_eq!(layers(panel, &["line "]), ["line lead"]);
    assert_eq!(faint(panel), [("Test", true), ("Save", true)]);

    // Ready: Test runs a round of the team the view names.
    made["making"]["ready"] = json!(true);
    wire.event(Event::Weave { state: told(made.clone()) });
    pumped(&mut app, |a| {
        a.store.clients[0].weaves.iter().any(|w| w.making.as_ref().is_some_and(|m| m.ready))
    });
    let el = app.render();
    let panel = layer(&el, "making").unwrap();
    assert_eq!(faint(panel), [("Test", false), ("Save", false)]);
    let test = layer(panel, "btn Test").unwrap();
    assert_eq!(test.action, Some(TeamAct::Test { project: root(), pane }.into()));
    app.dispatch(TeamAct::Test { project: root(), pane });
    let (id, verb) = weave_call(&mut wire);
    assert_eq!(verb, WeaveVerb::Test { folder: folder(), name: "game-research".into() });
    wire.answer(id, json!({"weave": "game-research", "test": true, "lead": 20}));

    // Its round at work: Test waits, Save does not; TEAMS says it is testing.
    made["making"]["testing"] = json!(true);
    wire.event(Event::Weave { state: testing(made.clone(), made.clone()) });
    pumped(&mut app, |a| {
        a.store.clients[0].weaves.iter().any(|w| w.making.as_ref().is_some_and(|m| m.testing))
    });
    let el = app.render();
    let panel = layer(&el, "making").unwrap();
    assert_eq!(faint(panel), [("Testing", true), ("Save", false)]);
    let row = layer(&el, "row team game-research").unwrap();
    assert_eq!(texts(row), ["●", "game research", "testing"]);

    // Save starts it.
    app.dispatch(TeamAct::Save { project: root(), pane });
    let (id, verb) = weave_call(&mut wire);
    assert_eq!(verb, WeaveVerb::Apply { folder: folder(), pane });
    wire.answer(id, json!({"weave": "game-research", "applied": true}));
    pumped(&mut app, |a| a.team.made.is_empty());
    made["making"] = Value::Null;
    (made["running"], made["draft"]) = (json!(true), json!(false));
    wire.event(Event::Weave { state: told(made) });
    pumped(&mut app, |a| a.store.clients[0].weaves.iter().all(|w| w.making.is_none()));
    let el = app.render();
    assert!(layer(&el, "making").is_none(), "the pane stays, its panel goes");
    // Saved, nothing of it at work yet: ready, not working, and no trigger
    // says when it runs next.
    let row = texts(layer(&el, "row team game-research").unwrap());
    assert_eq!(row[0].as_str(), "○");
    assert!(!row.iter().any(|t| t == "working"), "{row:?}");
}

/// Test and Save as the panel draws them: each one's label, and whether it
/// is faint and does nothing.
fn faint(panel: &Element) -> Vec<(&'static str, bool)> {
    let labels = ["team.test", "team.testing_button", "team.save"].map(weft_core::words::word);
    ["btn Test", "btn Save"]
        .into_iter()
        .map(|name| {
            let b = layer(panel, name).expect(name);
            let off = b.action.is_none() && style(b, "opacity") == Some("0.45");
            assert_eq!(off, b.action.is_none(), "{name}: faint exactly when it does nothing");
            let label = labels.into_iter().find(|l| b.text.as_deref() == Some(l)).expect(name);
            (label, off)
        })
        .collect()
}

#[test]
fn a_test_round_shows_live_in_the_panel_its_start_the_leads_decision_and_who_works() {
    let (_tmp, mut app, mut wire) = with_teams(vec![delivery()]);
    app.dispatch(TeamAct::New(root()));
    let pane = make(&mut app, &mut wire, "claude");
    // Started at 10:31, the researcher at work, the checker waiting its turn.
    let since = (10 * 60 + 31) * 60_000;
    let round = json!({"weave": "genre-watch", "draft": true,
        "lead": {"pane": 20, "since": since},
        "team": {"does": "Looks at rival games", "on": [{"every": "1d", "say": "Do today's round."}],
                 "steps": [{"agent": "researcher", "after": []},
                           {"agent": "checker", "after": ["researcher"], "back": "researcher"}]},
        "agents": [
            {"name": "lead", "role": "lead", "state": "working", "panes": [20], "file": "agents/lead.md",
             "execution": {"title": "Claude Code"}},
            {"name": "researcher", "state": "working", "panes": [21], "file": "agents/researcher.md",
             "execution": {"title": "Claude Code"}},
            {"name": "checker", "state": "idle", "panes": [], "file": "agents/checker.md",
             "execution": {"title": "Claude Code"}}],
        "items": {"i-1": {"state": "working", "said": "research first",
                          "steps": [{"id": "a-1", "agent": "researcher", "pane": 21}]},
                  "i-2": {"state": "working", "said": "research first, then the check",
                          "steps": []},
                  "i-3": {"state": "working", "said": null,
                          "steps": [{"id": "a-3", "agent": "researcher", "pane": 21,
                                     "state": "delivered"}]}},
        "staged": [], "cards": [],
        "making": {"pane": pane, "kind": "new", "ready": true, "testing": true,
                   "files": {"team.md": "new"}}});
    app.store.clients[0].zone = 0;
    let mut team = round.clone();
    (team["lead"], team["items"]) = (Value::Null, json!({}));
    wire.event(Event::Weave { state: testing(team, round) });
    pumped(&mut app, |a| a.store.clients[0].weaves.len() == 2);
    let el = app.render();
    let panel = layer(&el, "making").unwrap();
    assert_eq!(texts(panel)[0], "TEAM · TEST ROUND");
    assert_eq!(texts(layer(panel, "starts").unwrap()), ["started by Test · 10:31"]);
    let line = |name: &str| texts(layer(panel, &format!("line {name}")).expect(name));
    assert_eq!(
        line("lead"),
        ["lead", "↗", "Claude Code · decided: research first, then the check", "● deciding"]
    );
    assert_eq!(line("researcher"), ["researcher", "↗", "Claude Code", "● working"]);
    assert_eq!(
        line("checker"),
        ["checker", "Claude Code · findings back to researcher", "○ not asked yet"],
        "no pane, no ↗"
    );
    let researcher = layer(panel, "line researcher").unwrap();
    assert!(layer(panel, "line checker").unwrap().action.is_none());

    // A click on an agent puts its pane in front.
    let open = layer(researcher, "pane of researcher").unwrap().action.clone().expect("it opens");
    assert_eq!(
        open,
        crate::action::SheetAct::OpenAgent(Box::new(
            TeamAct::OpenPane { project: root(), pane: 21 }.into()
        ))
        .into()
    );
    app.dispatch(open);
    assert_eq!(app.active_tab().map(|t| t.pane), Some(21));
}

#[test]
fn a_team_is_one_row_in_the_tree_and_its_panes_are_left_out_of_agents() {
    // A second copy of builder, at work on another item: still the team's.
    let mut two = delivery();
    two["items"]["ask_9"] = json!({"state": "working", "at": 6000,
        "steps": [{"id": "ask_9", "agent": "builder", "pane": 3, "mark": "working"}]});
    two["agents"][1]["panes"] = json!([2, 3]);
    let (_tmp, mut app, _wire) = with_teams(vec![told(two)]);
    let el = app.render();
    let tree = layer(&el, "tree").unwrap();
    let rows: Vec<&str> = every(tree)
        .into_iter()
        .filter_map(|e| e.layer_name.as_deref())
        .filter(|l| l.starts_with("row team") || l.starts_with("team agent"))
        .collect();
    assert_eq!(rows, ["row team delivery"], "its lead, agents and coach are on its page");

    // Panes 1, 2 and 3 are the team's; pane 0's agent stays in AGENTS.
    assert!(layer(tree, "row agent antigravity fix login").is_some());
    assert!(layer(tree, "row agent codex").is_none());
    assert!(layer(tree, "row agent claude health endpoint").is_none());

    // The row opens the team's page, where each agent's pane is a click away.
    let open = layer(tree, "row team delivery").unwrap().action.clone().unwrap();
    assert_eq!(open, TeamAct::Show { project: root(), weave: "delivery".into() }.into());

    // While one of its panes is in front, the team's row is the one
    // highlighted; another agent's pane in front, it is not.
    let selected = |app: &WeftDesktopApp| {
        let el = app.render();
        style(layer(&el, "row team delivery").unwrap(), "background").is_some()
    };
    assert!(!selected(&app));
    app.dispatch(TeamAct::OpenPane { project: root(), pane: 3 });
    assert_eq!(app.active_tab().map(|t| t.pane), Some(3));
    assert!(selected(&app));
    app.dispatch(TeamAct::OpenPane { project: root(), pane: 0 });
    assert!(!selected(&app));

    // Its page open, the row is the only one highlighted: the agent whose
    // row was clicked last is behind it.
    app.dispatch(row_act(&app, "row agent antigravity fix login"));
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    assert!(selected(&app));
    let el = app.render();
    let agent = layer(&el, "row agent antigravity fix login").unwrap();
    assert!(style(agent, "background").is_none());
}

/// Two copies of one agent: each row opens its own pane, and a click beside
/// either name the file they share.
#[test]
fn each_of_many_opens_its_own_pane() {
    let mut view = delivery();
    view["team"]["steps"] = json!([{"agent": "builder", "after": [], "for_each": "bug"}]);
    view["agents"][0]["panes"] = json!([]);
    view["agents"][1]["panes"] = json!([1, 2]);
    view["cards"] = json!([]);
    view["items"]["ask_1"]["steps"] = json!([
        {"id": "a", "agent": "builder", "worker": 1, "state": "delivered", "pane": 1, "mark": "working"},
        {"id": "b", "agent": "builder", "worker": 2, "state": "delivered", "pane": 2, "mark": "working"}]);
    let (_tmp, mut app, _wire) = with_teams(vec![told(view)]);
    for (name, pane) in [("builder.1", 1), ("builder.2", 2)] {
        app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
        let el = app.render();
        let row = layer(&el, &format!("line {name}")).unwrap();
        let page =
            TeamAct::Agent { project: root(), weave: "delivery".into(), agent: "builder".into() };
        assert_eq!(row.action, Some(page.into()));
        app.dispatch(layer(row, &format!("pane of {name}")).unwrap().action.clone().unwrap());
        assert_eq!(app.active_tab().map(|t| t.pane), Some(pane));
        let el = app.render();
        assert!(
            layer(&el, &format!("tab delivery · {name}")).is_some(),
            "{:?}",
            layers(&el, &["tab "])
        );
    }
}

/// The last of a team's tabs closed leads to the page it was opened from, or
/// to its team; before that, to the team's next one.
#[test]
fn the_last_of_a_teams_tabs_closed_leads_to_the_team() {
    let shows = |app: &WeftDesktopApp| matches!(app.places.page(), Some(ActiveSheet::Team { weave, .. }) if weave == "delivery");
    let close = |app: &mut WeftDesktopApp| {
        let g = app.state.panes.focused_group;
        let tab = app.state.panes.groups[g].active_tab;
        app.dispatch(crate::action::PaneAct::CloseTab { group: g, tab });
    };
    // Opened from the team's page or not, with a tab of the person's own or none.
    for (from_page, own) in [(true, false), (false, false), (true, true), (false, true)] {
        let (_tmp, mut app, _wire) = with_teams(vec![delivery()]);
        app.state.panes.groups.clear();
        if own {
            app.dispatch(TeamAct::OpenPane { project: root(), pane: 3 });
        }
        if from_page {
            app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
        }
        for pane in [1, 2] {
            app.dispatch(TeamAct::OpenPane { project: root(), pane });
        }
        assert!(!shows(&app), "its agents are in front");
        close(&mut app);
        assert_eq!((app.active_tab().map(|t| t.pane), shows(&app)), (Some(1), false));
        close(&mut app);
        assert!(shows(&app), "from its page: {from_page}, own tab: {own}");
    }
    // One of the person's own beside it is not next while the team has a tab.
    let (_tmp, mut app, _wire) = with_teams(vec![delivery()]);
    app.state.panes.groups.clear();
    for pane in [1, 2, 3] {
        app.dispatch(TeamAct::OpenPane { project: root(), pane });
    }
    app.dispatch(TeamAct::OpenPane { project: root(), pane: 2 });
    close(&mut app);
    assert_eq!(app.active_tab().map(|t| t.pane), Some(1));
    // Ended by the team, not closed: the same.
    let (_tmp, mut app, _wire) = with_teams(vec![delivery()]);
    app.state.panes.groups.clear();
    app.dispatch(TeamAct::OpenPane { project: root(), pane: 2 });
    app.state.panes.groups.clear();
    app.settle_places();
    assert!(shows(&app));
}

fn row_act(app: &WeftDesktopApp, row: &str) -> crate::action::Action {
    layer(&app.render(), row).unwrap().action.clone().unwrap()
}

#[test]
fn a_drafts_page_offers_remove_and_continue_its_team_and_its_files() {
    let mut draft = research();
    (draft["draft"], draft["trial"]) = (json!(true), json!(false));
    draft["team"]["on"] = json!([{"every": "1d", "say": "Go."}]);
    draft["folder"] = json!(".fab7/weaves/research");
    draft["files"] = json!([{"file": "team.md"}, {"file": "agents/helper.md"}]);
    let (_tmp, mut app, mut wire) = with_teams(vec![delivery(), draft]);
    app.dispatch(TeamAct::Show { project: root(), weave: "research".into() });
    let el = app.render();
    assert_eq!(texts(layer(&el, "row team research").unwrap()), ["○", "research", "draft"]);
    let head = layer(&el, "team head").unwrap();
    assert_eq!(texts(head), ["research", "Answers", "○ draft", "Continue"]);
    assert!(["btn Stop", "btn Start", "btn Edit"].iter().all(|b| layer(head, b).is_none()));
    let page = layer(&el, "team").unwrap();
    assert!(layer(page, "team rows").is_some());
    assert!(["needs you", "offered", "work"].iter().all(|l| layer(page, l).is_none()));

    // FILES: each opens beside the page, and leaves with it.
    let files = layer(page, "files").unwrap();
    assert_eq!(texts(files), ["team.md", "›", "agents/helper.md", "›"]);
    let open = layer(files, "file agents/helper.md").unwrap().action.clone().unwrap();
    let Action::File(FileAct::Open { pane, file, .. }) = &open else { panic!("{open:?}") };
    assert_eq!((*pane, file.path.as_str()), (SHEET, ".fab7/weaves/research/agents/helper.md"));
    app.dispatch(open);
    // Where this machine has no viewer, it is in the machine's own app instead.
    let viewer = cfg!(target_os = "macos");
    assert_eq!(layer(&app.render(), "page with file").is_some(), viewer);
    assert_eq!(app.files.outside.len(), usize::from(!viewer));
    app.dispatch(TeamAct::Show { project: root(), weave: "research".into() });
    assert!(layer(&app.render(), "page with file").is_none());

    // Continue makes it on, in the session that made it or a new one.
    app.dispatch(TeamAct::Continue);
    let (id, verb) = weave_call(&mut wire);
    let WeaveVerb::Make { name, .. } = verb else { panic!("{verb:?}") };
    assert_eq!(name.as_deref(), Some("research"));
    wire.answer(id, json!({"pane": 7, "change": "research"}));
    pumped(&mut app, |a| a.places.page().is_none());

    // Delete asks first, then takes it away; once the daemon says so, its
    // page leaves.
    app.dispatch(TeamAct::Show { project: root(), weave: "research".into() });
    assert_eq!(layer(&app.render(), "btn Remove").unwrap().action, Some(TeamAct::Delete.into()));
    app.dispatch(TeamAct::Delete);
    let asked = layer(&app.render(), "Sure dialog").expect("asked first").all_text();
    assert!(asked.contains("Remove the draft"), "{asked}");
    app.dispatch(BarAct::Proceed);
    let (id, verb) = weave_call(&mut wire);
    assert_eq!(verb, WeaveVerb::Delete { folder: folder(), name: "research".into() });
    wire.answer(id, json!({"weave": "research", "deleted": true}));
    pumped(&mut app, |a| a.places.page().is_none());
    wire.event(Event::Weave { state: json!({"weave": "research", "gone": true}) });
    pumped(&mut app, |a| a.store.clients[0].weaves.len() == 1);
    assert!(layer(&app.render(), "row team research").is_none());
}

/// A saved team is deleted only once the person says so: Cancel leaves it,
/// Delete in the confirmation sends it.
#[test]
fn a_saved_team_is_deleted_only_once_the_person_says_so() {
    let (_tmp, mut app, mut wire) = with_teams(vec![research()]);
    app.dispatch(TeamAct::Show { project: root(), weave: "research".into() });
    wire.calls();
    app.dispatch(TeamAct::Delete);
    let asked = layer(&app.render(), "Sure dialog").expect("asked first").all_text();
    assert!(asked.contains(".fab7/weaves/research"), "{asked}");
    app.dispatch(BarAct::Cancel);
    assert!(layer(&app.render(), "Sure dialog").is_none());
    let sent = wire.calls().into_iter().filter(|(_, c)| matches!(c, Call::Weave { .. }));
    assert_eq!(sent.count(), 0, "nothing sent on Cancel");
    app.dispatch(TeamAct::Delete);
    let el = app.render();
    let sure = layer(&el, "Sure dialog").expect("asked again");
    assert_eq!(
        layer(sure, "btn Remove").and_then(|b| b.action.clone()),
        Some(BarAct::Proceed.into())
    );
    app.dispatch(BarAct::Proceed);
    let (_, verb) = weave_call(&mut wire);
    assert_eq!(verb, WeaveVerb::Delete { folder: folder(), name: "research".into() });
}

#[test]
fn a_draft_refused_its_delete_stays_and_says_why() {
    let mut draft = research();
    draft["draft"] = json!(true);
    let (_tmp, mut app, mut wire) = with_teams(vec![draft]);
    app.dispatch(TeamAct::Show { project: root(), weave: "research".into() });
    app.dispatch(TeamAct::Delete);
    app.dispatch(BarAct::Proceed);
    let (id, _) = weave_call(&mut wire);
    wire.refuse_as(
        id,
        "unknown_weave",
        "no .fab7/weaves/research/team.md in /a/long/path or above",
    );
    pumped(&mut app, |a| a.acts.working().next().is_none());
    assert_eq!(app.team_open(), Some((root(), "research".to_string())));
    // Said beside Delete, which is at rest again, until the person acts.
    let el = app.render();
    let refused = layer(&el, "refused").expect("the refusal beside its button");
    assert!(layer(refused, "btn Remove").unwrap().action.is_some());
    // A few words by its code, whole.
    let said = layer(refused, "refusal").unwrap();
    assert_eq!(said.all_text(), "✗ No such team");
    assert!(app.acts.failed.is_none(), "not in the bar too");
    app.dispatch(TeamAct::Earlier);
    assert!(layer(&app.render(), "refusal").is_none());
}

#[test]
fn change_opens_the_same_picker_on_the_team_and_its_panel_saves_what_changed() {
    let (_tmp, mut app, mut wire) = with_teams(vec![delivery()]);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    app.dispatch(TeamAct::Change);
    let el = app.render();
    let shown = texts(layer(&el, "make team").expect("the picker"));
    assert!(shown.contains(&"Edit delivery".to_string()), "{shown:?}");
    assert!(shown.contains(&weft_core::words::word("team.pick_agent_change").to_string()));
    let row = layer(&el, "row team delivery").unwrap();
    assert_eq!(style(row, "background"), Some(palette::SELECTED_BG), "the team stays open");
    // Cancel is the team's page again.
    app.dispatch(crate::action::SheetAct::Back);
    assert!(
        matches!(app.places.page(), Some(ActiveSheet::Team { weave, .. }) if weave == "delivery")
    );

    app.dispatch(TeamAct::Change);
    app.dispatch(TeamAct::Pick("claude".into()));
    app.dispatch(TeamAct::Make);
    let (id, verb) = weave_call(&mut wire);
    assert_eq!(
        verb,
        WeaveVerb::Make {
            folder: folder(),
            harness: "claude".into(),
            name: Some("delivery".into())
        }
    );
    wire.event(turn_of(12, "claude", None));
    wire.answer(id, json!({"pane": 12, "change": "delivery"}));
    pumped(&mut app, |a| a.active_tab().is_some_and(|t| t.pane == 12));
    let panel = app.render();
    let panel = layer(&panel, "making").unwrap();
    assert!(layer(panel, "btn Test").is_some() && layer(panel, "btn Save").is_some());
    assert!(layer(panel, "btn Cancel").is_none(), "no Cancel: closing the pane keeps the files");

    // Its team.md and the builder changed: FILES says so.
    let mut changing = delivery();
    changing["making"] = json!({"pane": 12, "kind": "change", "ready": true,
        "files": {"agents/builder.md": "changed", "team.md": "changed"}});
    wire.event(Event::Weave { state: told(changing) });
    pumped(&mut app, |a| a.store.clients[0].weaves[0].making.is_some());
    let el = app.render();
    let panel = layer(&el, "making").unwrap();
    let files: Vec<String> = every(panel)
        .into_iter()
        .filter(|e| e.layer_name.as_deref().is_some_and(|l| l.starts_with("file ")))
        .map(|e| texts(e).join(" "))
        .collect();
    assert_eq!(files, ["team.md changed", "agents/builder.md changed"]);
    assert_eq!(texts(layer(&el, "row team delivery").unwrap()).last().unwrap(), "■ 3");
    let mut quiet = delivery();
    (quiet["staged"], quiet["cards"]) = (json!([]), json!([]));
    quiet["making"] = json!({"pane": 12, "kind": "change", "ready": true, "files": {}});
    app.store.clients[0].weaves = vec![TeamView::read(&quiet)];
    let row = texts(layer(&app.render(), "row team delivery").unwrap());
    assert_eq!(row.last().unwrap(), "changing");

    app.dispatch(TeamAct::Save { project: root(), pane: 12 });
    let (id, verb) = weave_call(&mut wire);
    assert_eq!(verb, WeaveVerb::Apply { folder: folder(), pane: 12 });
    // A folder that does not read: its first problem is said.
    let problems =
        json!([{"file": "team.md", "line": 4, "check": "reads", "why": "bad", "fix": "mend it"}]);
    wire.refuse_as(id, "weave_unreadable", &problems.to_string());
    pumped(&mut app, |a| a.acts.working().next().is_none());
    let el = app.render();
    let refusal = layer(&el, "refusal").expect("said beside Save");
    assert_eq!(refusal.all_text(), "✗ team.md:4 bad");
    assert_eq!(app.team.made.len(), 1, "a refusal keeps the panel");
}

/// Each notification's place and title, a team's only.
fn team_notices(app: &WeftDesktopApp) -> Vec<(String, String)> {
    let teams = app.notices().into_iter().filter(|n| matches!(n.about, Notified::Team { .. }));
    teams.map(|n| (n.place, n.title)).collect()
}

#[test]
fn the_bell_lists_a_teams_cards_and_steps_until_each_is_closed_or_over() {
    let (_tmp, mut app, mut wire) = with_teams(vec![research(), delivery()]);
    let s = |p: &str, t: &str| (p.to_string(), t.to_string());
    // A change offered is no notification; each sits by its agent.
    assert_eq!(
        team_notices(&app),
        [
            s("delivery · lead", "Stopped and could not restart"),
            s("delivery · builder", "Send the next step?"),
            s("delivery · builder", "No news for 10 min"),
        ]
    );
    app.dispatch(WindowAct::ToggleNotices);
    let open =
        Notified::Team { project: root(), weave: "delivery".into(), id: "delivery/c-2".into() };
    let row = app.render().find_action(&WindowAct::OpenNotice(open.clone()).into()).cloned();
    assert_eq!(row.and_then(|r| r.layer_name), Some("notice delivery · builder".into()));
    app.dispatch(WindowAct::OpenNotice(open));
    assert!(!wire.calls().iter().any(|(_, c)| matches!(c, Call::Act { .. })), "only shown");
    assert_eq!(app.team_open(), Some((root(), "delivery".to_string())));
    assert_eq!(app.team.notice.as_deref(), Some("delivery/c-2"), "the page at its notice");
    assert!(app.dialogs.menu.is_none());

    // Closed, it stays on the team's page alone.
    let mut read = delivery();
    read["cards"][0]["read"] = true.into();
    app.store.clients[0].weaves = vec![TeamView::read(&research()), TeamView::read(&read)];
    assert_eq!(team_notices(&app).len(), 2);

    // A test round puts nothing in the bell.
    let mut team = delivery();
    (team["cards"], team["staged"]) = (json!([]), json!([]));
    let round = testing(team, delivery());
    app.store.clients[0].weaves = vec![TeamView::read(&round)];
    assert!(team_notices(&app).is_empty());
}

/// A work that ended by itself is told until its page is opened; one stopped,
/// a test round's, or one still going is not.
#[test]
fn the_bell_tells_of_a_work_that_ended_until_it_is_seen() {
    let mut view = ready();
    (view["cards"], view["staged"]) = (json!([]), json!([]));
    view["items"] = json!({
        "ask_2": {"state": "not_done", "title": "Prices", "at": 1000, "ready_at": 1700, "steps": []},
        "ask_3": {"state": "done", "title": "Poem", "at": 1500, "ready_at": 1800, "steps": []},
        "ask_4": {"state": "stopped", "title": "Song", "at": 1600, "stopped_at": 1900, "steps": []},
        "ask_5": {"state": "done", "title": "Try", "at": 1600, "ready_at": 1950, "trial": true, "steps": []},
        "ask_6": {"state": "working", "title": "Now", "at": 1960, "steps": []}});
    let (_tmp, mut app, mut wire) = with_teams(vec![told(view)]);
    let ended = |app: &WeftDesktopApp| -> Vec<(String, State)> {
        let works = app.notices().into_iter().filter(|n| matches!(n.about, Notified::Work { .. }));
        works.map(|n| (n.place, n.state)).collect()
    };
    let poem = ("delivery · Poem".to_string(), State::Done);
    let prices = ("delivery · Prices".to_string(), State::Failed);
    assert_eq!(ended(&app), [poem, prices.clone()]);

    // Its page opened from the bell or from the team: seen on every device.
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    app.dispatch(TeamAct::Work("ask_3".into()));
    assert_eq!(ended(&app), [prices]);
    let calls = wire.calls();
    let put = |c: &Call| matches!(c, Call::PutAway { notices } if notices[..] == [("work ask_3 1800".to_string(), 1800)]);
    assert!(calls.iter().any(|(_, c)| put(c)), "{calls:?}");
}

#[test]
fn a_closed_row_keeps_proceed_and_its_edge_goes_grey() {
    let mut view = delivery();
    view["cards"][0]["read"] = true.into();
    view["staged"][0]["read"] = true.into();
    let (_tmp, mut app, _wire) = with_teams(vec![view]);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    let el = app.render();
    let row = |id: &str| layer(&el, &format!("row {id}")).unwrap();
    let edge = |id: &str| {
        every(row(id)).into_iter().find_map(|e| style(e, "border-left")).unwrap().to_string()
    };
    assert_eq!(layers(row("delivery/c-2"), &["btn "]), ["btn Proceed"], "closed once");
    assert_eq!(layers(row("delivery/st-1"), &["btn "]), ["btn Proceed"]);
    assert_eq!(layers(row("delivery/c-3"), &["btn "]), ["btn Close", "btn Proceed"], "not closed");
    let grey = format!("2px solid {}", palette::LINE);
    assert_eq!((edge("delivery/c-2"), edge("delivery/st-1")), (grey.clone(), grey));
    assert_eq!(edge("delivery/c-3"), format!("2px solid {}", palette::AMBER_BORDER));
    // The bell counts only the unread one.
    assert_eq!(texts(layer(&el, "row team delivery").unwrap()).last().unwrap(), "■ 1");
}

/// A team whose run, health endpoint, is done; the team has a coach,
/// mid-round, with a change proposed and one made.
fn ready() -> Value {
    let mut view = delivery();
    view["items"]["ask_3"] = json!({"state": "ready", "said": "the endpoint answers", "at": 1500,
        "steps": [{"id": "ask_3", "agent": "builder", "state": "reported", "sent_at": 1500,
                   "reported_at": 1800}]});
    let coach = json!({"name": "coach", "role": "coach", "state": "idle", "panes": [],
        "execution": {"harness": "claude", "title": "Claude Code"}});
    view["agents"].as_array_mut().unwrap().push(coach);
    view["coach"] = json!({"pane": 9, "round": true, "at": null, "issues": [],
        "changes": [{"commit": "c1", "line": "builder reads the board first", "at": 500,
                     "undone": false, "before": {}, "after": {}}]});
    view["went_wrong"] = json!([]);
    told(view)
}

/// An Eval of the ready item, as the ledger has it, then a Seal on it.
fn judged(app: &mut WeftDesktopApp, sealed: Option<&str>) {
    let links = json!([{"rel": "seals", "id": "evl_9"}]);
    let of = json!({"basis": {"unit": "item:ask_3", "revision": "r1", "request": "q"}, "files": 2});
    let at = |m: u32| format!("2026-12-20T11:{m:02}:00.000Z");
    let mut events = vec![
        json!({"type": "eval.opened", "id": "evl_9", "time": at(1), "data": of}),
        json!({"type": "eval.completed", "id": "evl_9", "time": at(2), "links": [],
               "data": {"report": {"faults": 1, "cannot_settle": 0}}}),
    ];
    events.extend(sealed.map(|d| {
        json!({"type": "seal.created", "id": "sel_9", "time": at(3), "links": links,
               "actor": {"kind": "human", "id": "local-user"}, "data": {"disposition": d}})
    }));
    app.store.clients[0].work.record = weft_core::work::record(&events);
}

#[test]
fn a_done_run_says_what_came_of_it_and_a_click_opens_its_page() {
    let mut view = ready();
    let (_tmp, mut app, _wire) = with_teams(vec![view.clone()]);
    let count = |app: &WeftDesktopApp| {
        let el = app.render();
        texts(layer(&el, "row team delivery").unwrap()).last().unwrap().to_string()
    };
    assert_eq!(count(&app), "■ 3", "what needs the person; work done asks nothing");
    let asks = json!({"id": "a", "kind": "asks_you", "agent": "builder", "at": 1900});
    view["cards"].as_array_mut().unwrap().push(asks);
    app.store.clients[0].weaves = vec![TeamView::read(&told(view.clone()))];
    assert_eq!(count(&app), "■ 4", "and an agent of it that asks");
    view["cards"].as_array_mut().unwrap().last_mut().unwrap()["read"] = json!(true);
    app.store.clients[0].weaves = vec![TeamView::read(&told(view))];
    assert_eq!(count(&app), "■ 3", "until the person read it");
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    let row = |app: &WeftDesktopApp| {
        let el = app.render();
        let row = layer(&el, "work health endpoint").expect("its work row");
        assert!(layers(row, &["btn "]).is_empty(), "its Eval is on its page");
        let open = row.action.clone().expect("a click opens it");
        assert_eq!(open, TeamAct::Work("ask_3".into()).into());
        texts(row).join("")
    };
    assert!(row(&app).contains("✓ done"), "{}", row(&app));
    judged(&mut app, None);
    assert!(row(&app).contains("1 found · "), "{}", row(&app));
    judged(&mut app, Some("rejected"));
    assert!(row(&app).contains("rejected · 1 found · "), "{}", row(&app));
    assert!(layer(&app.render(), "row evl_9").is_none(), "what it found asks nothing here");
}

/// Of its work the page shows what is open and the newest three that are
/// over; the rest open in place.
#[test]
fn older_work_opens_in_place() {
    let mut view = ready();
    for n in 1..=4 {
        view["items"][format!("old_{n}")] =
            json!({"state": "ready", "title": format!("Old {n}"), "at": n, "steps": []});
    }
    let (_tmp, mut app, _wire) = with_teams(vec![told(view)]);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    let el = app.render();
    let work = layer(&el, "work").unwrap();
    assert_eq!(layers(work, &["work Old"]), ["work Old 4", "work Old 3"]);
    let earlier = layer(work, "earlier work").unwrap();
    assert_eq!(texts(earlier), ["2 earlier ›"]);
    app.dispatch(earlier.action.clone().unwrap());
    let el = app.render();
    let work = layer(&el, "work").unwrap();
    assert_eq!(layers(work, &["work Old"]).len(), 4);
    assert!(layer(work, "earlier work").is_none());
}

/// An agent's page: how it stands, what runs it, and its file, read only.
#[test]
fn an_agent_of_the_team_opens_with_its_file() {
    let mut view = ready();
    view["agents"][1]["body"] = json!("You fix the bugs.\n\n## How you work\n\nRun the tests.");
    let (_tmp, mut app, _wire) = with_teams(vec![told(view)]);
    let agent = |agent: &str| TeamAct::Agent {
        project: root(),
        weave: "delivery".into(),
        agent: agent.into(),
    };
    app.dispatch(agent("builder"));
    let el = app.render();
    let page = layer(&el, "sheet TeamAgent").expect("its page");
    let said = texts(page);
    for line in ["builder", "delivery · Claude Code", "AGENTS/BUILDER.MD", "Run the tests."] {
        assert!(said.iter().any(|t| t == line), "{line}: {said:?}");
    }
    assert_eq!(layers(page, &["btn "]), ["btn Close"], "changed with Change alone");
    app.dispatch(layer(page, "btn Close").unwrap().action.clone().unwrap());
    assert!(matches!(app.places.page(), Some(ActiveSheet::Team { .. })));

    // Taken out of the team while its page is open.
    app.dispatch(agent("scout"));
    assert!(layer(&app.render(), "sheet TeamAgent").is_some());
}

/// A step whose agent's pane is gone opens its session, read only, also
/// when it stands in no list of the person's.
#[test]
fn a_steps_ended_session_opens_though_it_is_in_no_list() {
    let mut view = ready();
    view["items"]["ask_3"] = json!({"state": "ready", "title": "Poem", "at": 1500,
        "ready_at": 1800, "said": "Written.",
        "steps": [{"id": "s1", "agent": "poet", "state": "reported", "reply": "Written.",
                   "sent_at": 1500, "reported_at": 1800,
                   "session": {"harness": "antigravity", "session": "78342b7f"}}]});
    let (_tmp, mut app, mut wire) = with_teams(vec![told(view)]);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    app.dispatch(TeamAct::Work("ask_3".into()));
    let el = app.render();
    let step = layer(&el, "step poet").unwrap().action.clone().expect("it opens");
    app.dispatch(step);
    assert_eq!(
        app.places.page(),
        Some(&ActiveSheet::SessionDetail {
            project: root(),
            session: "antigravity/78342b7f".into()
        })
    );
    let calls = wire.calls();
    let read =
        |(_, c): &(u64, Call)| matches!(c, Call::Read { what, .. } if what == "conversation");
    assert!(calls.iter().any(read), "{calls:?}");
    // Its foot names its team, and nothing resumes it here.
    let el = app.render();
    let foot = layer(&el, "resume foot").expect("a foot").all_text();
    assert_eq!(foot, "A step of delivery: only its team carries it on.");
    assert!(layer(&el, "btn Resume").is_none());
    // And back to the work it was opened from.
    assert!(texts(&el).iter().any(|t| t == "‹ Poem"), "{:?}", texts(&el));
    app.dispatch(crate::action::SheetAct::Back);
    assert!(
        matches!(app.places.page(), Some(ActiveSheet::TeamWork { .. })),
        "{:?}",
        app.places.page()
    );
}

/// Eval reads changed files: work done that changed none says so, and its
/// Eval is off; work whose count is not known yet keeps it on.
#[test]
fn work_that_changed_no_file_has_nothing_for_an_eval() {
    for (files, on) in [(json!(0), false), (json!(2), true), (json!(null), true)] {
        let mut view = ready();
        view["items"]["ask_3"] = json!({"state": "ready", "title": "Water?", "at": 1500,
            "ready_at": 1800, "said": "Water.", "files": files,
            "steps": [{"id": "s1", "agent": "gardener", "state": "reported", "reply": "Water.",
                       "sent_at": 1500, "reported_at": 1800}]});
        let (_tmp, mut app, _wire) = with_teams(vec![told(view)]);
        app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
        app.dispatch(TeamAct::Work("ask_3".into()));
        let el = app.render();
        let page = layer(&el, "sheet TeamWork").expect("its page");
        let fact = texts(layer(page, "fact eval.eval").unwrap());
        let said = if on { "none yet" } else { "no file changed" };
        assert!(fact.iter().any(|t| t == said), "{files}: {fact:?}");
        assert_eq!(layer(page, "btn Eval").unwrap().action.is_some(), on, "{files}");
    }
}

/// An Eval nothing was read in found nothing out: the work may be read again.
#[test]
fn work_whose_eval_failed_offers_an_eval_again() {
    let of = json!({"basis": {"unit": "item:ask_3", "revision": "r1", "request": "q"}, "files": 2});
    let report = json!({"report": {"faults": 1, "cannot_settle": 0}});
    for (end, data, on) in [
        ("eval.failed", json!({"reader": "claude", "why": "refused"}), true),
        ("eval.completed", report, false),
    ] {
        let (_tmp, mut app, _wire) = with_teams(vec![ready()]);
        app.store.clients[0].work.record = weft_core::work::record(&[
            json!({"type": "eval.opened", "id": "evl_9", "time": "2026-12-20T11:01:00.000Z",
                   "data": of}),
            json!({"type": end, "id": "evl_9", "time": "2026-12-20T11:02:00.000Z", "links": [],
                   "data": data}),
        ]);
        app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
        app.dispatch(TeamAct::Work("ask_3".into()));
        let el = app.render();
        let page = layer(&el, "sheet TeamWork").expect("its page");
        assert_eq!(layer(page, "btn Eval").unwrap().action.is_some(), on, "{end}");
    }
}

/// The daemon's own name for an item is what its row and its page say.
#[test]
fn one_piece_of_work_says_who_did_what_and_is_read_and_decided_on_its_own_page() {
    let mut view = ready();
    view["items"]["ask_3"] = json!({"state": "ready", "title": "Answer on /health", "at": 1500,
        "steps": [
            {"id": "s1", "agent": "builder", "state": "reported", "reply": "The endpoint answers.",
             "pane": 2, "sent_at": 1500, "reported_at": 1800},
            {"id": "s3", "tried": [["s2", null]], "agent": "checker", "state": "reported",
             "failed_at": [1900], "reply": "It holds.", "reported_at": 2000,
             "session": {"harness": "codex", "session": "a-9"}}]});
    let (_tmp, mut app, mut wire) = with_teams(vec![told(view)]);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    app.dispatch(TeamAct::Work("ask_3".into()));
    let el = app.render();
    let page = layer(&el, "sheet TeamWork").expect("its page");
    let said = texts(page);
    for line in ["Answer on /health", "✓", "done", "2 of 2 steps done", "BUILDER", "none yet"] {
        assert!(said.iter().any(|t| t == line), "{line}: {said:?}");
    }
    let checker = texts(layer(page, "step checker").unwrap());
    assert!(checker.iter().any(|t| t == "It holds."), "{checker:?}");
    assert!(checker.iter().any(|t| t.starts_with("Try 1 stopped before finishing")), "{checker:?}");
    let opens = |name: &str| layer(page, name).unwrap().action.clone().unwrap();
    assert_eq!(
        opens("step builder"),
        crate::action::SheetAct::OpenAgent(Box::new(
            TeamAct::OpenPane { project: root(), pane: 2 }.into()
        ))
        .into()
    );
    assert_eq!(
        opens("step checker"),
        crate::action::SheetAct::OpenAgent(Box::new(
            crate::action::TreeAct::SelectAgent {
                project: root(),
                session: "codex/a-9".into(),
                pane: None
            }
            .into()
        ))
        .into(),
        "an agent whose pane closed is read as the session it was"
    );
    // A step's agent keeps the way back to its work, until another is opened.
    app.dispatch(opens("step builder"));
    let back = layer(&app.render(), "pane back").expect("a way back").clone();
    assert_eq!(back.all_text(), "‹ Answer on /health");
    app.dispatch(back.action.unwrap());
    assert!(matches!(app.places.page(), Some(ActiveSheet::TeamWork { .. })));
    let el = app.render();
    let page = layer(&el, "sheet TeamWork").unwrap();
    app.dispatch(layer(page, "step builder").unwrap().action.clone().unwrap());
    assert_eq!(app.places.depth(), 3, "the team, its work, and the agent");
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    assert_eq!(app.places.depth(), 1, "from the list, a team starts again");
    app.dispatch(TeamAct::Work("ask_3".into()));
    let el = app.render();
    let page = layer(&el, "sheet TeamWork").unwrap();
    assert_eq!(layers(page, &["btn "]), ["btn Close", "btn Eval"]);
    let row = every(layer(&el, "row team delivery").unwrap());
    assert!(row.iter().any(|e| style(e, "background") == Some(palette::SELECTED_BG)), "its team");

    // The Eval is of this item, and only the person asks it.
    app.dispatch(TeamAct::Eval("ask_3".into()));
    let (_, call) = wire.call();
    assert!(
        matches!(&call, Call::Read { what, unit, .. } if what == "review" && unit == "item:ask_3"),
        "{call:?}"
    );
    app.dispatch(crate::action::BarAct::Cancel);
    // Proceeded, its page opens over the work, the way back named.
    app.places.push(ActiveSheet::EvalOpening {
        project: root(),
        unit: "item:ask_3".into(),
        title: "Answer on /health".into(),
    });
    let el = app.render();
    assert_eq!(layer(&el, "eval crumb").unwrap().all_text(), "‹ Answer on /health");
    app.dispatch(crate::action::SheetAct::Back);
    assert!(matches!(app.places.page(), Some(ActiveSheet::TeamWork { .. })), "back to the work");

    // While it reads, the running sign, which takes no second click.
    let of = json!({"basis": {"unit": "item:ask_3", "revision": "r1", "request": "q"}, "files": 2});
    let opened = json!({"type": "eval.opened", "id": "evl_9", "time": "2026-12-20T11:01:00.000Z",
                        "data": of});
    app.store.clients[0].work.record = weft_core::work::record(&[opened]);
    let el = app.render();
    let running = layer(&el, "btn Eval").unwrap();
    assert!(
        running.action.is_none() && running.all_text().starts_with('●'),
        "{}",
        running.all_text()
    );

    // Read: what it found opens it, where the Seal is. One Eval for each
    // result: Eval is off until its team reworks it.
    judged(&mut app, None);
    let el = app.render();
    let page = layer(&el, "sheet TeamWork").unwrap();
    assert_eq!(layers(page, &["btn "]), ["btn Close", "btn Eval"]);
    assert!(layer(page, "btn Eval").unwrap().action.is_none(), "read once");
    let found = layer(page, "fact eval.eval").unwrap();
    assert!(texts(found).contains(&"1 found ›".to_string()), "{:?}", texts(found));
    app.dispatch(found.action.clone().unwrap());
    assert!(
        matches!(app.places.page(), Some(ActiveSheet::EvalView { eval, .. }) if eval == "evl_9")
    );
    app.dispatch(crate::action::SheetAct::Back);
    assert!(matches!(app.places.page(), Some(ActiveSheet::TeamWork { .. })), "back to the work");

    judged(&mut app, Some("rejected"));
    let el = app.render();
    let page = layer(&el, "sheet TeamWork").unwrap();
    assert!(layer(page, "btn Eval").unwrap().action.is_none(), "decided once");
    let decided = texts(layer(page, "fact eval.seal").unwrap());
    assert!(decided[1].starts_with("rejected"), "{decided:?}");

    // Its team worked on it since: this result is not read yet, and the
    // one before says how it went.
    let mut view = ready();
    view["items"]["ask_3"]["ready_at"] = json!(4_000_000_000_000_i64);
    view["items"]["ask_3"]["said"] = json!("the endpoint answers in time now");
    app.store.clients[0].weaves = vec![TeamView::read(&told(view.clone()))];
    let el = app.render();
    let page = layer(&el, "sheet TeamWork").unwrap();
    assert!(texts(page).contains(&"RESULT".to_string()));
    assert!(texts(layer(page, "result").unwrap())[1].starts_with("the endpoint answers in time"));
    let before = layer(page, "earlier result").unwrap();
    let said = texts(before).join("");
    assert!(said.contains("rejected · ") && said.contains("1 found"), "{said}");
    assert!(before.action.is_some(), "it opens that Eval");
    assert!(layer(page, "fact eval.seal").is_none());
    assert!(layer(page, "btn Eval").unwrap().action.is_some());

    // Given up on: why, and nothing to read.
    view["items"]["ask_3"]["state"] = json!("not_done");
    app.store.clients[0].weaves = vec![TeamView::read(&told(view))];
    let el = app.render();
    let page = layer(&el, "sheet TeamWork").unwrap();
    assert!(texts(page).contains(&"WHY IT IS NOT DONE".to_string()), "{:?}", texts(page));
    assert_eq!(layers(page, &["btn "]), ["btn Close"]);
}

#[test]
fn a_held_team_s_work_offers_resume_and_nothing_else() {
    let mut view = ready();
    view["held"] = true.into();
    view["cards"] = json!([]);
    view["items"]["ask_1"]["steps"][0]["state"] = "failed".into();
    view["items"]["ask_1"]["steps"][0]["cause"] = "API error 529".into();
    let (_tmp, mut app, mut wire) = with_teams(vec![told(view)]);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    app.dispatch(TeamAct::Work("ask_1".into()));
    let el = app.render();
    let page = layer(&el, "sheet TeamWork").unwrap();
    assert!(texts(page).iter().any(|t| t.contains("failed, API error 529")), "{:?}", texts(page));
    assert_eq!(layers(page, &["btn "]), ["btn Close", "btn Resume"]);
    assert_eq!(texts(layer(page, "stands").unwrap()), ["■", "held"], "the row says how many ask");
    app.dispatch(TeamAct::Resume);
    assert_eq!(act_call(&mut wire), ("weave.resume".into(), Some("delivery".into()), None));
}

#[test]
fn coach_opens_its_screen_starts_a_round_and_answers_its_proposal_and_changes() {
    let (_tmp, mut app, mut wire) = with_teams(vec![ready()]);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    let head = layers(layer(&app.render(), "team head").unwrap(), &["btn "])
        .into_iter()
        .map(str::to_string)
        .collect::<Vec<_>>();
    // Its lead gone, the run waits for the person: Stop ends it.
    assert_eq!(head, ["btn Coach", "btn Settings", "btn Remove", "btn Edit", "btn Stop"]);
    app.dispatch(TeamAct::Coach);
    assert_eq!(act_call(&mut wire), ("weave.coach".into(), Some("delivery".into()), None));
    assert!(matches!(app.places.page(), Some(ActiveSheet::Coach { .. })));
    // Its pane in front, so what the person types goes to it.
    assert_eq!(app.active_tab().map(|t| t.pane), Some(9));
    let el = app.render();
    let row = every(layer(&el, "row team delivery").unwrap());
    assert!(row.iter().any(|e| style(e, "background") == Some(palette::SELECTED_BG)), "its team");
    let coach = layer(&el, "coach").unwrap();
    assert!(layer(coach, "terminal").is_some());
    assert!(texts(coach).contains(&"● proposing".to_string()), "a change waits for Save");
    assert!(layer(&el, "team agent delivery coach").is_none(), "the coach is on its team's page");
    assert!(texts(coach).contains(&"delivery · Coach".to_string()), "{:?}", texts(coach));
    assert!(layer(coach, "coach back").is_none(), "no link back");

    app.dispatch(TeamAct::Undo("c1".into()));
    assert_eq!(act_call(&mut wire), ("weave.undo".into(), Some("c1".into()), None));
    app.dispatch(TeamAct::SaveProposal("delivery/c-4".into()));
    // Saved, as the daemon answers; till then, Save waits.
    let (id, Call::Act { act, .. }) = wire.call() else { panic!("no act") };
    assert_eq!(act, "weave.accept");
    assert!(
        app.acts.working().any(|a| a.action == TeamAct::SaveProposal("delivery/c-4".into()).into())
    );
    wire.answer(id, json!({}));
    pumped(&mut app, |a| {
        a.acts.working().all(|a| a.action != TeamAct::SaveProposal("delivery/c-4".into()).into())
    });
    app.dispatch(TeamAct::DropProposal("delivery/c-4".into()));
    assert!(layer(&app.render(), "Sure dialog").is_some(), "Drop asks first");
    app.dispatch(BarAct::Proceed);
    let (id, Call::Act { act, unit, .. }) = wire.call() else { panic!("no act") };
    assert_eq!((act.as_str(), unit.as_deref()), ("weave.drop_proposal", Some("delivery/c-4")));
    assert!(layer(&app.render(), "btn Drop").unwrap().action.is_none(), "it waits for its answer");
    wire.answer(id, json!({}));
    pumped(&mut app, |a| layer(&a.render(), "btn Drop").unwrap().action.is_some());
    let el = app.render();
    let proposed = layer(&el, "proposed").unwrap();
    assert_eq!(layers(proposed, &["btn "]), ["btn Drop", "btn Test", "btn Save"]);
    let test = layer(proposed, "btn Test").unwrap();
    assert_eq!(test.text.as_deref(), Some("Test"));
    app.dispatch(test.action.clone().unwrap());
    assert_eq!(
        act_call(&mut wire),
        ("weave.test_proposal".into(), Some("delivery/c-4".into()), None)
    );

    // Its test round at work: Testing, faint, does nothing; Drop and Save
    // still answer it.
    let mut view = ready();
    view["cards"][2]["testing"] = true.into();
    wire.event(Event::Weave { state: testing(view, delivery()) });
    pumped(&mut app, |a| {
        a.store.clients[0].weaves.iter().any(|w| w.cards.get(2).is_some_and(|c| c.testing))
    });
    let el = app.render();
    let proposed = layer(&el, "proposed").unwrap();
    let test = layer(proposed, "btn Test").unwrap();
    assert_eq!(test.text.as_deref(), Some("Testing"));
    assert!(test.action.is_none() && style(test, "opacity") == Some("0.45"));
    assert!(layer(proposed, "btn Drop").unwrap().action.is_some());
    assert!(layer(proposed, "btn Save").unwrap().action.is_some());

    // Close, as every sheet, is the team's page.
    let close = layer(layer(&el, "coach").unwrap(), "btn Close").expect("its Close");
    app.dispatch(close.action.clone().unwrap());
    assert!(matches!(app.places.page(), Some(ActiveSheet::Team { .. })));
}

/// What the coach's page lists opens: each time a kind of thing went wrong,
/// each with its work, and what a change does to the team's files.
#[test]
fn what_the_coach_lists_opens_on_its_own_page() {
    let mut view = ready();
    let edits = json!([{"file": "agents/builder.md",
                        "lines": [[" ", "## How you work"], ["-", "Build it."], ["+", "Read the board first."]]}]);
    view["cards"][2]["edits"] = edits.clone();
    view["coach"]["changes"][0]["edits"] = edits;
    view["went_wrong"] = json!([{"kind": "send_back", "cases": [
        {"item": "ask_1", "agent": "builder", "by": "checker", "at": 900, "text": "No test covers it"},
        {"item": "ask_3", "agent": "builder", "by": "checker", "at": 1700, "text": "It times out"}]}]);
    let (_tmp, mut app, _wire) = with_teams(vec![view]);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    app.dispatch(TeamAct::Coach);

    let el = app.render();
    app.dispatch(layer(&el, "wrong checker sent back").unwrap().action.clone().unwrap());
    let el = app.render();
    let page = layer(&el, "sheet CoachWrong").expect("each time it happened");
    assert_eq!(texts(layer(page, "stands").unwrap()), ["2 times"]);
    let said = texts(page);
    let at = |line: &str| said.iter().position(|t| t == line).unwrap_or_else(|| panic!("{said:?}"));
    assert!(at("It times out") < at("No test covers it"), "newest first");
    assert_eq!(layer(page, "case").unwrap().action, Some(TeamAct::Work("ask_3".into()).into()));
    app.dispatch(layer(page, "btn Close").unwrap().action.clone().unwrap());
    assert!(matches!(app.places.page(), Some(ActiveSheet::Coach { .. })), "back to the coach");

    let el = app.render();
    app.dispatch(layer(&el, "proposed").unwrap().action.clone().unwrap());
    let el = app.render();
    let page = layer(&el, "sheet CoachChange").expect("what it changes");
    assert_eq!(texts(layer(page, "stands").unwrap()), ["●", "proposed"]);
    assert_eq!(layers(page, &["btn "]), ["btn Close", "btn Drop", "btn Test", "btn Save"]);
    assert_eq!(
        texts(layer(page, "edit agents/builder.md").unwrap()),
        ["  ## How you work", "- Build it.", "+ Read the board first."]
    );

    app.dispatch(crate::action::SheetAct::Back);
    let el = app.render();
    let made = layer(&el, "change builder reads the board first").unwrap();
    app.dispatch(made.action.clone().unwrap());
    let el = app.render();
    let page = layer(&el, "sheet CoachChange").unwrap();
    assert_eq!(layers(page, &["btn "]), ["btn Close", "btn Undo"]);
}

/// Its coach is an agent like any other: the same conversation and message
/// field on its page, with no Eval of its own.
#[test]
fn the_coach_is_talked_to_on_its_page_as_any_agent_is() {
    let (_tmp, mut app, mut wire) = with_teams(vec![ready()]);
    let state = json!({"pane": 9, "harness": "claude", "folder": "/work/weft", "session": "s9",
                       "runs": "headless", "turn": false, "model": "opus", "unit": "session:s9",
                       "eval": {"is": "nothing"}});
    wire.event(Event::Session { state });
    pumped(&mut app, |a| a.store.clients[0].agent(9).is_some());
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    app.dispatch(TeamAct::Coach);
    let el = app.render();
    let coach = layer(&el, "coach").unwrap();
    assert!(layer(coach, "pane conversation").is_some() && layer(coach, "terminal").is_none());
    assert!(layer(coach, "eval line").is_none(), "an Eval reads the team's work, not its coach");
    assert_eq!(app.typing.focus, crate::action::Focus::Message);

    let field = format!("{:?}", app.render().find_layer("composer").unwrap());
    assert!(field.contains("Message delivery · coach…"));
    wire.calls();
    app.message_field().type_text("why that one?");
    app.dispatch(crate::action::PaneAct::SendMessage);
    let sent = wire.calls().into_iter().any(|(_, c)| {
        matches!(c, Call::Session { pane: 9, verb: weft_proto::SessionVerb::Prompt { text, .. } } if text == "why that one?")
    });
    assert!(sent);
}

/// An agent of a team whose app asks is one notification, under its team, as
/// its row counts it: its pane's turn waits for the person.
#[test]
fn the_bell_counts_what_a_teams_row_counts() {
    let mut view = delivery();
    let asks = json!({"id": "a", "kind": "asks_you", "agent": "builder", "at": 1900});
    view["cards"].as_array_mut().unwrap().push(asks);
    let (_tmp, mut app, mut wire) = with_teams(vec![view]);
    let of_team = |app: &WeftDesktopApp| {
        app.notices().iter().filter(|n| n.place.starts_with("delivery")).count()
    };
    assert_eq!(of_team(&app), 3, "its agent's app not asking yet");
    wire.event(turn_of(2, "claude", Some(weft_core::turns::Turn::Waiting)));
    pumped(&mut app, |a| a.store.clients[0].agent(2).is_some());
    let el = app.render();
    let row = texts(layer(&el, "row team delivery").unwrap()).last().unwrap().to_string();
    assert_eq!(format!("■ {}", of_team(&app)), row);
}

/// A team saved for 07:00 each day, nothing of it at work.
fn plants(next: i64) -> Value {
    told(json!({
        "weave": "plants", "running": true, "trial": false, "making": null,
        "folder": ".fab7/weaves/plants",
        "team": {"name": "plants", "does": "Says whether the plants need water",
                 "on": [{"at": "07:00", "days": [], "zone": null, "say": "s", "next": next}]},
        "agents": [{"name": "gardener", "role": "lead", "state": "idle", "panes": [],
                    "file": "agents/gardener.md",
                    "execution": {"harness": "claude", "title": "Claude Code"}}],
        "items": {}, "staged": [], "cards": [], "problems": []
    }))
}

#[test]
fn a_saved_team_waits_ready_for_its_next_run_and_start_makes_one() {
    let next = crate::tree_view::now_millis() + 60 * 60 * 1000;
    let (_tmp, mut app, mut wire) = with_teams(vec![plants(next)]);
    app.dispatch(TeamAct::Show { project: root(), weave: "plants".into() });
    let el = app.render();
    let head = layer(&el, "team head").unwrap();
    assert_eq!(layers(head, &["btn "]), ["btn Settings", "btn Remove", "btn Edit", "btn Start"]);
    let standing = texts(head).into_iter().find(|t| t.starts_with('○')).unwrap();
    assert!(standing.starts_with("○ ready · next "), "{standing}");
    // The tree says when it runs next, not that it is ready.
    let row = texts(layer(&el, "row team plants").unwrap());
    let zone = app.store.clients[0].zone;
    assert_eq!(row.last().unwrap(), &crate::tree_view::clock(next, zone));
    assert_eq!(texts(layer(&el, "starts").unwrap()), ["every day at 07:00", "or Start"]);

    app.dispatch(TeamAct::Start);
    let (_, verb) = weave_call(&mut wire);
    assert_eq!(verb, WeaveVerb::Run { folder: folder(), name: "plants".into() });
    // It waits for Weft: no second press, and nothing changes yet.
    let el = app.render();
    let run = layer(&el, "btn Start").unwrap();
    assert!(run.action.is_none(), "one press");
    assert!(layer(run, "busy bar").is_none(), "nothing flickers at first");
}

#[test]
fn a_draft_says_when_its_first_run_comes_once_it_is_saved() {
    let mut draft = plants(0);
    (draft["draft"], draft["running"]) = (json!(true), json!(false));
    let (_tmp, mut app, _wire) = with_teams(vec![draft]);
    app.dispatch(TeamAct::Show { project: root(), weave: "plants".into() });
    let el = app.render();
    assert_eq!(
        texts(layer(&el, "starts").unwrap()),
        ["every day at 07:00", "first run at 07:00 once saved"]
    );
    let head = layer(&el, "team head").unwrap();
    assert_eq!(layers(head, &["btn "]), ["btn Remove", "btn Continue"]);
}

/// `btn` on the page in front: whether it can be pressed.
fn presses(app: &WeftDesktopApp, btn: &str) -> bool {
    layer(&app.render(), btn).unwrap_or_else(|| panic!("no {btn}")).action.is_some()
}

#[test]
fn an_act_on_one_team_leaves_the_same_act_on_another_free() {
    let mut other = research();
    other["weave"] = json!("garden");
    let (_tmp, mut app, mut wire) = with_teams(vec![research(), other]);
    let show = |weave: &str| TeamAct::Show { project: root(), weave: weave.into() };
    app.dispatch(show("research"));
    app.dispatch(TeamAct::Start);
    app.dispatch(TeamAct::Delete);
    app.dispatch(BarAct::Proceed);
    let (run, _) = weave_call(&mut wire);
    assert!(!presses(&app, "btn Start") && !presses(&app, "btn Remove"), "its own wait");

    app.dispatch(show("garden"));
    assert!(presses(&app, "btn Start") && presses(&app, "btn Remove"), "another team's do not");
    app.dispatch(TeamAct::Start);
    let (_, verb) = weave_call(&mut wire);
    let (_, verb) = match verb {
        WeaveVerb::Delete { .. } => weave_call(&mut wire),
        verb => (0, verb),
    };
    assert_eq!(verb, WeaveVerb::Run { folder: folder(), name: "garden".into() });

    // One refused is said on its own page only.
    wire.refuse_as(run, "held", "held");
    app.dispatch(show("research"));
    pumped(&mut app, |a| layer(&a.render(), "refusal").is_some());
    app.dispatch(show("garden"));
    assert!(layer(&app.render(), "refusal").is_none());
}

/// The connection drops while Start works: the app sends nothing twice. It
/// asks what became of it once Weft is there again, and says when that is not
/// known.
#[test]
fn an_act_the_connection_dropped_under_is_asked_after_and_never_sent_again() {
    let (_tmp, mut app, mut wire) = with_teams(vec![research()]);
    app.dispatch(TeamAct::Show { project: root(), weave: "research".into() });
    wire.calls();
    let drop_and_return = |app: &mut WeftDesktopApp, wire: Wire| {
        wire.hang_up();
        pumped(app, |a| !a.store.clients[0].is_connected());
        assert!(!presses(app, "btn Start"), "it waits on");
        let mut back = ProjectClient::disconnected(root(), "p");
        let wire = Wire::on(&mut back);
        back.weaves = std::mem::take(&mut app.store.clients[0].weaves);
        app.integrate_connected_client(back);
        wire
    };
    app.dispatch(TeamAct::Start);
    let sent = wire.act_id();
    app.dispatch(TeamAct::Start);
    let mut wire = drop_and_return(&mut app, wire);
    let asked: Vec<_> =
        wire.calls().into_iter().filter(|(_, c)| c.changes() || became(c)).collect();
    let [(id, Call::Became { act })] = &asked[..] else { panic!("{asked:?}") };
    assert_eq!(act, &sent, "asked after, and nothing sent again");
    assert!(!presses(&app, "btn Start"));
    wire.answer(*id, json!({"weave": "research", "run": true}));
    pumped(&mut app, |a| a.acts.is_empty());
    assert!(presses(&app, "btn Start"), "done: at rest");

    app.dispatch(TeamAct::Start);
    let mut wire = drop_and_return(&mut app, wire);
    let id = wire.calls().into_iter().find(|(_, c)| became(c)).expect("asked after").0;
    wire.refuse_as(id, "unknown_act_id", "this Weft knows no act");
    pumped(&mut app, |a| a.acts.working().next().is_none());
    let el = app.render();
    assert_eq!(
        texts(layer(&el, "not known").expect("said over the page")),
        [
            "?",
            "Start · not known if it was done",
            "The connection dropped before Weft answered. Check before you press it again."
        ]
    );
    assert!(presses(&app, "btn Start"), "the person may");
    app.dispatch(crate::action::SheetAct::NotKnownSeen);
    assert!(layer(&app.render(), "not known").is_none());
}

fn became(c: &Call) -> bool {
    matches!(c, Call::Became { .. })
}

/// An answer that comes late opens nothing over where the person went: the
/// agent it started waits behind in a tab, and a deleted team leaves the way
/// back.
#[test]
fn a_late_answer_does_not_move_a_person_who_went_elsewhere() {
    use crate::action::{SheetAct, WindowAct};
    let (_tmp, mut app, mut wire) = with_teams(vec![told(ready())]);
    app.dispatch(TeamAct::OpenPane { project: root(), pane: 1 });
    app.dispatch(TeamAct::New(root()));
    app.dispatch(TeamAct::Make);
    let (id, _) = weave_call(&mut wire);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    let front = app.active_tab();
    wire.event(turn_of(10, "claude", None));
    wire.answer(id, json!({"pane": 10, "change": null}));
    let tab = |a: &WeftDesktopApp| {
        a.state.panes.groups.iter().any(|g| g.tabs.iter().any(|t| t.pane == 10))
    };
    pumped(&mut app, tab);
    assert!(matches!(app.places.page(), Some(ActiveSheet::Team { .. })), "still on the team");
    assert_eq!(app.active_tab(), front);

    app.dispatch(TeamAct::Settings);
    app.dispatch(TeamAct::Delete);
    app.dispatch(BarAct::Proceed);
    let (id, verb) = weave_call(&mut wire);
    assert!(matches!(verb, WeaveVerb::Delete { .. }), "{verb:?}");
    app.dispatch(WindowAct::OpenUpdates);
    wire.answer(id, json!({}));
    pumped(&mut app, |a| a.places.depth() == 1);
    assert_eq!(app.places.page(), Some(&ActiveSheet::Updates), "not moved");
    app.dispatch(SheetAct::Back);
    assert_eq!(app.places.page(), None, "its pages went with it");
}

/// A team deleted on another device: its open page says so, and Back passes
/// what of it is under another page.
#[test]
fn a_team_deleted_elsewhere_is_said_on_its_page_and_passed_by_back() {
    let (_tmp, mut app, mut wire) = with_teams(vec![told(ready())]);
    app.store.clients[0].opened = true;
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    app.dispatch(crate::action::WindowAct::OpenUpdates);
    wire.event(Event::Weave { state: json!({"weave": "delivery", "gone": true}) });
    pumped(&mut app, |a| a.store.clients[0].weaves.is_empty());
    app.dispatch(crate::action::SheetAct::Back);
    assert_eq!(app.places.page(), None);

    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    let page = texts(layer(&app.render(), "team").expect("its page"));
    assert_eq!(page, ["delivery", "removed", "weft"]);
}

/// The sample team at rest: a round of it stopped, and its test round and its
/// coach at work beside it.
fn resting() -> Value {
    let sample = include_str!("../../../../weft-proto/tests/fixtures/teams/resting.json");
    serde_json::from_str::<Value>(sample).unwrap()["view"].clone()
}

#[test]
fn a_stopped_work_resumes_from_its_row_and_its_page_while_the_team_can_start_another() {
    let (_tmp, mut app, mut wire) = with_teams(vec![resting()]);
    let weave = "game-research";
    app.dispatch(TeamAct::Show { project: root(), weave: weave.into() });
    let el = app.render();
    let head = layer(&el, "team head").unwrap();
    let head = layers(head, &["btn "]);
    assert_eq!(head, ["btn Coach", "btn Settings", "btn Remove", "btn Edit", "btn Start"]);
    let buttons = |work: &str| layers(layer(&el, &format!("work {work}")).unwrap(), &["btn "]);
    assert_eq!(buttons("Test round"), ["btn Stop test"]);
    assert_eq!(buttons("Round · Nov 30"), ["btn Resume"]);
    assert_eq!(buttons("Round · Nov 29"), Vec::<&str>::new());

    app.dispatch(layer(&el, "btn Resume").unwrap().action.clone().unwrap());
    assert_eq!(act_call(&mut wire), ("weave.resume".into(), Some("r2".into()), None));
    assert!(!presses(&app, "btn Resume"), "one press");
    assert!(presses(&app, "btn Start") && presses(&app, "btn Stop test"), "no other's wait");

    app.dispatch(TeamAct::StopTest);
    let (id, verb) = weave_call(&mut wire);
    assert_eq!(verb, WeaveVerb::StopTest { folder: folder(), name: weave.into() });
    wire.refuse_as(id, "not_running", "no test round runs");
    pumped(&mut app, |a| layer(&a.render(), "refusal").is_some());

    app.dispatch(TeamAct::Work("r2".into()));
    let el = app.render();
    let page = layer(&el, "sheet TeamWork").unwrap();
    assert_eq!(layers(page, &["btn "]).last(), Some(&"btn Resume"));
    assert!(!presses(&app, "btn Resume"), "the same act: it waits here too");

    // A test round's page has none: its Stop is on its row.
    app.dispatch(crate::action::SheetAct::Back);
    app.dispatch(TeamAct::Work("t1".into()));
    assert!(layer(&app.render(), "btn Resume").is_none());
}

#[test]
fn a_work_that_waits_for_its_resume_is_never_folded_away() {
    let mut view = resting();
    for n in 0..5 {
        let old = json!({"item": format!("o{n}"), "state": "done", "over": true});
        view["work"].as_array_mut().unwrap().insert(0, old);
    }
    let (_tmp, app, _wire) = with_teams(vec![view]);
    let team = app.team_model(&root(), "game-research").unwrap();
    let folded: Vec<&str> =
        team.earlier().into_iter().map(|i| team.work[i].item.as_str()).collect();
    assert_eq!(folded, ["o1", "o0", "r1"]);
}
