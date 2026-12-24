//! Reviews of a unit of work: an Eval of one session or one team item, and
//! the Seal on it. Each is bound to the unit's id and its revision, so two
//! units' Evals never touch one another.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Value, json};

use crate::evaluate::{
    EvalError, OpenProgress, OpenStep, UNIT_BRIEF_SCHEMA, array_of, event, ledger, need, str_of,
};
use crate::evidence::{Repo, Words};
use crate::seal as seals;
use crate::unit::{self, Last, Unit};
use crate::workspace::Workspace;
use crate::{
    decisions, digest, evaluate, evidence, ids, knowledge, schema, sessions, store, tasks,
};

/// Who asked for an Eval, so asking twice opens one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request<'a> {
    /// The person, with a reference of the caller's own for this one request.
    /// Sent again as it was, it is answered with the Eval it opened.
    Person(&'a str),
    /// A team's setting: opens one only of a revision that has none, whoever
    /// asked for it and however it ended.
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
        digest::sha256_bytes(&store::canonical(&given))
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

    fn of(&self, kind: &str, eval_id: &str) -> Option<&Value> {
        self.0.iter().find(|e| e["type"] == kind && e["id"] == eval_id)
    }

    fn has(&self, kind: &str, eval_id: &str) -> bool {
        self.of(kind, eval_id).is_some()
    }

    /// Completed, withdrawn, or failed with nothing read.
    fn ended(&self, eval_id: &str) -> bool {
        ["eval.completed", "eval.voided", "eval.failed"].iter().any(|k| self.has(k, eval_id))
    }

    fn opened_as(&self, eval_id: &str) -> Option<&Value> {
        self.opened().find(|e| e["id"] == eval_id)
    }

    /// The `eval.opened` of this review of a unit, at this revision.
    fn at(&self, eval_id: &str, revision: &str) -> Result<&Value, EvalError> {
        let opened = self.opened_as(eval_id).ok_or_else(|| {
            ledger("eval.missing", format!("{eval_id} is not an Eval of a unit of work here"))
        })?;
        need(
            opened["data"]["basis"]["revision"] == revision,
            "eval.other_revision",
            format!("{eval_id} read another revision of its unit"),
        )?;
        Ok(opened)
    }

    fn seal_on(&self, eval_id: &str) -> Option<&Value> {
        self.0.iter().find(|e| {
            e["type"] == "seal.created"
                && e["data"]["basis"]["unit"].is_string()
                && e["data"]["eval"]["eval_id"] == eval_id
        })
    }

    /// The Evals opened on units, oldest first.
    fn opened(&self) -> impl DoubleEndedIterator<Item = &Value> {
        self.0
            .iter()
            .filter(|e| e["type"] == "eval.opened" && e["data"]["basis"]["unit"].is_string())
    }

    /// The unit's Eval that has not ended.
    fn open_on(&self, key: &str) -> Option<String> {
        self.opened()
            .filter(|e| e["data"]["basis"]["unit"] == key)
            .map(|e| str_of(e, "id"))
            .find(|id| !self.ended(id))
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
            return Ok(self.opened().rfind(|e| e["data"]["basis"] == basis));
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

/// The unit as an Eval opened now would read it, the Eval open on it, and
/// its last completed one with the Seal on it: `current` while the unit is
/// still what that Eval read. Nothing is written.
pub(crate) fn status(ws: &Workspace, unit: &Unit) -> Result<Value, EvalError> {
    unit.named()?;
    let so_far = Ledger::read(ws)?;
    let last = last_of(ws, so_far.last_completed(&unit.key()))?;
    let unit::Read { unit: read, repos, .. } = unit::read(ws, unit, last.as_ref())?;
    let open = so_far
        .open_on(&unit.key())
        .and_then(|id| so_far.opened_as(&id))
        .map(|e| json!({"eval_id": e["id"], "revision": e["data"]["basis"]["revision"]}));
    let completed = last.map(|last| {
        let of = |kind: &str| so_far.of(kind, &last.eval_id).map(|e| e["data"]["report"].clone());
        let seal = so_far.seal_on(&last.eval_id).map(|e| {
            json!({"seal_id": e["id"], "disposition": e["data"]["disposition"], "at": e["time"]})
        });
        json!({
            "eval_id": last.eval_id, "revision": last.unit["revision"],
            "current": last.unit["revision"] == read["revision"],
            "report": of("eval.completed"), "seal": seal,
        })
    });
    Ok(json!({
        "open": open, "completed": completed,
        "unit": read["key"], "revision": read["revision"], "start": read["start"],
        "cutoff": read["cutoff"], "files": read["files"], "unattributed": read["unattributed"],
        "gaps": read["gaps"], "to_read": to_read(&read, &repos)?,
        "messages": array_of(&read, "messages").len(),
        "decisions": decisions::standing(ws).len(),
    }))
}

/// How many of a unit's files changed and are read, and how many more
/// changed and are not: lock files, generated and vendored ones, binaries.
fn to_read(unit: &Value, repos: &[(String, std::path::PathBuf)]) -> Result<Value, EvalError> {
    let (mut files, mut not_read) = (0, 0);
    for (name, root) in repos {
        let its = array_of(unit, "files").iter().filter(|f| f["repo"] == name.as_str());
        let path = |f: &Value| {
            let shown = str_of(f, "path");
            shown.strip_prefix(&format!("{name}/")).map_or(shown.clone(), str::to_string)
        };
        let paths: Vec<String> = its.filter(|f| f["status"] != "unchanged").map(path).collect();
        let skipped = crate::reads::skipped(root, &paths)?;
        (files, not_read) = (files + paths.len() - skipped, not_read + skipped);
    }
    Ok(json!({"files": files, "not_read": not_read}))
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
    progress(OpenProgress { step: OpenStep::Changes, done: 0, total: 0 });
    let unit::Read { unit, repos, contents } = unit::read(ws, args.unit, last)?;
    let key = str_of(&unit, "key");
    let mut kept = Vec::new();
    for (path, bytes) in &contents {
        kept.push(store::publish(ws, &format!("evals/{eval_id}/{path}"), bytes, "unit_file")?);
    }
    let anchor = &unit["start"]["commit"];
    let unit_repos = repos.clone();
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
    let start = |file: &Value| {
        let n = unit_repos.iter().position(|(name, _)| file["repo"] == name.as_str())?;
        let (path, repo) = (str_of(file, "path"), str_of(file, "repo"));
        let inner = path.strip_prefix(&format!("{repo}/")).unwrap_or(&path);
        let at = format!("files/{n}/a/{inner}");
        contents.iter().find(|(kept, _)| *kept == at).map(|(_, bytes)| bytes.clone())
    };
    let (documents, kept_documents) =
        rests_on(ws, eval_id, (&unit, &start), last, &said, &mut limitations)?;
    kept.extend(kept_documents);
    let thread = [json!({"ask_id": key})];
    let asked = Words {
        asks: if words[0].1.is_empty() { &[] } else { &thread },
        prompts: words.clone(),
        words,
    };
    let (evidence, refs) =
        evidence::publish_change(ws, eval_id, &repos, &asked, &mut limitations, progress)?;
    let view = evaluate::change_view(ws, eval_id);
    let known = evaluate::known(ws, eval_id, &view, (&key, &documents), &mut limitations);
    // One left not sure about a finding comes back as that finding.
    let of_a_finding = |d: &Value| {
        ["windows", "requirements", "findings"].iter().any(|items| !array_of(d, items).is_empty())
    };
    let mut carried = decisions::carried(ws, std::slice::from_ref(&key));
    carried.retain(|d| !of_a_finding(d));
    carried.extend(known.ask_again);

    let files = to_read(&unit, &unit_repos)?["files"].clone();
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
        "earlier": earlier(ws, last)?, "carried": carried,
        "stale_decisions": known.stale, "product": known.product,
        // What the last Eval read of them it has answered for.
        "documents": documents, "statements": array_of(&unit, "replies").iter().filter(|r| r["before"] != true)
            .map(|r| json!({"id": r["id"], "session": r["by"], "at": r["at"], "text": r["text"]}))
            .collect::<Vec<_>>(),
    });
    let mut data = json!({
        "anchor": start, "subject": subject, "kept": kept,
        "files": files,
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

/// What one of the unit's files held at its start.
type StartOf<'a> = &'a dyn Fn(&Value) -> Option<Vec<u8>>;

/// The documents the requests rest on, each kept as the reader is to read
/// it. One the work itself changed says what it said before: as the unit's
/// last Eval read it, else as it was at the unit's start. When that is not
/// known it is read as it is, and that is a limitation. `said` gives all the
/// requests, or only those no earlier Eval read.
fn rests_on(
    ws: &Workspace,
    eval_id: &str,
    (unit, start): (&Value, StartOf<'_>),
    last: Option<&Last>,
    said: &dyn Fn(bool) -> String,
    limitations: &mut Vec<String>,
) -> Result<(Vec<Value>, Vec<Value>), EvalError> {
    let earlier = last.and_then(|l| Some((l, evaluate::load_brief(ws, &l.eval_id).ok()?)));
    let read_before = |path: &str| {
        let (last, brief) = earlier.as_ref()?;
        let d = array_of(brief, "documents").iter().find(|d| d["path"] == path)?;
        let kept = ws.rf_dir().join(format!("evals/{}", last.eval_id)).join(str_of(d, "kept"));
        std::fs::read_to_string(kept).ok()
    };
    let own = |path: &str| array_of(unit, "files").iter().find(|f| f["path"] == path);
    let before = |file: &Value| {
        read_before(&str_of(file, "path"))
            .or_else(|| start(file).map(|b| String::from_utf8_lossy(&b).into_owned()))
    };
    let read = |path: &str| {
        let (root, inner) = crate::documents::place(ws, path);
        own(path).and_then(before).or_else(|| std::fs::read_to_string(root.join(inner)).ok())
    };
    let new = crate::documents::basis(ws, &said(true), &read);
    let (mut documents, mut kept) = (Vec::new(), Vec::new());
    for d in crate::documents::basis(ws, &said(false), &read) {
        let Some(text) = read(&d.path) else { continue };
        if own(&d.path).is_some_and(|f| before(f).is_none()) {
            limitations.push(format!(
                "this work wrote or changed {}, and what it said before is not known: it is read \
                 as it is now",
                d.path
            ));
        }
        let at = format!("documents/{}", d.path.replace("../", "around/"));
        let text = crate::documents::as_read(&text);
        let role = "eval_document";
        let file = store::publish(ws, &format!("evals/{eval_id}/{at}"), text.as_bytes(), role)?;
        documents.push(json!({
            "path": d.path, "linked_by": d.linked_by, "sha256": file["sha256"], "kept": at,
            "before": !new.iter().any(|n| n.path == d.path),
        }));
        kept.push(file);
    }
    Ok((documents, kept))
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
        out.push(Repo { name, root, anchor: commit.to_string(), kept: dir.to_path_buf() });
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

// ---- end ----------------------------------------------------------------------

/// Refuses to go on with an Eval whose frozen evidence is no longer what its
/// `eval.opened` recorded.
pub(crate) fn evidence_unchanged(ws: &Workspace, eval_id: &str) -> Result<(), EvalError> {
    let events = Ledger::read(ws)?;
    let Some(opened) = events.opened_as(eval_id) else { return Ok(()) };
    let data = &opened["data"];
    let refs = data.as_object().into_iter().flatten().map(|(_, v)| v).chain(array_of(data, "kept"));
    for r in refs.filter(|r| r["path"].is_string() && r["sha256"].is_string()) {
        let now = digest::sha256_file(&ws.rf_dir().join(str_of(r, "path"))).ok();
        need(
            now.as_deref() == r["sha256"].as_str(),
            "eval.evidence_changed",
            format!("{} is not what {eval_id} was opened on; open another", str_of(r, "path")),
        )?;
    }
    Ok(())
}

/// Check a reader's answer to a task of this review, and record it.
pub(crate) fn submit(
    ws: &Workspace,
    eval_id: &str,
    revision: &str,
    task: &str,
    answer: &Path,
) -> Result<(i32, Value), EvalError> {
    Ledger::read(ws)?.at(eval_id, revision)?;
    need(
        task.split_once('~').is_some_and(|(of, _)| of == eval_id),
        "eval.task_unknown",
        format!("{task} is not a task of {eval_id}"),
    )?;
    tasks::submit_from(ws, task, answer)
}

/// Stop an open review. One that was cancelled or failed stays as it was.
pub(crate) fn cancel(
    ws: &Workspace,
    eval_id: &str,
    revision: &str,
    reason: &str,
    actor: &Value,
) -> Result<(), EvalError> {
    store::locked(ws, || {
        let so_far = Ledger::read(ws)?;
        so_far.at(eval_id, revision)?;
        evaluate::writable(&evaluate::load_brief(ws, eval_id)?)?;
        need(
            !so_far.has("eval.completed", eval_id),
            "eval.completed",
            format!("{eval_id} has completed"),
        )?;
        if !so_far.ended(eval_id) {
            evaluate::void_eval(ws, eval_id, reason, Some(actor))?;
        }
        Ok(())
    })
}

/// The person's decision on a completed review.
pub(crate) struct Choice<'a> {
    pub eval_id: &'a str,
    pub revision: &'a str,
    pub disposition: &'a str,
    pub reason: Option<&'a str>,
    pub note: Option<&'a str>,
    /// `{"answers": [{question, answer, words, ms}]}`.
    pub answers: Option<Value>,
    pub actor: Value,
}

impl Choice<'_> {
    fn sha256(&self) -> String {
        let choice = json!({"disposition": self.disposition, "reason": self.reason,
                            "note": self.note, "answers": self.answers});
        digest::sha256_bytes(&store::canonical(&choice))
    }
}

/// Seal the unit's last completed Eval, at the revision it read. The same
/// choice sent again returns its receipt; another is refused, since a new
/// decision takes a new Eval.
pub(crate) fn seal(ws: &Workspace, choice: &Choice) -> Result<Value, EvalError> {
    seals::check_choice(choice.disposition, choice.reason)?;
    need(seals::is_the_person(&choice.actor), "seal.not_a_person", "only a person seals")?;
    store::locked(ws, || seal_locked(ws, choice))
}

fn seal_locked(ws: &Workspace, choice: &Choice) -> Result<Value, EvalError> {
    let eval_id = choice.eval_id;
    let so_far = Ledger::read(ws)?;
    let opened = so_far.at(eval_id, choice.revision)?;
    if let Some(sealed) = so_far.seal_on(eval_id) {
        need(
            sealed["data"]["choice_sha256"] == choice.sha256(),
            "seal.already_sealed",
            format!("{} sealed {eval_id}; a new decision takes a new Eval", str_of(sealed, "id")),
        )?;
        let path = ws.rf_dir().join(str_of(&sealed["data"]["artifact"], "path"));
        return serde_json::from_slice(&std::fs::read(path)?)
            .map_err(|e| ledger("seal.receipt_missing", e.to_string()));
    }
    need(
        so_far.has("eval.completed", eval_id) && !so_far.has("eval.voided", eval_id),
        "seal.eval_not_completed",
        format!("{eval_id} has not completed"),
    )?;
    let basis = &opened["data"]["basis"];
    need(
        so_far.last_completed(&str_of(basis, "unit")).as_deref() == Some(eval_id),
        "seal.eval_not_latest",
        format!("{eval_id} is not the last completed Eval of {}", str_of(basis, "unit")),
    )?;
    let brief = evaluate::load_brief(ws, eval_id)?;
    evaluate::writable(&brief)?;
    let record = evaluate::load_record(ws, eval_id)?
        .ok_or_else(|| ledger("seal.eval_missing", format!("{eval_id} has no record")))?;

    let seal_id = ids::new_id("sel");
    let answers = choice.answers.clone().unwrap_or_default();
    let decided =
        decisions::for_seal(&record, &answers, &seal_id).map_err(|e| ledger("seal.answers", e))?;
    let changed = unit::changed_since(ws, &brief["unit"]);
    let mut limitations = seals::limitations();
    if !changed.is_empty() {
        limitations
            .push(format!("changed after the Eval, so not what is sealed: {}", changed.join(", ")));
    }
    let read = if changed.is_empty() { json!(choice.revision) } else { Value::Null };
    let mut authority = choice.actor.clone();
    authority["authority"] = json!("interactive");
    let mut data = json!({
        "basis": basis, "eval": seals::eval_fact(ws, Some(&record), &read),
        "subject": record["subject"], "disposition": choice.disposition, "authority": authority,
        "decisions": seals::pinned(ws, Some(&record), decided),
    });
    for (key, value) in [("reason", choice.reason), ("note", choice.note)] {
        if let Some(value) = value.filter(|v| !v.is_empty()) {
            data[key] = json!(value);
        }
    }
    let time = sessions::now();
    let mut receipt = data.clone();
    receipt["schema"] = json!(seals::UNIT_SEAL_SCHEMA);
    receipt["seal_id"] = json!(seal_id);
    receipt["limitations"] = json!(limitations);
    receipt["time"] = json!(time);
    let mut bytes = store::canonical(&receipt);
    bytes.push(b'\n');
    data["artifact"] =
        store::publish(ws, &format!("seals/{seal_id}.json"), &bytes, "seal_receipt")?;
    data["choice_sha256"] = json!(choice.sha256());
    let sealed = json!({
        "schema": store::SCHEMA, "event_id": ids::new_id("evt"), "type": "seal.created",
        "time": time, "id": seal_id, "actor": choice.actor,
        "links": [{"rel": "seals", "id": eval_id}], "data": data,
    });
    schema::validate_event(&sealed)?;
    store::append(ws, &sealed)?;
    // The knowledge view is rebuilt when it is next read if this fails.
    if let Err(e) = knowledge::refresh(ws) {
        eprintln!("ringframe: the knowledge view was not refreshed: {e}");
    }
    Ok(receipt)
}

#[cfg(test)]
mod carried;
#[cfg(test)]
mod ending;
#[cfg(test)]
mod judging;
#[cfg(test)]
mod scope;
#[cfg(test)]
mod tests;
