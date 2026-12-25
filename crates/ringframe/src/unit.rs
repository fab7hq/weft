//! The unit of work an Eval checks: one session's work, or one team item's, up
//! to a cutoff, with what it has to satisfy. The caller says whose messages,
//! replies and files they are. RingFrame freezes their content, finds where
//! the unit starts (the cutoff of its last completed Eval, else its own
//! start) and gives it one revision. What cannot be read or attributed is a
//! gap: named, never judged and never dropped.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use serde_json::{Value, json};

use crate::evaluate::{EvalError, array_of, commit_of, git, git_bytes, need, str_of};
use crate::workspace::Workspace;
use crate::{digest, evidence, store};

/// A larger file is named and not read: each Eval keeps a copy of every file.
const KEEP_BYTES: u64 = 16 * 1024 * 1024;

/// The refusal when no unit is named: its code, and what to do.
pub(crate) const NO_UNIT: (&str, &str) =
    ("eval.no_unit", "an Eval checks one unit of work: name a session or a team's item");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One session.
    Session,
    /// One item of a team, across its steps, retries and members.
    Item,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Session => "session",
            Kind::Item => "item",
        }
    }
}

/// Something said, by whom and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub at: String,
    pub by: String,
    pub text: String,
}

impl Said {
    fn to_json(&self) -> Value {
        json!({"at": self.at, "by": self.by, "text": self.text})
    }
}

/// A file one of the unit's turns changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnFile {
    /// From the project's root; `../other/x.rs` is in another repository, and
    /// so is `other/x.rs` when `other` is one.
    pub path: String,
    /// Another session changed it too.
    pub shared: bool,
}

/// A file that already differed from the start's commit when the unit began.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartFile {
    pub path: String,
    /// What it held then; None when it was not there.
    pub content: Option<Vec<u8>>,
}

/// Where the session or item began.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Start {
    pub commit: Option<String>,
    pub files: Vec<StartFile>,
}

/// A command one of the unit's turns ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RanCheck {
    pub at: String,
    pub command: String,
    /// `succeeded` or `failed`; None when no result was seen.
    pub outcome: Option<String>,
    /// [`tree`] as it was when it ran, if known.
    pub tree: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub kind: Kind,
    /// The session's or the item's id.
    pub id: String,
    /// Every harness session id it has had.
    pub harness_sessions: Vec<String>,
    /// Its own start. RingFrame moves it to the last completed Eval's cutoff.
    pub start: Start,
    /// The end of its last finished turn, or when its deliverable was ready.
    pub cutoff: String,
    /// What it has to satisfy, oldest first, since the unit began: the
    /// person's messages, or the item's goal, corrections and constraints.
    pub messages: Vec<Said>,
    /// What its agents said, a lead's steps too: evidence, never a requirement.
    pub replies: Vec<Said>,
    /// Every file its turns changed since the unit began.
    pub files: Vec<OwnFile>,
    /// Changed files nobody can be named for.
    pub unattributed: Vec<String>,
    pub checks: Vec<RanCheck>,
    /// What the caller knows it could not give.
    pub gaps: Vec<String>,
}

/// The unit as records name it: `session:<id>` or `item:<id>`.
pub fn key(kind: &str, id: &str) -> String {
    format!("{kind}:{id}")
}

impl Unit {
    pub fn key(&self) -> String {
        key(self.kind.name(), &self.id)
    }

    /// Refuses a unit that names nothing to check.
    pub(crate) fn named(&self) -> Result<(), EvalError> {
        need(!self.id.trim().is_empty(), NO_UNIT.0, NO_UNIT.1)?;
        need(
            !self.id.contains(['|', '/']) && !self.id.contains(char::is_whitespace),
            "eval.unit_id",
            format!("{:?} is not an id: it has a space, a / or a |", self.id),
        )?;
        need(
            !(self.messages.is_empty() && self.replies.is_empty() && self.files.is_empty()),
            "eval.empty_unit",
            format!("{} has nothing to check yet", self.key()),
        )
    }

    /// The digest of all the caller gave: the same request with another one
    /// is another request.
    pub(crate) fn given_sha256(&self) -> String {
        let start: Vec<Value> = self
            .start
            .files
            .iter()
            .map(|f| json!({"path": f.path, "sha256": f.content.as_deref().map(digest::sha256_bytes)}))
            .collect();
        digest::sha256_bytes(&store::canonical(&json!({
            "unit": self.key(), "harness_sessions": self.harness_sessions,
            "start": {"commit": self.start.commit, "files": start}, "cutoff": self.cutoff,
            "messages": said(&self.messages), "replies": said(&self.replies),
            "files": self.files.iter().map(|f| json!([f.path, f.shared])).collect::<Vec<_>>(),
            "unattributed": self.unattributed, "gaps": self.gaps,
            "checks": self.checks.iter()
                .map(|c| json!([c.at, c.command, c.outcome, c.tree])).collect::<Vec<_>>(),
        })))
    }
}

/// The digest of the project's files as they are now; None outside Git.
pub fn tree(ws: &Workspace) -> Option<String> {
    git(&ws.root, &["rev-parse", "--git-dir"]).ok()?;
    crate::evaluate::subject_digest(ws, "worktree", &ws.root.to_string_lossy()).ok()
}

/// The last completed Eval of the same unit: where the next one starts.
pub(crate) struct Last {
    pub eval_id: String,
    /// The unit as that Eval read it.
    pub unit: Value,
}

/// A unit as an Eval reads it: the record of it, each repository its files
/// are in, and their content to keep, by path in the Eval's folder. The files
/// of repository `n` are under `files/<n>/`: `a` as the unit started, `b` at
/// the cutoff, `u` at the cutoff with no known start.
pub(crate) struct Read {
    pub unit: Value,
    pub repos: Vec<(String, PathBuf)>,
    pub contents: Vec<(String, Vec<u8>)>,
}

/// Read the unit as it is now. Nothing is written.
pub(crate) fn read(ws: &Workspace, unit: &Unit, last: Option<&Last>) -> Result<Read, EvalError> {
    unit.named()?;
    let mut gaps = unit.gaps.clone();
    let start = Began::of(ws, unit, last, &mut gaps);
    let files = Files::read(ws, unit, &start, &mut gaps);
    let tree = tree_now(ws)?;
    let digests: BTreeMap<&String, &Value> =
        files.found.iter().map(|(path, f)| (path, &f["sha256"])).collect();
    let revision = digest::sha256_bytes(&store::canonical(&json!({
        "unit": unit.key(), "messages": said(&unit.messages), "replies": said(&unit.replies),
        "files": digests,
    })));
    let record = json!({
        "kind": unit.kind.name(), "id": unit.id, "key": unit.key(),
        "harness_sessions": unit.harness_sessions, "revision": revision,
        "start": {
            "from": if last.is_some() { "eval" } else { "unit" },
            "eval_id": last.map(|l| l.eval_id.as_str()),
            "at": last.map(|l| str_of(&l.unit, "cutoff")), "commit": start.commit,
        },
        "cutoff": unit.cutoff,
        "messages": numbered("m", &unit.messages, last.map(|l| array_of(&l.unit, "messages"))),
        "replies": numbered("a", &unit.replies, last.map(|l| array_of(&l.unit, "replies"))),
        "checks": ran(&unit.checks, &tree["sha256"]),
        "files": files.found.into_values().collect::<Vec<_>>(),
        "unattributed": unit.unattributed, "gaps": gaps, "tree": tree,
    });
    Ok(Read { unit: record, repos: files.repos, contents: files.contents })
}

/// What an Eval's record keeps of its unit: what it covered, without the
/// words, which its brief holds.
pub(crate) fn scope(unit: &Value) -> Value {
    let mut scope = unit.clone();
    if let Some(all) = scope.as_object_mut() {
        for words in ["messages", "replies", "checks"] {
            all.remove(words);
        }
    }
    scope["tree"] = json!({"commit": unit["tree"]["commit"], "sha256": unit["tree"]["sha256"]});
    scope
}

/// The unit's own files that no longer hold what an Eval read.
pub(crate) fn changed_since(ws: &Workspace, unit: &Value) -> Vec<String> {
    array_of(unit, "files")
        .iter()
        .filter(|f| {
            let now = read_now(&ws.root.join(str_of(f, "path"))).ok().flatten();
            f["sha256"] != json!(now.as_deref().map(digest::sha256_bytes))
        })
        .map(|f| str_of(f, "path"))
        .collect()
}

/// A commit, and the repository it is in.
#[derive(Debug, Clone, PartialEq)]
pub struct Committed {
    pub root: PathBuf,
    pub commit: String,
}

/// The last commit of the unit's own changes, when its repository's HEAD
/// holds every one of its files as the Eval read it. None while any of them
/// is not committed, when they are in several repositories, or when nothing
/// changed.
pub(crate) fn committed(ws: &Workspace, unit: &Value) -> Option<Committed> {
    let files = array_of(unit, "files").iter().filter(|f| f["status"] != "unchanged");
    let mut root: Option<PathBuf> = None;
    let mut paths = Vec::new();
    for file in files {
        let full = ws.root.join(str_of(file, "path"));
        let folder = full.ancestors().skip(1).find(|d| d.is_dir())?.canonicalize().ok()?;
        let repo = evidence::git_root(&folder)?;
        match &root {
            Some(root) if *root != repo => return None,
            Some(_) => {}
            // Its settings may have changed since its files were read.
            None if evidence::git_root(&ws.root).as_ref() != Some(&repo)
                && !evidence::runs_nothing(&repo) =>
            {
                return None;
            }
            None => root = Some(repo.clone()),
        }
        let name = normal(&full).strip_prefix(&repo).ok()?.to_string_lossy().to_string();
        let held = evidence::blob_bytes(&repo, &[format!("HEAD:{name}")]).pop().flatten();
        if json!(held.as_deref().map(digest::sha256_bytes)) != file["sha256"] {
            return None;
        }
        paths.push(name);
    }
    let root = root?;
    let mut args = vec!["log", "--no-show-signature", "-1", "--format=%H", "HEAD", "--"];
    args.extend(paths.iter().map(String::as_str));
    let commit = git(&root, &args).ok()?.trim().to_string();
    (!commit.is_empty()).then_some(Committed { root, commit })
}

fn said(all: &[Said]) -> Vec<Value> {
    all.iter().map(Said::to_json).collect()
}

/// What was said, each with an id, and whether the last Eval read it.
fn numbered(prefix: &str, all: &[Said], read: Option<&[Value]>) -> Vec<Value> {
    let before = |s: &Said| {
        read.unwrap_or_default()
            .iter()
            .any(|r| r["at"] == s.at.as_str() && r["text"] == s.text.as_str())
    };
    all.iter()
        .enumerate()
        .map(|(n, s)| {
            json!({"id": format!("{prefix}{}", n + 1), "at": s.at, "by": s.by, "text": s.text,
                   "before": before(s)})
        })
        .collect()
}

/// The checks the unit's turns ran, each with whether it ran on the tree the
/// Eval reads (null: not known).
fn ran(checks: &[RanCheck], tree: &Value) -> Vec<Value> {
    checks
        .iter()
        .enumerate()
        .map(|(n, c)| {
            json!({"id": format!("ran_{}", n + 1), "at": c.at, "command": c.command,
                   "outcome": c.outcome.as_deref().unwrap_or("unknown"),
                   "same_tree": c.tree.as_ref().map(|t| *tree == json!(t))})
        })
        .collect()
}

/// The commit the project is at and the files that differ from it, by path
/// with their digests (null: gone).
fn tree_now(ws: &Workspace) -> Result<Value, EvalError> {
    let sha256 = tree(ws);
    let Some(commit) = sha256.as_ref().and_then(|_| commit_of(&ws.root, "HEAD").ok()) else {
        return Ok(json!({"commit": null, "sha256": sha256, "differs": {}}));
    };
    let changed = git(&ws.root, &["diff", "--name-only", "--relative", "-z", "HEAD", "--", "."])?;
    let untracked = git(&ws.root, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    let mut differs = serde_json::Map::new();
    for path in changed.split('\0').chain(untracked.split('\0')).filter(|p| !p.is_empty()) {
        let now = read_now(&ws.root.join(path)).ok().flatten();
        differs.insert(path.to_string(), json!(now.map(|b| digest::sha256_bytes(&b))));
    }
    Ok(json!({"commit": commit, "sha256": sha256, "differs": differs}))
}

// ---- files --------------------------------------------------------------------

/// A file as its repository has it.
struct Place {
    repo: String,
    root: PathBuf,
    rel: String,
}

impl Place {
    /// As an Eval names it: `<repo>/<rel>`, or `<rel>` in the project.
    fn shown(&self) -> String {
        if self.repo == "." { self.rel.clone() } else { format!("{}/{}", self.repo, self.rel) }
    }
}

/// Where a file is: in the project, or in another Git repository. The error
/// says why it is not read.
fn place(ws: &Workspace, path: &str) -> Result<Place, String> {
    let full = normal(&ws.root.join(path));
    // The file may be gone, and its folder with it.
    let folder = full
        .ancestors()
        .skip(1)
        .find(|d| d.is_dir())
        .and_then(|d| d.canonicalize().ok())
        .ok_or_else(|| format!("{path} is in no folder"))?;
    // One that stands in a folder of the project is another all the same.
    let mut between = full.ancestors().skip(1).take_while(|d| *d != ws.root);
    let (repo, root) = if full.starts_with(&ws.root) && !between.any(|d| d.join(".git").exists()) {
        (".".to_string(), ws.root.clone())
    } else {
        let root = evidence::git_root(&folder)
            .ok_or_else(|| format!("{path} is outside the project and in no Git repository"))?;
        if !evidence::runs_nothing(&root) {
            return Err(format!(
                "{path} is not read: its repository's own settings may start a program"
            ));
        }
        (evidence::relative(&ws.root, &root), root)
    };
    let rel = full
        .strip_prefix(&root)
        .ok()
        .filter(|_| folder.starts_with(&root))
        .ok_or_else(|| format!("{path} is reached through a link out of its repository"))?;
    Ok(Place { repo, rel: rel.to_string_lossy().to_string(), root })
}

/// `path` without `.` and `..`, read as text.
fn normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// A file's bytes as they are, None when it is not there. A link is the path
/// it names, as Git keeps it.
fn read_now(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    if meta.file_type().is_symlink() {
        let to = std::fs::read_link(path).map_err(|e| e.to_string())?;
        return Ok(Some(to.to_string_lossy().into_owned().into_bytes()));
    }
    if !meta.is_file() {
        return Err("it is not a file".into());
    }
    if meta.len() > KEEP_BYTES {
        return Err(format!("it is larger than {} MiB", KEEP_BYTES >> 20));
    }
    std::fs::read(path).map(Some).map_err(|e| e.to_string())
}

/// What a file held at the unit's start.
enum Before {
    Held(Vec<u8>),
    Absent,
    Unknown,
}

/// Where the unit's files start.
struct Began<'a> {
    ws: &'a Workspace,
    last: Option<&'a Last>,
    /// The commit the start is read at, in the project's repository.
    commit: Option<String>,
    /// What the caller said each file held when the unit began.
    given: BTreeMap<String, &'a Option<Vec<u8>>>,
}

impl<'a> Began<'a> {
    fn of(
        ws: &'a Workspace,
        unit: &'a Unit,
        last: Option<&'a Last>,
        gaps: &mut Vec<String>,
    ) -> Self {
        let named = match last {
            Some(l) => l.unit["tree"]["commit"].as_str().map(str::to_string),
            None => unit.start.commit.clone(),
        };
        let commit = named.as_deref().and_then(|c| commit_of(&ws.root, c).ok());
        if let (Some(c), None) = (&named, &commit) {
            gaps.push(format!("the commit the work started at, {c}, is not in the project"));
        }
        let mut given = BTreeMap::new();
        for f in &unit.start.files {
            match place(ws, &f.path) {
                Ok(p) => {
                    given.insert(p.shown(), &f.content);
                }
                Err(why) => gaps.push(why),
            }
        }
        Began { ws, last, commit, given }
    }

    /// What `place` held at the start, and what limits that answer.
    fn held(&self, place: &Place) -> (Before, Option<String>) {
        let shown = place.shown();
        let Some(last) = self.last else {
            return match self.given(&shown) {
                Before::Unknown => (self.committed(place), None),
                known => (known, None),
            };
        };
        if let Some(f) = array_of(&last.unit, "files").iter().find(|f| f["path"] == shown.as_str())
        {
            return self.kept(&last.eval_id, f);
        }
        // Not this work's at the last Eval: someone else may have changed it.
        let then = last.unit["tree"]["differs"].get(&shown).filter(|_| place.repo == ".");
        let Some(then) = then else {
            return match self.committed(place) {
                Before::Unknown => (self.given(&shown), None),
                known => (known, None),
            };
        };
        let given = self.given(&shown);
        let same = match &given {
            Before::Held(bytes) => *then == json!(digest::sha256_bytes(bytes)),
            Before::Absent => then.is_null(),
            Before::Unknown => false,
        };
        if same {
            return (given, None);
        }
        let gap = format!(
            "{shown} already held changes that were not this work's at its last Eval; they are \
             read as part of it"
        );
        (self.committed(place), Some(gap))
    }

    /// What the last Eval kept of a file, if it is still as it kept it.
    fn kept(&self, eval_id: &str, file: &Value) -> (Before, Option<String>) {
        let Some(path) = file["kept"].as_str() else { return (Before::Absent, None) };
        let bytes = std::fs::read(self.ws.rf_dir().join(format!("evals/{eval_id}/{path}")));
        match bytes {
            Ok(b) if file["sha256"] == json!(digest::sha256_bytes(&b)) => (Before::Held(b), None),
            _ => {
                let gap = format!("what {eval_id} kept of {} is gone", str_of(file, "path"));
                (Before::Unknown, Some(gap))
            }
        }
    }

    fn given(&self, shown: &str) -> Before {
        match self.given.get(shown) {
            Some(Some(bytes)) => Before::Held(bytes.clone()),
            Some(None) => Before::Absent,
            None => Before::Unknown,
        }
    }

    fn committed(&self, place: &Place) -> Before {
        let Some(commit) = self.commit.as_ref().filter(|_| place.repo == ".") else {
            return Before::Unknown;
        };
        let wanted = [format!("{commit}:./{}", place.rel)];
        match evidence::blob_bytes(&place.root, &wanted).pop().flatten() {
            Some(bytes) => Before::Held(bytes),
            None => Before::Absent,
        }
    }
}

/// The unit's own files, as [`Read`] keeps them.
struct Files {
    found: BTreeMap<String, Value>,
    repos: Vec<(String, PathBuf)>,
    contents: Vec<(String, Vec<u8>)>,
    /// What Git ignores in each repository, by its root.
    ignored: BTreeMap<PathBuf, Vec<String>>,
}

impl Files {
    fn read(ws: &Workspace, unit: &Unit, start: &Began, gaps: &mut Vec<String>) -> Files {
        let mut files = Files {
            found: BTreeMap::new(),
            repos: vec![(".".into(), ws.root.clone())],
            contents: Vec::new(),
            ignored: BTreeMap::new(),
        };
        for own in &unit.files {
            if let Err(why) = files.add(own, ws, start, gaps) {
                gaps.push(why);
            }
        }
        files
    }

    fn add(
        &mut self,
        own: &OwnFile,
        ws: &Workspace,
        start: &Began,
        gaps: &mut Vec<String>,
    ) -> Result<(), String> {
        let place = place(ws, &own.path)?;
        let shown = place.shown();
        // RingFrame's own records are never the work.
        if self.found.contains_key(&shown) || place.rel.starts_with(".fab7/rf/") {
            return Ok(());
        }
        if self.ignores(&place) {
            return Ok(());
        }
        let now = read_now(&place.root.join(&place.rel))
            .map_err(|why| format!("{shown} is not read: {why}"))?;
        let (before, limit) = start.held(&place);
        gaps.extend(limit);
        let status = match (&before, &now) {
            (Before::Unknown, None) => {
                return Err(format!("{shown} is gone, and what it held is not known"));
            }
            (Before::Unknown, Some(_)) => "start_unknown",
            (Before::Absent, None) => "unchanged",
            (Before::Absent, Some(_)) => "added",
            (Before::Held(_), None) => "deleted",
            (Before::Held(a), Some(b)) if a == b => "unchanged",
            (Before::Held(_), Some(_)) => "modified",
        };
        let n = self.repo(&place);
        let at = |side: &str| format!("files/{n}/{side}/{}", place.rel);
        let kept = now.as_ref().map(|_| at(if status == "start_unknown" { "u" } else { "b" }));
        self.found.insert(
            shown.clone(),
            json!({"path": shown, "repo": place.repo, "status": status, "shared": own.shared,
                   "sha256": now.as_deref().map(digest::sha256_bytes), "kept": kept}),
        );
        if let Before::Held(bytes) = before {
            self.contents.push((at("a"), bytes));
        }
        if let (Some(path), Some(bytes)) = (kept, now) {
            self.contents.push((path, bytes));
        }
        Ok(())
    }

    /// Whether Git ignores the file by now, which makes it nobody's work. It
    /// never ignores one it tracks.
    fn ignores(&mut self, place: &Place) -> bool {
        let ignored = self.ignored.entry(place.root.clone()).or_insert_with(|| {
            let args = ["ls-files", "-o", "-i", "--exclude-standard", "--directory", "-z"];
            let listed = git_bytes(&place.root, &args, &[0]).unwrap_or_default();
            let listed = String::from_utf8_lossy(&listed).into_owned();
            listed.split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect()
        });
        ignored.iter().any(|p| place.rel == *p || (p.ends_with('/') && place.rel.starts_with(p)))
    }

    fn repo(&mut self, place: &Place) -> usize {
        self.repos.iter().position(|(name, _)| *name == place.repo).unwrap_or_else(|| {
            self.repos.push((place.repo.clone(), place.root.clone()));
            self.repos.len() - 1
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{commit, eval_bench, message, reply, repo, session, tmp_dir, ws_for};

    #[test]
    fn the_commit_of_another_repository_is_not_looked_for_once_its_settings_name_a_program() {
        eval_bench(|ws| {
            let other = repo();
            let root = other.path().canonicalize().unwrap();
            commit(&root, &[("lib.txt", Some("new\n"))], "work");
            let unit = json!({"files": [{"path": root.join("lib.txt"), "status": "added",
                                         "sha256": digest::sha256_bytes(b"new\n")}]});
            assert!(committed(ws, &unit).is_some());
            // A file it lacks would be fetched, by the program its remote names.
            let ran = ws.root.join("ran");
            let runs = format!("touch {}; false", ran.display());
            let at = root.to_string_lossy();
            for (key, value) in [
                ("core.repositoryFormatVersion", "1"),
                ("extensions.partialClone", "origin"),
                ("remote.origin.url", &*at),
                ("remote.origin.promisor", "true"),
                ("remote.origin.uploadpack", &runs),
            ] {
                crate::testing::run(&["git", "-C", &at, "config", key, value]);
            }
            let blob = git(&root, &["rev-parse", "HEAD:lib.txt"]).unwrap();
            let (folder, name) = blob.trim().split_at(2);
            std::fs::remove_file(root.join(".git/objects").join(folder).join(name)).unwrap();
            assert!(committed(ws, &unit).is_none());
            assert!(!ran.exists());
        });
    }

    fn revision(ws: &Workspace, unit: &Unit) -> String {
        str_of(&read(ws, unit, None).unwrap().unit, "revision")
    }

    #[test]
    fn a_unit_with_no_id_or_nothing_in_it_is_refused() {
        eval_bench(|ws| {
            let code = |unit: &Unit| match read(ws, unit, None).err() {
                Some(EvalError::Ledger(l)) => l.code,
                _ => "read".into(),
            };
            assert_eq!(code(&Unit { id: " ".into(), ..session("s1") }), "eval.no_unit");
            assert_eq!(code(&Unit { id: "a|b".into(), ..session("s1") }), "eval.unit_id");
            assert_eq!(code(&session("s1")), "eval.empty_unit");
        });
    }

    #[test]
    fn a_session_that_only_replied_outside_git_pins_one_revision() {
        let dir = tmp_dir();
        let ws = ws_for(dir.path());
        let mut unit = session("s1");
        unit.messages = vec![message("Say what the project lacks.")];
        unit.replies = vec![reply("A LICENSE file.")];
        let first = revision(&ws, &unit);
        assert_eq!(first, revision(&ws, &unit));
        unit.replies.push(reply("And a README."));
        assert_ne!(first, revision(&ws, &unit));
    }

    #[test]
    fn a_file_git_ignores_by_now_is_nobodys_work() {
        eval_bench(|ws| {
            commit(&ws.root, &[("kept.log", Some("one\n"))], "tracked");
            for path in ["kept.log", "out/a.log", "notes.txt"] {
                let path = ws.root.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, "two\n").unwrap();
            }
            let mut unit = session("s1");
            let own = |path: &str| OwnFile { path: path.into(), shared: false };
            unit.files = vec![own("kept.log"), own("out/a.log"), own("notes.txt")];
            let paths = |unit: &Unit| -> Vec<String> {
                let read = read(ws, unit, None).unwrap().unit;
                array_of(&read, "files").iter().map(|f| str_of(f, "path")).collect()
            };
            assert_eq!(paths(&unit), ["kept.log", "notes.txt", "out/a.log"]);
            std::fs::write(ws.root.join(".gitignore"), "*.log\n").unwrap();
            assert_eq!(paths(&unit), ["kept.log", "notes.txt"], "a tracked file is still read");
        });
    }

    #[test]
    fn another_sessions_edit_leaves_the_revision_unchanged() {
        eval_bench(|ws| {
            commit(&ws.root, &[("mine.txt", Some("mine\n"))], "mine");
            let mut unit = session("s1");
            unit.files = vec![OwnFile { path: "mine.txt".into(), shared: false }];
            let first = read(ws, &unit, None).unwrap().unit;
            commit(&ws.root, &[("theirs.txt", Some("theirs\n"))], "theirs");
            std::fs::write(ws.root.join("README.md"), "theirs too\n").unwrap();
            let second = read(ws, &unit, None).unwrap().unit;
            assert_eq!(first["revision"], second["revision"]);
            assert_ne!(first["tree"], second["tree"], "the tree beside it has moved");
            std::fs::write(ws.root.join("mine.txt"), "changed\n").unwrap();
            assert_ne!(first["revision"], json!(revision(ws, &unit)));
        });
    }

    #[test]
    fn a_file_outside_any_repository_is_a_gap() {
        eval_bench(|ws| {
            let away = tmp_dir();
            let path = away.path().join("x.txt");
            std::fs::write(&path, "x\n").unwrap();
            let mut unit = session("s1");
            let own = |path: &str| OwnFile { path: path.into(), shared: false };
            unit.files = vec![own(&path.to_string_lossy()), own("README.md")];
            let read = read(ws, &unit, None).unwrap().unit;
            assert_eq!(array_of(&read, "files").len(), 1);
            assert!(str_of(&json!({"g": read["gaps"][0]}), "g").contains("no Git repository"));
        });
    }
}
