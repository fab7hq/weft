//! The crate as a library: one typed call for each thing a caller records or
//! reads.
//!
//! Every call takes the workspace, prints nothing, and returns its result or an
//! [`Error`] carrying RingFrame's refusal code. Where the CLI has the same
//! command, both record the same for the same inputs.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::ask::AskError;
use crate::config::Overrides;
pub use crate::workspace::Workspace;
use crate::{ask, checks, evaluate, review, seal, store, tasks};

/// Why a call wrote nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Refused, with its code: `ask.*`, `eval.*`, `seal.*`, `ledger.*` or
    /// `workspace.*`.
    Refused { code: String, detail: String },
    /// It needs something only the person can give.
    Needs(String),
}

impl Error {
    /// The code the CLI reports it with.
    pub fn code(&self) -> &str {
        match self {
            Error::Refused { code, .. } => code,
            Error::Needs(_) => "needs_input",
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Refused { code, detail } => write!(f, "{code}: {detail}"),
            Error::Needs(reason) => write!(f, "needs_input: {reason}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<AskError> for Error {
    fn from(e: AskError) -> Self {
        match e {
            AskError::Ledger(l) => Error::Refused { code: l.code, detail: l.detail },
            AskError::Workspace(w) => Error::Refused { code: w.code, detail: w.detail },
            AskError::Needs(n) => Error::Needs(n.reason),
        }
    }
}

/// What an event's actor may add to its kind and id, as `KEY=VALUE`.
pub const ACTOR_DETAILS: [&str; 5] = ["harness", "session", "model", "worktree", "branch"];

/// The person, as the CLI records one who names no actor, with what the
/// caller adds of [`ACTOR_DETAILS`].
fn person(detail: &[(String, String)]) -> Value {
    actor_value("human", "local-user", "interactive", detail)
}

/// An event's actor; a detail key not in [`ACTOR_DETAILS`] or an empty
/// value is left out.
fn actor_value(kind: &str, id: &str, authority: &str, detail: &[(String, String)]) -> Value {
    let mut actor = json!({"kind": kind, "id": id, "authority": authority});
    for (k, v) in detail {
        if ACTOR_DETAILS.contains(&k.as_str()) && !v.is_empty() {
            actor[k] = json!(v);
        }
    }
    actor
}

fn str_of(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

/// The workspace at a project's root, as `--workspace <root>` names it.
pub fn workspace(root: &Path) -> Result<Workspace, Error> {
    crate::workspace::resolve(None, Some(root)).map_err(|e| Error::Refused {
        code: "workspace.io".into(),
        detail: format!("{}: {e}", root.display()),
    })
}

fn workspace_error(e: crate::workspace::WorkspaceError) -> Error {
    Error::Refused { code: e.code, detail: e.detail }
}

/// Set the project up, as `ringframe init` does; refused outside Git. One set
/// up already stays as it is.
pub fn init(ws: &Workspace) -> Result<(), Error> {
    crate::workspace::require_git(ws).map_err(workspace_error)?;
    ws.ensure()
        .map_err(|e| Error::Refused { code: "workspace.io".into(), detail: e.to_string() })?;
    Ok(())
}

/// Refuses a project with no Git, no commit, or that is not set up.
pub fn ready(ws: &Workspace) -> Result<(), Error> {
    crate::workspace::require_git(ws).map_err(workspace_error)?;
    crate::workspace::require_initialized(ws).map_err(workspace_error)
}

/// What `host`'s profile says, with its digest and the plans this project
/// holds.
pub fn profile(ws: &Workspace, host: &str) -> Result<Value, Error> {
    let mut out = host_profile(host)?;
    out["plans"] = json!(crate::workspace::plans(ws));
    Ok(out)
}

/// What `host`'s profile says, with its digest, before any project: no plans.
pub fn host_profile(host: &str) -> Result<Value, Error> {
    let mut out =
        crate::profiles::for_host(&json!({"name": host, "version": ""})).map_err(config_error)?;
    let name = out["host"].as_str().unwrap_or("unknown").to_string();
    out["sha256"] = json!(crate::profiles::sha256(&name).map_err(config_error)?);
    Ok(out)
}

/// What an Eval's readers must not do through these layers, and who said so.
pub fn judges(overrides: &Overrides) -> Value {
    tasks::judges(overrides.eval_deny().map(|(from, rules)| (from, rules.to_vec())).as_ref())
}

/// What `sync --check` says: the configuration installed against the latest release whose
/// `parts` the caller reads too.
pub fn config_check(parts: &[Part]) -> Result<Value, Error> {
    crate::workspace::check_config(parts).map_err(workspace_error)
}

/// Install the latest configuration, as `sync` does.
pub fn config_sync() -> Result<Value, Error> {
    config_sync_with(&|_| {})
}

pub use crate::workspace::{Part, SyncStep};

/// Install one fab7 release whole, RingFrame's configuration and `parts` beside it: the
/// newest release this build runs with, or the copy in `source` (a `.../ringframe/config`).
pub fn release_sync_with(
    source: Option<&std::path::Path>,
    parts: &[Part],
    progress: &dyn Fn(SyncStep),
) -> Result<Value, Error> {
    crate::workspace::install_release(source, parts, progress).map_err(workspace_error)
}

/// As `config_sync`, telling `progress` each step as it starts.
pub fn config_sync_with(progress: &dyn Fn(SyncStep)) -> Result<Value, Error> {
    crate::workspace::install_config_with(None, progress).map_err(workspace_error)
}

/// Each session's first prompt that says something, by session id: what
/// names an agent no Ask has titled. Keep one per workspace and ask it for
/// the sessions listed: each file is read once, and again only when it changed.
pub use crate::sessions::{FirstPrompts, title_of};

fn config_error(e: crate::config::ConfigError) -> Error {
    Error::Refused { code: "config.error".into(), detail: e.0 }
}

// ---- What a harness was seen doing ------------------------------------------------

/// Who saw it, in which harness and session.
pub struct Seen<'a> {
    pub by: &'a str,
    pub host: &'a str,
    pub session: &'a str,
}

/// Keep a prompt seen submitted, in `prompts.jsonl` alone: what names a session.
/// It is on no ledger, whatever it says.
pub fn observe_prompt(ws: &Workspace, seen: &Seen<'_>, prompt: &str) -> Result<(), Error> {
    crate::workspace::require_initialized(ws).map_err(workspace_error)?;
    crate::sessions::observe_prompt(ws, seen.host, seen.session, prompt, None, seen.by)
        .map_err(|e| Error::Refused { code: "workspace.io".into(), detail: e.to_string() })?;
    Ok(())
}

// ---- Asks on record ---------------------------------------------------------------

/// The prompt of an Ask on record, as it was typed into its harness.
pub fn prompt(ws: &Workspace, ask_id: &str) -> Result<String, Error> {
    Ok(ask::prompt_text(ws, ask_id)?)
}

// ---- Eval -------------------------------------------------------------------------

pub use crate::evaluate::{OpenProgress, OpenStep};

pub use crate::read_check::{Finding, Fix};

/// What the readers would read of the `changed` files of one piece of work
/// that a line in `.gitignore` or `.gitattributes` could keep out, each with
/// that line. Nothing is written. Empty outside Git.
pub fn read_check(ws: &Workspace, changed: &[String]) -> Vec<Finding> {
    crate::read_check::check(ws, changed)
}

/// Add a finding's line to its file at the project's root, once.
pub fn apply_fix(ws: &Workspace, fix: &Fix) -> Result<(), Error> {
    Ok(crate::read_check::apply(ws, fix)?)
}

/// A task handed out to a judge.
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub task_id: String,
    /// `requirements`, `read` or `reread`.
    pub kind: String,
    /// `read` or `question`.
    pub role: String,
    /// What to tell the judge.
    pub prompt: String,
    /// The brief the judge reads.
    pub brief: PathBuf,
    /// Where the judge writes its answer.
    pub answer: PathBuf,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// What its judge reads: a map's windows, a reduce's requirements.
    pub reads: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EvalStep {
    /// A task handed out now.
    Task(Box<Task>),
    /// Every ready task of the role is out, or none is ready yet; `checks`
    /// still running, which the report waits for.
    Waiting { remaining: usize, checks: Vec<String> },
    /// Every task is in, and the record is settled: its report's counts
    /// (`tasks::report_counts`).
    Settled { report: Value },
    /// It ended with nothing read: `refused` or `no_answer`.
    Failed { why: String },
}

/// The questions an Eval left for the person, in order, each with its id,
/// kind, behaviour, why and items; none while it is open.
pub fn eval_questions(ws: &Workspace, eval_id: &str) -> Result<Vec<Value>, Error> {
    let record = evaluate::load_record(ws, eval_id)?.unwrap_or_default();
    Ok(record["questions"].as_array().cloned().unwrap_or_default())
}

/// One ready task for a reader, of `role` (`read` or `question`)
/// when given. A task out past its time goes out once more, then fails.
/// Once every task is in, the Eval settles.
pub fn eval_task(ws: &Workspace, eval_id: &str, role: Option<&str>) -> Result<EvalStep, Error> {
    let out = tasks::take(ws, eval_id, role)?;
    eval_step(ws, eval_id, out)
}

/// `eval_task` for a session of the harness `host`, which the record names
/// as its judge, that has read `read`, the `reads` of the tasks it was
/// given: only a task that reads none of them, so no session reads an item
/// twice.
pub fn eval_task_for(
    ws: &Workspace,
    eval_id: &str,
    role: Option<&str>,
    host: &str,
    read: &[String],
) -> Result<EvalStep, Error> {
    let out = tasks::take_for(ws, eval_id, role, Some(host), read)?;
    eval_step(ws, eval_id, out)
}

fn eval_step(ws: &Workspace, eval_id: &str, out: Value) -> Result<EvalStep, Error> {
    if out["state"] == "done" {
        let record = evaluate::load_record(ws, eval_id)?.unwrap_or_default();
        return Ok(EvalStep::Settled { report: tasks::report_counts(&record) });
    }
    if out["state"] == "failed" {
        return Ok(EvalStep::Failed { why: str_of(&out, "why") });
    }
    if out["state"] == "waiting" {
        let checks = out["checks"].as_array().into_iter().flatten();
        return Ok(EvalStep::Waiting {
            remaining: out["remaining"].as_u64().unwrap_or(0) as usize,
            checks: checks.filter_map(Value::as_str).map(str::to_string).collect(),
        });
    }
    let t = &out["task"];
    let text = |key: &str| t[key].as_str().map(str::to_string);
    Ok(EvalStep::Task(Box::new(Task {
        task_id: str_of(t, "task_id"),
        kind: str_of(t, "kind"),
        role: str_of(t, "role"),
        prompt: str_of(t, "prompt"),
        brief: PathBuf::from(str_of(t, "brief")),
        answer: PathBuf::from(str_of(t, "answer")),
        model: text("model"),
        effort: text("effort"),
        reads: t["reads"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
    })))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    /// The judge is told what to fix and may try again.
    Refused,
    /// Refused on its last attempt: the task is recorded failed.
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Submitted {
    pub task_id: String,
    pub outcome: Outcome,
    pub attempt: usize,
    /// Attempts left.
    pub left: usize,
    /// What the checks found, each naming where.
    pub errors: Vec<Value>,
    /// On a last attempt kept in part: the windows or requirements left
    /// unjudged.
    pub unjudged: Vec<String>,
}

/// Whether a task's answer is in: accepted, or recorded failed.
pub fn eval_task_in(ws: &Workspace, task_id: &str) -> Result<bool, Error> {
    Ok(tasks::is_in(ws, task_id)?)
}

/// A judge's session ended without its task's answer: the task goes out
/// again at the next `eval_task`, once; handed back again, it is recorded
/// failed.
pub fn eval_return(ws: &Workspace, task_id: &str) -> Result<(), Error> {
    Ok(tasks::hand_back(ws, task_id)?)
}

/// A task's reader waited for the person: the time it has starts again.
pub fn eval_keep_out(ws: &Workspace, task_id: &str) -> Result<(), Error> {
    Ok(tasks::keep_out(ws, task_id)?)
}

/// The judges' sessions are gone, as when the program that ran them started
/// again: every task of the Eval still out goes out again at the next
/// `eval_task`. Returns them.
pub fn eval_return_out(ws: &Workspace, eval_id: &str) -> Result<Vec<String>, Error> {
    Ok(tasks::hand_back_out(ws, eval_id)?)
}

/// Check the answer a judge wrote, and record it.
pub fn eval_submit(ws: &Workspace, task_id: &str, answer: &Path) -> Result<Submitted, Error> {
    Ok(submitted(tasks::submit_from(ws, task_id, answer)?))
}

fn submitted((code, out): (i32, Value)) -> Submitted {
    let outcome = match code {
        0 => Outcome::Accepted,
        2 => Outcome::Refused,
        _ => Outcome::Failed,
    };
    let strings = |key: &str| -> Vec<String> {
        out[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    };
    let count = |key: &str| out[key].as_u64().unwrap_or(0) as usize;
    Submitted {
        task_id: str_of(&out, "task_id"),
        outcome,
        attempt: count("attempt"),
        left: count("left"),
        errors: out["errors"].as_array().cloned().unwrap_or_default(),
        unjudged: strings("unjudged"),
    }
}

/// Only a person voids an Eval, and says why.
pub fn eval_void(ws: &Workspace, eval_id: &str, reason: &str) -> Result<(), Error> {
    evaluate::void_eval(ws, eval_id, reason, Some(&person(&[])))?;
    Ok(())
}

/// The checks RingFrame still runs for an Eval, within their time: its
/// report waits for them.
pub fn eval_checks_running(ws: &Workspace, eval_id: &str) -> Vec<String> {
    checks::running(ws, eval_id)
}

/// The settled record (`ringframe.eval/1`), or None while the Eval is open.
pub fn eval_record(ws: &Workspace, eval_id: &str) -> Result<Option<Value>, Error> {
    Ok(evaluate::load_record(ws, eval_id)?)
}

// ---- Reviews of a session or a team's item ------------------------------------------

pub use crate::unit::{Committed, Kind, OwnFile, RanCheck, Said, Start, StartFile, Unit, tree};

pub use crate::review::Request;

pub struct ReviewOpen<'a> {
    pub unit: &'a Unit,
    pub request: Request<'a>,
    /// The reader per role (`read`, `question`): harness, model and effort,
    /// recorded as given.
    pub agents: Option<Value>,
    /// Their `eval.deny` is what the readers must not do.
    pub overrides: &'a Overrides,
    pub actor_detail: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub eval_id: String,
    /// The unit's revision it reads, whatever changes after.
    pub revision: String,
    pub brief_path: PathBuf,
}

/// Open an Eval of one unit of work, from the cutoff of its last completed
/// Eval. Its tasks are then taken and answered as any Eval's are. A request
/// sent again returns the Eval it opened; a second Eval of a unit that has
/// one open is refused. `progress` is told each step as it starts, and while
/// the change is read, how many of its files are read: at most every tenth of
/// a second, and once all are.
pub fn review_open(
    ws: &Workspace,
    req: ReviewOpen<'_>,
    progress: &dyn Fn(OpenProgress),
) -> Result<Review, Error> {
    let opened = review::open(
        ws,
        &review::Open {
            unit: req.unit,
            request: req.request,
            agents: req.agents,
            deny: req.overrides.eval_deny().map(|(from, rules)| (from, rules.to_vec())),
            actor: match req.request {
                Request::Person(_) => person(&req.actor_detail),
                Request::Automatic => json!({"kind": "policy", "id": "team"}),
            },
        },
        progress,
    )?;
    Ok(Review {
        eval_id: str_of(&opened, "id"),
        revision: str_of(&opened["data"]["basis"], "revision"),
        brief_path: ws.rf_dir().join(str_of(&opened["data"]["brief"], "path")),
    })
}

/// Check the answer a judge wrote to a task of this review, at the revision it
/// reads, and record it. The same answer sent again is told what it was told.
pub fn review_submit(
    ws: &Workspace,
    eval_id: &str,
    revision: &str,
    task_id: &str,
    answer: &Path,
) -> Result<Submitted, Error> {
    Ok(submitted(review::submit(ws, eval_id, revision, task_id, answer)?))
}

/// Stop a review that is open. It moves no start, and cancelled again it
/// stays as it was; a completed one is refused.
pub fn review_cancel(
    ws: &Workspace,
    eval_id: &str,
    revision: &str,
    reason: &str,
) -> Result<(), Error> {
    Ok(review::cancel(ws, eval_id, revision, reason, &person(&[]))?)
}

/// The commit that holds the files of this review as it read them, for a Git
/// note; none while they are not all committed.
pub fn review_commit(ws: &Workspace, eval_id: &str) -> Result<Option<Committed>, Error> {
    let brief = evaluate::load_brief(ws, eval_id)?;
    Ok(crate::unit::committed(ws, &brief["unit"]))
}

pub struct ReviewSeal<'a> {
    /// The unit's last completed Eval, and the revision it read.
    pub eval_id: &'a str,
    pub revision: &'a str,
    /// `accepted`, `rejected`, `deferred` or `abandoned`.
    pub disposition: &'a str,
    /// Why, from the disposition's list (`seal::reasons`); accepted takes none.
    pub reason: Option<&'a str>,
    pub note: Option<&'a str>,
    /// The person's answers to the Eval's questions,
    /// `{"answers": [{question, answer, words, ms}]}`; None answers none.
    pub answers: Option<Value>,
    pub actor_detail: Vec<(String, String)>,
}

/// Seal a review: the person's decision on that revision, and on no work
/// after it. The same choice sent again returns its receipt.
pub fn review_seal(ws: &Workspace, req: ReviewSeal<'_>) -> Result<Sealed, Error> {
    let receipt = review::seal(
        ws,
        &review::Choice {
            eval_id: req.eval_id,
            revision: req.revision,
            disposition: req.disposition,
            reason: req.reason,
            note: req.note,
            answers: req.answers,
            actor: person(&req.actor_detail),
        },
    )?;
    Ok(Sealed { seal_id: str_of(&receipt, "seal_id"), receipt })
}

/// What an Eval of the unit opened now would read, recording nothing: its
/// revision, where it starts, its files, and what is not known.
pub fn review_status(ws: &Workspace, unit: &Unit) -> Result<Value, Error> {
    Ok(review::status(ws, unit)?)
}

// ---- Seal -------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Sealed {
    pub seal_id: String,
    /// `ringframe.seal/2`, as published.
    pub receipt: Value,
}

pub use crate::seal::{SealProgress, SealStep};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealCheck {
    /// The receipt and its Eval record are as written.
    pub fresh: bool,
    /// The work is still what was sealed.
    pub subject_matches: bool,
    /// Why it is not fresh.
    pub codes: Vec<String>,
    /// Everything the check says, as `seal check` prints it: the
    /// disposition, its basis and the Eval it records.
    pub report: Value,
}

pub fn seal_check(ws: &Workspace, seal_id: &str) -> Result<SealCheck, Error> {
    seal_check_with(ws, seal_id, &|_| {})
}

/// As `seal_check`, telling `progress` each step as it starts, and while the
/// worktree is read, how many of its files are: at most every tenth of a
/// second, and once all are.
pub fn seal_check_with(
    ws: &Workspace,
    seal_id: &str,
    progress: &dyn Fn(SealProgress),
) -> Result<SealCheck, Error> {
    let report = seal::check_told(ws, seal_id, progress)?;
    Ok(SealCheck {
        fresh: report["fresh"] == json!(true),
        subject_matches: report["subject_matches"] == json!(true),
        codes: report["codes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        report,
    })
}

// ---- The ledger -------------------------------------------------------------------

/// Every Ask, as `ask list` lists them.
pub fn asks(ws: &Workspace) -> Result<Vec<Value>, Error> {
    Ok(ask::list_asks(ws)?)
}

/// Write the product's knowledge again from the ledger and the repositories.
pub fn knowledge_rebuild(ws: &Workspace) -> Result<Value, Error> {
    crate::knowledge::rebuild(ws).map_err(|l| Error::Refused { code: l.code, detail: l.detail })
}

/// The rule files in force and each pinned decision, stale or not at `at`.
pub fn knowledge_view(ws: &Workspace, at: Option<&str>) -> Result<Value, Error> {
    crate::knowledge::show(ws, at).map_err(|l| Error::Refused { code: l.code, detail: l.detail })
}

/// Every Eval, as `eval list` lists them.
pub fn evals(ws: &Workspace) -> Result<Vec<Value>, Error> {
    Ok(evaluate::list_records(ws)?)
}

/// Every Ask, Eval and Seal on record, of Asks and of units of work, under
/// the ids and links each was recorded with (`ringframe.history/1`).
pub fn history(ws: &Workspace) -> Result<Value, Error> {
    Ok(crate::history::read(ws)?)
}

/// The ledger's events, in order.
pub fn events(ws: &Workspace) -> Result<Vec<Value>, Error> {
    store::events(ws).map_err(|l| Error::Refused { code: l.code, detail: l.detail })
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::Overrides;
    use crate::testing::{a_sessions_work, eval_bench, repo, ws_for};

    /// The opener's detail joins the person on the Eval's event, its steps are
    /// told in order, and a task handed out submits by the workspace, so its
    /// judge can start anywhere.
    #[test]
    fn a_review_opened_tells_its_steps_and_hands_out_tasks() {
        eval_bench(|ws| {
            let unit = a_sessions_work(ws);
            let seen = std::cell::RefCell::new(Vec::new());
            let detail = [("branch", "feature"), ("colour", "blue")];
            let req = ReviewOpen {
                unit: &unit,
                request: Request::Person("r1"),
                agents: None,
                overrides: &Overrides::default(),
                actor_detail: detail.map(|(k, v)| (k.to_string(), v.to_string())).to_vec(),
            };
            let opened = review_open(ws, req, &|p| seen.borrow_mut().push(p)).unwrap();
            let steps: Vec<OpenStep> = seen.borrow().iter().map(|p| p.step).collect();
            assert!(steps.is_sorted(), "{steps:?}");
            assert_eq!(steps.first(), Some(&OpenStep::Changes));
            assert_eq!(steps.last(), Some(&OpenStep::Brief));
            let read = seen.borrow().iter().rfind(|p| p.step == OpenStep::Changes).copied();
            let read = read.expect("the files were counted");
            assert_eq!((read.done, read.total), (3, 3));

            let all = events(ws).unwrap();
            let open = all.iter().rfind(|e| e["type"] == "eval.opened").expect("opened");
            assert_eq!(open["actor"]["branch"], "feature", "{open}");
            assert!(open["actor"].get("colour").is_none(), "an unknown key is left out");
            let EvalStep::Task(task) = eval_task(ws, &opened.eval_id, None).unwrap() else {
                panic!("a task is ready");
            };
            let workspace = format!("--workspace {}", ws.root.display());
            assert!(task.prompt.contains(&workspace), "{}", task.prompt);
        });
    }

    #[test]
    fn a_refusal_surfaces_with_its_code() {
        eval_bench(|_| {
            let dir = repo();
            let bare = crate::workspace::resolve(Some(dir.path()), None).unwrap();
            assert_eq!(ready(&bare).unwrap_err().code(), "workspace.uninitialized");
            let ws = ws_for(dir.path());
            let code = |e: Error| e.code().to_string();
            assert_eq!(code(eval_void(&ws, "evl_none", "").unwrap_err()), "eval.void_reason");
            assert_eq!(code(eval_void(&ws, "evl_none", "why").unwrap_err()), "eval.missing");
            let nowhere = ws.root.join("nothing.json");
            assert_eq!(
                code(eval_submit(&ws, "nothing", &nowhere).unwrap_err()),
                "eval.task_unknown"
            );
        });
    }

    #[test]
    fn init_sets_a_repository_up_and_refuses_a_folder_with_no_git() {
        crate::testing::with_config_home(|_| {
            let dir = repo();
            let ws = workspace(dir.path()).unwrap();
            assert!(!ws.exists());
            init(&ws).unwrap();
            assert!(ws.exists());
            init(&ws).unwrap();
            let bare = crate::testing::tmp_dir();
            let refused = init(&workspace(bare.path()).unwrap()).unwrap_err();
            assert_eq!(refused.code(), "workspace.no_git");
        });
    }

    #[test]
    fn a_profile_names_its_harness_and_one_nobody_knows_is_unknown() {
        eval_bench(|ws| {
            let claude = profile(ws, "claude-code").unwrap();
            assert_eq!(claude["host"], "claude-code");
            assert_eq!(claude["sha256"], json!(crate::profiles::sha256("claude-code").unwrap()));
            assert_eq!(profile(ws, "loom").unwrap()["profile_id"], "unknown");
        });
    }

    /// Whatever a prompt says, an open Ask's own words too, the ledger does
    /// not move: only the session's first prompt names it.
    #[test]
    fn an_ordinary_prompt_makes_no_ask_and_touches_no_old_one() {
        eval_bench(|ws| {
            crate::testing::recorded_ask(ws, "ask_old", "Fix login.\n", &[]);
            let ledger = || std::fs::read(ws.rf_dir().join("ledger.jsonl")).unwrap();
            let before = ledger();
            let seen = Seen { by: "weft", host: "claude-code", session: "s1" };
            for words in ["Fix login.\n", "Fix login.", "Add uptime."] {
                observe_prompt(ws, &seen, words).unwrap();
            }
            assert_eq!(ledger(), before);
            assert_eq!(asks(ws).unwrap()[0]["submission"], "unobserved");
            let named = FirstPrompts::default().of(ws, &[("claude-code".into(), "s1".into())]);
            assert_eq!(named["s1"], "Fix login.");
            let bare = workspace(repo().path()).unwrap();
            let refused = observe_prompt(&bare, &seen, "hi").unwrap_err();
            assert_eq!(refused.code(), "workspace.uninitialized");
        });
    }
}
