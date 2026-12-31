//! A folder that is no Git repository, or has no first commit, made ready
//! for RingFrame as a person would make it, once they pick it, on a job
//! their window watches, each step held a moment so it is seen: the
//! check that found it, `git init`, a `.gitignore` made when there is none,
//! a first commit named `init` holding only that file, then RingFrame set
//! up. The person's own files stay theirs to commit.
//! A folder inside another repository is prepared only when that
//! repository tracks none of its files (it ignores the folder, or never
//! added it): one it tracks is part of that repository, and stays so.

use std::path::Path;

use weft_core::workspace::Needs;

use super::jobs::{self, Handle, Jobs};

/// Whether a project is set up for RingFrame. It is set up on the way in,
/// when it can be, off the run loop: the person is not asked, and the tree
/// says what is missing.
pub(super) struct Setup {
    /// What it still needs, if it is not.
    pub needs: Option<Needs>,
    /// When that was last asked, and whether it is being asked now.
    pub asked: std::time::Instant,
    pub asking: bool,
    /// The person's pick of it is being made ready.
    pub preparing: bool,
}

impl Default for Setup {
    fn default() -> Self {
        let asked = std::time::Instant::now();
        Setup { needs: None, asked, asking: false, preparing: false }
    }
}

/// Whether a refusal of RingFrame's set-up at `root` is one preparing mends.
fn mends(root: &Path, code: &str) -> bool {
    match code {
        "workspace.no_git" | "workspace.no_commit" => true,
        "workspace.not_repo_root" => {
            let tracked = std::process::Command::new("git")
                .args(["ls-files", "--", "."])
                .current_dir(root)
                .output();
            tracked.is_ok_and(|o| o.status.success() && o.stdout.is_empty())
        }
        _ => false,
    }
}

/// RingFrame set up at `root`, or what it still needs. When it refuses for
/// want of Git and `prepare` names the project's jobs, the folder is
/// prepared first, told on a job of kind `prepare`.
pub(super) fn set_up(root: &Path, prepare: Option<(&Jobs, usize)>) -> Option<Needs> {
    let code = crate::ringframe::init_refusal(root)?;
    let Some((jobs, at)) = prepare.filter(|_| mends(root, &code)) else {
        return Some(Needs::refused(Some(&code)));
    };
    let steps = vec![
        jobs::step("step.prep_checking", &[], None),
        jobs::step("step.prep_git", &[], None),
        jobs::step("step.prep_ignore", &[], None),
        jobs::step("step.prep_commit", &[], None),
        jobs::step("step.prep_ringframe", &[], None),
    ];
    let job = jobs.begin("prepare", Default::default(), Some(at), None, steps);
    job.now(0);
    std::thread::sleep(PAUSE);
    let done = prepared(root, &code, &job);
    job.end(done);
    crate::ringframe::init_refusal(root).map(|code| Needs::refused(Some(&code)))
}

/// A pause after each step, so the person sees each one go by.
const PAUSE: std::time::Duration = std::time::Duration::from_millis(500);

/// Each step after the check that found the folder wanting.
fn prepared(root: &Path, code: &str, job: &Handle) -> Result<(), String> {
    job.now(1);
    if code != "workspace.no_commit" {
        git(root, &["init", "--quiet"])?;
        std::thread::sleep(PAUSE);
    } else {
        job.skip(1);
    }
    job.now(2);
    let ignore = root.join(IGNORE);
    if !ignore.exists() {
        std::fs::write(&ignore, "").map_err(|e| format!("{IGNORE}: {e}"))?;
    }
    std::thread::sleep(PAUSE);
    job.now(3);
    git(root, &["add", "--", IGNORE])?;
    git(root, &["commit", "--quiet", "-m", "init", "--", IGNORE])?;
    std::thread::sleep(PAUSE);
    job.now(4);
    let done = match crate::ringframe::init_refusal(root) {
        None => Ok(()),
        Some(code) => Err(format!("RingFrame refused: {code}")),
    };
    std::thread::sleep(PAUSE);
    done
}

const IGNORE: &str = ".gitignore";

/// What is said when Git has no name and email to commit under: they are the
/// person's to set, and Weft never writes who they are.
pub(super) fn no_identity(said: &str) -> Option<&'static str> {
    let unknown = said.contains("Please tell me who you are");
    unknown.then(|| weft_core::words::word("why.git_identity"))
}

/// Git in `root`; its first line of complaint when it fails.
fn git(root: &Path, args: &[&str]) -> Result<(), String> {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    if let Some(why) = no_identity(&said) {
        return Err(why.to_string());
    }
    let line = said.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("git failed");
    Err(format!("git {}: {line}", args[0]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A job's moves, as the run loop would take them.
    fn jobs() -> (Jobs, std::sync::mpsc::Receiver<super::super::Wake>) {
        let (tx, rx) = std::sync::mpsc::channel();
        (Jobs::new(tx), rx)
    }

    fn git_out(root: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git").args(args).current_dir(root).output().unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// A folder with no Git: made a repository whose one commit, `init`,
    /// holds a new `.gitignore` alone; RingFrame set up.
    #[test]
    fn a_folder_with_no_git_is_made_a_repository_with_one_commit_and_set_up() {
        crate::ringframe::tests::fixture_home();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
        // SAFETY: nextest runs each test in a process of its own.
        unsafe {
            std::env::set_var("GIT_AUTHOR_NAME", "t");
            std::env::set_var("GIT_AUTHOR_EMAIL", "t@t");
            std::env::set_var("GIT_COMMITTER_NAME", "t");
            std::env::set_var("GIT_COMMITTER_EMAIL", "t@t");
        }
        assert_eq!(set_up(&root, None), Some(Needs::refused(Some("workspace.no_git"))), "asked");

        let (jobs, rx) = jobs();
        assert_eq!(set_up(&root, Some((&jobs, 0))), None, "set up");
        assert_eq!(git_out(&root, &["log", "--format=%s"]), "init");
        assert_eq!(std::fs::read_to_string(root.join(".gitignore")).unwrap(), "");
        assert_eq!(git_out(&root, &["ls-files"]), ".gitignore", "the person's files stay theirs");
        assert!(root.join(".fab7/rf").is_dir());
        let moves: Vec<String> = rx
            .try_iter()
            .filter_map(|w| match w {
                super::super::Wake::Progress { change, .. } => Some(match change {
                    jobs::Move::Begin { kind, .. } => kind,
                    jobs::Move::End(done) => format!("end {done:?}"),
                    _ => "move".into(),
                }),
                _ => None,
            })
            .collect();
        assert_eq!(moves.first().map(String::as_str), Some("prepare"), "{moves:?}");
        assert_eq!(moves.last().map(String::as_str), Some("end Ok(())"), "{moves:?}");
        assert_eq!(set_up(&root, Some((&jobs, 0))), None, "nothing more to do");
    }

    /// A repository with no commit gets only the commit; a folder inside
    /// another repository is made its own only when that one tracks nothing
    /// of it.
    #[test]
    fn a_repository_with_no_commit_is_committed_and_one_inside_another_only_if_untracked() {
        crate::ringframe::tests::fixture_home();
        // SAFETY: as above.
        unsafe {
            std::env::set_var("GIT_AUTHOR_NAME", "t");
            std::env::set_var("GIT_AUTHOR_EMAIL", "t@t");
            std::env::set_var("GIT_COMMITTER_NAME", "t");
            std::env::set_var("GIT_COMMITTER_EMAIL", "t@t");
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        git(&root, &["init", "--quiet"]).unwrap();
        std::fs::write(root.join(".gitignore"), "/target/\n").unwrap();
        let (jobs, _rx) = jobs();
        assert_eq!(set_up(&root, Some((&jobs, 0))), None);
        assert_eq!(git_out(&root, &["log", "--format=%s"]), "init");
        assert_eq!(std::fs::read_to_string(root.join(".gitignore")).unwrap(), "/target/\n");

        // A folder the repository tracks is part of it, and left so.
        let package = root.join("package");
        std::fs::create_dir(&package).unwrap();
        std::fs::write(package.join("lib.rs"), "\n").unwrap();
        git(&root, &["add", "package"]).unwrap();
        git(&root, &["commit", "--quiet", "-m", "package"]).unwrap();
        let refused = set_up(&package, Some((&jobs, 0)));
        assert_eq!(refused, Some(Needs::refused(Some("workspace.not_repo_root"))));
        assert!(!package.join(".git").exists(), "no repository put inside another");

        // One it tracks nothing in (ignored, or never added) is made its own.
        let own = root.join("target");
        std::fs::create_dir(&own).unwrap();
        std::fs::write(own.join("notes.md"), "\n").unwrap();
        assert_eq!(set_up(&own, Some((&jobs, 0))), None);
        assert_eq!(git_out(&own, &["rev-parse", "--show-toplevel"]), own.display().to_string());
        assert_eq!(git_out(&own, &["ls-files"]), ".gitignore");
    }
}
