//! A team's file changed in place: only the lines that differ.

use super::*;

/// A file's content hash, as a Save names the text it read: the SHA-256 of
/// its bytes, in hex.
pub fn hash(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// What a diff changes in the folder of the team `name`, as its page shows
/// it: each file and its lines, each its sign (`+`, `-` or a space) and its
/// words; `⋯` between two parts of a file.
pub fn edits(diff: &str, name: &str) -> serde_json::Value {
    let mut files: Vec<(String, Vec<[String; 2]>)> = Vec::new();
    let folder = format!("/.fab7/weaves/{name}/");
    let mut in_file = false;
    for line in diff.lines() {
        if let Some(paths) = line.strip_prefix("diff --git ") {
            let path = paths.rsplit_once(&folder).map_or(paths, |(_, file)| file);
            files.push((path.to_string(), Vec::new()));
            in_file = false;
            continue;
        }
        let Some((_, lines)) = files.last_mut() else { continue };
        if line.starts_with("@@") {
            if in_file {
                lines.push([" ".into(), "⋯".into()]);
            }
            in_file = true;
        } else if in_file && line.starts_with(['+', '-', ' ']) {
            lines.push([line[..1].into(), line[1..].into()]);
        }
    }
    files.iter().map(|(file, lines)| serde_json::json!({"file": file, "lines": lines})).collect()
}

/// The frontmatter with each top-level key set to a plain value, or taken
/// out, on its own line, leaving every other line as written, comments
/// included. None when a key is dotted, a value is no plain value, or a key
/// holds more than its one line: the whole frontmatter is written again then.
pub(super) fn edit_lines(
    front: &str,
    sets: &[(&str, Option<serde_json::Value>)],
) -> Option<String> {
    let mut lines: Vec<String> = front.lines().map(str::to_string).collect();
    for (key, value) in sets {
        if key.contains('.') || value.as_ref().is_some_and(|v| v.is_object() || v.is_array()) {
            return None;
        }
        let at = lines
            .iter()
            .position(|l| l.strip_prefix(key).and_then(|r| r.strip_prefix(':')).is_some());
        let nested = |i: usize| lines.get(i + 1).is_some_and(|l| l.starts_with([' ', '\t', '-']));
        if at.is_some_and(nested) {
            return None;
        }
        let line = match value {
            Some(v) => {
                let v = yaml_serde::to_string(v).ok()?;
                Some(format!("{key}: {}", v.trim()))
            }
            None => None,
        };
        match (at, line) {
            (Some(i), Some(new)) => {
                let comment = lines[i].find(" #").map(|c| lines[i][c..].to_string());
                let value_end =
                    comment.as_ref().map_or(lines[i].len(), |c| lines[i].len() - c.len());
                let pad = lines[i][..value_end].len() - lines[i][..value_end].trim_end().len();
                lines[i] = format!("{new}{}{}", " ".repeat(pad), comment.unwrap_or_default());
            }
            (Some(i), None) => {
                lines.remove(i);
            }
            (None, Some(new)) => lines.push(new),
            (None, None) => {}
        }
    }
    Some(lines.iter().map(|l| format!("{l}\n")).collect())
}

/// One of a weave's files with its frontmatter changed: each `(key, value)`
/// set, a dotted key reaching into a mapping (`limits.agents_at_once`), or
/// taken out with no value; and its body replaced when one is given. What
/// it does not name stays as it was. None when the file has no frontmatter
/// that reads.
pub fn edit(
    text: &str,
    sets: &[(&str, Option<serde_json::Value>)],
    body: Option<&str>,
) -> Option<String> {
    use yaml_serde::{Mapping, Value};
    let (front, kept) = split(text)?;
    if body.is_none()
        && let Some(front) = edit_lines(front, sets)
    {
        return Some(format!("---\n{front}---\n{kept}"));
    }
    let mut map: Value = match front.trim().is_empty() {
        true => Value::Mapping(Mapping::new()),
        false => yaml_serde::from_str(front).ok()?,
    };
    for (key, value) in sets {
        let keys: Vec<&str> = key.split('.').collect();
        let (last, path) = keys.split_last()?;
        let mut at = &mut map;
        for k in path {
            let Value::Mapping(m) = at else { return None };
            let k = Value::String(k.to_string());
            if !m.get(&k).is_some_and(Value::is_mapping) {
                m.insert(k.clone(), Value::Mapping(Mapping::new()));
            }
            at = m.get_mut(&k)?;
        }
        let Value::Mapping(m) = at else { return None };
        let k = Value::String(last.to_string());
        match value {
            Some(v) => {
                m.insert(k, yaml_serde::to_value(v).ok()?);
            }
            None => {
                m.shift_remove(&k);
            }
        }
    }
    // A mapping emptied by what was taken out goes too.
    if let Value::Mapping(m) = &mut map {
        m.retain(|_, v| !v.as_mapping().is_some_and(Mapping::is_empty));
    }
    let front = yaml_serde::to_string(&map).ok()?;
    let body = match body {
        Some(b) => format!("\n{}\n", b.trim()),
        None => kept.to_string(),
    };
    Some(format!("---\n{front}---\n{body}"))
}
