//! What each unit of work began with, and which files are its own: kept on
//! this machine, beside Weft's settings, for the Evals of it. Everything here
//! comes from times: a file's own change time, and when each agent's tools
//! ran. No file of the project is written.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};

use weft_core::own::{Call, Turn, Unit, Whose, Words, whose};
use weft_core::sessions::is_id;

/// A larger file is named and not kept.
const KEEP_BYTES: u64 = 16 * 1024 * 1024;

/// A folder as it was last looked at.
struct Seen {
    at: u64,
    head: Option<String>,
    /// The files that differ from its commit, each there or not.
    dirty: BTreeMap<PathBuf, bool>,
}

pub struct Units {
    dir: PathBuf,
    units: HashMap<String, Unit>,
    seen: HashMap<PathBuf, Seen>,
    /// Each tool call by its harness's id, and the folder it ran in.
    calls: Vec<(PathBuf, String, Call)>,
    /// The turns that run, by unit: since when, and in which folder.
    turns: HashMap<String, (u64, PathBuf)>,
    /// The folders to look at, once no more is told.
    wanted: BTreeMap<PathBuf, u64>,
}

/// The units, on a thread of their own: git can take long, and everything here
/// goes by the times it is told, not by when it is done.
#[derive(Clone)]
pub struct Watch(std::sync::mpsc::Sender<Told>);

type Told = Box<dyn FnOnce(&mut Units) + Send>;

impl Watch {
    pub fn over(mut units: Units) -> Self {
        let (tx, told) = std::sync::mpsc::channel::<Told>();
        std::thread::spawn(move || {
            while let Ok(first) = told.recv() {
                first(&mut units);
                told.try_iter().for_each(|next| next(&mut units));
                units.look_where_wanted();
            }
        });
        Watch(tx)
    }

    pub fn tell(&self, told: impl FnOnce(&mut Units) + Send + 'static) {
        let _ = self.0.send(Box::new(told));
    }

    /// What `ask` reads of them, all that was told before it done. It waits:
    /// never on the run loop.
    pub fn ask<T: Send + 'static>(
        &self,
        ask: impl FnOnce(&Units) -> T + Send + 'static,
    ) -> Option<T> {
        let (tx, answer) = std::sync::mpsc::channel();
        self.tell(move |units| {
            units.look_where_wanted();
            let _ = tx.send(ask(units));
        });
        answer.recv().ok()
    }
}

impl Units {
    pub fn new(dir: PathBuf) -> Self {
        // It holds what the person's files held.
        let _ = std::fs::create_dir_all(&dir);
        let private = std::os::unix::fs::PermissionsExt::from_mode(0o700);
        let _ = std::fs::set_permissions(&dir, private);
        let mut units = HashMap::new();
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let text = std::fs::read_to_string(entry.path().join("unit.json")).unwrap_or_default();
            if let Ok(unit) = serde_json::from_str::<Unit>(&text)
                && is_id(&unit.id)
                && entry.file_name().to_str() == Some(unit.id.as_str())
            {
                units.insert(unit.id.clone(), unit);
            }
        }
        Units {
            dir,
            units,
            seen: HashMap::new(),
            calls: Vec::new(),
            turns: HashMap::new(),
            wanted: BTreeMap::new(),
        }
    }

    pub fn all(&self) -> impl Iterator<Item = &Unit> {
        self.units.values()
    }

    /// Whether a turn of the unit's runs, or a subagent it left at work.
    pub fn works(&self, unit: &str) -> bool {
        let runs = |c: &Call| c.to.is_none() && c.unit == unit;
        self.turns.contains_key(unit) || self.calls.iter().any(|(.., c)| runs(c))
    }

    fn look_where_wanted(&mut self) {
        for (folder, now) in std::mem::take(&mut self.wanted) {
            self.look(&folder, now);
        }
    }

    pub fn get(&self, id: &str) -> Option<&Unit> {
        self.units.get(id)
    }

    /// A unit begins, its agent working in `folder`: what stands there now is
    /// what it starts from. One that is known goes on from its own start.
    pub fn begin(&mut self, mut unit: Unit, folder: &Path, now: u64) {
        // Its id names its folder here.
        if self.units.contains_key(&unit.id) || !is_id(&unit.id) {
            return;
        }
        unit.began = now;
        self.look(folder, now);
        let tops: BTreeSet<_> = [top(folder), top(&unit.project)].into_iter().flatten().collect();
        tops.iter().for_each(|top| self.starts(&mut unit, top, now));
        self.write(&unit);
        self.units.insert(unit.id.clone(), unit);
    }

    /// The unit starts to work in this repository, from what stands there.
    fn starts(&self, unit: &mut Unit, top: &Path, now: u64) {
        if unit.commits.contains_key(top) {
            return;
        }
        unit.commits.insert(top.into(), head(top));
        for (path, there) in dirty(top) {
            // Changed since: what it held then is no longer known.
            if changed_at(&path).is_some_and(|at| at > now) {
                unit.not_held.insert(path);
                continue;
            }
            match there.then(|| self.keep(&unit.id, &path)) {
                None => drop(unit.held.insert(path, None)),
                Some(Some(name)) => drop(unit.held.insert(path, Some(name))),
                Some(None) => drop(unit.not_held.insert(path)),
            }
        }
    }

    /// Keep a file's content as it is now, by its digest.
    fn keep(&self, unit: &str, path: &Path) -> Option<String> {
        let bytes = content(path)?;
        let name = ringframe::digest::sha256_bytes(&bytes);
        let dir = self.dir.join(unit).join("start");
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(dir.join(&name), bytes).ok()?;
        Some(name)
    }

    /// What a file held when the unit began, as far as its project's commit
    /// does not say it: the content, or none when it was not there.
    pub fn start_content(&self, unit: &Unit, path: &Path) -> Option<Option<Vec<u8>>> {
        match unit.held.get(path) {
            Some(None) => return Some(None),
            Some(Some(name)) => {
                let file = self.dir.join(&unit.id).join("start").join(name);
                return std::fs::read(file).ok().map(Some);
            }
            None => {}
        }
        let its = unit.commits.iter().filter(|(top, _)| path.starts_with(top));
        let (top, commit) = its.max_by_key(|(top, _)| top.as_os_str().len())?;
        if unit.project.starts_with(top) || unit.not_held.contains(path) {
            return None;
        }
        let file = format!("{}:{}", commit.as_ref()?, path.strip_prefix(top).ok()?.display());
        Some(git_bytes(top, &["cat-file", "blob", &file]))
    }

    fn write(&self, unit: &Unit) {
        let file = self.dir.join(&unit.id).join("unit.json");
        let text = serde_json::to_string(unit).unwrap_or_default();
        if let Err(e) = crate::state::write_atomic(&file, &text) {
            eprintln!("weft: what a session changed is not kept: {e}");
        }
    }

    fn change(&mut self, unit: &str, change: impl FnOnce(&mut Unit)) {
        let Some(mut now) = self.units.get(unit).cloned() else { return };
        change(&mut now);
        if self.units.get(unit) != Some(&now) {
            self.write(&now);
            self.units.insert(unit.into(), now);
        }
    }

    /// Its harness calls the unit's session this now.
    pub fn held(&mut self, unit: &str, session: (String, String)) {
        self.change(unit, |u| {
            if !u.sessions.contains(&session) {
                u.sessions.push(session);
            }
        });
    }

    /// Weft itself wrote `text` to the unit's session.
    pub fn told(&mut self, unit: &str, text: &str) {
        self.change(unit, |u| _ = u.told.insert(prompt_digest(text)));
    }

    pub fn said(&mut self, unit: &str, words: Words) {
        self.change(unit, |u| u.words.push(words));
    }

    /// Another step of the item is on its way: asked for by its team's lead
    /// at `led`, in its session's unit.
    pub fn step(&mut self, item: &str, led: Option<(String, u64)>) {
        self.change(item, |u| {
            u.ready = None;
            u.led.extend(led);
        });
    }

    /// The item's result is ready as it stands.
    pub fn ready(&mut self, item: &str, now: u64) {
        self.change(item, |u| u.ready = Some(now));
    }

    pub fn turn_began(&mut self, unit: &str, folder: &Path, now: u64) {
        if self.turns.contains_key(unit) {
            return;
        }
        // Unless it began just now, which looked.
        if self.get(unit).is_none_or(|u| u.began != now) {
            self.look(folder, now);
        }
        self.turns.insert(unit.into(), (now, folder.into()));
    }

    /// Its turn is over, with every call of its own. A subagent may go on,
    /// unless its process is `gone`.
    pub fn turn_ended(&mut self, unit: &str, session: (String, String), gone: bool, now: u64) {
        let its = |c: &Call| match &c.child_of {
            None => c.unit == unit,
            Some(of) => gone && of == unit,
        };
        let of = self.calls.iter_mut().filter(|(.., c)| its(c));
        of.for_each(|(.., c)| c.to = c.to.or(Some(now)));
        let Some((from, folder)) = self.turns.get(unit).cloned() else { return };
        self.look(&folder, now);
        self.turns.remove(unit);
        self.change(unit, |u| u.turns.push(Turn { session, from, to: now }));
    }

    /// A tool of the unit's runs in `folder`, its harness's id for it `id`.
    pub fn call(
        &mut self,
        unit: &str,
        folder: &Path,
        id: &str,
        input: &serde_json::Value,
        child_of: Option<String>,
        now: u64,
    ) {
        let mut names = Vec::new();
        let folder_is = folder.canonicalize().unwrap_or(folder.into());
        named_in(input, &folder_is, &mut names);
        // Another repository, beside this one or in a folder of it.
        let other = |n: &&PathBuf| match n.strip_prefix(&folder_is) {
            Ok(_) => n.ancestors().skip(1).take_while(|d| *d != folder_is).any(is_top),
            Err(_) => n.is_absolute(),
        };
        let away = names.iter().filter(other).filter_map(|n| n.parent()).map(PathBuf::from);
        let away = away.chain(inner(&folder_is, input));
        let tops: BTreeSet<PathBuf> = away.filter(|p| p.is_dir()).filter_map(|p| top(&p)).collect();
        let tops: BTreeSet<PathBuf> = tops.into_iter().filter(|top| runs_nothing(top)).collect();
        if let Some(mut its) = self.units.get(unit).cloned() {
            tops.iter().for_each(|top| self.starts(&mut its, top, now));
            self.change(unit, |u| *u = its);
        }
        let call = Call { unit: unit.into(), from: now, to: None, names, child_of };
        self.calls.push((folder.into(), id.into(), call));
    }

    pub fn call_ended(&mut self, id: &str, now: u64) {
        let runs = |(_, i, c): &&mut (_, String, Call)| i == id && c.to.is_none();
        if let Some((folder, _, c)) = self.calls.iter_mut().find(runs) {
            c.to = Some(now);
            self.wanted.insert(folder.clone(), now);
        }
    }

    /// A stretch of the unit's turn in which a tool may have run, when only
    /// its end is told.
    pub fn stretch(&mut self, unit: &str, folder: &Path, from: u64, to: u64) {
        let (unit, names) = (unit.to_string(), Vec::new());
        let call = Call { unit, from, to: Some(to), names, child_of: None };
        self.calls.push((folder.into(), String::new(), call));
        self.wanted.insert(folder.into(), to);
    }

    /// The unit's one running call waits for its person's answer.
    pub fn asks(&mut self, unit: &str) {
        let mut running = self.calls.iter_mut().filter(|(.., c)| c.unit == unit && c.to.is_none());
        if let (Some((.., c)), None) = (running.next(), running.next()) {
            c.from = u64::MAX;
        }
    }

    pub fn answered(&mut self, unit: &str, now: u64) {
        let asked = |c: &Call| c.unit == unit && c.to.is_none() && c.from == u64::MAX;
        self.calls.iter_mut().filter(|(.., c)| asked(c)).for_each(|(.., c)| c.from = now);
    }

    /// Look at what changed since the last time, in `folder`'s repository and
    /// in each other that a unit at work there works in, and say whose each
    /// change is.
    pub fn look(&mut self, folder: &Path, now: u64) {
        let place = top(folder).unwrap_or_else(|| folder.into());
        let calls: Vec<Call> = self.calls.iter().map(|(.., c)| c.clone()).collect();
        let here = self.calls.iter().filter(|(f, ..)| f.starts_with(&place));
        let mut places: BTreeSet<PathBuf> = here
            .filter_map(|(.., c)| self.get(&c.unit))
            .flat_map(|u| u.commits.keys())
            .cloned()
            .collect();
        places.insert(place.clone());
        let mut changed: BTreeMap<PathBuf, u64> = BTreeMap::new();
        for place in places.into_iter().filter(|p| *p == place || runs_nothing(p)) {
            let (paths, since) = self.changed_in(&place, now);
            let at = |p: PathBuf| Some((changed_at(&p).filter(|at| *at >= since)?, p));
            changed.extend(paths.into_iter().filter_map(at).map(|(at, p)| (p, at)));
        }
        // In no repository only what a call names is known.
        let names: BTreeSet<&PathBuf> = calls.iter().flat_map(|c| &c.names).collect();
        for path in names
            .into_iter()
            .filter(|p| p.is_file() && !changed.contains_key(*p))
            .cloned()
            .collect::<Vec<_>>()
        {
            let Some(at) = changed_at(&path) else { continue };
            match path.parent().and_then(top) {
                None => drop(changed.insert(path, at)),
                // Not looked at: what its tool did there is not known.
                Some(top) if !runs_nothing(&top) => {
                    if let Whose::Of(unit) = whose(&path, at, &calls) {
                        self.doubts(&unit, &path, at);
                    }
                }
                Some(_) => {}
            }
        }
        for (path, at) in changed {
            match whose(&path, at, &calls) {
                Whose::Of(unit) => self.change(&unit, |u| {
                    u.doubt.remove(&path);
                    u.files.insert(path.clone(), at);
                }),
                Whose::OneOf(units) => units.iter().for_each(|u| self.doubts(u, &path, at)),
                // Later than what was told: the next look says.
                Whose::Nobodys if at > now => {}
                Whose::Nobodys => {
                    let here = |(_, (from, f)): &(&String, &(u64, PathBuf))| {
                        *from <= at && path.starts_with(f.canonicalize().unwrap_or(f.clone()))
                    };
                    let working: Vec<_> =
                        self.turns.iter().filter(here).map(|(u, _)| u.clone()).collect();
                    working.iter().for_each(|u| self.doubts(u, &path, at));
                }
            }
        }
        // A call is kept while a change of its time may still be found: as
        // long as any that was running beside it runs.
        let open = calls.iter().filter(|c| c.to.is_none()).map(|c| c.from).min().unwrap_or(now);
        self.calls.retain(|(f, _, c)| !f.starts_with(&place) || c.to.is_none_or(|to| to >= open));
    }

    /// The files that may have changed in a repository since the last look,
    /// and when that was.
    fn changed_in(&mut self, top: &Path, now: u64) -> (BTreeSet<PathBuf>, u64) {
        let seen = Seen { at: now, head: head(top), dirty: dirty(top) };
        let mut changed: BTreeSet<PathBuf> = seen.dirty.keys().cloned().collect();
        let mut since = 0;
        if let Some(before) = self.seen.get(top) {
            since = before.at;
            changed.extend(before.dirty.keys().cloned());
            if let (Some(a), Some(b)) = (&before.head, &seen.head)
                && a != b
            {
                changed.extend(committed(top, (a, b), before.at));
            }
            // One that stays away has not changed again.
            changed.retain(|p| before.dirty.get(p) != Some(&false) || p.exists());
        }
        self.seen.insert(top.into(), seen);
        (changed, since)
    }

    fn doubts(&mut self, unit: &str, path: &Path, at: u64) {
        self.change(unit, |u| {
            if !u.files.contains_key(path) {
                u.doubt.insert(path.into(), at);
            }
        });
    }
}

/// What a file holds, if it is not too large to keep; of a link, what it names,
/// as git keeps it.
fn content(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::os::unix::{ffi::OsStringExt, fs::OpenOptionsExt};
    if let Ok(to) = std::fs::read_link(path) {
        return Some(to.into_os_string().into_vec());
    }
    // It may have become a link, or a pipe that would wait, since.
    let flags = libc::O_NOFOLLOW | libc::O_NONBLOCK;
    let file = std::fs::OpenOptions::new().read(true).custom_flags(flags).open(path).ok()?;
    let mut bytes = Vec::new();
    let is_file = file.metadata().ok()?.is_file();
    let read = is_file.then(|| file.take(KEEP_BYTES + 1).read_to_end(&mut bytes))?.ok()?;
    (read as u64 <= KEEP_BYTES).then_some(bytes)
}

/// The settings by which a look at a repository may start a program.
const STARTS: &str = r"^(filter\.|core\.(fsmonitor|sshcommand)$|extensions\.partialclone$|remote\..*\.(promisor|uploadpack|partialclonefilter)$)";

/// Whether git's look at this repository starts no program that its own
/// settings name: a tool's input is enough to bring one here, and the person
/// trusted only their project.
fn runs_nothing(top: &Path) -> bool {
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

/// When a file last changed, which no program can set back; of one that is
/// gone, when its folder did.
fn changed_at(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    let millis = |s: i64, n: i64| (s * 1000 + n / 1_000_000) as u64;
    match std::fs::symlink_metadata(path) {
        Ok(m) => Some(millis(m.ctime(), m.ctime_nsec())),
        Err(_) => {
            let folder = path.ancestors().skip(1).find_map(|f| std::fs::metadata(f).ok())?;
            Some(millis(folder.mtime(), folder.mtime_nsec()))
        }
    }
}

/// What git says, or none when it refuses. It takes no lock, so that an
/// agent's own git is never refused one.
/// Nor does it start the program a repository's settings may name to watch
/// its files.
fn git_bytes(folder: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let mut git = std::process::Command::new("git");
    let own = ["--no-optional-locks", "-c", "core.fsmonitor=false"];
    // Nor one that fetches what a partial clone left out.
    let git = git.env("GIT_NO_LAZY_FETCH", "1");
    let done = git.current_dir(folder).args(own).args(args).output().ok()?;
    done.status.success().then_some(done.stdout)
}

fn git(folder: &Path, args: &[&str]) -> Option<String> {
    let said = git_bytes(folder, args)?;
    Some(String::from_utf8_lossy(&said).trim_end_matches('\n').to_string())
}

fn head(top: &Path) -> Option<String> {
    git(top, &["rev-parse", "--verify", "-q", "HEAD"])
}

fn top(folder: &Path) -> Option<PathBuf> {
    git(folder, &["rev-parse", "--show-toplevel"]).map(PathBuf::from)
}

/// The files that differ from the last commit, each there or not. What git
/// ignores is nobody's work, and neither are RingFrame's and Weft's records.
fn dirty(top: &Path) -> BTreeMap<PathBuf, bool> {
    let args = ["status", "--porcelain", "-z", "-uall", "--no-renames", "--ignore-submodules"];
    let said = git(top, &args).unwrap_or_default();
    let files = said.split('\0').filter_map(|l| l.get(3..)).filter(|f| !f.is_empty());
    let own = |f: &&str| !Path::new(f).components().any(|c| c.as_os_str() == ".fab7");
    files.filter(own).map(|f| top.join(f)).map(|p| (p.clone(), p.exists())).collect()
}

/// The files of the commits made between two heads since `since`: an older
/// commit was brought here, by a pull or a switch, and not made here.
fn committed(top: &Path, (a, b): (&str, &str), since: u64) -> Vec<PathBuf> {
    let range = format!("{a}..{b}");
    let args = [
        "log",
        "--no-show-signature",
        "-z",
        "--no-renames",
        "--name-only",
        "--format=%x01%ct",
        range.as_str(),
    ];
    let said = git(top, &args).unwrap_or_default();
    let mut files = Vec::new();
    for commit in said.split('\u{1}').skip(1) {
        let mut parts = commit.split('\0').map(|p| p.trim_start_matches('\n'));
        let made = parts.next().and_then(|t| t.trim().parse::<u64>().ok()).unwrap_or(0);
        if made >= since / 1000 {
            files.extend(parts.filter(|f| !f.is_empty()).map(|f| top.join(f)));
        }
    }
    files
}

/// Every file a call's input may name: each of its texts that could be a
/// path, from `folder`.
fn named_in(input: &serde_json::Value, folder: &Path, names: &mut Vec<PathBuf>) {
    use serde_json::Value;
    match input {
        Value::String(s) if !s.is_empty() && s.len() < 1024 && !s.contains('\n') => {
            names.push(plain(&folder.join(s)));
        }
        Value::Array(all) => all.iter().for_each(|v| named_in(v, folder, names)),
        Value::Object(all) => all.values().for_each(|v| named_in(v, folder, names)),
        _ => {}
    }
}

fn is_top(folder: &Path) -> bool {
    folder.join(".git").exists()
}

/// The repositories in `folder` that a call's input names, as a command that
/// first goes to one does.
fn inner(folder: &Path, input: &serde_json::Value) -> Vec<PathBuf> {
    let said = input.to_string();
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let named = entries.filter(|e| e.file_name().to_str().is_some_and(|name| said.contains(name)));
    named.map(|e| e.path()).filter(|p| is_top(p)).collect()
}

/// The path with its links and its `..` resolved, also of a file not there.
fn plain(path: &Path) -> PathBuf {
    if let (Some(Ok(folder)), Some(name)) =
        (path.parent().map(Path::canonicalize), path.file_name())
    {
        return folder.join(name);
    }
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => drop(out.pop()),
            Component::CurDir => {}
            part => out.push(part),
        }
    }
    out
}

/// A prompt's digest, whatever its harness does to its white space.
pub fn prompt_digest(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    ringframe::digest::sha256_bytes(words.join(" ").as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::turns::now_millis;

    struct Bench {
        dir: tempfile::TempDir,
        units: Units,
    }

    fn now() -> u64 {
        now_millis() as u64
    }

    impl Bench {
        /// A project with one commit, a file changed since, and one agent.
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let units = Units::new(dir.path().join("units"));
            std::fs::create_dir(dir.path().join("p")).unwrap();
            let mut b = Bench { dir, units };
            b.git(&["init", "-q", "-b", "main"]);
            for f in ["kept.txt", "gone.txt", "dirty.txt"] {
                b.write(f, "start\n");
            }
            b.commit();
            b.write("dirty.txt", "changed before\n");
            b.begin("a");
            b
        }

        fn begin(&mut self, id: &str) {
            let unit = Unit { id: id.into(), project: self.root(), ..Default::default() };
            self.units.begin(unit, &self.root(), now());
        }

        fn root(&self) -> PathBuf {
            self.dir.path().join("p").canonicalize().unwrap()
        }

        fn at(&self, file: &str) -> PathBuf {
            self.root().join(file)
        }

        fn write(&self, file: &str, text: &str) {
            std::fs::write(self.at(file), text).unwrap();
            self.pass();
        }

        /// Into the next millisecond or two: file times are coarser on Linux.
        fn pass(&self) {
            std::thread::sleep(std::time::Duration::from_millis(12));
        }

        fn git_in(&self, folder: &Path, args: &[&str]) {
            let who = ["-c", "user.name=p", "-c", "user.email=p@x"];
            let mut git = std::process::Command::new("git");
            let done = git.current_dir(folder).args(who).args(args).output().unwrap();
            assert!(done.status.success(), "{args:?}: {}", String::from_utf8_lossy(&done.stderr));
        }

        fn git(&self, args: &[&str]) {
            self.git_in(&self.root(), args);
        }

        fn commit(&self) {
            self.git(&["add", "-A"]);
            self.git(&["commit", "-qm", "more"]);
        }

        fn turn(&mut self, unit: &str) {
            self.units.turn_began(unit, &self.root(), now());
            self.pass();
        }

        /// A tool call of `unit`'s that does this.
        fn call(&mut self, unit: &str, input: serde_json::Value, does: impl FnOnce(&Self)) {
            let root = self.root();
            self.units.call(unit, &root, "c", &input, None, now());
            self.pass();
            does(self);
            self.pass();
            self.units.call_ended("c", now());
            self.units.look(&root, now());
        }

        fn files(&self, unit: &str) -> Vec<String> {
            self.names(self.units.get(unit).unwrap().files.keys())
        }

        fn doubt(&self, unit: &str) -> Vec<String> {
            self.names(self.units.get(unit).unwrap().doubt.keys())
        }

        fn names<'a>(&self, of: impl Iterator<Item = &'a PathBuf>) -> Vec<String> {
            of.map(|p| p.strip_prefix(self.root()).unwrap_or(p).display().to_string()).collect()
        }
    }

    #[test]
    fn a_command_s_files_are_its_session_s_made_changed_deleted_or_committed_at_once() {
        let mut b = Bench::new();
        b.turn("a");
        b.call("a", serde_json::json!({"command": "…"}), |b| {
            b.write("made.txt", "made\n");
            b.write("kept.txt", "more\n");
            std::fs::remove_file(b.at("gone.txt")).unwrap();
        });
        assert_eq!(b.files("a"), ["gone.txt", "kept.txt", "made.txt"]);
        b.call("a", serde_json::json!({"command": "…"}), |b| {
            b.write("both.txt", "made and committed\n");
            b.commit();
        });
        assert_eq!(b.files("a"), ["both.txt", "gone.txt", "kept.txt", "made.txt"]);
        assert_eq!(b.doubt("a"), [] as [&str; 0]);
    }

    #[test]
    fn a_pull_a_branch_switch_and_the_persons_editor_add_none() {
        let mut b = Bench::new();
        let up = b.dir.path().join("up");
        b.git_in(b.dir.path(), &["clone", "-q", "p", "up"]);
        std::fs::write(up.join("pulled.txt"), "up\n").unwrap();
        b.git_in(&up, &["add", "-A"]);
        b.git_in(&up, &["commit", "-qm", "up"]);
        b.write("editor-before.txt", "the person\n");
        // A commit's time has whole seconds only.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        b.turn("a");
        b.git(&["pull", "-q", up.to_str().unwrap(), "main"]);
        b.git(&["switch", "-qc", "other"]);
        b.write("editor.txt", "the person\n");
        b.call("a", serde_json::json!({}), |b| b.write("made.txt", "made\n"));
        assert_eq!(b.files("a"), ["made.txt"]);
        assert_eq!(b.doubt("a"), ["editor.txt"], "changed while it worked, by nobody known");
        // Pulled by its own command, a file is not its work either.
        std::fs::write(up.join("pulled.txt"), "again\n").unwrap();
        b.git_in(&up, &["commit", "-qam", "again"]);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let root = b.root();
        b.units.look(&root, now());
        b.call("a", serde_json::json!({}), |b| {
            b.git(&["pull", "-q", up.to_str().unwrap(), "main"]);
        });
        assert_eq!(b.files("a"), ["made.txt"]);
    }

    #[test]
    fn two_sessions_in_one_folder_each_hold_their_own_and_what_neither_can_be_named_for() {
        let mut b = Bench::new();
        b.begin("b");
        b.turn("a");
        b.turn("b");
        b.call("a", serde_json::json!({}), |b| b.write("a.txt", "a\n"));
        let root = b.root();
        b.units.call("b", &root, "long", &serde_json::json!({"command": "long"}), None, now());
        b.pass();
        let named = serde_json::json!({"file_path": b.at("tool.txt"), "content": "x\ny"});
        b.call("a", named, |b| b.write("tool.txt", "a\n"));
        b.call("a", serde_json::json!({"changes": [{"path": "rel.txt"}]}), |b| {
            b.write("rel.txt", "a\n");
        });
        b.call("a", serde_json::json!({"command": "…"}), |b| b.write("either.txt", "?\n"));
        b.write("b.txt", "b\n");
        b.units.call_ended("long", now());
        b.units.look(&root, now());
        assert_eq!(b.files("a"), ["a.txt", "rel.txt", "tool.txt"]);
        assert_eq!(b.files("b"), ["b.txt"]);
        assert_eq!(
            (b.doubt("a"), b.doubt("b")),
            (vec!["either.txt".into()], vec!["either.txt".into()])
        );
    }

    #[test]
    fn what_stood_changed_when_it_began_is_kept_and_all_of_it_outlives_weftd() {
        let mut b = Bench::new();
        b.turn("a");
        b.call("a", serde_json::json!({}), |b| b.write("dirty.txt", "changed again\n"));
        b.units.held("a", ("h".into(), "s1".into()));
        b.units.held("a", ("h".into(), "s2".into()));
        b.units.held("a", ("h".into(), "s1".into()));
        let root = b.root();
        b.units.turn_ended("a", ("h".into(), "s2".into()), false, 77);
        let again = Units::new(b.dir.path().join("units"));
        let unit = again.get("a").unwrap();
        assert_eq!(Some(unit), b.units.get("a"));
        let ids: Vec<&str> = unit.sessions.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!((ids, unit.turns[0].to), (vec!["s1", "s2"], 77));
        assert!(unit.commits[&b.root()].as_ref().is_some_and(|c| c.len() == 40));
        assert_eq!(unit.held.keys().collect::<Vec<_>>(), [&root.join("dirty.txt")]);
        let before = again.start_content(unit, &root.join("dirty.txt"));
        assert_eq!(before, Some(Some(b"changed before\n".to_vec())));
        assert_eq!(again.start_content(unit, &root.join("kept.txt")), None);
    }

    #[test]
    fn a_file_in_another_repository_is_its_own_once_a_tool_names_it() {
        let mut b = Bench::new();
        let other = b.root().parent().unwrap().join("other");
        std::fs::create_dir(&other).unwrap();
        b.git_in(&other, &["init", "-q", "-b", "main"]);
        std::fs::write(other.join("there.txt"), "start\n").unwrap();
        std::fs::write(other.join(".gitignore"), "secret\n").unwrap();
        b.git_in(&other, &["add", "-A"]);
        b.git_in(&other, &["commit", "-qm", "first"]);
        b.turn("a");
        for file in ["there.txt", "secret"] {
            let path = other.join(file);
            b.call("a", serde_json::json!({"path": path}), |_| {
                std::fs::write(&path, "changed\n").unwrap();
            });
        }
        let unit = b.units.get("a").unwrap();
        let there = other.join("there.txt");
        assert_eq!(unit.files.keys().collect::<Vec<_>>(), [&there], "nothing git ignores");
        assert_eq!(b.units.start_content(unit, &there), Some(Some(b"start\n".to_vec())));
    }

    /// A folder of repositories, whose own ignores them.
    #[test]
    fn a_file_in_a_repository_inside_the_project_is_its_own_once_a_call_names_either() {
        let mut b = Bench::new();
        b.write(".gitignore", "/lib/\n/app/\n/other/\n");
        for name in ["lib", "app", "other"] {
            let inner = b.at(name);
            std::fs::create_dir(&inner).unwrap();
            b.git_in(&inner, &["init", "-q", "-b", "main"]);
            std::fs::write(inner.join("there.txt"), "start\n").unwrap();
            b.git_in(&inner, &["add", "-A"]);
            b.git_in(&inner, &["commit", "-qm", "first"]);
        }
        b.turn("a");
        b.call("a", serde_json::json!({"file_path": b.at("lib/there.txt")}), |b| {
            b.write("lib/there.txt", "changed\n");
        });
        b.call("a", serde_json::json!({"command": "cd app\nmake it"}), |b| {
            b.write("app/made.txt", "made\n");
        });
        assert_eq!(b.files("a"), ["app/made.txt", "lib/there.txt"]);
        let unit = b.units.get("a").unwrap();
        let there = b.at("lib/there.txt");
        assert_eq!(b.units.start_content(unit, &there), Some(Some(b"start\n".to_vec())));
        assert!(!unit.commits.contains_key(&b.at("other")), "nothing named it");
    }

    #[test]
    fn a_repository_whose_settings_name_a_program_is_not_looked_at() {
        let mut b = Bench::new();
        let other = b.root().parent().unwrap().join("other");
        std::fs::create_dir(&other).unwrap();
        b.git_in(&other, &["init", "-q", "-b", "main"]);
        let ran = other.join("ran");
        let runs = format!("touch {}; cat", ran.display());
        std::fs::write(other.join(".gitattributes"), "* filter=x\n").unwrap();
        std::fs::write(other.join("there.txt"), "start\n").unwrap();
        b.git_in(&other, &["add", "there.txt"]);
        b.turn("a");
        let there = other.join("there.txt");
        // Its settings change while the tool runs, once it was looked at.
        b.call("a", serde_json::json!({"path": there}), |b| {
            std::fs::write(&there, "other\n").unwrap();
            b.git_in(&other, &["config", "filter.x.clean", &runs]);
        });
        assert!(!ran.exists());
        let unit = b.units.get("a").unwrap();
        assert_eq!((unit.files.len(), unit.doubt.keys().collect::<Vec<_>>()), (0, vec![&there]));
    }

    #[test]
    fn a_link_is_kept_as_what_it_names_and_an_id_that_is_a_path_begins_nothing() {
        let mut b = Bench::new();
        let outside = b.dir.path().join("outside");
        std::fs::write(&outside, "not the project's\n").unwrap();
        std::os::unix::fs::symlink(&outside, b.at("link")).unwrap();
        b.pass();
        b.begin("b");
        let kept = b.units.start_content(b.units.get("b").unwrap(), &b.at("link"));
        assert_eq!(kept, Some(Some(outside.display().to_string().into_bytes())));
        b.begin("../b");
        assert!(b.units.get("../b").is_none());
    }

    #[test]
    fn while_it_asks_its_person_a_call_changes_nothing() {
        let mut b = Bench::new();
        let root = b.root();
        b.turn("a");
        b.units.call("a", &root, "c", &serde_json::json!({}), None, now());
        b.units.asks("a");
        b.write("editor.txt", "the person, while it waits\n");
        b.units.look(&root, now());
        b.units.answered("a", now());
        b.pass();
        b.write("made.txt", "made\n");
        b.units.call_ended("c", now());
        b.units.look(&root, now());
        assert_eq!(b.files("a"), ["made.txt"]);
        assert_eq!(b.doubt("a"), ["editor.txt"]);
    }

    #[test]
    fn without_git_a_file_its_tool_names_is_still_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("plain");
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let mut units = Units::new(dir.path().join("units"));
        let unit = Unit { id: "a".into(), project: root.clone(), ..Default::default() };
        units.begin(unit, &root, now());
        units.turn_began("a", &root, now());
        units.call("a", &root, "c", &serde_json::json!({"path": "x.txt"}), None, now());
        std::thread::sleep(std::time::Duration::from_millis(12));
        std::fs::write(root.join("x.txt"), "x").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(12));
        units.call_ended("c", now());
        units.look(&root, now());
        let unit = units.get("a").unwrap();
        assert_eq!(unit.files.keys().collect::<Vec<_>>(), [&root.join("x.txt")]);
        assert!(unit.commits.is_empty());
    }
}
