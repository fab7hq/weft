//! `ringframe` command line.
//!
//! Fetch commands accept `--minimal` for conversation context or `--json` for
//! complete observation. Actions return a concise result by default and accept
//! neither flag. Output choices never change stored records.
//!
//! Exit codes: 0 ok, 1 usage, 2 refused by a rule, 3 needs input, 4 internal.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::api::ACTOR_DETAILS;
use crate::ask::{AskError, NeedsInput};
use crate::seal::SealError;
use crate::workspace::Workspace;
use crate::{VERSION, ask, evaluate, output, seal, store, workspace};

/// What one invocation produced. The tests drive this directly, so nothing
/// here touches the real streams.
pub struct Run {
    pub code: i32,
    pub out: String,
    pub err: String,
}

/// A usage error: exit 1, a message on stderr, nothing on stdout.
struct Usage(String);

impl Usage {
    fn new(message: impl std::fmt::Display) -> Self {
        Usage(format!("ringframe: error: {message}"))
    }
}

/// The flags one command accepts.
struct Spec {
    /// Flags taking one value.
    values: &'static [&'static str],
    bools: &'static [&'static str],
    required: &'static [&'static str],
    /// Whether `--json` and `--minimal` are accepted.
    fetch: bool,
    /// Flags that may be given more than once.
    repeated: &'static [&'static str],
}

const NONE: &[&str] = &[];

fn spec(cmd: &str, sub: Option<&str>) -> Option<Spec> {
    let s = |values, bools, required, fetch, repeated| {
        Some(Spec { values, bools, required, fetch, repeated })
    };
    match (cmd, sub) {
        ("init", None) => s(&["--from"], &["--global"], NONE, false, NONE),
        ("sync", None) => s(&["--from"], &["--check"], NONE, false, NONE),
        ("ask", Some("list")) => s(NONE, NONE, NONE, true, NONE),
        ("eval", Some("open")) => s(
            &[
                "--ask",
                "--anchor",
                "--subject-kind",
                "--subject-ref",
                "--agents",
                "--override",
                "--repo",
                "--host",
            ],
            NONE,
            NONE,
            false,
            &["--repo"],
        ),
        ("eval", Some("list")) => s(NONE, NONE, NONE, true, NONE),
        ("eval", Some("show")) => s(&["--eval"], &["--summary"], &["--eval"], false, NONE),
        ("eval", Some("window")) => {
            s(&["--eval", "--window", "--task"], NONE, &["--eval", "--window"], false, NONE)
        }
        ("eval", Some("task")) => s(&["--eval", "--role"], NONE, &["--eval"], false, NONE),
        ("eval", Some("submit")) => s(&["--task", "--file"], NONE, &["--task"], false, NONE),
        ("eval", Some("commits")) => s(&["--eval"], NONE, &["--eval"], false, NONE),
        ("eval", Some("checks")) => s(&["--eval"], NONE, &["--eval"], false, NONE),
        ("eval", Some("grep")) => {
            s(&["--eval", "--text"], NONE, &["--eval", "--text"], false, NONE)
        }
        ("eval", Some("void")) => {
            s(&["--eval", "--reason"], NONE, &["--eval", "--reason"], false, NONE)
        }
        ("seal", Some("create")) => s(
            &["--disposition", "--eval", "--note", "--answers"],
            NONE,
            &["--disposition"],
            false,
            NONE,
        ),
        ("seal", Some("check")) => s(&["--seal"], NONE, &["--seal"], true, NONE),
        ("ledger", Some("verify")) => s(NONE, NONE, NONE, true, NONE),
        ("knowledge", Some("rebuild")) => s(NONE, NONE, NONE, true, NONE),
        ("knowledge", Some("show")) => s(&["--at"], NONE, NONE, true, NONE),
        _ => None,
    }
}

/// Every (command, subcommand) pair, for the help and for the tests that hold
/// the surface. The order is the order the help prints them in.
const SURFACE: [(&str, Option<&str>); 20] = [
    ("init", None),
    ("sync", None),
    ("ask", Some("list")),
    ("eval", Some("open")),
    ("eval", Some("list")),
    ("eval", Some("task")),
    ("eval", Some("submit")),
    ("eval", Some("show")),
    ("eval", Some("window")),
    ("eval", Some("commits")),
    ("eval", Some("checks")),
    ("eval", Some("grep")),
    ("eval", Some("void")),
    ("seal", Some("create")),
    ("seal", Some("check")),
    ("ledger", Some("verify")),
    ("knowledge", Some("rebuild")),
    ("knowledge", Some("show")),
    // Listed last because they are not commands.
    ("--version", None),
    ("--help", None),
];

/// What each command is for, in one line.
fn purpose(cmd: &str, sub: Option<&str>) -> &'static str {
    match (cmd, sub) {
        ("init", None) => "prepare this project, or with --global the configuration home",
        ("sync", None) => {
            "replace the synced configuration; overrides arrive with --override. \
             --check only says whether a newer release is out"
        }
        ("ask", Some("list")) => "every compiled Ask, oldest first",
        ("eval", Some("open")) => "write the facts-only brief over the unit of work --ask is in",
        ("eval", Some("list")) => "every Eval, opened, completed or voided",
        ("eval", Some("show")) => {
            "the report of a completed Eval, eval.md, verbatim; --summary: its head, what each \
             section holds, and where the rest is"
        }
        ("eval", Some("window")) => {
            "one window of an Eval's change, as a judge reads it; --task records the read"
        }
        ("eval", Some("task")) => {
            "one ready task for a judge, of --role when given: its brief and where its answer goes"
        }
        ("eval", Some("submit")) => {
            "check a task's output (--file, or its output path), every citation against its \
             source; accepted, refused or failed"
        }
        ("eval", Some("commits")) => "each repository's commits over the Eval's change",
        ("eval", Some("checks")) => "run the Eval's checks once (eval open starts it)",
        ("eval", Some("grep")) => {
            "at most 20 lines of an Eval's windows and named documents that contain --text"
        }
        ("eval", Some("void")) => {
            "withdraw an Eval so nothing builds on it; a person does this, with --reason"
        }
        ("seal", Some("create")) => "record the decision that closes the open Asks",
        ("seal", Some("check")) => "re-verify a receipt and say whether the subject still matches",
        ("ledger", _) => "re-check every event and every published artifact",
        ("knowledge", Some("rebuild")) => {
            "write the product's knowledge again from the ledger and the repositories"
        }
        ("knowledge", Some("show")) => {
            "the rule files in force, and each decision with whether a file it rests on changed (--at a commit)"
        }
        ("--version", None) => "print the version",
        ("--help", None) => "print this",
        _ => "",
    }
}

fn help() -> String {
    let mut out = String::new();
    out.push_str(
        "ringframe \u{2014} record what was asked, judge what was done, seal the decision.\n",
    );
    out.push_str(
        "\nusage: ringframe [--workspace DIR] [--actor KIND:ID] [--actor-detail KEY=VALUE] [--authority A] <command> [...]\n",
    );
    let mut last = "";
    for (cmd, sub) in SURFACE {
        if cmd != last {
            out.push('\n');
            last = cmd;
        }
        let name = match sub {
            Some(s) => format!("{cmd} {s}"),
            None => cmd.to_string(),
        };
        out.push_str(&format!("  {name:<20} {}\n", purpose(cmd, sub)));
    }
    out.push_str("\nFetch commands take --json or --minimal; actions take neither.\n");
    out.push_str("`ringframe <command> --help` lists that command's options.\n");
    out.push_str("\nExit codes: 0 ok, 1 usage, 2 refused by a rule, 3 needs input, 4 internal.\n");
    out
}

fn command_help(cmd: &str, sub: Option<&str>, spec: &Spec) -> String {
    let name = match sub {
        Some(s) => format!("{cmd} {s}"),
        None => cmd.to_string(),
    };
    let mut out = format!("usage: ringframe {name} [options]\n\n  {}\n\n", purpose(cmd, sub));
    for flag in spec.values {
        let mark = if spec.required.contains(flag) { " (required)" } else { "" };
        let more = if spec.repeated.contains(flag) { " (repeatable)" } else { "" };
        out.push_str(&format!("  {flag} VALUE{mark}{more}\n"));
    }
    for flag in spec.bools {
        out.push_str(&format!("  {flag}\n"));
    }
    if spec.fetch {
        out.push_str("  --json | --minimal\n");
    }
    out
}

/// Which commands take a subcommand at all.
fn takes_sub(cmd: &str) -> bool {
    matches!(cmd, "ask" | "eval" | "seal" | "ledger" | "knowledge")
}

const COMMANDS: [&str; 8] =
    ["init", "sync", "ask", "eval", "seal", "ledger", "knowledge", "--version"];

struct Parsed {
    cmd: String,
    sub: Option<String>,
    values: BTreeMap<String, Vec<String>>,
    bools: Vec<String>,
    json: bool,
    minimal: bool,
    workspace: Option<PathBuf>,
    actor: Option<String>,
    actor_detail: Vec<(String, String)>,
    authority: String,
    overrides: crate::config::Overrides,
}

impl Parsed {
    fn one(&self, flag: &str) -> Option<&str> {
        self.values.get(flag).and_then(|v| v.last()).map(String::as_str)
    }

    fn all(&self, flag: &str) -> Vec<String> {
        self.values.get(flag).cloned().unwrap_or_default()
    }

    fn has(&self, flag: &str) -> bool {
        self.bools.iter().any(|b| b == flag)
    }
}

/// Global options are accepted anywhere in the command line.
const GLOBALS: [&str; 4] = ["--workspace", "--actor", "--actor-detail", "--authority"];

fn parse(argv: &[String]) -> Result<Parsed, Usage> {
    let mut rest: Vec<String> = Vec::new();
    let mut out = Parsed {
        cmd: String::new(),
        sub: None,
        values: BTreeMap::new(),
        bools: Vec::new(),
        json: false,
        minimal: false,
        workspace: None,
        actor: None,
        actor_detail: Vec::new(),
        authority: "interactive".into(),
        overrides: crate::config::Overrides::default(),
    };
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        if GLOBALS.contains(&a.as_str()) {
            let value = argv
                .get(i + 1)
                .ok_or_else(|| Usage::new(format!("argument {a}: expected one argument")))?;
            match a.as_str() {
                "--workspace" => out.workspace = Some(PathBuf::from(value)),
                "--actor" => out.actor = Some(value.clone()),
                "--actor-detail" => match value.split_once('=') {
                    Some((k, v)) if ACTOR_DETAILS.contains(&k) && !v.is_empty() => {
                        out.actor_detail.push((k.to_string(), v.to_string()));
                    }
                    _ => {
                        return Err(Usage::new(format!(
                            "argument --actor-detail: '{value}' is not KEY=VALUE with KEY one of {}",
                            ACTOR_DETAILS.join(", ")
                        )));
                    }
                },
                _ => {
                    if !["interactive", "preauthorized"].contains(&value.as_str()) {
                        return Err(Usage::new(format!(
                            "argument --authority: invalid choice: '{value}' \
                             (choose from 'interactive', 'preauthorized')"
                        )));
                    }
                    out.authority = value.clone();
                }
            }
            i += 2;
            continue;
        }
        match a.as_str() {
            "--json" => out.json = true,
            "--minimal" => out.minimal = true,
            _ => rest.push(a.clone()),
        }
        i += 1;
    }
    if out.json && out.minimal {
        return Err(Usage::new("argument --minimal: not allowed with argument --json"));
    }
    let mut it = rest.into_iter();
    let Some(cmd) = it.next() else {
        return Err(Usage::new("the following arguments are required: cmd"));
    };
    if !COMMANDS.contains(&cmd.as_str()) {
        return Err(Usage::new(format!(
            "argument cmd: invalid choice: '{cmd}' (choose from {})",
            COMMANDS[..COMMANDS.len() - 1]
                .iter()
                .map(|c| format!("'{c}'"))
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    out.cmd = cmd;
    let mut words: Vec<String> = it.collect();
    if takes_sub(&out.cmd) {
        if words.is_empty() || words[0].starts_with("--") {
            return Err(Usage::new("the following arguments are required: sub"));
        }
        out.sub = Some(words.remove(0));
    }
    let Some(spec) = spec(&out.cmd, out.sub.as_deref()) else {
        return Err(Usage::new(format!(
            "argument sub: invalid choice: '{}'",
            out.sub.clone().unwrap_or_default()
        )));
    };
    if (out.json || out.minimal) && !spec.fetch {
        return Err(Usage::new(format!(
            "unrecognized arguments: {}",
            if out.json { "--json" } else { "--minimal" }
        )));
    }
    let mut i = 0;
    while i < words.len() {
        let flag = words[i].clone();
        if spec.bools.contains(&flag.as_str()) {
            out.bools.push(flag);
            i += 1;
            continue;
        }
        if !spec.values.contains(&flag.as_str()) {
            return Err(Usage::new(format!("unrecognized arguments: {flag}")));
        }
        let value = words
            .get(i + 1)
            .ok_or_else(|| Usage::new(format!("argument {flag}: expected one argument")))?;
        let slot = out.values.entry(flag.clone()).or_default();
        if !spec.repeated.contains(&flag.as_str()) {
            slot.clear();
        }
        slot.push(value.clone());
        i += 2;
    }
    let missing: Vec<&str> =
        spec.required.iter().copied().filter(|r| !out.values.contains_key(*r)).collect();
    if !missing.is_empty() {
        return Err(Usage::new(format!(
            "the following arguments are required: {}",
            missing.join(", ")
        )));
    }
    for (flag, allowed) in
        [("--disposition", &seal::DISPOSITIONS[..]), ("--subject-kind", &evaluate::KINDS[..])]
    {
        if let Some(v) = out.one(flag)
            && !allowed.contains(&v)
        {
            return Err(Usage::new(format!(
                "argument {flag}: invalid choice: '{v}' (choose from {})",
                allowed.iter().map(|a| format!("'{a}'")).collect::<Vec<_>>().join(", ")
            )));
        }
    }
    Ok(out)
}

/// Inline JSON, or `@file`.
fn json_arg(text: &str) -> Result<Value, String> {
    let body = match text.strip_prefix('@') {
        Some(path) => std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?,
        None => text.to_string(),
    };
    serde_json::from_str(&body).map_err(|e| e.to_string())
}

/// `--agents`: each role's model and effort.
fn agents_arg(ns: &Parsed) -> Result<Option<Value>, String> {
    ns.one("--agents").map(json_arg).transpose()
}

fn actor_of(text: Option<&str>, authority: &str, detail: &[(String, String)]) -> Value {
    let text = text.unwrap_or("human:local-user");
    let (kind, id) = text.split_once(':').unwrap_or((text, ""));
    let mut actor = json!({"kind": kind, "id": if id.is_empty() { "local-user" } else { id },
           "authority": authority});
    for (k, v) in detail {
        actor[k] = json!(v);
    }
    actor
}

/// Every outcome a command can end in, before it is rendered.
enum Outcome {
    Ok(i32, Value),
    UsageDetail(String),
    Needs(NeedsInput),
    Refused(Vec<String>),
    Error(String, String),
}

fn from_ask_error(e: AskError) -> Outcome {
    match e {
        AskError::Needs(n) => Outcome::Needs(n),
        AskError::Ledger(l) => Outcome::Error(l.code, l.detail),
        AskError::Workspace(w) => Outcome::Error(w.code, w.detail),
    }
}

fn from_seal_error(e: SealError) -> Outcome {
    match e {
        SealError::Refused(r) => Outcome::Refused(r.codes),
        SealError::Other(o) => from_ask_error(o),
    }
}

/// The command this names, when it is one that made an Ask, watched for its
/// prompt or listed the rules it carried: refused before anything is read.
fn retired(argv: &[String]) -> Option<String> {
    let mut words = Vec::new();
    let mut args = argv.iter().map(String::as_str);
    while let Some(a) = args.next() {
        if GLOBALS.contains(&a) {
            args.next();
        } else {
            words.push(a);
        }
    }
    match words[..] {
        ["ask", sub, ..] if sub != "list" && !sub.starts_with("--") => Some(format!("ask {sub}")),
        ["observe" | "deltas", ..] => Some(words[0].into()),
        _ => None,
    }
}

pub fn run(argv: &[String]) -> Run {
    // `--version` and `--help` win wherever they appear, as argparse's do.
    if argv.iter().any(|a| a == "--version") {
        return Run { code: 0, out: format!("ringframe {VERSION}\n"), err: String::new() };
    }
    if argv.iter().any(|a| a == "--help" || a == "-h") {
        let words: Vec<&str> =
            argv.iter().map(String::as_str).filter(|a| !a.starts_with('-')).collect();
        let text = match words.first() {
            None => help(),
            Some(cmd) => {
                let sub = if takes_sub(cmd) { words.get(1).copied() } else { None };
                match spec(cmd, sub) {
                    Some(s) => command_help(cmd, sub, &s),
                    None => help(),
                }
            }
        };
        return Run { code: 0, out: text, err: String::new() };
    }
    if let Some(name) = retired(argv) {
        let detail = format!("ringframe {name} is retired: a prompt is sent as it is, with no Ask");
        let body = json!({"error": "unsupported", "detail": detail});
        return Run { code: 2, out: emit(&body, false, true), err: String::new() };
    }
    let mut ns = match parse(argv) {
        Ok(ns) => ns,
        Err(Usage(message)) => {
            return Run { code: 1, out: String::new(), err: format!("{message}\n") };
        }
    };
    let ws = match workspace::resolve(None, ns.workspace.as_deref()) {
        Ok(ws) => ws,
        Err(e) => {
            return Run { code: 1, out: String::new(), err: format!("ringframe: error: {e}\n") };
        }
    };
    let sub = ns.sub.clone();
    let concise = ns.minimal || output::is_action(&ns.cmd, sub.as_deref());
    let err = String::new();
    if let Some(text) = ns.one("--override") {
        match crate::config::Overrides::parse(text) {
            Ok(o) => ns.overrides = o,
            Err(e) => {
                let body = json!({"error": "config.override", "detail": e.0});
                return Run { code: 2, out: emit(&body, ns.json, concise), err };
            }
        }
    }
    let (ws, outcome) = dispatch(&ns, ws);
    let (code, body) = match outcome {
        Outcome::Ok(code, result) => {
            if result.is_string()
                && matches!(
                    (ns.cmd.as_str(), sub.as_deref()),
                    ("eval", Some("show")) | ("eval", Some("window")) | ("eval", Some("commits"))
                )
            {
                return Run {
                    code,
                    out: result.as_str().unwrap_or_default().to_string(),
                    err: String::new(),
                };
            }
            (code, output::project(&ns.cmd, sub.as_deref(), ns.minimal, &result, &ws))
        }
        Outcome::UsageDetail(detail) => (1, json!({"error": "usage", "detail": detail})),
        Outcome::Needs(n) => (3, json!({"needs_input": n.reason})),
        Outcome::Refused(codes) => (2, json!({"error": "seal.refused", "refusal_codes": codes})),
        Outcome::Error(code, detail) => (2, json!({"error": code, "detail": detail})),
    };
    Run { code, out: emit(&body, ns.json, concise), err }
}

fn emit(obj: &Value, as_json: bool, minimal: bool) -> String {
    let newline = |s: &str| if s.ends_with('\n') { s.to_string() } else { format!("{s}\n") };
    match obj.as_str() {
        // A command whose result is already text stays text.
        Some(text) if minimal || !as_json => newline(text),
        _ if minimal => format!("{}\n", serde_json::to_string(obj).expect("a value")),
        _ => format!("{}\n", serde_json::to_string_pretty(obj).expect("a value")),
    }
}

fn dispatch(ns: &Parsed, ws: Workspace) -> (Workspace, Outcome) {
    let actor = actor_of(ns.actor.as_deref(), &ns.authority, &ns.actor_detail);
    let sub = ns.sub.as_deref();
    macro_rules! bail {
        ($e:expr) => {
            return (ws, $e)
        };
    }

    match (ns.cmd.as_str(), sub) {
        ("init", None) => {
            if ns.has("--global") {
                let source = ns.one("--from").map(PathBuf::from);
                return match workspace::install_config(source.as_deref()) {
                    Ok(v) => (ws, Outcome::Ok(0, v)),
                    Err(e) => (ws, Outcome::Error(e.code, e.detail)),
                };
            }
            if let Err(e) = workspace::require_git(&ws) {
                bail!(Outcome::Error(e.code, e.detail));
            }
            if let Err(e) = ws.ensure() {
                bail!(Outcome::Error("workspace.io".into(), e.to_string()));
            }
            let mut out = json!({
                "rf_dir": ws.rf_dir().to_string_lossy(), "rt_dir": ws.rf_dir().to_string_lossy()
            });
            for (k, v) in ws.describe().as_object().into_iter().flatten() {
                out[k] = v.clone();
            }
            (ws, Outcome::Ok(0, out))
        }
        ("sync", None) => {
            let source = ns.one("--from").map(PathBuf::from);
            let done = if ns.has("--check") {
                workspace::check_config(&[])
            } else {
                workspace::install_config(source.as_deref())
            };
            match done {
                Ok(v) => (ws, Outcome::Ok(0, v)),
                Err(e) => (ws, Outcome::Error(e.code, e.detail)),
            }
        }
        ("ask", Some(_)) => match ask::list_asks(&ws) {
            Ok(asks) => (ws, Outcome::Ok(0, json!({"asks": asks}))),
            Err(e) => (ws, from_ask_error(e)),
        },
        ("eval", Some("list")) => match evaluate::list_records(&ws) {
            Ok(evals) => (ws, Outcome::Ok(0, json!({"evals": evals}))),
            Err(e) => (ws, from_ask_error(e)),
        },
        ("eval", Some("open")) => {
            let agents = match agents_arg(ns) {
                Ok(v) => v,
                Err(e) => return (ws, Outcome::UsageDetail(e)),
            };
            let Some(ask) = ns.one("--ask") else {
                let (code, why) = crate::unit::NO_UNIT;
                return (ws, Outcome::Error(code.into(), why.into()));
            };
            let out = evaluate::open_eval(
                &ws,
                evaluate::Open {
                    anchor: ns.one("--anchor"),
                    subject_kind: ns.one("--subject-kind"),
                    subject_ref: ns.one("--subject-ref"),
                    actor: Some(actor),
                    agents,
                    repos: ns.all("--repo"),
                    host: ns.one("--host"),
                    ask: Some(ask),
                    deny: ns.overrides.eval_deny().map(|(from, rules)| (from, rules.to_vec())),
                    statements: Vec::new(),
                    progress: None,
                },
            );
            match out {
                Ok(v) => (ws, Outcome::Ok(0, v)),
                Err(e) => (ws, from_ask_error(e)),
            }
        }
        ("eval", Some("show")) => {
            let eval = ns.one("--eval").unwrap_or_default();
            match evaluate::show_eval(&ws, eval) {
                Ok(text) if ns.has("--summary") => {
                    (ws, Outcome::Ok(0, Value::String(evaluate::summary_of(&text, eval))))
                }
                Ok(text) => (ws, Outcome::Ok(0, Value::String(text))),
                Err(e) => (ws, from_ask_error(e)),
            }
        }
        ("eval", Some("window")) => {
            let eval = ns.one("--eval").unwrap_or_default();
            let window = ns.one("--window").unwrap_or_default();
            let text = crate::evidence::window_text(&ws, eval, window).and_then(|t| {
                if let Some(task) = ns.one("--task") {
                    crate::tasks::log_read(&ws, task, window)?;
                }
                Ok(t)
            });
            match text {
                Ok(text) => (ws, Outcome::Ok(0, Value::String(text))),
                Err(e) => (ws, from_ask_error(e)),
            }
        }
        ("eval", Some("task")) => {
            match crate::tasks::take(&ws, ns.one("--eval").unwrap_or_default(), ns.one("--role")) {
                Ok(v) => (ws, Outcome::Ok(0, v)),
                Err(e) => (ws, from_ask_error(e)),
            }
        }
        ("eval", Some("submit")) => {
            let task = ns.one("--task").unwrap_or_default();
            let out = match ns.one("--file") {
                Some(file) => crate::tasks::submit_from(&ws, task, Path::new(file)),
                None => crate::tasks::submit(&ws, task),
            };
            match out {
                Ok((code, v)) => (ws, Outcome::Ok(code, v)),
                Err(e) => (ws, from_ask_error(e)),
            }
        }
        ("eval", Some("commits")) => {
            match crate::tasks::commits(&ws, ns.one("--eval").unwrap_or_default()) {
                Ok(logs) => {
                    let text: String =
                        logs.iter().map(|(repo, log)| format!("## {repo}\n\n{log}\n")).collect();
                    (ws, Outcome::Ok(0, Value::String(text)))
                }
                Err(e) => (ws, from_ask_error(e)),
            }
        }
        ("eval", Some("checks")) => {
            match crate::checks::run(&ws, ns.one("--eval").unwrap_or_default()) {
                Ok(()) => (ws, Outcome::Ok(0, json!({"state": "done"}))),
                Err(e) => (ws, from_ask_error(e)),
            }
        }
        ("eval", Some("grep")) => {
            let eval = ns.one("--eval").unwrap_or_default();
            match crate::evidence::grep(&ws, eval, ns.one("--text").unwrap_or_default()) {
                Ok(lines) => (ws, Outcome::Ok(0, json!({"lines": lines}))),
                Err(e) => (ws, from_ask_error(e)),
            }
        }
        ("eval", Some("void")) => {
            let out = evaluate::void_eval(
                &ws,
                ns.one("--eval").unwrap_or_default(),
                ns.one("--reason").unwrap_or_default(),
                Some(&actor),
            );
            match out {
                Ok(v) => (ws, Outcome::Ok(0, v)),
                Err(e) => (ws, from_ask_error(e)),
            }
        }
        ("seal", Some("create")) => {
            let answers = match ns.one("--answers").map(|f| {
                let text = std::fs::read_to_string(f).map_err(|e| format!("--answers {f}: {e}"))?;
                serde_json::from_str::<Value>(&text).map_err(|e| format!("--answers {f}: {e}"))
            }) {
                Some(Err(e)) => return (ws, Outcome::UsageDetail(e)),
                Some(Ok(v)) => Some(v),
                None => None,
            };
            let out = seal::create_with(
                &ws,
                ns.one("--disposition").unwrap_or_default(),
                ns.one("--eval"),
                None,
                ns.one("--note"),
                Some(&actor),
                answers.as_ref(),
            );
            match out {
                Ok(v) => (ws, Outcome::Ok(0, v)),
                Err(e) => (ws, from_seal_error(e)),
            }
        }
        ("seal", Some("check")) => match seal::check(&ws, ns.one("--seal").unwrap_or_default()) {
            Ok(v) => {
                let code = if v["fresh"] == json!(true) { 0 } else { 2 };
                (ws, Outcome::Ok(code, v))
            }
            Err(e) => (ws, from_seal_error(e)),
        },
        ("knowledge", Some("rebuild")) => match crate::knowledge::rebuild(&ws) {
            Ok(v) => (ws, Outcome::Ok(0, v)),
            Err(e) => (ws, Outcome::Error(e.code, e.detail)),
        },
        ("knowledge", Some("show")) => match crate::knowledge::show(&ws, ns.one("--at")) {
            Ok(v) => (ws, Outcome::Ok(0, v)),
            Err(e) => (ws, Outcome::Error(e.code, e.detail)),
        },
        ("ledger", Some("verify")) => match store::verify(&ws) {
            Ok(findings) => {
                let clean = findings.is_empty();
                (
                    ws,
                    Outcome::Ok(
                        if clean { 0 } else { 2 },
                        json!({"findings": findings, "clean": clean}),
                    ),
                )
            }
            Err(e) => (ws, Outcome::Error(e.code, e.detail)),
        },
        _ => (ws, Outcome::UsageDetail(format!("unknown command {}", ns.cmd))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{commit, eval_bench, two_asks_and_work, with_config_home};

    struct Cli {
        root: PathBuf,
    }

    impl Cli {
        fn go(&self, args: &[&str]) -> (i32, Value, String) {
            let mut argv: Vec<String> =
                vec!["--workspace".into(), self.root.to_string_lossy().to_string()];
            argv.extend(args.iter().map(|a| (*a).to_string()));
            let run = super::run(&argv);
            let body =
                serde_json::from_str(&run.out).unwrap_or_else(|_| Value::String(run.out.clone()));
            (run.code, body, run.err)
        }
    }

    fn cli<T>(body: impl FnOnce(&Cli) -> T) -> T {
        eval_bench(|ws| body(&Cli { root: ws.root.clone() }))
    }

    #[test]
    fn init_makes_the_records_folder() {
        cli(|c| {
            let (code, out, _) = c.go(&["init"]);
            assert_eq!(code, 0);
            assert!(out["rf_dir"].as_str().unwrap().ends_with(".fab7/rf"));
            assert!(c.root.join(".fab7/rf/.gitignore").exists());
        });
    }

    /// The commands that made an Ask, watched for its prompt or listed the
    /// rules it carried: an old caller is told so, and the record does not move.
    #[test]
    fn a_retired_command_is_unsupported_and_writes_nothing() {
        cli(|c| {
            let ws = crate::workspace::resolve(Some(&c.root), None).unwrap();
            crate::testing::recorded_ask(&ws, "ask_old", "Fix login.\n", &[]);
            let before = crate::testing::files_under(&ws.rf_dir());
            for retired in [
                &["ask", "compile", "--source", "x"][..],
                &["ask", "confirm", "--ask", "ask_old"],
                &["ask", "cancel", "--ask", "ask_old"],
                &["observe", "prompt", "--by", "weft", "--host", "codex", "--session", "s1"],
                &["observe", "tool", "--by", "weft", "--tool", "Bash"],
                &["deltas", "list"],
            ] {
                let (code, out, _) = c.go(retired);
                assert_eq!((code, &out["error"]), (2, &json!("unsupported")), "{retired:?}: {out}");
                assert!(out["detail"].as_str().unwrap().contains(retired[0]), "{out}");
            }
            assert_eq!(crate::testing::files_under(&ws.rf_dir()), before);
            assert_eq!(c.go(&["ask", "list", "--json"]).1["asks"][0]["ask_id"], "ask_old");
        });
    }

    #[test]
    fn a_person_voids_an_eval_over_the_cli() {
        eval_bench(|ws| {
            let c = Cli { root: ws.root.clone() };
            let o = crate::testing::opened(ws);
            let eval_id = o.out["eval_id"].as_str().unwrap().to_string();
            let (code, out, _) = c.go(&["eval", "show", "--eval", &eval_id]);
            assert_eq!((code, out["error"].clone()), (2, json!("eval.not_completed")));
            let (code, _, err) = c.go(&["eval", "void", "--eval", &eval_id]);
            assert_eq!(code, 1, "--reason is required: {err}");
            let (code, out, _) = c.go(&[
                "--actor",
                "agent:judge",
                "eval",
                "void",
                "--eval",
                &eval_id,
                "--reason",
                "x",
            ]);
            assert_eq!((code, out["error"].clone()), (2, json!("eval.void_needs_person")));
            let (code, out, _) =
                c.go(&["eval", "void", "--eval", &eval_id, "--reason", "opened by mistake"]);
            assert_eq!(code, 0);
            assert_eq!(
                out,
                json!({"eval_id": eval_id, "state": "voided", "reason": "opened by mistake"})
            );
            let (_, listed, _) = c.go(&["eval", "list", "--minimal"]);
            assert_eq!(listed["evals"][0]["state"], "voided");
            assert_eq!(listed["evals"][0]["voided"]["reason"], "opened by mistake");
        });
    }

    #[test]
    fn the_products_knowledge_is_shown_and_rebuilt_over_the_cli() {
        cli(|c| {
            crate::testing::commit(&c.root, &[("AGENTS.md", Some("be careful\n"))], "rules");
            let (code, out, _) = c.go(&["knowledge", "rebuild", "--json"]);
            assert_eq!(code, 0);
            assert!(out["refreshed"]["."].is_string(), "{out}");
            let (code, out, _) = c.go(&["knowledge", "show", "--json"]);
            assert_eq!((code, out["decisions"].clone()), (0, json!([])));
        });
    }

    #[test]
    fn an_actor_detail_is_a_known_key_and_a_value() {
        cli(|c| {
            let (code, _, err) = c.go(&["--actor-detail", "colour=blue", "ledger", "verify"]);
            assert_eq!(code, 1);
            assert!(err.contains("--actor-detail"), "{err}");
            let actor = actor_of(
                Some("agent:judge"),
                "interactive",
                &[("harness".into(), "codex".into()), ("branch".into(), "main".into())],
            );
            assert_eq!(
                actor,
                json!({"kind": "agent", "id": "judge", "authority": "interactive",
                       "harness": "codex", "branch": "main"})
            );
        });
    }

    #[test]
    fn a_judge_takes_one_task_and_submits_its_answer_file_over_the_cli() {
        eval_bench(|ws| {
            let c = Cli { root: ws.root.clone() };
            let (ask, ..) = two_asks_and_work(ws);
            let (_, opened, _) = c.go(&["eval", "open", "--ask", &ask]);
            let eval_id = opened["eval_id"].as_str().unwrap().to_string();
            let (code, got, _) = c.go(&["eval", "task", "--eval", &eval_id, "--role", "read"]);
            assert_eq!((code, got["state"].clone()), (0, json!("running")), "{got}");
            let task = got["task"]["task_id"].as_str().unwrap().to_string();
            assert!(Path::new(got["task"]["brief"].as_str().unwrap()).exists());
            assert!(got["task"]["answer"].as_str().unwrap().ends_with(&format!("out/{task}.json")));
            let file = ws.root.join("answer.json");
            let submit = |c: &Cli| {
                c.go(&["eval", "submit", "--task", &task, "--file", file.to_str().unwrap()])
            };
            let (code, out, _) = submit(&c);
            assert_eq!((code, out["error"].clone()), (2, json!("eval.no_output")), "{out}");
            std::fs::write(&file, "{}").unwrap();
            let (code, out, _) = submit(&c);
            assert_eq!((code, out["state"].clone()), (2, json!("refused")), "{out}");
            let (code, out, _) = c.go(&["eval", "task", "--eval", &eval_id, "--role", "judge"]);
            assert_eq!((code, out["error"].clone()), (2, json!("eval.role")), "{out}");
        });
    }

    #[test]
    fn an_eval_with_no_unit_named_is_refused_and_records_nothing() {
        eval_bench(|ws| {
            let c = Cli { root: ws.root.clone() };
            two_asks_and_work(ws);
            let before = crate::store::events(ws).unwrap();
            let (code, out, _) = c.go(&["eval", "open"]);
            assert_eq!((code, out["error"].clone()), (2, json!("eval.no_unit")), "{out}");
            assert_eq!(crate::store::events(ws).unwrap(), before);
        });
    }

    #[test]
    fn an_eval_runs_by_tasks_over_the_cli() {
        eval_bench(|ws| {
            let c = Cli { root: ws.root.clone() };
            let (ask, ..) = two_asks_and_work(ws);
            let (code, opened, _) = c.go(&["eval", "open", "--ask", &ask]);
            assert_eq!(code, 0, "{opened}");
            let eval_id = opened["eval_id"].as_str().unwrap().to_string();
            let (code, next, _) = c.go(&["eval", "task", "--eval", &eval_id]);
            assert_eq!(code, 0, "{next}");
            assert_eq!(next["state"], "running");
            let task = next["task"]["task_id"].as_str().unwrap().to_string();
            assert!(task.ends_with("~rd1"), "{task}");
            // A reader's lookups.
            let ev: Value = serde_json::from_slice(
                &std::fs::read(ws.rf_dir().join(format!("evals/{eval_id}/evidence.json"))).unwrap(),
            )
            .unwrap();
            let w = ev["windows"][0]["id"].as_str().unwrap().to_string();
            let (code, text, _) =
                c.go(&["eval", "window", "--eval", &eval_id, "--window", &w, "--task", &task]);
            assert_eq!(code, 0);
            assert!(text.as_str().unwrap().starts_with("--- "));
            let reads = std::fs::read_to_string(
                ws.rf_dir().join(format!("tmp/eval-{eval_id}/reads.jsonl")),
            )
            .unwrap();
            assert!(reads.contains(&w));
            let (code, commits, _) = c.go(&["eval", "commits", "--eval", &eval_id]);
            assert_eq!(code, 0);
            assert!(commits.as_str().unwrap().starts_with("## ."), "{commits}");
            // No output yet, then a refused one.
            let (code, out, _) = c.go(&["eval", "submit", "--task", &task]);
            assert_eq!((code, out["error"].clone()), (2, json!("eval.no_output")));
            let path = ws.rf_dir().join(format!("tmp/eval-{eval_id}/out/{task}.json"));
            std::fs::write(&path, "{}").unwrap();
            let (code, out, _) = c.go(&["eval", "submit", "--task", &task]);
            assert_eq!(code, 2, "{out}");
            assert_eq!(out["state"], "refused");
            assert_eq!(out["left"], 2, "two more tries");
        });
    }

    #[test]
    fn eval_and_seal_over_the_cli() {
        eval_bench(|ws| {
            let c = Cli { root: ws.root.clone() };
            let (a, b, sha) = two_asks_and_work(ws);
            let (code, out, _) =
                c.go(&["eval", "open", "--ask", &a, "--agents", r#"{"read":{"effort":"high"}}"#]);
            assert_eq!(code, 0);
            assert_eq!(out["subject"], "git_commit");
            assert!(out["brief_path"].as_str().unwrap().ends_with("brief.json"));
            assert!(out["changes_patch"].as_str().unwrap().ends_with("changes.patch"));
            assert_eq!(out["agents"], json!({"read": {"effort": "high"}}));
            let eval_id = out["eval_id"].as_str().unwrap().to_string();
            let brief: Value = serde_json::from_slice(
                &std::fs::read(ws.rf_dir().join(format!("evals/{eval_id}/brief.json"))).unwrap(),
            )
            .unwrap();
            assert_eq!(
                brief["asks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| x["ask_id"].as_str().unwrap())
                    .collect::<Vec<_>>(),
                [a.as_str(), b.as_str()]
            );
            assert_eq!(brief["subject"]["ref"], sha);
            // Judged task by task, as a judge Weft started would: nothing
            // done. The answers are written inside the repository, as a judge
            // may: they dirty the tree, so the Seal's subject is the worktree
            // rather than a commit, and a later change stops matching it.
            loop {
                let (code, got, _) = c.go(&["eval", "task", "--eval", &eval_id]);
                assert_eq!(code, 0, "{got}");
                if got["state"] == "done" {
                    break;
                }
                let task = got["task"]["task_id"].as_str().unwrap().to_string();
                crate::testing::answer_task_wrong(ws, &task);
                let answer = c.root.join(format!("{}.json", task.replace('~', "-")));
                std::fs::rename(got["task"]["answer"].as_str().unwrap(), &answer).unwrap();
                let answer = answer.to_string_lossy().to_string();
                let (code, out, _) = c.go(&["eval", "submit", "--task", &task, "--file", &answer]);
                assert_eq!(code, 0, "{out}");
            }
            let record: Value = serde_json::from_slice(
                &std::fs::read(ws.rf_dir().join(format!("evals/{eval_id}/record.json"))).unwrap(),
            )
            .unwrap();
            let faults = record["report"]["faults"].as_array().unwrap().len();
            assert!(faults > 0, "{record}");

            let (_, listed, _) = c.go(&["eval", "list", "--json"]);
            assert_eq!(
                listed["evals"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|e| e["report"]["faults"].clone())
                    .collect::<Vec<_>>(),
                [json!(faults)]
            );
            // The report is RingFrame's, printed as it wrote it.
            let (code, shown, _) = c.go(&["eval", "show", "--eval", &eval_id]);
            assert_eq!(code, 0);
            let md = std::fs::read_to_string(ws.rf_dir().join(format!("evals/{eval_id}/eval.md")))
                .unwrap();
            assert_eq!(shown, Value::String(md));

            let (code, receipt, _) = c.go(&[
                "seal",
                "create",
                "--disposition",
                "accepted",
                "--note",
                "shipping the drift knowingly",
            ]);
            assert_eq!(code, 0);
            assert_eq!(receipt["disposition"], "accepted");
            assert_eq!(receipt["eval"]["report"]["faults"], json!(faults));
            assert!(receipt["receipt_path"].as_str().unwrap().ends_with(".json"));
            let seal_id = receipt["seal_id"].as_str().unwrap().to_string();
            let stored: Value = serde_json::from_slice(
                &std::fs::read(ws.rf_dir().join(format!("seals/{seal_id}.json"))).unwrap(),
            )
            .unwrap();
            assert_eq!(stored["note"], "shipping the drift knowingly");

            let (code, out, _) = c.go(&["seal", "create", "--disposition", "accepted"]);
            assert_eq!(code, 2);
            assert_eq!(out["error"], "seal.refused");
            assert_eq!(out["refusal_codes"], json!(["seal.no_open_ask"]));
            let (code, out, _) = c.go(&["eval", "open", "--ask", &a]);
            assert_eq!(code, 2);
            assert_eq!(out["error"], "eval.no_open_ask");

            let (code, out, _) = c.go(&["seal", "check", "--seal", &seal_id, "--json"]);
            assert_eq!(code, 0);
            assert_eq!(out["fresh"], true);
            assert_eq!(out["subject_matches"], true);
            commit(&ws.root, &[("README.md", Some("changed\n"))], "change");
            let (code, out, _) = c.go(&["seal", "check", "--seal", &seal_id, "--json"]);
            // A fact, not a refusal.
            assert_eq!(code, 0);
            assert_eq!(out["fresh"], true);
            assert_eq!(out["subject_matches"], false);
            let (code, out, _) = c.go(&["seal", "check", "--seal", "sel_nope", "--json"]);
            assert_eq!(code, 2);
            assert_eq!(out["fresh"], false);

            let (code, _, err) = c.go(&["seal", "create", "--disposition", "shipped"]);
            assert_eq!(code, 1);
            assert!(err.contains("invalid choice"), "{err}");
        });
    }

    #[test]
    fn every_command_is_listed_documented_and_reachable() {
        // The help is generated from one table and the parser reads another.
        // If they drift, a command exists that nothing can find, or the help
        // names one that does not run.
        for (cmd, sub) in SURFACE {
            if cmd.starts_with("--") {
                continue;
            }
            assert!(spec(cmd, sub).is_some(), "{cmd} {sub:?} is listed but has no options");
            assert!(!purpose(cmd, sub).is_empty(), "{cmd} {sub:?} has no one-line purpose");
            assert!(COMMANDS.contains(&cmd), "{cmd} is listed but is not a command");
            assert_eq!(
                takes_sub(cmd),
                sub.is_some(),
                "{cmd}: the help and the parser disagree about a subcommand"
            );
        }
        // And every command the help prints answers --help itself.
        for (cmd, sub) in SURFACE {
            let mut argv = vec![cmd.to_string()];
            if let Some(s) = sub {
                argv.push(s.to_string());
            }
            argv.push("--help".into());
            let run = super::run(&argv);
            assert_eq!(run.code, 0, "{cmd} {sub:?} --help");
            assert!(!run.out.is_empty(), "{cmd} {sub:?} --help printed nothing");
        }
    }

    #[test]
    fn help_is_printed_for_the_whole_cli_and_for_one_command() {
        let whole = super::run(&["--help".to_string()]);
        assert_eq!(whole.code, 0);
        assert!(whole.out.contains("usage: ringframe"), "{}", whole.out);
        assert!(whole.out.contains("eval submit"));
        assert!(whole.out.contains("Exit codes: 0 ok, 1 usage"));
        // Eval runs only by tasks Weft hands its judges, and Weft asks and
        // confirms: nothing of eval/1, of a coordinator or of a harness's
        // skill is left.
        for gone in [
            "eval close",
            "eval context",
            "eval next",
            "--parallel",
            "--returned",
            "--agents-from",
            "profile show",
            "ask request",
            "ask compile",
            "ask confirm",
            "ask unanswered",
            "ask cancel",
            "ask submitted",
            "ask copy",
            "ask delivery",
            "ask preflight",
            "deltas render",
        ] {
            assert!(!whole.out.contains(gone), "{gone}: {}", whole.out);
        }
        let one = super::run(&["eval".to_string(), "task".into(), "--help".into()]);
        assert_eq!(one.code, 0);
        assert!(one.out.contains("usage: ringframe eval task"), "{}", one.out);
        assert!(one.out.contains("--eval VALUE (required)"), "{}", one.out);
    }

    #[test]
    fn the_version_is_the_rust_era() {
        let run = super::run(&["--version".to_string()]);
        assert_eq!(run.code, 0);
        assert_eq!(run.out, format!("ringframe {VERSION}\n"));
        assert!(!VERSION.starts_with("0.0."), "the Rust era starts at 0.1.0: {VERSION}");
    }

    #[test]
    fn empty_listings() {
        cli(|c| {
            assert_eq!(c.go(&["eval", "list", "--json"]).1, json!({"evals": []}));
            assert_eq!(c.go(&["ask", "list", "--json"]).1, json!({"asks": []}));
        });
    }

    #[test]
    fn init_makes_the_private_workspace_and_a_project_needs_it() {
        with_config_home(|_| {
            let repo = crate::testing::repo();
            let c = Cli { root: repo.path().to_path_buf() };
            let ws = crate::workspace::resolve(Some(repo.path()), None).unwrap();
            let e = crate::api::ready(&ws).unwrap_err();
            assert!(e.to_string().contains("workspace.uninitialized"), "{e}");
            assert!(!repo.path().join(".fab7").exists());

            let (code, _, _) = c.go(&["init"]);
            assert_eq!(code, 0);
            let rf = repo.path().join(".fab7/rf");
            assert_eq!(std::fs::read_to_string(rf.join(".gitignore")).unwrap(), "*\n");
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(rf.metadata().unwrap().permissions().mode() & 0o777, 0o700);
            assert!(crate::api::ready(&ws).is_ok());
        });
    }

    #[test]
    fn global_init_mirrors_the_bundle_and_creates_no_overrides() {
        with_config_home(|home| {
            let repo = crate::testing::repo();
            let c = Cli { root: repo.path().to_path_buf() };
            let fixture = crate::testing::fixture_config();
            let (code, out, _) = c.go(&["init", "--global", "--from", &fixture.to_string_lossy()]);
            assert_eq!(code, 0);
            assert_eq!(out["revision"], "local");
            let root = home.join(".fab7/rf");
            let mut held: Vec<String> = std::fs::read_dir(&root)
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect();
            held.sort();
            assert_eq!(held, ["config"]);
            for rel in [
                "deltas/codex.toml",
                "deltas/claude-code.toml",
                "deltas/practices/software-development.toml",
            ] {
                assert_eq!(
                    std::fs::read(root.join("config").join(rel)).unwrap(),
                    std::fs::read(fixture.join(rel)).unwrap(),
                    "{rel}"
                );
            }
            // An edit to the mirror does not survive a sync.
            let edited = root.join("config/deltas/codex.toml");
            let before = std::fs::read_to_string(&edited).unwrap();
            std::fs::write(&edited, format!("{before}\n# scribbled on the mirror\n")).unwrap();
            let (code, _, err) = c.go(&["sync", "--from", &fixture.to_string_lossy()]);
            assert_eq!(code, 0, "{err}");
            assert_eq!(
                std::fs::read(&edited).unwrap(),
                std::fs::read(fixture.join("deltas/codex.toml")).unwrap()
            );
        });
    }

    #[test]
    fn sync_refuses_a_yaml_bundle_or_file_by_name_and_mirrors_toml() {
        with_config_home(|home| {
            let repo = crate::testing::repo();
            let c = Cli { root: repo.path().to_path_buf() };
            let product = crate::testing::tmp_dir();
            let source = product.path().join("config");
            crate::workspace::copy_tree(&crate::testing::fixture_config(), &source).unwrap();
            let from = source.to_string_lossy().to_string();
            let manifest = product.path().join("bundle.yaml");
            std::fs::write(&manifest, "schema: ringframe.bundle/3\n").unwrap();
            let (code, out, _) = c.go(&["sync", "--from", &from]);
            assert_eq!((code, out["error"].as_str()), (2, Some("config.yaml_found")), "{out}");
            let beside = product.path().canonicalize().unwrap();
            let want = format!(
                "{} is YAML; this release reads {}",
                beside.join("bundle.yaml").display(),
                beside.join("bundle.toml").display()
            );
            assert_eq!(out["detail"], want);

            std::fs::remove_file(&manifest).unwrap();
            std::fs::write(product.path().join("bundle.toml"), "schema = \"ringframe.bundle/3\"\n")
                .unwrap();
            let host = source.join("deltas/codex.toml");
            std::fs::rename(&host, host.with_extension("yaml")).unwrap();
            let (code, out, _) = c.go(&["sync", "--from", &from]);
            assert_eq!((code, out["error"].as_str()), (2, Some("config.yaml_found")), "{out}");
            assert!(out["detail"].as_str().unwrap().contains("deltas/codex.yaml is YAML"), "{out}");

            std::fs::rename(host.with_extension("yaml"), &host).unwrap();
            std::fs::write(&host, format!("{}# synced\n", std::fs::read_to_string(&host).unwrap()))
                .unwrap();
            let (code, _, err) = c.go(&["sync", "--from", &from]);
            assert_eq!(code, 0, "{err}");
            assert_eq!(
                std::fs::read(home.join(".fab7/rf/config/deltas/codex.toml")).unwrap(),
                std::fs::read(&host).unwrap()
            );
        });
    }

    #[test]
    fn git_is_required_at_the_earliest_command() {
        with_config_home(|_| {
            let dir = crate::testing::tmp_dir();
            let c = Cli { root: dir.path().to_path_buf() };
            let (code, out, _) = c.go(&["init"]);
            assert_eq!(code, 2);
            assert_eq!(out["error"], "workspace.no_git");
            assert!(out["detail"].as_str().unwrap().contains("git init"));
            assert!(!dir.path().join(".fab7").exists());

            crate::testing::run(&["git", "init", "-q", &dir.path().to_string_lossy()]);
            let (code, out, _) = c.go(&["init"]);
            assert_eq!(code, 2);
            assert_eq!(out["error"], "workspace.no_commit");
        });
    }

    // ---- output modes ------------------------------------------------------

    #[test]
    fn minimal_and_json_are_mutually_exclusive() {
        cli(|c| {
            let (code, _, err) = c.go(&["eval", "list", "--json", "--minimal"]);
            assert_eq!(code, 1);
            assert!(err.contains("not allowed with"), "{err}");
        });
    }

    #[test]
    fn minimal_emits_compact_json() {
        cli(|c| {
            let (_, out, _) = c.go(&["eval", "list", "--minimal"]);
            assert!(out.is_object());
            let (_, raw, _) = c.go(&["ask", "list", "--minimal"]);
            assert!(raw.is_object());
        });
    }

    #[test]
    fn a_directory_inside_someone_elses_repository_is_not_a_workspace() {
        with_config_home(|_| {
            // Git discovery walks up, so this used to work: the records landed
            // here and the anchor came from the repository above, which the
            // person never opened. Every Eval and Seal would have been against
            // a history this directory does not contain.
            let repo = crate::testing::repo();
            let project = repo.path().join("test");
            std::fs::create_dir_all(&project).unwrap();
            let c = Cli { root: project.clone() };

            let (code, out, _) = c.go(&["init"]);
            assert_eq!(code, 2);
            assert_eq!(out["error"], "workspace.not_repo_root");
            let said = out["detail"].as_str().unwrap();
            assert!(said.contains("git init"), "the way forward is named: {said}");
            assert!(
                said.contains(&repo.path().to_string_lossy().to_string()),
                "and so is the repository it found: {said}"
            );
            assert!(!project.join(".fab7").exists(), "and nothing was written");

            // Its own repository makes it its own workspace, and the records
            // stay in it.
            crate::testing::run(&["git", "init", "-q", &project.to_string_lossy()]);
            std::fs::write(project.join("README.md"), "fixture\n").unwrap();
            let p = project.to_string_lossy().to_string();
            crate::testing::run(&["git", "-C", &p, "add", "-A"]);
            crate::testing::run(&[
                "git",
                "-C",
                &p,
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-qm",
                "init",
            ]);
            assert_eq!(c.go(&["init"]).0, 0);
            let ws = crate::workspace::resolve(Some(&project), None).unwrap();
            let a = crate::testing::confirm_ask(&ws, b"Fix login.\n");
            assert_eq!(crate::ask::list_asks(&ws).unwrap()[0]["ask_id"], a["ask_id"]);
            assert!(!repo.path().join(".fab7").exists(), "the parent keeps nothing");
        });
    }
}

/// The marketplace's side of the contract, checked against this binary.
///
/// `fab7` is synced, not built, and its skills call `ringframe` by name. If a
/// command they use stops existing, a wording fix in the marketplace becomes a
/// broken install for everyone.
#[cfg(test)]
mod the_marketplace {
    /// RingFrame raises nothing in a harness: its plugins hold their hooks
    /// and one skill, `weave`, that teaches a weave's lead its verbs; no
    /// other skill and no agent.
    #[test]
    fn the_plugins_hold_only_their_hooks_and_the_weave_skill() {
        let plugins = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../fab7/products/ringframe/plugins");
        let Ok(plugins) = plugins.canonicalize() else {
            return; // not checked out here
        };
        let mut stack = vec![plugins];
        let mut hooks = 0;
        let mut weave_skills = 0;
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.ends_with("skills/weave/SKILL.md") {
                    weave_skills += 1;
                    continue;
                }
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                assert!(
                    matches!(name, "hooks.json" | "weft-signal" | "plugin.json" | "turn.ts"),
                    "{} is not a hook",
                    path.display()
                );
                hooks += usize::from(name == "hooks.json");
            }
        }
        assert_eq!(hooks, 4, "one hooks file per harness");
        assert_eq!(weave_skills, 4, "one weave skill per harness");
    }
}
