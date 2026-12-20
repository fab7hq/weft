//! Sentences and choices the board offers, derived from the record.
//!
//! These are rules — what to offer, and how to say it — so they live here
//! rather than in whatever is drawing. Nothing in this file does anything.

/// A refusal's first line: RingFrame says what is wrong, then what to do, and
/// a hint has room for the first half.
pub fn first_line(message: &str) -> String {
    let text = message.trim();
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or(text);
    match first.find(". ") {
        Some(at) => first[..=at].trim().to_string(),
        None => first.to_string(),
    }
}

/// What Weft is about to do, and why — for the panel that asks first.
///
/// The words are a rule: two clients asking the same question must ask it the
/// same way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asking {
    pub what: String,
    pub why: Vec<String>,
}

/// Stopping a running Eval: its judges stop, and it is voided.
pub fn stopping(title: &str) -> Asking {
    use crate::words::{fill, word};
    Asking {
        what: word("dialog.stop_eval.title").into(),
        why: vec![fill("dialog.stop_eval.why", &[("title", title)])],
    }
}

/// A refusal code in the words the person reading it would use.
fn said_plainly(code: &str) -> &str {
    match code {
        "seal.receipt_missing" => "the receipt is not on disk",
        "seal.receipt_tampered" => "the receipt on disk is not the one that was sealed",
        "seal.eval_changed" => "the check it rests on has changed since",
        other => other,
    }
}

/// Whether the Ask's prompt went to its agent.
fn sent(unit: &crate::ledger::Unit) -> bool {
    use crate::ledger::Sent;
    !unit.requested_only && !matches!(unit.sent, Sent::NotSent | Sent::ReadyToSend)
}

// --- Details, one level each --------------------------------------------
//
// A unit of work shows its workflow; an Ask, an Eval, a Seal and a session
// each show once, as themselves. weftd's facts in, a payload out: the desktop app draws these and a
// device is sent them (remote.md §6), so the two cannot say different
// things.

use crate::work::Record as Rounds;

/// A Seal as a work's breadcrumb or an Eval names it: `{seal, n}`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SealRef {
    pub seal: String,
    pub n: usize,
}
use crate::tree::Ask;

/// A time from the ledger, in milliseconds since the epoch.
fn at(text: &str) -> Option<i64> {
    crate::turns::millis(text)
}

/// A date and time as the Mac reads it: `2026-10-08 11:29`.
pub fn stamp(at: i64, zone: i64) -> String {
    let s = crate::turns::stamp(at + zone);
    format!("{} {}", &s[..10], &s[11..16])
}

/// An Ask as a round lists it: title and harness.
fn listed(units: &[crate::ledger::Unit], ids: &[String]) -> Vec<Ask> {
    ids.iter()
        .filter_map(|id| units.iter().find(|u| &u.ask_id == id))
        .map(|u| Ask {
            unit: u.ask_id.clone(),
            title: u.title.clone(),
            harness: u.harness.clone(),
            word: None,
        })
        .collect()
}

/// Where a work stands, as its breadcrumb says: `› Eval 3 aligned › not
/// sealed`, `› Eval 2 aligned › Seal 4`, or `› not evaluated yet`.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Crumb {
    pub eval: Option<CrumbEval>,
    pub seal: Option<SealRef>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct CrumbEval {
    pub eval: String,
    pub n: usize,
    /// As recorded; none while it is being judged.
    /// Its report's counts, once it is completed.
    pub report: Option<crate::ledger::Report>,
}

/// The Ask's own part: `DONE` or `ASKING`, its line, and what was asked,
/// composed and sent.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct AskPart {
    pub state: &'static str,
    pub aside: String,
    pub lines: Vec<String>,
}

/// How an Ask's prompt went (T11.2): typed into its harness's pane, word for
/// word or reworded, and when it arrived; else where it stands.
fn how_it_went(unit: &crate::ledger::Unit, zone: i64) -> String {
    use crate::ledger::Sent;
    let exact = match unit.sent {
        _ if unit.cancelled => return "cancelled".into(),
        Sent::NotSent | Sent::ReadyToSend => return "not sent yet, waiting for proceeding".into(),
        Sent::Arrived { exact } => exact,
        _ => return unit.sent_phrase().into(),
    };
    let mut line = format!(
        "typed into {}'s pane · {}",
        unit.harness,
        if exact { "word for word" } else { "reworded" }
    );
    if let Some(t) = unit.arrived_at.as_deref().and_then(at) {
        line.push_str(" · ");
        line.push_str(&stamp(t, zone)[11..]);
    }
    line
}

/// T11.2: a work's Details, its Ask only.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct WorkDetail {
    pub unit: String,
    pub title: String,
    pub harness: String,
    pub crumb: Crumb,
    pub ask: AskPart,
    /// The session it was asked in, as AGENTS reads it.
    pub session: Option<crate::tree::Agent>,
}

pub fn work_detail(
    unit: &crate::ledger::Unit,
    record: &Rounds,
    session: Option<crate::tree::Agent>,
    source: Option<&str>,
    prompt: Option<&str>,
    zone: i64,
) -> WorkDetail {
    let judging = record
        .evals
        .iter()
        .rev()
        .find(|e| !e.completed() && !e.voided && e.asks.contains(&unit.ask_id));
    let eval = match (judging, &unit.check) {
        (Some(j), _) => Some(CrumbEval { eval: j.id.clone(), n: j.n, report: None }),
        (None, Some(c)) => record.evals.iter().find(|e| e.id == c.eval_id).map(|e| CrumbEval {
            eval: e.id.clone(),
            n: e.n,
            report: Some(c.report),
        }),
        (None, None) => None,
    };
    let seal = unit.seal_id.as_ref().and_then(|id| {
        record.seals.iter().find(|s| &s.id == id).map(|s| SealRef { seal: s.id.clone(), n: s.n })
    });
    let went = sent(unit);
    let mut aside = Vec::new();
    if let Some(t) = at(&unit.asked_at) {
        aside.push(format!("asked {}", stamp(t, zone)));
    }
    // Not sent yet, however it waits (11.2); else where it stands.
    aside.push(match unit.sent {
        _ if went => "sent".to_string(),
        crate::ledger::Sent::NotSent | crate::ledger::Sent::ReadyToSend => {
            "not sent yet".to_string()
        }
        _ => unit.sent_phrase().to_string(),
    });
    if let Some(s) = session.as_ref().filter(|s| s.state == crate::sessions::State::Running)
        && let Some(t) = s.turn
    {
        aside.push(match t {
            crate::turns::Turn::Waiting => format!("{} {}", s.harness, t.plain()),
            _ => format!("{} is {}", s.harness, t.plain()),
        });
    }
    let mut lines = Vec::new();
    match source {
        Some(text) => {
            lines.push("You asked:".to_string());
            lines.extend(text.lines().map(str::to_string));
        }
        None => lines.push("what you asked is not on disk".into()),
    }
    if unit.requested_only {
        lines.push(String::new());
        lines.push(format!("{} has not composed its prompt yet.", unit.harness));
    } else {
        match prompt {
            // How it went is its own line below (T11.2).
            Some(text) => {
                lines.push(String::new());
                lines.push(format!("The prompt {} composed:", unit.harness));
                lines.extend(text.lines().map(str::to_string));
            }
            None => lines.push("the prompt is not on disk".into()),
        }
        lines.push(String::new());
        lines.push("How it was sent:".into());
        lines.push(how_it_went(unit, zone));
    }
    WorkDetail {
        unit: unit.ask_id.clone(),
        title: unit.title.clone(),
        harness: unit.harness.clone(),
        crumb: Crumb { eval, seal },
        ask: AskPart {
            state: if unit.requested_only { "ASKING" } else { "DONE" },
            aside: aside.join(" · "),
            lines,
        },
        session,
    }
}

/// One step of a unit's workflow, in the order it happened.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Step {
    /// Its first Ask, or a follow-up: opens that Ask's Details.
    Ask {
        unit: String,
        title: String,
        follow_up: bool,
        /// Its harness, and how far it went: `<harness> · sent 10:52`.
        aside: String,
    },
    /// An Eval of it: opens the Eval view.
    Eval {
        eval: String,
        n: usize,
        /// As recorded; none while it is being judged.
        report: Option<crate::ledger::Report>,
        /// When it was judged and what it found: `judged 11:20 · 4 met · 1 not met`.
        aside: String,
    },
    /// A Seal of it: opens the Seal's Details.
    Seal {
        seal: String,
        n: usize,
        /// As a person reads it: accepted, rejected, parked, dropped.
        decision: String,
        /// Why, when a reason was given: `broke something`.
        reason: Option<String>,
        /// When, and who decided: `11:40 · by you`.
        aside: String,
    },
    /// Open Asks no Seal has closed: the workflow ends unsealed.
    NotSealed,
}

/// A unit of work's Details: its workflow and its acts.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct UnitDetail {
    pub unit: String,
    pub title: String,
    pub harness: String,
    pub status: crate::work::Status,
    /// `2 Asks · <harness> · since 10:52`.
    pub aside: String,
    pub steps: Vec<Step>,
}

/// A unit's Details. `judges` reads an Eval's record, when there is one.
pub fn unit_detail(
    u: &crate::work::UnitOfWork,
    units: &[crate::ledger::Unit],
    record: &Rounds,
    judges: &dyn Fn(&str) -> Option<crate::record::Record>,
    (now, zone): (i64, i64),
) -> UnitDetail {
    use crate::words::{fill, word};
    let clock = |t: &str| at(t).map(|t| stamp(t, zone)[11..].to_string()).unwrap_or_default();
    let ask = |id: &str| units.iter().find(|a| a.ask_id == id);
    let root = ask(&u.root);
    let mut timed: Vec<(String, Step)> = Vec::new();
    for (i, id) in u.asks.iter().enumerate() {
        let Some(a) = ask(id) else { continue };
        let went = if a.requested_only {
            word("work.asking").to_string()
        } else if sent(a) {
            fill("unit.sent", &[("time", &clock(a.arrived_at.as_deref().unwrap_or(&a.asked_at)))])
        } else {
            word("unit.not_sent").to_string()
        };
        timed.push((
            a.asked_at.clone(),
            Step::Ask {
                unit: a.ask_id.clone(),
                title: a.title.clone(),
                follow_up: i > 0,
                aside: format!("{} · {went}", a.harness),
            },
        ));
    }
    for id in &u.evals {
        let Some(e) = record.evals.iter().find(|e| &e.id == id) else { continue };
        let aside = match &e.completed_at {
            None => fill("unit.opened", &[("time", &clock(&e.opened_at))]),
            Some(t) => {
                let mut line = fill("unit.judged", &[("time", &clock(t))]);
                if let Some(r) = judges(&e.id) {
                    line.push_str(" · ");
                    line.push_str(&r.view.headline());
                }
                line
            }
        };
        timed.push((
            e.opened_at.clone(),
            Step::Eval { eval: e.id.clone(), n: e.n, report: e.report, aside },
        ));
    }
    for id in &u.seals {
        let Some(s) = record.seals.iter().find(|s| &s.id == id) else { continue };
        timed.push((
            s.at.clone(),
            Step::Seal {
                seal: s.id.clone(),
                n: s.n,
                decision: crate::tree::decision(&s.disposition),
                reason: s.reason.as_deref().map(|r| word(&format!("seal.r.{r}")).to_string()),
                aside: fill("unit.sealed", &[("time", &clock(&s.at)), ("by", &s.by)]),
            },
        ));
    }
    // In the order they happened; a tie keeps Asks, Evals, Seals.
    timed.sort_by(|a, b| a.0.cmp(&b.0));
    let mut steps: Vec<Step> = timed.into_iter().map(|(_, s)| s).collect();
    if !u.open.is_empty() {
        steps.push(Step::NotSealed);
    }
    let harness = root.map(|r| r.harness.clone()).unwrap_or_default();
    let n = u.asks.len();
    let asks = if n == 1 {
        word("unit.one_ask").to_string()
    } else {
        fill("unit.asks", &[("n", &n.to_string())])
    };
    let since = root
        .and_then(|r| at(&r.asked_at))
        .map(|at| crate::sessions::day(at, now, zone))
        .unwrap_or_default();
    UnitDetail {
        unit: u.root.clone(),
        title: root.map(|r| r.title.clone()).unwrap_or_default(),
        aside: fill("unit.aside", &[("asks", &asks), ("harness", &harness), ("day", &since)]),
        harness,
        status: u.status.clone(),
        steps,
    }
}

/// The Eval a Seal seals, as its Details name it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct SealedEval {
    pub eval: String,
    pub n: usize,
    /// Its report's counts, once it is completed.
    pub report: Option<crate::ledger::Report>,
}

/// T11.4: a Seal, once. No act: a Seal is final.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct SealDetail {
    pub seal: String,
    pub n: usize,
    /// As a person reads it: accepted, rejected, parked, dropped.
    pub decision: String,
    pub at: Option<i64>,
    pub eval: Option<SealedEval>,
    /// The receipt RingFrame checked.
    pub receipt: String,
    /// Whether the receipt still holds, once RingFrame said.
    pub holds: Option<bool>,
    /// What no longer holds, said plainly.
    pub broken: Vec<String>,
    pub asks: Vec<Ask>,
}

pub fn seal_detail(
    seal: &crate::work::Seal,
    units: &[crate::ledger::Unit],
    record: &Rounds,
    checked: Option<&serde_json::Value>,
) -> SealDetail {
    let eval = seal.eval.as_deref().and_then(|id| record.evals.iter().find(|e| e.id == id));
    let codes: Vec<String> = checked
        .and_then(|c| c.get("codes"))
        .and_then(serde_json::Value::as_array)
        .map(|a| a.iter().filter_map(|c| c.as_str().map(|c| said_plainly(c).to_string())).collect())
        .unwrap_or_default();
    let moved = checked.and_then(|c| c.get("subject_matches")).and_then(serde_json::Value::as_bool)
        == Some(false);
    let mut broken = codes;
    if moved {
        broken.push("the work has moved on since it was sealed".into());
    }
    let ids: Vec<String> = units
        .iter()
        .filter(|u| u.seal_id.as_deref() == Some(seal.id.as_str()))
        .map(|u| u.ask_id.clone())
        .collect();
    SealDetail {
        seal: seal.id.clone(),
        n: seal.n,
        decision: crate::tree::decision(&seal.disposition),
        at: at(&seal.at),
        eval: eval.map(|e| SealedEval { eval: e.id.clone(), n: e.n, report: e.report }),
        receipt: checked
            .and_then(|c| c.get("seal_id"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or(&seal.id)
            .to_string(),
        holds: checked.map(|_| broken.is_empty()),
        broken,
        asks: listed(units, &ids),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    // --- Details, one level each -----------------------------------------

    use super::{Crumb, CrumbEval, Step, seal_detail, unit_detail, work_detail};
    use crate::work::record as record_of;

    fn ev(kind: &str, id: &str, minute: u32, data: serde_json::Value) -> serde_json::Value {
        json!({"type": kind, "id": id, "time": format!("2026-10-08T11:{minute:02}:00Z"),
               "actor": {"kind": "human", "id": "local-user"}, "links": [], "data": data})
    }

    fn compiled(id: &str, title: &str, minute: u32) -> serde_json::Value {
        ev(
            "ask.compiled",
            id,
            minute,
            json!({"title": title, "delivery_mode": "native_dispatch",
            "host": {"name": "claude", "session_ref": "883b9d12", "session_ref_source": "capture"}}),
        )
    }

    /// The cards' sample: fix login open, health endpoint under Eval 3,
    /// readme fix sealed by Seal 4 on Eval 2, an old idea cancelled.
    fn sample() -> Vec<serde_json::Value> {
        let mut seal = ev(
            "seal.created",
            "sel_4",
            40,
            json!({"basis": {"asks": ["ask_r"]}, "disposition": "accepted"}),
        );
        seal["links"] = json!([{"rel": "seals", "id": "ask_r"}, {"rel": "seals", "id": "evl_2"}]);
        vec![
            compiled("ask_r", "readme fix", 1),
            ev("eval.opened", "evl_1", 2, json!({"basis": {"asks": []}})),
            ev("eval.opened", "evl_2", 3, json!({"basis": {"asks": ["ask_r"]}})),
            ev(
                "eval.completed",
                "evl_2",
                4,
                json!({"basis": {"asks": ["ask_r"]}, "report": {"faults": 0}}),
            ),
            seal,
            compiled("ask_h", "health endpoint", 5),
            ev(
                "eval.opened",
                "evl_3",
                6,
                json!({"basis": {"asks": ["ask_h"]},
                       "not_read": [{"kind": "generated", "folder": "data/", "files": 3}]}),
            ),
            ev(
                "eval.completed",
                "evl_3",
                7,
                json!({"basis": {"asks": ["ask_h"]}, "report": {"faults": 0}}),
            ),
            compiled("ask_f", "fix login", 29),
            compiled("ask_x", "old idea", 30),
            ev("ask.cancelled", "ask_x", 31, json!({})),
        ]
    }

    #[test]
    fn a_works_details_hold_its_ask_under_a_breadcrumb_and_nothing_of_its_round() {
        let events = sample();
        let (units, record) = (crate::ledger::project(&events), record_of(&events));
        let unit = |id: &str| units.iter().find(|u| u.ask_id == id).unwrap();
        let fix = work_detail(
            unit("ask_f"),
            &record,
            None,
            Some("Refresh the token"),
            Some("In src/login.rs"),
            0,
        );
        assert_eq!(fix.crumb, Crumb::default(), "not evaluated yet");
        assert_eq!(fix.ask.state, "DONE");
        assert_eq!(fix.ask.aside, "asked 2026-10-08 11:29 · sent");
        assert_eq!(
            fix.ask.lines,
            [
                "You asked:",
                "Refresh the token",
                "",
                "The prompt claude composed:",
                "In src/login.rs",
                "",
                "How it was sent:",
                "the agent took it"
            ],
            "a blank line between its parts (T11.2)"
        );
        let health = work_detail(unit("ask_h"), &record, None, None, None, 0);
        assert_eq!(
            health.crumb.eval,
            Some(CrumbEval {
                eval: "evl_3".into(),
                n: 3,
                report: Some(crate::ledger::Report::default())
            })
        );
        assert_eq!(health.crumb.seal, None, "not sealed");
        let readme = work_detail(unit("ask_r"), &record, None, None, None, 7 * 3_600_000);
        assert_eq!((readme.crumb.eval.unwrap().n, readme.crumb.seal.unwrap().n), (2, 1));
        assert_eq!(readme.ask.aside, "asked 2026-10-08 18:01 · sent", "in the Mac's time");
        let v = serde_json::to_value(&fix).unwrap();
        assert!(v.get("eval").is_none() && v.get("sections").is_none(), "no Eval or Seal section");
    }

    #[test]
    fn a_prompt_that_arrived_says_how_it_was_sent_and_when_as_t11_2_does() {
        let typed = |modified: bool| {
            let events = vec![
                ev(
                    "ask.compiled",
                    "ask_f",
                    28,
                    json!({"title": "fix login", "delivery_mode": "human_handoff",
                    "host": {"name": "claude"}}),
                ),
                ev(
                    "ask.submission",
                    "ask_f",
                    29,
                    json!({"state": "observed", "as_modified": modified,
                    "host": {"name": "claude", "session_ref": "883b9d12"}}),
                ),
            ];
            let (units, record) = (crate::ledger::project(&events), record_of(&events));
            work_detail(&units[0], &record, None, None, None, 0).ask.lines.last().cloned()
        };
        assert_eq!(
            typed(false).as_deref(),
            Some("typed into claude's pane · word for word · 11:29")
        );
        assert_eq!(typed(true).as_deref(), Some("typed into claude's pane · reworded · 11:29"));
    }

    #[test]
    fn a_prompt_still_to_send_waits_for_proceeding_as_11_2_says() {
        let events = vec![ev(
            "ask.compiled",
            "ask_t",
            20,
            json!({"title": "telemetry",
            "delivery_mode": "human_handoff", "host": {"name": "claude"}}),
        )];
        let (units, record) = (crate::ledger::project(&events), record_of(&events));
        let d = work_detail(&units[0], &record, None, None, None, 0);
        assert_eq!(
            d.ask.lines.last().map(String::as_str),
            Some("not sent yet, waiting for proceeding")
        );
        assert!(d.ask.aside.ends_with(" · not sent yet"), "{}", d.ask.aside);
    }

    /// A unit's Details: its workflow in the order it happened, each Ask
    /// and follow-up, each Eval with what it found, and its Seal or none.
    #[test]
    fn a_units_details_are_its_workflow_in_order() {
        let mut events = sample();
        let mut follow = compiled("ask_g", "return 503 while the database is down", 8);
        follow["links"] = json!([{"rel": "follows", "id": "evl_3"}]);
        events.insert(8, follow);
        let (units, record) = (crate::ledger::project(&events), record_of(&events));
        let work = crate::work::work(&units, &record);
        let judges = |id: &str| {
            (id == "evl_3").then(|| {
                crate::record::Record::parse(&json!({
                    "schema": "ringframe.eval/2", "eval_id": "evl_3",
                    "requirements": [
                        {"id": "a", "text": "a", "result": "met", "agreed": 1, "readings": []},
                        {"id": "b", "text": "b", "result": "not_met", "agreed": 1, "readings": []}]
                }))
                .unwrap()
            })
        };
        let health = work.of_ask("ask_h").unwrap();
        let now = crate::turns::millis(&units[0].asked_at).unwrap();
        let d = unit_detail(health, &units, &work.record, &judges, (now, 0));
        assert_eq!(
            (d.title.as_str(), d.aside.as_str()),
            ("health endpoint", "2 Asks · claude · Today · recorded before 0.9, read only")
        );
        assert_eq!(
            d.steps,
            [
                Step::Ask {
                    unit: "ask_h".into(),
                    title: "health endpoint".into(),
                    follow_up: false,
                    aside: "claude · sent 11:05".into(),
                },
                Step::Eval {
                    eval: "evl_3".into(),
                    n: 3,
                    report: Some(crate::ledger::Report::default()),
                    aside: "read 11:07 · 1 thing to look at · 1 settled".into(),
                },
                Step::Ask {
                    unit: "ask_g".into(),
                    title: "return 503 while the database is down".into(),
                    follow_up: true,
                    aside: "claude · sent 11:08".into(),
                },
                Step::NotSealed,
            ]
        );
        let readme = work.of_ask("ask_r").unwrap();
        let d = unit_detail(readme, &units, &work.record, &|_| None, (0, 0));
        assert_eq!(d.aside, "1 Ask · claude · Today · recorded before 0.9, read only");
        assert_eq!(
            d.steps.last(),
            Some(&Step::Seal {
                seal: "sel_4".into(),
                n: 1,
                decision: "accepted".into(),
                reason: None,
                aside: "11:40 · by you".into()
            })
        );
        let v = serde_json::to_value(&d).unwrap();
        assert_eq!(v["steps"][1]["step"], "eval");
        assert_eq!(v["status"], json!({"state": "sealed", "decision": "accepted"}));
    }

    #[test]
    fn a_seals_details_say_its_decision_its_eval_its_receipt_and_its_asks() {
        let events = sample();
        let (units, record) = (crate::ledger::project(&events), record_of(&events));
        let held = json!({"seal_id": "sel_4", "codes": [], "subject_matches": true});
        let d = seal_detail(&record.seals[0], &units, &record, Some(&held));
        assert_eq!((d.decision.as_str(), d.holds), ("accepted", Some(true)));
        let v = serde_json::to_value(&d).unwrap();
        assert!(v.get("by").is_none(), "the record names no one but you, so it says no one (11.4)");
        assert_eq!(
            d.eval.as_ref().map(|e| (e.n, e.report)),
            Some((2, Some(crate::ledger::Report::default())))
        );
        assert_eq!(d.asks.iter().map(|a| a.title.as_str()).collect::<Vec<_>>(), ["readme fix"]);
        let moved = json!({"seal_id": "sel_4", "codes": ["seal.receipt_tampered"], "subject_matches": false});
        let d = seal_detail(&record.seals[0], &units, &record, Some(&moved));
        assert_eq!(d.holds, Some(false));
        assert_eq!(
            d.broken,
            [
                "the receipt on disk is not the one that was sealed",
                "the work has moved on since it was sealed"
            ]
        );
        assert_eq!(seal_detail(&record.seals[0], &units, &record, None).holds, None, "not checked");
    }
}
