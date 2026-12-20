//! The bridge to RingFrame: its crate, through `ringframe::api`.
//!
//! Weft never writes `.fab7/rf/` itself; every record goes through RingFrame,
//! which validates, digests and refuses.

use std::path::Path;

use ringframe::api;
use ringframe::config::Overrides;

use serde_json::Value;
use weft_core::workspace::Needs;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Refused { code: i32, message: String },
}

/// The layers Weft passes RingFrame, as RingFrame reads them.
fn overrides(layers: Option<&str>) -> Result<Overrides, Error> {
    match layers {
        Some(o) => Overrides::parse(o)
            .map_err(|e| Error::Refused { code: REFUSED_BY_A_RULE, message: e.0 }),
        None => Ok(Overrides::default()),
    }
}

/// Every practice and every rule, with the layer that last set each, and what
/// Eval judges must not do, through these override layers:
/// `{"domains": […], "catalogs": […], "judges": {"deny": […], "from": …}}`.
pub fn rules(layers: Option<&str>) -> Result<Value, Error> {
    api::catalogs(&overrides(layers)?).map_err(refused)
}

/// What RingFrame says of `host`: its routes, how each is delivered, its
/// limits; and the project's plans, when there is a project.
pub fn profile(project: Option<&Path>, host: &str) -> Result<Value, Error> {
    match project {
        Some(project) => api::profile(&workspace(project)?, host),
        None => api::host_profile(host),
    }
    .map_err(refused)
}

/// What an Eval of this session or item would read if it was opened now.
pub fn review_status(project: &Path, unit: &api::Unit) -> Result<Value, Error> {
    api::review_status(&workspace(project)?, unit).map_err(refused)
}

/// What `host` shows once the command of its route `capability` has entered
/// its mode; none where the command enters none.
pub fn mode_shown(host: &str, capability: &str) -> Option<String> {
    let profile = api::host_profile(host).ok()?;
    let route = profile["capabilities"].as_array()?.iter().find(|c| c["id"] == capability)?;
    let enters = route["prompt_prefix_kind"] == "mode";
    route["prompt_prefix_active"].as_str().filter(|_| enters).map(str::to_string)
}

/// The Rules block an Ask on `host`'s route `capability` for a task of `task`
/// would carry, through these layers: `{"text", "kept"}`, the practices it
/// offers.
pub fn preview(
    project: Option<&Path>,
    layers: Option<&str>,
    (host, capability, task): (&str, &str, &str),
) -> Result<Value, Error> {
    let result = if task == "plan" { "plan" } else { "workspace_change" };
    let classification = api::Classification {
        task: vec![task.into()],
        result: result.into(),
        effects: vec!["read".into(), "write".into()],
    };
    let over = overrides(layers)?;
    let rules = match project {
        Some(project) => api::rules(&workspace(project)?, host, capability, &classification, &over),
        None => api::machine_rules(host, capability, &classification, &over),
    }
    .map_err(refused)?;
    let line = |r: &api::Rule| format!("- {}: {}", r.label, r.text);
    let mut text = vec!["Rules:".to_string()];
    text.extend(rules.practices.iter().map(line));
    if !rules.route.is_empty() {
        text.push("For this route:".into());
        text.extend(rules.route.iter().map(line));
    }
    Ok(serde_json::json!({"text": text.join("\n"), "kept": rules.practices.len()}))
}

/// Whether RingFrame reads these override layers: every catalog listed
/// through them, which refuses what any call reading them would.
pub fn reads_overrides(layers: &str) -> Result<(), Error> {
    rules(Some(layers)).map(|_| ())
}

/// RingFrame's own exit code for "refused by a rule", as its help documents.
const REFUSED_BY_A_RULE: i32 = 2;

/// Set the project up for RingFrame, as a person would with `ringframe init`,
/// and say what it still needs if RingFrame refused. A hook never makes the
/// workspace; Weft does, when the project opens. One that is there already is
/// not asked about again.
pub fn set_up(project: &Path) -> Option<Needs> {
    init_refusal(project).map(|code| Needs::refused(Some(&code)))
}

/// The code RingFrame refused to set the project up with; none once it is.
pub fn init_refusal(project: &Path) -> Option<String> {
    if project.join(".fab7/rf").is_dir() {
        return None;
    }
    let done = api::workspace(project).and_then(|ws| api::init(&ws));
    done.err().map(|e| e.code().to_string())
}

/// What RingFrame makes of one forwarded signal of `harness`'s `session`,
/// which for a prompt says whose submission it is. Weft writes no record
/// itself: RingFrame decides what the fact means.
pub fn observe(
    project: &Path,
    (harness, session): (&str, &str),
    call: &weft_core::signal::Forward,
) -> Result<Value, Error> {
    use weft_core::signal::Forward;
    let ws = workspace(project)?;
    let seen = api::Seen { by: "weft", host: harness, session };
    match call {
        Forward::Prompt { layers } => api::observe_prompt(&ws, &seen, layers, None),
        Forward::Tool { tool, outcome, command } => {
            api::observe_tool(&ws, &seen, tool, outcome, command.as_deref())
        }
    }
    // Only the refusal: nothing a prompt said is logged.
    .map_err(refused)
}

/// The tools RingFrame makes something of for this harness, its profile's
/// `[observe]`, or none when RingFrame cannot say.
pub fn observe_tools(project: &Path, host: &str) -> Option<Value> {
    let v = profile(Some(project), host).ok()?;
    Some(v.get("observe").cloned().unwrap_or(Value::Null))
}

/// Whether this workspace could finish an Ask at all, asked of RingFrame.
///
/// `ask compile` has always refused a workspace with no Git repository or no
/// commit, but it runs at the end. Weft asks first, so Ask is dim with a
/// reason rather than typing an invocation that costs a turn and then fails.
pub fn ask_preflight(project: &Path) -> Result<(), Error> {
    api::preflight(&workspace(project)?).map_err(refused)
}

/// The checks RingFrame still runs for an Eval; none when the project cannot
/// be opened.
pub fn checks_running(project: &Path, eval_id: &str) -> Vec<String> {
    workspace(project).map(|ws| api::eval_checks_running(&ws, eval_id)).unwrap_or_default()
}

/// The workspace at `project`, as RingFrame opens one.
/// The plans this project holds, by path (`plans/<slug>/plan.md`).
pub fn plans(project: &Path) -> Vec<String> {
    let Ok(ws) = workspace(project) else { return Vec::new() };
    let held = ringframe::workspace::plans(&ws);
    held.iter().filter_map(|p| p["path"].as_str().map(str::to_string)).collect()
}

fn workspace(project: &Path) -> Result<api::Workspace, Error> {
    api::workspace(project).map_err(refused)
}

/// A refusal from the crate, said in RingFrame's own words.
fn refused(e: api::Error) -> Error {
    let message = match &e {
        api::Error::Refused { detail, .. } => detail.clone(),
        other => other.to_string(),
    };
    Error::Refused { code: REFUSED_BY_A_RULE, message }
}

/// Who acts through Weft, beyond the person: the worktree it was done in and
/// its branch, when it is on one.
fn actor_detail(project: &Path) -> Vec<(String, String)> {
    let mut detail = vec![("worktree".to_string(), project.to_string_lossy().into_owned())];
    let branch = std::process::Command::new("git")
        .arg("-C")
        .arg(project)
        .args(["symbolic-ref", "--short", "-q", "HEAD"])
        .output();
    if let Some(out) = branch.ok().filter(|o| o.status.success()) {
        let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !name.is_empty() {
            detail.push(("branch".to_string(), name));
        }
    }
    detail
}

/// Open and gather the Eval of the open Asks of the unit of work `ask` is in,
/// and say which it is: RingFrame
/// reads the change with Git and records it as gathered, so no harness has to
/// map it. An Eval already open over the same Asks and the same
/// work is the one to continue, and RingFrame names it.
pub fn eval_open(
    project: &Path,
    ask: &str,
    agents: Option<&Value>,
    over: Option<&str>,
    statements: Vec<Value>,
    progress: &dyn Fn(api::OpenProgress),
) -> Result<String, Error> {
    let ws = workspace(project)?;
    let overrides = overrides(over)?;
    let open = api::EvalOpen {
        ask,
        host: "weft",
        agents: agents.cloned(),
        overrides: &overrides,
        statements,
        actor_detail: actor_detail(project),
    };
    match api::eval_open_with(&ws, open, progress) {
        Ok(opened) => Ok(opened.eval_id),
        Err(api::Error::Refused { code, detail }) if code == "eval.already_open" => detail
            .split_whitespace()
            .next()
            .filter(|w| w.starts_with("evl_"))
            .map(str::to_string)
            .ok_or(Error::Refused { code: REFUSED_BY_A_RULE, message: detail }),
        Err(e) => Err(refused(e)),
    }
}

/// The person's decisions in the project, each stale or not at each
/// repository's HEAD, as its settings list them.
pub fn decisions(project: &Path) -> Result<weft_core::decisions::Decisions, Error> {
    let view = api::knowledge_view(&workspace(project)?, None).map_err(refused)?;
    Ok(weft_core::decisions::of_view(&view))
}

/// What the Eval of the work `ask` is in would read now, as its dialog says
/// it: `{since, when, commits, files, skipped: {generated, vendored, binary,
/// lock}, folder, folder_files, large, until}`, where `until` is the later
/// work the change ends at, `{ask, title, time}`, or null when it reads to now.
pub fn eval_preview(project: &Path, ask: &str) -> Result<Value, Error> {
    let p = api::eval_preview(&workspace(project)?, ask).map_err(refused)?;
    Ok(serde_json::json!({
        "since": p.since,
        "when": p.when,
        "commits": p.commits,
        "files": p.files,
        "skipped": {
            "generated": p.skipped.generated,
            "vendored": p.skipped.vendored,
            "binary": p.skipped.binary,
            "lock": p.skipped.lock,
        },
        "folder": p.folder,
        "folder_files": p.folder_files,
        "large": p.large,
        "until": p.until.map(|u| serde_json::json!({"ask": u.ask, "title": u.title, "time": u.time})),
    }))
}

/// What the work `ask` is in changed in each repository, as its Eval would
/// read it now: `[{repo, files: [{path, status, added, removed}],
/// total_added, total_removed}]`, the workspace's first.
pub fn work_changes(project: &Path, ask: &str) -> Result<Value, Error> {
    let repos = api::work_changes(&workspace(project)?, ask).map_err(refused)?;
    Ok(Value::Array(repos))
}

/// What RingFrame's read check finds that git could be told to skip: the
/// project's findings, and, with `ask`, the findings in the range of that
/// Ask's work. Nothing is written; nothing found outside Git.
pub fn read_check(
    project: &Path,
    ask: Option<&str>,
) -> (Vec<weft_core::skip::Finding>, Vec<weft_core::skip::Finding>) {
    let Ok(ws) = workspace(project) else { return Default::default() };
    let (mut of_project, mut of_work) = (Vec::new(), Vec::new());
    for f in api::read_check(&ws, ask) {
        let finding = weft_core::skip::Finding {
            kind: f.kind.to_string(),
            path: f.path,
            files: f.files,
            bytes: f.bytes,
            commits: f.commits,
            kinds_of_files: f.kinds_of_files,
            fix: f.fix.map(|x| weft_core::skip::Fix { file: x.file, line: x.line }),
            added: false,
        };
        if f.scope == "work" { of_work.push(finding) } else { of_project.push(finding) }
    }
    (of_project, of_work)
}

/// Write a finding's line into its file at the project's root, once.
pub fn add_skip_line(project: &Path, fix: &weft_core::skip::Fix) -> Result<(), Error> {
    let fix = api::Fix { file: fix.file.clone(), line: fix.line.clone() };
    api::apply_fix(&workspace(project)?, &fix).map_err(refused)
}

/// The questions an Eval left for the person, in order, each with where it
/// comes from before this Eval; none while it is open.
pub fn eval_questions(project: &Path, eval_id: &str) -> Result<Vec<Value>, Error> {
    api::eval_questions(&workspace(project)?, eval_id).map_err(refused)
}

/// One ready task of an open Eval for a judge in `harness`, of `role` when
/// given, that reads nothing the judge's session has `read`; or that none is
/// ready, or that the Eval has settled.
pub fn eval_task(
    project: &Path,
    eval_id: &str,
    role: Option<&str>,
    harness: &str,
    read: &[String],
) -> Result<api::EvalStep, Error> {
    api::eval_task_for(&workspace(project)?, eval_id, role, harness, read).map_err(refused)
}

/// Whether a task's answer is in: accepted, or recorded failed.
pub fn eval_task_in(project: &Path, task_id: &str) -> Result<bool, Error> {
    api::eval_task_in(&workspace(project)?, task_id).map_err(refused)
}

/// A judge's session ended without its task's answer: the task goes out again.
pub fn eval_return(project: &Path, task_id: &str) -> Result<(), Error> {
    api::eval_return(&workspace(project)?, task_id).map_err(refused)
}

/// Weft started again without the judges it ran: every task of the Eval
/// still out goes out again.
pub fn eval_return_out(project: &Path, eval_id: &str) -> Result<Vec<String>, Error> {
    api::eval_return_out(&workspace(project)?, eval_id).map_err(refused)
}

/// Stop an Eval: RingFrame hands out nothing more and refuses what its judges
/// still submit.
pub fn eval_void(project: &Path, eval_id: &str, reason: &str) -> Result<(), Error> {
    api::eval_void(&workspace(project)?, eval_id, reason).map_err(refused)
}

pub fn ask_copy(project: &Path, ask_id: &str) -> Result<Vec<u8>, Error> {
    let prompt = api::prompt(&workspace(project)?, ask_id, None).map_err(refused)?;
    Ok(prompt.text.into_bytes())
}

/// Seal the open work as the person decided, on the Eval named, and say
/// the receipt. Nothing is typed into a harness.
pub fn seal(
    project: &Path,
    disposition: &str,
    (eval_id, reason, answers): (Option<&str>, Option<&str>, Option<&[weft_core::ask::SealAnswer]>),
    progress: &dyn Fn(api::SealProgress),
) -> Result<Value, Error> {
    let answers = answers.map(|a| serde_json::json!({ "answers": a }));
    let actor_detail = actor_detail(project);
    let req = api::SealCreate { disposition, eval_id, reason, note: None, answers, actor_detail };
    let sealed =
        api::seal_create_with(&workspace(project)?, req, progress).map_err(|e| match e {
            api::Error::SealRefused(codes) => {
                Error::Refused { code: REFUSED_BY_A_RULE, message: codes.join(", ") }
            }
            other => refused(other),
        })?;
    Ok(sealed.receipt)
}

/// Everything RingFrame says about a receipt when it re-verifies it.
pub fn seal_checked(
    project: &Path,
    seal_id: &str,
    progress: &dyn Fn(api::SealProgress),
) -> Result<Value, Error> {
    Ok(api::seal_check_with(&workspace(project)?, seal_id, progress).map_err(refused)?.report)
}

/// What the record holds of the person's last Seal over any of some Asks,
/// and of the Eval it records, else the last Eval over them: the record's
/// own words, never judged here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SealEvidence {
    pub disposition: String,
    pub reason: Option<String>,
    pub note: Option<String>,
    /// Each answer the person gave to the Eval's questions: the behaviour
    /// asked about, and the answer, or their words.
    pub answers: Vec<(String, String)>,
    /// Each fault the Eval found, by its reason; None when no Eval read them.
    pub findings: Option<Vec<String>>,
    /// How many of its readings the Eval could not settle.
    pub not_settled: usize,
}

/// The evidence of the last Seal over any of `asks`; None when no Seal on
/// the record names one of them, or the record cannot be read.
pub fn seal_evidence(project: &Path, asks: &[String]) -> Option<SealEvidence> {
    let ws = workspace(project).ok()?;
    let events = api::events(&ws).ok()?;
    let text = |v: &Value| v.as_str().filter(|s| !s.trim().is_empty()).map(str::to_string);
    let names_one = |e: &Value| {
        let links = e["links"].as_array().into_iter().flatten();
        links.filter(|l| l["rel"] == "seals").any(|l| asks.iter().any(|a| l["id"] == a.as_str()))
    };
    let seal = events.iter().rev().find(|e| e["type"] == "seal.created" && names_one(e))?;
    let data = &seal["data"];
    let answers = data["decisions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| {
            let answer = match d["answer"].as_str() {
                Some("words") => text(&d["words"]).unwrap_or_default(),
                other => other.unwrap_or("not_sure").replace('_', " "),
            };
            (text(&d["behaviour"]).unwrap_or_default(), answer)
        })
        .collect();
    let voided: Vec<&Value> =
        events.iter().filter(|e| e["type"] == "eval.voided").map(|e| &e["id"]).collect();
    let covers = |e: &Value| {
        let basis = e["data"]["basis"]["asks"].as_array().into_iter().flatten();
        basis.into_iter().any(|b| asks.iter().any(|a| b == a.as_str()))
    };
    let eval = text(&data["eval"]["eval_id"]).or_else(|| {
        let last = events
            .iter()
            .rev()
            .find(|e| e["type"] == "eval.completed" && covers(e) && !voided.contains(&&e["id"]))?;
        text(&last["id"])
    });
    let record = eval.and_then(|id| api::eval_record(&ws, &id).ok().flatten());
    let report = record.as_ref().map(|r| &r["report"]);
    let findings = report.map(|r| {
        let faults = r["faults"].as_array().into_iter().flatten();
        faults.filter_map(|f| text(&f["reason"])).collect()
    });
    let not_settled = report.and_then(|r| r["cannot_settle"].as_array()).map_or(0, Vec::len);
    Some(SealEvidence {
        disposition: text(&data["disposition"]).unwrap_or_default(),
        reason: text(&data["reason"]),
        note: text(&data["note"]),
        answers,
        findings,
        not_settled,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Weft names the worktree an Eval or Seal is made in, and its branch
    /// when it is on one.
    #[test]
    fn the_actor_detail_names_the_worktree_and_its_branch() {
        let dir = folder("actor-detail", true);
        let detail = actor_detail(&dir);
        assert_eq!(detail[0], ("worktree".to_string(), dir.to_string_lossy().into_owned()));
        assert_eq!(detail.len(), 2, "{detail:?}");
        assert_eq!(detail[1].0, "branch");
        let bare = folder("actor-detail-bare", false);
        assert_eq!(actor_detail(&bare).len(), 1, "no branch outside Git");
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(bare);
    }

    /// A scratch folder, with Git and one commit when `git` says so.
    pub(crate) fn folder(name: &str, git: bool) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("weft-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let run = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .arg("-C")
                .arg(&dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .status()
                .unwrap();
            assert!(ok.success(), "git {args:?}");
        };
        if git {
            run(&["init", "-q"]);
            run(&["commit", "-q", "--allow-empty", "-m", "init"]);
        }
        dir
    }

    #[test]
    fn setting_a_project_up_says_what_ringframe_refused_with() {
        let bare = folder("set-up-bare", false);
        assert_eq!(set_up(&bare), Some(Needs::refused(Some("workspace.no_git"))));
        assert!(!bare.join(".fab7/rf").exists(), "nothing made where it refused");
        let repo = folder("set-up-repo", true);
        assert_eq!(set_up(&repo), None, "set up");
        assert!(repo.join(".fab7/rf").is_dir());
        assert_eq!(set_up(&repo), None, "a workspace that is there stays");
        for dir in [bare, repo] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// RingFrame's test configuration, installed in a home of this test's own:
    /// nextest runs each test in a process of its own.
    pub(crate) fn fixture_home() {
        let home = std::env::temp_dir().join(format!("weft-rf-home-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        // SAFETY: this test's process reads HOME on this thread only.
        unsafe { std::env::set_var("HOME", &home) };
        let config =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../ringframe/tests/fixtures/config");
        ringframe::workspace::install_config(Some(&config)).unwrap();
    }

    #[test]
    fn a_mode_is_named_only_where_the_profile_says_the_command_enters_one() {
        fixture_home();
        assert_eq!(mode_shown("codex", "native_plan").as_deref(), Some("Plan mode"));
        assert_eq!(mode_shown("codex", "native_goal"), None);
        assert_eq!(mode_shown("claude-code", "native_plan"), None);
        assert_eq!(mode_shown("nobody", "native_plan"), None);
    }

    #[test]
    fn the_profile_and_the_rules_are_read_through_the_crate() {
        fixture_home();
        let repo = folder("profile", true);
        assert_eq!(profile(Some(&repo), "codex").unwrap()["title"], "Codex");
        let observe = observe_tools(&repo, "claude-code").expect("claude-code's [observe]");
        assert!(observe.get("shell_tool").is_some(), "{observe}");
        let listed = rules(None).unwrap();
        assert!(listed["catalogs"].as_array().is_some_and(|c| !c.is_empty()), "{listed}");
        assert!(matches!(reads_overrides("not json"), Err(Error::Refused { code: 2, .. })));
        let _ = std::fs::remove_dir_all(repo);
    }

    /// The Ask sheet: the profile's routes, direct the default; the plan
    /// the words name; and the rules for the route and task.
    /// An Ask of these words on an earlier Weft's record, by its id.
    pub(crate) fn asked(repo: &Path, words: &str) -> String {
        let request = api::Compile {
            source: words,
            harness: api::Harness { name: "claude-code", version: None, session_ref: None },
            capability: "native_direct",
            classification: api::Classification {
                task: vec!["implement".into()],
                result: "workspace_change".into(),
                effects: vec!["read".into(), "write".into()],
            },
            plan: None,
            practices: Vec::new(),
            offered: Vec::new(),
            classified_by: api::Chooser::Person,
            selected_by: api::Chooser::Person,
            links: Vec::new(),
            overrides: &Overrides::default(),
            via: "weft",
            actor: None,
            confirmed_by_person: false,
            weave: None,
        };
        api::compile(&workspace(repo).unwrap(), request).unwrap().ask_id
    }

    /// A Seal from Weft is RingFrame's record: its receipt carries the
    /// disposition and the reason the person picked, and a reason that is
    /// not one of the disposition's is refused.
    #[test]
    fn a_seal_carries_its_disposition_and_reason() {
        fixture_home();
        let repo = folder("seal", true);
        assert_eq!(set_up(&repo), None);
        let words = "Fix the login bug.";
        asked(&repo, words);
        let wrong = seal(&repo, "rejected", (None, Some("finish_later"), None), &|_| {});
        assert!(
            matches!(&wrong, Err(Error::Refused { message, .. }) if message.contains("finish_later")),
            "{wrong:?}"
        );
        let receipt =
            seal(&repo, "rejected", (None, Some("not_what_i_asked"), None), &|_| {}).unwrap();
        assert_eq!(
            (&receipt["disposition"], &receipt["reason"]),
            (&Value::from("rejected"), &Value::from("not_what_i_asked"))
        );
        let _ = std::fs::remove_dir_all(repo);
    }

    /// An Eval Weft opens completes with no coordinator skill: each task is
    /// taken through the crate one at a time, answered in a file and
    /// submitted with it, until the Eval settles.
    #[test]
    fn an_eval_weft_opens_completes_task_by_task_through_the_crate() {
        fixture_home();
        let repo = folder("eval-tasks", true);
        assert_eq!(set_up(&repo), None);
        let words = "Add the uptime export to src/uptime.js with a test.";
        let ask = asked(&repo, words);
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(
            repo.join("src/uptime.js"),
            "export const uptime = () => process.uptime();\n",
        )
        .unwrap();
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .status()
                .unwrap();
            assert!(ok.success(), "git {args:?}");
        };
        git(&["add", "src"]);
        git(&["commit", "-q", "-m", "work"]);
        let eval_id = eval_open(&repo, &ask, None, None, Vec::new(), &|_| {}).unwrap();
        let ws = workspace(&repo).unwrap();
        let mut kinds = std::collections::BTreeSet::new();
        for _ in 0..20 {
            match api::eval_task(&ws, &eval_id, None).unwrap() {
                api::EvalStep::Settled { report } => {
                    assert!(report.is_object(), "{report}");
                    assert!(kinds.contains("requirements") && kinds.contains("read"), "{kinds:?}");
                    assert!(
                        kinds.contains("question"),
                        "an unsettled requirement is asked: {kinds:?}"
                    );
                    let questions = eval_questions(&repo, &eval_id).unwrap();
                    assert_eq!(questions[0]["ask"], "what_did_you_mean", "{questions:?}");
                    // The person's answer reaches the Seal as a decision.
                    let said = weft_core::ask::SealAnswer {
                        question: "q1".into(),
                        answer: "words".into(),
                        words: Some("only the server's uptime".into()),
                        ms: Some(3000),
                    };
                    let receipt =
                        seal(&repo, "accepted", (Some(&eval_id), None, Some(&[said])), &|_| {})
                            .unwrap();
                    let d = &receipt["decisions"][0];
                    assert_eq!(
                        (&d["answer"], &d["words"]),
                        (&Value::from("words"), &Value::from("only the server's uptime"))
                    );
                    assert_eq!(d["ms"], 3000);
                    let _ = std::fs::remove_dir_all(repo);
                    return;
                }
                api::EvalStep::Waiting { .. } => panic!("nothing is out, so a task is ready"),
                api::EvalStep::Task(t) => {
                    kinds.insert(t.kind.clone());
                    let file = t.brief.to_string_lossy().replace(".brief.md", ".json");
                    let file: Value =
                        serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
                    std::fs::write(&t.answer, answer(&t.kind, &file).to_string()).unwrap();
                    let said = api::eval_submit(&ws, &t.task_id, &t.answer).unwrap();
                    assert_eq!(said.outcome, api::Outcome::Accepted, "{:?}", said.errors);
                }
            }
        }
        panic!("the Eval did not settle");
    }

    /// A reader's answer to a task file: the requirements quoting the Ask's
    /// words; every unit serving the first requirement; every requirement
    /// unknown, with what would settle it.
    /// A question reader's answer, from its brief: each item in a question
    /// of its own, of the first kind it allows; a `what_did_you_mean` quotes
    /// the start of the first Ask.
    pub(crate) fn questions_for(brief: &str) -> Value {
        let words: String = brief
            .split("## The requests\n\n=== ")
            .nth(1)
            .and_then(|r| r.lines().nth(1))
            .unwrap_or_default()
            .chars()
            .take(20)
            .collect();
        let questions: Vec<Value> = brief
            .lines()
            .filter_map(|l| l.strip_prefix("### `"))
            .filter_map(|l| {
                let (key, rest) = l.split_once("` (allows ")?;
                Some((key.to_string(), rest.trim_end_matches(')').split(", ").next()?.to_string()))
            })
            .enumerate()
            .map(|(n, (key, kind))| {
                let mut q = serde_json::json!({"ask": kind, "items": [key],
                    "behaviour": format!("Behaviour number {n} changed."),
                    "why": format!("Reason number {n} for asking.")});
                if kind == "what_did_you_mean" {
                    q["quote"] = serde_json::json!(words);
                    q["readings"] = serde_json::json!(["one way", "another way"]);
                }
                q
            })
            .collect();
        serde_json::json!({"questions": questions})
    }

    fn answer(kind: &str, file: &Value) -> Value {
        let list = |key: &str| file[key].as_array().cloned().unwrap_or_default();
        if kind == "question" {
            let out = file["output"].as_str().unwrap_or_default();
            let brief = out.replace("/out/", "/tasks/").replace(".json", ".brief.md");
            return questions_for(&std::fs::read_to_string(brief).unwrap());
        }
        if kind == "requirements" {
            return serde_json::json!({"requirements": list("asks").iter().map(|a| {
                serde_json::json!({"ask": a["id"], "kind": "local", "text": "the uptime export",
                                   "quote": a["text"].as_str().unwrap().trim()})
            }).collect::<Vec<_>>()});
        }
        let items: Vec<String> =
            list("items").iter().filter_map(|i| i.as_str().map(str::to_string)).collect();
        let of = |q: &str| -> Vec<String> {
            items.iter().filter_map(|i| i.strip_prefix(q).map(str::to_string)).collect()
        };
        let (units, reqs) = (of("w|"), of("r|"));
        serde_json::json!({
            "windows": units.iter().map(|w| serde_json::json!({
                "id": w, "answer": "serves", "serves": [reqs[0]]})).collect::<Vec<_>>(),
            "requirements": reqs.iter().map(|r| serde_json::json!({
                "id": r, "vote": "unknown", "reason": format!("{r} is not shown either way"),
                "missing": format!("a test showing {r}")})).collect::<Vec<_>>(),
        })
    }

    /// The reasons Weft offers are RingFrame's, each with its words.
    #[test]
    fn the_seal_reasons_offered_are_ringframes() {
        for d in weft_core::tree::DISPOSITIONS {
            assert_eq!(weft_core::tree::reasons(d), ringframe::seal::reasons(d), "{d}");
            for r in weft_core::tree::reasons(d) {
                let key = format!("seal.r.{r}");
                assert!(weft_core::words::WORDS.iter().any(|(k, _)| *k == key), "{key}");
            }
        }
    }

    /// Preflight, Eval open, the prompt and a Seal check are the crate's calls:
    /// they take no outside world, so they run no program, `ringframe` least
    /// of all.
    #[test]
    fn the_crates_calls_run_no_program() {
        let dir = std::env::temp_dir().join(format!("weft-rf-api-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let no_git = ask_preflight(&dir);
        assert!(matches!(&no_git, Err(Error::Refused { code: 2, .. })), "{no_git:?}");
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .arg("-C")
                .arg(&dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .status()
                .unwrap();
            assert!(ok.success(), "git {args:?}");
        };
        git(&["init", "-q"]);
        git(&["commit", "-q", "--allow-empty", "-m", "init"]);
        std::fs::create_dir_all(dir.join(".fab7/rf")).unwrap();
        assert_eq!(ask_preflight(&dir), Ok(()));
        let refused = |r: Result<_, Error>| matches!(r, Err(Error::Refused { code: 2, .. }));
        assert!(refused(ask_copy(&dir, "ask_none").map(|_| ())));
        assert!(refused(eval_open(&dir, "ask_none", None, None, Vec::new(), &|_| {}).map(|_| ())));
        let checked = seal_checked(&dir, "sel_none", &|_| {}).unwrap();
        assert_eq!(checked["codes"], serde_json::json!(["seal.receipt_missing"]));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
