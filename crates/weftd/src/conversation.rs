//! An agent's conversation, read from its harness's own transcript only when
//! a device asks for it. weftd keeps the file's path per pane in memory, and
//! nothing it reads: each read opens the file, reads only the bytes it
//! needs, and turns them into items with `weft_core::conversation`.
//!
//! A file is read only when its canonical path is inside the harness's
//! configuration home and it is the pane's session's: named
//! `<session>.jsonl`, or in a folder named for the session. A hook's payload
//! is the harness's, but anything the agent runs can send a signal with the
//! pane's token, so a forged path can point nowhere else.

use serde_json::{Value, json};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use weft_core::conversation::{Conversation, Cursor, Item};

/// Most items in a page.
pub const PAGE: usize = 50;

/// How much more of the file a page reads each time it needs more.
const CHUNK: u64 = 64 << 10;

/// The pane's transcript, when one is known or found and allowed: the path a
/// hook named, else the newest file `find` gives for the session. A named
/// path that is not the session's own is passed over for `find`: a harness's
/// sub-agent can report its parent's session with its own transcript.
pub fn file(c: &Conversation, home: &Path, session: &str, named: Option<&Path>) -> Option<PathBuf> {
    named.and_then(|p| allowed(home, session, p)).or_else(|| {
        let pattern = c.find.as_deref()?.replace("{session}", session);
        allowed(home, session, &newest(home, &pattern)?)
    })
}

/// `path`, canonical, when it is inside `home` and the session's.
fn allowed(home: &Path, session: &str, path: &Path) -> Option<PathBuf> {
    let path = path.canonicalize().ok()?;
    let home = home.canonicalize().ok()?;
    let inside = path.strip_prefix(&home).ok()?;
    let named_for = inside.file_name()?.to_str()?.ends_with(&format!("{session}.jsonl"))
        || inside.parent()?.components().any(|c| c.as_os_str() == session);
    (named_for && path.is_file()).then_some(path)
}

/// The newest file under `home` matching a pattern whose parts may hold `*`.
fn newest(home: &Path, pattern: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = pattern.split('/').filter(|p| !p.is_empty()).collect();
    let mut found = vec![home.to_path_buf()];
    for (n, part) in parts.iter().enumerate() {
        let last = n + 1 == parts.len();
        found = found
            .iter()
            .filter_map(|dir| std::fs::read_dir(dir).ok())
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_str().is_some_and(|name| matches(part, name)))
            .filter(|e| e.file_type().is_ok_and(|t| if last { t.is_file() } else { t.is_dir() }))
            .map(|e| e.path())
            .collect();
    }
    let modified = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    found.into_iter().max_by_key(modified)
}

/// Whether a name matches a part of a pattern, where `*` is any run of characters.
fn matches(part: &str, name: &str) -> bool {
    let mut pieces = part.split('*');
    let first = pieces.next().unwrap_or_default();
    let Some(mut rest) = name.strip_prefix(first) else { return false };
    let pieces: Vec<&str> = pieces.collect();
    for (n, piece) in pieces.iter().enumerate() {
        if n + 1 == pieces.len() {
            return rest.ends_with(piece);
        }
        match rest.find(piece) {
            Some(at) => rest = &rest[at + piece.len()..],
            None => return false,
        }
    }
    rest.is_empty()
}

/// What a read gives a device.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// A page: its items, newest last, and the cursors before and after it.
    Page { items: Vec<Item>, before: Option<Cursor>, after: Cursor },
    /// What was added since a cursor, and the next one.
    Grown { items: Vec<Item>, after: Cursor },
    /// Nothing was added.
    Same,
    /// The file shrank or was replaced: read the newest page again.
    Reset,
    /// No file, or one that is not lines of JSON.
    Unreadable,
}

impl Answer {
    /// As `read conversation` answers it.
    pub fn json(&self) -> Value {
        match self {
            Answer::Page { items, before, after } => json!({"conversation": {
                "readable": true, "items": items,
                "before": before.map(Cursor::text), "after": after.text()}}),
            Answer::Grown { items, after } => {
                json!({"conversation": {"readable": true, "items": items, "after": after.text()}})
            }
            Answer::Same => json!({"conversation": {"readable": true, "items": []}}),
            Answer::Reset => json!({"conversation": {"reset": true}}),
            Answer::Unreadable => json!({"conversation": {"readable": false, "items": []}}),
        }
    }
}

/// Which file this is, so a replaced one is told apart.
fn identity(meta: &std::fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    meta.ino()
}

fn classify_with_sense(
    sense: Option<&weft_sense::SenseModel>,
    harness: &str,
    entry_type: &str,
    snippet: &str,
) -> Option<weft_core::conversation::ClassifiedEntry> {
    use weft_core::conversation::ClassifiedEntry;
    use weft_sense::{ConversationEntry, TranscriptSnippet};
    let reading =
        sense?.classify_conversation_entry(&TranscriptSnippet { harness, entry_type, snippet })?;
    Some(match reading.kind {
        ConversationEntry::PersonMessage => ClassifiedEntry::PersonMessage,
        ConversationEntry::AgentReply => ClassifiedEntry::AgentReply,
        ConversationEntry::ToolOk => ClassifiedEntry::ToolOk,
        ConversationEntry::ToolErr => ClassifiedEntry::ToolErr,
        ConversationEntry::InternalSkip => ClassifiedEntry::InternalSkip,
    })
}

/// What the agent said last in a transcript: the text of its newest reply,
/// read back page by page from the end. None when it said nothing, or the
/// file cannot be read.
pub fn last_reply(c: &Conversation, path: Option<&Path>) -> Option<String> {
    let mut before = None;
    loop {
        let Answer::Page { items, before: b, .. } = page(c, path, before) else { return None };
        let said = items.iter().rev().find(|i| i.kind == weft_core::conversation::Kind::Agent);
        if let Some(text) = said.and_then(|i| i.text.clone()).filter(|t| !t.trim().is_empty()) {
            return Some(text);
        }
        before = Some(b?);
    }
}

/// The first thing the person said in it that `takes` makes something of,
/// read no further than that, and only so far into a file that has none.
pub fn first_said<T>(
    c: &Conversation,
    path: &Path,
    takes: impl Fn(&str) -> Option<T>,
) -> Option<T> {
    use std::io::BufRead as _;
    const MOST: u64 = 8 << 20;
    let file = std::io::BufReader::new(std::fs::File::open(path).ok()?.take(MOST));
    file.split(b'\n').map_while(Result::ok).find_map(|mut line| {
        line.push(b'\n');
        let items = c.read(&line, 0).ok()?.items;
        let mut said = items.iter().filter(|i| i.kind == weft_core::conversation::Kind::Person);
        said.find_map(|i| takes(i.text.as_deref()?))
    })
}

/// The newest page, or the page that ends where `before` starts.
pub fn page(c: &Conversation, path: Option<&Path>, before: Option<Cursor>) -> Answer {
    page_with_sense(c, "unknown", path, before, None)
}

/// The newest page, refined by `weft-sense` Head 2 when available.
pub fn page_with_sense(
    c: &Conversation,
    harness: &str,
    path: Option<&Path>,
    before: Option<Cursor>,
    sense: Option<&weft_sense::SenseModel>,
) -> Answer {
    let Some(mut f) = path.and_then(|p| std::fs::File::open(p).ok()) else {
        return Answer::Unreadable;
    };
    let Ok(meta) = f.metadata() else { return Answer::Unreadable };
    let file = identity(&meta);
    if before.is_some_and(|b| b.file != file || b.at > meta.len()) {
        return Answer::Reset;
    }
    // The end of the last whole line: an unfinished one is read when it is.
    let Some(whole) = last_line_end(&mut f, meta.len()) else { return Answer::Unreadable };
    let end = before.map_or(whole, |b| b.at);
    // Read back a chunk at a time, keeping the bytes of a line cut at the
    // chunk's start for the next, until the page is full or the file starts.
    let (mut lo, mut cut, mut items) = (end, Vec::new(), Vec::new());
    while lo > 0 && items.len() < PAGE {
        let from = (lo - cut.len() as u64).saturating_sub(CHUNK);
        let mut bytes = vec![0; (lo - cut.len() as u64 - from) as usize];
        if f.seek(SeekFrom::Start(from)).and_then(|_| f.read_exact(&mut bytes)).is_err() {
            return Answer::Unreadable;
        }
        bytes.extend_from_slice(&cut);
        let start = match (from, bytes.iter().position(|&b| b == b'\n')) {
            (0, _) => 0,
            (_, Some(n)) => n + 1,
            // One line longer than what was read: read further back.
            (_, None) => {
                cut = bytes;
                continue;
            }
        };
        let Ok(read) = c.read_with_classifier(&bytes[start..], from + start as u64, |et, snip| {
            classify_with_sense(sense, harness, et, snip)
        }) else {
            return Answer::Unreadable;
        };
        items.splice(0..0, read.items);
        lo = from + start as u64;
        bytes.truncate(start);
        cut = bytes;
    }
    // At most a page, of whole lines: a line's items are never split.
    let line = |i: &Item| Cursor::line(&i.id).unwrap_or(0);
    let mut first = items.len().saturating_sub(PAGE);
    if first > 0 {
        let cut_line = line(&items[first]);
        if line(&items[first - 1]) == cut_line {
            first = items.iter().position(|i| line(i) > cut_line).unwrap_or(first);
            if first == items.len() {
                first = items.iter().position(|i| line(i) == cut_line).unwrap_or(0);
            }
        }
    }
    let items = items.split_off(first);
    let before = if first == 0 && lo == 0 {
        None
    } else {
        Some(Cursor { file, at: items.first().map_or(lo, line) })
    };
    Answer::Page { items, before, after: Cursor { file, at: whole } }
}

/// What was added after a cursor.
pub fn after(c: &Conversation, path: Option<&Path>, after: Cursor) -> Answer {
    after_with_sense(c, "unknown", path, after, None)
}

/// What was added after a cursor, refined by `weft-sense` Head 2 when available.
pub fn after_with_sense(
    c: &Conversation,
    harness: &str,
    path: Option<&Path>,
    after: Cursor,
    sense: Option<&weft_sense::SenseModel>,
) -> Answer {
    let Some(mut f) = path.and_then(|p| std::fs::File::open(p).ok()) else {
        return Answer::Unreadable;
    };
    let Ok(meta) = f.metadata() else { return Answer::Unreadable };
    if identity(&meta) != after.file || meta.len() < after.at {
        return Answer::Reset;
    }
    if meta.len() == after.at {
        return Answer::Same;
    }
    let mut bytes = Vec::new();
    if f.seek(SeekFrom::Start(after.at)).and_then(|_| f.read_to_end(&mut bytes)).is_err() {
        return Answer::Unreadable;
    }
    match c.read_with_classifier(&bytes, after.at, |et, snip| {
        classify_with_sense(sense, harness, et, snip)
    }) {
        Err(_) => Answer::Unreadable,
        Ok(read) if read.end == 0 => Answer::Same,
        Ok(read) => Answer::Grown {
            items: read.items,
            after: Cursor { file: after.file, at: after.at + read.end as u64 },
        },
    }
}

/// Where the file's last whole line ends.
fn last_line_end(f: &mut std::fs::File, len: u64) -> Option<u64> {
    let mut end = len;
    let mut byte = [0u8; 4096];
    while end > 0 {
        let from = end.saturating_sub(byte.len() as u64);
        let n = (end - from) as usize;
        f.seek(SeekFrom::Start(from)).ok()?;
        f.read_exact(&mut byte[..n]).ok()?;
        if let Some(i) = byte[..n].iter().rposition(|&b| b == b'\n') {
            return Some(from + i as u64 + 1);
        }
        end = from;
    }
    Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use weft_core::conversation::Kind;
    use weft_core::harness::fixture::file as harness_file;

    fn grok() -> Conversation {
        Conversation::of(&harness_file("grok")["conversation"]).unwrap()
    }

    const FIXTURE: &str = include_str!("../../weft-core/tests/fixtures/conversation/grok.jsonl");

    /// A configuration home holding one session's transcript, as Grok keeps it.
    fn home(session: &str, text: &str) -> (tempfile::TempDir, PathBuf) {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("sessions/%2Fw").join(session);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("updates.jsonl"), text).unwrap();
        let path = dir.join("updates.jsonl");
        (home, path)
    }

    #[test]
    fn the_file_is_the_sessions_inside_the_configuration_home() {
        let (h, path) = home("s1", FIXTURE);
        let found = file(&grok(), h.path(), "s1", None).expect("found by find");
        assert_eq!(found, path.canonicalize().unwrap());
        assert_eq!(file(&grok(), h.path(), "s1", Some(&path)), Some(found.clone()));
        assert_eq!(file(&grok(), h.path(), "s2", Some(&path)), None, "another session's file");
        assert_eq!(file(&grok(), h.path(), "s2", None), None);
        // A named path that is not allowed is never read: the session's own
        // file is, as when no path was named.
        let outside = tempfile::tempdir().unwrap();
        let elsewhere = outside.path().join("s1/updates.jsonl");
        std::fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
        std::fs::write(&elsewhere, FIXTURE).unwrap();
        let own = Some(found.clone());
        assert_eq!(file(&grok(), h.path(), "s1", Some(&elsewhere)), own, "outside the home");
        let link = h.path().join("sessions/%2Fw/s1/link.jsonl");
        std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
        assert_eq!(file(&grok(), h.path(), "s1", Some(&link)), own, "a link out of the home");
        assert_eq!(file(&grok(), h.path(), "s1", path.parent()), own, "a folder");
        assert_eq!(file(&grok(), h.path(), "s2", Some(&elsewhere)), None, "nothing of s2's");
    }

    /// A Codex sub-agent's hook names the parent's session with the
    /// sub-agent's own rollout: the pane keeps reading the parent's.
    #[test]
    fn a_sub_agents_transcript_leaves_the_sessions_own_in_view() {
        let codex = Conversation::of(&harness_file("codex")["conversation"]).unwrap();
        let h = tempfile::tempdir().unwrap();
        let day = h.path().join("sessions/2026/11/22");
        std::fs::create_dir_all(&day).unwrap();
        let own = day.join("rollout-2026-11-22T08-00-00-parent.jsonl");
        let sub = day.join("rollout-2026-11-22T08-30-00-child.jsonl");
        std::fs::write(&own, "{}\n").unwrap();
        std::fs::write(&sub, "{}\n").unwrap();
        let found = file(&codex, h.path(), "parent", Some(&sub));
        assert_eq!(found, Some(own.canonicalize().unwrap()));
    }

    /// Each harness's transcript gives the agent's last reply, read from
    /// the end: the same as the last reply a reading of the whole file finds.
    #[test]
    fn the_last_reply_is_the_newest_thing_the_agent_said_on_every_harness() {
        let fixtures = [
            (
                "claude-code",
                include_str!("../../weft-core/tests/fixtures/conversation/claude-code.jsonl"),
            ),
            ("codex", include_str!("../../weft-core/tests/fixtures/conversation/codex.jsonl")),
            ("grok", include_str!("../../weft-core/tests/fixtures/conversation/grok.jsonl")),
            (
                "antigravity",
                include_str!("../../weft-core/tests/fixtures/conversation/antigravity.jsonl"),
            ),
        ];
        for (harness, text) in fixtures {
            let c = Conversation::of(&harness_file(harness)["conversation"]).unwrap();
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("t.jsonl");
            std::fs::write(&path, text).unwrap();
            let mut all = Vec::new();
            let mut before = None;
            while let Answer::Page { items, before: b, .. } = page(&c, Some(&path), before) {
                all.splice(0..0, items);
                match b {
                    Some(b) => before = Some(b),
                    None => break,
                }
            }
            let want =
                all.iter().rev().find(|i| i.kind == Kind::Agent).and_then(|i| i.text.clone());
            assert!(want.is_some(), "{harness}'s fixture has a reply");
            assert_eq!(last_reply(&c, Some(&path)), want, "{harness}");
        }
        assert_eq!(last_reply(&grok(), None), None, "no file");
    }

    #[test]
    fn a_pattern_part_matches_any_run_for_a_star() {
        assert!(matches("rollout-*-abc.jsonl", "rollout-2026-10-14T01-02-03-abc.jsonl"));
        assert!(!matches("rollout-*-abc.jsonl", "rollout-x-abd.jsonl"));
        assert!(matches("*", "anything"));
        assert!(matches("abc.jsonl", "abc.jsonl") && !matches("abc.jsonl", "xabc.jsonl"));
    }

    /// Many short lines: pages from the end hold every item once, in order,
    /// and none reads more than it needs.
    #[test]
    fn pages_from_the_end_cover_every_item_once() {
        let line = |n: usize| {
            json!({"timestamp": n, "params": {"update": {"sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": format!("reply {n}")}}}})
        };
        let noise = json!({"timestamp": 1, "params": {"update": {"sessionUpdate": "agent_thought_chunk",
            "content": {"type": "text", "text": "x".repeat(70_000)}}}});
        let text: String =
            (0..130)
                .map(|n| {
                    if n == 60 {
                        format!("{noise}\n{}\n", line(n))
                    } else {
                        format!("{}\n", line(n))
                    }
                })
                .collect();
        let (_h, path) = home("s1", &format!("{text}{{\"unfinished"));
        let mut seen = Vec::new();
        let mut before = None;
        loop {
            let Answer::Page { items, before: b, after } = page(&grok(), Some(&path), before)
            else {
                panic!()
            };
            assert!(items.len() <= PAGE);
            assert_eq!(after.at as usize, text.len(), "the unfinished line is not read");
            seen.splice(0..0, items.into_iter().map(|i| i.text.unwrap()));
            match b {
                Some(b) => before = Some(b),
                None => break,
            }
        }
        assert_eq!(seen, (0..130).map(|n| format!("reply {n}")).collect::<Vec<_>>());
    }

    #[test]
    fn after_gives_only_new_lines_and_a_replaced_or_shrunk_file_resets() {
        let lines: Vec<&str> = FIXTURE.lines().collect();
        let (_h, path) = home("s1", &format!("{}\n", lines[..10].join("\n")));
        let Answer::Page { after: from, .. } = page(&grok(), Some(&path), None) else { panic!() };
        assert_eq!(after(&grok(), Some(&path), from), Answer::Same, "the length has not changed");
        std::fs::write(&path, format!("{}\n", lines.join("\n"))).unwrap();
        let Answer::Grown { items, after: next } = after(&grok(), Some(&path), from) else {
            panic!()
        };
        assert!(items.iter().any(|i| i.kind == Kind::Step));
        let whole = page(&grok(), Some(&path), None);
        let Answer::Page { items: all, .. } = &whole else { panic!() };
        assert_eq!(all[all.len() - items.len()..], items[..], "the same items and ids");
        assert_eq!(after(&grok(), Some(&path), next), Answer::Same);
        std::fs::write(&path, "{}\n").unwrap();
        assert_eq!(after(&grok(), Some(&path), next), Answer::Reset, "shrunk");
        let other = path.with_file_name("other.jsonl");
        std::fs::write(&other, FIXTURE).unwrap();
        std::fs::rename(&other, &path).unwrap();
        assert_eq!(after(&grok(), Some(&path), from), Answer::Reset, "replaced");
        assert_eq!(page(&grok(), Some(&path), Some(from)), Answer::Reset);
    }

    #[test]
    fn no_file_or_one_that_is_not_json_is_unreadable() {
        assert_eq!(page(&grok(), None, None), Answer::Unreadable);
        let (_h, path) = home("s1", "not json\n");
        assert_eq!(page(&grok(), Some(&path), None), Answer::Unreadable);
    }

    #[test]
    fn antigravity_conversation_reads_with_sense_head2() {
        let agy = Conversation::of(&harness_file("antigravity")["conversation"]).unwrap();
        let agy_fixture =
            include_str!("../../weft-core/tests/fixtures/conversation/antigravity.jsonl");
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("brain/s-agy/.system_generated/logs");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("transcript.jsonl");
        std::fs::write(&path, agy_fixture).unwrap();

        let found = file(&agy, home.path(), "s-agy", None).expect("found by brain/{session} find");
        assert_eq!(found, path.canonicalize().unwrap());

        let pinned = crate::versions::tests::TESTED_SHA256;
        let bundle = weft_sense::manifest::bundle_for_tests(pinned).unwrap();
        let sense = weft_sense::SenseModel::load(&bundle).ok();
        let Answer::Page { items, .. } =
            page_with_sense(&agy, "antigravity", Some(&found), None, sense.as_ref())
        else {
            panic!("expected readable Antigravity conversation page");
        };
        let outcomes: Vec<Option<bool>> =
            items.iter().filter(|i| i.kind == Kind::Outcome).map(|i| i.failed).collect();
        assert_eq!(outcomes, vec![Some(false), Some(true)]);
        assert!(
            !items.iter().any(|i| i.text.as_deref().is_some_and(|t| t.contains("SYSTEM_MESSAGE"))),
            "<SYSTEM_MESSAGE> is filtered out"
        );
    }
}
