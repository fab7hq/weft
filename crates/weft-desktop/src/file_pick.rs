//! The message field's `@`: a word that starts with it, at the caret, lists
//! the project's files that match what follows, and the one picked takes the
//! word's place as `@path`, as every harness's own input reads it.

use std::ops::Range;
use std::path::Path;
use std::process::Command;

/// How many files the list shows.
pub const SHOWN: usize = 8;
/// How many files a project's list holds at most.
const MOST: usize = 50_000;

/// The `@` word the caret is at the end of: its range, `@` included, and
/// what follows the `@`. A word starts after whitespace or at the start.
pub fn mention_at(text: &str, caret: usize) -> Option<(Range<usize>, &str)> {
    let before = text.get(..caret)?;
    let start = before
        .rfind(char::is_whitespace)
        .map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
    let word = &before[start..];
    let query = word.strip_prefix('@')?;
    Some((start..caret, query))
}

/// The files that match `query`, best first: a name that starts with it,
/// a name that holds it, a path that holds it, a path that holds its
/// letters in order; shallower and shorter first within each. Case is not
/// minded. An empty query lists the shallowest files.
pub fn matches<'a>(files: &'a [String], query: &str, limit: usize) -> Vec<&'a str> {
    let q = query.to_lowercase();
    let mut ranked: Vec<(u8, usize, usize, &str)> = files
        .iter()
        .filter_map(|f| {
            let path = f.to_lowercase();
            let name = path.rsplit('/').next().unwrap_or(&path);
            let tier = if q.is_empty() || name.starts_with(&q) {
                0
            } else if name.contains(&q) {
                1
            } else if path.contains(&q) {
                2
            } else if in_order(&path, &q) {
                3
            } else {
                return None;
            };
            Some((tier, f.matches('/').count(), f.len(), f.as_str()))
        })
        .collect();
    ranked.sort();
    ranked.into_iter().take(limit).map(|(.., f)| f).collect()
}

/// Whether `text` holds `letters` in order.
fn in_order(text: &str, letters: &str) -> bool {
    let mut rest = text.chars();
    letters.chars().all(|l| rest.any(|c| c == l))
}

/// A project's files, relative to its root: the ones Git tracks and the
/// new ones it does not ignore; in a folder Git does not know, every file
/// outside a hidden folder.
pub fn project_files(root: &Path) -> Vec<String> {
    let git = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-z", "--cached", "--others", "--exclude-standard"])
        .output()
        .ok()
        .filter(|o| o.status.success());
    match git {
        Some(out) => {
            let mut files: Vec<String> = out
                .stdout
                .split(|b| *b == 0)
                .filter(|p| !p.is_empty())
                .filter_map(|p| String::from_utf8(p.to_vec()).ok())
                .take(MOST)
                .collect();
            files.dedup();
            files
        }
        None => {
            let mut files = Vec::new();
            walk(root, root, &mut files);
            files.sort();
            files
        }
    }
}

fn walk(root: &Path, dir: &Path, files: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if files.len() >= MOST {
            return;
        }
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        match entry.file_type() {
            Ok(t) if t.is_dir() => walk(root, &path, files),
            Ok(t) if t.is_file() => {
                if let Ok(rel) = path.strip_prefix(root) {
                    files.push(rel.to_string_lossy().into_owned());
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_that_starts_with_at_is_a_mention() {
        assert_eq!(mention_at("@", 1), Some((0..1, "")));
        assert_eq!(mention_at("look at @src/ma", 15), Some((8..15, "src/ma")));
        assert_eq!(mention_at("line\n@é", 8), Some((5..8, "é")));
        assert_eq!(mention_at("mail me@home", 12), None, "not at a word's start");
        assert_eq!(mention_at("@a b", 4), None, "the caret is past it");
        assert_eq!(mention_at("@abc", 2), Some((0..2, "a")), "only up to the caret");
    }

    #[test]
    fn names_come_before_paths_and_shallow_before_deep() {
        let files: Vec<String> = [
            "src/main.rs",
            "crates/x/src/main.rs",
            "src/domain.rs",
            "docs/MAIN-notes.md",
            "m/a/i/n",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            matches(&files, "main", 10),
            [
                "src/main.rs",
                "docs/MAIN-notes.md",
                "crates/x/src/main.rs",
                "src/domain.rs",
                "m/a/i/n"
            ]
        );
        assert_eq!(matches(&files, "src/", 2), ["src/main.rs", "src/domain.rs"]);
        assert_eq!(matches(&files, "", 2), ["src/main.rs", "src/domain.rs"]);
        assert!(matches(&files, "zzz", 10).is_empty());
    }

    #[test]
    fn a_folder_git_does_not_know_is_walked_without_hidden_folders() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/.cache")).unwrap();
        std::fs::write(dir.path().join("a/one.txt"), "").unwrap();
        std::fs::write(dir.path().join("a/.cache/x"), "").unwrap();
        std::fs::write(dir.path().join("top.md"), "").unwrap();
        assert_eq!(project_files(dir.path()), ["a/one.txt", "top.md"]);
    }

    #[test]
    fn a_git_project_lists_its_tracked_and_new_files_but_not_its_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(dir.path())
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            )
        };
        git(&["init", "-q"]);
        std::fs::write(dir.path().join(".gitignore"), "out/\n").unwrap();
        std::fs::create_dir(dir.path().join("out")).unwrap();
        std::fs::write(dir.path().join("out/built"), "").unwrap();
        std::fs::write(dir.path().join("kept.rs"), "").unwrap();
        git(&["add", "kept.rs"]);
        std::fs::write(dir.path().join("new.rs"), "").unwrap();
        let mut files = project_files(dir.path());
        files.sort();
        assert_eq!(files, [".gitignore", "kept.rs", "new.rs"]);
    }
}
