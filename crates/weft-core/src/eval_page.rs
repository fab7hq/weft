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
    Head { n: e.n, scope, agent, eval, reading, seal, may_seal, may_undo, not_read }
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
}
