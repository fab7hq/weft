//! Making a team with the person's own agent: Weft opens their harness in a
//! pane and types it the `weave` skill, which interviews them and writes the
//! team's folder. A new team is a draft until the person saves it; Test runs
//! one round of it, and Save starts it, or has the running team take the
//! change. What a making pane made is shown beside it, in its weave's view.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::weave::{home_of, read_folder_problems};
use super::{Answer, Session};

/// How often a making pane's folders are read again while it works.
const READ_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// A pane Weft opened with the `weave` skill.
pub(super) struct Making {
    pub pane: u32,
    /// The team it changes; none for a new team.
    pub change: Option<String>,
    /// Each weave folder's files when it opened, by weave: the one it
    /// changes, or, for a new team, every folder there was.
    pub before: BTreeMap<String, Vec<(String, String)>>,
    /// When its folders were last read.
    pub read: std::time::Instant,
    /// The running team it changes was stopped for a test round: it runs
    /// again, as it was, unless the change is saved.
    pub stopped: bool,
}

impl Making {
    /// The team it makes or changes, once its folder is there: a new team's
    /// is the first folder that was not there when it opened.
    fn weave(&self, names: &[&String]) -> Option<String> {
        match &self.change {
            Some(name) => Some(name.clone()),
            None => {
                names.iter().find(|n| !self.before.contains_key(n.as_str())).map(|n| n.to_string())
            }
        }
    }
}

impl Session {
    /// `weave make`: the person's agent on `harness`, a new session handed
    /// the `weave` skill as that harness names a skill. Its first prompt is
    /// the skill alone, so the person's first line names the pane.
    pub(super) fn make_weave(
        &mut self,
        folder: &Path,
        harness: &str,
        change: Option<String>,
    ) -> Answer {
        let root = match &change {
            Some(name) => match home_of(folder, name) {
                Some(root) => root,
                None => {
                    let why =
                        format!("no .fab7/weaves/{name}/team.md in {} or above", folder.display());
                    return Answer::No("unknown_weave", why);
                }
            },
            None => folder.to_path_buf(),
        };
        let at = self.project_at(root);
        let root = self.projects[at].root.clone();
        // A draft goes on in the session that made it, while its app can
        // resume it; else a new one changes it.
        let made = change.as_deref().and_then(|n| draft_session(&root, n));
        let resumable = |(h, id): &(String, String)| self.projects[at].roster.index.goes_on(h, id);
        if let (Some((h, id)), Some(name)) = (made.filter(resumable), &change) {
            let pane = match self.agent_start(at, &h, Some(id.clone()), &root, (Vec::new(), None)) {
                Ok(pane) => pane,
                Err(no) => return no,
            };
            self.remake(at, pane, &h, &id);
            return Answer::Ok(json!({"pane": pane, "change": name}));
        }
        let Some(h) = self.projects[at].known.harnesses.find(harness) else {
            return Answer::No("unknown_harness", format!("no harness {harness} here"));
        };
        let skill = h.skills.as_ref().map_or_else(|| "weave".into(), |s| s.plugin("weave"));
        let names: Vec<String> = match &change {
            Some(name) => vec![name.clone()],
            None => self.projects[at].teams.shown.folders.keys().cloned().collect(),
        };
        let before = names
            .into_iter()
            .map(|n| {
                let files = super::weave_setup::folder_files(&root, &n);
                (n, files)
            })
            .collect();
        let pane = match self.agent_start(at, harness, None, &root, (Vec::new(), None)) {
            Ok(pane) => pane,
            Err(no) => return no,
        };
        let Some(id) = super::headless::new_id() else {
            return Answer::No(
                "failed",
                "the system gave no randomness for the message's id".into(),
            );
        };
        if let Err(e) = self.send_to(at, pane, (id, skill), false) {
            return Answer::No("not_kept", format!("the skill's prompt cannot be kept: {e}"));
        }
        let read = std::time::Instant::now();
        let making = Making { pane, change: change.clone(), before, read, stopped: false };
        self.projects[at].teams.making.push(making);
        self.tell_weaves(at);
        Answer::Ok(json!({"pane": pane, "change": change}))
    }

    /// `weft weave making`, from a pane: what Weft opened it to make.
    pub(super) fn making_of(&self, pane: Option<u32>, token: Option<&str>) -> Answer {
        match self.making_by(pane, token) {
            Some(Making { change: Some(name), .. }) => {
                Answer::Ok(json!({"kind": "change", "weave": name}))
            }
            Some(_) => Answer::Ok(json!({"kind": "new"})),
            None => Answer::No("not_making", "Weft did not open this pane to make a team".into()),
        }
    }

    /// The making of the pane a call came from, its token proving it.
    fn making_by(&self, pane: Option<u32>, token: Option<&str>) -> Option<&Making> {
        pane.zip(token.filter(|t| !t.is_empty())).and_then(|(pane, token)| {
            self.projects.iter().filter(|p| !p.closed).find_map(|p| {
                p.roster.agents.iter().find(|a| a.is(pane, token))?;
                p.teams.making.iter().find(|m| m.pane == pane)
            })
        })
    }

    /// The making of a weave of project `at`, once its folder is there.
    pub(super) fn making_of_weave(&self, at: usize, name: &str) -> Option<usize> {
        let p = &self.projects[at];
        let names: Vec<&String> = p.teams.shown.folders.keys().collect();
        p.teams.making.iter().position(|m| m.weave(&names).as_deref() == Some(name))
    }

    /// `weft weave status`: a weave as clients are shown it, its folder read
    /// now.
    pub(super) fn weave_status(&mut self, folder: &Path, name: &str) -> Answer {
        let Some(root) = home_of(folder, name) else {
            let why = format!("no .fab7/weaves/{name}/team.md in {} or above", folder.display());
            return Answer::No("unknown_weave", why);
        };
        let at = self.project_at(root);
        self.read_weave(at, name);
        let views = self.weave_views(at);
        match views.into_iter().find(|v| v["weave"] == name) {
            Some(view) => Answer::Ok(view),
            None => Answer::No("unknown_weave", format!("no weave {name} here")),
        }
    }

    /// Save: a new team, or a draft, starts as its folder reads; a change is
    /// the running team's from its next step, or, once the team was stopped
    /// for a test round, it starts again with it. A test round ends first.
    /// The pane stays the person's.
    pub(super) fn apply_making(&mut self, folder: &Path, pane: u32) -> Answer {
        let Some((at, m)) = self.making_at(folder, pane) else {
            return Answer::No("not_making", format!("pane {pane} is making no team"));
        };
        let p = &self.projects[at];
        let names: Vec<&String> = p.teams.shown.folders.keys().collect();
        let Some(name) = p.teams.making[m].weave(&names) else {
            return Answer::No("nothing_made", "no team's folder is written yet".into());
        };
        let harnesses: Vec<String> = p.known.harnesses.iter().map(|h| h.name.clone()).collect();
        let read = match read_folder_problems(&p.root, &name, &harnesses) {
            Ok(read) => read,
            Err(problems) => {
                let problems = super::weave_setup::problems_json(&problems);
                return Answer::No("weave_unreadable", json!(problems).to_string());
            }
        };
        let root = p.root.clone();
        let starts = p.teams.making[m].change.is_none()
            || p.teams.making[m].stopped
            || is_draft(&root, &name);
        self.stop_round(at, &name);
        let running = self.projects[at].teams.on.iter().position(|w| w.name == name);
        let answer = match (starts, running) {
            (true, _) => {
                let _ = std::fs::remove_file(draft_file(&root, &name));
                self.run_weave(at, read, false)
            }
            (false, Some(w)) => {
                let running = &mut self.projects[at].teams.on[w];
                // A trigger whose times changed starts its period again; the
                // others keep theirs.
                (running.next, running.last, running.failing) = weft_core::weave::carry_schedule(
                    &running.work.folder.team.on,
                    &read.team.on,
                    (&running.next, &running.last, &running.failing),
                );
                let old = std::mem::replace(&mut running.work.folder, read);
                self.reload(at, w, &old);
                Answer::Ok(json!({}))
            }
            // A stopped team keeps the change for when it starts.
            (false, None) => Answer::Ok(json!({})),
        };
        let Answer::Ok(_) = answer else { return answer };
        self.projects[at].teams.making.remove(m);
        self.read_weave(at, &name);
        self.tell_weaves(at);
        Answer::Ok(json!({"weave": name, "applied": true}))
    }

    /// Delete: a team's folder and state go, a draft's or a saved one's. One
    /// that runs ends first, every pane of it closed.
    pub(super) fn delete_weave(&mut self, folder: &Path, name: &str) -> Answer {
        let Some(root) = home_of(folder, name) else {
            let why = format!("no .fab7/weaves/{name}/team.md in {} or above", folder.display());
            return Answer::No("unknown_weave", why);
        };
        let at = self.project_at(root);
        self.end_run(at, name);
        let root = self.projects[at].root.clone();
        // A team that never ran has no state to take out.
        let out = |dir: std::path::PathBuf| match std::fs::remove_dir_all(dir) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            done => done,
        };
        let gone = out(root.join(".fab7/weaves").join(name))
            .and_then(|()| out(root.join(".fab7/weft/weave").join(name)));
        if let Err(e) = gone {
            return Answer::No("not_written", format!("{name}: {e}"));
        }
        self.read_weaves(at);
        self.tell_weaves(at);
        Answer::Ok(json!({"weave": name, "deleted": true}))
    }

    /// The project and the making of this pane there.
    fn making_at(&self, folder: &Path, pane: u32) -> Option<(usize, usize)> {
        let root = weft_core::state::normalize_project_path(folder);
        self.projects.iter().enumerate().filter(|(_, p)| !p.closed).find_map(|(at, p)| {
            let inside = root.starts_with(&p.root);
            Some((at, p.teams.making.iter().position(|m| m.pane == pane).filter(|_| inside)?))
        })
    }

    /// While a pane makes a team, its folders are read again every few
    /// seconds, so the team shows beside it as it is written. A new team is
    /// a draft from its first file until it is saved.
    pub(super) fn read_making(&mut self, at: usize) {
        let now = std::time::Instant::now();
        let p = &mut self.projects[at];
        if !p.teams.making.iter().any(|m| now.duration_since(m.read) >= READ_EVERY) {
            return;
        }
        for m in &mut p.teams.making {
            m.read = now;
        }
        self.read_weaves(at);
        let p = &self.projects[at];
        let names: Vec<&String> = p.teams.shown.folders.keys().collect();
        for m in &p.teams.making {
            let Some(name) = m.weave(&names) else { continue };
            if m.change.is_some() && !is_draft(&p.root, &name) {
                continue;
            }
            let made = p.seat(m.pane).and_then(|s| Some((s.harness, s.session?)));
            mark_draft(&p.root, &name, made);
        }
    }

    /// A making pane that exited makes nothing more: what it wrote stays,
    /// its test round ends, and a running team stopped for that round runs
    /// again as it was.
    pub(super) fn making_exited(&mut self, at: usize, pane: u32) {
        let Some(m) = self.projects[at].teams.making.iter().position(|m| m.pane == pane) else {
            return;
        };
        let p = &self.projects[at];
        let names: Vec<&String> = p.teams.shown.folders.keys().collect();
        let name = p.teams.making[m].weave(&names);
        let making = self.projects[at].teams.making.remove(m);
        let Some(name) = name else { return };
        self.stop_round(at, &name);
        if let Some(files) = making.before.get(&name).filter(|_| making.stopped) {
            let harnesses: Vec<String> =
                self.projects[at].known.harnesses.iter().map(|h| h.name.clone()).collect();
            if let Ok(folder) = super::weave_setup::read_files(&name, files, &harnesses) {
                let _ = self.run_weave(at, folder, false);
            }
        }
        self.tell_weaves(at);
    }

    /// What a weave's view shows of the pane making it: which pane, a new
    /// team or a change, each file new, changed, gone or the same, whether Test and Save may
    /// go (the folder reads), and whether its test round is at work.
    pub(super) fn making_view(&self, at: usize, name: &str, view: &Value) -> Option<Value> {
        let p = &self.projects[at];
        let names: Vec<&String> = p.teams.shown.folders.keys().collect();
        let m = p.teams.making.iter().find(|m| m.weave(&names).as_deref() == Some(name))?;
        let now = super::weave_setup::folder_files(&p.root, name);
        let was: BTreeMap<&str, &str> = m
            .before
            .get(name)
            .map(|files| files.iter().map(|(f, t)| (f.as_str(), t.as_str())).collect())
            .unwrap_or_default();
        let mut files = serde_json::Map::new();
        for (file, text) in &now {
            match was.get(file.as_str()) {
                None => _ = files.insert(file.clone(), "new".into()),
                Some(old) if old != text => _ = files.insert(file.clone(), "changed".into()),
                Some(_) => _ = files.insert(file.clone(), "same".into()),
            }
        }
        for file in was.keys().filter(|f| !now.iter().any(|(n, _)| n == *f)) {
            files.insert(file.to_string(), "gone".into());
        }
        let ready =
            view["problems"].as_array().is_none_or(Vec::is_empty) && !view["team"].is_null();
        // At work until its lead says its work ready, or a card says it stuck.
        let round = p.teams.on.iter().find(|w| w.name == name && w.trial);
        let testing = round.is_some_and(|w| !w.tested && w.cards.is_empty());
        let kind = if m.change.is_some() { "change" } else { "new" };
        let folder = format!(".fab7/weaves/{name}");
        Some(json!({"pane": m.pane, "kind": kind, "files": files, "folder": folder,
                    "ready": ready, "testing": testing}))
    }

    /// The files of every team here, where they are on the disk.
    pub(super) fn team_files(&self, at: usize) -> Vec<PathBuf> {
        let p = &self.projects[at];
        let names = p.teams.shown.folders.keys();
        names
            .flat_map(|name| {
                let dir = p.root.join(".fab7/weaves").join(name);
                let files = super::weave_setup::folder_files(&p.root, name);
                files.into_iter().filter_map(move |(file, _)| dir.join(file).canonicalize().ok())
            })
            .collect()
    }

    /// A pane now holding the session that made a draft makes it again: its
    /// panel is beside it, measured from the files as they are now.
    pub(super) fn remake(&mut self, at: usize, pane: u32, harness: &str, session: &str) {
        let p = &self.projects[at];
        if p.teams.making.iter().any(|m| m.pane == pane) {
            return;
        }
        let made = (harness.to_string(), session.to_string());
        let mut names = p.teams.shown.folders.keys();
        let Some(name) =
            names.find(|&n| draft_session(&p.root, n).as_ref() == Some(&made)).cloned()
        else {
            return;
        };
        let files = super::weave_setup::folder_files(&p.root, &name);
        let before = BTreeMap::from([(name.clone(), files)]);
        let read = std::time::Instant::now();
        let making = Making { pane, change: Some(name), before, read, stopped: false };
        self.projects[at].teams.making.push(making);
        self.tell_weaves(at);
    }

    /// The files of the team pane `pane` makes or changes, where they are on
    /// the disk: its devices open them as they open a file its agent named.
    pub(super) fn making_files(&self, at: usize, pane: u32) -> Vec<PathBuf> {
        let p = &self.projects[at];
        let names: Vec<&String> = p.teams.shown.folders.keys().collect();
        let Some(name) =
            p.teams.making.iter().find(|m| m.pane == pane).and_then(|m| m.weave(&names))
        else {
            return Vec::new();
        };
        let dir = p.root.join(".fab7/weaves").join(&name);
        super::weave_setup::folder_files(&p.root, &name)
            .into_iter()
            .filter_map(|(file, _)| dir.join(file).canonicalize().ok())
            .collect()
    }
}

/// The file that says a weave is a draft: made by a pane, never saved.
fn draft_file(root: &Path, name: &str) -> PathBuf {
    root.join(".fab7/weft/weave").join(name).join("draft")
}

/// Mark a weave a draft, with the session making it once it has one: its
/// harness and id.
fn mark_draft(root: &Path, name: &str, made: Option<(String, String)>) {
    let file = draft_file(root, name);
    let text = match made {
        Some((harness, session)) => json!({"harness": harness, "session": session}).to_string(),
        None if file.exists() => return,
        None => String::new(),
    };
    if std::fs::read_to_string(&file).ok().as_deref() == Some(text.as_str()) {
        return;
    }
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&file, text));
    }
}

/// The session that made a draft, as its harness and id: none for a team
/// saved, or a draft no session was known to make.
pub(super) fn draft_session(root: &Path, name: &str) -> Option<(String, String)> {
    let text = std::fs::read_to_string(draft_file(root, name)).ok()?;
    let made: Value = serde_json::from_str(&text).ok()?;
    let (harness, session) = (made["harness"].as_str()?, made["session"].as_str()?);
    weft_core::sessions::is_id(session).then(|| (harness.to_string(), session.to_string()))
}

/// Whether a weave is a draft: it never runs but for a test round.
pub(super) fn is_draft(root: &Path, name: &str) -> bool {
    draft_file(root, name).exists()
}
