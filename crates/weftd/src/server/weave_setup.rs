//! Setting a weave up: `weft weave check` says what is wrong with its folder
//! against what is installed here, each with a one-line fix; `weft weave new`
//! writes a folder from a template, never over a file; `weft weave test`
//! checks it, then runs a round where every step waits for the person.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use weft_core::weave::{Agent, Folder, Problem, Route, Trigger};

use super::weave::{Staged, home_of, read_folder_problems, run_watch};
use super::{Answer, Session, Wake};

/// What a check needs to know of this machine, gathered on the run loop and
/// read off it.
struct Installed {
    root: PathBuf,
    home: PathBuf,
    harnesses: weft_core::harness::Harnesses,
    /// The harnesses whose program is on this machine's PATH.
    on_path: Vec<String>,
    /// Each harness whose setup Weft found short, with what it lacks.
    not_ready: Vec<(String, String)>,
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
                format!("no .fab7/weaves/{name}/team.md here or above"),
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

    /// `weft weave test`: the weave started with every step waiting, one read-only step
    /// staged for each agent, for the person to send, and each watch run now.
    pub(super) fn test_weave(&mut self, client: u64, folder: &Path, name: &str) -> Answer {
        let started = self.start_weave(client, folder, name);
        let Answer::Ok(said) = started else { return started };
        let found = self.projects.iter().enumerate().find_map(|(at, p)| {
            Some((at, p.weaves.iter().position(|w| w.name == name && !p.closed)?))
        });
        let Some((at, weave)) = found else { return Answer::No("not_running", name.into()) };
        let running = &mut self.projects[at].weaves[weave];
        running.folder.team.you_decide = weft_core::weave::YouDecide::EachStep;
        running.next = vec![Some(0); running.folder.team.on.len()];
        let agents: Vec<String> =
            running.folder.agents.iter().filter(|a| !a.is_lead()).map(|a| a.name.clone()).collect();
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
    let named = |of: fn(&Agent) -> &Vec<String>| folder.agents.iter().any(|a| !of(a).is_empty());
    for h in installed(i) {
        if h.skills.is_none() && named(|a| &a.input.skills) {
            let why = format!("{}'s harness file says nowhere it finds skills", h.title);
            problems.push(Problem::new("skills", "team.md", None, why, UPDATE.into()));
        }
        if h.mcp.is_none() && named(|a| &a.input.mcp) {
            let why = format!("{}'s harness file says nowhere it reads MCP servers", h.title);
            problems.push(Problem::new("mcp", "team.md", None, why, UPDATE.into()));
        }
    }
    for a in &folder.agents {
        let file = format!("agents/{}.md", a.name);
        let harness = &a.execution.harness;
        problems.extend(not_ready(i, &file, harness));
        for skill in &a.input.skills {
            problems.extend(skill_problem(i, &file, a, skill));
        }
        for server in &a.input.mcp {
            problems.extend(mcp_problem(i, &file, a, server));
        }
        if let Some(route) = a.execution.route {
            problems.extend(route_problem(i, &file, harness, route));
        }
        for repo in &a.execution.repos {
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
    for t in &folder.team.on {
        let Trigger::Watch { watch, .. } = t else { continue };
        match run_watch(&i.root, watch) {
            Ok(out) => watches.push(json!({"watch": watch, "output": out})),
            Err(why) => {
                let fix =
                    format!("make {watch} print the list it watches, one line a thing, and exit 0");
                problems.push(Problem::new("watches", "team.md", None, why, fix));
            }
        }
    }
    (problems, watches)
}

/// The harnesses installed here: an agent's input must be ready for each.
fn installed(i: &Installed) -> impl Iterator<Item = &weft_core::harness::Harness> {
    i.harnesses.iter().filter(|h| i.on_path.contains(&h.name))
}

const UPDATE: &str = "update Weft's harness files";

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

/// The agent's working folder: its first repo, as a full path.
fn work_of(root: &Path, a: &Agent) -> PathBuf {
    match a.execution.repos.first().map(String::as_str) {
        None | Some(".") => root.to_path_buf(),
        Some(repo) => root.join(repo).canonicalize().unwrap_or_else(|_| root.join(repo)),
    }
}

/// A skill some installed harness cannot see from the agent's working
/// folder: in none of the folders its harness file lists. An agent's input
/// is the same on every harness, so every harness is asked, not only its own;
/// the fix copies the skill into each one's first folder in the repo.
fn skill_problem(i: &Installed, file: &str, a: &Agent, skill: &str) -> Option<Problem> {
    let work = work_of(&i.root, a);
    let mut found = None;
    let mut missing = Vec::new();
    for h in installed(i) {
        let Some(skills) = &h.skills else { continue };
        let dirs = skills.dirs.iter().flat_map(|d| skill_dirs(d, &work, &i.root, &i.home));
        match dirs.map(|d| d.join(skill)).find(|d| d.join("SKILL.md").is_file()) {
            Some(at) => found = found.or(Some(at)),
            None => missing.push((h.title.clone(), repo_dir(&skills.dirs))),
        }
    }
    if missing.is_empty() {
        return None;
    }
    let titles: Vec<&str> = missing.iter().map(|(t, _)| t.as_str()).collect();
    let why = format!("skill {skill} is not ready for {}", titles.join(", "));
    let repo = a.execution.repos.first().map_or(".", String::as_str);
    let mut to: Vec<String> = missing
        .iter()
        .filter_map(|(_, dir)| dir.as_ref())
        .map(|dir| Path::new(repo).join(dir).join(skill).display().to_string())
        .map(|d| d.trim_start_matches("./").to_string() + "/")
        .collect();
    to.dedup();
    let fix = match found {
        Some(at) => {
            let at = at.strip_prefix(&i.root).unwrap_or(&at).display().to_string();
            format!("copy {at}/ to {}", to.join(" and "))
        }
        None => format!("write the skill's SKILL.md in {}", to.join(" and ")),
    };
    Some(Problem::new("skills", file, None, why, fix))
}

/// A harness's first skill folder in the repo, not under the home or an
/// absolute path: where a copy for it goes.
fn repo_dir(dirs: &[String]) -> Option<String> {
    let dir = dirs.iter().find(|d| !d.starts_with('~') && !d.starts_with('/'))?;
    Some(dir.trim_start_matches("{up}/").trim_start_matches("{repo}/").to_string())
}

/// An MCP server some installed harness has not set up: a key of none of
/// the tables its harness file lists. Every harness is asked, as for skills;
/// Weft writes no harness's MCP setup, so the fix is each one's guide.
fn mcp_problem(i: &Installed, file: &str, a: &Agent, server: &str) -> Option<Problem> {
    let work = work_of(&i.root, a);
    let mut missing = Vec::new();
    let mut read = Vec::new();
    for h in installed(i) {
        let Some(mcp) = &h.mcp else { continue };
        let mut set_up = false;
        for f in &mcp.files {
            for path in skill_dirs(&f.path, &work, &i.root, &i.home) {
                let table: Vec<String> = f
                    .table
                    .iter()
                    .map(|k| k.replace("{repo}", &work.display().to_string()))
                    .collect();
                set_up |= servers_in(&path, &table).is_some_and(|s| s.iter().any(|k| k == server));
                read.push(path.display().to_string());
            }
        }
        if !set_up {
            missing.push((h.title.clone(), mcp.guide.clone()));
        }
    }
    if missing.is_empty() {
        return None;
    }
    read.dedup();
    let titles: Vec<&str> = missing.iter().map(|(t, _)| t.as_str()).collect();
    let why = format!(
        "MCP server {server} is not set up in {}: it is in none of {}",
        titles.join(", "),
        read.join(", ")
    );
    let guides: Vec<String> = missing.iter().map(|(t, g)| format!("{t} {g}")).collect();
    let fix = format!("set {server} up as each harness's guide says: {}", guides.join("; "));
    Some(Problem::new("mcp", file, None, why, fix))
}

/// The keys of the table at `table` in a JSON or TOML file, by its
/// extension; none when the file or the table is not there.
fn servers_in(path: &Path, table: &[String]) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut value: Value = match path.extension()?.to_str()? {
        "json" => serde_json::from_str(&text).ok()?,
        "toml" => serde_json::to_value(text.parse::<toml::Table>().ok()?).ok()?,
        _ => return None,
    };
    for key in table {
        value = value.get(key)?.clone();
    }
    Some(value.as_object()?.keys().cloned().collect())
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

/// A template's files, its `team.md` named for the new weave; its
/// `template.md` is the template's own.
fn template_files(
    templates: &Path,
    template: &str,
    name: &str,
) -> Result<Vec<(String, String)>, String> {
    let dir = templates.join(template);
    let team_md = std::fs::read_to_string(dir.join("team.md")).map_err(|_| {
        let held: Vec<String> = std::fs::read_dir(templates)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        format!("no template {template}; there are: {}", held.join(", "))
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

/// A team of one agent, whose triggers are its work.
fn self_weave(name: &str, harness: &str) -> Vec<(String, String)> {
    let team_md = format!(
        "---\nname: {name}\ndoes: Does one kind of work on its own\non:\n  - every: 1d\n    \
         say: Do the day's round.\n---\n\nSay what this team does each day.\n"
    );
    let agent = format!(
        "---\nname: agent\ndoes: Does the round\nexecution:\n  harness: {harness}\noutput:\n  \
         expect: What it did this round, and what it left for me\n---\n\nSay how.\n"
    );
    vec![("team.md".into(), team_md), ("agents/agent.md".into(), agent)]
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
