//! Reading the RingFrame ledger.
//!
//! Weft reads `ledger.jsonl` directly and never writes it. Direct reads are
//! safe without a lock because the ledger is
//! append-only and each line is written whole: a reader sees a prefix of
//! complete lines, possibly followed by a partial tail, which is discarded.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// An Eval's report, as counts: what it found, what it could not settle,
/// what the agent declared, and what goes against the person's decisions.
/// It is an observation; it never says the work is done.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub faults: usize,
    pub cannot_settle: usize,
    pub declared: usize,
    pub against_decisions: usize,
    /// What earlier Evals of its unit found, open still.
    #[serde(default)]
    pub earlier_open: usize,
    /// The test files the change took a test or a check out of.
    #[serde(default)]
    pub checks_removed: usize,
}

impl Report {
    /// The counts `eval.completed` names in `report`; None for an Eval that
    /// names none.
    pub fn of(data: &Value) -> Option<Self> {
        let r = data.get("report")?.as_object()?;
        let n = |k: &str| r.get(k).and_then(Value::as_u64).unwrap_or(0) as usize;
        Some(Report {
            faults: n("faults"),
            cannot_settle: n("cannot_settle"),
            declared: n("declared"),
            against_decisions: n("against_decisions"),
            earlier_open: n("earlier_open"),
            checks_removed: n("checks_removed"),
        })
    }

    /// The counts in plain words: `2 found · 1 not settled`, or `nothing found`.
    pub fn plain(&self) -> String {
        use crate::words::fill;
        let mut parts = Vec::new();
        let found = self.faults + self.earlier_open + self.checks_removed;
        if found > 0 {
            parts.push(fill("report.found", &[("n", &found.to_string())]));
        }
        if self.cannot_settle > 0 {
            parts.push(fill("report.not_settled", &[("n", &self.cannot_settle.to_string())]));
        }
        if self.against_decisions > 0 {
            parts.push(fill("report.against", &[("n", &self.against_decisions.to_string())]));
        }
        if parts.is_empty() {
            crate::words::word("report.nothing_found").into()
        } else {
            parts.join(" · ")
        }
    }
}

/// Where a unit of work stands on its way into an agent.
///
/// A route the harness takes for itself and a route the person has to type are
/// different situations that want opposite things: one needs nothing, the
/// other is waiting on you. They are not one state with a missing receipt.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sent {
    /// Compiled on a handoff route, not yet confirmed.
    #[default]
    NotSent,
    /// Confirmed on a handoff route, waiting to be typed. Needs you.
    ReadyToSend,
    /// Typed by Weft, with no receipt yet. Weft's claim about Weft.
    Unconfirmed,
    /// A dispatch route: the harness took it and there is nothing to send.
    TakenByAgent,
    /// A hook saw it arrive. `exact` is a digest match against `prompt.txt`.
    Arrived { exact: bool },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub eval_id: String,
    pub report: Report,
    /// The host that read it. Always shown; no parity is implied.
    pub judged_by: Option<String>,
}

/// Where a hook saw a prompt arrive: the session it arrived in, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Arrival {
    pub host: String,
    pub session: String,
}

/// An Eval's first stage, recorded: which Eval, and who gathered it (`weft`,
/// or the harness whose skill ran the gather).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gathered {
    pub eval_id: String,
    pub by: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Unit {
    pub ask_id: String,
    pub title: String,
    pub harness: String,
    /// The harness's own session, as RingFrame captured it when the Ask was
    /// compiled. This is what a harness's own resume command takes, so a
    /// row of work can lead back to the agent that has it. Read, never
    /// invented: a unit whose event carries none offers nothing.
    pub session_ref: Option<String>,
    pub route: String,
    pub asked_at: String,
    pub delivery_mode: String,
    pub cancelled: bool,
    pub confirmed: bool,
    pub sent: Sent,
    /// Where the prompt was observed arriving, when a hook saw it. The work
    /// goes on in that session, which may not be the one it was asked in.
    #[serde(default)]
    pub arrived: Option<Arrival>,
    /// When the prompt arrived, as the record has it.
    #[serde(default)]
    pub arrived_at: Option<String>,
    pub check: Option<Check>,
    /// An open Eval over this work whose change is gathered and whose
    /// debate has not run: the next Eval sends the debate.
    #[serde(default)]
    pub gathered: Option<Gathered>,
    pub sealed: Option<String>,
    /// The Seal that closed this, when one has. `sealed` is its disposition;
    /// these are the record it came from, so a row can lead to the receipt.
    pub seal_id: Option<String>,
    pub sealed_at: Option<String>,
    /// Asked, and nothing composed yet: RingFrame recorded the person's
    /// words (`ask.requested`) and no compile has followed. ASKING, not
    /// ASKED.
    #[serde(default)]
    pub requested_only: bool,
    /// What it follows up, revises or remediates, as its links name it: an
    /// Ask, or an Eval of the work it follows. None starts a work of its own.
    #[serde(default)]
    pub follows: Option<String>,
    /// The commit its prompt was compiled on, as RingFrame recorded it.
    #[serde(default)]
    pub base_commit: Option<String>,
    /// The kinds of work it was asked as: `implement`, `plan`, ….
    #[serde(default)]
    pub tasks: Vec<String>,
}

impl Unit {
    /// The one-line status the list shows. Plain words only.
    pub fn status(&self) -> String {
        if self.cancelled {
            return "cancelled".into();
        }
        if let Some(word) = self.seal_state() {
            return word;
        }
        if let Some(c) = &self.check {
            return c.report.plain();
        }
        self.sent_phrase().into()
    }
    /// Not sealed and not cancelled: what `OPEN` counts.
    pub fn is_open(&self) -> bool {
        self.sealed.is_none() && !self.cancelled
    }

    /// Where each of RingFrame's three acts stands. The list shows one line
    /// per act, because one collapsed status cannot say both that the Ask
    /// arrived word for word and that no Eval has run on it yet.
    ///
    /// `None` means the act has not happened. That is a fact about the work,
    /// not a gap in the record, so the row says so rather than leaving a hole.
    pub fn seal_state(&self) -> Option<String> {
        self.sealed.as_deref().map(|d| match d {
            "deferred" => "parked".to_string(),
            "abandoned" => "dropped".to_string(),
            // `accepted` and `rejected` are already the words a person reads,
            // and anything else is shown as the record wrote it.
            other => other.to_string(),
        })
    }

    /// Where the Ask itself stands, whatever has happened to it since. The
    /// status collapses into this once there is no verdict and no seal.
    pub fn sent_phrase(&self) -> &'static str {
        if self.requested_only {
            return "asked, still being composed";
        }
        match self.sent {
            Sent::NotSent => "not sent yet",
            Sent::ReadyToSend => "ready to send",
            Sent::Unconfirmed => "sent, unconfirmed",
            Sent::TakenByAgent => "the agent took it",
            Sent::Arrived { exact: true } => "sent · word for word",
            Sent::Arrived { exact: false } => "sent, reworded",
        }
    }
}

/// Parse whole lines, discarding a torn tail. Returns the bytes consumed.
pub fn parse_prefix(bytes: &[u8]) -> (Vec<Value>, usize) {
    let mut events = Vec::new();
    let mut consumed = 0usize;
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        if !line.ends_with(b"\n") {
            break; // a partial final line; a writer is mid-append
        }
        consumed += line.len();
        if let Ok(v) = serde_json::from_slice::<Value>(line) {
            events.push(v);
        }
    }
    (events, consumed)
}

/// The Ask or Eval an event's links say it follows up, revises or remediates.
fn follows(e: &Value) -> Option<String> {
    e.get("links")?
        .as_array()?
        .iter()
        .find(|l| matches!(s(l, &["rel"]), Some("follows" | "revises" | "remediates")))
        .and_then(|l| s(l, &["id"]))
        .map(str::to_string)
}

fn s<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut cur = v;
    for key in path {
        cur = cur.get(key)?;
    }
    cur.as_str()
}

/// The units of work a ledger's events make, in the order they were asked.
pub fn project(events: &[Value]) -> Vec<Unit> {
    let mut asked = Asked::default();
    for e in events {
        let id = s(e, &["id"]).unwrap_or_default();
        let data = e.get("data").unwrap_or(&Value::Null);
        match s(e, &["type"]).unwrap_or_default() {
            "ask.requested" => asked.requested(id, e, data),
            "ask.compiled" => asked.compiled(id, e, data),
            "ask.confirmed" => asked.confirmed(id),
            "ask.cancelled" => asked.cancelled(id),
            "ask.delivery" => asked.delivery(id, data),
            "ask.submission" => asked.submission(id, e, data),
            "eval.opened" => {
                asked.opened.insert(id.to_string(), basis_asks(data));
            }
            "eval.gathered" => asked.gathered(id, data),
            "eval.completed" => asked.completed(id, data),
            "seal.created" => asked.sealed(id, e, data),
            _ => {}
        }
    }
    asked.units
}

/// The units as the events so far leave them: one function per event.
#[derive(Default)]
struct Asked {
    units: Vec<Unit>,
    /// Where each Ask's unit is in `units`.
    index: HashMap<String, usize>,
    /// `eval.gathered` names only its Eval, so each Eval's Asks are kept from
    /// `eval.opened`.
    opened: HashMap<String, Vec<String>>,
}

impl Asked {
    /// The unit of an Ask, when it is on the list.
    fn unit(&mut self, ask: &str) -> Option<&mut Unit> {
        self.index.get(ask).and_then(|i| self.units.get_mut(*i))
    }

    /// Asked, before anything is composed: on the list at once, so an Ask
    /// whose composing never finished is not lost.
    fn requested(&mut self, id: &str, e: &Value, data: &Value) {
        if self.index.contains_key(id) {
            return;
        }
        self.index.insert(id.to_string(), self.units.len());
        self.units.push(Unit {
            ask_id: id.to_string(),
            title: s(data, &["title"]).unwrap_or("untitled").to_string(),
            harness: s(data, &["host", "name"]).unwrap_or("unknown").to_string(),
            // Captured by the prompt hook, from the host itself.
            session_ref: s(data, &["host", "session_ref"]).map(str::to_string),
            asked_at: s(e, &["time"]).unwrap_or_default().to_string(),
            requested_only: true,
            follows: follows(e),
            ..Default::default()
        });
    }

    /// Composed. The compile of an Ask already on the list as asked takes its
    /// place there, and keeps when it was asked.
    fn compiled(&mut self, id: &str, e: &Value, data: &Value) {
        let mode = s(data, &["delivery_mode"]).unwrap_or_default().to_string();
        // A dispatch route has nothing for the person to send.
        let sent = if mode == "native_dispatch" { Sent::TakenByAgent } else { Sent::NotSent };
        let was = self.unit(id);
        let asked = was.as_ref().map(|u| u.asked_at.clone());
        let requested = was.and_then(|u| u.follows.clone());
        let unit = Unit {
            ask_id: id.to_string(),
            title: s(data, &["title"]).unwrap_or("untitled").to_string(),
            harness: s(data, &["host", "name"]).unwrap_or("unknown").to_string(),
            // Only a captured reference. `session_ref_source` says how
            // RingFrame came by it, and anything it did not capture
            // from the host itself is not a session Weft may reopen.
            session_ref: (s(data, &["host", "session_ref_source"]) == Some("capture"))
                .then(|| s(data, &["host", "session_ref"]).map(str::to_string))
                .flatten(),
            route: s(data, &["selected_capability"]).unwrap_or_default().to_string(),
            asked_at: asked.unwrap_or_else(|| s(e, &["time"]).unwrap_or_default().to_string()),
            delivery_mode: mode,
            sent,
            follows: follows(e).or(requested),
            base_commit: s(data, &["base_commit"]).map(str::to_string),
            tasks: data
                .pointer("/classification/task")
                .and_then(Value::as_array)
                .map(|t| t.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default(),
            ..Default::default()
        };
        match self.unit(id) {
            Some(was) => *was = unit,
            None => {
                self.index.insert(id.to_string(), self.units.len());
                self.units.push(unit);
            }
        }
    }

    /// The person confirmed the prompt: on a handoff route it is theirs to send.
    fn confirmed(&mut self, id: &str) {
        let Some(u) = self.unit(id) else { return };
        u.confirmed = true;
        if u.delivery_mode == "human_handoff" && u.sent == Sent::NotSent {
            u.sent = Sent::ReadyToSend;
        }
    }

    /// The person took the Ask back.
    fn cancelled(&mut self, id: &str) {
        if let Some(u) = self.unit(id) {
            u.cancelled = true;
        }
    }

    /// How the prompt was handed over: taken by the agent, or ready to be typed.
    fn delivery(&mut self, id: &str, data: &Value) {
        let Some(u) = self.unit(id) else { return };
        match s(data, &["state"]) {
            Some("native_accepted") => u.sent = Sent::TakenByAgent,
            Some("handoff_ready") if u.sent == Sent::NotSent => u.sent = Sent::ReadyToSend,
            _ => {}
        }
    }

    /// The prompt was sent: seen by a hook, or on the person's word.
    fn submission(&mut self, id: &str, e: &Value, data: &Value) {
        let Some(u) = self.unit(id) else { return };
        if s(data, &["state"]) == Some("attributed") {
            // The person's word that it was sent: it went, but no
            // hook saw it arrive, so a receipt, in either order,
            // outranks it.
            if !matches!(u.sent, Sent::Arrived { .. }) {
                u.sent = Sent::Unconfirmed;
            }
            return;
        }
        let exact = data.get("as_modified").and_then(Value::as_bool) != Some(true);
        u.sent = Sent::Arrived { exact };
        u.arrived_at = s(e, &["time"]).map(str::to_string);
        if s(data, &["state"]) == Some("observed")
            && let (Some(host), Some(session)) =
                (s(data, &["host", "name"]), s(data, &["host", "session_ref"]))
        {
            u.arrived = Some(Arrival { host: host.into(), session: session.into() });
        }
    }

    /// An open Eval has its change gathered: kept on each of its Asks.
    fn gathered(&mut self, id: &str, data: &Value) {
        let by = s(data, &["host"]).unwrap_or("?");
        for ask in self.opened.get(id).cloned().unwrap_or_default() {
            if let Some(u) = self.unit(&ask) {
                u.gathered = Some(Gathered { eval_id: id.into(), by: by.into() });
            }
        }
    }

    /// An Eval is over: nothing of it is gathered still, and its report, when
    /// it has one, is on each of its Asks.
    fn completed(&mut self, id: &str, data: &Value) {
        let check = Report::of(data).map(|report| Check {
            eval_id: id.to_string(),
            report,
            judged_by: s(data, &["judged_by"]).map(str::to_string),
        });
        for ask in basis_asks(data) {
            let Some(u) = self.unit(&ask) else { continue };
            if u.gathered.as_ref().is_some_and(|g| g.eval_id == id) {
                u.gathered = None;
            }
            if check.is_some() {
                u.check = check.clone();
            }
        }
    }

    /// A Seal closed the Asks it names.
    fn sealed(&mut self, id: &str, e: &Value, data: &Value) {
        let disposition = s(data, &["disposition"]).unwrap_or_default();
        let at = s(e, &["time"]).unwrap_or_default();
        for ask in basis_asks(data) {
            if let Some(u) = self.unit(&ask) {
                u.sealed = Some(disposition.to_string());
                u.seal_id = Some(id.to_string());
                u.sealed_at = Some(at.to_string());
            }
        }
    }
}

fn basis_asks(data: &Value) -> Vec<String> {
    data.get("basis")
        .and_then(|b| b.get("asks"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {

    use super::*;
    use serde_json::json;

    fn requested(id: &str, title: &str) -> Value {
        json!({
            "schema": "ringframe.ledger/1", "event_id": "evt_0", "type": "ask.requested",
            "time": "2026-09-19T14:01:00Z", "id": id,
            "actor": {"kind": "human", "id": "local-user"}, "links": [],
            "data": {"title": title, "captured_by": "prompt_hook",
                     "source": {"role": "source_intent", "path": "x", "bytes": 2, "sha256": "a"},
                     "host": {"name": "codex", "session_ref": "01a0"}}
        })
    }

    /// An Ask is on the list the moment it is asked: ASKING, with the
    /// person's words as its title, until its compile takes its place and
    /// keeps when it was asked.
    #[test]
    fn an_ask_is_on_the_list_as_soon_as_it_is_asked_and_its_compile_takes_its_place() {
        let asked = project(&[requested("ask_1", "fix the login bug")]);
        assert_eq!(asked.len(), 1);
        let u = &asked[0];
        assert!(u.requested_only && u.is_open());
        assert_eq!((u.title.as_str(), u.harness.as_str()), ("fix the login bug", "codex"));
        assert_eq!(u.status(), "asked, still being composed");

        let both = project(&[
            requested("ask_0", "another"),
            requested("ask_1", "fix the login bug"),
            compiled("ask_1", "Login fix", "codex", "human_handoff"),
        ]);
        assert_eq!(both.len(), 2, "one unit per Ask");
        let u = &both[1];
        assert!(!u.requested_only);
        assert_eq!(u.title, "Login fix");
        assert_eq!(u.asked_at, "2026-09-19T14:01:00Z", "when it was asked");
        assert_eq!(u.status(), "not sent yet");
    }

    /// A follow-up names what it follows, from its request on and through
    /// its compile: an Ask, or an Eval of the work it follows.
    #[test]
    fn an_ask_names_what_it_follows() {
        let linked = |mut e: Value, rel: &str, to: &str| {
            e["links"] = json!([{"rel": "parent", "id": "x"}, {"rel": rel, "id": to}]);
            e
        };
        let units = project(&[
            requested("ask_1", "fix login"),
            linked(requested("ask_2", "and the logout"), "follows", "ask_1"),
            linked(compiled("ask_3", "retry", "codex", "human_handoff"), "remediates", "evl_1"),
            compiled("ask_4", "else", "codex", "human_handoff"),
        ]);
        let follows: Vec<Option<&str>> = units.iter().map(|u| u.follows.as_deref()).collect();
        assert_eq!(follows, [None, Some("ask_1"), Some("evl_1"), None]);

        let compiled_after = project(&[
            linked(requested("ask_2", "and the logout"), "follows", "ask_1"),
            linked(compiled("ask_2", "Logout", "codex", "human_handoff"), "follows", "ask_1"),
        ]);
        assert_eq!(compiled_after[0].follows.as_deref(), Some("ask_1"));
    }

    #[test]
    fn a_compiled_ask_keeps_the_commit_it_was_asked_on_and_its_tasks() {
        let mut e = compiled("ask_1", "fix login", "codex", "native_goal");
        e["data"]["base_commit"] = json!("4f2a9c1");
        e["data"]["classification"] = json!({"task": ["implement", "test"]});
        let units = project(&[e, compiled("ask_2", "plain", "codex", "native_goal")]);
        assert_eq!(units[0].base_commit.as_deref(), Some("4f2a9c1"));
        assert_eq!(units[0].tasks, ["implement", "test"]);
        assert_eq!((units[1].base_commit.as_deref(), units[1].tasks.len()), (None, 0));
    }

    fn compiled(id: &str, title: &str, host: &str, mode: &str) -> Value {
        json!({
            "schema": "ringframe.ledger/1", "event_id": "evt_1", "type": "ask.compiled",
            "time": "2026-09-19T14:02:00Z", "id": id,
            "actor": {"kind": "human", "id": "local-user"}, "links": [],
            "data": {
                "title": title,
                "selected_capability": "native_plan",
                "delivery_mode": mode,
                "host": {"name": host, "profile_id": host,
                         "session_ref": "01a0bdb6-1d1f", "session_ref_source": "capture"},
                "source": {"role": "source_intent", "path": "x", "bytes": 2, "sha256": "a"},
                "prompt": {"role": "generated_prompt", "path": "y", "bytes": 9, "sha256": "b"},
                "source_verified": "exact", "limitations": [],
                "classification": {}, "route_explanation": {}
            }
        })
    }

    #[test]
    fn a_gathered_eval_marks_its_work_until_the_debate_closes_it() {
        let opened = ev("eval.opened", "evl_1", json!({"brief": {}, "basis": {"asks": ["ask_1"]}}));
        let gathered = ev(
            "eval.gathered",
            "evl_1",
            json!({"eval_id": "evl_1", "host": "codex", "context_map": {}}),
        );
        let mut events =
            vec![compiled("ask_1", "t", "claude-code", "native_dispatch"), opened, gathered];
        let u = &project(&events)[0];
        assert_eq!(u.gathered, Some(Gathered { eval_id: "evl_1".into(), by: "codex".into() }));
        events.push(ev(
            "eval.completed",
            "evl_1",
            json!({"report": {"faults": 0}, "basis": {"asks": ["ask_1"]}}),
        ));
        let u = &project(&events)[0];
        assert_eq!(u.gathered, None);
        assert!(u.check.is_some());
    }

    fn ev(kind: &str, id: &str, data: Value) -> Value {
        json!({
            "schema": "ringframe.ledger/1", "event_id": "evt_x", "type": kind,
            "time": "2026-09-19T14:03:00Z", "id": id,
            "actor": {"kind": "human", "id": "local-user"}, "links": [], "data": data
        })
    }

    fn lines(events: &[Value]) -> Vec<u8> {
        let mut out = Vec::new();
        for e in events {
            out.extend_from_slice(serde_json::to_string(e).unwrap().as_bytes());
            out.push(b'\n');
        }
        out
    }

    #[test]
    fn a_compiled_ask_becomes_one_unit_of_work() {
        let units = project(&[compiled("ask_1", "health endpoint", "codex", "human_handoff")]);
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].title, "health endpoint");
        assert_eq!(units[0].harness, "codex");
        assert_eq!(units[0].status(), "not sent yet");
    }

    #[test]
    fn a_confirmed_handoff_is_ready_to_send() {
        let units = project(&[
            compiled("ask_1", "t", "codex", "human_handoff"),
            ev("ask.confirmed", "ask_1", json!({"confirmation": {}})),
        ]);
        assert_eq!(units[0].sent, Sent::ReadyToSend);
        assert_eq!(units[0].status(), "ready to send");
    }

    #[test]
    fn a_route_the_agent_takes_says_so_and_asks_nothing() {
        // It used to read "not sent yet", which was the opposite of true:
        // there is nothing to send, and the work may already be done.
        let units = project(&[
            compiled("ask_1", "t", "claude-code", "native_dispatch"),
            ev("ask.confirmed", "ask_1", json!({"confirmation": {}})),
        ]);
        assert_eq!(units[0].sent, Sent::TakenByAgent);
        assert_eq!(units[0].status(), "the agent took it");
    }

    #[test]
    fn a_handoff_that_is_ready_is_the_thing_that_waits_on_you() {
        let units = project(&[
            compiled("ask_1", "t", "codex", "human_handoff"),
            ev(
                "ask.delivery",
                "ask_1",
                json!({
                    "mode": "human_handoff", "mechanism": null, "state": "handoff_ready",
                    "qualification": null, "receipt": null, "submission": "unobserved",
                    "limitations": []
                }),
            ),
        ]);
        assert_eq!(units[0].sent, Sent::ReadyToSend);
    }

    #[test]
    fn a_receipt_outranks_the_route_it_arrived_on() {
        let units = project(&[
            compiled("ask_1", "t", "claude-code", "native_dispatch"),
            ev(
                "ask.submission",
                "ask_1",
                json!({
                    "state": "observed", "observed_by": "hook:UserPromptSubmit",
                    "attributed_by": null, "as_modified": false,
                    "host": {"name": "claude-code"}, "prompt_sha256": "b"
                }),
            ),
        ]);
        assert_eq!(units[0].status(), "sent · word for word");
    }

    #[test]
    fn a_hook_receipt_is_what_makes_it_sent_word_for_word() {
        let units = project(&[
            compiled("ask_1", "t", "codex", "human_handoff"),
            ev("ask.confirmed", "ask_1", json!({"confirmation": {}})),
            ev(
                "ask.submission",
                "ask_1",
                json!({
                    "state": "observed", "observed_by": "hook:UserPromptSubmit",
                    "attributed_by": null, "as_modified": false,
                    "host": {"name": "codex"}, "prompt_sha256": "b"
                }),
            ),
        ]);
        assert_eq!(units[0].sent, Sent::Arrived { exact: true });
        assert_eq!(units[0].status(), "sent · word for word");
    }

    #[test]
    fn a_reworded_submission_says_so() {
        let units = project(&[
            compiled("ask_1", "t", "codex", "human_handoff"),
            ev(
                "ask.submission",
                "ask_1",
                json!({
                    "state": "observed", "observed_by": "hook:UserPromptSubmit",
                    "attributed_by": null, "as_modified": true,
                    "host": {"name": "codex"}, "prompt_sha256": "zz"
                }),
            ),
        ]);
        assert_eq!(units[0].status(), "sent, reworded");
    }

    #[test]
    fn a_report_is_shown_as_counts_in_plain_words() {
        let units = project(&[
            compiled("ask_1", "t", "codex", "human_handoff"),
            ev(
                "eval.completed",
                "evl_1",
                json!({
                    "basis": {"asks": ["ask_1"]}, "subject": {},
                    "report": {"faults": 1},
                    "artifact": {}, "limitations": []
                }),
            ),
        ]);
        let check = units[0].check.clone().expect("a check");
        assert_eq!(check.report, Report { faults: 1, ..Default::default() });
        assert_eq!(check.report.plain(), "1 found");
        assert_eq!(units[0].status(), "1 found");
        let none = Report::default();
        assert_eq!(none.plain(), "nothing found", "never done, met or aligned");
        let all = Report {
            faults: 2,
            cannot_settle: 1,
            declared: 1,
            against_decisions: 1,
            earlier_open: 0,
            checks_removed: 0,
        };
        assert_eq!(all.plain(), "2 found · 1 not settled · 1 against your decisions");
        assert_eq!(
            Report::of(&json!({"verdict": "aligned"})),
            None,
            "an earlier record names no report"
        );
    }

    #[test]
    fn an_eval_reaches_every_ask_in_its_basis() {
        let units = project(&[
            compiled("ask_1", "one", "codex", "human_handoff"),
            compiled("ask_2", "two", "codex", "human_handoff"),
            ev(
                "eval.completed",
                "evl_1",
                json!({
                    "basis": {"asks": ["ask_1", "ask_2"]}, "subject": {},
                    "report": {"faults": 0}, "artifact": {}, "limitations": []
                }),
            ),
        ]);
        assert!(units.iter().all(|u| u.check.is_some()));
    }

    #[test]
    fn a_seal_closes_the_unit_and_nothing_needs_you_afterwards() {
        let units = project(&[
            compiled("ask_1", "t", "codex", "human_handoff"),
            ev(
                "eval.completed",
                "evl_1",
                json!({
                    "basis": {"asks": ["ask_1"]}, "subject": {},
                    "report": {"faults": 0}, "artifact": {}, "limitations": []
                }),
            ),
            ev(
                "seal.created",
                "sel_1",
                json!({
                    "basis": {"asks": ["ask_1"]}, "eval": null, "subject": {},
                    "disposition": "deferred", "authority": {}, "artifact": {}
                }),
            ),
        ]);
        assert_eq!(units[0].sealed.as_deref(), Some("deferred"));
        assert_eq!(units[0].status(), "parked", "deferred reads as parked");
    }

    #[test]
    fn a_seal_says_which_receipt_closed_the_work() {
        let units = project(&[
            compiled("ask_1", "t", "codex", "human_handoff"),
            ev(
                "seal.created",
                "sel_1",
                json!({
                    "basis": {"asks": ["ask_1"]}, "eval": null, "subject": {},
                    "disposition": "accepted", "authority": {}, "artifact": {}
                }),
            ),
        ]);
        // Without the id the row can say a Seal happened but never lead to it.
        assert_eq!(units[0].seal_id.as_deref(), Some("sel_1"));
        assert!(units[0].sealed_at.is_some(), "and when, so the reading is dated");
        assert_eq!(units[0].seal_state().as_deref(), Some("accepted"));
    }

    #[test]
    fn a_cancelled_ask_is_never_waiting_on_you() {
        let units = project(&[
            compiled("ask_1", "t", "codex", "human_handoff"),
            ev("ask.confirmed", "ask_1", json!({"confirmation": {}})),
            ev("ask.cancelled", "ask_1", json!({"cancellation": {}})),
        ]);
        assert_eq!(units[0].status(), "cancelled");
    }

    #[test]
    fn a_torn_final_line_is_discarded_not_guessed_at() {
        let mut bytes = lines(&[compiled("ask_1", "whole", "codex", "human_handoff")]);
        bytes.extend_from_slice(br#"{"type":"ask.compiled","id":"ask_2","da"#);
        let (events, consumed) = parse_prefix(&bytes);
        assert_eq!(events.len(), 1);
        assert_eq!(project(&events).len(), 1);
        assert!(consumed < bytes.len(), "the partial tail is left for next time");
    }

    #[test]
    fn a_completed_tail_is_picked_up_on_the_next_read() {
        let whole = lines(&[
            compiled("ask_1", "one", "codex", "human_handoff"),
            compiled("ask_2", "two", "codex", "human_handoff"),
        ]);
        let torn = &whole[..whole.len() - 12];
        let (first, consumed) = parse_prefix(torn);
        assert_eq!(first.len(), 1);
        let (rest, _) = parse_prefix(&whole[consumed..]);
        assert_eq!(rest.len(), 1);
    }

    #[test]
    fn an_unknown_event_type_contributes_nothing() {
        let units = project(&[
            compiled("ask_1", "t", "codex", "human_handoff"),
            ev("eval.opened", "evl_1", json!({"brief": {}, "basis": {"asks": ["ask_1"]}})),
            ev(
                "seal.refused",
                "sel_1",
                json!({"basis": {"asks": ["ask_1"]}, "disposition": "accepted"}),
            ),
        ]);
        assert!(units[0].check.is_none(), "an opened Eval is not a verdict");
        assert!(units[0].sealed.is_none(), "a refused Seal is not a decision");
    }

    #[test]
    fn a_unit_carries_the_session_the_ask_was_made_in() {
        // RingFrame captures the host's own session id on every Ask, so the
        // row of work leads back to the agent that has it. Weft reads it and
        // never invents one.
        let units = project(&[compiled("ask_1", "health endpoint", "codex", "native_plan")]);
        assert_eq!(units[0].session_ref.as_deref(), Some("01a0bdb6-1d1f"));
    }

    #[test]
    fn only_a_captured_session_reference_counts() {
        // `session_ref_source` says how RingFrame came by the id. Anything it
        // did not capture from the host is not a session Weft may reopen.
        let mut event = compiled("ask_1", "health endpoint", "codex", "native_plan");
        event["data"]["host"]["session_ref_source"] = json!("declared");
        assert_eq!(project(&[event]).swap_remove(0).session_ref, None);

        let mut missing = compiled("ask_2", "health endpoint", "codex", "native_plan");
        missing["data"]["host"] = json!({"name": "codex"});
        assert_eq!(project(&[missing]).swap_remove(0).session_ref, None);
    }

    /// A submission the person attests to — Weft typing it on their yes,
    /// where no hook could observe it — reads as sent, unconfirmed; one a hook
    /// observed wins, in either order.
    #[test]
    fn an_attributed_submission_is_sent_and_an_observed_one_wins() {
        let at = |kind: &str, state: &str, t: &str| {
            json!({"type": kind, "id": "ask_1", "time": t,
                   "data": {"state": state, "as_modified": false,
                            "host": {"name": "codex", "session_ref": "c1"}}})
        };
        let base = || {
            vec![
                compiled("ask_1", "t", "codex", "human_handoff"),
                ev("ask.confirmed", "ask_1", json!({})),
            ]
        };
        let mut attributed = base();
        attributed.push(at("ask.submission", "attributed", "2026-09-19T14:04:00Z"));
        let u = &project(&attributed)[0];
        assert_eq!(u.sent, Sent::Unconfirmed);
        assert_eq!(u.sent_phrase(), "sent, unconfirmed");
        let mut then_observed = attributed.clone();
        then_observed.push(at("ask.submission", "observed", "2026-09-19T14:04:01Z"));
        assert_eq!(project(&then_observed)[0].sent, Sent::Arrived { exact: true });
        let mut observed_first = base();
        observed_first.push(at("ask.submission", "observed", "2026-09-19T14:04:00Z"));
        observed_first.push(at("ask.submission", "attributed", "2026-09-19T14:04:01Z"));
        assert_eq!(project(&observed_first)[0].sent, Sent::Arrived { exact: true });
    }

    /// An older record's "no answer came" is not waited on: Weft's own dialog
    /// is the only confirmation, and the Ask reads as not sent.
    #[test]
    fn an_unanswered_ask_in_an_older_record_is_not_sent_yet() {
        let units = project(&[
            compiled("ask_1", "t", "codex", "human_handoff"),
            ev("ask.unanswered", "ask_1", json!({"unanswered": {"observed_by": "skill"}})),
        ]);
        assert_eq!(units[0].status(), "not sent yet");
        let cancelled = project(&[
            compiled("ask_1", "t", "codex", "human_handoff"),
            ev("ask.unanswered", "ask_1", json!({"unanswered": {"observed_by": "skill"}})),
            ev("ask.cancelled", "ask_1", json!({"cancellation": {"observed_by": "skill"}})),
        ]);
        assert_eq!(cancelled[0].status(), "cancelled");
    }
}
