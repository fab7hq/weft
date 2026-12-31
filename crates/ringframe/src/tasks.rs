//! Eval as tasks that RingFrame hands out and checks: first, when the work
//! has any message, the **requirements** task lists what they require from the
//! person's words; then one **read**, a whole reading of the change by the
//! reader the person picked, in its own session: the requirements first, then
//! every unit of the change against them, then each requirement met or not,
//! then what the agent declared. A unit read as unexplained and a requirement
//! read as unknown are read again (**reread**), by the same reader in a fresh
//! session, and a third time when the two readings split. The readers'
//! answers decide, by majority; no number from any bench weighs them.
//! RingFrame merges the rest into a report: the faults, what the agent
//! declared, what cannot be settled, and how many readings agree on each.
//!
//! `eval task` hands out one ready task at a time and writes its brief; a
//! reader writes its answer and runs `eval submit`, which checks every
//! citation against its source before anything counts. No model decides the
//! order, and no model writes the report.
//!
//! Working files live under `.fab7/rf/tmp/eval-<id>/`; every submitted answer
//! is published as an artifact with an `eval.task` event, refused ones too, so
//! a fabrication stays on record after the reader corrects it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::evaluate::{EvalError, array_of, ledger, need, str_of};
use crate::workspace::Workspace;
use crate::{sessions, store};

mod briefs;
mod checker;
mod close;
mod hand;
mod settle;
mod submit;
#[cfg(test)]
mod tests;

pub use briefs::*;
use checker::*;
pub use close::*;
pub use hand::*;
use settle::*;
pub use submit::*;

pub const TASK_SCHEMA: &str = "ringframe.eval-task/1";
/// The record of an Eval of a unit of work.
pub const UNIT_RECORD_SCHEMA: &str = "ringframe.eval/3";
/// Submissions a task gets: the first and two corrections.
const ATTEMPTS: usize = 3;
/// A task handed out and not submitted in this long is handed out once more.
const TIMEOUT_SECS: i64 = 15 * 60;
const QUOTE_MIN: usize = 8;
const QUOTE_MAX: usize = 300;
/// An item is read at most this many times.
const READINGS_MAX: usize = 3;
/// The roles a person picks a reader for.
pub const ROLES: [&str; 2] = ["read", "question"];

// ---- what a task is -----------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Task {
    pub id: String,
    pub kind: &'static str,
    pub role: &'static str,
    /// The items it asks about: `w|<window id>` and `r|<requirement id>`.
    pub items: Vec<String>,
}

impl Task {
    /// What its reader reads, so no session is handed a reading of what it
    /// read before. The requirements task reads the person's words only.
    fn reads(&self) -> Vec<String> {
        self.items.clone()
    }
}

/// The model and effort a role's tasks run on, as the Eval was opened with.
fn agent<'a>(brief: &'a Value, role: &str) -> &'a Value {
    &brief["agents"][role]
}

struct Ctx {
    ws: Workspace,
    eval_id: String,
    brief: Value,
    evidence: Value,
    windows: BTreeMap<String, String>,
    /// The Eval's view of the change DAG (`changes.json`), with the
    /// requirements task's list in place of the messages' sentences once it is in.
    changes: Value,
    /// The unit's name, which its thread of messages goes by.
    key: String,
    /// What was asked, in order, read as one.
    said: Vec<Message>,
    /// The requirements only messages the unit's last Eval read ask for: this
    /// one judges whether the change breaks them.
    asked_before: BTreeSet<String>,
}

struct Message {
    text: String,
    /// The unit's last completed Eval read it too.
    before: bool,
}

fn tmp(ws: &Workspace, eval_id: &str) -> PathBuf {
    ws.rf_dir().join("tmp").join(format!("eval-{eval_id}"))
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

impl Ctx {
    fn load(ws: &Workspace, eval_id: &str) -> Result<Ctx, EvalError> {
        let dir = ws.rf_dir().join(format!("evals/{eval_id}"));
        let brief = read_json(&dir.join("brief.json"))
            .ok_or_else(|| ledger("eval.missing", format!("{eval_id} is not an Eval here")))?;
        crate::evaluate::writable(&brief)?;
        let evidence = read_json(&dir.join("evidence.json")).ok_or_else(|| {
            ledger(
                "eval.no_evidence",
                format!("{eval_id} was opened before tasks existed; close it with eval close"),
            )
        })?;
        let windows = read_json(&dir.join("windows.json"))
            .and_then(|w| w["windows"].as_object().cloned())
            .unwrap_or_default()
            .into_iter()
            .map(|(k, v)| (k, v.as_str().unwrap_or_default().to_string()))
            .collect();
        let mut changes = read_json(&dir.join("changes.json")).ok_or_else(|| {
            ledger(
                "eval.no_changes",
                format!(
                    "{eval_id} has no change DAG (its brief's limitations say why); open a new \
                     Eval of its unit"
                ),
            )
        })?;
        let unit = &brief["unit"];
        let said: Vec<Message> = array_of(unit, "messages")
            .iter()
            .map(|m| Message { text: str_of(m, "text"), before: m["before"] == true })
            .collect();
        let mut asked_before: BTreeSet<String> =
            array_of(&brief, "asked_before").iter().map(str_of_value).collect();
        let only_before = |words: &str| {
            let words = squash(words);
            let holds = |before: bool| {
                said.iter().any(|m| m.before == before && squash(&m.text).contains(&words))
            };
            holds(true) && !holds(false)
        };
        // The requirements task's list in place of the sentences, linked to
        // the change and checked as they were.
        if let Some(listed) = listed_requirements(ws, eval_id)? {
            let before = |l: &&crate::changes::Listed| match &l.document {
                Some(path) => array_of(&brief, "documents")
                    .iter()
                    .any(|d| d["path"] == path.as_str() && d["before"] == true),
                None => only_before(&l.quote),
            };
            asked_before.extend(listed.iter().filter(before).map(|l| l.id.clone()));
            if let Some(list) = changes["requirements"].as_array_mut() {
                list.retain(|r| !is_sentence(&str_of(r, "id")));
            }
            let (reqs, links, found) = crate::changes::link_listed(&changes, &listed);
            if let Some(list) = changes["requirements"].as_array_mut() {
                list.extend(reqs);
            }
            for (id, ls) in links.as_object().into_iter().flatten() {
                changes["links"]["evidence"][id] = ls.clone();
            }
            if let Some(list) = changes["findings"].as_array_mut() {
                list.extend(found);
            }
        }
        asked_before.extend(
            array_of(&changes, "requirements")
                .iter()
                .filter(|r| is_sentence(&str_of(r, "id")) && only_before(&str_of(r, "text")))
                .map(|r| str_of(r, "id")),
        );
        Ok(Ctx {
            ws: ws.clone(),
            eval_id: eval_id.to_string(),
            key: str_of(unit, "key"),
            said,
            brief,
            evidence,
            windows,
            changes,
            asked_before,
        })
    }

    /// Where a file of the brief was kept.
    fn kept(&self, file: &Value) -> PathBuf {
        self.ws.rf_dir().join(format!("evals/{}", self.eval_id)).join(str_of(file, "kept"))
    }

    /// The text of the document at `path` that the requests rest on.
    fn document(&self, path: &str) -> Option<String> {
        let d = array_of(&self.brief, "documents").iter().find(|d| d["path"] == path)?;
        std::fs::read_to_string(self.kept(d)).ok()
    }

    /// What a reader may cite as a fact: the commands the working agent
    /// ran.
    fn facts(&self) -> &[Value] {
        array_of(&self.brief, "facts")
    }

    fn requirements(&self) -> Vec<&Value> {
        array_of(&self.changes, "requirements").iter().collect()
    }

    /// The requirements a reader decides: what the change must do (`local`)
    /// and the rules all of it must keep (`cross`). How the work was done
    /// (`process`, `scope`) the change cannot show.
    fn judged_requirements(&self) -> Vec<&Value> {
        // A requirement the person dropped is no longer asked for.
        let dropped: BTreeSet<String> = array_of(&self.brief, "decisions")
            .iter()
            .filter(|d| d["answer"] == "drop")
            .flat_map(|d| array_of(d, "requirements").iter().map(str_of_value))
            .collect();
        self.requirements()
            .into_iter()
            .filter(|r| matches!(r["kind"].as_str(), Some("local" | "cross")))
            .filter(|r| !dropped.contains(&str_of(r, "id")))
            .collect()
    }

    /// The person's standing decisions as their words.
    fn decision_words(&self) -> Vec<String> {
        array_of(&self.brief, "decisions").iter().filter_map(crate::decisions::words).collect()
    }

    /// The behaviours the person said they did not want, as the read brief
    /// numbers them: `D1`, `D2`, ….
    fn not_wanted(&self) -> Vec<(String, &Value)> {
        array_of(&self.brief, "decisions")
            .iter()
            .filter(|d| d["answer"] == "not_wanted")
            .enumerate()
            .map(|(n, d)| (format!("D{}", n + 1), d))
            .collect()
    }

    /// What earlier Evals of the unit left open, as the read brief numbers it:
    /// `F1`, `F2`, ….
    fn open_before(&self) -> Vec<(String, &Value)> {
        let all = array_of(&self.brief, "earlier").iter().enumerate();
        all.map(|(n, f)| (format!("F{}", n + 1), f)).collect()
    }

    fn window_path(&self, id: &str) -> String {
        array_of(&self.evidence, "windows")
            .iter()
            .find(|w| w["id"] == id)
            .map(|w| str_of(w, "path"))
            .unwrap_or_default()
    }

    /// The units a reader is asked about: every window but the mechanical
    /// ones, which are listed and not asked.
    fn judged_windows(&self) -> Vec<&Value> {
        array_of(&self.evidence, "windows")
            .iter()
            .filter(|w| !crate::evidence::MECHANICAL.contains(&str_of(w, "class").as_str()))
            .collect()
    }

    /// Every item the Eval asks about: its units, then its requirements.
    fn items(&self) -> Vec<String> {
        let units = self.judged_windows().into_iter().map(|w| format!("w|{}", str_of(w, "id")));
        let reqs = self.judged_requirements().into_iter().map(|r| format!("r|{}", str_of(r, "id")));
        units.chain(reqs).collect()
    }

    /// What the agent said of its work, where a reader looks for a declared
    /// departure: its replies, as the harness recorded them.
    fn statements(&self) -> Vec<String> {
        array_of(&self.brief, "statements").iter().map(|s| str_of(s, "text")).collect()
    }
}

/// A sentence of a unit's messages as RingFrame sorted it into a requirement:
/// `<unit>/s<n>`.
fn is_sentence(id: &str) -> bool {
    id.rsplit_once('/').is_some_and(|(unit, n)| {
        ["session:", "item:"].iter().any(|kind| unit.starts_with(kind))
            && n.strip_prefix('s')
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// The requirements task's list, once it is accepted, as requirements
/// beside the exact ones (plan steps, named paths). Each is named by its unit
/// and the words it quotes, `<unit>/f<digest>`, never by its place in the
/// list, so the same words name the same requirement in any order; those
/// that quote the same words are each told apart by their text.
fn listed_requirements(
    ws: &Workspace,
    eval_id: &str,
) -> Result<Option<Vec<crate::changes::Listed>>, EvalError> {
    let q1 = task_id(eval_id, "q1");
    let Some(e) = outcomes(ws, eval_id)?
        .into_iter()
        .find(|e| e["data"]["task_id"] == q1 && e["data"]["outcome"] == "accepted")
    else {
        return Ok(None);
    };
    let doc =
        read_json(&ws.rf_dir().join(str_of(&e["data"]["artifact"], "path"))).unwrap_or(Value::Null);
    let digest = |ask: &str, words: &str| {
        let d = crate::digest::sha256_bytes(format!("{ask}\0{}", squash(words)).as_bytes());
        format!("{ask}/f{}", &d[..12])
    };
    let entries = array_of(&doc, "requirements");
    let mut quoted: BTreeMap<String, usize> = BTreeMap::new();
    for r in entries {
        *quoted.entry(digest(&str_of(r, "ask"), &str_of(r, "quote"))).or_default() += 1;
    }
    let mut out: Vec<crate::changes::Listed> = Vec::new();
    for r in entries {
        let (ask, text, quote) = (str_of(r, "ask"), str_of(r, "text"), str_of(r, "quote"));
        let mut id = digest(&ask, &quote);
        if quoted[&id] > 1 {
            id = digest(&ask, &format!("{quote}\0{text}"));
        }
        let document = r["document"].as_str().map(str::to_string);
        out.push(crate::changes::Listed {
            id,
            kind: str_of(r, "kind"),
            ask,
            text,
            quote,
            document,
        });
    }
    Ok(Some(out))
}

/// Every `eval.task` event of this Eval, in order.
fn outcomes(ws: &Workspace, eval_id: &str) -> Result<Vec<Value>, EvalError> {
    Ok(store::events(ws)?
        .into_iter()
        .filter(|e| e["type"] == "eval.task" && e["data"]["eval_id"] == eval_id)
        .collect())
}

struct Status {
    accepted: BTreeMap<String, Value>,
    failed: BTreeSet<String>,
    attempts: BTreeMap<String, usize>,
}

impl Status {
    fn done(&self, id: &str) -> bool {
        self.accepted.contains_key(id) || self.failed.contains(id)
    }
}

fn status(ctx: &Ctx) -> Result<Status, EvalError> {
    let mut st =
        Status { accepted: BTreeMap::new(), failed: BTreeSet::new(), attempts: BTreeMap::new() };
    for e in outcomes(&ctx.ws, &ctx.eval_id)? {
        let d = &e["data"];
        let id = str_of(d, "task_id");
        match str_of(d, "outcome").as_str() {
            "accepted" => {
                let path = ctx.ws.rf_dir().join(str_of(&d["artifact"], "path"));
                st.accepted.insert(id, read_json(&path).unwrap_or(Value::Null));
            }
            "failed" => {
                st.failed.insert(id);
            }
            _ => {}
        }
        if d["artifact"].is_object() {
            *st.attempts.entry(str_of(d, "task_id")).or_default() += 1;
        }
    }
    Ok(st)
}

// ---- settling -------------------------------------------------------------------

// ---- the plan -------------------------------------------------------------------

pub fn task_id(eval_id: &str, local: &str) -> String {
    format!("{eval_id}~{local}")
}

fn eval_of(task: &str) -> Option<&str> {
    task.split_once('~').map(|(e, _)| e)
}

/// Every task the Eval needs, given what is in so far: first, alone, the
/// requirements task when the work has any message; then one whole
/// reading; then, once each reading is in, a re-read of the items still unsure.
/// A later task appears only once the one before it is in, so the plan is the
/// same every time it is computed from the same record.
fn plan(ctx: &Ctx, st: &Status) -> Vec<Task> {
    let mut tasks = Vec::new();
    if !ctx.said.is_empty() {
        let q1 = task_id(&ctx.eval_id, "q1");
        let open = !st.done(&q1);
        tasks.push(Task { id: q1, kind: "requirements", role: "read", items: Vec::new() });
        if open {
            return tasks;
        }
    }
    let read =
        Task { id: task_id(&ctx.eval_id, "rd1"), kind: "read", role: "read", items: ctx.items() };
    let mut done = st.done(&read.id);
    tasks.push(read);
    let mut k = 1;
    let readings_in = loop {
        if !done {
            break false;
        }
        let so_far = readings(st, &tasks);
        let unsure: Vec<String> = ctx
            .items()
            .into_iter()
            .filter(|item| open_again(item, so_far.get(item).map_or(&[][..], Vec::as_slice)))
            .collect();
        if unsure.is_empty() || k >= READINGS_MAX {
            break true;
        }
        let again = Task {
            id: task_id(&ctx.eval_id, &format!("rr{k}")),
            kind: "reread",
            role: "read",
            items: unsure,
        };
        done = st.done(&again.id);
        tasks.push(again);
        k += 1;
    };
    // Once the readings settle, the items only the person can settle go to
    // the question reader, when there are any. With no reading there is nothing
    // to ask about.
    if readings_in && any_read(st, &tasks) {
        let items = question_items(ctx, &settled(ctx, st, &tasks));
        if !items.is_empty() {
            let keys = items.iter().map(|i| str_of(i, "key")).collect();
            tasks.push(Task {
                id: task_id(&ctx.eval_id, "qs1"),
                kind: "question",
                role: "question",
                items: keys,
            });
        }
    }
    tasks
}

/// Whether any reading of the change was accepted.
fn any_read(st: &Status, tasks: &[Task]) -> bool {
    readings_of(tasks).any(|t| st.accepted.contains_key(&t.id))
}

fn readings_of(tasks: &[Task]) -> impl Iterator<Item = &Task> {
    tasks.iter().filter(|t| matches!(t.kind, "read" | "reread"))
}

/// The kinds of question, each with the answers it takes.
pub const QUESTIONS: [(&str, &[&str]); 3] = [
    ("did_you_want", &["wanted", "not_wanted", "not_sure"]),
    ("still_want", &["now", "later", "drop", "not_sure"]),
    ("what_did_you_mean", &["words", "not_sure"]),
];

/// What only the person can settle, from what the readings settled: a unit
/// no request explains that the agent did not declare ("Did you want
/// this?"), a requirement not met ("Still want it?"), a requirement the
/// readings left unsettled ("What did you mean?"). Each comes with what the
/// question reader is shown of it, and the reader's own sentence for it.
fn question_items(ctx: &Ctx, s: &Settled) -> Vec<Value> {
    let declared: BTreeSet<String> = array_of(&s.report, "declared")
        .iter()
        .flat_map(|d| array_of(d, "items").iter().map(str_of_value))
        .collect();
    let deciding = |rs: &[Value], want: &dyn Fn(&Value) -> bool| -> Value {
        rs.iter().rev().map(|r| r["answer"].clone()).find(|a| want(a)).unwrap_or(Value::Null)
    };
    let mut out = Vec::new();
    for u in &s.units {
        let id = str_of(u, "id");
        if u["result"] == "unexplained" && !declared.contains(&id) {
            let a = deciding(array_of(u, "readings"), &|a| {
                a["answer"] == "unexplained" || a["answer"] == "conflicts"
            });
            let rule = if a["answer"] == "conflicts" { a["context"].clone() } else { Value::Null };
            out.push(json!({"key": format!("w|{id}"), "kinds": ["did_you_want"],
                            "unit": id, "path": u["path"], "sentence": a["reason"], "rule": rule}));
        }
    }
    for r in &s.requirements {
        let id = str_of(r, "id");
        let readings: Vec<Value> =
            array_of(r, "readings").iter().map(|x| x["answer"].clone()).collect();
        let kind = match r["result"].as_str() {
            Some("not_met") => "still_want",
            Some("unsettled") => "what_did_you_mean",
            _ => continue,
        };
        let a = deciding(array_of(r, "readings"), &|a| !a.is_null());
        out.push(json!({"key": format!("r|{id}"), "kinds": [kind], "requirement": id,
                        "text": r["text"], "done_when": r["done_when"], "readings": readings,
                        "sentence": a["reason"]}));
    }
    // A behaviour that came back against a decision is asked again, its
    // units with the decision named.
    for a in array_of(&s.report, "against_decisions") {
        for w in array_of(a, "windows").iter().map(str_of_value) {
            let key = format!("w|{w}");
            let against = json!({"decision": a["decision"], "date": a["date"],
                                 "behaviour": a["behaviour"]});
            match out.iter_mut().find(|i| i["key"] == key) {
                Some(i) => i["against"] = against,
                None => out.push(json!({"key": key, "kinds": ["did_you_want"], "unit": w,
                                        "sentence": a["reason"], "against": against})),
            }
        }
    }
    // What earlier Evals found and is still open is asked with it.
    for f in array_of(&s.report, "earlier") {
        if f["now"] != "settled" && f["ask"].is_string() {
            let why = if f["reason"].is_null() { &f["text"] } else { &f["reason"] };
            out.push(json!({"key": format!("e|{}", str_of(f, "id")), "kinds": [f["ask"]],
                            "earlier": f["text"], "sentence": why}));
        }
    }
    // A question left not sure at the unit's last Seal is asked again.
    for d in array_of(&ctx.brief, "carried") {
        out.push(json!({"key": format!("c|{}", str_of(d, "id")), "kinds": [d["ask"]],
                        "asked_before": d["behaviour"], "sentence": d["behaviour"],
                        "stale": d["stale"].as_bool().unwrap_or(false)}));
    }
    out
}

// ---- instructions ---------------------------------------------------------------

// ---- next -----------------------------------------------------------------------

// ---- reads and lookups ------------------------------------------------------------

// ---- checks -----------------------------------------------------------------------

// ---- submit -----------------------------------------------------------------------

// ---- close ------------------------------------------------------------------------
