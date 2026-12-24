//! What an Eval's record holds and how it is read, whoever opened it: its
//! brief, its report, whether a person withdrew it; and the Git reads the
//! rest shares. RingFrame runs none of the project's commands and knows
//! nothing about its stack.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::store::LedgerError;
use crate::workspace::Workspace;
use crate::{digest, ids, schema, sessions, store};

/// The brief of an Eval of Asks, as releases before 0.9 opened them.
pub(crate) const BRIEF_SCHEMA: &str = "ringframe.eval-brief/1";
pub const KINDS: [&str; 2] = ["git_commit", "worktree"];

pub use crate::ask::{AskError as EvalError, NeedsInput};

pub(crate) fn ledger(code: &str, detail: impl Into<String>) -> EvalError {
    EvalError::Ledger(LedgerError::new_public(code, detail))
}

pub(crate) fn need(ok: bool, code: &str, message: impl Into<String>) -> Result<(), EvalError> {
    if ok { Ok(()) } else { Err(ledger(code, message)) }
}

pub(crate) fn str_of(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

pub(crate) fn array_of<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// What a record is about: the Asks it covers, or its one unit of work.
pub(crate) fn basis_ids(basis: &Value) -> Vec<String> {
    match basis["unit"].as_str() {
        Some(unit) => vec![unit.to_string()],
        None => array_of(basis, "asks").iter().map(str_of_value).collect(),
    }
}

/// The commit a ref names, as its full id. A ref that is not a commit here,
/// or that Git would read as an option, is refused.
pub(crate) fn commit_of(root: &Path, reference: &str) -> Result<String, EvalError> {
    git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &format!("{reference}^{{commit}}"),
        ],
    )
    .map(|id| id.trim().to_string())
    .map_err(|_| {
        ledger("eval.anchor_missing", format!("{reference} is not a commit in this workspace"))
    })
}

pub(crate) fn git(root: &Path, args: &[&str]) -> Result<String, EvalError> {
    Ok(String::from_utf8_lossy(&git_bytes(root, args, &[0])?).to_string())
}

/// Git's output as it printed it. `ok` lists the exit codes that are not
/// failures: `diff --no-index` exits 1 when the files differ. RingFrame only
/// reads with Git, so a failed read is tried once more before it counts: a
/// read can fail for a moment ("Not a git repository" in a fresh clone),
/// and an Eval is advice that should not stop on one.
pub(crate) fn git_bytes(root: &Path, args: &[&str], ok: &[i32]) -> Result<Vec<u8>, EvalError> {
    let run = || {
        Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
            .map_err(|e| ledger("eval.no_git", format!("git: {e}")))
    };
    let mut out = run()?;
    if !out.status.code().is_some_and(|c| ok.contains(&c)) {
        std::thread::sleep(std::time::Duration::from_millis(200));
        out = run()?;
    }
    if !out.status.code().is_some_and(|c| ok.contains(&c)) {
        return Err(ledger(
            "eval.git",
            format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()),
        ));
    }
    Ok(out.stdout)
}

/// What git prints for `input` on its standard input, or None when it could
/// not run or failed. For reads that ask once about many files.
pub(crate) fn git_input(root: &Path, args: &[&str], input: &[u8]) -> Option<Vec<u8>> {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let input = input.to_vec();
    // Written beside the read, so neither side waits on a full pipe.
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let out = child.wait_with_output().ok()?;
    let _ = writer.join();
    out.status.success().then_some(out.stdout)
}

/// Each file's content hash, kept for the process while its length and
/// modification time stay the same, so an unchanged file is read once. A file
/// changed in the last two seconds is not kept: a later change within the
/// same clock tick would leave its time as it was.
fn file_sha256(path: &Path, meta: &std::fs::Metadata) -> Result<String, EvalError> {
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};
    use std::time::{Duration, SystemTime};
    type Seen = HashMap<PathBuf, (u64, SystemTime, String)>;
    static SEEN: LazyLock<Mutex<Seen>> = LazyLock::new(|| Mutex::new(HashMap::new()));
    let (len, modified) = (meta.len(), meta.modified().ok());
    if let Some(modified) = modified {
        let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((l, m, sha)) = seen.get(path)
            && *l == len
            && *m == modified
        {
            return Ok(sha.clone());
        }
    }
    let sha = digest::sha256_file(path)?;
    if let Some(modified) = modified
        && modified + Duration::from_secs(2) < SystemTime::now()
    {
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        seen.insert(path.to_path_buf(), (len, modified, sha.clone()));
    }
    Ok(sha)
}

pub fn subject_digest(ws: &Workspace, kind: &str, reference: &str) -> Result<String, EvalError> {
    subject_digest_with(ws, kind, reference, &|_, _| {})
}

/// As `subject_digest`, telling `files` how many of the worktree's files are
/// read (`done` of `total`): once the listing gives the total, then at most
/// every tenth of a second, and once all are. A commit's digest reads no file.
pub fn subject_digest_with(
    ws: &Workspace,
    kind: &str,
    reference: &str,
    files: &dyn Fn(usize, usize),
) -> Result<String, EvalError> {
    match kind {
        "git_commit" => {
            let prefix = git(&ws.root, &["rev-parse", "--show-prefix"])?.trim().to_string();
            if !prefix.is_empty() {
                // Hash only this project, including the empty tree when absent in ref.
                let spec = format!(":(top,literal){}", prefix.trim_end_matches('/'));
                let listing =
                    git(&ws.root, &["ls-tree", "--full-tree", "-z", reference, "--", &spec])?;
                return Ok(digest::sha256_bytes(listing.as_bytes()));
            }
            Ok(git(&ws.root, &["rev-parse", &format!("{reference}^{{tree}}")])?.trim().to_string())
        }
        "worktree" => {
            let root = PathBuf::from(reference);
            let listing =
                git(&root, &["ls-files", "-z", "--cached", "--others", "--exclude-standard"])?;
            let mut names: Vec<&str> = listing.split('\0').filter(|n| !n.is_empty()).collect();
            names.sort_unstable();
            use sha2::{Digest, Sha256};
            let mut h = Sha256::new();
            let total = names.len();
            files(0, total);
            let mut told = std::time::Instant::now();
            for (i, name) in names.into_iter().enumerate() {
                if told.elapsed() >= std::time::Duration::from_millis(100) {
                    files(i, total);
                    told = std::time::Instant::now();
                }
                let p = root.join(name);
                if let Ok(meta) = p.metadata()
                    && meta.is_file()
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mode = meta.permissions().mode() & 0o777;
                    let line = format!("{name}\0{mode:o}\0{}\n", file_sha256(&p, &meta)?);
                    h.update(line.as_bytes());
                }
            }
            files(total, total);
            Ok(format!("{:x}", h.finalize()))
        }
        other => Err(ledger("subject.kind", format!("'{other}' not in {KINDS:?}"))),
    }
}

// ---- facts -----------------------------------------------------------------

/// The largest untracked file read into a diff as text.
const UNTRACKED_TEXT_MAX: u64 = 1 << 20;

/// Whether an untracked file is read as text: no larger than
/// [`UNTRACKED_TEXT_MAX`], and no NUL in its first 8 KiB, as git judges a
/// binary file. Only its size and those first bytes are read.
pub(crate) fn untracked_is_text(path: &Path) -> bool {
    use std::io::Read;
    let Ok(meta) = std::fs::metadata(path) else { return false };
    if !meta.is_file() || meta.len() > UNTRACKED_TEXT_MAX {
        return false;
    }
    let mut head = [0u8; 8192];
    let n = std::fs::File::open(path).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
    !head[..n].contains(&0)
}

pub(crate) const PATCH_LIMIT: usize = 1 << 20;

/// What the caller asked each role to run on: its shape, never a catalogue.
pub(crate) fn validate_agents(agents: &Value) -> Result<(), EvalError> {
    let code = "eval.agents";
    let roles = crate::tasks::ROLES;
    let map = agents.as_object().ok_or_else(|| ledger(code, "agents must be an object"))?;
    for (role, keys) in map {
        need(
            roles.contains(&role.as_str()),
            code,
            format!("agents.{role} is not a role; use one of {}", roles.join(", ")),
        )?;
        let keys = keys
            .as_object()
            .ok_or_else(|| ledger(code, format!("agents.{role} must be an object")))?;
        for (key, value) in keys {
            need(
                matches!(key.as_str(), "harness" | "model" | "effort"),
                code,
                format!("agents.{role}.{key} is not harness, model or effort"),
            )?;
            need(
                value.as_str().is_some_and(|v| !v.is_empty()),
                code,
                format!("agents.{role}.{key} must be a non-empty string"),
            )?;
        }
    }
    Ok(())
}

pub(crate) fn event(
    type_: &str,
    id: &str,
    actor: Option<&Value>,
    data: Value,
    links: Vec<Value>,
) -> Result<Value, EvalError> {
    let ev = json!({
        "schema": store::SCHEMA, "event_id": ids::new_id("evt"), "type": type_,
        "time": sessions::now(), "id": id,
        "actor": actor.cloned().unwrap_or_else(||
            json!({"kind": "human", "id": "local-user", "authority": "interactive"})),
        "links": links, "data": data
    });
    schema::validate_event(&ev)?;
    Ok(ev)
}

/// What opening an Eval is doing, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OpenStep {
    /// Reading the change, file by file.
    Changes,
    /// Cutting it into what each reader reads.
    Windows,
    /// Writing the brief and the readers' tasks.
    Brief,
}

/// How far opening an Eval is: its step, and while the change is read, how
/// many of its files are read (`done` of `total`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenProgress {
    pub step: OpenStep,
    pub done: usize,
    pub total: usize,
}

/// The Eval's published view of its change; null when it has none.
pub(crate) fn change_view(ws: &Workspace, eval_id: &str) -> Value {
    std::fs::read(ws.rf_dir().join(format!("evals/{eval_id}/changes.json")))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null)
}

/// The checks the person's words and the plan steps they name state.
pub(crate) fn stated_checks(view: &Value, words: &[String]) -> Vec<String> {
    let steps: Vec<String> = array_of(view, "requirements")
        .iter()
        .flat_map(|r| [str_of(r, "text"), str_of(r, "done_when")])
        .collect();
    crate::checks::find(words.iter().chain(steps.iter()).map(String::as_str))
}

/// What RingFrame knows that bears on a change.
pub(crate) struct Known {
    /// Read-only copies of the product before and after it, and its rules.
    pub product: Value,
    /// The person's decisions that stand.
    pub decisions: Vec<Value>,
    /// Those on a file it changed since, to be asked again.
    pub ask_again: Vec<Value>,
    /// The ids of those whose files changed outside it: not shown, not asked.
    pub stale: Vec<Value>,
}

/// The decisions of `unit` stand for this change whatever files they are
/// about.
pub(crate) fn known(
    ws: &Workspace,
    eval_id: &str,
    view: &Value,
    (unit, documents): (&str, &[Value]),
    limitations: &mut Vec<String>,
) -> Known {
    let product = crate::knowledge::product_for(ws, eval_id, view, documents);
    for p in array_of(&product, "problems") {
        limitations.push(format!("a copy of the product could not be made: {}", str_of_value(p)));
    }
    let (fresh, ask_again, left) =
        crate::knowledge::split_decisions(ws, crate::decisions::standing(ws), view);
    Known {
        product,
        decisions: crate::knowledge::on_the_change(fresh, view, unit),
        ask_again,
        stale: left.iter().map(|d| d["id"].clone()).collect(),
    }
}

fn str_of_value(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

pub fn load_record(ws: &Workspace, eval_id: &str) -> Result<Option<Value>, EvalError> {
    let p = ws.rf_dir().join(format!("evals/{eval_id}/record.json"));
    match std::fs::read(&p) {
        Ok(bytes) => Ok(Some(
            serde_json::from_slice(&bytes).map_err(|e| ledger("eval.missing", e.to_string()))?,
        )),
        Err(_) => Ok(None),
    }
}

/// The brief of an Eval of a unit of work.
pub const UNIT_BRIEF_SCHEMA: &str = "ringframe.eval-brief/2";

/// Refuses to write to an Eval of Asks, which is only read, or to one a later
/// RingFrame opened.
pub(crate) fn writable(brief: &Value) -> Result<(), EvalError> {
    let (eval_id, schema) = (str_of(brief, "eval_id"), str_of(brief, "schema"));
    need(
        schema != BRIEF_SCHEMA,
        "eval.of_asks",
        format!("{eval_id} was opened on Asks by an earlier release: it is kept as it is"),
    )?;
    need(
        schema == UNIT_BRIEF_SCHEMA,
        "eval.unknown_version",
        format!("{eval_id} is {schema}, which this RingFrame does not know"),
    )
}

/// What an Eval was opened on.
pub(crate) fn load_brief(ws: &Workspace, eval_id: &str) -> Result<Value, EvalError> {
    let missing = || ledger("eval.missing", format!("{eval_id} is not an Eval in this workspace"));
    let path = ws.rf_dir().join(format!("evals/{eval_id}/brief.json"));
    serde_json::from_slice(&std::fs::read(path).map_err(|_| missing())?).map_err(|_| missing())
}

/// Every Eval in this workspace, opened or completed, oldest first.
pub fn list_records(ws: &Workspace) -> Result<Vec<Value>, EvalError> {
    let base = ws.rf_dir().join("evals");
    let mut briefs: Vec<(String, Value, Vec<u8>)> = Vec::new();
    for entry in std::fs::read_dir(&base).into_iter().flatten().flatten() {
        let p = entry.path().join("brief.json");
        let Ok(bytes) = std::fs::read(&p) else { continue };
        let Ok(brief) = serde_json::from_slice::<Value>(&bytes) else { continue };
        briefs.push((str_of(&brief, "time"), brief, bytes));
    }
    briefs.sort_by(|a, b| a.0.cmp(&b.0));
    let (voided, failed) = (voided(ws)?, failed(ws)?);
    let mut out = Vec::new();
    for (_, brief, bytes) in briefs {
        let eval_id = str_of(&brief, "eval_id");
        let rec = load_record(ws, &eval_id)?;
        let field = |key: &str| rec.as_ref().map_or(Value::Null, |r| r[key].clone());
        // Every reader that wants an Eval to build on asks for `completed` or
        // `opened`, so a voided one is skipped by all of them at once.
        let state = if voided.contains_key(&eval_id) {
            "voided"
        } else if rec.is_some() {
            "completed"
        } else if failed.contains_key(&eval_id) {
            "failed"
        } else {
            "opened"
        };
        out.push(json!({
            "eval_id": eval_id, "state": state,
            "voided": voided.get(&eval_id).cloned().unwrap_or(Value::Null),
            "opened_at": brief["time"],
            "basis": basis_of(&brief),
            "anchor": brief["anchor"], "subject": brief["subject"],
            "report": rec.as_ref().map_or(Value::Null, crate::tasks::report_counts),
            "completed_at": field("time"),
            "brief": {"path": format!("evals/{eval_id}/brief.json"), "sha256": digest::sha256_bytes(&bytes)},
            "gathered": ws.rf_dir().join(format!("evals/{eval_id}/context.md")).exists(),
            "path": if rec.is_some() {
                format!("evals/{eval_id}/record.json")
            } else {
                format!("evals/{eval_id}/brief.json")
            },
        }));
    }
    Ok(out)
}

/// What an Eval is about, from its brief: its unit at one revision, or the
/// Asks it covers.
pub(crate) fn basis_of(brief: &Value) -> Value {
    let unit = &brief["unit"];
    if unit.is_object() {
        return json!({"unit": unit["key"], "revision": unit["revision"]});
    }
    let asks = array_of(brief, "asks").iter().map(|a| a["ask_id"].clone());
    json!({"asks": asks.collect::<Vec<_>>()})
}

/// Every voided Eval, by id: its reason and when.
pub fn voided(ws: &Workspace) -> Result<BTreeMap<String, Value>, EvalError> {
    Ok(store::events(ws)?
        .iter()
        .filter(|e| e["type"] == "eval.voided")
        .map(|e| (str_of(e, "id"), json!({"reason": e["data"]["reason"], "time": e["time"]})))
        .collect())
}

/// Every Eval that ended with nothing read, by id: what its `eval.failed`
/// says.
pub(crate) fn failed(ws: &Workspace) -> Result<BTreeMap<String, Value>, EvalError> {
    let events = store::events(ws)?.into_iter().filter(|e| e["type"] == "eval.failed");
    Ok(events.map(|e| (str_of(&e, "id"), e["data"].clone())).collect())
}

/// Withdraw an Eval that should not be built on. It stays in the record; it is
/// no longer carried over, followed, remedied, sealed on or continued. Only a
/// person withdraws one: a model that judged badly does not get to decide that
/// its judgement did not count.
pub fn void_eval(
    ws: &Workspace,
    eval_id: &str,
    reason: &str,
    actor: Option<&Value>,
) -> Result<Value, EvalError> {
    need(!reason.trim().is_empty(), "eval.void_reason", "say why with --reason")?;
    let actor = actor.cloned().unwrap_or_else(
        || json!({"kind": "human", "id": "local-user", "authority": "interactive"}),
    );
    need(
        actor["kind"] == "human",
        "eval.void_needs_person",
        "only a person voids an Eval; run it without --actor, or with --actor human:<id>",
    )?;
    writable(&load_brief(ws, eval_id)?)?;
    if let Some(v) = voided(ws)?.get(eval_id) {
        return Err(ledger(
            "eval.already_voided",
            format!("{eval_id} was voided at {}", str_of(v, "time")),
        ));
    }
    store::append(
        ws,
        &event("eval.voided", eval_id, Some(&actor), json!({"reason": reason.trim()}), vec![])?,
    )?;
    closed(ws, eval_id);
    Ok(json!({"eval_id": eval_id, "state": "voided", "reason": reason.trim()}))
}

/// An Eval is closed: its own copies go, and the cache is
/// pruned past its limit, never a snapshot an open Eval uses.
pub(crate) fn closed(ws: &Workspace, eval_id: &str) {
    crate::snapshots::release(ws, eval_id);
    let open: BTreeSet<String> = list_records(ws)
        .unwrap_or_default()
        .iter()
        .filter(|r| r["state"] == "opened")
        .map(|r| str_of(r, "eval_id"))
        .collect();
    crate::snapshots::prune(ws, crate::snapshots::LIMIT_BYTES, &|e| open.contains(e));
}

/// A report's head, then each section's heading and how many items it
/// holds, then where the whole report is: what a harness shows in a
/// conversation, since typing the whole report again cost minutes of output
/// (q03: 40 KB, 3.7 minutes).
pub fn summary_of(report: &str, eval_id: &str) -> String {
    let (head, rest) = report.split_once("\n## ").map_or((report, ""), |(h, r)| (h, r));
    let mut out = head.trim_end().to_string();
    out.push_str("\n\n");
    for section in rest.split("\n## ") {
        let mut lines = section.lines();
        let Some(title) = lines.next() else { continue };
        let items = lines.filter(|l| l.starts_with("- ") || l.starts_with("| ")).count();
        out.push_str(&format!("- {}: {items}\n", title.trim_start_matches("## ").trim()));
    }
    out.push_str(&format!(
        "\nThe whole report: `.fab7/rf/evals/{eval_id}/eval.md`, or `ringframe eval show --eval {eval_id}`.\n"
    ));
    out
}

/// The report of a completed Eval, as RingFrame wrote it. A harness shows this
/// and composes nothing of its own: a coordinator that wrote its
/// own report from a record it had read in part invented sixteen obligations.
pub fn show_eval(ws: &Workspace, eval_id: &str) -> Result<String, EvalError> {
    let path = ws.rf_dir().join(format!("evals/{eval_id}/eval.md"));
    let Ok(text) = std::fs::read_to_string(&path) else {
        let opened = store::events(ws)?
            .iter()
            .any(|e| e["type"] == "eval.opened" && str_of(e, "id") == eval_id);
        return Err(if opened {
            ledger("eval.not_completed", format!("{eval_id} is open; it has no report yet"))
        } else {
            ledger("eval.missing", format!("{eval_id} is not an Eval in this workspace"))
        });
    };
    Ok(match voided(ws)?.get(eval_id) {
        Some(v) => format!(
            "> Voided {}: {}. Nothing builds on this Eval.\n\n{text}",
            str_of(v, "time"),
            str_of(v, "reason")
        ),
        None => text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{
        a_sessions_work, commit, eval_bench, head, review, settled, try_review_with,
        with_config_home,
    };

    fn refused(e: EvalError, expect: &str) {
        let text = e.to_string();
        assert!(text.contains(expect), "wanted {expect:?}, got {text:?}");
    }

    #[test]
    fn subject_digests() {
        eval_bench(|ws| {
            assert_eq!(subject_digest(ws, "git_commit", &head(&ws.root)).unwrap().len(), 40);
            let before = subject_digest(ws, "worktree", &ws.root.to_string_lossy()).unwrap();
            std::fs::write(ws.root.join("new.txt"), "x").unwrap();
            assert_ne!(subject_digest(ws, "worktree", &ws.root.to_string_lossy()).unwrap(), before);
            std::fs::write(ws.root.join(".gitignore"), "ignored.txt\n").unwrap();
            std::fs::write(ws.root.join("ignored.txt"), "y").unwrap();
            let with_ignore = subject_digest(ws, "worktree", &ws.root.to_string_lossy()).unwrap();
            std::fs::write(ws.root.join("ignored.txt"), "z").unwrap();
            assert_eq!(
                subject_digest(ws, "worktree", &ws.root.to_string_lossy()).unwrap(),
                with_ignore,
                "an ignored file is not part of the subject"
            );
            refused(subject_digest(ws, "planet", "mars").unwrap_err(), "subject.kind");
        });
    }

    #[test]
    fn a_ref_git_would_read_as_an_option_is_not_a_commit() {
        eval_bench(|ws| {
            assert_eq!(commit_of(&ws.root, "HEAD").unwrap(), head(&ws.root));
            refused(commit_of(&ws.root, "--output=x").unwrap_err(), "eval.anchor_missing");
            assert!(!ws.root.join("x").exists());
        });
    }

    /// Set a file's modification time.
    fn touch(path: &Path, time: std::time::SystemTime) {
        std::fs::File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
    }

    /// Every file is hashed in full once; while its length and time stay the
    /// same it is not read again, and the digest is the one hashing every
    /// file gives.
    #[test]
    fn an_unchanged_file_is_hashed_once_and_the_digest_stays_the_same() {
        eval_bench(|ws| {
            let root = ws.root.to_string_lossy().to_string();
            let every_file = || {
                use sha2::{Digest, Sha256};
                use std::os::unix::fs::PermissionsExt;
                let listing = git(
                    &ws.root,
                    &["ls-files", "-z", "--cached", "--others", "--exclude-standard"],
                )
                .unwrap();
                let mut names: Vec<&str> = listing.split('\0').filter(|n| !n.is_empty()).collect();
                names.sort_unstable();
                let mut h = Sha256::new();
                for name in names {
                    let p = ws.root.join(name);
                    let mode = p.metadata().unwrap().permissions().mode() & 0o777;
                    let sha = digest::sha256_file(&p).unwrap();
                    h.update(format!("{name}\0{mode:o}\0{sha}\n").as_bytes());
                }
                format!("{:x}", h.finalize())
            };
            let media = ws.root.join("media.bin");
            let then = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
            std::fs::write(&media, b"first").unwrap();
            touch(&media, then);
            let first = subject_digest(ws, "worktree", &root).unwrap();
            assert_eq!(first, every_file());
            std::fs::write(&media, b"other").unwrap();
            touch(&media, then);
            assert_eq!(subject_digest(ws, "worktree", &root).unwrap(), first, "not read again");
            touch(&media, then + std::time::Duration::from_secs(1));
            let changed = subject_digest(ws, "worktree", &root).unwrap();
            assert_ne!(changed, first);
            assert_eq!(changed, every_file());
        });
    }

    #[test]
    fn a_nested_projects_digest_excludes_its_siblings() {
        with_config_home(|_| {
            let repo = crate::testing::repo();
            let files = [("test/app.py", Some("old\n")), ("sibling.py", Some("old\n"))];
            let first = commit(repo.path(), &files, "change");
            let ws = crate::testing::ws_for(&repo.path().join("test"));
            let before = subject_digest(&ws, "git_commit", &first).unwrap();
            let sibling = commit(repo.path(), &[("sibling.py", Some("new\n"))], "change");
            assert_eq!(subject_digest(&ws, "git_commit", &sibling).unwrap(), before);
            let own = commit(repo.path(), &[("test/app.py", Some("new\n"))], "change");
            assert_ne!(subject_digest(&ws, "git_commit", &own).unwrap(), before);
        });
    }

    #[test]
    fn an_eval_records_its_readers_and_refuses_what_is_not_a_role() {
        eval_bench(|ws| {
            let unit = a_sessions_work(ws);
            let open =
                |agents: Value| try_review_with(ws, &unit, "r1", Some(agents), &Default::default());
            for refused in [
                // The earlier roles are gone, with no reader for their names.
                json!({"map": {"model": "m"}}),
                json!({"judge": {"model": "m"}}),
                json!({"read": {"temperature": "1"}}),
                json!({"read": {"model": ""}}),
            ] {
                assert_eq!(open(refused.clone()), Err("eval.agents".into()), "{refused}");
            }
            assert!(list_records(ws).unwrap().is_empty());
            let asked = json!({"read": {"harness": "codex", "model": "any-model", "effort": "low"},
                               "question": {"effort": "high"}});
            let id = open(asked.clone()).unwrap();
            assert_eq!(load_brief(ws, &id).unwrap()["agents"], asked);
        });
    }

    /// A voided Eval stays in the record, says so, and nothing builds on it.
    #[test]
    fn a_voided_eval_is_kept_and_nothing_builds_on_it() {
        eval_bench(|ws| {
            let unit = a_sessions_work(ws);
            let first = review(ws, &unit);
            settled(ws, &first, false);
            refused(void_eval(ws, &first, "  ", None).unwrap_err(), "eval.void_reason");
            let agent = json!({"kind": "agent", "id": "judge", "authority": "interactive"});
            refused(
                void_eval(ws, &first, "scripted judges", Some(&agent)).unwrap_err(),
                "eval.void_needs_person",
            );
            refused(void_eval(ws, "evl_nowhere", "why", None).unwrap_err(), "eval.missing");
            let out = void_eval(ws, &first, "the judges were scripts", None).unwrap();
            assert_eq!(out["state"], "voided");
            refused(void_eval(ws, &first, "again", None).unwrap_err(), "eval.already_voided");
            assert_eq!(store::verify(ws).unwrap(), Vec::<Value>::new());

            let listed = list_records(ws).unwrap();
            assert_eq!(listed[0]["state"], "voided");
            assert_eq!(listed[0]["voided"]["reason"], "the judges were scripts");
            let shown = show_eval(ws, &first).unwrap();
            assert!(shown.starts_with("> Voided ") && shown.contains("the judges were scripts"));

            let second = review(ws, &unit);
            assert_eq!(load_brief(ws, &second).unwrap()["earlier"], json!([]), "not carried over");
            refused(show_eval(ws, &second).unwrap_err(), "eval.not_completed");
        });
    }
}
