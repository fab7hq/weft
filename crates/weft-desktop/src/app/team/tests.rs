//! A team's screens through the daemon's wire: the tree's TEAMS, the acts
//! of NEEDS YOU, Team settings and its Save, and New team's three steps.

use std::path::PathBuf;

use serde_json::{Value, json};
use weft_proto::{Call, Event, WeaveVerb};

use super::super::tests::{Wire, pumped, wired_app};
use super::*;
use crate::action::{SheetAct, TeamAct};
use crate::gpui::Element;
use crate::team::RowAct;

const TEAM_MD: &str = "---\nname: delivery\ndoes: Fixes the bugs on our board\nyou_decide: each_step\non:\n  - watch: tools/board\n    every: 10m\ndefaults:\n  harness: claude\n---\n\nFix the bugs.\n";

fn root() -> PathBuf {
    PathBuf::from("/work/weft")
}

/// A running team as the daemon says it: a staged step, a plan, a healing
/// card.
fn delivery() -> Value {
    json!({
        "weave": "delivery", "running": true,
        "folder": ".fab7/weaves/delivery",
        "files": [{"file": "team.md", "text": TEAM_MD, "hash": "h1"}],
        "team": {"name": "delivery", "does": "Fixes the bugs on our board", "you_decide": "each_step",
                 "starts_work": false, "on": [{"watch": "tools/board", "every": "10m", "next": null}],
                 "defaults": {"harness": "claude", "model": null, "effort": null, "skills": null},
                 "limits": {"agents_at_once": 2, "steps_per_item": 4, "silent_after": "10m"}},
        "agents": [
            {"name": "lead", "role": "lead", "state": "working", "panes": [1], "file": "agents/lead.md",
             "execution": {"harness": "claude", "title": "Claude Code"}, "output": {"expect": "steps"}},
            {"name": "builder", "role": null, "state": "silent", "panes": [2], "file": "agents/builder.md",
             "execution": {"harness": "claude", "title": "Claude Code"}, "output": {"expect": "a branch"}}
        ],
        "items": {"ask_1": {"state": "working", "steps": [{"ask": "ask_1", "agent": "builder", "pane": 2}]}},
        "staged": [{"id": "delivery/st-1", "agent": "builder", "item": "ask_1", "text": "Fix it.", "why": "you_decide"}],
        "cards": [
            {"id": "delivery/c-1", "kind": "plan_ready", "item": "ask_1", "step": "ask_1", "agent": "builder",
             "plan": "plans/fix.md"},
            {"id": "delivery/c-2", "kind": "stalled", "item": "ask_1", "step": "ask_1", "pane": 2},
            {"id": "delivery/c-3", "kind": "lead_gone"}
        ],
        "problems": []
    })
}

fn research() -> Value {
    json!({"weave": "research", "running": false, "team": {"does": "Answers"}, "agents": [],
           "staged": [], "cards": [], "files": []})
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

/// The next weave call the desktop makes, skipping any other.
fn weave_call(wire: &mut Wire) -> (u64, WeaveVerb) {
    loop {
        let (id, call) = wire.call();
        if let Call::Weave { pane: None, token: None, verb } = call {
            return (id, verb);
        }
    }
}

thread_local! {
    /// Weave calls read off the wire and not yet looked at.
    static READ: std::cell::RefCell<std::collections::VecDeque<(u64, WeaveVerb)>> =
        Default::default();
}

/// The next weave call, in the order made, taking what the daemon sent
/// meanwhile.
fn next_weave(app: &mut WeftDesktopApp, wire: &mut Wire) -> (u64, WeaveVerb) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        if let Some(found) = READ.with(|r| r.borrow_mut().pop_front()) {
            return found;
        }
        app.pump();
        for (id, call) in wire.calls() {
            if let Call::Weave { pane: None, token: None, verb } = call {
                READ.with(|r| r.borrow_mut().push_back((id, verb)));
            }
        }
        assert!(std::time::Instant::now() < deadline, "the desktop made no weave call");
        std::thread::sleep(std::time::Duration::from_millis(5));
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

#[test]
fn teams_are_listed_above_agents_and_what_they_need_is_counted_in_the_header() {
    let (_tmp, app, _wire) = with_teams(vec![delivery(), research()]);
    let el = app.render();
    let tree = layer(&el, "tree").or_else(|| layer(&el, "Tree")).unwrap_or(&el);
    let order: Vec<&str> = every(tree)
        .into_iter()
        .filter_map(|e| e.layer_name.as_deref())
        .filter(|l| l.starts_with("section ") || l.starts_with("row team") || *l == "row new team")
        .collect();
    assert_eq!(
        order,
        [
            "section TEAMS",
            "row team delivery",
            "row team research",
            "row new team",
            "section AGENTS",
            "section WORK"
        ]
    );
    let delivery = texts(layer(&el, "row team delivery").unwrap());
    assert_eq!(delivery, ["■", "delivery", "■ 4"], "its lead gone, four things need you");
    assert_eq!(texts(layer(&el, "row team research").unwrap()), ["○", "research", "stopped"]);
    // The header counts them with the agents that need you.
    let count = |app: &WeftDesktopApp| -> usize {
        let el = app.render();
        let tag = layer(&el, "needs you tag").map(texts).unwrap_or_default();
        tag.iter().find_map(|t| t.strip_prefix("NEEDS YOU ")?.parse().ok()).unwrap_or(0)
    };
    let mut without = app;
    let with = count(&without);
    without.clients[0].weaves.clear();
    assert_eq!(with, count(&without) + 4);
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
fn each_needs_you_row_answers_through_the_daemon_with_one_confirmation() {
    let (_tmp, mut app, mut wire) = with_teams(vec![delivery()]);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    let el = app.render();
    assert!(layer(&el, "row delivery/st-1").is_some() && layer(&el, "team diagram").is_some());

    app.dispatch(TeamAct::Row { act: RowAct::Send, id: "delivery/st-1".into() });
    assert_eq!(act_call(&mut wire), ("weave.send".into(), Some("delivery/st-1".into()), None));

    // Edit opens the step's words; its Send sends them, and nothing goes before.
    app.dispatch(TeamAct::Row { act: RowAct::Edit, id: "delivery/st-1".into() });
    assert!(wire.calls().is_empty(), "opening Edit asks nothing");
    assert_eq!(app.team.fields.row.text(), "Fix it.");
    app.team.fields.fill(TeamField::Row, "Fix it, with a test.");
    app.dispatch(TeamAct::SendRow);
    assert_eq!(
        act_call(&mut wire),
        ("weave.edit".into(), Some("delivery/st-1".into()), Some("Fix it, with a test.".into()))
    );
    assert_eq!(act_call(&mut wire), ("weave.send".into(), Some("delivery/st-1".into()), None));

    app.dispatch(TeamAct::Row { act: RowAct::Change, id: "delivery/c-1".into() });
    let el = app.render();
    assert!(layer(&el, "change").is_some(), "the plan's change is open");
    app.team.fields.fill(TeamField::Row, "Keep the window in code.");
    app.dispatch(TeamAct::SendRow);
    assert_eq!(
        act_call(&mut wire),
        (
            "weave.change".into(),
            Some("delivery/c-1".into()),
            Some("Keep the window in code.".into())
        )
    );

    app.dispatch(TeamAct::Row { act: RowAct::Dismiss, id: "delivery/c-2".into() });
    assert_eq!(act_call(&mut wire), ("weave.dismiss".into(), Some("delivery/c-2".into()), None));

    app.dispatch(TeamAct::Row { act: RowAct::StartAgain, id: "delivery/c-3".into() });
    let (_, verb) = weave_call(&mut wire);
    assert_eq!(verb, WeaveVerb::Start { folder: "/work/weft".into(), name: "delivery".into() });

    // Open puts the agent's pane in front.
    app.dispatch(TeamAct::Row { act: RowAct::Open, id: "delivery/c-2".into() });
    assert_eq!(app.active_sheet, None);
    assert_eq!(app.active_tab().map(|t| t.pane), Some(2));
}

#[test]
fn advanced_settings_shows_the_marked_sections_and_save_writes_only_what_changed() {
    let (_tmp, mut app, mut wire) = with_teams(vec![delivery()]);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    app.dispatch(TeamAct::Settings);
    app.state.settings.advanced = false;
    let el = app.render();
    assert!(layer(&el, "pick harness").is_none() && layer(&el, "its files").is_none());
    assert!(layer(&el, "you decide").is_some() && layer(&el, "trigger 0").is_some());
    app.dispatch(SheetAct::Advanced);
    let el = app.render();
    assert!(layer(&el, "pick harness").is_some() && layer(&el, "its files").is_some());
    assert!(layer(&el, "mode").is_some(), "the head says ADVANCED");

    // Choosing changes nothing on disk until Save.
    app.dispatch(TeamAct::EachStep(false));
    app.dispatch(TeamAct::Pick("agents_at_once".into()));
    app.dispatch(TeamAct::Choose { key: "agents_at_once".into(), value: Some("3".into()) });
    assert!(wire.calls().is_empty());
    app.dispatch(TeamAct::Save);
    let (id, verb) = weave_call(&mut wire);
    let WeaveVerb::Save { file, text, base, .. } = verb else { panic!("{verb:?}") };
    assert_eq!((file.as_str(), base.as_deref()), ("team.md", Some("h1")));
    assert!(
        text.contains("you_decide: within_limits") && text.contains("agents_at_once: 3"),
        "{text}"
    );
    assert!(text.ends_with("\nFix the bugs.\n"), "the need stays:\n{text}");

    // Stale: the person's changes go onto what the file holds now.
    let now = TEAM_MD.replace("Fixes the bugs on our board", "Fixes the bugs");
    wire.answer(
        id,
        json!({"saved": false, "refused": "stale", "file": "team.md", "text": now, "hash": "h2"}),
    );
    pumped(&mut app, |a| matches!(a.team.refused, Some(Refused::Stale { .. })));
    assert!(layer(&app.render(), "not saved").is_some());
    app.dispatch(TeamAct::Save);
    let (id, verb) = weave_call(&mut wire);
    let WeaveVerb::Save { text, base, .. } = verb else { panic!("{verb:?}") };
    assert_eq!(base.as_deref(), Some("h2"));
    assert!(text.contains("you_decide: within_limits"), "{text}");

    wire.answer(id, json!({"saved": false, "refused": "check", "why": "…",
        "problems": [{"file": "team.md", "line": 4, "check": "reads", "why": "bad", "fix": "mend it"}]}));
    pumped(&mut app, |a| matches!(a.team.refused, Some(Refused::Check { .. })));
    assert!(texts(&app.render()).iter().any(|t| t == "team.md:4 bad — mend it"));

    app.dispatch(TeamAct::Save);
    let (id, _) = weave_call(&mut wire);
    wire.answer(id, json!({"saved": true, "file": "team.md", "hash": "h3"}));
    pumped(&mut app, |a| matches!(a.active_sheet, Some(ActiveSheet::Team { .. })));
}

#[test]
fn an_agents_screen_hides_what_the_lead_does_not_have() {
    let (_tmp, mut app, _wire) = with_teams(vec![delivery()]);
    app.state.settings.advanced = true;
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    // The views hold no agent file here: it does not open without one.
    app.dispatch(TeamAct::Agent("builder".into()));
    assert!(matches!(app.active_sheet, Some(ActiveSheet::Team { .. })));
    let mut view = delivery();
    view["files"] = json!([{"file": "team.md", "text": TEAM_MD, "hash": "h1"},
        {"file": "agents/builder.md", "text": "---\nname: builder\ndoes: d\noutput:\n  expect: e\n---\n", "hash": "b1"},
        {"file": "agents/lead.md", "text": "---\nname: lead\nrole: lead\ndoes: d\noutput:\n  expect: e\n---\n", "hash": "l1"}]);
    app.clients[0].weaves = vec![view];
    app.dispatch(TeamAct::Agent("builder".into()));
    let el = app.render();
    assert!(layer(&el, "needs me").is_some() && layer(&el, "route").is_some());
    app.dispatch(TeamAct::Back);
    app.dispatch(TeamAct::Agent("lead".into()));
    let el = app.render();
    assert!(
        layer(&el, "needs me").is_none() && layer(&el, "route").is_none(),
        "the lead takes no steps"
    );
    assert!(layer(&el, "input").is_some() && layer(&el, "output").is_some());
}

#[test]
fn new_team_starts_from_the_templates_the_open_named_then_one_agent() {
    let (_tmp, mut app, _wire) = with_teams(vec![]);
    app.clients[0].take_opened(&json!({"weave_templates": ["research", "triage"]}));
    app.dispatch(TeamAct::New(root()));
    let el = app.render();
    let shown: Vec<&str> = every(&el)
        .into_iter()
        .filter_map(|e| e.layer_name.as_deref()?.strip_prefix("template "))
        .collect();
    assert_eq!(shown, ["research", "triage", "self"]);
    let triage = layer(&el, "template triage").unwrap();
    assert!(texts(triage).contains(&"triage".to_string()), "its folder's name");
}

#[test]
fn new_team_writes_the_folder_checks_it_tries_it_then_starts_it() {
    let (_tmp, mut app, mut wire) = with_teams(vec![]);
    app.dispatch(TeamAct::New(root()));
    assert!(layer(&app.render(), "row new team").is_some());
    // Choosing a template does nothing until Next.
    app.dispatch(TeamAct::Template("software-delivery".into()));
    assert!(wire.calls().is_empty());
    app.team.fields.fill(TeamField::Describe, "Fix the bugs assigned to me.");
    app.dispatch(TeamAct::Next);
    let (id, verb) = next_weave(&mut app, &mut wire);
    assert_eq!(
        verb,
        WeaveVerb::New {
            folder: "/work/weft".into(),
            name: "delivery".into(),
            template: Some("software-delivery".into()),
            self_lead: false,
            write: true,
        }
    );
    // The daemon tells the team, then answers.
    wire.event(Event::Weave {
        state: json!({"weave": "delivery", "running": false,
        "files": [{"file": "team.md", "text": TEAM_MD, "hash": "h1"}],
        "team": delivery()["team"], "agents": delivery()["agents"], "staged": [], "cards": []}),
    });
    wire.answer(id, json!({"files": [], "written": true}));
    // The person's words become the team's need.
    let (save, verb) = next_weave(&mut app, &mut wire);
    let WeaveVerb::Save { file, text, base, .. } = verb else { panic!("{verb:?}") };
    assert_eq!((file.as_str(), base.as_deref()), ("team.md", Some("h1")));
    assert!(text.ends_with("\nFix the bugs assigned to me.\n"), "{text}");
    wire.answer(save, json!({"saved": true}));
    let (check, verb) = next_weave(&mut app, &mut wire);
    assert!(matches!(verb, WeaveVerb::Check { ref name, .. } if name == "delivery"));
    let problem = json!({"file": "agents/builder.md", "line": 3, "check": "reads", "why": "builder.md does not read", "fix": "mend line 3"});
    wire.answer(check, json!({"ok": false, "problems": [problem]}));
    pumped(&mut app, |a| a.team.new.as_ref().is_some_and(|n| n.problems.is_some()));
    let el = app.render();
    assert!(layer(&el, "row team delivery").is_none(), "the team being made is not listed yet");
    assert!(layer(&el, "the problem").is_some() && layer(&el, "say a change").is_some());
    assert!(layer(&el, "btn Fix").is_none(), "the person's agent changes it on their word");
    assert!(layer(&el, "trial round").is_some() && layer(&el, "btn Run it again").is_some());

    // Once it reads, the trial round runs, and its steps go as the person's Send.
    app.dispatch(TeamAct::RunAgain);
    let (test, verb) = next_weave(&mut app, &mut wire);
    assert!(matches!(verb, WeaveVerb::Test { ref name, .. } if name == "delivery"), "{verb:?}");
    wire.answer(test, json!({"weave": "delivery", "lead": 4, "staged": ["delivery/st-1"]}));
    pumped(&mut app, |a| {
        a.team.new.as_ref().is_some_and(|n| matches!(&n.trial, Some(Ok(v)) if !v.is_null()))
    });
    assert_eq!(act_call(&mut wire), ("weave.send".into(), Some("delivery/st-1".into()), None));
    let mut tried = delivery();
    tried["running"] = json!(true);
    tried["staged"] = json!([]);
    tried["cards"] = json!([]);
    tried["agents"][1]["state"] = json!("idle");
    tried["items"] = json!({"ask_01A": {"state": "working", "steps": [{"ask": "ask_01A", "agent": "builder",
        "pane": 5, "state": "reported", "why": "test", "reply": "Read the repository. Nothing was changed."}]}});
    wire.event(Event::Weave { state: tried.clone() });
    pumped(&mut app, |a| a.clients[0].weaves.iter().any(|w| w["items"]["ask_01A"].is_object()));
    let el = app.render();
    let row = texts(layer(&el, "trial builder").expect("builder's trial line"));
    assert_eq!(row, ["✓", "builder", "Read the repository. Nothing was changed."]);

    app.dispatch(TeamAct::Next);
    let (check, verb) = next_weave(&mut app, &mut wire);
    assert!(matches!(verb, WeaveVerb::Check { .. }), "③ checks again: {verb:?}");
    wire.answer(check, json!({"ok": true, "problems": []}));
    pumped(&mut app, |a| a.team.new.as_ref().is_some_and(|n| n.problems.is_some()));
    let shown = texts(&app.render());
    assert!(shown.iter().any(|t| t == "Its files read and its agent apps are installed"));
    assert!(shown.iter().any(|t| t == "A trial round worked"), "{shown:?}");

    // The trial round started it: how the person decides is written, and
    // the team goes on, not started again.
    app.dispatch(TeamAct::EachStep(false));
    app.dispatch(TeamAct::Next);
    let (save, verb) = next_weave(&mut app, &mut wire);
    assert!(matches!(verb, WeaveVerb::Save { ref text, .. } if text.contains("within_limits")));
    wire.answer(save, json!({"saved": true}));
    pumped(
        &mut app,
        |a| matches!(&a.active_sheet, Some(ActiveSheet::Team { weave, .. }) if weave == "delivery"),
    );
    assert!(app.team.new.is_none());
    let start = |v: &WeaveVerb| matches!(v, WeaveVerb::Start { .. });
    let read = READ.with(|r| r.borrow().iter().any(|(_, v)| start(v)));
    let sent = wire
        .calls()
        .into_iter()
        .any(|(_, c)| matches!(c, Call::Weave { verb, .. } if start(&verb)));
    assert!(!read && !sent, "a running team is not started again");
}

#[test]
fn a_team_that_is_not_running_starts_from_new_team() {
    let (_tmp, mut app, mut wire) = with_teams(vec![]);
    let mut view = delivery();
    (view["running"], view["staged"], view["cards"]) = (json!(false), json!([]), json!([]));
    app.clients[0].weaves = vec![view];
    app.team.new = Some(NewTeam {
        step: 3,
        name: Some("delivery".into()),
        each_step: true,
        problems: Some(Vec::new()),
        ..Default::default()
    });
    app.active_sheet = Some(ActiveSheet::NewTeam { project: root() });
    app.dispatch(TeamAct::Next);
    let (start, verb) = next_weave(&mut app, &mut wire);
    assert_eq!(verb, WeaveVerb::Start { folder: "/work/weft".into(), name: "delivery".into() });
    wire.answer(start, json!({"weave": "delivery", "lead": 4}));
    pumped(
        &mut app,
        |a| matches!(&a.active_sheet, Some(ActiveSheet::Team { weave, .. }) if weave == "delivery"),
    );
}

#[test]
fn new_teams_picture_puts_each_state_on_its_own_line_and_the_team_screen_beside_the_app() {
    let (_tmp, mut app, mut wire) = with_teams(vec![delivery()]);
    // The builder's state, as a direct line of its box, or not.
    let own_line = |el: &Element| {
        let node = layer(el, "node builder").expect("the builder's box");
        let state = "■ no news for 10 min";
        assert!(texts(node).iter().any(|t| t == state), "{:?}", texts(node));
        node.children.iter().any(|c| c.text.as_deref() == Some(state))
    };
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    assert!(!own_line(&app.render()), "the team's screen: Claude Code · its state");
    app.dispatch(TeamAct::Settings);
    app.dispatch(TeamAct::ChangeWithAgent);
    let (check, _) = next_weave(&mut app, &mut wire);
    wire.answer(check, json!({"ok": true, "problems": []}));
    pumped(&mut app, |a| a.team.new.as_ref().is_some_and(|n| n.problems.is_some()));
    assert!(own_line(&app.render()), "New team ②: the app, then the state under it");
}

#[test]
fn change_with_your_agent_opens_the_team_on_new_teams_second_step() {
    let (_tmp, mut app, mut wire) = with_teams(vec![delivery()]);
    app.dispatch(TeamAct::Show { project: root(), weave: "delivery".into() });
    app.dispatch(TeamAct::Settings);
    assert!(layer(&app.render(), "btn Change with your agent").is_some(), "on Team settings");
    app.dispatch(TeamAct::ChangeWithAgent);
    assert!(matches!(app.active_sheet, Some(ActiveSheet::NewTeam { .. })));
    let n = app.team.new.as_ref().unwrap();
    assert_eq!((n.step, n.name.as_deref(), n.existing), (2, Some("delivery"), true));
    let (check, verb) = next_weave(&mut app, &mut wire);
    assert!(matches!(verb, WeaveVerb::Check { ref name, .. } if name == "delivery"));
    wire.answer(check, json!({"ok": true, "problems": []}));
    pumped(&mut app, |a| a.team.new.as_ref().is_some_and(|n| n.problems.is_some()));
    let el = app.render();
    assert!(layer(&el, "team diagram").is_some() && layer(&el, "say a change").is_some());
    assert!(layer(&el, "row team delivery").is_some(), "a team there already stays listed");
    std::thread::sleep(std::time::Duration::from_millis(50));
    app.pump();
    let test = |v: &WeaveVerb| matches!(v, WeaveVerb::Test { .. });
    let read = READ.with(|r| r.borrow().iter().any(|(_, v)| test(v)));
    let sent =
        wire.calls().into_iter().any(|(_, c)| matches!(c, Call::Weave { verb, .. } if test(&verb)));
    assert!(!read && !sent, "a running team's trial round runs on the person's word");
    // Back is the team's screen: it has no ①.
    app.dispatch(TeamAct::BackStep);
    assert!(
        matches!(&app.active_sheet, Some(ActiveSheet::Team { weave, .. }) if weave == "delivery")
    );
    assert!(app.team.new.is_none());

    // The agent's screen offers it too, and says no readiness of its inputs.
    let mut view = delivery();
    view["files"] = json!([{"file": "team.md", "text": TEAM_MD, "hash": "h1"},
        {"file": "agents/builder.md", "text": "---\nname: builder\ndoes: d\noutput:\n  expect: e\n---\n", "hash": "b1"}]);
    view["agents"][1]["input"] = json!({"skills": ["deploy-dev"], "tools": [], "mcp": ["linear"]});
    app.clients[0].weaves = vec![view];
    app.state.settings.advanced = true;
    app.dispatch(TeamAct::Agent("builder".into()));
    let el = app.render();
    assert!(layer(&el, "btn Change with your agent").is_some(), "on the agent's screen");
    assert_eq!(texts(layer(&el, "skills deploy-dev").unwrap()), ["deploy-dev", "Remove"]);
    assert_eq!(texts(layer(&el, "mcp linear").unwrap()), ["linear", "Remove"]);
}

#[test]
fn a_new_team_that_reads_runs_its_trial_round_once_on_the_second_step() {
    let (_tmp, mut app, mut wire) = with_teams(vec![]);
    let mut view = delivery();
    (view["running"], view["staged"], view["cards"]) = (json!(false), json!([]), json!([]));
    app.clients[0].weaves = vec![view];
    app.team.new = Some(NewTeam {
        step: 1,
        name: Some("delivery".into()),
        each_step: true,
        ..Default::default()
    });
    app.active_sheet = Some(ActiveSheet::NewTeam { project: root() });
    app.dispatch(TeamAct::Next);
    let (check, verb) = next_weave(&mut app, &mut wire);
    assert!(matches!(verb, WeaveVerb::Check { .. }), "{verb:?}");
    wire.answer(check, json!({"ok": true, "problems": []}));
    let (_, verb) = next_weave(&mut app, &mut wire);
    assert!(matches!(verb, WeaveVerb::Test { ref name, .. } if name == "delivery"), "{verb:?}");
    assert!(layer(&app.render(), "trial ").is_some(), "the round is starting");
}
