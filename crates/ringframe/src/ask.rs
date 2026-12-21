//! Asks: what releases before 0.9 recorded of each prompt they made. Read for
//! History and for the references to them; nothing here writes one.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::store::LedgerError;
use crate::workspace::Workspace;
use crate::{config, profiles, store, workspace};

/// The Ask cannot go on without a person: an authorization is missing, and
/// only a person can grant one.
#[derive(Debug)]
pub struct NeedsInput {
    pub reason: String,
}

impl std::fmt::Display for NeedsInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.reason)
    }
}

impl std::error::Error for NeedsInput {}

/// Everything an Ask command can fail with.
#[derive(Debug)]
pub enum AskError {
    Ledger(LedgerError),
    Needs(NeedsInput),
    Workspace(workspace::WorkspaceError),
}

impl std::fmt::Display for AskError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AskError::Ledger(e) => write!(f, "{e}"),
            AskError::Needs(e) => write!(f, "{e}"),
            AskError::Workspace(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for AskError {}

impl From<LedgerError> for AskError {
    fn from(e: LedgerError) -> Self {
        AskError::Ledger(e)
    }
}

impl From<NeedsInput> for AskError {
    fn from(e: NeedsInput) -> Self {
        AskError::Needs(e)
    }
}

impl From<workspace::WorkspaceError> for AskError {
    fn from(e: workspace::WorkspaceError) -> Self {
        AskError::Workspace(e)
    }
}

impl From<std::io::Error> for AskError {
    fn from(e: std::io::Error) -> Self {
        AskError::Ledger(LedgerError::new_public("ledger.io", e.to_string()))
    }
}

impl From<config::ConfigError> for AskError {
    fn from(e: config::ConfigError) -> Self {
        AskError::Ledger(LedgerError::new_public("config.error", e.0))
    }
}

pub(crate) fn ledger(code: &str, detail: impl Into<String>) -> AskError {
    AskError::Ledger(LedgerError::new_public(code, detail))
}

pub(crate) fn str_of(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

pub(crate) fn list_of(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

/// What a request is titled: the first line the person wrote, without the `--override '<json>'` or `[follow-up <id>]` a
/// tool that runs RingFrame may put in front of it, cut to 72 characters.
pub fn requested_title(source: &[u8]) -> String {
    let text = String::from_utf8_lossy(source);
    let mut rest = text.trim_start();
    if let Some(after) = rest.strip_prefix("--override '")
        && let Some(end) = after.find('\'')
    {
        rest = after[end + 1..].trim_start();
    }
    if rest.starts_with("[follow-up ")
        && let Some(end) = rest.find(']')
    {
        rest = rest[end + 1..].trim_start();
    }
    let line = rest.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    if line.chars().count() > 72 {
        line.chars().take(71).chain(['…']).collect()
    } else {
        line.to_string()
    }
}

/// The command a host puts in front of a prompt for this capability: its
/// profile's prefix, or none when its profile has no such capability or no
/// prefix for it.
fn host_prefix(host: &str, capability: &str) -> String {
    profiles::of(host)
        .ok()
        .and_then(|p| profiles::capability(&p, capability).cloned())
        .map(|c| str_of(&c, "prompt_prefix"))
        .unwrap_or_default()
}

/// The prompt as it is typed: `prompt.txt`, with the capability's command
/// in front when the compile stored the words without it.
pub fn prompt_text(ws: &Workspace, ask_id: &str) -> Result<String, AskError> {
    let rec = record(ws, ask_id)?;
    let d = &rec.compiled.expect("compiled")["data"];
    let stored = std::fs::read_to_string(ws.rf_dir().join(str_of(&d["prompt"], "path")))?;
    Ok(format!("{}{stored}", unstored_prefix(d)))
}

/// The command a verbatim compile left out of `prompt.txt`; none for one
/// that stored it.
fn unstored_prefix(d: &Value) -> String {
    if d["compiler"]["source"] != "verbatim" {
        return String::new();
    }
    host_prefix(&str_of(&d["host"], "name"), &str_of(d, "selected_capability"))
}

/// Everything the ledger says about one Ask.
#[derive(Default, Clone)]
pub struct AskRecord {
    pub compiled: Option<Value>,
    pub confirmed: Option<Value>,
    pub cancelled: Option<Value>,
    pub unanswered: Option<Value>,
    pub delivery: Option<Value>,
    pub submissions: Vec<Value>,
}

/// Every Ask in the ledger, in the order they were first written.
fn by_id(ws: &Workspace) -> Result<Vec<(String, AskRecord)>, AskError> {
    let mut out: Vec<(String, AskRecord)> = Vec::new();
    for ev in store::events(ws)? {
        let type_ = str_of(&ev, "type");
        let Some(kind) = type_.strip_prefix("ask.") else { continue };
        let id = str_of(&ev, "id");
        if !out.iter().any(|(k, _)| *k == id) {
            out.push((id.clone(), AskRecord::default()));
        }
        let rec = &mut out.iter_mut().find(|(k, _)| *k == id).expect("just inserted").1;
        match kind {
            "submission" => rec.submissions.push(ev),
            "compiled" => rec.compiled = Some(ev),
            "confirmed" => rec.confirmed = Some(ev),
            "cancelled" => rec.cancelled = Some(ev),
            "unanswered" => rec.unanswered = Some(ev),
            "delivery" => rec.delivery = Some(ev),
            _ => {}
        }
    }
    Ok(out)
}

fn record(ws: &Workspace, ask_id: &str) -> Result<AskRecord, AskError> {
    by_id(ws)?
        .into_iter()
        .find(|(k, v)| k == ask_id && v.compiled.is_some())
        .map(|(_, v)| v)
        .ok_or_else(|| ledger("ask.not_compiled", ask_id))
}

pub fn submission_grade(rec: &AskRecord) -> &'static str {
    let states: Vec<String> = rec.submissions.iter().map(|s| str_of(&s["data"], "state")).collect();
    if states.iter().any(|s| s == "observed") {
        "observed"
    } else if states.iter().any(|s| s == "attributed") {
        "attributed"
    } else {
        "unobserved"
    }
}

fn sealed_asks(ws: &Workspace) -> Result<BTreeSet<String>, AskError> {
    let mut out = BTreeSet::new();
    for e in store::events(ws)? {
        if str_of(&e, "type") == "seal.created" {
            out.extend(list_of(&e["data"]["basis"], "asks"));
        }
    }
    Ok(out)
}

/// `open` from compile until a Seal names the Ask in its basis; cancelled Asks
/// are never open.
fn state_of(ask_id: &str, rec: &AskRecord, sealed: &BTreeSet<String>) -> &'static str {
    if rec.cancelled.is_some() {
        "cancelled"
    } else if sealed.contains(ask_id) {
        "sealed"
    } else {
        "open"
    }
}

/// Every Ask in `ask_id`'s unit of work, oldest first: the root Ask (one
/// that follows, revises or remediates nothing) and every Ask whose links
/// reach it. A link to an Eval reaches the Asks that Eval covered.
pub fn unit_of(ws: &Workspace, ask_id: &str) -> Result<Vec<String>, AskError> {
    let asks = by_id(ws)?;
    let events = store::events(ws)?;
    let parent = |id: &str| -> Option<String> {
        let (_, rec) = asks.iter().find(|(k, _)| k == id)?;
        let link = rec.compiled.as_ref()?["links"]
            .as_array()?
            .iter()
            .find(|l| matches!(str_of(l, "rel").as_str(), "follows" | "revises" | "remediates"))?;
        let target = str_of(link, "id");
        if target.starts_with("evl_") {
            let opened =
                events.iter().find(|e| e["type"] == "eval.opened" && str_of(e, "id") == target)?;
            list_of(&opened["data"]["basis"], "asks").into_iter().next()
        } else {
            Some(target)
        }
    };
    let root = |id: &str| -> String {
        let mut at = id.to_string();
        let mut seen = vec![at.clone()];
        while let Some(up) = parent(&at).filter(|u| !seen.contains(u)) {
            seen.push(up.clone());
            at = up;
        }
        at
    };
    if !asks.iter().any(|(k, rec)| k == ask_id && rec.compiled.is_some()) {
        return Err(ledger(
            "ask.unknown",
            format!("{ask_id} is not a compiled Ask in this workspace"),
        ));
    }
    let mine = root(ask_id);
    Ok(asks
        .iter()
        .filter(|(k, rec)| rec.compiled.is_some() && root(k) == mine)
        .map(|(k, _)| k.clone())
        .collect())
}

/// Every open Ask, oldest first: the basis of an Eval and of a Seal.
pub fn open_asks(ws: &Workspace) -> Result<Vec<Value>, AskError> {
    let sealed = sealed_asks(ws)?;
    Ok(by_id(ws)?
        .into_iter()
        .filter(|(k, v)| v.compiled.is_some() && state_of(k, v, &sealed) == "open")
        .map(|(k, v)| summary(ws, &k, &v, &sealed))
        .collect())
}

fn summary(ws: &Workspace, ask_id: &str, rec: &AskRecord, sealed: &BTreeSet<String>) -> Value {
    let ev = rec.compiled.as_ref().expect("a summary needs a compiled event");
    let d = &ev["data"];
    let outcome = if rec.cancelled.is_some() {
        "cancelled"
    } else if rec.confirmed.is_some() {
        "confirmed"
    } else {
        "compiled"
    };
    let time_of = |e: &Option<Value>| {
        e.as_ref().map_or(Value::Null, |e| e.get("time").cloned().unwrap_or(Value::Null))
    };
    json!({
        "id": ask_id, "ask_id": ask_id, "title": d["title"], "time": ev["time"],
        "outcome": outcome, "state": state_of(ask_id, rec, sealed),
        "confirmed_at": time_of(&rec.confirmed),
        "base_commit": d.get("base_commit").cloned().unwrap_or(Value::Null),
        "baselines": d.get("baselines").cloned().unwrap_or(Value::Null),
        // Asked and not answered. Still open, still confirmable; said so a
        // client can put it back in front of the person.
        "unanswered_at": time_of(&rec.unanswered),
        "links": ev["links"],
        "capability": d["selected_capability"], "session_ref": d["host"]["session_ref"],
        "source_verified": d["source_verified"], "source": d["source"], "prompt": d["prompt"],
        "prompt_path": ws.rf_dir().join(str_of(&d["prompt"], "path")).to_string_lossy(),
        "delivery": rec.delivery.as_ref().map_or(Value::Null, |e| e["data"]["state"].clone()),
        "submission": submission_grade(rec),
        "weave": d.get("weave").cloned().unwrap_or(Value::Null),
        "from": d.get("from").cloned().unwrap_or(Value::Null),
        "playbook": d.get("playbook").cloned().unwrap_or(Value::Null),
        "plan": d["compiler"].get("plan").cloned().unwrap_or(Value::Null),
    })
}

/// Every compiled Ask in this workspace, oldest first: what Eval and a person
/// choose from.
pub fn list_asks(ws: &Workspace) -> Result<Vec<Value>, AskError> {
    let sealed = sealed_asks(ws)?;
    Ok(by_id(ws)?
        .into_iter()
        .filter(|(_, v)| v.compiled.is_some())
        .map(|(k, v)| summary(ws, &k, &v, &sealed))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{repo, with_config_home, ws_for};
    use crate::{ids, schema, sessions};

    fn bench<T>(body: impl FnOnce(&Workspace) -> T) -> T {
        with_config_home(|_| {
            let repo = repo();
            let ws = ws_for(repo.path());
            body(&ws)
        })
    }

    fn plan(ws: &Workspace, words: &[u8]) -> Value {
        crate::testing::confirm_ask(ws, words)
    }

    fn events(ws: &Workspace) -> Vec<Value> {
        store::events(ws).unwrap()
    }

    #[test]
    fn a_requests_title_is_what_was_asked_without_what_weft_adds() {
        assert_eq!(requested_title(b"fix the login bug\nand more"), "fix the login bug");
        assert_eq!(
            requested_title(b"--override '{\"a\": 1}' [follow-up evl_1] tidy the tests"),
            "tidy the tests"
        );
        let long = "x".repeat(100);
        assert_eq!(requested_title(long.as_bytes()).chars().count(), 72);
    }

    #[test]
    fn asks_are_listed_oldest_first_and_stay_open_until_sealed() {
        bench(|ws| {
            assert!(list_asks(ws).unwrap().is_empty());
            let head = crate::evaluate::git(&ws.root, &["rev-parse", "HEAD"]).unwrap();
            let a = plan(ws, b"Fix the login bug.\n");
            let b = plan(ws, b"Other.\n");
            assert_eq!(events(ws)[0]["data"]["base_commit"], head.trim());
            let ids =
                |asks: Vec<Value>| asks.iter().map(|x| str_of(x, "ask_id")).collect::<Vec<_>>();
            let (a, b) = (str_of(&a, "ask_id"), str_of(&b, "ask_id"));
            assert_eq!(ids(list_asks(ws).unwrap()), [a.clone(), b.clone()]);
            assert_eq!(list_asks(ws).unwrap()[1]["title"], "Other.");
            assert_eq!(ids(open_asks(ws).unwrap()), [a.clone(), b.clone()]);
            // A seal event naming the Ask in its basis closes it.
            store::append(ws, &json!({
                "schema": store::SCHEMA, "event_id": ids::new_id("evt"), "type": "seal.created",
                "time": sessions::now(), "id": "sel_x",
                "actor": {"kind": "human", "id": "local-user"}, "links": [],
                "data": {
                    "basis": {"asks": [a]}, "eval": null,
                    "subject": {"kind": "git_commit", "ref": head.trim()}, "disposition": "accepted",
                    "authority": {"kind": "human", "id": "local-user", "authority": "interactive"},
                    "artifact": {"role": "seal_receipt", "path": "seals/sel_x.json", "bytes": 0,
                                 "sha256": "0".repeat(64)}
                }
            })).unwrap();
            let states =
                list_asks(ws).unwrap().iter().map(|x| str_of(x, "state")).collect::<Vec<_>>();
            assert_eq!(states, ["sealed", "open"]);
            assert_eq!(ids(open_asks(ws).unwrap()), [b]);
        });
    }

    /// Nothing writes a cancellation any more; one an older RingFrame wrote
    /// still closes its Ask.
    #[test]
    fn an_ask_an_older_ringframe_cancelled_stays_cancelled() {
        bench(|ws| {
            let a = str_of(&plan(ws, b"Fix the login bug.\n"), "ask_id");
            let actor = json!({"kind": "human", "id": "local-user", "authority": "interactive"});
            let cancelled = json!({"cancellation": {"observed_by": "skill", "surface": null}});
            let ev = json!({"schema": store::SCHEMA, "event_id": ids::new_id("evt"),
                "type": "ask.cancelled", "time": sessions::now(), "id": a, "actor": actor,
                "links": [], "data": cancelled});
            schema::validate_event(&ev).unwrap();
            store::append(ws, &ev).unwrap();
            assert_eq!(str_of(&list_asks(ws).unwrap()[0], "state"), "cancelled");
            assert!(open_asks(ws).unwrap().is_empty());
            assert_eq!(store::verify(ws).unwrap(), Vec::<Value>::new());
        });
    }
}
