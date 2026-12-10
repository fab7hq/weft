//! Setting a weave up: `weft weave check` says what is wrong with its
//! folder's format and whether each agent's app is installed here, each with
//! a one-line fix; `weft weave new` writes a folder from a template, never
//! over a file; `weft weave test` runs one real round of the team, a test
//! round, before it is saved.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use weft_core::weave::{Agent, Folder, Problem, Route, Trigger};

use super::weave::{By, NOBODY, home_of, read_folder_problems};
use super::{Answer, Session, Wake};

/// What a check needs to know of this machine, gathered on the run loop and
/// read off it.
struct Installed {
    root: PathBuf,
    harnesses: weft_core::harness::Harnesses,
    /// The harnesses whose program is on this machine's PATH.
    on_path: Vec<String>,
    /// Each harness whose setup Weft found short, with what it lacks.
    not_ready: Vec<(String, String)>,
}

impl Session {
    /// `weft weave check`: answered off the run loop.
    pub(super) fn check_weave(
        &mut self,
        (client, call_id): (u64, u64),
        folder: &Path,
        name: &str,
    ) -> Answer {
        let Some(root) = home_of(folder, name) else {
            return Answer::No(
                "unknown_weave",
                format!("no .fab7/weaves/{name}/team.md here or above"),
            );
        };
        // What changed outside Weft, the `weave` skill's edits among it, is
        // shown once checked.
        let at = self.project_at(root);
        self.read_weave(at, name);
        self.tell_weaves(at);
        let installed = self.installed_at(at);
        let (tx, name) = (self.tx.clone(), name.to_string());
        std::thread::spawn(move || {
            let answer = Answer::Ok(check(&installed, &name));
            let _ = tx.send(Wake::Answer { client, call_id, answer });
        });
        Answer::Later
    }

    fn installed_at(&self, at: usize) -> Installed {
        let p = &self.projects[at];
        let not_ready = p
            .readiness
            .iter()
            .filter(|(_, r)| **r != weft_core::readiness::Readiness::Ready)
            .map(|(h, r)| (h.clone(), format!("{r:?}")))
            .collect();
        Installed {
            root: p.root.clone(),
            on_path: p
                .harnesses
                .iter()
                .filter(|h| self.outside.on_path(&h.program))
                .map(|h| h.name.clone())
                .collect(),
            harnesses: p.harnesses.clone(),
            not_ready,
        }
    }

    /// Read one weave's folder again, as clients are shown it.
    pub(super) fn read_weave(&mut self, at: usize, name: &str) {
        let shown = shown(&self.projects[at].root, &self.projects[at].harnesses, name);
        self.projects[at].weave_shown.folders.insert(name.to_string(), shown);
    }

    /// Read every weave folder of the project (each `.fab7/weaves/<name>/`
    /// holding a `team.md`), as clients are shown them.
    pub(super) fn read_weaves(&mut self, at: usize) {
        let dir = self.projects[at].root.join(".fab7/weaves");
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| weft_core::weave::is_name(n))
            .filter(|n| regular(&dir.join(n).join("team.md")))
            .collect();
        names.sort();
        self.projects[at].weave_shown.folders.clear();
        for name in names {
            self.read_weave(at, &name);
        }
    }

    /// `weft weave test`, or the person's Test beside the pane making the
    /// team: one real round of the team as it will run, its lead handing out
    /// steps, from its first trigger's words, or each watch run now. A test
    /// round before it ends first, its panes closed. A running team stops
    /// for it only while a pane changes it. The pane making the team is told
    /// when the round starts and when it is done.
    pub(super) fn test_weave(&mut self, client: u64, folder: &Path, name: &str) -> Answer {
        let Some(root) = home_of(folder, name) else {
            let why = format!("no .fab7/weaves/{name}/team.md in {} or above", folder.display());
            return Answer::No("unknown_weave", why);
        };
        let at = self.project_at(root);
        let harnesses: Vec<String> =
            self.projects[at].harnesses.iter().map(|h| h.name.clone()).collect();
        let read = match read_folder_problems(&self.projects[at].root, name, &harnesses) {
            Ok(read) => read,
            Err(problems) => {
                return Answer::Ok(json!({"weave": name, "problems": problems_json(&problems)}));
            }
        };
        self.read_weave(at, name);
        let making = self.making_of_weave(at, name);
        let tester = making.map(|m| self.projects[at].making[m].pane);
        let p = &self.projects[at];
        let running = p.weaves.iter().find(|w| w.name == name);
        if running.is_some_and(|w| !w.trial) {
            match making.filter(|m| p.making[*m].change.is_some()) {
                Some(m) => self.projects[at].making[m].stopped = true,
                None => {
                    let why = format!("weave {name} is running: Change it, and Test it there");
                    return Answer::No("running", why);
                }
            }
        }
        self.test_round(client, at, read, tester)
    }

    /// One test round of `read`, the team's folder as it is on disk: the
    /// team's run before it ends, and `tester`, the pane that changes it,
    /// is told when the round starts and when it is done.
    pub(super) fn test_round(
        &mut self,
        client: u64,
        at: usize,
        read: Folder,
        tester: Option<u32>,
    ) -> Answer {
        let name = read.team.name.clone();
        let name = name.as_str();
        self.end_run(at, name);
        let started = self.run_weave(client, at, read, true);
        let Answer::Ok(started) = started else { return started };
        let Some(weave) = self.projects[at].weaves.iter().position(|w| w.name == name) else {
            return Answer::No("not_running", name.into());
        };
        let p = &mut self.projects[at];
        let running = &mut p.weaves[weave];
        running.tester = tester;
        let on = running.folder.team.on.clone();
        let say = on.iter().find_map(|t| t.say().map(str::to_string));
        let words = match &say {
            Some(say) => format!("with \"{say}\""),
            None => "from its watches".into(),
        };
        match (&say, running.lead) {
            (Some(say), Some(_)) => {
                let mail = super::weave::trigger_mail(running, "test", say);
                super::weave::post(&p.root, running, mail);
            }
            (Some(say), None) => {
                let agent = running.folder.agents[0].name.clone();
                let text = (say.clone(), None);
                self.send_step(NOBODY, (at, weave), &agent, (None, None), text, By::Trial);
            }
            // Each watch runs now; what changed is the round's work.
            (None, _) => running.next = on.iter().map(|_| Some(0)).collect(),
        }
        let said = format!(
            "Weft: a test round of {name} started {words}. Read it with weft weave status {name}; \
             Weft says here when it is done."
        );
        self.tell_tester(at, weave, &said);
        self.tell_weaves(at);
        Answer::Ok(json!({"weave": name, "test": true, "lead": started["lead"]}))
    }

    /// `weft weave new`: the files it would write, written only with `write`,
    /// and never over a file that is there.
    pub(super) fn new_weave(
        &mut self,
        folder: &Path,
        name: &str,
        (template, self_lead): (Option<&str>, bool),
        write: bool,
    ) -> Answer {
        if !weft_core::weave::is_name(name) {
            return Answer::No("bad_name", format!("{name}: lowercase letters, digits and - only"));
        }
        let first_harness =
            self.harness_files().iter().next().map(|h| h.name.clone()).unwrap_or_default();
        let files = match (template, self_lead) {
            (None, true) => self_weave(name, &first_harness),
            (Some(t), false) => {
                match template_files(&self.config.with_file_name("weaves"), t, name) {
                    Ok(files) => files,
                    Err(why) => return Answer::No("unknown_template", why),
                }
            }
            _ => {
                return Answer::No(
                    "usage",
                    "name a template with --template, or ask for --self".into(),
                );
            }
        };
        let dir = folder.join(".fab7/weaves").join(name);
        let listed: Vec<Value> = files
            .iter()
            .map(|(path, text)| {
                let mut file = json!({"path": format!(".fab7/weaves/{name}/{path}"),
                                      "exists": dir.join(path).exists()});
                // What it would write, to read before writing.
                if !write {
                    file["text"] = text.as_str().into();
                }
                file
            })
            .collect();
        if !write {
            return Answer::Ok(json!({"files": listed, "written": false}));
        }
        let linked =
            [folder.join(".fab7"), folder.join(".fab7/weaves"), dir.clone(), dir.join("agents")]
                .into_iter()
                .find(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()));
        if let Some(link) = linked {
            return Answer::No(
                "linked",
                format!("{} is a link: nothing was written", link.display()),
            );
        }
        if let Some((path, _)) =
            files.iter().find(|(path, _)| std::fs::symlink_metadata(dir.join(path)).is_ok())
        {
            return Answer::No(
                "exists",
                format!("{} is there already: nothing was written", dir.join(path).display()),
            );
        }
        for (path, text) in &files {
            let file = dir.join(path);
            // Created, never opened over anything there, a link included.
            let written = std::fs::create_dir_all(file.parent().unwrap_or(&dir)).and_then(|()| {
                use std::io::Write;
                let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&file)?;
                f.write_all(text.as_bytes())
            });
            if let Err(e) = written {
                return Answer::No("not_written", format!("{}: {e}", file.display()));
            }
        }
        let root = weft_core::state::normalize_project_path(folder);
        if let Some(at) = self.projects.iter().position(|p| !p.closed && p.root == root) {
            self.read_weave(at, name);
            self.tell_weaves(at);
        }
        Answer::Ok(json!({"files": listed, "written": true}))
    }
}

/// Every check of the weave's folder (spec weave-folder §5): its format,
/// and each agent's app installed and ready here.
fn check(i: &Installed, name: &str) -> Value {
    let ids: Vec<String> = i.harnesses.iter().map(|h| h.name.clone()).collect();
    let problems = match read_folder_problems(&i.root, name, &ids) {
        Err(problems) => problems,
        Ok(folder) => checks(i, &folder),
    };
    json!({"ok": problems.is_empty(), "problems": problems_json(&problems)})
}

/// Each problem as `check` and Save say it.
pub(super) fn problems_json(problems: &[Problem]) -> Vec<Value> {
    problems
        .iter()
        .map(|p| json!({"file": p.file, "line": p.line, "check": p.check, "why": p.message, "fix": p.fix}))
        .collect()
}

/// Whether a path is a regular file, not a link to one.
pub(super) fn regular(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

/// A weave's folder as clients are shown it: each file's text and hash,
/// then its team and agents as they read, or what keeps the folder from
/// reading.
fn shown(root: &Path, harnesses: &weft_core::harness::Harnesses, name: &str) -> Value {
    let files = folder_files(root, name);
    let listed: Vec<Value> = files
        .iter()
        .map(|(file, text)| json!({"file": file, "hash": weft_core::weave::hash(text), "text": text}))
        .collect();
    let ids: Vec<String> = harnesses.iter().map(|h| h.name.clone()).collect();
    let (team, agents, problems) = match read_files(name, &files, &ids) {
        Ok(folder) => {
            let agents: Vec<Value> =
                folder.agents.iter().map(|a| agent_json(harnesses, a)).collect();
            (team_json(&folder.team), agents, Vec::new())
        }
        Err(problems) => (Value::Null, Vec::new(), problems_json(&problems)),
    };
    json!({"folder": format!(".fab7/weaves/{name}"), "files": listed, "team": team,
           "agents": agents, "problems": problems})
}

/// The weave's own files, `team.md` first, then `agents/*.md` by name, with
/// their text: regular files only, since a link could point anywhere.
pub(super) fn folder_files(root: &Path, name: &str) -> Vec<(String, String)> {
    let dir = root.join(".fab7/weaves").join(name);
    let team = Some(dir.join("team.md")).filter(|p| regular(p));
    let mut files: Vec<(String, String)> = team
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|t| ("team.md".into(), t))
        .into_iter()
        .collect();
    let mut agents: Vec<(String, String)> = std::fs::read_dir(dir.join("agents"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().to_string();
            if !file.ends_with(".md") || !regular(&e.path()) {
                return None;
            }
            Some((format!("agents/{file}"), std::fs::read_to_string(e.path()).ok()?))
        })
        .collect();
    agents.sort();
    files.extend(agents);
    files
}

/// The folder read from these files' text, as [`folder_files`] lists them.
pub(super) fn read_files(
    name: &str,
    files: &[(String, String)],
    harnesses: &[String],
) -> Result<Folder, Vec<Problem>> {
    let team_md = files.iter().find(|(f, _)| f == "team.md").map_or("", |(_, t)| t.as_str());
    let agents: Vec<(&str, &str)> =
        files.iter().filter_map(|(f, t)| Some((f.strip_prefix("agents/")?, t.as_str()))).collect();
    let ids: Vec<&str> = harnesses.iter().map(String::as_str).collect();
    weft_core::weave::read(name, team_md, &agents, &ids)
}

fn team_json(t: &weft_core::weave::Team) -> Value {
    let duration = weft_core::weave::duration_text;
    let on: Vec<Value> = t
        .on
        .iter()
        .map(|t| match t {
            Trigger::Every { every, say } => json!({"every": duration(*every), "say": say}),
            Trigger::Watch { every, watch } => json!({"every": duration(*every), "watch": watch}),
            Trigger::At { at, zone, days, say } => {
                json!({"at": at, "zone": zone, "days": days, "say": say})
            }
        })
        .collect();
    let you_decide = match t.you_decide {
        weft_core::weave::YouDecide::EachStep => "each_step",
        weft_core::weave::YouDecide::WithinLimits => "within_limits",
    };
    let (d, l) = (&t.defaults, &t.limits);
    json!({"name": t.name, "does": t.does, "you_decide": you_decide, "starts_work": t.starts_work,
           "on": on,
           "defaults": {"harness": d.harness, "model": d.model, "effort": d.effort, "skills": d.skills},
           "limits": {"agents_at_once": l.agents_at_once, "steps_per_item": l.steps_per_item,
                      "silent_after": duration(l.silent_after)},
           "steps": t.steps().iter().map(|s| json!({"agent": s.agent, "after": s.after,
                    "for_each": s.for_each, "back": s.back})).collect::<Vec<_>>(),
           "auto_eval": t.auto_eval, "auto_coach": t.auto_coach,
           "body": t.body})
}

/// An agent as clients show it: its three blocks, its inputs the names its
/// file gives.
fn agent_json(harnesses: &weft_core::harness::Harnesses, a: &Agent) -> Value {
    let file = format!("agents/{}.md", a.name);
    let e = &a.execution;
    let title = harnesses.find(&e.harness).map_or(e.harness.as_str(), |h| h.title.as_str());
    let route = e.route.map(|r| match r {
        Route::Direct => "direct",
        Route::Goal => "goal",
        Route::Plan => "plan",
    });
    let role = a.role.map(|r| match r {
        weft_core::weave::Role::Lead => "lead",
        weft_core::weave::Role::Coach => "coach",
    });
    json!({"name": a.name, "role": role, "does": a.does, "file": file,
           "input": {"skills": a.input.skills, "tools": a.input.tools, "mcp": a.input.mcp},
           "execution": {"harness": e.harness, "title": title, "model": e.model,
                         "effort": e.effort, "route": route, "repos": e.repos,
                         "needs_me": e.needs_me,
                         "changes": e.read_only.then_some("nothing")},
           "output": {"expect": a.output.expect}, "body": a.body})
}

/// Each agent's app, installed here and ready: what Weft's own detection
/// says of it.
fn checks(i: &Installed, folder: &Folder) -> Vec<Problem> {
    let mut problems = Vec::new();
    for a in &folder.agents {
        let file = format!("agents/{}.md", a.name);
        let harness = &a.execution.harness;
        if !i.on_path.contains(harness) {
            let title = i.harnesses.find(harness).map_or(harness.as_str(), |h| h.title.as_str());
            let why = format!("{title} is not installed here");
            let fix = format!("install {title}, or pick an agent app installed here");
            problems.push(Problem::new("harness", &file, None, why, fix));
            continue;
        }
        problems.extend(not_ready(i, &file, harness));
        if a.execution.native {
            problems.extend(native_file(i, &file, a));
        }
    }
    problems
}

/// A native agent's definition, which the lead's harness reads from the
/// home repo: its harness must have one, and the `weave` skill writes it.
fn native_file(i: &Installed, file: &str, a: &Agent) -> Option<Problem> {
    let harness = &a.execution.harness;
    let problem = |why: String, fix: String| Some(Problem::new("native", file, None, why, fix));
    let Some(native) = i.harnesses.find(harness).and_then(|h| h.native.clone()) else {
        let why = format!("{} runs native, and {harness} runs no subagents", a.name);
        return problem(why, "remove runs: native, or lead the team from another harness".into());
    };
    let definition = native.file(&a.name);
    if regular(&i.root.join(&definition)) {
        return None;
    }
    let why = format!("{} runs native, and {definition} is not there", a.name);
    problem(why, format!("write {definition} with the weave skill"))
}

fn not_ready(i: &Installed, file: &str, harness: &str) -> Option<Problem> {
    let (_, lacks) = i.not_ready.iter().find(|(h, _)| h == harness)?;
    let why = format!("{harness} is not ready here: {lacks}");
    Some(Problem::new(
        "harness",
        file,
        None,
        why,
        format!("set {harness} up and sign in to it from Weft"),
    ))
}

/// The template folders Weft installed, which `weft weave new --template`
/// reads, by name.
pub(super) fn templates(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

/// A template's files, its `team.md` named for the new weave; its
/// `template.md` is the template's own.
fn template_files(
    templates: &Path,
    template: &str,
    name: &str,
) -> Result<Vec<(String, String)>, String> {
    let dir = templates.join(template);
    let team_md = std::fs::read_to_string(dir.join("team.md")).map_err(|_| {
        format!("no template {template}; there are: {}", self::templates(templates).join(", "))
    })?;
    let named = team_md.replacen(&format!("name: {template}\n"), &format!("name: {name}\n"), 1);
    let mut files = vec![("team.md".to_string(), named)];
    let mut agents: Vec<(String, String)> = std::fs::read_dir(dir.join("agents"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().to_string();
            Some((format!("agents/{file}"), std::fs::read_to_string(e.path()).ok()?))
        })
        .collect();
    agents.sort();
    files.extend(agents);
    Ok(files)
}

/// A team of one agent, whose triggers are its work: what the team does,
/// its body, is what its agent is told, so the agent's own file says nothing
/// more until the person adds to it.
fn self_weave(name: &str, harness: &str) -> Vec<(String, String)> {
    let team_md = format!(
        "---\nname: {name}\ndoes: Does one kind of work on its own\non:\n  - every: 1d\n    \
         say: Do the day's round.\n---\n\nSay what this team does each day.\n"
    );
    let agent = format!(
        "---\nname: agent\ndoes: Does the round\nexecution:\n  harness: {harness}\noutput:\n  \
         expect: What it did this round, and what it left for me\n---\n"
    );
    vec![("team.md".into(), team_md), ("agents/agent.md".into(), agent)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(root: &Path, files: Vec<(String, String)>) -> Installed {
        let harnesses = weft_core::harness::Harnesses::read(files).0;
        let on_path = harnesses.iter().map(|h| h.name.clone()).collect();
        Installed { root: root.to_path_buf(), harnesses, on_path, not_ready: Vec::new() }
    }

    /// A native agent passes once its definition is where the lead's
    /// harness reads it, and never on a harness that runs no subagents.
    #[test]
    fn a_native_agent_needs_its_definition_where_the_leads_harness_reads_it() {
        let root = tempfile::tempdir().unwrap();
        let lead = "---\nname: lead\nrole: lead\ndoes: d\nexecution:\n  harness: codex\n\
                    output:\n  expect: e\n---\n";
        let helper = "---\nname: helper\ndoes: d\nexecution:\n  runs: native\n\
                      output:\n  expect: e\n---\n";
        let team = "---\nname: demo\ndoes: d\n---\n";
        let agents = [("helper.md", helper), ("lead.md", lead)];
        let folder = weft_core::weave::read("demo", team, &agents, &["codex"]).unwrap();
        let codex =
            || ("codex".to_string(), weft_core::harness::fixture::text("codex").to_string());
        let i = installed(root.path(), vec![codex()]);
        let p = checks(&i, &folder);
        assert_eq!(p.len(), 1, "{p:?}");
        assert_eq!((p[0].check, p[0].file.as_str()), ("native", "agents/helper.md"));
        assert!(p[0].message.contains(".codex/agents/helper.toml"), "{}", p[0].message);
        std::fs::create_dir_all(root.path().join(".codex/agents")).unwrap();
        std::fs::write(root.path().join(".codex/agents/helper.toml"), "name = \"helper\"\n")
            .unwrap();
        assert_eq!(checks(&i, &folder), Vec::new());

        let (name, text) = codex();
        let without: String =
            text.lines().filter(|l| !l.starts_with("dir =")).collect::<Vec<_>>().join("\n");
        let i = installed(root.path(), vec![(name, without)]);
        let p = checks(&i, &folder);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].message.contains("runs no subagents"), "{}", p[0].message);
    }
}
