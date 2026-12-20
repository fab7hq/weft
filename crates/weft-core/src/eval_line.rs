//! The line of a session's Eval, above its message field: what there is for an
//! Eval to check, or what the last one came to. It stands on the project's
//! record and on the files the session has changed since its last Eval.

use serde::{Deserialize, Serialize};

use crate::turns::millis;
use crate::words::{fill, word};
use crate::work::Record;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum EvalLine {
    /// It has changed no file yet.
    #[default]
    Nothing,
    /// It works or waits for the person: the files still move.
    Works,
    /// It has changed files no Eval has read.
    Check { files: usize },
    /// An Eval reads, since this time.
    Reading { eval: String, files: usize, since: i64 },
    /// What the last Eval found; nothing changed since.
    Found { eval: String, faults: usize, unchecked: usize },
    /// Files changed since the last Eval.
    More { eval: String, files: usize },
    /// The person stopped the last one at this time.
    Stopped { at: i64, files: usize },
}

/// A unit's line: `files` is how many it changed since its last completed
/// Eval.
pub fn line(record: &Record, unit: &str, files: usize) -> EvalLine {
    let of = |e: &&crate::work::Eval| e.of.as_ref().is_some_and(|of| of.unit == unit);
    let mut evals = record.evals.iter().filter(of).rev().peekable();
    let newest = evals.peek().copied();
    if let Some(e) = newest.filter(|e| !e.completed() && !e.voided) {
        let since = millis(&e.opened_at).unwrap_or_default();
        return EvalLine::Reading { eval: e.id.clone(), files: e.files, since };
    }
    let at = newest.filter(|e| !e.completed()).and_then(|e| millis(e.voided_at.as_deref()?));
    if let Some(at) = at.filter(|_| files > 0) {
        return EvalLine::Stopped { at, files };
    }
    let last = evals.find(|e| !e.voided).and_then(|e| Some((e.id.clone(), e.report?)));
    match last {
        None if files > 0 => EvalLine::Check { files },
        None => EvalLine::Nothing,
        Some((eval, _)) if files > 0 => EvalLine::More { eval, files },
        Some((eval, r)) => EvalLine::Found {
            eval,
            faults: r.faults + r.against_decisions + r.earlier_open,
            unchecked: r.cannot_settle,
        },
    }
}

fn n(key: &str, n: usize) -> String {
    let key = if n == 1 { format!("{key}_one") } else { key.to_string() };
    fill(&key, &[("n", &n.to_string())])
}

/// How long something has gone on: `1:18`.
pub fn clock(ms: i64) -> String {
    let s = (ms / 1000).max(0);
    format!("{}:{:02}", s / 60, s % 60)
}

impl EvalLine {
    /// The Eval the line opens.
    pub fn eval(&self) -> Option<&str> {
        match self {
            EvalLine::Reading { eval, .. }
            | EvalLine::Found { eval, .. }
            | EvalLine::More { eval, .. } => Some(eval),
            _ => None,
        }
    }

    /// Whether an Eval can be started.
    pub fn ready(&self) -> bool {
        matches!(self, EvalLine::Check { .. } | EvalLine::More { .. } | EvalLine::Stopped { .. })
    }

    /// The line in words, for the session of `agent`: `now` and what is in
    /// the record are UTC, `zone` this machine's distance from it.
    pub fn said(&self, agent: &str, now: i64, zone: i64) -> String {
        match self {
            EvalLine::Nothing => word("evline.nothing").into(),
            EvalLine::Works => fill("evline.works", &[("agent", agent)]),
            EvalLine::Check { files } => n("evline.check", *files),
            EvalLine::Reading { files, since, .. } => {
                format!("{} · {}", n("evline.reading", *files), clock(now - since))
            }
            EvalLine::Found { faults, unchecked, .. } => found(*faults, *unchecked),
            EvalLine::More { files, .. } => n("evline.more", *files),
            EvalLine::Stopped { at, files } => {
                let at = crate::turns::stamp(at + zone);
                let stopped = fill("evline.stopped", &[("at", &at[11..16])]);
                format!("{stopped} · {}", n("evline.check", *files))
            }
        }
    }

    /// The same on the page of the Eval `on`, which says itself what it found.
    pub fn said_on(&self, on: &str, agent: &str, now: i64, zone: i64) -> String {
        match self {
            EvalLine::Found { eval, .. } if eval == on => word("evline.same").into(),
            EvalLine::More { eval, files } if eval == on => n("evline.more_here", *files),
            _ => self.said(agent, now, zone),
        }
    }
}

/// What an Eval found, in words: `5 to look at, 1 not checked`.
pub fn found(faults: usize, unchecked: usize) -> String {
    let say = |key: &str, n: usize| (n > 0).then(|| fill(key, &[("n", &n.to_string())]));
    let parts = [say("evline.look", faults), say("evline.unchecked", unchecked)];
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    if parts.is_empty() { word("report.nothing_found").into() } else { parts.join(", ") }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::work::record;

    fn event(kind: &str, id: &str, minute: u32, data: Value) -> Value {
        let time = format!("2026-12-20T11:{minute:02}:00.000Z");
        json!({"type": kind, "id": id, "time": time, "data": data})
    }

    fn opened(id: &str, unit: &str, minute: u32) -> Value {
        let data = json!({"basis": {"unit": unit, "revision": "r"}, "files": 3});
        event("eval.opened", id, minute, data)
    }

    fn completed(id: &str, minute: u32, report: Value) -> Value {
        event("eval.completed", id, minute, json!({"report": report}))
    }

    /// The line and its words at 11:30.
    fn said(events: &[Value], files: usize) -> String {
        let now = millis("2026-12-20T11:30:00.000Z").unwrap();
        line(&record(events), "session:a", files).said("claude", now, 60 * 60 * 1000)
    }

    #[test]
    fn a_session_with_no_eval_says_what_there_is_to_check() {
        let others = [opened("evl_1", "session:b", 1)];
        assert_eq!(said(&others, 0), "nothing to check yet");
        assert_eq!(said(&others, 1), "1 file to check");
        assert_eq!(said(&others, 3), "3 files to check");
    }

    #[test]
    fn an_eval_reads_then_says_what_it_found_until_files_change() {
        let mut events = vec![opened("evl_1", "session:a", 28)];
        assert_eq!(said(&events, 1), "reading 3 files · 2:00", "the files it opened on");
        let report = json!({"faults": 3, "against_decisions": 1, "earlier_open": 1,
                            "cannot_settle": 1});
        events.push(completed("evl_1", 29, report));
        assert_eq!(said(&events, 0), "5 to look at, 1 not checked");
        assert_eq!(said(&events, 2), "2 files changed since the last");
        let now = line(&record(&events), "session:a", 2);
        assert_eq!((now.eval(), now.ready()), (Some("evl_1"), true));
        assert_eq!(now.said_on("evl_1", "claude", 0, 0), "2 files changed since this one");
        let now = line(&record(&events), "session:a", 0);
        assert_eq!((now.eval(), now.ready()), (Some("evl_1"), false));
        assert_eq!(now.said_on("evl_1", "claude", 0, 0), "nothing changed since");
        events.push(opened("evl_2", "session:a", 29));
        events.push(completed("evl_2", 30, json!({})));
        assert_eq!(said(&events, 0), "nothing found");
    }

    #[test]
    fn a_stopped_eval_leaves_what_was_there_to_check() {
        let mut events =
            vec![opened("evl_1", "session:a", 26), event("eval.voided", "evl_1", 27, json!({}))];
        assert_eq!(said(&events, 3), "stopped at 12:27 · 3 files to check");
        assert_eq!(said(&events, 0), "nothing to check yet");
        events.push(opened("evl_2", "session:a", 28));
        events.push(completed("evl_2", 29, json!({"faults": 1})));
        events.push(opened("evl_3", "session:a", 29));
        events.push(event("eval.voided", "evl_3", 30, json!({})));
        assert_eq!(said(&events, 0), "1 to look at", "the last one that completed");
    }
}
