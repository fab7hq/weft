//! Seal: the person's decision to close the open Asks. It records the latest
//! Eval as a fact and gates nothing.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::store::LedgerError;
use crate::workspace::Workspace;
use crate::{ask, digest, evaluate, ids, schema, sessions, store};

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
pub(crate) fn check_choice(disposition: &str, reason: Option<&str>) -> Result<(), SealError> {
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

/// The Seal was not written, and the codes say what stopped it. The refusal
/// itself is recorded.
#[derive(Debug)]
pub struct Refused {
    pub codes: Vec<String>,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.codes.join(", "))
    }
}

impl std::error::Error for Refused {}

#[derive(Debug)]
pub enum SealError {
    Refused(Refused),
    Other(ask::AskError),
}

impl std::fmt::Display for SealError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SealError::Refused(e) => write!(f, "{e}"),
            SealError::Other(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for SealError {}

impl<T: Into<ask::AskError>> From<T> for SealError {
    fn from(e: T) -> Self {
        SealError::Other(e.into())
    }
}

pub(crate) fn ledger(code: &str, detail: impl Into<String>) -> SealError {
    SealError::Other(ask::AskError::Ledger(LedgerError::new_public(code, detail)))
}

fn str_of(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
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

pub fn create(
    ws: &Workspace,
    disposition: &str,
    eval_id: Option<&str>,
    reason: Option<&str>,
    note: Option<&str>,
    actor: Option<&Value>,
) -> Result<Value, SealError> {
    create_with(ws, disposition, eval_id, reason, note, actor, None)
}

/// What sealing, or checking a receipt, is doing, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SealStep {
    /// Reading the open work and the Eval it records, or the receipt.
    Checking,
    /// Reading every file of the worktree as it is now.
    Files,
    /// Writing the receipt.
    Writing,
}

/// How far a Seal or a receipt check is: its step, and while the worktree is
/// read, how many of its files are (`done` of `total`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SealProgress {
    pub step: SealStep,
    pub done: usize,
    pub total: usize,
}

/// `create`, with the person's answers to the Eval's questions
/// (`{"answers": [{question, answer, words, ms}]}`): each question becomes a
/// decision, `not_sure` where it has no answer. The disposition and reason
/// stay the person's own choice; nothing is derived from the answers.
pub fn create_with(
    ws: &Workspace,
    disposition: &str,
    eval_id: Option<&str>,
    reason: Option<&str>,
    note: Option<&str>,
    actor: Option<&Value>,
    answers: Option<&Value>,
) -> Result<Value, SealError> {
    create_told(ws, (disposition, eval_id, reason, note), actor, answers, &|_| {})
}

/// `create_with`, telling `progress` each step as it starts, and while the
/// worktree is read, how many of its files are.
pub fn create_told(
    ws: &Workspace,
    (disposition, eval_id, reason, note): (&str, Option<&str>, Option<&str>, Option<&str>),
    actor: Option<&Value>,
    answers: Option<&Value>,
    progress: &dyn Fn(SealProgress),
) -> Result<Value, SealError> {
    progress(SealProgress { step: SealStep::Checking, done: 0, total: 0 });
    check_choice(disposition, reason)?;
    let actor = actor.cloned().unwrap_or_else(
        || json!({"kind": "human", "id": "local-user", "authority": "interactive"}),
    );
    let mut codes: Vec<String> = Vec::new();
    let mut asks = ask::open_asks(ws)?;
    let mut ask_ids: Vec<String> = asks.iter().map(|a| str_of(a, "ask_id")).collect();
    if ask_ids.is_empty() {
        codes.push("seal.no_open_ask".into());
    }
    let mut record = match eval_id {
        Some(id) => evaluate::load_record(ws, id)?,
        None => evaluate::latest_for(ws, &ask_ids)?,
    };
    if eval_id.is_some() {
        match &record {
            None => codes.push("seal.eval_missing".into()),
            Some(_) if evaluate::voided(ws)?.contains_key(eval_id.unwrap_or_default()) => {
                codes.push("seal.eval_voided".into());
                record = None;
            }
            Some(r) => {
                let basis: BTreeSet<String> = strings(&r["basis"], "asks").into_iter().collect();
                if !ask_ids.iter().any(|a| basis.contains(a)) {
                    codes.push("seal.eval_unrelated".into());
                    record = None;
                }
            }
        }
    }
    // A Seal on an Eval seals what it judged: the open Asks it covers, one
    // unit of work, and none asked since.
    if let Some(r) = &record {
        let basis: BTreeSet<String> = strings(&r["basis"], "asks").into_iter().collect();
        asks.retain(|a| basis.contains(&str_of(a, "ask_id")));
        ask_ids.retain(|a| basis.contains(a));
    }
    if !is_the_person(&actor) {
        codes.push("seal.not_a_person".into());
    }
    let seal_id = ids::new_id("sel");
    let decisions = crate::decisions::for_seal(
        record.as_ref().unwrap_or(&Value::Null),
        answers.unwrap_or(&Value::Null),
        &seal_id,
    )
    .map_err(|e| ledger("seal.answers", e))?;
    let decisions = pinned(ws, record.as_ref(), decisions);
    // Not a Git repository: the receipt still records the decision. An Eval
    // of one unit's own change, ended where the next unit began, is sealed
    // at that end.
    let bounded = record
        .as_ref()
        .filter(|r| r["span"]["end_kind"] == "next_unit")
        .map(|r| ("git_commit".to_string(), str_of(&r["span"], "end")));
    let subject = match bounded.map_or_else(|| evaluate::default_subject(ws), Ok) {
        Ok((kind, reference)) => {
            let files = |done, total| {
                progress(SealProgress { step: SealStep::Files, done, total });
            };
            match evaluate::subject_digest_with(ws, &kind, &reference, &files) {
                Ok(sha) => json!({"kind": kind, "ref": reference, "sha256": sha}),
                Err(_) => json!({"kind": null, "ref": null, "sha256": null}),
            }
        }
        Err(_) => json!({"kind": null, "ref": null, "sha256": null}),
    };
    progress(SealProgress { step: SealStep::Writing, done: 0, total: 0 });
    let fact = eval_fact(ws, record.as_ref(), &subject["sha256"]);
    let mut authority_block = actor.clone();
    if is_the_person(&actor) {
        authority_block["authority"] = json!("interactive");
    }
    let mut base = json!({
        "basis": {"asks": ask_ids}, "eval": fact, "subject": subject,
        "disposition": disposition, "authority": authority_block,
    });
    if let Some(reason) = reason {
        base["reason"] = json!(reason);
    }
    if let Some(note) = note.filter(|n| !n.is_empty()) {
        base["note"] = json!(note);
    }
    base["decisions"] = json!(decisions);
    let mut links: Vec<Value> = base["basis"]["asks"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|a| json!({"rel": "seals", "id": a}))
        .collect();
    if let Some(r) = &record {
        links.push(json!({"rel": "seals", "id": r["eval_id"]}));
    }
    if !codes.is_empty() {
        let mut data = base.clone();
        data["refusal_codes"] = json!(codes);
        let ev = json!({
            "schema": store::SCHEMA, "event_id": ids::new_id("evt"), "type": "seal.refused",
            "time": sessions::now(), "id": seal_id, "actor": actor, "links": links, "data": data
        });
        schema::validate_event(&ev)?;
        store::append(ws, &ev)?;
        return Err(SealError::Refused(Refused { codes }));
    }
    let mut limits = limitations();
    if base["eval"].is_null() {
        limits.push("no Eval over these Asks; the decision rests on the person alone".into());
    } else if base["eval"]["subject_matches"] != json!(true) {
        limits.push(
            "the subject changed after the Eval; its report describes an earlier state".into(),
        );
    }
    limits.extend(evaluate::observed_limits(ws, &ask_ids)?);
    let time = sessions::now();
    let mut receipt = json!({"schema": "ringframe.seal/1", "seal_id": seal_id});
    for (k, v) in base.as_object().into_iter().flatten() {
        receipt[k] = v.clone();
    }
    receipt["asks"] = json!(
        asks.iter()
            .map(|a| json!({"ask_id": a["ask_id"], "title": a["title"]}))
            .collect::<Vec<_>>()
    );
    receipt["limitations"] = json!(limits);
    receipt["time"] = json!(time);
    let mut bytes = store::canonical(&receipt);
    bytes.push(b'\n');
    let reference = store::publish(ws, &format!("seals/{seal_id}.json"), &bytes, "seal_receipt")?;
    let mut data = base;
    data["artifact"] = reference;
    let ev = json!({
        "schema": store::SCHEMA, "event_id": ids::new_id("evt"), "type": "seal.created",
        "time": time, "id": seal_id, "actor": actor, "links": links, "data": data
    });
    schema::validate_event(&ev)?;
    store::append(ws, &ev)?;
    // The knowledge moves to what was sealed; a view that cannot be written
    // is rebuilt the next time it is read, so the Seal stands either way.
    if let Err(e) = crate::knowledge::refresh(ws) {
        eprintln!("ringframe: the knowledge view was not refreshed: {e}");
    }
    Ok(receipt)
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
/// had them. A decision about requirements alone has none. With no Eval, or
/// its change view gone, nothing is pinned.
pub(crate) fn pinned(ws: &Workspace, record: Option<&Value>, decisions: Vec<Value>) -> Vec<Value> {
    let changes = record.and_then(|r| {
        let id = r["eval_id"].as_str()?;
        let bytes = std::fs::read(ws.rf_dir().join(format!("evals/{id}/changes.json"))).ok()?;
        serde_json::from_slice::<Value>(&bytes).ok()
    });
    let questions = record.map(|r| r["questions"].clone()).unwrap_or(Value::Null);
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
            d["pins"] = json!(pins);
            d
        })
        .collect()
}

/// Re-verify the receipt and its Eval record now, and say whether the subject
/// still matches. It decides nothing.
pub fn check(ws: &Workspace, seal_id: &str) -> Result<Value, SealError> {
    check_told(ws, seal_id, &|_| {})
}

/// `check`, telling `progress` each step as it starts, and while the
/// worktree is read, how many of its files are.
pub fn check_told(
    ws: &Workspace,
    seal_id: &str,
    progress: &dyn Fn(SealProgress),
) -> Result<Value, SealError> {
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
    use crate::testing::{commit, confirm_ask, eval_bench, opened};

    fn codes_of(e: SealError) -> Vec<String> {
        match e {
            SealError::Refused(r) => r.codes,
            other => panic!("wanted a refusal, got {other}"),
        }
    }

    /// Two Asks, a work commit, and an Eval settled by its tasks: `fine`,
    /// everything done; otherwise nothing.
    fn judged(ws: &Workspace, fine: bool) -> (String, String, Value) {
        let o = crate::testing::opened_with_requirement(ws);
        let rec = crate::testing::settled(ws, &str_of(&o.out, "eval_id"), fine);
        (o.a, o.b, rec)
    }

    fn strings_at(v: &Value, key: &str) -> Vec<String> {
        strings(v, key)
    }

    /// A Seal's receipt says who observed its Asks, or that
    /// nothing was.
    #[test]
    fn a_seal_names_who_observed_its_asks_or_that_nothing_was() {
        eval_bench(|ws| {
            confirm_ask(ws, b"p\n");
            let receipt = create(ws, "deferred", None, None, None, None).unwrap();
            let limits = strings_at(&receipt, "limitations");
            assert!(limits.contains(&crate::evaluate::NOTHING_OBSERVED.to_string()), "{limits:?}");
        });
        eval_bench(|ws| {
            let ask = confirm_ask(ws, b"p\n");
            let typed = crate::ask::prompt_text(ws, ask["ask_id"].as_str().unwrap()).unwrap();
            crate::observe::prompt(ws, "weft", "claude-code", "s1", &typed, None).unwrap();
            let receipt = create(ws, "deferred", None, None, None, None).unwrap();
            let limits = strings_at(&receipt, "limitations");
            assert!(limits.contains(&"submission observed by weft".to_string()), "{limits:?}");
        });
    }

    #[test]
    fn seal_closes_the_open_asks_and_records_the_eval_as_a_fact() {
        eval_bench(|ws| {
            let (a, b, rec) = judged(ws, true);
            let receipt =
                create(ws, "accepted", None, None, Some("good enough for the demo"), None).unwrap();
            assert!(str_of(&receipt, "seal_id").starts_with("sel_"));
            assert_eq!(receipt["basis"], json!({"asks": [a, b]}));
            assert_eq!(receipt["disposition"], "accepted");
            assert_eq!(receipt["eval"]["eval_id"], rec["eval_id"]);
            assert_eq!(receipt["eval"]["report"], crate::tasks::report_counts(&rec));
            assert_eq!(receipt["eval"]["report"]["faults"], 0);
            assert!(receipt["eval"].get("verdict").is_none());
            assert_eq!(receipt["eval"]["subject_matches"], true);
            assert_eq!(receipt["note"], "good enough for the demo");
            assert_eq!(receipt["authority"]["authority"], "interactive");
            assert_eq!(
                receipt["asks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| str_of(x, "title"))
                    .collect::<Vec<_>>(),
                ["Add the uptime export to src/uptime.js with a test.", "Skip the cache."]
            );
            let last = store::events(ws).unwrap().pop().unwrap();
            assert_eq!(last["type"], "seal.created");
            assert_eq!(
                last["links"],
                json!([{"rel": "seals", "id": a}, {"rel": "seals", "id": b},
                       {"rel": "seals", "id": rec["eval_id"]}])
            );
            assert_eq!(store::verify(ws).unwrap(), Vec::<Value>::new());
            assert!(ask::open_asks(ws).unwrap().is_empty());
            let states: BTreeSet<String> =
                ask::list_asks(ws).unwrap().iter().map(|x| str_of(x, "state")).collect();
            assert_eq!(states, ["sealed".to_string()].into());
            let chk = check(ws, &str_of(&receipt, "seal_id")).unwrap();
            assert_eq!(chk["fresh"], true);
            assert_eq!(chk["subject_matches"], true);
            assert_eq!(chk["eval"]["report"], receipt["eval"]["report"]);
            assert_eq!(chk["basis"], json!({"asks": [a, b]}));
        });
    }

    /// Without an Eval named, a Seal rests on the newest Eval that judged
    /// an open Ask, and seals that Eval's Asks: one unit of work, not every
    /// open Ask.
    #[test]
    fn a_seal_without_an_eval_seals_only_the_asks_its_eval_covers() {
        eval_bench(|ws| {
            let (a, b, _) = judged(ws, true);
            let later = str_of(&confirm_ask(ws, b"Other.\n"), "ask_id");
            let receipt = create(ws, "accepted", None, None, None, None).unwrap();
            assert_eq!(receipt["basis"], json!({"asks": [a, b]}));
            let open: Vec<String> =
                ask::open_asks(ws).unwrap().iter().map(|x| str_of(x, "ask_id")).collect();
            assert_eq!(open, [later], "another unit's Ask stays open");
        });
    }

    #[test]
    fn a_seal_on_an_eval_closes_exactly_the_asks_it_covers() {
        // Seal on "Eval 3" seals that round; an Ask asked
        // since stays open for the next Eval.
        eval_bench(|ws| {
            let (a, b, rec) = judged(ws, true);
            let later = confirm_ask(ws, b"Third.\n");
            let later = str_of(&later, "ask_id");
            let eval_id = str_of(&rec, "eval_id");
            let receipt = create(ws, "accepted", Some(&eval_id), None, None, None).unwrap();
            assert_eq!(receipt["basis"], json!({"asks": [a, b]}));
            assert_eq!(receipt["eval"]["eval_id"], rec["eval_id"]);
            let open: Vec<String> =
                ask::open_asks(ws).unwrap().iter().map(|x| str_of(x, "ask_id")).collect();
            assert_eq!(open, [later], "the Ask asked after the Eval stays open");
            assert_eq!(store::verify(ws).unwrap(), Vec::<Value>::new());
        });
    }

    #[test]
    fn faults_found_never_block_the_seal() {
        eval_bench(|ws| {
            let (_a, _b, rec) = judged(ws, false);
            assert!(!evaluate::array_of(&rec["report"], "faults").is_empty());
            let receipt = create(ws, "accepted", None, None, None, None).unwrap();
            assert_eq!(receipt["eval"]["report"], crate::tasks::report_counts(&rec));
            assert_eq!(receipt["disposition"], "accepted");
            assert_eq!(store::events(ws).unwrap().pop().unwrap()["type"], "seal.created");
        });
    }

    #[test]
    fn a_seal_without_an_eval_records_the_gap() {
        eval_bench(|ws| {
            opened(ws); // opened but never closed
            let receipt = create(ws, "deferred", None, None, None, None).unwrap();
            assert_eq!(receipt["eval"], json!(null));
            assert!(
                strings_at(&receipt, "limitations").iter().any(|l| l.contains("no Eval")),
                "{receipt}"
            );
            assert_eq!(check(ws, &str_of(&receipt, "seal_id")).unwrap()["eval"], json!(null));
        });
    }

    #[test]
    fn a_subject_change_after_the_eval_is_a_recorded_fact_not_a_refusal() {
        eval_bench(|ws| {
            let (_a, _b, rec) = judged(ws, true);
            commit(&ws.root, &[("src/uptime.js", Some("changed after eval\n"))], "later");
            let receipt = create(ws, "accepted", None, None, None, None).unwrap();
            assert_eq!(receipt["eval"]["subject_matches"], false);
            assert!(
                strings_at(&receipt, "limitations").iter().any(|l| l.contains("subject changed"))
            );
            assert_ne!(receipt["subject"]["ref"], rec["subject"]["ref"]);
            let chk = check(ws, &str_of(&receipt, "seal_id")).unwrap();
            // The sealed commit's tree is immutable; later commits do not
            // touch it.
            assert_eq!(chk["fresh"], true);
            assert_eq!(chk["subject_matches"], true);
        });
    }

    #[test]
    fn a_voided_eval_is_not_sealed_on() {
        eval_bench(|ws| {
            let (_a, _b, rec) = judged(ws, true);
            let eval_id = str_of(&rec, "eval_id");
            crate::evaluate::void_eval(ws, &eval_id, "the judges were scripts", None).unwrap();
            let e = create(ws, "accepted", Some(&eval_id), None, None, None).unwrap_err();
            assert_eq!(codes_of(e), ["seal.eval_voided"]);
            // Without --eval the Seal finds no Eval to stand on.
            let receipt = create(ws, "deferred", None, None, None, None).unwrap();
            assert_eq!(receipt["eval"], Value::Null);
        });
    }

    #[test]
    fn refusals_name_a_missing_eval_an_unrelated_one_and_no_open_ask() {
        eval_bench(|ws| {
            let (_a, _b, rec) = judged(ws, true);
            let e = create(ws, "accepted", Some("evl_missing"), None, None, None).unwrap_err();
            assert_eq!(codes_of(e), ["seal.eval_missing"]);
            let eval_id = str_of(&rec, "eval_id");
            assert_eq!(
                create(ws, "accepted", Some(&eval_id), None, None, None).unwrap()["eval"]["eval_id"],
                rec["eval_id"]
            );
            // A later basis cannot seal against an Eval of the earlier, closed Asks.
            let c = confirm_ask(ws, b"Third.\n");
            let e = create(ws, "accepted", Some(&eval_id), None, None, None).unwrap_err();
            assert_eq!(codes_of(e), ["seal.eval_unrelated"]);
            create(ws, "abandoned", None, None, None, None).unwrap();
            let listed = ask::list_asks(ws).unwrap();
            let last = listed.last().unwrap();
            assert_eq!(last["state"], "sealed");
            assert_eq!(last["ask_id"], c["ask_id"]);
            let e = create(ws, "accepted", None, None, None, None).unwrap_err();
            assert_eq!(codes_of(e), ["seal.no_open_ask"]);
            let types: Vec<String> =
                store::events(ws).unwrap().iter().map(|e| str_of(e, "type")).collect();
            assert_eq!(&types[types.len() - 2..], ["seal.created", "seal.refused"]);
            assert_eq!(std::fs::read_dir(ws.rf_dir().join("seals")).unwrap().count(), 2);
        });
    }

    #[test]
    fn only_a_person_seals_and_no_grant_changes_that() {
        eval_bench(|ws| {
            judged(ws, true);
            // A grant from before no longer counts.
            std::fs::create_dir_all(ws.rf_dir().join("authorizations")).unwrap();
            std::fs::write(
                ws.rf_dir().join("authorizations/ci.json"),
                serde_json::to_string(&json!({
                    "schema": "ringframe.authorization/1", "actor": "agent:ci",
                    "granted_by": "human:owner", "time": "t",
                    "allowed": {"dispositions": ["accepted"], "subject_kinds": ["git_commit"]},
                    "expires": "2999-01-01T00:00:00Z"
                }))
                .unwrap(),
            )
            .unwrap();
            for actor in [
                json!({"kind": "agent", "id": "ci", "authority": "preauthorized"}),
                json!({"kind": "policy", "id": "nightly"}),
                json!({"kind": "human", "id": "bot", "authority": "preauthorized"}),
            ] {
                let e = create(ws, "accepted", None, None, None, Some(&actor)).unwrap_err();
                assert_eq!(codes_of(e), ["seal.not_a_person"], "{actor}");
            }
            assert_eq!(store::events(ws).unwrap().pop().unwrap()["type"], "seal.refused");
            let r = create(ws, "accepted", None, None, None, None).unwrap();
            assert_eq!(r["authority"]["authority"], "interactive");
        });
    }

    #[test]
    fn check_detects_tampering() {
        eval_bench(|ws| {
            judged(ws, true);
            let receipt = create(ws, "accepted", None, None, None, None).unwrap();
            let seal_id = str_of(&receipt, "seal_id");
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

    #[test]
    fn a_reason_from_the_dispositions_list_is_on_the_receipt_and_in_the_event() {
        eval_bench(|ws| {
            judged(ws, false);
            let receipt = create(ws, "rejected", None, Some("wrong_approach"), None, None).unwrap();
            assert_eq!(receipt["reason"], "wrong_approach");
            let last = store::events(ws).unwrap().pop().unwrap();
            assert_eq!(last["type"], "seal.created");
            assert_eq!(last["data"]["reason"], "wrong_approach");
            assert_eq!(store::verify(ws).unwrap(), Vec::<Value>::new());
        });
    }

    #[test]
    fn an_unknown_reason_is_refused_before_anything_is_written() {
        eval_bench(|ws| {
            judged(ws, true);
            let before = store::events(ws).unwrap().len();
            for (disposition, reason) in [
                ("rejected", "vibes"),
                // Each disposition has its own list; accepted has none.
                ("rejected", "finish_later"),
                ("accepted", "not_needed"),
            ] {
                let e = create(ws, disposition, None, Some(reason), None, None).unwrap_err();
                assert!(e.to_string().contains("seal.reason"), "{disposition} {reason}: {e}");
            }
            assert_eq!(store::events(ws).unwrap().len(), before);
            // No reason at all is fine.
            let receipt = create(ws, "deferred", None, None, None, None).unwrap();
            assert!(receipt.get("reason").is_none(), "{receipt}");
        });
    }

    #[test]
    fn an_unknown_disposition_is_refused_before_anything_is_written() {
        eval_bench(|ws| {
            judged(ws, true);
            let before = store::events(ws).unwrap().len();
            let e = create(ws, "vibes", None, None, None, None).unwrap_err();
            assert!(e.to_string().contains("seal.disposition"), "{e}");
            assert_eq!(store::events(ws).unwrap().len(), before);
        });
    }
}
