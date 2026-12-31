//! A file nobody can hold in their head hides its faults. One stays under
//! [`LIMIT`] lines before its tests. Those that were longer when this was
//! written are named with their length: they may shrink and never grow.

use std::path::{Path, PathBuf};

const LIMIT: usize = 1000;

/// What is longer than it should be, and the most it may have.
const LONGER: &[(&str, usize)] = &[
    // The words on screen: a list, which nobody reads from end to end.
    ("crates/weft-core/src/words.rs", 1600),
];

/// The lines before the tests that stand at the end of a file.
fn before_tests(text: &str) -> usize {
    let lines: Vec<&str> = text.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        if line.starts_with("#[cfg(test)]") {
            let after = lines[i + 1..].iter().find(|l| !l.starts_with("#[")).unwrap_or(&"");
            if after.contains("mod ") && after.ends_with('{') {
                return i;
            }
        }
    }
    lines.len()
}

fn sources(at: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(at).unwrap().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" {
                sources(&path, found);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") {
            found.push(path);
        }
    }
}

#[test]
fn no_file_grows_past_what_can_be_read() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    sources(&root.join("src"), &mut files);
    for krate in std::fs::read_dir(root.join("crates")).unwrap().flatten() {
        sources(&krate.path().join("src"), &mut files);
    }
    assert!(files.len() > 100, "found {} files only", files.len());
    let mut wrong = Vec::new();
    for file in files {
        let name = file.strip_prefix(root).unwrap().to_string_lossy().into_owned();
        let lines = before_tests(&std::fs::read_to_string(&file).unwrap());
        match LONGER.iter().find(|(f, _)| *f == name) {
            Some((_, most)) if lines > *most => {
                wrong.push(format!("{name} has {lines} lines and may have {most}: split it"));
            }
            Some(_) if lines <= LIMIT => {
                wrong.push(format!("{name} has {lines} lines now: take it off the list"));
            }
            None if lines > LIMIT => {
                wrong.push(format!("{name} has {lines} lines, over {LIMIT}: split it"));
            }
            _ => {}
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
