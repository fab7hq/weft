//! Reviews of a unit of work: an Eval of one session or one team item, and
//! the Seal on it. Each is bound to the unit's id and its revision, so two
//! units' Evals never touch one another. The Eval's tasks, citations and
//! report are the ones an Ask's Eval has.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Value, json};

use crate::evaluate::{
    EvalError, OpenProgress, OpenStep, UNIT_BRIEF_SCHEMA, array_of, event, ledger, need, str_of,
};
use crate::evidence::{KEPT, Repo, Words};
use crate::unit::{self, Last, Unit};
use crate::workspace::Workspace;
use crate::{decisions, evaluate, evidence, ids, sessions, store, tasks};

/// Who asked for an Eval, so asking twice opens one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request<'a> {
    /// The person, with a reference of the caller's own for this one request.
    /// Sent again as it was, it is answered with the Eval it opened.
    Person(&'a str),
    /// A team's setting: at most one Eval of a revision.
    Automatic,
}

impl Request<'_> {
    fn reference(&self) -> &str {
        match self {
            Request::Person(reference) => reference,
            Request::Automatic => "automatic",
        }
    }
}

pub(crate) struct Open<'a> {
    pub unit: &'a Unit,
    pub request: Request<'a>,
    /// The reader per role, as the person picked them.
    pub agents: Option<Value>,
    /// What the readers must not do, and which override layer said it.
    pub deny: Option<(&'a str, Vec<String>)>,
    pub actor: Value,
}

impl Open<'_> {
    /// The digest of all this request gave.
    fn sha256(&self) -> String {
        let given = json!({"unit": self.unit.given_sha256(), "agents": self.agents});
        crate::digest::sha256_bytes(&store::canonical(&given))
    }
}

/// What is known of the units' Evals, from the ledger alone.
struct Ledger(Vec<Value>);

impl Ledger {
    fn read(ws: &Workspace) -> Result<Ledger, EvalError> {
        let events = store::events(ws)?;
        for e in &events {
            need(
                e["schema"] == store::SCHEMA,
                "ledger.unknown_version",
                format!("the ledger holds {}, which this RingFrame does not know", e["schema"]),
            )?;
        }
        Ok(Ledger(events))
    }

    fn has(&self, kind: &str, eval_id: &str) -> bool {
        self.0.iter().any(|e| e["type"] == kind && e["id"] == eval_id)
    }

    /// The Evals opened on units, oldest first.
    fn opened(&self) -> impl DoubleEndedIterator<Item = &Value> {
        self.0
            .iter()
            .filter(|e| e["type"] == "eval.opened" && e["data"]["basis"]["unit"].is_string())
    }

    /// The unit's Eval that is neither completed nor withdrawn.
    fn open_on(&self, key: &str) -> Option<String> {
        self.opened()
            .filter(|e| e["data"]["basis"]["unit"] == key)
            .map(|e| str_of(e, "id"))
            .find(|id| !self.has("eval.completed", id) && !self.has("eval.voided", id))
    }

    /// The unit's last completed Eval that no one withdrew.
    fn last_completed(&self, key: &str) -> Option<String> {
        self.0
            .iter()
            .rev()
            .filter(|e| e["type"] == "eval.completed" && e["data"]["basis"]["unit"] == key)
            .map(|e| str_of(e, "id"))
            .find(|id| !self.has("eval.voided", id))
    }

    /// The Eval this request opened before, as its `eval.opened`. Refused
    /// when the same reference came with something else.
    fn answered(&self, args: &Open, revision: Option<&str>) -> Result<Option<&Value>, EvalError> {
        if args.request == Request::Automatic {
            let basis = json!({"unit": args.unit.key(), "revision": revision});
            return Ok(self.opened().find(|e| {
                e["data"]["basis"] == basis && e["data"]["request"]["automatic"] == true
            }));
        }
        let mut theirs = self.opened().filter(|e| e["data"]["request"]["automatic"] == false);
        let Some(found) = theirs.find(|e| e["data"]["request"]["ref"] == args.request.reference())
        else {
            return Ok(None);
        };
        need(
            found["data"]["request"]["sha256"] == args.sha256(),
            "eval.request_conflict",
            format!(
                "{} was opened by the same request with other work; ask again as a new request",
                str_of(found, "id")
            ),
        )?;
        Ok(Some(found))
    }
}

fn last_of(ws: &Workspace, eval_id: Option<String>) -> Result<Option<Last>, EvalError> {
    let read = |eval_id: String| {
        let brief = evaluate::load_brief(ws, &eval_id)?;
        Ok(Last { eval_id, unit: brief["unit"].clone() })
    };
    eval_id.map(read).transpose()
}

/// The unit as an Eval opened now would read it. Nothing is written.
pub(crate) fn status(ws: &Workspace, unit: &Unit) -> Result<Value, EvalError> {
    unit.named()?;
    let last = last_of(ws, Ledger::read(ws)?.last_completed(&unit.key()))?;
    let read = unit::read(ws, unit, last.as_ref())?.unit;
    Ok(json!({
        "unit": read["key"], "revision": read["revision"], "start": read["start"],
        "cutoff": read["cutoff"], "files": read["files"], "unattributed": read["unattributed"],
        "gaps": read["gaps"],
    }))
}

// ---- open ---------------------------------------------------------------------

/// Freeze the unit at its cutoff and open an Eval of it. Returns the
/// `eval.opened` event: the one this request opened, now or before.
pub(crate) fn open(
    ws: &Workspace,
    args: &Open,
    progress: &dyn Fn(OpenProgress),
) -> Result<Value, EvalError> {
    evaluate::validate_agents(args.agents.as_ref().unwrap_or(&json!({})))?;
    args.unit.named()?;
    need(
        !args.request.reference().trim().is_empty(),
        "eval.no_request",
        "an Eval is opened by a request with a reference of its own",
    )?;
    ws.ensure()?;
    let key = args.unit.key();
    let so_far = Ledger::read(ws)?;
    if let Some(found) = so_far.answered(args, None)? {
        return Ok(found.clone());
    }
    let last = last_of(ws, so_far.last_completed(&key))?;
    let eval_id = ids::new_id("evl");
    let opened = prepare(ws, &eval_id, args, last.as_ref(), progress)
        .and_then(|prepared| store::locked(ws, || record(ws, args, last.as_ref(), prepared)));
    match &opened {
        Ok(e) if e["id"] == eval_id.as_str() => {
            let checks: Vec<String> = array_of(&evaluate::load_brief(ws, &eval_id)?, "checks")
                .iter()
                .filter_map(|c| c.as_str().map(str::to_string))
                .collect();
            // Fail-safe: an Eval whose checks cannot start goes on without them.
            let _ = crate::checks::start(ws, &eval_id, &checks);
        }
        // Nothing in the ledger names what was prepared.
        _ => {
            let _ = std::fs::remove_dir_all(ws.rf_dir().join(format!("evals/{eval_id}")));
            crate::snapshots::release(ws, &eval_id);
        }
    }
    opened
}

/// An Eval ready to record: its brief, and what its event says.
struct Prepared {
    eval_id: String,
    brief: Value,
    data: Value,
}

/// Record a prepared Eval, unless another got there first. Runs under the
/// store's lock.
fn record(
    ws: &Workspace,
    args: &Open,
    last: Option<&Last>,
    prepared: Prepared,
) -> Result<Value, EvalError> {
    let key = args.unit.key();
    let Prepared { eval_id, brief, mut data } = prepared;
    let now = Ledger::read(ws)?;
    if let Some(found) = now.answered(args, data["basis"]["revision"].as_str())? {
        return Ok(found.clone());
    }
    if let Some(open) = now.open_on(&key) {
        return Err(ledger(
            "eval.already_open",
            format!("{open} is open on {key}; finish it or cancel it first"),
        ));
    }
    need(
        now.last_completed(&key).as_deref() == last.map(|l| l.eval_id.as_str()),
        "eval.start_moved",
        format!("another Eval of {key} completed meanwhile; open it again"),
    )?;
    let mut bytes = store::canonical(&brief);
    bytes.push(b'\n');
    data["brief"] =
        store::publish(ws, &format!("evals/{eval_id}/brief.json"), &bytes, "eval_brief")?;
    let follows: Vec<Value> =
        last.iter().map(|l| json!({"rel": "follows", "id": l.eval_id})).collect();
    let opened = event("eval.opened", &eval_id, Some(&args.actor), data, follows)?;
    store::append(ws, &opened)?;
    Ok(opened)
}

/// Read the unit, keep its files and prepare what the readers read.
fn prepare(
    ws: &Workspace,
    eval_id: &str,
    args: &Open,
    last: Option<&Last>,
    progress: &dyn Fn(OpenProgress),
) -> Result<Prepared, EvalError> {
    progress(OpenProgress { step: OpenStep::Changes, done: 0, total: 0, untracked: 0 });
    let unit::Read { unit, repos, contents } = unit::read(ws, args.unit, last)?;
    let key = str_of(&unit, "key");
    let mut kept = Vec::new();
    for (path, bytes) in &contents {
        kept.push(store::publish(ws, &format!("evals/{eval_id}/{path}"), bytes, "unit_file")?);
    }
    let anchor = &unit["start"]["commit"];
    let repos = kept_repos(ws, eval_id, anchor, repos)?;
    let mut limitations = limits(&unit);

    let said = |new_only: bool| -> String {
        let all = array_of(&unit, "messages").iter().filter(|m| !new_only || m["before"] != true);
        all.map(|m| str_of(m, "text")).collect::<Vec<_>>().join("\n\n")
    };
    let words = vec![(key.clone(), said(false))];
    // The plan steps only earlier messages named: the last Eval judged them.
    let steps = |text: String| -> BTreeSet<String> {
        let named = [(key.clone(), text)];
        crate::documents::read(ws, &named, &mut Vec::new()).1.into_iter().map(|o| o.id).collect()
    };
    let asked_before: Vec<String> =
        steps(said(false)).difference(&steps(said(true))).cloned().collect();
    let thread = [json!({"ask_id": key})];
    let asked = Words {
        asks: if words[0].1.is_empty() { &[] } else { &thread },
        prompts: words.clone(),
        words,
    };
    let (evidence, refs) =
        evidence::publish_change(ws, eval_id, &repos, &asked, &mut limitations, progress)?;
    let view = evaluate::change_view(ws, eval_id);
    let known =
        evaluate::known(ws, eval_id, &view, &[], &BTreeSet::from([key.clone()]), &mut limitations);
    // One left not sure about a finding comes back as that finding.
    let of_a_finding = |d: &Value| {
        ["windows", "requirements", "findings"].iter().any(|items| !array_of(d, items).is_empty())
    };
    let mut carried = decisions::carried(ws, std::slice::from_ref(&key));
    carried.retain(|d| !of_a_finding(d));
    carried.extend(known.ask_again);

    let revision = unit["revision"].clone();
    let start = json!({"kind": unit["start"]["from"], "ref": anchor, "seal_id": null});
    let subject = json!({"kind": unit["kind"], "ref": unit["id"], "sha256": revision});
    let brief = json!({
        "schema": UNIT_BRIEF_SCHEMA, "eval_id": eval_id, "time": sessions::now(),
        "workspace": ws.describe(), "unit": unit, "anchor": start, "subject": subject,
        "checks": evaluate::stated_checks(&view, &[said(false)]),
        "asked_before": asked_before, "facts": unit["checks"], "limitations": limitations,
        "agents": args.agents.clone().unwrap_or_else(|| json!({})), "evidence": evidence,
        "judges": tasks::judges(args.deny.as_ref()), "decisions": known.decisions,
        "earlier": earlier(ws, last)?, "carried": carried, "stale_decisions": known.stale, "product": known.product,
        // What the last Eval read of them it has answered for.
        "statements": array_of(&unit, "replies").iter().filter(|r| r["before"] != true)
            .map(|r| json!({"id": r["id"], "session": r["by"], "at": r["at"], "text": r["text"]}))
            .collect::<Vec<_>>(),
    });
    let mut data = json!({
        "anchor": start, "subject": subject, "kept": kept,
        "basis": {"unit": key, "revision": revision},
        "request": {
            "ref": args.request.reference(), "sha256": args.sha256(),
            "automatic": args.request == Request::Automatic,
        },
    });
    for (name, reference) in refs.as_object().into_iter().flatten() {
        data[name] = reference.clone();
    }
    Ok(Prepared { eval_id: eval_id.to_string(), brief, data })
}

/// What the unit's last Eval left open: its own findings, what it could not
/// check, and what was open before it, each by the Eval that found it. One the
/// person answered in a Seal is a decision and is left out.
fn earlier(ws: &Workspace, last: Option<&Last>) -> Result<Vec<Value>, EvalError> {
    let Some(last) = last else { return Ok(Vec::new()) };
    let eval_id = &last.eval_id;
    let record = evaluate::load_record(ws, eval_id)?.unwrap_or_default();
    let report = &record["report"];
    let mut open: Vec<Value> = Vec::new();
    let mut add = |item: String, kind: &str, why: &Value| {
        let id = format!("{eval_id}/{item}");
        if open.iter().any(|f| f["id"] == id.as_str()) {
            return;
        }
        let ask = match (item.starts_with("w|"), kind) {
            (true, "fault") => json!("did_you_want"),
            (true, _) => Value::Null,
            (false, "fault") => json!("still_want"),
            (false, _) => json!("what_did_you_mean"),
        };
        open.push(json!({
            "id": id, "eval_id": eval_id, "item": item, "kind": kind, "ask": ask,
            "text": tasks::item_words(&record, &item), "reason": why,
        }));
    };
    for f in array_of(report, "faults") {
        let why = if f["reason"].is_null() { &f["missing"] } else { &f["reason"] };
        add(str_of(f, "item"), "fault", why);
    }
    for a in array_of(report, "against_decisions") {
        for w in array_of(a, "windows").iter().filter_map(Value::as_str) {
            add(format!("w|{w}"), "fault", &a["reason"]);
        }
    }
    for c in array_of(report, "cannot_settle") {
        add(str_of(c, "item"), "not_checked", &c["check"]);
    }
    for f in array_of(report, "earlier").iter().filter(|f| f["now"] != "settled") {
        let mut f = f.clone();
        for of_that_eval in ["now", "why", "citations"] {
            f.as_object_mut().expect("a finding").remove(of_that_eval);
        }
        open.push(f);
    }
    let answered = decisions::answered_items(ws);
    open.retain(|f| !answered.contains(&str_of(f, "id")));
    // The change it is about, as it was read then.
    for f in &mut open {
        if let Some(window) = str_of(f, "item").strip_prefix("w|") {
            let text = evidence::window_text(ws, &str_of(f, "eval_id"), window);
            f["change"] = json!(text.ok());
        }
    }
    Ok(open)
}

/// Each repository of the unit, read from what the Eval keeps of it.
fn kept_repos(
    ws: &Workspace,
    eval_id: &str,
    anchor: &Value,
    repos: Vec<(String, std::path::PathBuf)>,
) -> Result<Vec<Repo>, EvalError> {
    let kept = ws.rf_dir().join(format!("evals/{eval_id}/files"));
    let mut out = Vec::new();
    for (n, (name, root)) in repos.into_iter().enumerate() {
        let dir: &Path = &kept.join(n.to_string());
        for side in ["a", "b"] {
            std::fs::create_dir_all(dir.join(side))?;
        }
        let commit = anchor.as_str().filter(|_| name == ".").unwrap_or_default();
        out.push(Repo {
            name,
            root,
            anchor: commit.to_string(),
            anchor_from: "unit",
            subject_kind: KEPT.into(),
            subject_ref: dir.to_string_lossy().to_string(),
            since: None,
        });
    }
    Ok(out)
}

/// What limits an Eval of the unit, in words.
fn limits(unit: &Value) -> Vec<String> {
    let strings = |key: &str| -> Vec<String> {
        array_of(unit, key).iter().filter_map(|v| v.as_str().map(str::to_string)).collect()
    };
    let mut out = strings("gaps");
    let no_start: Vec<String> = array_of(unit, "files")
        .iter()
        .filter(|f| f["status"] == "start_unknown")
        .map(|f| str_of(f, "path"))
        .collect();
    if !no_start.is_empty() {
        out.push(format!(
            "what these held when the work started is not known, so nothing is claimed about \
             what changed in them: {}",
            no_start.join(", ")
        ));
    }
    let nobody = strings("unattributed");
    if !nobody.is_empty() {
        out.push(format!("changed by nobody known, and not judged: {}", nobody.join(", ")));
    }
    if array_of(unit, "messages").is_empty() {
        out.push("nothing the person asked is known, so nothing is judged against it".into());
    }
    out
}

#[cfg(test)]
mod carried;
#[cfg(test)]
mod judging;
#[cfg(test)]
mod scope;
#[cfg(test)]
mod tests;
