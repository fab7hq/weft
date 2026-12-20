//! No harness in either program's code, and no screen text Weft
//! reads to guess an agent's state: harness-profile.md §5 test 2,
//! turn-state.md §6 test 7.
//!
//! Weft names no harness anywhere it ships or runs: not in its code or its
//! comments, its examples, its scripts or its installer. The words are every
//! harness's id, title and program, read from Weft's own fixture harness files,
//! so a harness added there is covered here without an edit. RingFrame's code
//! may know its hosts' profiles by name no more than as quoted literals.
//!
//! Weft reads a pane's screen only to guard its own typing, never to guess an
//! agent's state: the mode a prompt entered (as the profile names it),
//! whether the screen changed and has gone still, and the paste mode the
//! agent asked for. Drawing a pane for the person is not a read. A send is
//! proven by what the harness reports it received, so no harness's way of
//! drawing a paste is in Weft's code.

use std::path::{Path, PathBuf};

/// Hook names, which only a plugin's `hooks.json` may know.
const HOOKS: &[&str] = &[
    "SessionStart",
    "UserPromptSubmit",
    "PermissionRequest",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "PreInvocation",
    "PostInvocation",
    "\"Stop\"",
    "\"Notification\"",
    "conversationId",
    "AskUserQuestion",
];

/// The screen text `blocked.rs` matched to decide an agent was waiting or busy.
const SCREEN: &[&str] = &[
    "Press enter to continue",
    "Enter to confirm",
    "Allow command?",
    "Do you want to proceed?",
    "Do you trust",
    "trust this folder",
    "Update available",
    "Press t to trust",
    "esc to interrupt",
    "looks_blocked",
    "looks_busy",
    "idle_pane",
];

/// How harnesses draw a long paste, which Weft once read to guard its typing:
/// a fold placeholder, a scroll line. A line naming all of a group's words is
/// a harness's screen in Weft's code.
const PASTE_SCREEN: &[&[&str]] = &[&["[Pasted text"], &["[Pasted Content"], &["↑", "more lines"]];

/// The only functions that read a pane's screen, and why each may.
const SCREEN_READS: &[&str] = &[
    "wait_for",            // the mode a prompt entered, as the profile names it
    "gone_quiet",          // whether the screen changed and has gone still
    "bracketed_paste",     // the paste mode the agent asked for, not its words
    "with_pane_screen_in", // drawing a pane for the person
    "title",               // the window title its program set, which may name its session
];

/// Every harness a Weft fixture harness file defines: its id, its title and
/// its program.
fn harness_words() -> Vec<String> {
    let dir = root().join("crates/weft-core/tests/fixtures/harnesses");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).expect("fixture harness files").flatten() {
        let path = entry.path();
        out.push(path.file_stem().and_then(|s| s.to_str()).expect("an id").to_string());
        let text = std::fs::read_to_string(&path).expect("harness file");
        for key in ["title", "program"] {
            if let Some(value) = text
                .lines()
                .find(|l| l.starts_with(&format!("{key} = ")))
                .and_then(|l| l.split('"').nth(1))
            {
                out.push(value.to_string());
            }
        }
    }
    assert!(
        out.iter().any(|w| w == "antigravity") && out.iter().any(|w| w == "agy"),
        "the Antigravity fixture, its id and its program: {out:?}"
    );
    assert!(out.len() >= 9, "the fixture files named too few harnesses: {out:?}");
    out.sort();
    out.dedup();
    out
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Every file under these directories and files, with its text.
fn files(roots: &[&str]) -> Vec<(PathBuf, String)> {
    fn walk(path: &Path, out: &mut Vec<PathBuf>) {
        if path.is_dir() {
            for entry in std::fs::read_dir(path).expect("a directory").flatten() {
                walk(&entry.path(), out);
            }
        } else {
            out.push(path.to_path_buf());
        }
    }
    let mut paths = Vec::new();
    for r in roots {
        walk(&root().join(r), &mut paths);
    }
    paths
        .into_iter()
        // The CLI's shared test fixtures are a test module of their own, and
        // so is any `…tests.rs` and what is in a `src/…/tests/`, declared under
        // `#[cfg(test)]`; a snapshot is a test's expected screen.
        .filter(|p| {
            !p.ends_with("ringframe/src/testing.rs") && !p.to_string_lossy().ends_with("tests.rs")
        })
        .filter(|p| !p.components().any(|c| c.as_os_str() == "snapshots"))
        .filter(|p| {
            !p.to_string_lossy().split_once("/src/").is_some_and(|(_, p)| p.contains("/tests/"))
        })
        .filter_map(|p| std::fs::read_to_string(&p).ok().map(|text| (p, text)))
        .collect()
}

/// Each non-test line of a file, with its number: a Rust file's
/// `#[cfg(test)]` items left out, and its comments too unless `comments`.
fn lines(path: &Path, text: &str, comments: bool) -> Vec<(usize, String)> {
    if path.extension().is_none_or(|e| e != "rs") {
        return text.lines().enumerate().map(|(n, l)| (n + 1, l.to_string())).collect();
    }
    let mut out = Vec::new();
    let (mut skipping, mut depth, mut pending) = (false, 0i64, false);
    for (n, line) in text.lines().enumerate() {
        let t = line.trim_start();
        if pending && !line.contains('{') && line.trim_end().ends_with(';') {
            // A test item with no body, such as `mod tests;`.
            pending = false;
            continue;
        }
        if skipping || pending {
            // Inside a `#[cfg(test)]` item: skip until its braces close.
            depth += line.matches('{').count() as i64 - line.matches('}').count() as i64;
            if pending && line.contains('{') {
                (pending, skipping) = (false, true);
            }
            if skipping && depth <= 0 {
                (skipping, depth) = (false, 0);
            }
            continue;
        }
        if t.starts_with("#[cfg(test)]") || t.starts_with("#[cfg(any(test") {
            (pending, depth) = (true, 0);
            continue;
        }
        if comments || !t.starts_with("//") {
            out.push((n + 1, line.to_string()));
        }
    }
    out
}

/// Whether `word` is in `line` as a whole word, in any case.
fn names(line: &str, word: &str) -> bool {
    let (line, word) = (line.to_lowercase(), word.to_lowercase());
    let edge = |c: Option<char>| c.is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
    line.match_indices(&word).any(|(at, _)| {
        edge(line[..at].chars().next_back()) && edge(line[at + word.len()..].chars().next())
    })
}

const WEFT: &[&str] = &[
    "src",
    "crates/weft-core/src",
    "crates/weft-proto/src",
    "crates/weft-desktop/src",
    "crates/weftd/src",
];

#[test]
fn weft_names_no_harness_in_what_it_ships_or_runs() {
    let words = harness_words();
    let scanned = [WEFT, &["examples", "bin", "install.sh"]].concat();
    let mut found = Vec::new();
    for (path, text) in files(&scanned) {
        for (n, line) in lines(&path, &text, true) {
            for w in words.iter().filter(|w| names(&line, w)) {
                found.push(format!("{}:{n} names {w}: {}", path.display(), line.trim()));
            }
        }
    }
    assert!(found.is_empty(), "Weft still names a harness:\n{}", found.join("\n"));
}

/// What a harness's own stream says, from its fixture harness file: the
/// socket, the methods it is greeted with and read by, and the arguments
/// that mark its shared server. A harness's stream is an adapter,
/// and the adapter is data. An agent's own session speaks one of three
/// protocols, whose words are code in `weftd/src/agent`: a harness is named
/// there no more than anywhere else.
fn stream_words() -> Vec<String> {
    let dir = root().join("crates/weft-core/tests/fixtures/harnesses");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).expect("fixture harness files").flatten() {
        let id = entry.path().file_stem().and_then(|s| s.to_str()).expect("an id").to_string();
        let h = weft_core::harness::fixture::file(&id);
        let l = &h["listen"];
        let texts = |v: &serde_json::Value| -> Vec<String> {
            v.as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m["method"].as_str().map(String::from))
                .collect()
        };
        out.extend(l["socket"].as_str().map(String::from));
        out.extend(texts(&l["hello"]));
        out.extend(texts(&l["on"]));
        out.extend(h["session_env"].as_str().map(String::from));
        out.extend(
            h["server_args"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| a.as_str().map(String::from)),
        );
    }
    assert!(out.len() >= 4, "a fixture harness file names a stream: {out:?}");
    out.sort();
    out.dedup();
    out
}

#[test]
fn no_harness_stream_is_in_wefts_code() {
    let words = stream_words();
    let mut found = Vec::new();
    let protocols = root().join("crates/weftd/src/agent");
    for (path, text) in files(WEFT).into_iter().filter(|(p, _)| !p.starts_with(&protocols)) {
        for (n, line) in lines(&path, &text, true) {
            for w in words.iter().filter(|w| line.contains(w.as_str())) {
                found.push(format!("{}:{n} names {w}: {}", path.display(), line.trim()));
            }
        }
    }
    assert!(found.is_empty(), "a harness's stream is in Weft's code:\n{}", found.join("\n"));
}

#[test]
fn no_hook_or_screen_text_is_left_in_either_programs_code() {
    let quoted: Vec<String> = harness_words().iter().map(|w| format!("\"{w}\"")).collect();
    let mut found = Vec::new();
    for (path, text) in files(&[WEFT, &["crates/ringframe/src"]].concat()) {
        let ringframe = path.starts_with(root().join("crates/ringframe"));
        // The words both clients show are a person's words, such as a Stop
        // button, never a hook's name or what a harness drew.
        let shown = path.ends_with("crates/weft-core/src/words.rs");
        for (n, line) in lines(&path, &text, false) {
            let names = quoted.iter().filter(|_| ringframe).map(String::as_str);
            let hooks = HOOKS.iter().filter(|_| !shown).copied();
            let screen = SCREEN.iter().filter(|_| !shown).copied();
            for needle in names.chain(hooks).chain(screen) {
                if line.contains(needle) {
                    found.push(format!("{}:{n} names {needle}: {}", path.display(), line.trim()));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "the code still names what only a profile, a harness file or a plugin may:\n{}",
        found.join("\n")
    );
}

#[test]
fn weft_reads_a_screen_only_where_it_guards_its_own_typing() {
    let mut found = Vec::new();
    for (path, text) in files(WEFT) {
        let mut inside = String::new();
        for (n, line) in lines(&path, &text, false) {
            if let Some(name) = line.split("fn ").nth(1).and_then(|r| r.split(['(', '<']).next()) {
                inside = name.trim().to_string();
            }
            if line.contains("with_term(") && !SCREEN_READS.contains(&inside.as_str()) {
                found.push(format!("{}:{n} in {inside}: {}", path.display(), line.trim()));
            }
        }
    }
    assert!(found.is_empty(), "a new screen read:\n{}", found.join("\n"));
}

#[test]
fn no_harness_s_way_of_drawing_a_paste_is_in_weft_s_code() {
    let mut found = Vec::new();
    for (path, text) in files(WEFT) {
        for (n, line) in lines(&path, &text, true) {
            for group in PASTE_SCREEN.iter().filter(|g| g.iter().all(|w| line.contains(w))) {
                found.push(format!("{}:{n} names {group:?}: {}", path.display(), line.trim()));
            }
        }
    }
    assert!(found.is_empty(), "Weft reads how a harness draws a paste:\n{}", found.join("\n"));
}
