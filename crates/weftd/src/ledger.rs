//! Following a ledger file on disk.
//!
//! The meaning of what is in it lives in [`weft_core::ledger`], which this
//! re-exports: the rules are testable without a filesystem, and reading one is
//! all that happens here.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::Value;

pub use weft_core::ledger::*;

/// A ledger being followed. Refresh is a stat, then a read of only new bytes.
pub struct Ledger {
    pub path: PathBuf,
    consumed: usize,
    head: Option<[u8; 32]>,
    events: Vec<Value>,
    moves: u64,
    /// How many of its moves the windows were told of.
    told: u64,
    /// What the events project to, built on first ask after each move: the
    /// run loop asks many times a second, and the ledger seldom moves.
    units: OnceLock<Arc<Vec<Unit>>>,
    record: OnceLock<Arc<weft_core::work::Record>>,
    /// What each completed Eval lists on its page: its record never changes.
    listed: Mutex<HashMap<String, Option<(usize, usize)>>>,
}

impl Ledger {
    pub fn at(project_root: &Path) -> Self {
        Self {
            path: project_root.join(".fab7/rf/ledger.jsonl"),
            consumed: 0,
            head: None,
            events: Vec::new(),
            moves: 0,
            told: 0,
            units: OnceLock::new(),
            record: OnceLock::new(),
            listed: Mutex::default(),
        }
    }

    /// How many times it has moved since it was first read: what was built
    /// from it is built again only when this changed.
    pub fn moves(&self) -> u64 {
        self.moves
    }

    /// Read it again: whether it moved since the windows were last told,
    /// whoever read it in between. They are told of it now.
    pub fn to_tell(&mut self) -> bool {
        self.refresh();
        std::mem::replace(&mut self.told, self.moves) != self.moves
    }

    pub fn units(&self) -> Arc<Vec<Unit>> {
        Arc::clone(self.units.get_or_init(|| Arc::new(project(&self.events))))
    }

    /// Its Evals and Seals, numbered in ledger order.
    pub fn record(&self) -> Arc<weft_core::work::Record> {
        Arc::clone(self.record.get_or_init(|| {
            let mut record = weft_core::work::record(&self.events);
            let mut listed = self.listed.lock().unwrap_or_else(|e| e.into_inner());
            let completed = record.evals.iter_mut().filter(|e| e.of.is_some() && e.completed());
            for e in completed {
                e.listed = *listed.entry(e.id.clone()).or_insert_with(|| {
                    self.path.parent().and_then(|rf| crate::record::listed(rf, &e.id))
                });
            }
            Arc::new(record)
        }))
    }

    /// Returns true when anything new was folded in.
    pub fn refresh(&mut self) -> bool {
        let Ok(meta) = std::fs::metadata(&self.path) else {
            return false;
        };
        let size = meta.len() as usize;
        if size == self.consumed && self.head.is_some() {
            return false;
        }
        let Ok(bytes) = std::fs::read(&self.path) else {
            return false;
        };
        let head = head_digest(&bytes);
        // Shrunk, or rewritten from the start: the cache cannot be trusted.
        if size < self.consumed || (self.head.is_some() && self.head != head) {
            self.consumed = 0;
            self.events.clear();
            self.moves += 1;
            self.units = OnceLock::new();
            self.record = OnceLock::new();
        }
        self.head = head;
        let (mut new, used) = parse_prefix(&bytes[self.consumed..]);
        if new.is_empty() && used == 0 {
            return false;
        }
        self.consumed += used;
        self.events.append(&mut new);
        self.moves += 1;
        self.units = OnceLock::new();
        self.record = OnceLock::new();
        true
    }
}

fn head_digest(bytes: &[u8]) -> Option<[u8; 32]> {
    if bytes.is_empty() {
        return None;
    }
    // Cheap change detector over the first block: a rewritten ledger is a
    // different ledger, and must be re-read from zero rather than appended to.
    let n = bytes.len().min(4096);
    let mut out = [0u8; 32];
    for (i, b) in bytes[..n].iter().enumerate() {
        out[i % 32] ^= b.rotate_left((i % 8) as u32);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn compiled(id: &str, title: &str, host: &str, mode: &str) -> Value {
        json!({
            "schema": "ringframe.ledger/1", "event_id": "evt_1", "type": "ask.compiled",
            "time": "2026-09-19T14:02:00Z", "id": id,
            "actor": {"kind": "human", "id": "local-user"}, "links": [],
            "data": {
                "title": title, "selected_capability": "native_plan", "delivery_mode": mode,
                "host": {"name": host, "profile_id": host,
                         "session_ref": "01a0bdb6-1d1f", "session_ref_source": "capture"},
                "source": {"role": "source_intent", "path": "x", "bytes": 2, "sha256": "a"},
                "prompt": {"role": "generated_prompt", "path": "y", "bytes": 9, "sha256": "b"},
                "source_verified": "exact", "limitations": [],
                "classification": {}, "route_explanation": {}
            }
        })
    }

    fn ev(kind: &str, id: &str, data: Value) -> Value {
        json!({
            "schema": "ringframe.ledger/1", "event_id": "evt_x", "type": kind,
            "time": "2026-09-19T14:03:00Z", "id": id,
            "actor": {"kind": "human", "id": "local-user"}, "links": [], "data": data
        })
    }

    fn lines(events: &[Value]) -> Vec<u8> {
        let mut out = Vec::new();
        for e in events {
            out.extend_from_slice(serde_json::to_string(e).unwrap().as_bytes());
            out.push(b'\n');
        }
        out
    }

    #[test]
    fn folding_new_lines_matches_reading_the_whole_file() {
        let dir = std::env::temp_dir().join(format!("weft-ledger-{}", std::process::id()));
        let rf = dir.join(".fab7/rf");
        std::fs::create_dir_all(&rf).unwrap();
        let path = rf.join("ledger.jsonl");

        std::fs::write(&path, lines(&[compiled("ask_1", "one", "codex", "human_handoff")]))
            .unwrap();
        let mut led = Ledger::at(&dir);
        assert!(led.refresh());
        assert_eq!(led.units().len(), 1);
        assert!(!led.refresh(), "an untouched ledger reports no change");

        let mut grown = lines(&[compiled("ask_1", "one", "codex", "human_handoff")]);
        grown.extend(lines(&[ev("ask.confirmed", "ask_1", json!({"confirmation": {}}))]));
        std::fs::write(&path, &grown).unwrap();
        assert!(led.refresh());

        let folded = led.units();
        let (all, _) = parse_prefix(&grown);
        assert_eq!(*folded, project(&all), "folding must equal a full re-read");
        assert_eq!(folded[0].sent, Sent::ReadyToSend);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_rewritten_ledger_is_read_from_zero_rather_than_appended_to() {
        let dir = std::env::temp_dir().join(format!("weft-rewrite-{}", std::process::id()));
        let rf = dir.join(".fab7/rf");
        std::fs::create_dir_all(&rf).unwrap();
        let path = rf.join("ledger.jsonl");

        std::fs::write(&path, lines(&[compiled("ask_1", "first", "codex", "human_handoff")]))
            .unwrap();
        let mut led = Ledger::at(&dir);
        led.refresh();
        assert_eq!(led.units()[0].title, "first");

        std::fs::write(
            &path,
            lines(&[
                compiled("ask_9", "replaced", "claude-code", "human_handoff"),
                compiled("ask_8", "and another", "claude-code", "human_handoff"),
            ]),
        )
        .unwrap();
        led.refresh();
        let units = led.units();
        assert_eq!(units.len(), 2);
        assert_eq!(units[0].title, "replaced");

        std::fs::remove_dir_all(&dir).ok();
    }
}
