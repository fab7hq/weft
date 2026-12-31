//! What an Eval judges, prepared by RingFrame rather than by a model: every
//! repository the work touched, its change cut into windows a judge can read
//! whole, moved code shown once, mechanical changes set aside, weakened tests
//! found, and for each obligation the windows that bear on it.
//!
//! Nothing here reads a model's output, and nothing here is a judgement: a
//! window's class and an evidence set are where to look, not what is true.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::evaluate::{EvalError, OpenProgress, OpenStep, git, git_bytes, ledger, str_of};
use crate::workspace::Workspace;
use crate::{digest, store};

mod diff;
#[cfg(test)]
mod open_tests;
mod search;
#[cfg(test)]
mod tests;
mod windows;

pub(crate) use diff::*;
pub use search::*;
pub use windows::*;

/// A window closes at the first boundary after this many changed lines.
pub const WINDOW_CHANGED: usize = 60;
/// No window, and no evidence set, is larger than this: under the smallest
/// file-read window seen in a harness (46,080 bytes), so no judge reads one in
/// part.
pub const BUDGET: usize = 32 * 1024;

pub(crate) const LOCK_FILES: [&str; 11] = [
    "Cargo.lock",
    "package-lock.json",
    "npm-shrinkwrap.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "poetry.lock",
    "uv.lock",
    "Gemfile.lock",
    "go.sum",
    "composer.lock",
    "flake.lock",
];

/// The classes a model never sees: RingFrame calls them `consequence`.
pub const MECHANICAL: [&str; 5] = ["lock", "generated", "binary", "whitespace", "moved"];

// ---- the diff -------------------------------------------------------------

// ---- windows ----------------------------------------------------------------

// ---- test integrity ---------------------------------------------------------

// ---- repositories -----------------------------------------------------------

/// One repository the Eval reads: the project's own, or one the work touched.
#[derive(Clone, Debug)]
pub struct Repo {
    pub name: String,
    pub root: PathBuf,
    /// The commit the work started at, where it is known.
    pub anchor: String,
    /// The folder of the content the Eval keeps: `a`, the start, and `b`.
    pub kept: PathBuf,
}

impl Repo {
    /// What an Eval's records say it read of this repository.
    pub(crate) fn subject(&self) -> Value {
        json!({"kind": "files", "ref": self.kept.to_string_lossy()})
    }
}

/// `to` relative to `from`, both absolute: `../fab7`.
pub(crate) fn relative(from: &Path, to: &Path) -> String {
    let a: Vec<_> = from.components().collect();
    let b: Vec<_> = to.components().collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<String> = vec!["..".into(); a.len() - common];
    parts.extend(b[common..].iter().map(|c| c.as_os_str().to_string_lossy().to_string()));
    if parts.is_empty() { ".".into() } else { parts.join("/") }
}

pub fn git_root(dir: &Path) -> Option<PathBuf> {
    let out = git(dir, &["rev-parse", "--show-toplevel"]).ok()?;
    PathBuf::from(out.trim()).canonicalize().ok()
}

/// The settings by which a look at a repository may start a program.
const STARTS: &str = r"^(filter\.|core\.(fsmonitor|sshcommand)$|extensions\.partialclone$|remote\..*\.(promisor|uploadpack|partialclonefilter)$)";

/// Whether git's look at this repository starts no program that its own
/// settings name: a tool's input is enough to bring one here, and the person
/// trusted only their project.
pub fn runs_nothing(top: &Path) -> bool {
    let args = ["--includes", "--show-scope", "--name-only", "--get-regexp", STARTS];
    let mut git = std::process::Command::new("git");
    let Ok(said) = git.current_dir(top).arg("config").args(args).output() else { return false };
    let own = |l: &str| l.starts_with("local") || l.starts_with("worktree");
    match said.status.code() {
        Some(0) => !String::from_utf8_lossy(&said.stdout).lines().any(own),
        // It found none.
        Some(1) => true,
        _ => false,
    }
}

// ---- baselines ---------------------------------------------------------------

/// Git's built-in function-name drivers, by extension, so a hunk header
/// names the function, type or section it is in. A repository's own
/// `.gitattributes` still wins over this file. Any other file gets a driver
/// that names nothing (git's default would name the last line starting with
/// a letter), and TOML one for its tables.
const FUNCTION_NAMES: &str = "\
* diff=ringframe-top
*.toml diff=ringframe-toml
*.rs diff=rust
*.py diff=python
*.go diff=golang
*.java diff=java
*.kt diff=kotlin
*.c diff=cpp
*.h diff=cpp
*.cc diff=cpp
*.cpp diff=cpp
*.hpp diff=cpp
*.cs diff=csharp
*.rb diff=ruby
*.php diff=php
*.sh diff=bash
*.bash diff=bash
*.md diff=markdown
*.css diff=css
*.html diff=html
*.ex diff=elixir
*.exs diff=elixir
*.tex diff=tex
";

/// The attributes file `git diff` reads for function names, written once.
pub(crate) fn function_names_file() -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "ringframe-function-names-{}.attributes",
        &digest::sha256_bytes(FUNCTION_NAMES.as_bytes())[..8]
    ));
    if !path.exists() {
        let _ = std::fs::write(&path, FUNCTION_NAMES);
    }
    path
}

/// Name each changed line's item from a `-U0` diff of the same range.
fn name_items(files: &mut [FileDiff], zero: &[FileDiff]) {
    type Span = (u32, u32, u32, u32, String);
    let spans: BTreeMap<&str, Vec<Span>> = zero
        .iter()
        .map(|f| {
            let spans = f
                .hunks
                .iter()
                .map(|h| {
                    let side = |tag: u8| -> (u32, u32) {
                        let v: Vec<u32> = h
                            .lines
                            .iter()
                            .filter(|l| l.tag == tag)
                            .map(|l| if tag == b'-' { l.old } else { l.new })
                            .collect();
                        (v.first().copied().unwrap_or(0), v.last().copied().unwrap_or(0))
                    };
                    let ((o1, o2), (n1, n2)) = (side(b'-'), side(b'+'));
                    (o1, o2, n1, n2, hunk_item(&h.header))
                })
                .collect();
            (f.path.as_str(), spans)
        })
        .collect();
    for f in files {
        let Some(sp) = spans.get(f.path.as_str()) else { continue };
        for h in &mut f.hunks {
            let fallback = hunk_item(&h.header);
            for l in h.lines.iter_mut().filter(|l| l.tag != b' ') {
                let hit = sp.iter().find(|(o1, o2, n1, n2, _)| {
                    if l.tag == b'-' {
                        *o1 > 0 && (*o1..=*o2).contains(&l.old)
                    } else {
                        *n1 > 0 && (*n1..=*n2).contains(&l.new)
                    }
                });
                l.item = hit.map_or_else(|| fallback.clone(), |s| s.4.clone());
            }
            // Git names a hunk from the line above it, so a hunk that starts
            // at the top of a file (a new file) names nothing: take the
            // nearest definition above the line, within the hunk.
            let mut current: Option<String> = None;
            for l in &mut h.lines {
                if l.tag != b'-' && is_definition(&l.text, &f.path) {
                    current = Some(l.text.trim().to_string());
                }
                if l.tag != b' '
                    && l.item == "<top>"
                    && let Some(c) = &current
                {
                    l.item = c.clone();
                }
            }
        }
    }
}

/// A line that starts a named item: a function, type, class or module, or a
/// Markdown heading. Only for lines git names nothing for.
pub(crate) fn is_definition(text: &str, path: &str) -> bool {
    const STARTS: [&str; 16] = [
        "fn",
        "struct",
        "enum",
        "trait",
        "impl",
        "mod",
        "type",
        "macro_rules",
        "def",
        "class",
        "func",
        "function",
        "interface",
        "const",
        "static",
        "async",
    ];
    const BEFORE: [&str; 6] = ["pub", "crate", "export", "async", "unsafe", "default"];
    if path.ends_with(".md") {
        return text.starts_with('#');
    }
    let t = text.trim_start();
    if t.len() == text.len() || text.len() - t.len() <= 4 {
        let words: Vec<&str> = t
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|w| !w.is_empty())
            .collect();
        let first = words.iter().position(|w| !BEFORE.contains(w)).unwrap_or(0);
        words.get(first).is_some_and(|w| STARTS.contains(w)) && words.len() > first + 1
    } else {
        false
    }
}

/// The drivers `FUNCTION_NAMES` names that git does not ship.
const DRIVERS: [&str; 2] =
    ["diff.ringframe-top.xfuncname=^\\b$", "diff.ringframe-toml.xfuncname=^\\[[^]]+\\]"];

/// The change in one repository, from the start to the content the Eval keeps.
fn repo_patch(r: &Repo, context: &str) -> Result<String, EvalError> {
    let attrs = format!("core.attributesFile={}", function_names_file().display());
    let mut args = vec!["-c", attrs.as_str(), "-c", DRIVERS[0], "-c", DRIVERS[1]];
    args.extend(["-c", "core.quotePath=false", "diff", context, "--no-color", "--no-ext-diff"]);
    args.extend(["--no-renames", "--no-index", "--no-prefix", "a", "b"]);
    let out = git_bytes(&r.kept, &args, &[0, 1])?;
    Ok(String::from_utf8_lossy(&out).to_string())
}

fn generated_paths(root: &Path, paths: &[String]) -> BTreeSet<String> {
    if paths.is_empty() {
        return BTreeSet::new();
    }
    let mut args = vec!["check-attr", "-z", "linguist-generated", "linguist-vendored", "--"];
    args.extend(paths.iter().map(String::as_str));
    let Ok(out) = git(root, &args) else { return BTreeSet::new() };
    let parts: Vec<&str> = out.split('\0').collect();
    parts
        .chunks(3)
        .filter(|c| c.len() == 3 && matches!(c[2], "set" | "true"))
        .map(|c| c[0].to_string())
        .collect()
}

// ---- the evidence -----------------------------------------------------------

/// Everything opening an Eval prepares: the windows' index and their text.
pub struct Evidence {
    pub windows: Vec<Window>,
    pub repos: Vec<Repo>,
    pub integrity: Vec<Value>,
    pub moves: usize,
    /// The parsed patch, which the change DAG is built from.
    pub(crate) files: Vec<FileDiff>,
}

/// Read every repository's change and cut it into classified windows.
pub fn gather(repos: &[Repo]) -> Result<Evidence, EvalError> {
    gather_with(repos, &|_| {})
}

/// As `gather`, telling `progress` how far it is.
pub fn gather_with(repos: &[Repo], progress: &dyn Fn(OpenProgress)) -> Result<Evidence, EvalError> {
    let mut files = Vec::new();
    let mut raw_paths: Vec<(usize, Vec<String>)> = Vec::new();
    for (i, r) in repos.iter().enumerate() {
        // One line of context, for what a reader sees.
        let mut parsed = parse(&repo_patch(r, "-U1")?, &r.name);
        let zero = parse(&repo_patch(r, "-U0")?, &r.name);
        name_items(&mut parsed, &zero);
        let strip = |p: &str| -> String {
            if r.name == "." { p.to_string() } else { p[r.name.len() + 1..].to_string() }
        };
        raw_paths.push((i, parsed.iter().map(|f| strip(&f.path)).collect()));
        files.extend(parsed);
    }
    let total = files.len();
    let at = |step: OpenStep, done: usize| OpenProgress { step, done, total };
    progress(at(OpenStep::Changes, 0));
    let mut done = 0;
    let mut told = std::time::Instant::now();
    for (r, repo) in repos.iter().enumerate() {
        let ours: Vec<usize> = (0..files.len())
            .filter(|&i| repos.iter().position(|x| x.name == files[i].repo) == Some(r))
            .collect();
        let rel_of = |f: &FileDiff| -> String {
            if repo.name == "." {
                f.path.clone()
            } else {
                f.path[repo.name.len() + 1..].to_string()
            }
        };
        // Where a test module starts matters only for a file with hunks on
        // both sides. An added or deleted file's whole text is in its hunks,
        // where the marker line itself opens the test region; a binary file
        // has no lines. So only a changed text file is read, at both ends.
        let read: Vec<usize> = ours
            .iter()
            .copied()
            .filter(|&i| {
                let f = &files[i];
                !f.binary && !f.hunks.is_empty() && !matches!(f.status, "added" | "deleted")
            })
            .collect();
        let rels: Vec<String> = read.iter().map(|&i| rel_of(&files[i])).collect();
        for (&i, (old, new)) in read.iter().zip(both_sides(repo, &rels)) {
            files[i].test_from = (test_start(old.as_deref()), test_start(new.as_deref()));
        }
        for _ in &ours {
            done += 1;
            if told.elapsed() >= std::time::Duration::from_millis(100) || done == total {
                progress(at(OpenStep::Changes, done));
                told = std::time::Instant::now();
            }
        }
    }
    progress(at(OpenStep::Windows, done));
    let moves = detect_moves(&mut files);
    let mut generated: BTreeSet<String> = BTreeSet::new();
    for (i, paths) in &raw_paths {
        let r = &repos[*i];
        for p in generated_paths(&r.root, paths) {
            generated.insert(prefixed(&r.name, &p));
        }
    }
    let mut windows = Vec::new();
    for f in &files {
        let name = f.path.rsplit('/').next().unwrap_or(&f.path);
        let lock = LOCK_FILES.contains(&name);
        for mut w in file_windows(f, &moves) {
            classify(&mut w, lock, generated.contains(&f.path), f.binary);
            windows.push(w);
        }
    }
    let integrity = integrity(&windows);
    Ok(Evidence { windows, repos: repos.to_vec(), integrity, moves: moves.len(), files })
}

/// Each file's text before the change and after it.
fn both_sides(repo: &Repo, rels: &[String]) -> Vec<(Option<String>, Option<String>)> {
    let read = |side: &str, rel: &str| std::fs::read_to_string(repo.kept.join(side).join(rel)).ok();
    rels.iter().map(|rel| (read("a", rel), read("b", rel))).collect()
}

/// Each `<rev>:<path>`'s content, read by one `git cat-file --batch`. A path
/// missing at its revision is None, as is every one when git cannot run.
pub(crate) fn blob_bytes(dir: &Path, wanted: &[String]) -> Vec<Option<Vec<u8>>> {
    let mut texts = vec![None; wanted.len()];
    // One name per line: a path with a newline in it is not asked.
    let asked: Vec<usize> = (0..wanted.len()).filter(|&i| !wanted[i].contains('\n')).collect();
    if asked.is_empty() {
        return texts;
    }
    let input: Vec<u8> = asked.iter().flat_map(|&i| wanted[i].bytes().chain(*b"\n")).collect();
    let Some(out) = crate::evaluate::git_input(dir, &["cat-file", "--batch"], &input) else {
        return texts;
    };
    let mut at = 0;
    for i in asked {
        let Some(end) = out[at..].iter().position(|&b| b == b'\n').map(|n| at + n) else { break };
        let header = String::from_utf8_lossy(&out[at..end]).to_string();
        at = end + 1;
        // `<id> <type> <size>`, then the content; else `<name> missing`.
        let parts: Vec<&str> = header.split(' ').collect();
        let size = (parts.len() == 3).then(|| parts[2].parse::<usize>().ok()).flatten();
        let Some(size) = size else { continue };
        let Some(body) = out.get(at..at + size) else { break };
        if parts[1] == "blob" {
            texts[i] = Some(body.to_vec());
        }
        at += size + 1;
    }
    texts
}

/// What the change is judged against, each list by the Ask's or the unit's id.
pub(crate) struct Words<'a> {
    pub asks: &'a [Value],
    /// Where the plans and documents they name are read from.
    pub prompts: Vec<(String, String)>,
    /// What the person asked, word for word.
    pub words: Vec<(String, String)>,
}

/// Read the change in `repos`, the workspace's own first, and publish it as
/// [`prepare`] says.
pub(crate) fn publish_change(
    ws: &Workspace,
    eval_id: &str,
    repos: &[Repo],
    said: &Words,
    limitations: &mut Vec<String>,
    progress: &dyn Fn(OpenProgress),
) -> Result<(Value, Value), EvalError> {
    let ev = gather_with(repos, progress)?;
    progress(OpenProgress { step: OpenStep::Brief, done: ev.files.len(), total: ev.files.len() });
    let (docs, obligations) = crate::documents::read(ws, &said.prompts, limitations);
    let pairs: Vec<(String, BTreeSet<String>)> = obligations
        .iter()
        .map(|o| (o.id.clone(), keys(&[&o.text, &o.done_when, &o.as_built])))
        .collect();
    let (sets, unclaimed) = retrieve(&pairs, &ev.windows);
    let unclaimed: BTreeSet<String> = unclaimed.into_iter().collect();
    let flagged: BTreeSet<String> = ev.integrity.iter().map(|f| str_of(f, "window")).collect();
    let trace: Vec<&str> = ev
        .windows
        .iter()
        .filter(|w| unclaimed.contains(&w.id) || flagged.contains(&w.id))
        .map(|w| w.id.as_str())
        .collect();
    let mut mechanical: BTreeMap<&str, usize> = BTreeMap::new();
    for w in ev.windows.iter().filter(|w| MECHANICAL.contains(&w.class.as_str())) {
        *mechanical
            .entry(MECHANICAL.iter().find(|c| **c == w.class).expect("mechanical"))
            .or_default() += 1;
    }
    let texts: serde_json::Map<String, Value> =
        ev.windows.iter().map(|w| (w.id.clone(), Value::String(w.text.clone()))).collect();
    let windows_doc = json!({"schema": "ringframe.eval-windows/1", "windows": texts});
    let evidence_doc = json!({
        "schema": "ringframe.eval-evidence/1",
        "repos": ev.repos.iter().map(|r| json!({
            "name": r.name, "root": r.root.to_string_lossy(),
            "anchor": {"ref": r.anchor, "from": "unit"},
            "subject": r.subject(),
        })).collect::<Vec<_>>(),
        "windows": ev.windows.iter().map(window_index).collect::<Vec<_>>(),
        "moves": ev.moves,
        "mechanical": mechanical,
        "test_integrity": ev.integrity,
        "documents": docs.iter().map(crate::documents::Document::to_json).collect::<Vec<_>>(),
        "obligations": obligations.iter().map(crate::documents::Obligation::to_json).collect::<Vec<_>>(),
        "evidence_sets": sets,
        "trace": trace,
    });
    let publish = |name: &str, doc: &Value, role: &str| {
        let mut bytes = store::canonical(doc);
        bytes.push(b'\n');
        store::publish(ws, &format!("evals/{eval_id}/{name}"), &bytes, role)
    };
    let windows_ref = publish("windows.json", &windows_doc, "eval_windows")?;
    let evidence_ref = publish("evidence.json", &evidence_doc, "eval_evidence")?;
    let (changes, changes_ref) =
        crate::changes::view(ws, eval_id, &ev, said.asks, &said.words, &obligations)?;
    let summary = json!({
        "repos": ev.repos.iter().map(|r| r.name.clone()).collect::<Vec<_>>(),
        "windows": ev.windows.len(),
        "mechanical": mechanical.values().sum::<usize>(),
        "obligations": obligations.len(),
        "trace": trace.len(),
        "test_integrity": ev.integrity.len(),
        "evidence": evidence_ref,
        "windows_text": windows_ref,
        "change_dag": changes,
    });
    Ok((summary, json!({"evidence": evidence_ref, "windows": windows_ref, "changes": changes_ref})))
}

/// The text of one window of an Eval.
pub fn window_text(ws: &Workspace, eval_id: &str, window: &str) -> Result<String, EvalError> {
    let doc = read_windows(ws, eval_id)?;
    doc["windows"][window].as_str().map(str::to_string).ok_or_else(|| {
        ledger("eval.window_unknown", format!("{window} is not a window of {eval_id}"))
    })
}

fn read_windows(ws: &Workspace, eval_id: &str) -> Result<Value, EvalError> {
    let path = ws.rf_dir().join(format!("evals/{eval_id}/windows.json"));
    let bytes = std::fs::read(&path).map_err(|_| {
        ledger(
            "eval.no_evidence",
            format!("{eval_id} has no windows; it was opened before they existed"),
        )
    })?;
    serde_json::from_slice(&bytes).map_err(|e| ledger("eval.no_evidence", e.to_string()))
}

// ---- retrieval --------------------------------------------------------------

// ---- lookups for judges -----------------------------------------------------
