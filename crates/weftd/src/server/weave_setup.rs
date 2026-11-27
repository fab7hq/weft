//! Setting a weave up: `weft weave check` says what is wrong with its folder
//! against what is installed here, each with a one-line fix; `weft weave new`
//! writes a folder from a template, never over a file; `weft weave test`
//! checks it, then runs a round in Propose.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use weft_core::weave::{Folder, Lead, Problem, Route, Trigger};

use super::weave::{Staged, home_of, read_folder_problems, run_watch};
use super::{Answer, Session, Wake};

/// What a check needs to know of this machine, gathered on the run loop and
/// read off it.
struct Installed {
    root: PathBuf,
    home: PathBuf,
    harnesses: weft_core::harness::Harnesses,
    /// Each harness whose setup Weft found short, with what it lacks.
    not_ready: Vec<(String, String)>,
    layers: Option<String>,
}

impl Session {
    /// `weft weave check`: answered once its watches have run, off the run
    /// loop.
    pub(super) fn check_weave(
        &mut self,
        (client, call_id): (u64, u64),
        folder: &Path,
        name: &str,
    ) -> Answer {
        let Some(root) = home_of(folder, name) else {
            return Answer::No(
                "unknown_weave",
                format!("no .fab7/weaves/{name}/weave.md here or above"),
            );
        };
        let installed = self.installed(&root);
        let (tx, name) = (self.tx.clone(), name.to_string());
        std::thread::spawn(move || {
            let answer = Answer::Ok(check(&installed, &name));
            let _ = tx.send(Wake::Answer { client, call_id, answer });
        });
        Answer::Later
    }

    fn installed(&mut self, root: &Path) -> Installed {
        let at = self.project_at(root.to_path_buf());
        let p = &self.projects[at];
        let not_ready = p
            .readiness
            .iter()
            .filter(|(_, r)| **r != weft_core::readiness::Readiness::Ready)
            .map(|(h, r)| (h.clone(), format!("{r:?}")))
            .collect();
        Installed {
            root: p.root.clone(),
            home: std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default(),
            harnesses: p.harnesses.clone(),
            not_ready,
            layers: p.ringframe.clone(),
        }
    }

    /// `weft weave test`: the weave started in Propose, one read-only step
    /// staged for each agent, for the person to send, and each watch run now.
    pub(super) fn test_weave(&mut self, client: u64, folder: &Path, name: &str) -> Answer {
        let started = self.start_weave(client, folder, name);
        let Answer::Ok(said) = started else { return started };
        let found = self.projects.iter().enumerate().find_map(|(at, p)| {
            Some((at, p.weaves.iter().position(|w| w.name == name && !p.closed)?))
        });
        let Some((at, weave)) = found else { return Answer::No("not_running", name.into()) };
        let running = &mut self.projects[at].weaves[weave];
        running.folder.weave.dial = weft_core::weave::Dial::Propose;
        running.next = vec![Some(0); running.folder.weave.on.len()];
        let agents: Vec<String> = running.folder.agents.iter().map(|a| a.name.clone()).collect();
        let mut staged = Vec::new();
        for agent in agents {
            let text = "This is a test round: say in one line what this repository is for. Change nothing.";
            let step = Staged {
                id: String::new(),
                agent,
                item: None,
                from: None,
                text: text.into(),
                why: "test",
            };
            if let Answer::Ok(v) = self.stage_step(at, weave, step) {
                staged.push(v["staged"].clone());
            }
        }
        Answer::Ok(json!({"weave": name, "lead": said["lead"], "staged": staged}))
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
            .map(|(path, _)| json!({"path": format!(".fab7/weaves/{name}/{path}"), "exists": dir.join(path).exists()}))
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
        Answer::Ok(json!({"files": listed, "written": true}))
    }
}

/// Every check of the weave's folder (spec weave-folder §5), and what each
/// watch printed first.
fn check(i: &Installed, name: &str) -> Value {
    let ids: Vec<String> = i.harnesses.iter().map(|h| h.name.clone()).collect();
    let (problems, watches) = match read_folder_problems(&i.root, name, &ids) {
        Err(problems) => (problems, Vec::new()),
        Ok(folder) => checks(i, &folder),
    };
    let listed: Vec<Value> = problems
        .iter()
        .map(|p| json!({"file": p.file, "line": p.line, "check": p.check, "why": p.message, "fix": p.fix}))
        .collect();
    json!({"ok": problems.is_empty(), "problems": listed, "watches": watches})
}

fn checks(i: &Installed, folder: &Folder) -> (Vec<Problem>, Vec<Value>) {
    let mut problems = Vec::new();
    let w = &folder.weave;
    if let Lead::Agent(lead) = &w.lead {
        problems.extend(not_ready(i, "weave.md", &lead.harness));
    }
    if w.lead == Lead::Itself && folder.agents.len() != 1 {
        let why = format!("lead: self takes one agent; agents/ holds {}", folder.agents.len());
        problems.push(Problem::new(
            "self",
            "weave.md",
            None,
            why,
            "keep one agent's file in agents/".into(),
        ));
    }
    let rules = rule_ids(i.layers.as_deref());
    for a in &folder.agents {
        let file = format!("agents/{}.md", a.name);
        let harness = &a.harness.harness;
        problems.extend(not_ready(i, &file, harness));
        for skill in &a.skills {
            problems.extend(skill_problem(i, &file, a, skill));
        }
        for rule in a.rules.iter().filter(|r| !rules.contains(r)) {
            let why = format!("rule {rule} is in no layer here");
            problems.push(Problem::new(
                "rules",
                &file,
                None,
                why,
                "write a rule id from the project's or your rules".into(),
            ));
        }
        if let Some(route) = a.route {
            problems.extend(route_problem(i, &file, harness, route));
        }
        for repo in &a.repos {
            let ok = std::process::Command::new("git")
                .args(["rev-parse", "--verify", "--quiet", "HEAD"])
                .current_dir(i.root.join(repo))
                .output()
                .is_ok_and(|o| o.status.success());
            if !ok {
                let why = format!("{repo} is not a Git repository with a commit");
                let fix = format!(
                    "point repos at a Git repository, or run git init and commit in {repo}"
                );
                problems.push(Problem::new("repos", &file, None, why, fix));
            }
        }
    }
    let mut watches = Vec::new();
    for t in &w.on {
        let Trigger::Watch { watch, .. } = t else { continue };
        match run_watch(&i.root, watch) {
            Ok(out) => watches.push(json!({"watch": watch, "output": out})),
            Err(why) => {
                let fix =
                    format!("make {watch} print the list it watches, one line a thing, and exit 0");
                problems.push(Problem::new("watches", "weave.md", None, why, fix));
            }
        }
    }
    (problems, watches)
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

/// A skill the agent's harness cannot see: in none of the folders its
/// harness file lists, from the agent's working folder.
fn skill_problem(
    i: &Installed,
    file: &str,
    a: &weft_core::weave::Agent,
    skill: &str,
) -> Option<Problem> {
    let harness = &a.harness.harness;
    let Some(skills) = i.harnesses.find(harness).and_then(|h| h.skills.clone()) else {
        let why = format!("{harness}'s harness file says nowhere it finds skills");
        return Some(Problem::new("skills", file, None, why, "update Weft's harness files".into()));
    };
    let work = i.root.join(a.repos.first().map_or(".", String::as_str));
    let dirs: Vec<PathBuf> =
        skills.dirs.iter().flat_map(|d| skill_dirs(d, &work, &i.root, &i.home)).collect();
    if dirs.iter().any(|d| d.join(skill).join("SKILL.md").is_file()) {
        return None;
    }
    let why =
        format!("{harness} cannot see skill {skill}: it is in none of {}", skills.dirs.join(", "));
    let first = dirs
        .first()
        .map(|d| d.join(skill).join("SKILL.md").display().to_string())
        .unwrap_or_default();
    Some(Problem::new("skills", file, None, why, format!("put it at {first}")))
}

/// The folders one `dirs` entry stands for: `~` is the home, `{up}` the
/// working folder and each above it to the repo root, else the working
/// folder.
fn skill_dirs(dir: &str, work: &Path, root: &Path, home: &Path) -> Vec<PathBuf> {
    if let Some(rest) = dir.strip_prefix("~/") {
        return vec![home.join(rest)];
    }
    if dir.starts_with('/') {
        return vec![PathBuf::from(dir)];
    }
    match dir.strip_prefix("{up}/") {
        Some(rest) => {
            let stop = root.to_path_buf();
            let mut out: Vec<PathBuf> = work
                .ancestors()
                .take_while(|p| p.starts_with(&stop))
                .map(|p| p.join(rest))
                .collect();
            if out.is_empty() {
                out.push(work.join(rest));
            }
            out
        }
        None => vec![work.join(dir.trim_start_matches("{repo}/"))],
    }
}

fn route_problem(i: &Installed, file: &str, harness: &str, route: Route) -> Option<Problem> {
    let capability = match route {
        Route::Direct => "native_direct",
        Route::Goal => "native_goal",
        Route::Plan => "native_plan",
    };
    let profile = crate::ringframe::profile(&i.root, harness).unwrap_or_default();
    let routes: Vec<&str> = profile["capabilities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["id"].as_str())
        .collect();
    if routes.contains(&capability) {
        return None;
    }
    let why = format!("{harness} has no {capability} route");
    Some(Problem::new(
        "routes",
        file,
        None,
        why,
        format!("leave route out, or pick one of: {}", routes.join(", ")),
    ))
}

/// Every rule id in the layers RingFrame reads here.
fn rule_ids(layers: Option<&str>) -> Vec<String> {
    fn ids(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                if let Some(id) = m.get("id").and_then(Value::as_str) {
                    out.push(id.to_string());
                }
                m.values().for_each(|v| ids(v, out));
            }
            Value::Array(a) => a.iter().for_each(|v| ids(v, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    if let Ok(listed) = crate::ringframe::rules(layers) {
        ids(&listed["catalogs"], &mut out);
    }
    out
}

/// A template's files, its `weave.md` named for the new weave; its
/// `template.md` is the template's own.
fn template_files(
    templates: &Path,
    template: &str,
    name: &str,
) -> Result<Vec<(String, String)>, String> {
    let dir = templates.join(template);
    let weave_md = std::fs::read_to_string(dir.join("weave.md")).map_err(|_| {
        let held: Vec<String> = std::fs::read_dir(templates)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        format!("no template {template}; there are: {}", held.join(", "))
    })?;
    let named = weave_md.replacen(&format!("name: {template}\n"), &format!("name: {name}\n"), 1);
    let mut files = vec![("weave.md".to_string(), named)];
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

/// A one-agent weave whose triggers are its work.
fn self_weave(name: &str, harness: &str) -> Vec<(String, String)> {
    let weave_md = format!(
        "---\nname: {name}\ndescription: Does one kind of work on its own\nlead: self\non:\n  \
         - every: 1d\n    say: Do the day's round.\n---\n\n# Purpose\nSay what this weave does each day.\n"
    );
    let agent = format!(
        "---\nname: agent\ndescription: Does the round\nharness: {harness}\n---\n\nSay how.\n"
    );
    vec![("weave.md".into(), weave_md), ("agents/agent.md".into(), agent)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_skill_folder_stands_for_the_folders_its_harness_reads() {
        let (work, root, home) = (Path::new("/r/app"), Path::new("/r"), Path::new("/h"));
        assert_eq!(
            skill_dirs("~/.claude/skills", work, root, home),
            [PathBuf::from("/h/.claude/skills")]
        );
        assert_eq!(
            skill_dirs(".claude/skills", work, root, home),
            [PathBuf::from("/r/app/.claude/skills")]
        );
        let up = skill_dirs("{up}/.agents/skills", work, root, home);
        assert_eq!(
            up,
            [PathBuf::from("/r/app/.agents/skills"), PathBuf::from("/r/.agents/skills")]
        );
    }
}
