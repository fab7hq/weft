//! When a run is done, and what holds it.

use serde_json::{Value, json};
use weft_proto::{Call, WeaveVerb};

use super::{Daemon, HELPER_MD, TEAM_MD, act, item_in, until};

fn ask(agent: &str, after: Option<&str>, text: &str) -> WeaveVerb {
    WeaveVerb::Ask {
        agent: agent.into(),
        from: None,
        after: after.map(str::to_string),
        text: text.into(),
        build: None,
    }
}

fn ready(item: &str, without: &[&str], not_done: bool) -> WeaveVerb {
    WeaveVerb::Ready {
        item: item.into(),
        text: "Said.".into(),
        without: without.iter().map(|a| a.to_string()).collect(),
        not_done,
    }
}

/// The team `demo` with these lines in its `team.md`, a `helper` and a
/// `checker` that changes nothing, and its lead's pane.
fn team(lines: &str) -> (Daemon, u32) {
    let team = TEAM_MD.replace("starts_work: true\n", &format!("starts_work: true\n{lines}"));
    let mut d = Daemon::with_weave(&team);
    let checker = HELPER_MD
        .replace("name: helper", "name: checker")
        .replace("harness: claude-code\n", "harness: claude-code\n  changes: nothing\n");
    std::fs::write(d.root.join(".fab7/weaves/demo/agents/checker.md"), checker).unwrap();
    let path = d.root.display().to_string();
    d.call(Call::Open { path, rows: 24, cols: 80, raw: false }).unwrap();
    let lead = d.start_demo();
    d.typed(lead, "then wait for what wakes you.");
    (d, lead)
}

/// The item and the step of a new ask.
fn sent(d: &mut Daemon, lead: u32, verb: WeaveVerb) -> (String, String) {
    let said = d.lead_verb(lead, verb).unwrap();
    assert_eq!(said["state"], "sent", "{said}");
    (said["item"].as_str().unwrap().into(), said["step"].as_str().unwrap().into())
}

#[test]
fn a_run_is_done_once_when_every_step_it_was_asked_has_reported() {
    let (mut d, lead) = team("");
    let (item, step) = sent(&mut d, lead, ask("helper", None, "Write it."));
    assert_eq!(d.lead_verb(lead, ready(&item, &[], false)), Err("not_settled".into()));
    let past = d.lead_verb(lead, ready(&item, &["helper"], false));
    assert_eq!(past, Err("not_settled".into()), "never past a step that may come");
    d.reported(&step, "Written.");
    let (_, check) = sent(&mut d, lead, ask("checker", Some(&item), "Check it."));
    assert_eq!(d.lead_verb(lead, ready(&item, &[], false)), Err("not_settled".into()));
    d.reported(&check, "It holds.");
    for _ in 0..2 {
        assert_eq!(d.lead_verb(lead, ready(&item, &[], false)).unwrap()["state"], "done");
    }
    let state = d.state();
    assert_eq!(item_in(&state, &item)["said"], "Said.");
    assert_eq!((&state["cards"], &state["friction"]), (&json!([]), &json!([])));
    assert_eq!((&state["coach"]["due"], &state["coach"]["round"]), (&Value::Null, &json!(false)));
    assert!(d.ledger().iter().all(|e| e["type"] != "eval.opened"), "no review of its own");
}

#[test]
fn a_step_taken_back_holds_its_run_until_it_is_asked_again_or_left_out() {
    let (mut d, lead) = team("limits:\n  agents_at_once: 1\n");
    let (item, step) = sent(&mut d, lead, ask("helper", None, "Write it."));
    let take_back = |d: &mut Daemon| {
        let queued = d.lead_verb(lead, ask("checker", Some(&item), "Check it.")).unwrap();
        assert_eq!(queued["state"], "queued", "{queued}");
        let step = queued["id"].as_str().unwrap().to_string();
        d.lead_verb(lead, WeaveVerb::Unask { step }).unwrap();
    };
    take_back(&mut d);
    d.reported(&step, "Written.");
    assert_eq!(d.lead_verb(lead, ready(&item, &[], false)), Err("not_settled".into()));
    assert_eq!(
        item_in(&d.state(), &item)["cancelled"],
        json!([{"agent": "checker", "why": "cancelled"}])
    );

    // Asked again, it is no longer missing.
    let (_, check) = sent(&mut d, lead, ask("checker", Some(&item), "Check it now."));
    assert_eq!(item_in(&d.state(), &item)["cancelled"], json!([]));
    take_back(&mut d);
    d.reported(&check, "It holds.");
    assert_eq!(d.lead_verb(lead, ready(&item, &["nobody"], false)), Err("unknown_agent".into()));
    let done = d.lead_verb(lead, ready(&item, &["checker"], false)).unwrap();
    assert_eq!(done["state"], "done");
    assert_eq!(item_in(&d.state(), &item)["without"], json!(["checker"]));
}

#[test]
fn a_failed_step_holds_its_run_until_another_takes_its_place() {
    let (mut d, lead) = team("");
    let (item, step) = sent(&mut d, lead, ask("helper", None, "Write it."));
    // Sent again once, it fails for good.
    for _ in 0..2 {
        let now = item_in(&d.state(), &item)["steps"][0]["id"].as_str().unwrap().to_string();
        d.step_ends(&now, "API error", Some("failed"));
        until("it failed", || d.state()["held"] == true);
        d.call(act("weave.resume", &"demo".into(), None)).unwrap();
        until("it goes on", || d.state()["held"] == false);
    }
    assert_eq!(d.lead_verb(lead, ready(&item, &[], false)), Err("not_settled".into()));
    let (_, again) = sent(&mut d, lead, ask("helper", Some(&item), "Write it again."));
    assert_ne!(step, again);
    d.reported(&again, "Written.");
    assert_eq!(d.lead_verb(lead, ready(&item, &[], false)).unwrap()["state"], "done");
    assert_eq!(item_in(&d.state(), &item)["steps"][0]["state"], "failed", "it stays on record");
}

#[test]
fn a_step_the_person_has_not_answered_or_dropped_holds_its_run() {
    let (mut d, _) = team("");
    let checker = d.root.join(".fab7/weaves/demo/agents/checker.md");
    let text = std::fs::read_to_string(&checker).unwrap();
    std::fs::write(&checker, text.replace("  changes: nothing\n", "  needs_me: true\n")).unwrap();
    d.stop_now();
    let lead = d.start_demo();
    d.typed(lead, "then wait for what wakes you.");
    let (item, step) = sent(&mut d, lead, ask("helper", None, "Write it."));
    d.reported(&step, "Written.");
    let staged = d.lead_verb(lead, ask("checker", Some(&item), "Merge it.")).unwrap();
    assert_eq!(staged["state"], "staged", "{staged}");
    let without = ready(&item, &["checker"], false);
    assert_eq!(d.lead_verb(lead, without.clone()), Err("not_settled".into()), "no way past it");
    d.call(act("weave.drop", &staged["staged"], None)).unwrap();
    assert_eq!(d.lead_verb(lead, ready(&item, &[], false)), Err("not_settled".into()));
    assert_eq!(d.lead_verb(lead, without).unwrap()["state"], "done");
}

#[test]
fn a_run_at_its_limit_or_short_of_its_teams_steps_is_not_done_by_itself() {
    let (mut d, lead) = team("auto_eval: true\nlimits:\n  steps_per_item: 1\n");
    let (item, step) = sent(&mut d, lead, ask("helper", None, "Write it."));
    d.reported(&step, "Written, with a fault.");
    for _ in 0..2 {
        let more = d.lead_verb(lead, ask("helper", Some(&item), "Fix the fault."));
        assert_eq!(more, Err("over_limit".into()));
    }
    assert_eq!(d.lead_verb(lead, ready(&item, &[], false)), Err("not_settled".into()));
    assert_eq!(d.lead_verb(lead, ready(&item, &[], true)).unwrap()["state"], "not_done");
    let state = d.state();
    let found = item_in(&state, &item);
    assert_eq!((&found["state"], &found["said"]), (&json!("not_done"), &json!("Said.")));
    assert_eq!(found["cancelled"], json!([{"agent": "helper", "why": "over_limit"}]));
    assert_eq!(state["friction"][2]["kind"], "not_done", "{state}");
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(d.ledger().iter().all(|e| e["type"] != "eval.opened"), "no review of what is not done");

    let (mut d, lead) = team("steps:\n  - helper\n  - checker\n");
    let (item, step) = sent(&mut d, lead, ask("helper", None, "Write it."));
    d.reported(&step, "Written.");
    let left = d.lead_verb(lead, ready(&item, &[], false));
    assert_eq!(left, Err("not_settled".into()), "its checker was never asked");
    assert_eq!(d.lead_verb(lead, ready(&item, &["checker"], false)).unwrap()["state"], "done");
}
