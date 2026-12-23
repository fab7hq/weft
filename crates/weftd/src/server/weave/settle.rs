//! What keeps a run from being done: each step it was asked, or its team
//! asks of every run, that has not come to an end.

use serde_json::{Value, json};

use super::{Item, Running, Step, ended, native_open, one_of};

/// What stands between a run and its end.
pub(super) struct Left {
    pub agent: String,
    pub step: Option<String>,
    /// `at_work`, `sending`, `unproven`, `not_sent`, `unconfirmed`, `queued`
    /// or `needs_you` while it may still come; `failed`, `stopped`,
    /// `not_the_ask`, `exited`, `cancelled`, `over_limit` or `not_asked` when
    /// it will not.
    pub why: &'static str,
}

/// What a run's end still waits for. The lead may end it `without` an agent
/// whose step will not come, never past one that may.
pub(super) fn unsettled(running: &Running, item: &Item, without: &[String]) -> Vec<Left> {
    let steps = item.steps.iter().filter(|s| !s.replaced);
    let mut left: Vec<Left> = steps.filter_map(|s| of_step(running, s)).collect();
    let mine = |i: &Option<String>| i.as_ref() == Some(&item.id);
    let waiting = |s: &super::Staged, why| Left { agent: s.who(), step: Some(s.id.clone()), why };
    left.extend(running.queued.iter().filter(|q| mine(&q.item)).map(|q| waiting(q, "queued")));
    left.extend(running.staged.iter().filter(|s| mine(&s.item)).map(|s| waiting(s, "needs_you")));

    // An agent given up is every copy of it.
    let gives_up =
        |who: &str| without.iter().any(|w| w == who || who.starts_with(&format!("{w}.")));
    left.retain(|l| may_come(l.why) || !gives_up(&l.agent));
    for c in &item.cancelled {
        let agent = c["agent"].as_str().unwrap_or_default();
        if !gives_up(agent) {
            let why = one_of(&c["why"], &["cancelled", "over_limit"]);
            left.push(Left { agent: agent.into(), step: None, why });
        }
    }
    for step in running.folder.team.steps() {
        let asked = item.steps.iter().any(|s| s.agent == step.agent)
            || left
                .iter()
                .any(|l| l.agent == step.agent || l.agent.starts_with(&format!("{}.", step.agent)));
        if !asked && !gives_up(&step.agent) {
            left.push(Left { agent: step.agent.clone(), step: None, why: "not_asked" });
        }
    }
    left
}

fn of_step(running: &Running, s: &Step) -> Option<Left> {
    let why = match s.state {
        "reported" | "superseded" => return None,
        _ if running.exited.contains(&s.pane) => "exited",
        "delivered" => "at_work",
        // Its subagent works on whatever words it was handed.
        "not_the_ask" if native_open(s) => "at_work",
        _ if ended(s) && !matches!(s.state, "failed" | "stopped" | "not_the_ask") => "stopped",
        other => other,
    };
    Some(Left { agent: s.who(), step: Some(s.id.clone()), why })
}

fn may_come(why: &str) -> bool {
    let coming =
        ["at_work", "sending", "unproven", "not_sent", "unconfirmed", "queued", "needs_you"];
    coming.contains(&why)
}

/// Why a run is not done, and what its lead may do of it.
pub(super) fn said(item: &str, left: &[Left]) -> String {
    let each: Vec<String> = left
        .iter()
        .map(|l| {
            let step = l.step.as_ref().map(|s| format!(" ({s})")).unwrap_or_default();
            format!("{}{step} {}", l.agent, in_words(l.why))
        })
        .collect();
    let mut said = format!("item {item} is not done: {}.", each.join("; "));
    if left.iter().any(|l| may_come(l.why)) {
        said += " Wait for what may still come.";
    }
    if let Some(l) = left.iter().find(|l| !may_come(l.why)) {
        said += &format!(
            " Ask again what will not, or end without it: weft ready --item {item} --without {} \
             \"<what was done, and why without it>\".",
            l.agent
        );
    }
    said + &format!(
        " If it ends here: weft ready --item {item} --not-done \"<what is left, and why>\"."
    )
}

fn in_words(why: &str) -> &'static str {
    match why {
        "at_work" => "is at work",
        "sending" => "was not said to have received its step yet",
        "unproven" | "unconfirmed" => "may not have received its step: the person decides",
        "not_sent" => "has its step waiting, unsent, for the person",
        "queued" => "has a step queued",
        "needs_you" => "has a step waiting for the person's Send",
        "failed" => "failed its step",
        "stopped" => "was stopped before its report",
        "not_the_ask" => "received other words than its step",
        "exited" => "exited before its report",
        "over_limit" => "was refused its step: the item is at its limit",
        "not_asked" => "is a step of every item, and was never asked",
        _ => "had its step taken back",
    }
}

/// A step `agent` was to have on `item` will not come: `why` it will not.
pub(super) fn cancel(running: &mut Running, item: Option<&str>, agent: &str, why: &str) {
    let found = running.items.iter_mut().find(|i| Some(i.id.as_str()) == item);
    let Some(found) = found else { return };
    let said = cancelled(agent, why);
    // The same step refused twice is one step.
    if why != "over_limit" || !found.cancelled.contains(&said) {
        found.cancelled.push(said);
    }
}

pub(super) fn cancelled(agent: &str, why: &str) -> Value {
    json!({"agent": agent, "why": why})
}

/// Whether a step ended with no report, and none took its place.
pub(super) fn lost(s: &Step) -> bool {
    !s.replaced && matches!(s.state, "failed" | "stopped" | "not_the_ask") && !native_open(s)
}

/// A step to `who` takes the place of one that will not come, if any: the
/// pane of the lost step it replaces.
pub(super) fn replace(item: &mut Item, who: &str) -> Option<u32> {
    if let Some(i) = item.cancelled.iter().position(|c| c["agent"] == who) {
        item.cancelled.remove(i);
        return None;
    }
    let s = item.steps.iter_mut().find(|s| s.who() == who && lost(s))?;
    s.replaced = true;
    Some(s.pane)
}
