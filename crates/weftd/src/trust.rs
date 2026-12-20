//! Whether a harness would ask for trust in a folder, read from its own
//! record on this machine. The rule is [`weft_core::trust`].

use std::path::{Path, PathBuf};

use serde_json::Value;
pub use weft_core::trust::*;

use crate::harness::{Harness, OnThisMachine};

/// Whether `h` would ask before it works in `folder`. One whose file declares
/// no record is never known to be trusted.
pub fn asks(h: &Harness, folder: &Path) -> bool {
    let home = h.config_home();
    asks_at(h, &home, h.config_home_from(None, crate::harness::home()) == home, folder)
}

/// The same, with its configuration in `home`.
fn asks_at(h: &Harness, home: &Path, default_home: bool, folder: &Path) -> bool {
    let Some(t) = &h.trust else { return true };
    if t.off.as_ref().is_some_and(|off| off.says(&table(&home.join(&off.file)))) {
        return false;
    }
    let file = t.default_file.as_ref().filter(|_| default_home).unwrap_or(&t.file);
    t.asks(&place(folder), &table(&home.join(file)))
}

/// The MCP servers `folder` names that the person has not answered `h` about,
/// for one that starts them unasked with no terminal.
pub fn servers(h: &Harness, folder: &Path) -> Vec<String> {
    servers_at(h, &h.config_home(), folder)
}

fn servers_at(h: &Harness, home: &Path, folder: &Path) -> Vec<String> {
    let Some(s) = &h.servers else { return Vec::new() };
    let Place { folder, repository, main } = place(folder);
    let files: Vec<_> = folder.ancestors().map(|over| table(&over.join(&s.file))).collect();
    let kept = [Some(&folder), repository.as_ref(), main.as_ref()].into_iter().flatten();
    let project = kept.flat_map(|root| s.project.iter().map(move |f| root.join(f)));
    let own = s.settings.iter().map(|f| home.join(f));
    s.unanswered(&files, &own.chain(project).map(|f| table(&f)).collect::<Vec<_>>())
}

/// A TOML or JSON file as one value; null when it is missing or does not read.
pub(crate) fn table(path: &Path) -> Value {
    let Ok(text) = std::fs::read_to_string(path) else { return Value::Null };
    if path.extension().is_some_and(|e| e == "toml") {
        toml::from_str(&text).unwrap_or_default()
    } else {
        serde_json::from_str(&text).unwrap_or_default()
    }
}

/// `folder` with its links resolved, and the repositories it belongs to.
fn place(folder: &Path) -> Place {
    let folder = folder.canonicalize().unwrap_or_else(|_| folder.to_path_buf());
    let repository = folder.ancestors().find(|p| p.join(".git").exists()).map(Path::to_path_buf);
    let main = repository.as_deref().and_then(main_of);
    Place { folder, repository, main }
}

/// The repository `root` is a worktree of: its `.git` is then a file naming
/// `<main>/.git/worktrees/<name>`, and that folder names it back. A folder
/// that only claims to be one takes no other's trust.
fn main_of(root: &Path) -> Option<PathBuf> {
    let file = root.join(".git");
    let named = std::fs::read_to_string(&file).ok()?;
    let kept = root.join(named.strip_prefix("gitdir:")?.trim()).canonicalize().ok()?;
    let back = std::fs::read_to_string(kept.join("gitdir")).ok()?;
    if kept.join(back.trim()).canonicalize().ok()? != file.canonicalize().ok()? {
        return None;
    }
    let git = kept.parent().filter(|p| p.ends_with("worktrees"))?.parent()?;
    git.ends_with(".git").then(|| git.parent().map(Path::to_path_buf))?
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use weft_core::harness::fixture::file;

    use super::*;

    /// The four, in the order of the columns below.
    const FOUR: [&str; 4] = ["claude-code", "codex", "grok", "antigravity"];

    fn harness(name: &str) -> Harness {
        Harness::of(name, &file(name)).unwrap()
    }

    fn git(at: &Path, args: &[&str]) {
        let who = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
        let out = Command::new("git").arg("-C").arg(at).args(who).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    fn repo(at: PathBuf) -> PathBuf {
        std::fs::create_dir_all(&at).unwrap();
        git(&at, &["init", "-q"]);
        git(&at, &["commit", "-q", "--allow-empty", "-m", "first"]);
        at
    }

    /// The harness's record of a yes for each of `folders`, as it writes it.
    fn record(name: &str, home: &Path, folders: &[&Path]) {
        let each = |f: &dyn Fn(&str) -> String, between: &str| {
            folders.iter().map(|p| f(p.to_str().unwrap())).collect::<Vec<_>>().join(between)
        };
        let (file, text) = match name {
            "claude-code" => {
                let projects =
                    each(&|p| format!(r#""{p}":{{"hasTrustDialogAccepted":true}}"#), ",");
                (".claude.json", format!(r#"{{"projects":{{{projects}}}}}"#))
            }
            "codex" => (
                "config.toml",
                each(&|p| format!("[projects.\"{p}\"]\ntrust_level = \"trusted\"\n"), "\n"),
            ),
            "grok" => (
                "trusted_folders.toml",
                each(&|p| format!("[folders.\"{p}\"]\ntrusted = true\n"), "\n"),
            ),
            _ => {
                let list = each(&|p| format!("\"{p}\""), ",");
                ("settings.json", format!(r#"{{"trustedWorkspaces":[{list}]}}"#))
            }
        };
        std::fs::write(home.join(file), text).unwrap();
    }

    /// Who asks in `folder` once `trusted` hold a yes, as a letter each.
    fn who_asks(folder: &Path, trusted: &[&Path]) -> String {
        FOUR.iter()
            .map(|name| {
                let home = tempfile::tempdir().unwrap();
                record(name, home.path(), trusted);
                if asks_at(&harness(name), home.path(), false, folder) { 'a' } else { '-' }
            })
            .collect()
    }

    /// As Claude Code asked in its own terminal.
    #[test]
    fn a_server_waits_until_it_is_answered_for_the_repository() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (home, own) = (root.join("home"), repo(root.join("own")));
        std::fs::create_dir_all(&home).unwrap();
        let inside = own.join("inside");
        std::fs::create_dir_all(&inside).unwrap();
        let tree = root.join("tree");
        git(&own, &["worktree", "add", "-q", tree.to_str().unwrap()]);
        let names = |at: &Path, name: &str| {
            let text = format!(r#"{{"mcpServers":{{"{name}":{{}}}}}}"#);
            std::fs::write(at.join(".mcp.json"), text).unwrap();
        };
        names(&root, "above");
        names(&own, "here");
        let waits = |name: &str, at: &Path| servers_at(&harness(name), &home, at).join(" ");
        assert_eq!(waits("claude-code", &own), "above here");
        assert_eq!(waits("codex", &own), "", "its trust in the folder covers them");
        std::fs::create_dir_all(own.join(".claude")).unwrap();
        let answer = |no: &str| {
            let text = format!(r#"{{"disabledMcpjsonServers":[{no}]}}"#);
            std::fs::write(own.join(".claude/settings.local.json"), text).unwrap();
        };
        answer(r#""above""#);
        assert_eq!(waits("claude-code", &own), "here");
        assert_eq!(waits("claude-code", &inside), "here");
        assert_eq!(
            waits("claude-code", &tree),
            "",
            "the worktree names none, the one above is answered"
        );
        std::fs::write(home.join("settings.json"), r#"{"enabledMcpjsonServers":["here"]}"#)
            .unwrap();
        assert_eq!(waits("claude-code", &own), "");
    }

    /// What each of the four did in its own terminal: `a` it asked, `-` it
    /// did not (Claude Code, Codex, Grok Build, Antigravity).
    #[test]
    fn a_folder_is_asked_about_where_the_harness_itself_asks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let yes = repo(root.join("yes"));
        let inside = yes.join("plain");
        std::fs::create_dir_all(&inside).unwrap();
        let nested = repo(yes.join("nested"));
        let link = root.join("link");
        std::os::unix::fs::symlink(&yes, &link).unwrap();
        let worktree = root.join("worktree");
        git(&yes, &["worktree", "add", "-q", worktree.to_str().unwrap()]);
        let bare = root.join("bare");
        let bare_inside = bare.join("plain");
        std::fs::create_dir_all(&bare_inside).unwrap();
        let bare_repo = repo(bare.join("repo"));
        let fresh = repo(root.join("fresh"));

        let trusted = [yes.as_path(), bare.as_path()];
        for (folder, asks, what) in [
            (&fresh, "aaaa", "a repository nobody trusted"),
            (&yes, "----", "a trusted one"),
            (&inside, "---a", "a plain folder in it"),
            (&nested, "aaaa", "another repository in it"),
            (&link, "----", "a link to it"),
            (&worktree, "---a", "a worktree of it"),
            (&bare, "----", "a trusted folder in no repository"),
            (&bare_inside, "--aa", "a plain folder in that"),
            (&bare_repo, "aaaa", "a repository in that"),
        ] {
            assert_eq!(who_asks(folder, &trusted), asks, "{what}");
        }
        // Codex asks in a repository only.
        assert_eq!(who_asks(&bare, &[]), "a-aa", "no repository, and nobody trusted it");
    }

    #[test]
    fn a_folder_that_only_claims_to_be_a_worktree_takes_no_trust() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let yes = repo(root.join("yes"));
        git(&yes, &["worktree", "add", "-q", root.join("real").to_str().unwrap()]);
        let fake = root.join("fake");
        std::fs::create_dir_all(&fake).unwrap();
        std::fs::copy(root.join("real/.git"), fake.join(".git")).unwrap();
        assert_eq!(who_asks(&fake, &[&yes]), "aaaa");
    }

    #[test]
    fn a_no_a_broken_record_and_no_record_hold_no_yes() {
        let dir = tempfile::tempdir().unwrap();
        let folder = repo(dir.path().canonicalize().unwrap().join("it"));
        let home = tempfile::tempdir().unwrap();
        for name in FOUR {
            assert!(asks_at(&harness(name), home.path(), false, &folder), "{name}: none");
        }
        for (name, file, text) in [
            (
                "claude-code",
                ".claude.json",
                r#"{"projects":{"IT":{"hasTrustDialogAccepted":false}}}"#,
            ),
            ("codex", "config.toml", "[projects.\"IT\"]\ntrust_level = \"untrusted\"\n"),
            ("grok", "trusted_folders.toml", "[folders.\"IT\"\ntrusted = true\n"),
            ("antigravity", "settings.json", r#"{"trustedWorkspaces":["IT""#),
        ] {
            let text = text.replace("IT", folder.to_str().unwrap());
            std::fs::write(home.path().join(file), text).unwrap();
            assert!(asks_at(&harness(name), home.path(), false, &folder), "{name}");
        }
    }

    #[test]
    fn grok_build_with_its_question_off_asks_nowhere() {
        let home = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let grok = &harness("grok");
        std::fs::write(home.path().join("config.toml"), "[folder_trust]\nenabled = false\n")
            .unwrap();
        assert!(!asks_at(grok, home.path(), false, folder.path()));
        std::fs::write(home.path().join("config.toml"), "[folder_trust]\nenabled = true\n")
            .unwrap();
        assert!(asks_at(grok, home.path(), false, folder.path()));
    }

    #[test]
    fn claude_code_keeps_its_record_beside_its_default_home_and_inside_any_other() {
        let person = tempfile::tempdir().unwrap();
        let home = person.path().join(".claude");
        std::fs::create_dir_all(&home).unwrap();
        let folder = repo(person.path().canonicalize().unwrap().join("it"));
        record("claude-code", person.path(), &[&folder]);
        let claude = &harness("claude-code");
        assert!(!asks_at(claude, &home, true, &folder));
        assert!(asks_at(claude, &home, false, &folder));
    }
}
