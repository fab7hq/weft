//! What stands over an Eval's page: the work it read, how that work's agent
//! stands since, what it found, and what the person decided, each apart.

use serde::{Deserialize, Serialize};

use crate::eval_line::EvalLine;
use crate::session::{Runs, Session};
use crate::sessions::when;
use crate::turns::millis;
use crate::words::{fill, word};
use crate::work::{Eval, Record};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Head {
    /// Its place among its project's Evals.
    pub n: usize,
    /// `<agent>’s work to 11:24 · 3 files`.
    pub scope: String,
    /// How its agent stands; none when that is not known.
    pub agent: Option<String>,
    pub eval: String,
    /// It reads still.
    pub reading: bool,
    /// It ended with nothing read.
    #[serde(default)]
    pub failed: bool,
    pub seal: String,
    /// The person may decide on it.
    pub may_seal: bool,
    /// They rejected it, so the work may be put back.
    pub may_undo: bool,
    /// What it counted and did not read, by kind and folder.
    pub not_read: Vec<crate::skip::NotRead>,
}

/// How the agent of an Eval's work stands now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    Works,
    /// Its turn ended then.
    Finished(i64),
    Ended,
}

/// How the agent of a session stands; `last` is when its session was last
/// added to.
pub fn agent(s: &Session, last: Option<i64>) -> Option<Agent> {
    match (s.runs, s.turn) {
        (Runs::Ended | Runs::Closed, _) => Some(Agent::Ended),
        (_, Some(true)) => Some(Agent::Works),
        (_, Some(false)) => last.map(Agent::Finished),
        _ => None,
    }
}

/// An Eval that read all it had to, as its session's conversation keeps it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Done {
    pub id: String,
    /// When it was done, in milliseconds since the epoch.
    pub at: i64,
    pub found: String,
}

/// Each done Eval of a unit, oldest first.
pub fn done(record: &Record, unit: &str) -> Vec<Done> {
    let of = |e: &&Eval| e.of.as_ref().is_some_and(|of| of.unit == unit);
    let done = record.evals.iter().filter(of).filter_map(|e| {
        Some(Done { id: e.id.clone(), at: millis(e.completed_at.as_deref()?)?, found: e.found()? })
    });
    done.collect()
}

/// How one result of a team's item was read, and what the person decided.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemEval {
    pub eval: String,
    /// When its Eval was opened, in milliseconds since the epoch.
    pub at: i64,
    /// What it found; none while it reads.
    pub found: Option<String>,
    /// It found nothing, and could check everything.
    pub clear: bool,
    /// It ended with nothing read, which `found` says: another may be started.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    /// `accepted`, `rejected · broke something`; none until they decided.
    pub seal: Option<String>,
    pub decision: Option<String>,
}

/// The results of a team's item that an Eval read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Results {
    /// The one it has now.
    pub now: Option<ItemEval>,
    /// Each it had before, newest first.
    pub before: Vec<ItemEval>,
}

/// The unit an Eval of a team's item reads.
pub fn unit_of(item: &str) -> String {
    format!("item:{item}")
}

/// The results of the item `id` that an Eval read: `ready_at` is when it said
/// it had the one it has now.
pub fn results(record: &Record, id: &str, ready_at: Option<i64>) -> Results {
    let unit = unit_of(id);
    let of = |e: &&Eval| !e.voided && e.of.as_ref().is_some_and(|of| of.unit == unit);
    let at = |e: &Eval| millis(&e.opened_at).unwrap_or_default();
    let mut all: Vec<&Eval> = record.evals.iter().filter(of).collect();
    let since = ready_at.unwrap_or(i64::MIN);
    let now = all.pop_if(|e| at(e) >= since);
    let read = |e: &Eval| {
        let sealed = record.seals.iter().rev().find(|s| s.eval.as_deref() == Some(e.id.as_str()));
        let decision = sealed.map(|s| crate::tree::decision(&s.disposition));
        let why = sealed
            .and_then(|s| s.reason.as_ref())
            .map(|r| word(&format!("seal.r.{r}")).to_string());
        let seal = decision.as_ref().map(|d| match why {
            Some(why) => format!("{d} · {why}"),
            None => d.clone(),
        });
        let (found, clear) = match e.failed() {
            true => (Some(word("past.failed").to_string()), false),
            false => crate::past::found(Some(e)),
        };
        let failed = e.failed();
        ItemEval { eval: e.id.clone(), at: at(e), found, clear, failed, seal, decision }
    };
    // One read twice says its last Eval alone.
    let before = all.into_iter().rev().filter(|e| e.completed() && at(e) < since).map(read);
    Results { now: now.map(read), before: before.collect() }
}

/// How many files, in words: `3 files`.
pub fn files(n: usize) -> String {
    match n {
        1 => word("count.file").into(),
        n => fill("count.n_files", &[("n", &n.to_string())]),
    }
}

/// The head of the page of `e`, the work of `harness`: `line` is the Eval
/// line of its session, when that is known.
pub fn head(
    e: &Eval,
    record: &Record,
    (harness, agent): (&str, Option<Agent>),
    line: Option<&EvalLine>,
    (now, zone): (i64, i64),
) -> Head {
    let at = |t: &str| millis(t).map(|t| when(t, now, zone)).unwrap_or_default();
    let began = at(&e.opened_at);
    let work = match harness {
        "" => fill("eval.scope_alone", &[("at", &began)]),
        agent => fill("eval.scope", &[("agent", agent), ("at", &began)]),
    };
    let scope = if e.files > 0 { format!("{work} · {}", files(e.files)) } else { work };
    let read_at = millis(&e.opened_at).unwrap_or_default();
    let agent = agent.map(|a| match a {
        Agent::Works => word("eval.works").into(),
        Agent::Ended => word("session.ended").into(),
        Agent::Finished(t) => {
            let key = if t > read_at { "eval.finished_again" } else { "eval.finished" };
            fill(key, &[("at", &when(t, now, zone))])
        }
    });
    let moved = matches!(line, Some(EvalLine::More { eval, .. }) if *eval == e.id);
    let (eval, reading) = match e.found() {
        Some(found) if moved => (fill("eval.as_of", &[("found", &found), ("at", &began)]), false),
        Some(found) => (found, false),
        None if e.voided => (word("eval.stopped").into(), false),
        None if e.failed() => {
            let at = at(e.failed_at.as_deref().unwrap_or_default());
            (fill("eval.failed", &[("at", &at)]), false)
        }
        None => (word("eval.reading").into(), true),
    };
    let sealed = record.seals.iter().rev().find(|s| s.eval.as_deref() == Some(e.id.as_str()));
    let seal = sealed.map_or_else(
        || word("eval.no_seal").to_string(),
        |s| format!("{} {}", crate::tree::decision(&s.disposition), at(&s.at)),
    );
    let may_seal = e.of.is_some() && e.completed() && !e.voided && sealed.is_none();
    let may_undo = e.of.as_ref().is_some_and(|of| of.unit.starts_with("session:"))
        && sealed.is_some_and(|s| s.disposition == "rejected");
    let not_read = e.not_read.clone();
    let failed = e.failed();
    Head { n: e.n, scope, agent, eval, reading, failed, seal, may_seal, may_undo, not_read }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::work::record;

    fn event(kind: &str, id: &str, minute: u32, data: Value) -> Value {
        let time = format!("2026-12-20T11:{minute:02}:00.000Z");
        json!({"type": kind, "id": id, "time": time, "data": data, "links": [
            {"rel": "seals", "id": "evl_1"}]})
    }

    #[test]
    fn a_units_done_evals_are_kept_in_its_conversation() {
        let basis = |unit: &str| json!({"basis": {"unit": unit, "revision": "r"}, "files": 1});
        let events = [
            event("eval.opened", "evl_1", 24, basis("session:a")),
            event("eval.completed", "evl_1", 26, json!({"report": {"faults": 2}})),
            event("eval.opened", "evl_2", 30, basis("session:b")),
            event("eval.completed", "evl_2", 31, json!({"report": {"faults": 0}})),
            event("eval.opened", "evl_3", 40, basis("session:a")),
        ];
        let at = millis("2026-12-20T11:26:00.000Z").unwrap();
        let one = Done { id: "evl_1".into(), at, found: "2 to look at".into() };
        assert_eq!(done(&record(&events), "session:a"), [one]);
    }

    #[test]
    fn an_items_results_before_the_one_it_has_now_keep_their_eval_and_decision() {
        let basis = json!({"basis": {"unit": "item:i1", "revision": "r"}, "files": 1});
        let sealed = json!({"disposition": "rejected", "reason": "broke_something"});
        let mut events = vec![
            event("eval.opened", "evl_1", 10, basis.clone()),
            event("eval.completed", "evl_1", 12, json!({"report": {"faults": 1}})),
            event("seal.created", "sel_1", 15, sealed),
        ];
        let at = |minute: u32| millis(&format!("2026-12-20T11:{minute:02}:00.000Z")).unwrap();
        let first = ItemEval {
            eval: "evl_1".into(),
            at: at(10),
            found: Some("1 found".into()),
            clear: false,
            failed: false,
            seal: Some("rejected · broke something".into()),
            decision: Some("rejected".into()),
        };
        let got = results(&record(&events), "i1", Some(at(9)));
        assert_eq!(got, Results { now: Some(first.clone()), before: vec![] });

        // Done again: the first keeps its Eval, the second has none yet.
        let got = results(&record(&events), "i1", Some(at(20)));
        assert_eq!(got, Results { now: None, before: vec![first.clone()] });

        events.push(event("eval.opened", "evl_2", 21, basis));
        let got = results(&record(&events), "i1", Some(at(20)));
        let now = got.now.unwrap();
        assert_eq!((now.eval.as_str(), now.found, now.seal), ("evl_2", None, None));
        assert_eq!(got.before, [first]);
    }

    #[test]
    fn the_work_the_eval_and_the_decision_are_said_apart() {
        let basis = json!({"unit": "session:a", "revision": "r"});
        let mut events =
            vec![event("eval.opened", "evl_1", 24, json!({"basis": basis, "files": 3}))];
        let at = |minute: u32| millis(&format!("2026-12-20T11:{minute:02}:00.000Z")).unwrap();
        let say = |events: &[Value], agent: Agent, line: Option<EvalLine>| {
            let r = record(events);
            head(&r.evals[0], &r, ("claude", Some(agent)), line.as_ref(), (at(59), 0))
        };
        let h = say(&events, Agent::Finished(at(24)), None);
        assert_eq!(h.scope, "claude’s work to 11:24 · 3 files");
        assert_eq!(h.agent.as_deref(), Some("finished 11:24"));
        assert_eq!((h.eval.as_str(), h.reading, h.may_seal), ("reading", true, false));
        assert_eq!(h.seal, "none yet");

        let report = json!({"report": {"faults": 5, "cannot_settle": 1}});
        events.push(event("eval.completed", "evl_1", 30, report));
        let h = say(&events, Agent::Works, None);
        assert_eq!(h.agent.as_deref(), Some("working"));
        assert_eq!((h.eval.as_str(), h.may_seal), ("5 to look at, 1 not checked", true));

        // What was read is of then; the person may decide on it all the same.
        let more = EvalLine::More { eval: "evl_1".into(), files: 2 };
        let h = say(&events, Agent::Finished(at(52)), Some(more));
        assert_eq!(h.agent.as_deref(), Some("finished again 11:52"));
        assert_eq!(h.eval, "5 to look at, 1 not checked, as of 11:24");
        assert!(h.may_seal);

        let r = record(&events);
        let h = head(&r.evals[0], &r, ("", None), None, (at(59), 0));
        assert_eq!(h.scope, "work to 11:24 · 3 files", "whose work is not known");

        events.push(event("seal.created", "sel_1", 55, json!({"disposition": "rejected"})));
        let h = say(&events, Agent::Ended, None);
        assert_eq!((h.seal.as_str(), h.may_seal), ("rejected 11:55", false));
        assert!(h.may_undo);
        assert_eq!(h.agent.as_deref(), Some("ended"));
    }

    /// One that read nothing is no result: no Seal, and another may be made.
    #[test]
    fn an_eval_that_failed_is_said_and_is_nothing_to_decide_on() {
        let basis = json!({"basis": {"unit": "item:i1", "revision": "r"}, "files": 1});
        let events = [
            event("eval.opened", "evl_1", 24, basis),
            event("eval.failed", "evl_1", 39, json!({"why": "no_answer"})),
        ];
        let r = record(&events);
        let at = millis("2026-12-20T11:59:00.000Z").unwrap();
        let h = head(&r.evals[0], &r, ("claude", None), None, (at, 0));
        assert_eq!((h.eval.as_str(), h.failed, h.reading), ("failed 11:39", true, false));
        assert!(!h.may_seal && !h.may_undo);
        assert_eq!(r.to_decide().count(), 0);
        let now = results(&r, "i1", None).now.unwrap();
        assert_eq!((now.found.as_deref(), now.failed, now.clear), (Some("failed"), true, false));
    }
}
