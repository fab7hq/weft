//! A team's screens through the daemon's wire: the tree's TEAMS, the team's
//! page and the acts of its rows, and making or changing a team with the
//! person's own agent in a pane, its panel beside it.

use std::path::PathBuf;

use serde_json::{Value, json};
use weft_proto::{Call, Event, WeaveVerb};

use super::super::tests::{Wire, pumped, wired_app};
use super::*;
use crate::action::{Notified, TeamAct, TeamSetting, WindowAct};
use crate::gpui::{Element, palette};
use crate::team::RowAct;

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
    app.clients[0].weaves = teams;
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
        if let Call::Weave { pane: None, token: None, session: None, verb } = call {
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

/// The picker's Start, answered as the daemon does: the agent's pane
/// added, then the pane. Its pane.
fn make(app: &mut WeftDesktopApp, wire: &mut Wire, harness: &str) -> u32 {
    app.dispatch(TeamAct::Pick(harness.into()));
    app.dispatch(TeamAct::Make);
    let (id, verb) = weave_call(wire);
    let WeaveVerb::Make { name, .. } = &verb else { panic!("{verb:?}") };
    let pane = app.clients[0].panes.iter().map(|p| p.id + 1).max().unwrap_or(0).max(10);
    wire.event(Event::Added { pane, harness: harness.into(), spec: harness.into(), turbo: false });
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
    assert_eq!(texts(layer(&el, "row team research").unwrap()), ["○", "research", "stopped"]);
    // The bell counts them with the agents that need you.
    let count = |app: &WeftDesktopApp| -> usize {
        let el = app.render();
        layer(&el, "bell count").and_then(|c| c.text.as_deref()?.parse().ok()).unwrap_or(0)
    };
    let mut without = app;
    let with = count(&without);
    without.clients[0].weaves.clear();
    assert_eq!(with, count(&without) + 3);
}

#[test]
fn a_teams_view_is_kept_as_the_daemon_tells_it() {
    let (_tmp, mut app, mut wire) = with_teams(vec![research()]);
    let mut changed = delivery();
    changed["cards"] = json!([]);
    wire.event(Event::Weave { state: changed });
    pumped(&mut app, |a| a.clients[0].weaves.len() == 2);
    let names: Vec<&str> =
        app.clients[0].weaves.iter().filter_map(|w| w["weave"].as_str()).collect();
    assert_eq!(names, ["delivery", "research"]);
    wire.event(Event::Weave { state: json!({"weave": "research", "running": true}) });
    pumped(&mut app, |a| a.clients[0].weaves[1]["running"] == true);
}

#[test]
fn a_teams_page_has_change_settings_and_stop_its_rows_its_work_and_no_bar() {
    let (_tmp, mut app, _wire) = with_teams(vec![delivery()]);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    let el = app.render();
    let head = layer(&el, "team head").unwrap();
    assert_eq!(layers(head, &["btn "]), ["btn Change", "btn Settings", "btn Stop"]);
    // Its lead gone, it waits for the person: the bell and its rows say so.
    assert!(!texts(head).iter().any(|t| t.starts_with('■')), "{:?}", texts(head));
    assert!(layer(&el, "tree bar").is_none(), "no Ask · Eval · Seal on a team's page");

    // TEAM is there to watch; what needs you is in WORK, a leaf of its
    // work: the builder's step and its silence under that work, the lead
    // stopped, about no work, first; each with one button. A change offered
    // is the coach's.
    let rows = layer(&el, "team rows").unwrap();
    assert_eq!(
        layers(rows, &["line ", "row "]),
        ["line lead", "line builder", "line Eval", "line Seal"]
    );
    assert_eq!(
        layers(layer(&el, "work").unwrap(), &["work ", "row "]),
        ["row delivery/c-3", "work fix login", "row delivery/st-1", "row delivery/c-2"]
    );
    let counts: Vec<String> = texts(layer(&el, "team").unwrap())
        .into_iter()
        .filter(|t| t.ends_with("need you"))
        .collect();
    assert_eq!(counts, ["■ 2 need you"], "no count at a section's head, only builder's own");
    let buttons = |id: &str| layers(layer(&el, &format!("row {id}")).unwrap(), &["btn "]);
    assert_eq!(buttons("delivery/c-3"), ["btn Close", "btn Proceed"], "any card can be dismissed");
    assert_eq!(buttons("delivery/st-1"), ["btn Proceed"]);
    assert_eq!(buttons("delivery/c-2"), ["btn Close", "btn Proceed"]);
    assert!(layer(&el, "btn Dismiss all").is_none(), "each is answered where it is");

    // Its rows: the lead, its agent, the run's Eval and Seal, their lines
    // beside them, and what starts the team under them. A row with two
    // things under it says how many.
    assert_eq!(
        texts(layer(rows, "line builder").unwrap()),
        ["builder", "↗", "Claude Code", "■ 2 need you"]
    );
    assert_eq!(texts(layer(rows, "starts").unwrap()), ["watches tools/board"]);

    // A work says its title and how it stands, not what the lead decided.
    let work = texts(layer(&el, "work").expect("WORK"));
    assert!(!work.iter().any(|t| t.starts_with("lead: ")), "{work:?}");

    // A row with a pane puts it in front, its tab named by its team.
    let builder = layer(rows, "line builder").unwrap().action.clone().unwrap();
    assert_eq!(builder, TeamAct::OpenPane { project: root(), pane: 2 }.into());
    app.dispatch(builder);
    assert_eq!(app.active_sheet, None);
    assert!(layer(&app.render(), "tab delivery · builder").is_some());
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

    app.dispatch(TeamAct::Row { act: RowAct::Restart, id: "delivery/c-3".into() });
    let (_, verb) = weave_call(&mut wire);
    assert_eq!(verb, WeaveVerb::Start { folder: folder(), name: "delivery".into() });

    // Open puts the agent's pane in front.
    app.dispatch(TeamAct::Row { act: RowAct::Open, id: "delivery/c-2".into() });
    assert_eq!(app.active_sheet, None);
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
        ["setting Eval the run on its own", "setting Coach the team on its own"]
            .into_iter()
            .map(|name| {
                let s = layer(page, name).expect(name);
                let on = if layer(s, "switch on").is_some() { "on" } else { "off" };
                (name, on)
            })
            .collect();
    assert_eq!(
        switches,
        [("setting Eval the run on its own", "off"), ("setting Coach the team on its own", "on")]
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

    // A sheet beside the tree: its title in its head, and Close, as every sheet, back to the team's page.
    assert!(layer(&el, "tree").is_some(), "the tree stays");
    assert!(layer(page, "settings back").is_none(), "no back link");
    let close = layer(page, "btn Close").expect("its Close");
    assert_eq!(texts(close), ["Close"]);
    app.dispatch(close.action.clone().unwrap());
    assert_eq!(app.team_open(), Some((root(), "delivery".to_string())));
    assert!(matches!(app.active_sheet, Some(ActiveSheet::Team { .. })));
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
    };
    app.clients[0].setup = Some(View {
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
        wire.event(Event::Added {
            pane: 10,
            harness: "codex".into(),
            spec: "codex".into(),
            turbo: false,
        });
        wire.answer(id, json!({"pane": 10, "change": null}));
        pumped(&mut app, |a| a.active_tab().is_some_and(|t| t.pane == 10));
        10
    };
    assert_eq!(app.active_sheet, None, "the agent's pane, as Start an agent shows it");

    // No view names the pane yet: TEAM and FILES are empty, Test and Save
    // wait; there is no Cancel.
    let el = app.render();
    let panel = layer(&el, "making").expect("the panel beside the pane");
    assert!(layer(panel, "line Eval").is_none() && layer(panel, "files").is_none());
    assert_eq!(faint(panel), [("Test", true), ("Save", true)]);
    assert!(layer(panel, "btn Cancel").is_none() && layer(panel, "btn Start").is_none());

    // Its folder written: the team so far, its files, not yet ready; TEAMS
    // lists it as a draft.
    let mut made = json!({"weave": "game-research", "running": false, "trial": false, "draft": true,
        "team": {"does": "Looks at rival games", "on": [{"every": "1d", "say": "Go."}]},
        "agents": [{"name": "lead", "role": "lead", "file": "agents/lead.md", "execution": {"title": "Codex"}}],
        "staged": [], "cards": [], "items": {},
        "making": {"pane": pane, "kind": "new", "ready": false, "testing": false,
                   "files": {"team.md": "new", "agents/lead.md": "new"}}});
    wire.event(Event::Weave { state: told(made.clone()) });
    pumped(&mut app, |a| a.clients[0].weaves.len() == 2);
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
    assert_eq!(layers(panel, &["line "]), ["line lead", "line Eval", "line Seal"]);
    assert_eq!(faint(panel), [("Test", true), ("Save", true)]);

    // Ready: Test runs a round of the team the view names.
    made["making"]["ready"] = json!(true);
    wire.event(Event::Weave { state: told(made.clone()) });
    pumped(&mut app, |a| a.clients[0].weaves.iter().any(|w| w["making"]["ready"] == true));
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
    (made["trial"], made["running"], made["making"]["testing"]) =
        (json!(true), json!(true), json!(true));
    wire.event(Event::Weave { state: told(made.clone()) });
    pumped(&mut app, |a| a.clients[0].weaves.iter().any(|w| w["making"]["testing"] == true));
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
    (made["trial"], made["draft"]) = (json!(false), json!(false));
    wire.event(Event::Weave { state: told(made) });
    pumped(&mut app, |a| a.clients[0].weaves.iter().all(|w| w["making"].is_null()));
    let el = app.render();
    assert!(layer(&el, "making").is_none(), "the pane stays, its panel goes");
    let row = texts(layer(&el, "row team game-research").unwrap());
    assert_eq!(row.last().unwrap(), "working");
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
    let round = json!({"weave": "genre-watch", "running": true, "trial": true, "draft": true,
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
    app.clients[0].zone = 0;
    wire.event(Event::Weave { state: told(round) });
    pumped(&mut app, |a| a.clients[0].weaves.len() == 2);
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
    assert_eq!(line("Eval"), ["Eval", "not in a test round"]);
    assert_eq!(line("Seal"), ["Seal", "not in a test round"]);
    let researcher = layer(panel, "line researcher").unwrap();
    assert!(layer(panel, "line checker").unwrap().action.is_none());

    // A click on an agent puts its pane in front.
    let open = researcher.action.clone().expect("it opens");
    assert_eq!(open, TeamAct::OpenPane { project: root(), pane: 21 }.into());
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

fn row_act(app: &WeftDesktopApp, row: &str) -> crate::action::Action {
    layer(&app.render(), row).unwrap().action.clone().unwrap()
}

#[test]
fn a_drafts_page_offers_delete_and_change_and_shows_only_its_strip() {
    let mut draft = research();
    (draft["draft"], draft["trial"]) = (json!(true), json!(false));
    draft["team"]["on"] = json!([{"every": "1d", "say": "Go."}]);
    let (_tmp, mut app, mut wire) = with_teams(vec![delivery(), draft]);
    app.dispatch(TeamAct::Show { project: root(), weave: "research".into() });
    let el = app.render();
    assert_eq!(texts(layer(&el, "row team research").unwrap()), ["○", "research", "draft"]);
    let head = layer(&el, "team head").unwrap();
    assert_eq!(texts(head), ["research", "Answers", "○ draft"]);
    assert!(layer(head, "btn Stop").is_none() && layer(head, "btn Start").is_none());
    let page = layer(&el, "team").unwrap();
    assert!(layer(page, "team rows").is_some());
    assert!(["needs you", "offered", "work"].iter().all(|l| layer(page, l).is_none()));

    // Change opens the picker on it, as on any team.
    app.dispatch(TeamAct::Change);
    assert!(matches!(
        &app.active_sheet,
        Some(ActiveSheet::MakeTeam { change: Some(w), .. }) if w == "research"
    ));
    app.dispatch(TeamAct::Cancel);

    // Delete takes it away; once the daemon says so, its page leaves.
    assert_eq!(layer(&app.render(), "btn Delete").unwrap().action, Some(TeamAct::Delete.into()));
    app.dispatch(TeamAct::Delete);
    let (id, verb) = weave_call(&mut wire);
    assert_eq!(verb, WeaveVerb::Delete { folder: folder(), name: "research".into() });
    wire.answer(id, json!({"weave": "research", "deleted": true}));
    pumped(&mut app, |a| a.active_sheet.is_none());
    wire.event(Event::Weave { state: json!({"weave": "research", "gone": true}) });
    pumped(&mut app, |a| a.clients[0].weaves.len() == 1);
    assert!(layer(&app.render(), "row team research").is_none());
}

#[test]
fn a_draft_refused_its_delete_stays_and_says_why() {
    let mut draft = research();
    draft["draft"] = json!(true);
    let (_tmp, mut app, mut wire) = with_teams(vec![draft]);
    app.dispatch(TeamAct::Show { project: root(), weave: "research".into() });
    app.dispatch(TeamAct::Delete);
    let (id, _) = weave_call(&mut wire);
    wire.refuse_as(id, "not_a_draft", "research is no draft");
    pumped(&mut app, |a| a.failed.is_some());
    assert_eq!(app.team_open(), Some((root(), "research".to_string())));
}

#[test]
fn change_opens_the_same_picker_on_the_team_and_its_panel_saves_what_changed() {
    let (_tmp, mut app, mut wire) = with_teams(vec![delivery()]);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    app.dispatch(TeamAct::Change);
    let el = app.render();
    let shown = texts(layer(&el, "make team").expect("the picker"));
    assert!(shown.contains(&"Change delivery".to_string()), "{shown:?}");
    assert!(shown.contains(&weft_core::words::word("team.pick_agent_change").to_string()));
    let row = layer(&el, "row team delivery").unwrap();
    assert_eq!(style(row, "background"), Some(palette::SELECTED_BG), "the team stays open");
    // Cancel is the team's page again.
    app.dispatch(TeamAct::Cancel);
    assert!(
        matches!(&app.active_sheet, Some(ActiveSheet::Team { weave, .. }) if weave == "delivery")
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
    wire.event(Event::Added {
        pane: 12,
        harness: "claude".into(),
        spec: "claude".into(),
        turbo: false,
    });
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
    pumped(&mut app, |a| a.clients[0].weaves[0]["making"].is_object());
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
    app.clients[0].weaves = vec![quiet];
    let row = texts(layer(&app.render(), "row team delivery").unwrap());
    assert_eq!(row.last().unwrap(), "changing");

    app.dispatch(TeamAct::Save { project: root(), pane: 12 });
    let (id, verb) = weave_call(&mut wire);
    assert_eq!(verb, WeaveVerb::Apply { folder: folder(), pane: 12 });
    // A folder that does not read: its first problem is said.
    let problems =
        json!([{"file": "team.md", "line": 4, "check": "reads", "why": "bad", "fix": "mend it"}]);
    wire.refuse_as(id, "weave_unreadable", &problems.to_string());
    pumped(&mut app, |a| a.failed.is_some());
    assert_eq!(app.failed.as_deref(), Some("team.md:4 bad — mend it"));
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
            s("delivery · builder", "Next step waits for your yes"),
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
    assert!(!app.notices_open);

    // Closed, it stays on the team's page alone.
    let mut read = delivery();
    read["cards"][0]["read"] = true.into();
    app.clients[0].weaves = vec![research(), read];
    assert_eq!(team_notices(&app).len(), 2);

    // A test round puts nothing in the bell.
    let mut trial = delivery();
    trial["trial"] = true.into();
    app.clients[0].weaves = vec![trial];
    assert!(team_notices(&app).is_empty());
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

/// A team whose run, health endpoint, is ready and its Eval found
/// nothing; the team has a coach, mid-round, with a change proposed and one
/// made.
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
    app.clients[0].work.record = weft_core::work::record(&events);
}

#[test]
fn a_ready_run_waits_for_its_eval_then_for_its_seal_and_a_click_opens_its_page() {
    let mut view = ready();
    let (_tmp, mut app, _wire) = with_teams(vec![view.clone()]);
    let count = |app: &WeftDesktopApp| {
        let el = app.render();
        texts(layer(&el, "row team delivery").unwrap()).last().unwrap().to_string()
    };
    assert_eq!(count(&app), "■ 4", "what needs the person and the run to review");
    let asks = json!({"id": "a", "kind": "asks_you", "agent": "builder", "at": 1900});
    view["cards"].as_array_mut().unwrap().push(asks);
    app.clients[0].weaves = vec![told(view.clone())];
    assert_eq!(count(&app), "■ 5", "and an agent of it that asks");
    view["cards"].as_array_mut().unwrap().last_mut().unwrap()["read"] = json!(true);
    app.clients[0].weaves = vec![told(view)];
    assert_eq!(count(&app), "■ 4", "until the person read it");
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    let stands = |app: &WeftDesktopApp| {
        let el = app.render();
        let row = layer(&el, "work health endpoint").expect("its work row");
        assert!(layers(row, &["btn "]).is_empty(), "its Eval and Seal are on its page");
        texts(row).into_iter().find(|t| t.starts_with('■')).unwrap_or_default()
    };
    assert_eq!(stands(&app), "■ waits for your Eval");
    judged(&mut app, None);
    assert_eq!(stands(&app), "■ waits for your Seal");
    let el = app.render();
    let open = layer(&el, "work health endpoint").unwrap().action.clone().expect("a click opens");
    assert_eq!(open, TeamAct::Work("ask_3".into()).into());

    // What it found is a row of its own, in the bell too: Proceed opens it.
    let found = layer(&el, "row evl_9").expect("what the Eval found");
    assert!(texts(found).contains(&"Your Eval: 1 to look at ›".to_string()), "{:?}", texts(found));
    assert_eq!(layers(found, &["btn "]), ["btn Proceed"]);
    assert_eq!(texts(layer(&el, "line Seal").unwrap())[2..], ["■ 1 waits", "health endpoint"]);
    assert_eq!(texts(layer(&el, "line Eval").unwrap()).last().unwrap(), "○ after the run");
    assert!(
        team_notices(&app)
            .contains(&("delivery · health endpoint".into(), "Your Eval: 1 to look at".into()))
    );
    app.dispatch(TeamAct::Row { act: RowAct::Eval, id: "evl_9".into() });
    assert!(
        matches!(&app.active_sheet, Some(ActiveSheet::EvalView { eval, .. }) if eval == "evl_9")
    );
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
    for line in ["Answer on /health", "■ waits for your Eval", "2 of 2 steps done", "BUILDER"] {
        assert!(said.iter().any(|t| t == line), "{line}: {said:?}");
    }
    let checker = texts(layer(page, "step checker").unwrap());
    assert!(checker.iter().any(|t| t == "It holds."), "{checker:?}");
    assert!(checker.iter().any(|t| t.starts_with("Try 1 stopped before finishing")), "{checker:?}");
    let opens = |name: &str| layer(page, name).unwrap().action.clone().unwrap();
    assert_eq!(opens("step builder"), TeamAct::OpenPane { project: root(), pane: 2 }.into());
    assert_eq!(
        opens("step checker"),
        crate::action::TreeAct::SelectAgent { project: root(), session: "a-9".into(), pane: None }
            .into(),
        "an agent whose pane closed is read as the session it was"
    );
    assert_eq!(layers(page, &["btn "]), ["btn Eval"], "not judged: nothing to decide on");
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

    // Judged: what it found opens it, and the Seal is its own button.
    judged(&mut app, None);
    let el = app.render();
    let page = layer(&el, "sheet TeamWork").unwrap();
    assert_eq!(layers(page, &["btn "]), ["btn Seal", "btn Eval"]);
    let found = layer(page, "fact eval.eval").unwrap();
    assert!(texts(found).contains(&"1 to look at ›".to_string()), "{:?}", texts(found));
    app.dispatch(found.action.clone().unwrap());
    assert!(
        matches!(&app.active_sheet, Some(ActiveSheet::EvalView { eval, .. }) if eval == "evl_9")
    );
    app.dispatch(crate::action::SheetAct::EvalBack);
    assert!(matches!(app.active_sheet, Some(ActiveSheet::TeamWork { .. })), "back to the work");

    judged(&mut app, Some("rejected"));
    let el = app.render();
    let page = layer(&el, "sheet TeamWork").unwrap();
    assert_eq!(layers(page, &["btn "]), ["btn Eval"], "decided once");
    let decided = texts(layer(page, "fact eval.seal").unwrap());
    assert!(decided[1].starts_with("rejected"), "{decided:?}");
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
    assert!(texts(page).iter().any(|t| t.contains("1 failed, API error 529")), "{:?}", texts(page));
    assert_eq!(layers(page, &["btn "]), ["btn Resume"]);
    assert!(texts(page).contains(&"■ held".to_string()), "how many need you is the row's to say");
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
    assert_eq!(head, ["btn Change", "btn Coach", "btn Settings", "btn Stop"]);
    app.dispatch(TeamAct::Coach);
    assert_eq!(act_call(&mut wire), ("weave.coach".into(), Some("delivery".into()), None));
    assert!(matches!(app.active_sheet, Some(ActiveSheet::Coach { .. })));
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
    assert_eq!(act_call(&mut wire), ("weave.accept".into(), Some("delivery/c-4".into()), None));
    app.dispatch(TeamAct::DropProposal("delivery/c-4".into()));
    assert_eq!(
        act_call(&mut wire),
        ("weave.drop_proposal".into(), Some("delivery/c-4".into()), None)
    );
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
    (view["trial"], view["running"]) = (json!(true), json!(true));
    wire.event(Event::Weave { state: told(view) });
    pumped(&mut app, |a| a.clients[0].weaves.iter().any(|w| w["cards"][2]["testing"] == true));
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
    assert!(matches!(app.active_sheet, Some(ActiveSheet::Team { .. })));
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
    pumped(&mut app, |a| a.clients[0].agent(9).is_some());
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    app.dispatch(TeamAct::Coach);
    let el = app.render();
    let coach = layer(&el, "coach").unwrap();
    assert!(layer(coach, "pane conversation").is_some() && layer(coach, "terminal").is_none());
    assert!(layer(coach, "eval line").is_none(), "an Eval reads the team's work, not its coach");
    assert_eq!(app.focus, crate::action::Focus::Message);

    let field = format!("{:?}", app.render().find_layer("composer").unwrap());
    assert!(field.contains("Message delivery · coach…"));
    wire.calls();
    app.message_field().type_text("why that one?");
    app.dispatch(crate::action::PaneAct::SendMessage);
    let sent = wire.calls().into_iter().any(|(_, c)| {
        matches!(c, Call::Session { pane: 9, verb: weft_proto::SessionVerb::Prompt { text } } if text == "why that one?")
    });
    assert!(sent);
}
