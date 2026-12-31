//! Fixtures the tests share.

use std::path::Path;
use std::process::Command;

pub(crate) use tempfile::TempDir;

pub(crate) fn tmp_dir() -> TempDir {
    tempfile::tempdir().expect("a temporary directory")
}

pub(crate) fn run(argv: &[&str]) {
    let out = Command::new(argv[0]).args(&argv[1..]).output().expect(argv[0]);
    assert!(out.status.success(), "{argv:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// A fresh Git worktree root to act as a consumer workspace.
pub(crate) fn repo() -> TempDir {
    let dir = tmp_dir();
    let root = dir.path().to_string_lossy().to_string();
    run(&["git", "init", "-q", &root]);
    std::fs::write(dir.path().join("README.md"), "fixture\n").unwrap();
    run(&["git", "-C", &root, "add", "-A"]);
    run(&[
        "git",
        "-C",
        &root,
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-qm",
        "init",
    ]);
    dir
}

/// The workspace for a fixture repository, with `.fab7/rf/` already made.
pub(crate) fn ws_for(path: &Path) -> crate::workspace::Workspace {
    let ws = crate::workspace::resolve(Some(path), None).expect("resolve");
    ws.ensure().expect("ensure");
    ws
}

/// `HOME` is one value per process, and Rust runs tests in parallel threads.
/// Everything that reads the config home takes this lock, so the tests that
/// need their own configuration cannot see each other's.
static CONFIG_HOME: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) fn fixture_config() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/config")
}

/// A real config home, installed from the fixture bundle. The package ships no
/// configuration; this stands in for a synced one.
pub(crate) fn with_config_home<T>(body: impl FnOnce(&Path) -> T) -> T {
    let guard = CONFIG_HOME.lock().unwrap_or_else(|e| e.into_inner());
    let home = tmp_dir();
    let was = std::env::var_os("HOME");
    // SAFETY: every reader of HOME in these tests holds the lock above.
    unsafe { std::env::set_var("HOME", home.path()) };
    let installed = crate::workspace::install_config(Some(&fixture_config()));
    let out = installed
        .map_err(|e| format!("installing the fixture configuration: {e}"))
        .map(|_| body(home.path()));
    // SAFETY: as above.
    unsafe {
        match was {
            Some(v) => std::env::set_var("HOME", v),
            None => std::env::remove_var("HOME"),
        }
    }
    drop(guard);
    out.unwrap()
}

// ---- Eval and Seal fixtures -------------------------------------------------
//
// Shared here so both modules' tests can reach them.

use serde_json::{Value, json};

use crate::workspace::Workspace;

pub(crate) fn head(root: &Path) -> String {
    let out = Command::new("git").arg("-C").arg(root).args(["rev-parse", "HEAD"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Write files (a `None` body deletes) and commit them.
pub(crate) fn commit(root: &Path, files: &[(&str, Option<&str>)], message: &str) -> String {
    for (name, body) in files {
        let p = root.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        match body {
            None => std::fs::remove_file(&p).unwrap(),
            Some(text) => std::fs::write(&p, text).unwrap(),
        }
    }
    let root = root.to_string_lossy().to_string();
    run(&["git", "-C", &root, "add", "-A"]);
    run(&[
        "git",
        "-C",
        &root,
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-qm",
        message,
    ]);
    head(Path::new(&root))
}

/// An Ask as releases before 0.9 left one on record, confirmed: its words, its
/// prompt and its two events. Nothing in RingFrame makes one any more.
pub(crate) fn recorded_ask(ws: &Workspace, id: &str, words: &str, links: &[Value]) {
    let kept = |role: &str, file: &str| {
        crate::store::publish(ws, &format!("asks/{id}/{file}"), words.as_bytes(), role).unwrap()
    };
    let person = json!({"kind": "human", "id": "local-user", "authority": "interactive"});
    let event = |kind: &str, data: Value, links: &[Value]| {
        json!({"schema": crate::store::SCHEMA, "event_id": crate::ids::new_id("evt"),
               "type": kind, "time": crate::sessions::now(), "id": id, "actor": person,
               "links": links, "data": data})
    };
    let data = json!({
        "title": crate::ask::requested_title(words.as_bytes()),
        "classification": {"task": ["plan"], "result": "plan", "effects": ["read"]},
        "selected_capability": "native_plan", "route_explanation": null,
        "host": {"name": "claude-code", "version": "2.1.260", "session_ref": "s1",
                 "surface": "weft", "workspace": ws.describe(), "profile_id": "claude-code",
                 "profile_sha256": crate::profiles::sha256("claude-code").unwrap()},
        "source": kept("source_intent", "source.txt"),
        "prompt": kept("generated_prompt", "prompt.txt"),
        "source_verified": "exact", "limitations": [], "delivery_mode": "native_dispatch",
        "compiler": {"source": "verbatim"}, "base_commit": head(&ws.root),
    });
    let confirmation =
        json!({"confirmation": {"by": "person", "via": "weft", "observed_by": "weft"}});
    for e in [event("ask.compiled", data, links), event("ask.confirmed", confirmation, &[])] {
        crate::schema::validate_event(&e).unwrap();
        crate::store::append(ws, &e).unwrap();
    }
}

/// Every file under a folder, with its bytes.
pub(crate) fn files_under(dir: &Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(files_under(&path));
        } else {
            out.insert(path.clone(), std::fs::read(&path).unwrap());
        }
    }
    out
}

/// A config home, a repository, and a workspace: what every Eval test needs.
pub(crate) fn eval_bench<T>(body: impl FnOnce(&Workspace) -> T) -> T {
    with_config_home(|_| {
        let repo = repo();
        let ws = ws_for(repo.path());
        body(&ws)
    })
}

/// An Eval's tasks answered one at a time until it settles: `fine`, by
/// `answer_task`; otherwise every window is unexplained and every requirement
/// not met. Returns the record.
pub(crate) fn settled(ws: &Workspace, eval_id: &str, fine: bool) -> Value {
    for _ in 0..40 {
        let got = crate::tasks::take(ws, eval_id, None).unwrap();
        if got["state"] == "done" {
            return crate::evaluate::load_record(ws, eval_id).unwrap().unwrap();
        }
        let task = got["task"]["task_id"].as_str().expect("a task").to_string();
        if fine {
            answer_task(ws, &task);
        } else {
            answer_task_wrong(ws, &task);
        }
        let (code, out) = crate::tasks::submit(ws, &task).unwrap();
        assert_eq!(code, 0, "{out}");
    }
    panic!("the Eval did not settle");
}

/// The task file and brief RingFrame wrote for a task.
pub(crate) fn task_parts(ws: &Workspace, task_id: &str) -> (Value, String) {
    let eval_id = task_id.split_once('~').expect("a task id").0;
    let dir = ws.rf_dir().join("tmp").join(format!("eval-{eval_id}"));
    let read = |p: &Path| std::fs::read_to_string(p).unwrap();
    let file: Value =
        serde_json::from_str(&read(&dir.join(format!("tasks/{task_id}.json")))).unwrap();
    let brief = read(&dir.join(format!("tasks/{task_id}.brief.md")));
    (file, brief)
}

/// The items a task asks about, by kind: units, then requirements.
fn items_of(file: &Value) -> (Vec<String>, Vec<String>) {
    let items: Vec<String> = file["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| i.as_str().map(str::to_string))
        .collect();
    let of = |q: &str| -> Vec<String> {
        items.iter().filter_map(|i| i.strip_prefix(q).map(str::to_string)).collect()
    };
    (of("w|"), of("r|"))
}

/// A question reader's answer: each item in a question of its own, of the
/// first kind it allows, worded plainly; a `what_did_you_mean` quotes the
/// start of the first message.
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
            let kind = rest.trim_end_matches(')').split(", ").next()?.to_string();
            Some((key.to_string(), kind))
        })
        .enumerate()
        .map(|(n, (key, kind))| {
            let mut q = json!({"kind": kind, "behaviour": format!("Behaviour number {n} changed."),
                               "why": format!("Reason number {n} for asking."), "items": [key]});
            if kind == "what_did_you_mean" {
                q["quote"] = json!(words);
                q["readings"] = json!(["one way", "another way"]);
            }
            q
        })
        .collect();
    json!({"questions": questions})
}

/// What a reader says of each earlier finding a brief lists.
fn earlier_answers(brief: &str, now: &str, citations: &Value) -> Vec<Value> {
    let ids = brief.lines().filter_map(|l| Some(l.strip_prefix("- `F")?.split_once('`')?.0));
    ids.map(|n| {
        json!({"id": format!("F{n}"), "now": now, "reason": format!("F{n} is {now}"),
               "citations": citations})
    })
    .collect()
}

/// A reader that finds nothing done: every unit unexplained, quoting its
/// first added line, and every requirement not met.
pub(crate) fn answer_task_wrong(ws: &Workspace, task_id: &str) {
    let (file, brief) = task_parts(ws, task_id);
    let doc = if file["kind"] == "question" {
        questions_for(&brief)
    } else if file["kind"] == "requirements" {
        listed_requirements(&file)
    } else {
        let (units, reqs) = items_of(&file);
        let quotable = units.iter().find(|w| quote_in(&brief, w).is_some()).cloned();
        json!({
            "windows": units.iter().map(|id| match quote_in(&brief, id) {
                Some(quote) => json!({"id": id, "answer": "unexplained", "quote": quote,
                                      "reason": format!("adds what no request asks for ({id})")}),
                // Nothing to quote: it goes with a unit that has.
                None => json!({"id": id, "answer": "follows_from",
                               "source": quotable.clone().unwrap_or_else(|| id.clone())}),
            }).collect::<Vec<_>>(),
            "requirements": reqs.iter().map(|r| json!({
                "id": r, "vote": "not_met", "reason": format!("{r} is not done"),
                "missing": "a change that does it"})).collect::<Vec<_>>(),
            "findings": earlier_answers(&brief, "still_open", &json!([])),
        })
    };
    std::fs::write(file["output"].as_str().unwrap(), doc.to_string()).unwrap();
}

/// A reader that finds everything done: every unit serves every
/// requirement, and every requirement is met, citing the first unit it can
/// quote. Written where RingFrame said the answer goes.
pub(crate) fn answer_task(ws: &Workspace, task_id: &str) {
    let (file, brief) = task_parts(ws, task_id);
    let doc = if file["kind"] == "question" {
        questions_for(&brief)
    } else if file["kind"] == "requirements" {
        listed_requirements(&file)
    } else {
        let all = all_requirements(&brief);
        let (units, reqs) = items_of(&file);
        let cited =
            all_units(&brief).into_iter().find_map(|w| quote_in(&brief, &w).map(|q| (w, q)));
        // With nothing asked of the change, no unit serves a request.
        let unit = |w: &String| match (all.is_empty(), quote_in(&brief, w)) {
            (false, _) => json!({"id": w, "answer": "serves", "serves": all}),
            (true, Some(quote)) => json!({"id": w, "answer": "unexplained", "quote": quote,
                                          "reason": format!("no request asks for {w}")}),
            (true, None) => json!({"id": w, "answer": "follows_from",
                                   "source": cited.as_ref().map_or(w.clone(), |c| c.0.clone())}),
        };
        let findings = match &cited {
            Some((w, quote)) => {
                earlier_answers(&brief, "settled", &json!([{"window": w, "quote": quote}]))
            }
            None => earlier_answers(&brief, "cant_tell", &json!([])),
        };
        json!({
            "findings": findings,
            "windows": units.iter().map(unit).collect::<Vec<_>>(),
            "requirements": reqs.iter().map(|r| match &cited {
                Some((w, quote)) => json!({"id": r, "vote": "met",
                    "reason": format!("{r} is done"), "citations": [{"window": w, "quote": quote}]}),
                None => json!({"id": r, "vote": "unknown", "reason": format!("nothing shows {r}"),
                               "missing": "a change that shows it"}),
            }).collect::<Vec<_>>(),
        })
    };
    std::fs::write(file["output"].as_str().unwrap(), doc.to_string()).unwrap();
}

/// Every requirement id a brief lists.
fn all_requirements(brief: &str) -> Vec<String> {
    brief
        .split("## The requirements\n")
        .nth(1)
        .unwrap_or_default()
        .lines()
        .take_while(|l| !l.starts_with("## "))
        .filter_map(|l| l.strip_prefix("- `")?.split('`').next().map(str::to_string))
        .collect()
}

/// Every asked unit id in a brief's change.
fn all_units(brief: &str) -> Vec<String> {
    brief
        .lines()
        .filter_map(|l| l.strip_prefix("=== w_")?.split(' ').next().map(|id| format!("w_{id}")))
        .collect()
}

/// A requirements task's answer: one requirement for the thread it lists,
/// quoting the person's words.
fn listed_requirements(file: &Value) -> Value {
    let asks = file["asks"].as_array().cloned().unwrap_or_default();
    json!({"requirements": asks.iter().map(|a| {
        let words: String = a["text"].as_str().unwrap_or_default().trim().chars().take(300).collect();
        json!({"kind": "local", "text": format!("what {} asked for", a["id"]),
               "quote": words})
    }).collect::<Vec<_>>()})
}

/// The first added line of a window long enough to quote.
fn quote_in(windows: &str, w: &str) -> Option<String> {
    let head = format!("=== {w} ");
    windows
        .lines()
        .skip_while(|l| !l.starts_with(&head))
        .skip(1)
        .take_while(|l| !l.starts_with("=== "))
        .find(|l| l.starts_with('+') && l.len() > 8)
        .map(|l| l[1..].chars().take(24).collect())
}

// ---- units of work -----------------------------------------------------------

use crate::unit::{Kind, Said, Start, Unit};

/// A session with nothing in it yet.
pub(crate) fn session(id: &str) -> Unit {
    Unit {
        kind: Kind::Session,
        id: id.into(),
        harness_sessions: Vec::new(),
        start: Start::default(),
        cutoff: "2026-12-20T10:00:00.000Z".into(),
        messages: Vec::new(),
        replies: Vec::new(),
        files: Vec::new(),
        unattributed: Vec::new(),
        checks: Vec::new(),
        gaps: Vec::new(),
    }
}

/// The person's message.
pub(crate) fn message(text: &str) -> Said {
    Said { at: "2026-12-20T09:00:00.000Z".into(), by: "person".into(), text: text.into() }
}

/// An agent's reply.
pub(crate) fn reply(text: &str) -> Said {
    Said { at: "2026-12-20T09:30:00.000Z".into(), by: "claude-code".into(), text: text.into() }
}

/// A unit's own file, no other session's.
pub(crate) fn own(path: &str) -> crate::unit::OwnFile {
    crate::unit::OwnFile { path: path.into(), shared: false }
}

/// A session that began at the project's commit and was asked `words`.
pub(crate) fn asked(ws: &Workspace, id: &str, words: &str) -> Unit {
    let mut unit = session(id);
    unit.start.commit = Some(head(&ws.root));
    unit.messages = vec![message(words)];
    unit
}

/// The unit writes these files and commits them. Returns the commit.
pub(crate) fn works(ws: &Workspace, unit: &mut Unit, files: &[(&str, &str)]) -> String {
    let changed: Vec<(&str, Option<&str>)> = files.iter().map(|(p, t)| (*p, Some(*t))).collect();
    unit.files.extend(files.iter().map(|(path, _)| own(path)));
    commit(&ws.root, &changed, "work")
}

/// A session asked for something its change does, and the change: `src/`,
/// `tests/` and `docs/`.
pub(crate) fn a_sessions_work(ws: &Workspace) -> Unit {
    let mut unit = asked(ws, "s1", "Add the uptime export to src/uptime.js with a test.");
    unit.replies = vec![reply("Added uptime and its test.")];
    works(
        ws,
        &mut unit,
        &[
            ("src/uptime.js", "export const uptime = () => 1;\n"),
            ("tests/uptime.test.js", "test('uptime', () => uptime());\n"),
            ("docs/notes.md", "The server reports its uptime.\n"),
        ],
    );
    unit
}

/// Seal the Eval at its own revision as the person, answering its questions.
pub(crate) fn seal_with(
    ws: &Workspace,
    eval_id: &str,
    disposition: &str,
    answers: Option<Value>,
) -> Result<Value, crate::api::Error> {
    let brief = crate::evaluate::load_brief(ws, eval_id)?;
    let req = crate::api::ReviewSeal {
        eval_id,
        revision: brief["unit"]["revision"].as_str().unwrap_or_default(),
        disposition,
        reason: None,
        note: None,
        answers,
        actor_detail: Vec::new(),
    };
    Ok(crate::api::review_seal(ws, req)?.receipt)
}

/// Open an Eval of the unit as the person, or the code it is refused with.
pub(crate) fn try_review(ws: &Workspace, unit: &Unit, request: &str) -> Result<String, String> {
    try_review_with(ws, unit, request, None, &crate::config::Overrides::default())
}

/// As `try_review`, with the reader of each role and what the readers must not
/// do.
pub(crate) fn try_review_with(
    ws: &Workspace,
    unit: &Unit,
    request: &str,
    agents: Option<Value>,
    overrides: &crate::config::Overrides,
) -> Result<String, String> {
    let req = crate::api::ReviewOpen {
        unit,
        request: crate::api::Request::Person(request),
        agents,
        overrides,
        actor_detail: Vec::new(),
    };
    crate::api::review_open(ws, req, &|_| {}).map(|r| r.eval_id).map_err(|e| e.code().to_string())
}

/// Open an Eval of the unit, as a request of its own.
pub(crate) fn review(ws: &Workspace, unit: &Unit) -> String {
    try_review(ws, unit, &crate::ids::new_id("req")).unwrap()
}

/// What an Eval reads as changed: each file, with its diff.
pub(crate) fn change_of(
    ws: &Workspace,
    eval_id: &str,
) -> std::collections::BTreeMap<String, String> {
    let read = |name: &str| -> Value {
        let path = ws.rf_dir().join(format!("evals/{eval_id}/{name}.json"));
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    };
    let (evidence, windows) = (read("evidence"), read("windows"));
    let mut out = std::collections::BTreeMap::<String, String>::new();
    for w in evidence["windows"].as_array().unwrap() {
        let text = windows["windows"][w["id"].as_str().unwrap()].as_str().unwrap();
        out.entry(w["path"].as_str().unwrap().into()).or_default().push_str(text);
    }
    out
}

/// The change between two commits as an Eval keeps it: each changed file, at
/// the start and after, in a folder inside the repository's own `.git`.
pub(crate) fn kept_between(root: &Path, from: &str, to: &str) -> crate::evidence::Repo {
    let git = |args: &[&str]| crate::evaluate::git_bytes(root, args, &[0]);
    let kept = root.join(".git").join(format!("kept-{from}-{to}"));
    let changed = git(&["diff", "--no-renames", "--name-only", "-z", from, to]).unwrap();
    for (side, at) in [("a", from), ("b", to)] {
        std::fs::create_dir_all(kept.join(side)).unwrap();
        for path in String::from_utf8(changed.clone()).unwrap().split_terminator('\0') {
            let Ok(bytes) = git(&["cat-file", "blob", &format!("{at}:{path}")]) else { continue };
            let file = kept.join(side).join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, bytes).unwrap();
        }
    }
    crate::evidence::Repo { name: ".".into(), root: root.to_path_buf(), anchor: from.into(), kept }
}
