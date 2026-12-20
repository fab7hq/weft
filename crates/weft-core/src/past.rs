//! What History lists beside the ended sessions: each Eval of a session's or
//! an item's work with what the person decided on it, and the work recorded
//! before 0.9. Newest first, found by title, agent, decision or reason.

use serde::{Deserialize, Serialize};

use crate::ledger::Unit;
use crate::words::{fill, word};
use crate::work::{Eval, Seal, Work};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Past {
    pub reviewed: Vec<Row>,
    /// Asks and what came of them: there to be read.
    pub before: Vec<Row>,
}

/// One row, in the words a person reads.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    /// The Eval reviewed, or the first Ask of the work from before.
    pub id: String,
    pub title: String,
    /// The harness whose work it is, or the team.
    pub by: String,
    /// When it was decided, else read, else asked, in milliseconds since the
    /// epoch.
    pub at: i64,
    /// `rejected · broke something`, or `no decision`.
    pub decided: String,
    /// `1 found`, or `nothing found`; none when nothing read it.
    #[serde(default)]
    pub found: Option<String>,
    /// It was read and nothing was found.
    #[serde(default)]
    pub clean: bool,
}

fn decided(seal: Option<&Seal>) -> String {
    let Some(s) = seal else { return word("past.undecided").into() };
    let decision = crate::tree::decision(&s.disposition);
    match s.reason.as_deref() {
        Some(r) => format!("{decision} · {}", word(&format!("seal.r.{r}"))),
        None => decision,
    }
}

/// What an Eval found, in words, and whether that is nothing.
fn found(e: Option<&Eval>) -> (Option<String>, bool) {
    let Some((look, unchecked)) = e.and_then(Eval::counts) else { return (None, false) };
    let say = |key: &str, n: usize| (n > 0).then(|| fill(key, &[("n", &n.to_string())]));
    let parts: Vec<String> = [say("report.found", look), say("evline.unchecked", unchecked)]
        .into_iter()
        .flatten()
        .collect();
    match parts.is_empty() {
        true => (Some(word("report.nothing_found").into()), true),
        false => (Some(parts.join(" · ")), false),
    }
}

/// A project's, from its record: `named` says what a unit is called and who
/// worked on it.
pub fn past(work: &Work, units: &[Unit], named: &dyn Fn(&str) -> (String, String)) -> Past {
    let at = |t: &str| crate::turns::millis(t).unwrap_or_default();
    let (evals, seals) = (&work.record.evals, &work.record.seals);
    let reviewed = evals.iter().filter(|e| e.completed() && !e.voided).filter_map(|e| {
        let (title, by) = named(&e.of.as_ref()?.unit);
        let seal = seals.iter().rev().find(|s| s.eval.as_deref() == Some(e.id.as_str()));
        let when = seal.map(|s| at(&s.at)).or(e.completed_at.as_deref().map(at));
        let (found, clean) = found(Some(e));
        let (id, at) = (e.id.clone(), when.unwrap_or_default());
        Some(Row { id, title, by, at, decided: decided(seal), found, clean })
    });
    let before = work.units.iter().filter_map(|u| {
        let root = units.iter().find(|a| a.ask_id == u.root)?;
        let seal = u.seals.last().and_then(|id| seals.iter().find(|s| &s.id == id));
        let read = match seal {
            Some(s) => s.eval.as_deref(),
            None => u.evals.last().map(String::as_str),
        };
        let eval = read.and_then(|id| evals.iter().find(|e| e.id == id));
        let when = seal.map(|s| at(&s.at)).or(eval.and_then(|e| e.completed_at.as_deref()).map(at));
        let (found, clean) = found(eval);
        Some(Row {
            id: u.root.clone(),
            title: root.title.clone(),
            by: root.harness.clone(),
            at: when.unwrap_or_else(|| at(&root.asked_at)),
            decided: decided(seal),
            found,
            clean,
        })
    });
    let newest = |mut rows: Vec<Row>| {
        rows.sort_by_key(|r| std::cmp::Reverse(r.at));
        rows
    };
    Past { reviewed: newest(reviewed.collect()), before: newest(before.collect()) }
}

/// Whether a row holds every word of `q`, ignoring case, in its title, its
/// agent, its decision or its reason.
pub fn matches(r: &Row, q: &str) -> bool {
    let text = format!("{} {} {}", r.title, r.by, r.decided).to_lowercase();
    q.to_lowercase().split_whitespace().all(|w| text.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::project;
    use serde_json::{Value, json};

    fn at(minute: u32) -> String {
        format!("2026-10-25T10:{minute:02}:00Z")
    }

    fn asked(id: &str, title: &str, minute: u32) -> Value {
        json!({"type": "ask.compiled", "id": id, "time": at(minute), "links": [],
               "actor": {"kind": "human", "id": "local-user"},
               "data": {"title": title, "delivery_mode": "native_dispatch",
                        "host": {"name": "codex"}}})
    }

    /// An Ask judged `verdict` and sealed as `disposition`, for `reason`.
    fn sealed(
        ask: &str,
        n: u32,
        verdict: &str,
        disposition: &str,
        reason: Option<&str>,
    ) -> Vec<Value> {
        let (eval, seal) = (format!("evl_{n}"), format!("sel_{n}"));
        let basis = json!({"asks": [ask]});
        let mut data = json!({"basis": basis, "disposition": disposition});
        if let Some(r) = reason {
            data["reason"] = json!(r);
        }
        vec![
            json!({"type": "eval.opened", "id": eval, "time": at(n), "data": {"basis": basis}}),
            json!({"type": "eval.completed", "id": eval, "time": at(n),
                   "data": {"basis": basis, "report": {"faults": usize::from(verdict != "aligned")}}}),
            json!({"type": "seal.created", "id": seal, "time": at(n + 1),
                   "actor": {"kind": "human", "id": "local-user"},
                   "links": [{"rel": "seals", "id": ask}, {"rel": "seals", "id": eval}],
                   "data": data}),
        ]
    }

    fn rows() -> Past {
        let mut events = vec![
            asked("ask_1", "health endpoint", 1),
            asked("ask_2", "readme fix", 2),
            asked("ask_3", "build number", 3),
            asked("ask_4", "still open", 4),
        ];
        events.extend(sealed("ask_1", 10, "drifted", "rejected", Some("broke_something")));
        events.extend(sealed("ask_2", 20, "aligned", "deferred", Some("waiting_on_something")));
        events.extend(sealed("ask_3", 30, "aligned", "accepted", None));
        let of = |unit: &str| json!({"unit": unit, "revision": "r"});
        let read = |eval: &str, n: u32, unit: &str, report: Value| {
            let data = json!({"basis": of(unit), "report": report});
            let opened = json!({"type": "eval.opened", "id": eval, "time": at(n), "data": {"basis": of(unit)}});
            [opened, json!({"type": "eval.completed", "id": eval, "time": at(n), "data": data})]
        };
        events.extend(read("evl_40", 40, "session:s1", json!({"faults": 2, "cannot_settle": 1})));
        events.extend(read("evl_41", 41, "item:i1", json!({"faults": 0})));
        events.push(json!({"type": "eval.opened", "id": "evl_42", "time": at(42),
                           "data": {"basis": of("session:s1")}}));
        events.push(json!({"type": "seal.created", "id": "sel_41", "time": at(45),
                           "links": [{"rel": "seals", "id": "evl_41"}],
                           "data": {"disposition": "accepted"}}));
        let units = project(&events);
        let named = |unit: &str| match unit {
            "item:i1" => ("Round · Nov 28".to_string(), "game research".to_string()),
            _ => ("retry the upload".to_string(), "codex".to_string()),
        };
        past(&crate::work::work(&units, &crate::work::record(&events)), &units, &named)
    }

    #[test]
    fn each_eval_is_listed_with_its_decision_and_the_work_from_before_apart() {
        let p = rows();
        let said = |rows: &[Row]| -> Vec<String> {
            let one = |r: &Row| {
                let found = r.found.as_deref().unwrap_or("-");
                format!("{} · {}: {} · {found}", r.title, r.by, r.decided)
            };
            rows.iter().map(one).collect()
        };
        assert_eq!(
            said(&p.reviewed),
            [
                "Round · Nov 28 · game research: accepted · nothing found",
                "retry the upload · codex: no decision · 2 found · 1 not checked",
            ],
            "one that still reads is on its session's line"
        );
        assert_eq!(
            said(&p.before),
            [
                "build number · codex: accepted · nothing found",
                "readme fix · codex: parked · waiting on something · nothing found",
                "health endpoint · codex: rejected · broke something · 1 found",
                "still open · codex: no decision · -",
            ]
        );
        assert!(p.reviewed[0].clean && !p.reviewed[1].clean && !p.before[3].clean);
    }

    #[test]
    fn a_row_is_found_by_its_title_agent_decision_or_reason() {
        let p = rows();
        let found = |q: &str| -> Vec<String> {
            let all = p.reviewed.iter().chain(&p.before);
            all.filter(|r| matches(r, q)).map(|r| r.title.clone()).collect()
        };
        assert_eq!(found("Broke"), ["health endpoint"], "by reason");
        assert_eq!(found("parked"), ["readme fix"], "by decision");
        assert_eq!(found("game"), ["Round · Nov 28"], "by team");
        assert_eq!(found("codex accepted"), ["build number"], "every word");
        assert_eq!(found("").len(), 6, "nothing typed lists all");
        assert!(found("superseded").is_empty());
    }
}
