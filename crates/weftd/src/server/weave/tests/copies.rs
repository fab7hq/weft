//! A step run once for each of many: each copy is a worker of its own, by
//! name, and the step after them waits for every one.

use serde_json::{Value, json};
use weft_proto::{Call, WeaveVerb};

use super::{Daemon, HELPER_MD, TEAM_MD, act, item_in, kill, read_when, until};

fn ask(agent: &str, after: Option<&str>, text: &str) -> WeaveVerb {
    WeaveVerb::Ask {
        agent: agent.into(),
        from: None,
        after: after.map(str::to_string),
        text: text.into(),
        build: None,
    }
}

/// `helper` once for each stock, then `checker`, with these limits.
fn team(limits: &str) -> (Daemon, u32) {
    let steps = "steps:\n  - agent: helper\n    for_each: stock\n  - checker\n";
    let team =
        TEAM_MD.replace("starts_work: true\n", &format!("starts_work: true\n{limits}{steps}"));
    let mut d = Daemon::with_weave(&team);
    let checker = HELPER_MD.replace("name: helper", "name: checker");
    std::fs::write(d.root.join(".fab7/weaves/demo/agents/checker.md"), checker).unwrap();
    let path = d.root.display().to_string();
    d.call(Call::Open { path, rows: 24, cols: 80, raw: false }).unwrap();
    let lead = d.start_demo();
    d.typed(lead, "then wait for what wakes you.");
    (d, lead)
}

fn said(d: &mut Daemon, lead: u32, agent: &str, after: Option<&str>, text: &str) -> Value {
    d.lead_verb(lead, ask(agent, after, text)).unwrap()
}

fn steps(d: &Daemon, item: &str) -> Vec<Value> {
    item_in(&d.state(), item)["steps"].as_array().unwrap().clone()
}

/// Two copies at work on one item, each typed its words: the item, and each
/// one's step.
fn two(d: &mut Daemon, lead: u32) -> (String, String, String) {
    let first = said(d, lead, "helper", None, "Stock one.");
    let item = first["item"].as_str().unwrap().to_string();
    let second = said(d, lead, "helper", Some(&item), "Stock two.");
    assert_eq!((&first["agent"], &second["agent"]), (&json!("helper.1"), &json!("helper.2")));
    for (i, words) in ["Stock one.", "Stock two."].iter().enumerate() {
        d.typed(steps(d, &item)[i]["pane"].as_u64().unwrap() as u32, words);
    }
    let id = |v: &Value| v["step"].as_str().unwrap().to_string();
    (item, id(&first), id(&second))
}

#[test]
fn the_lead_is_told_how_to_name_a_copy() {
    let (d, lead) = team("");
    let typed = d.typed(lead, "then wait for what wakes you.");
    for said in
        ["side by side: each weft ask helper is a new one", "weft ask helper.2 --after <item>"]
    {
        assert!(typed.contains(said), "{said}: {typed}");
    }
}

#[test]
fn a_follow_up_goes_to_the_copy_it_names_in_its_own_session() {
    let (mut d, lead) = team("");
    let (item, one, two) = two(&mut d, lead);
    d.reported(&one, "One done.");
    d.reported(&two, "Two done.");
    said(&mut d, lead, "helper.1", Some(&item), "More on one.");
    let new = said(&mut d, lead, "helper", Some(&item), "Stock three.");
    assert_eq!(new["agent"], "helper.3");
    let steps = steps(&d, &item);
    assert_eq!(steps[2]["pane"], steps[0]["pane"], "the first copy's own pane");
    assert_eq!((&steps[2]["agent"], &steps[2]["worker"]), (&json!("helper"), &json!(1)));
    assert!(steps[..3].iter().all(|s| s["pane"] != steps[3]["pane"]), "a new copy, a new pane");

    let unknown = d.lead_verb(lead, ask("helper.9", Some(&item), "Who?"));
    assert_eq!(unknown, Err("unknown_agent".into()));
    let nowhere = d.lead_verb(lead, ask("helper.1", None, "Where?"));
    assert_eq!(nowhere, Err("unknown_agent".into()), "a copy is on an item");
    let not_one = d.lead_verb(lead, ask("checker.1", Some(&item), "Which?"));
    assert_eq!(not_one, Err("unknown_agent".into()));
}

#[test]
fn the_step_after_them_waits_for_a_copy_still_in_the_queue() {
    let (mut d, lead) = team("limits:\n  agents_at_once: 1\n");
    let first = said(&mut d, lead, "helper", None, "Stock one.");
    let item = first["item"].as_str().unwrap().to_string();
    let queued = said(&mut d, lead, "helper", Some(&item), "Stock two.");
    assert_eq!((&queued["state"], &queued["agent"]), (&json!("queued"), &json!("helper.2")));
    let check = said(&mut d, lead, "checker", Some(&item), "Check both.");
    assert_eq!((&check["state"], &check["why"]), (&json!("queued"), &json!("after")));

    d.reported(first["step"].as_str().unwrap(), "One done.");
    until("the second copy goes first", || steps(&d, &item).len() == 2);
    let second = steps(&d, &item)[1].clone();
    assert_eq!((&second["agent"], &second["worker"]), (&json!("helper"), &json!(2)));
    d.reported(second["id"].as_str().unwrap(), "Two done.");
    until("then the checker", || steps(&d, &item).len() == 3);
    assert_eq!(steps(&d, &item)[2]["agent"], "checker");
}

/// A copy whose app exits twice ends its step: the person and the lead are
/// told, and the step after the copies is the person's to send without it,
/// until that copy is asked again.
#[test]
fn a_copy_that_exits_twice_ends_and_the_person_says_whether_to_go_on_without_it() {
    let (mut d, lead) = team("limits:\n  steps_per_item: 8\n");
    let (item, one, _) = two(&mut d, lead);
    let check = said(&mut d, lead, "checker", Some(&item), "Check both.");
    assert_eq!(check["why"], "after");
    d.reported(&one, "One done.");
    let pane = steps(&d, &item)[1]["pane"].as_u64().unwrap() as u32;
    kill(&d, pane);
    let log = d.dir.path().join(format!("log-{pane}"));
    read_when(&log, |l| l.contains("loads"));
    assert_eq!(d.state()["staged"], json!([]), "restarted: still at work");
    kill(&d, pane);
    until("its step ends", || steps(&d, &item)[1]["state"] == "stopped");
    until("the checker waits for the person", || !d.state()["staged"][0].is_null());
    let state = d.state();
    assert_eq!(state["staged"][0]["why"], "lost");
    assert_eq!(state["staged"][0]["lost"], json!(["helper.2"]));
    assert_eq!(state["cards"][0]["kind"], "exited", "the person is told");
    let mail = d.root.join(".fab7/weft/weave/demo/mail.jsonl");
    read_when(&mail, |t| t.contains("exited again: helper.2 on item"));

    // A new copy takes no one's place; that one asked again does.
    let third = said(&mut d, lead, "helper", Some(&item), "Stock three.");
    assert_eq!(third["agent"], "helper.3");
    d.reported(third["step"].as_str().unwrap(), "Three done.");
    until("still the person's", || !d.state()["staged"][0].is_null());
    let again = said(&mut d, lead, "helper.2", Some(&item), "Stock two, again.");
    let state = d.state();
    assert_eq!((&state["staged"], &state["cards"]), (&json!([]), &json!([])), "nothing to ask");
    assert_eq!(state["queued"][0]["agent"], "checker");
    d.reported(again["step"].as_str().unwrap(), "Two done.");
    until("the checker goes", || steps(&d, &item).last().unwrap()["agent"] == "checker");
}

/// A native copy asked again in place of a lost one, then taken back, leaves
/// it lost: the step after them is still the person's.
#[test]
fn a_copy_asked_again_and_taken_back_is_as_lost_as_it_was() {
    let order = "steps:\n  - agent: helper\n    for_each: stock\n  - checker\n";
    let team = TEAM_MD.replace(
        "starts_work: true\n",
        &format!("starts_work: true\nlimits:\n  steps_per_item: 8\n{order}"),
    );
    let mut d = Daemon::with_weave(&team);
    let agents = d.root.join(".fab7/weaves/demo/agents");
    let native = HELPER_MD.replace("harness: claude-code", "runs: native");
    std::fs::write(agents.join("helper.md"), native).unwrap();
    let checker = HELPER_MD.replace("name: helper", "name: checker");
    std::fs::write(agents.join("checker.md"), checker).unwrap();
    let lead = d.start_demo();
    d.typed(lead, "then wait for what wakes you.");
    let first = said(&mut d, lead, "helper", None, "Stock one.");
    let item = first["item"].as_str().unwrap().to_string();
    let hook = |d: &Daemon, forward: &str| weft_core::signal::Sent {
        state: None,
        forward: Some(forward.into()),
        agent: Some("helper".into()),
        child: Some("a9".into()),
        ..d.hook(lead, "lead-1", "working")
    };
    d.signal(weft_core::signal::Sent {
        prompt: Some(first["prompt"].as_str().unwrap().into()),
        ..hook(&d, "native_spawn")
    });
    d.signal(hook(&d, "native_child"));
    until("tied", || steps(&d, &item)[0]["child"] == "a9");
    d.signal(hook(&d, "native_stop"));
    until("stopped", || steps(&d, &item)[0]["state"] == "stopped");

    let again = said(&mut d, lead, "helper.1", Some(&item), "Stock one, again.");
    assert_eq!(steps(&d, &item)[0]["replaced"], true);
    let step = again["step"].as_str().unwrap().to_string();
    d.lead_verb(lead, WeaveVerb::Unask { step }).unwrap();
    let now = d.state();
    assert_eq!(item_in(&now, &item)["steps"][0]["replaced"], false, "lost again");
    assert_eq!(item_in(&now, &item)["cancelled"], json!([]), "one thing missing, not two");
    let check = said(&mut d, lead, "checker", Some(&item), "Check it.");
    assert_eq!((&check["state"], &check["why"]), (&json!("staged"), &json!("lost")));
}

#[test]
fn the_person_may_send_the_step_without_a_lost_copy_and_the_run_names_it() {
    let (mut d, lead) = team("");
    let (item, one, two) = two(&mut d, lead);
    d.reported(&one, "One done.");
    for _ in 0..2 {
        let now = steps(&d, &item)[1]["id"].as_str().unwrap().to_string();
        d.step_ends(&now, "API error", Some("failed"));
        until("it failed", || d.state()["held"] == true);
        d.call(act("weave.resume", &"demo".into(), None)).unwrap();
        until("it goes on", || d.state()["held"] == false);
    }
    assert_ne!(steps(&d, &item)[1]["id"], json!(two), "sent again once");
    let check = said(&mut d, lead, "checker", Some(&item), "Check them.");
    assert_eq!((&check["state"], &check["why"]), (&json!("staged"), &json!("lost")));
    assert_eq!(check["lost"], json!(["helper.2"]));
    d.call(act("weave.send", &check["staged"], None)).unwrap();
    let sent = steps(&d, &item)[2].clone();
    assert_eq!(sent["agent"], "checker");
    d.reported(sent["id"].as_str().unwrap(), "It holds.");

    let ready = |without: &[&str]| WeaveVerb::Ready {
        item: item.clone(),
        text: "Said.".into(),
        without: without.iter().map(|w| w.to_string()).collect(),
        not_done: false,
    };
    assert_eq!(d.lead_verb(lead, ready(&[])), Err("not_settled".into()));
    assert_eq!(d.lead_verb(lead, ready(&["helper.1"])), Err("not_settled".into()));
    assert_eq!(d.lead_verb(lead, ready(&["helper.2"])).unwrap()["state"], "done");
}
