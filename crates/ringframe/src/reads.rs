//! Which changed files an Eval counts and does not read, as the project marks
//! them now. Nothing is written.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::evaluate::{self, EvalError};

/// Each of `paths` that is counted and not read, with why: a lock file, one
/// marked generated or vendored in `.gitattributes`, or one in `binary`, in
/// that order.
fn why_not_read<'a>(
    root: &Path,
    paths: &'a [String],
    binary: &BTreeSet<String>,
) -> Result<Vec<(&'a str, &'static str)>, EvalError> {
    let (generated, vendored) = marked(root, paths)?;
    Ok(paths
        .iter()
        .filter_map(|p| {
            let name = p.rsplit('/').next().unwrap_or(p);
            let kind = if crate::evidence::LOCK_FILES.contains(&name) {
                "lock"
            } else if generated.contains(p) {
                "generated"
            } else if vendored.contains(p) {
                "vendored"
            } else if binary.contains(p) {
                "binary"
            } else {
                return None;
            };
            Some((p.as_str(), kind))
        })
        .collect())
}

/// How many of these files an Eval counts and does not read, as they are now.
pub(crate) fn skipped(root: &Path, paths: &[String]) -> Result<usize, EvalError> {
    let binary = |p: &&String| {
        let path = root.join(p);
        path.is_file() && !evaluate::untracked_is_text(&path)
    };
    let binary = paths.iter().filter(binary).cloned().collect();
    Ok(why_not_read(root, paths, &binary)?.len())
}

/// The paths marked generated, and those marked vendored, in
/// `.gitattributes`. The paths go on Git's input: a range can hold more of
/// them than a command line takes.
fn marked(
    root: &Path,
    paths: &[String],
) -> Result<(BTreeSet<String>, BTreeSet<String>), EvalError> {
    let (mut generated, mut vendored) = (BTreeSet::new(), BTreeSet::new());
    if paths.is_empty() {
        return Ok((generated, vendored));
    }
    let fail = |e: std::io::Error| evaluate::ledger("eval.no_git", format!("git: {e}"));
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["check-attr", "--stdin", "-z", "linguist-generated", "linguist-vendored"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(fail)?;
    let mut input = Vec::new();
    for p in paths {
        input.extend_from_slice(p.as_bytes());
        input.push(0);
    }
    let mut stdin = child.stdin.take().expect("piped");
    // Written beside the read, so neither side waits on a full pipe.
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let out = child.wait_with_output().map_err(fail)?;
    let _ = writer.join();
    let text = String::from_utf8_lossy(&out.stdout);
    let parts: Vec<&str> = text.split('\0').collect();
    for c in parts.chunks(3).filter(|c| c.len() == 3 && matches!(c[2], "set" | "true")) {
        match c[1] {
            "linguist-generated" => generated.insert(c[0].to_string()),
            _ => vendored.insert(c[0].to_string()),
        };
    }
    Ok((generated, vendored))
}
