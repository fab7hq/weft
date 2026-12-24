//! Seal: the person's decision on an Eval. What one holds, and whether it is
//! still as it was written; it gates nothing.

use serde_json::{Value, json};

use crate::evaluate::{EvalError, ledger, str_of};
use crate::workspace::Workspace;
use crate::{digest, evaluate, sessions, store};

pub const DISPOSITIONS: [&str; 4] = ["accepted", "rejected", "deferred", "abandoned"];

/// The receipt of a Seal on an Eval of a unit of work.
pub(crate) const UNIT_SEAL_SCHEMA: &str = "ringframe.seal/2";

/// Why a change was not accepted, from a fixed list per disposition, so a
/// rejection for the workflow reads apart from one for the work.
pub fn reasons(disposition: &str) -> &'static [&'static str] {
    match disposition {
        "rejected" => &["wrong_approach", "broke_something", "not_what_i_asked"],
        "deferred" => &["finish_later", "waiting_on_something"],
        "abandoned" => &["not_needed", "superseded"],
        _ => &[],
    }
}

/// Refuses a disposition, or a reason for it, that is not one of the fixed ones.
pub(crate) fn check_choice(disposition: &str, reason: Option<&str>) -> Result<(), EvalError> {
    if !DISPOSITIONS.contains(&disposition) {
        return Err(ledger(
            "seal.disposition",
            format!(
                "'{disposition}' not in ({})",
                DISPOSITIONS.iter().map(|d| format!("'{d}'")).collect::<Vec<_>>().join(", ")
            ),
        ));
    }
    if let Some(reason) = reason.filter(|r| !reasons(disposition).contains(r)) {
        let known = reasons(disposition);
        return Err(ledger(
            "seal.reason",
            if known.is_empty() {
                format!("'{reason}': {disposition} takes no reason")
            } else {
                format!("'{reason}' is not a reason to be {disposition}: {}", known.join(", "))
            },
        ));
    }
    Ok(())
}

pub(crate) fn limitations() -> Vec<String> {
    vec![
        "a Seal is a decision record; it does not merge, publish, deploy, or certify correctness"
            .to_string(),
        "the Eval it records is an observation, not a gate".to_string(),
    ]
}

fn strings(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

/// Only the person seals, by being there: no agent, policy or grant does.
pub(crate) fn is_the_person(actor: &Value) -> bool {
    let authority = str_of(actor, "authority");
    str_of(actor, "kind") == "human" && (authority.is_empty() || authority == "interactive")
}

pub(crate) fn eval_fact(ws: &Workspace, record: Option<&Value>, subject_sha: &Value) -> Value {
    let Some(record) = record else { return Value::Null };
    let eval_id = str_of(record, "eval_id");
    let path = ws.rf_dir().join(format!("evals/{eval_id}/record.json"));
    let age = sessions::parse_time(&str_of(record, "time"))
        .map_or(0, |t| (sessions::now_millis() - t) / 1000);
    json!({
        "eval_id": eval_id, "report": crate::tasks::report_counts(record),
        "sha256": digest::sha256_file(&path).unwrap_or_default(),
        "subject_matches": record["subject"]["sha256"] == *subject_sha,
        "age_s": age,
    })
}

/// What checking a receipt is doing, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SealStep {
    /// Reading the receipt and the Eval it records.
    Checking,
    /// Reading every file of the worktree as it is now.
    Files,
}

/// How far a receipt check is: its step, and while the worktree is
/// read, how many of its files are (`done` of `total`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SealProgress {
    pub step: SealStep,
    pub done: usize,
    pub total: usize,
}

/// The `key` of each object in a list.
fn strings_of(list: &Value, key: &str) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v[key].as_str().map(str::to_string))
        .collect()
}

/// Each decision with `pins`: the files of its windows as the Eval's change
/// had them, and those the decisions it takes the place of rested on, as they
/// are now. A decision about requirements alone has none. With no Eval, or
/// its change view gone, nothing is pinned.
pub(crate) fn pinned(ws: &Workspace, record: Option<&Value>, decisions: Vec<Value>) -> Vec<Value> {
    let changes = record.and_then(|r| {
        let id = r["eval_id"].as_str()?;
        let bytes = std::fs::read(ws.rf_dir().join(format!("evals/{id}/changes.json"))).ok()?;
        serde_json::from_slice::<Value>(&bytes).ok()
    });
    let questions = record.map(|r| r["questions"].clone()).unwrap_or(Value::Null);
    let earlier = crate::decisions::all(ws);
    decisions
        .into_iter()
        .map(|mut d| {
            let windows = strings(&d, "windows");
            let mut pins = match &changes {
                Some(c) if !windows.is_empty() => crate::knowledge::pins_for(ws, c, &windows),
                _ => Vec::new(),
            };
            if let Some(c) = &changes {
                for p in
                    crate::knowledge::pins_for_requirements(ws, c, &strings(&d, "requirements"))
                {
                    if !pins.contains(&p) {
                        pins.push(p);
                    }
                }
            }
            // A decision about a change against a rule rests on the rule too.
            let q = questions.as_array().into_iter().flatten().find(|q| q["id"] == d["question"]);
            for rule in q.map(|q| strings_of(&q["rules"], "source")).unwrap_or_default() {
                if let Some(c) = &changes
                    && let Some(p) = crate::knowledge::pin_source(ws, c, &rule)
                    && !pins.contains(&p)
                {
                    pins.push(p);
                }
            }
            let before = crate::decisions::superseded_by(&d);
            for old in earlier.iter().filter(|o| before.iter().any(|b| o["id"] == json!(b))) {
                let Some(c) = &changes else { break };
                for p in crate::knowledge::pins_again(ws, c, &old["pins"]) {
                    let held = |h: &Value| h["repo"] == p["repo"] && h["path"] == p["path"];
                    if !pins.iter().any(held) {
                        pins.push(p);
                    }
                }
            }
            d["pins"] = json!(pins);
            d
        })
        .collect()
}

/// Re-verify the receipt and its Eval record now, and say whether the subject
/// still matches. It decides nothing.
pub fn check(ws: &Workspace, seal_id: &str) -> Result<Value, EvalError> {
    check_told(ws, seal_id, &|_| {})
}

/// `check`, telling `progress` each step as it starts, and while the
/// worktree is read, how many of its files are.
pub fn check_told(
    ws: &Workspace,
    seal_id: &str,
    progress: &dyn Fn(SealProgress),
) -> Result<Value, EvalError> {
    progress(SealProgress { step: SealStep::Checking, done: 0, total: 0 });
    let mut codes: Vec<String> = Vec::new();
    let p = ws.rf_dir().join(format!("seals/{seal_id}.json"));
    let created = store::events(ws)?
        .into_iter()
        .find(|e| e["type"] == "seal.created" && str_of(e, "id") == seal_id);
    let (Some(created), true) = (created, p.exists()) else {
        return Ok(json!({"seal_id": seal_id, "fresh": false, "codes": ["seal.receipt_missing"]}));
    };
    if digest::sha256_file(&p).unwrap_or_default() != str_of(&created["data"]["artifact"], "sha256")
    {
        codes.push("seal.receipt_tampered".into());
    }
    let receipt: Value = serde_json::from_slice(&std::fs::read(&p)?)
        .map_err(|e| ledger("seal.receipt_missing", e.to_string()))?;
    let fact = receipt["eval"].clone();
    if !fact.is_null() {
        let eval_path = ws.rf_dir().join(format!("evals/{}/record.json", str_of(&fact, "eval_id")));
        if !eval_path.exists()
            || digest::sha256_file(&eval_path).unwrap_or_default() != str_of(&fact, "sha256")
        {
            codes.push("seal.eval_changed".into());
        }
    }
    let subject = receipt["subject"].clone();
    let now_digest = if receipt["basis"]["unit"].is_string() {
        // The work is still what was sealed while the unit's own files are.
        let brief = evaluate::load_brief(ws, &str_of(&fact, "eval_id"))?;
        let same = crate::unit::changed_since(ws, &brief["unit"]).is_empty();
        same.then(|| str_of(&subject, "sha256"))
    } else if subject["kind"].is_null() {
        None
    } else {
        let files = |done, total| progress(SealProgress { step: SealStep::Files, done, total });
        let (kind, reference) = (str_of(&subject, "kind"), str_of(&subject, "ref"));
        evaluate::subject_digest_with(ws, &kind, &reference, &files).ok()
    };
    Ok(json!({
        "seal_id": seal_id, "fresh": codes.is_empty(), "codes": codes,
        "disposition": receipt["disposition"], "basis": receipt["basis"],
        "eval": if fact.is_null() { Value::Null } else {
            json!({"eval_id": fact["eval_id"], "report": fact["report"]})
        },
        "subject_matches": now_digest.is_some_and(|d| Value::String(d) == subject["sha256"]),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{a_sessions_work, eval_bench, review, seal_with, settled};

    /// A session's work, its Eval settled (`fine`, everything done; otherwise
    /// nothing), and that Eval.
    fn judged(ws: &Workspace, fine: bool) -> (String, Value) {
        let id = review(ws, &a_sessions_work(ws));
        let record = settled(ws, &id, fine);
        (id, record)
    }

    fn code(result: Result<Value, crate::api::Error>) -> String {
        result.unwrap_err().code().to_string()
    }

    #[test]
    fn faults_found_never_block_the_seal() {
        eval_bench(|ws| {
            let (id, record) = judged(ws, false);
            assert!(!evaluate::array_of(&record["report"], "faults").is_empty());
            let receipt = seal_with(ws, &id, "accepted", None).unwrap();
            assert_eq!(receipt["eval"]["report"], crate::tasks::report_counts(&record));
            assert_eq!(receipt["disposition"], "accepted");
            assert_eq!(store::events(ws).unwrap().pop().unwrap()["type"], "seal.created");
        });
    }

    #[test]
    fn a_voided_eval_is_not_sealed_on() {
        eval_bench(|ws| {
            let (id, _) = judged(ws, true);
            evaluate::void_eval(ws, &id, "the judges were scripts", None).unwrap();
            assert_eq!(code(seal_with(ws, &id, "accepted", None)), "seal.eval_not_completed");
        });
    }

    #[test]
    fn check_detects_tampering() {
        eval_bench(|ws| {
            let (id, _) = judged(ws, true);
            let seal_id = str_of(&seal_with(ws, &id, "accepted", None).unwrap(), "seal_id");
            let p = ws.rf_dir().join(format!("seals/{seal_id}.json"));
            crate::testing::run(&["chmod", "600", &p.to_string_lossy()]);
            let text = std::fs::read_to_string(&p).unwrap().replace("accepted", "rejected");
            std::fs::write(&p, text).unwrap();
            let chk = check(ws, &seal_id).unwrap();
            assert_eq!(chk["fresh"], false);
            assert_eq!(chk["codes"], json!(["seal.receipt_tampered"]));
            assert_eq!(
                check(ws, "sel_nope").unwrap(),
                json!({"seal_id": "sel_nope", "fresh": false, "codes": ["seal.receipt_missing"]})
            );
        });
    }

    /// Each disposition has its own reasons, and accepted has none.
    #[test]
    fn a_choice_outside_the_fixed_ones_is_refused() {
        let refused = |disposition, reason| check_choice(disposition, reason).unwrap_err();
        assert!(refused("vibes", None).to_string().contains("seal.disposition"));
        for (disposition, reason) in
            [("rejected", "vibes"), ("rejected", "finish_later"), ("accepted", "not_needed")]
        {
            let e = refused(disposition, Some(reason)).to_string();
            assert!(e.contains("seal.reason"), "{disposition} {reason}: {e}");
        }
        check_choice("rejected", Some("wrong_approach")).unwrap();
        check_choice("deferred", None).unwrap();
    }
}
