//! The frozen event sequences under `tests/fixtures/baseline/events` hold together:
//! every manifest names its sequence, its four harnesses and its cases, each
//! case's events are in time order and match its files line for line, and
//! each case keeps what weftd did apart from what the pane contract requires.

use std::path::{Path, PathBuf};

use serde_json::Value;

const SEQUENCES: [&str; 10] = [
    "first-launch",
    "ready-then-dialog",
    "quiet-work",
    "interruption",
    "question",
    "permission",
    "error",
    "reconnect",
    "late-child-report",
    "exit",
];
const HARNESSES: [&str; 4] = ["claude-code", "codex", "grok", "antigravity"];
const STATUSES: [&str; 3] = ["captured", "unavailable", "not_captured"];
const DELIVERY: [&str; 4] = ["allow_once_if_verified", "hold", "none", "invalidate"];
const ATTENTION: [&str; 4] = ["needs_you", "none", "uncertain", "clear"];
const SOURCES: [(&str, &str); 3] =
    [("hook", "hooks.jsonl"), ("receipt", "receipts.jsonl"), ("weftd", "weftd.jsonl")];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/baseline/events")
}

fn read_json(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn lines(path: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
        .collect()
}

fn text<'a>(v: &'a Value, key: &str, at: &str) -> &'a str {
    v[key].as_str().filter(|s| !s.is_empty()).unwrap_or_else(|| panic!("{at}: no {key}"))
}

/// A key that could hold a secret carries nothing but the redaction mark.
fn no_secrets(v: &Value, at: &str) {
    match v {
        Value::Object(map) => {
            for (k, x) in map {
                let lower = k.to_lowercase();
                let secret = ["token", "secret", "password", "api_key", "apikey", "credential"]
                    .iter()
                    .any(|w| lower.contains(w));
                if secret && let Some(s) = x.as_str() {
                    assert_eq!(s, "<redacted>", "{at}: {k} is not redacted");
                }
                no_secrets(x, at);
            }
        }
        Value::Array(items) => items.iter().for_each(|x| no_secrets(x, at)),
        _ => {}
    }
}

fn expectation(case: &Value, column: &str, at: &str) -> Value {
    let v = &case[column];
    assert!(v.is_object(), "{at}: no {column} column");
    assert!(v.get("delivery").is_some(), "{at}: {column} has no delivery");
    assert!(v.get("attention").is_some(), "{at}: {column} has no attention");
    v.clone()
}

fn check_case(seq: &str, dir: &Path, case: &Value) -> String {
    let folder = text(case, "folder", seq);
    let at = format!("{seq}/{folder}");
    assert_eq!(text(case, "id", &at), at);
    let harness = text(case, "harness", &at);
    assert!(HARNESSES.contains(&harness), "{at}: unknown harness {harness}");

    let source = &case["source"];
    let sample = text(source, "sample", &at);
    assert!(sample.starts_with("hostlab/sandbox/runs/weft/"), "{at}: source {sample}");
    let weft = text(&source["revision"], "weft", &at);
    assert!(
        weft.len() == 40 && weft.chars().all(|c| c.is_ascii_hexdigit()),
        "{at}: revision {weft}"
    );
    assert!(source["revision"]["candidate"].is_string(), "{at}: no candidate");

    let events = case["events"].as_array().unwrap_or_else(|| panic!("{at}: no events"));
    assert!(!events.is_empty(), "{at}: no events");
    let times: Vec<i64> = events.iter().map(|e| e["t_ms"].as_i64().expect("t_ms")).collect();
    assert!(times.windows(2).all(|w| w[0] <= w[1]), "{at}: events out of order");

    let here = dir.join(folder);
    assert!(here.is_dir(), "{at}: no folder");
    let mut kept = 0;
    for (src, file) in SOURCES {
        let mine: Vec<&Value> = events.iter().filter(|e| e["src"] == src).collect();
        let named = case["files"].get(src).and_then(Value::as_str);
        if mine.is_empty() {
            assert!(named.is_none(), "{at}: {file} named but no {src} events");
            assert!(!here.join(file).exists(), "{at}: stray {file}");
            continue;
        }
        assert_eq!(named, Some(file), "{at}: {src} events but {file} not named");
        let rows = lines(&here.join(file));
        assert_eq!(rows.len(), mine.len(), "{at}: {file} and its events differ");
        for (i, (row, e)) in rows.iter().zip(&mine).enumerate() {
            assert_eq!(e["line"].as_u64(), Some(i as u64), "{at}: {file} line {i}");
            assert_eq!(row["t_ms"], e["t_ms"], "{at}: {file} line {i} time");
            let name = match src {
                "hook" => row["args"].as_array().and_then(|a| a.last()).cloned(),
                _ => row.get("event").cloned(),
            };
            assert_eq!(name.as_ref(), Some(&e["name"]), "{at}: {file} line {i} name");
            no_secrets(row, &at);
        }
        kept += mine.len();
    }
    assert_eq!(kept, events.len(), "{at}: an event of an unknown source");
    let files = std::fs::read_dir(&here).expect("case folder").count();
    assert_eq!(files, case["files"].as_object().map_or(0, |m| m.len()), "{at}: stray files");

    expectation(case, "observed", &at);
    let contract = expectation(case, "contract", &at);
    let delivery = text(&contract, "delivery", &at);
    assert!(DELIVERY.contains(&delivery), "{at}: contract delivery {delivery}");
    let attention = text(&contract, "attention", &at);
    assert!(ATTENTION.contains(&attention), "{at}: contract attention {attention}");
    assert!(contract["rows"].as_array().is_some_and(|r| !r.is_empty()), "{at}: no contract rows");
    harness.to_string()
}

#[test]
fn every_frozen_sequence_holds_together() {
    let root = root();
    let mut found: Vec<String> = std::fs::read_dir(&root)
        .expect("fixtures")
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    found.sort();
    let mut wanted: Vec<String> = SEQUENCES.iter().map(|s| s.to_string()).collect();
    wanted.sort();
    assert_eq!(found, wanted, "the sequences on disk");

    let readme = std::fs::read_to_string(root.join("README.md")).expect("README.md");
    for seq in SEQUENCES {
        assert!(readme.contains(&format!("| {seq} |")), "README's matrix has no {seq} row");
        let dir = root.join(seq);
        let m = read_json(&dir.join("manifest.json"));
        assert_eq!(m["schema"], "weft.baseline.events/1", "{seq}");
        assert_eq!(m["sequence"], seq);
        let cases = m["cases"].as_array().unwrap_or_else(|| panic!("{seq}: no cases"));
        let with: Vec<String> = cases.iter().map(|c| check_case(seq, &dir, c)).collect();

        let marks = m["harnesses"].as_object().unwrap_or_else(|| panic!("{seq}: no harnesses"));
        assert_eq!(marks.len(), HARNESSES.len(), "{seq}: harnesses");
        for h in HARNESSES {
            let mark = &marks[h];
            let status = text(mark, "status", seq);
            assert!(STATUSES.contains(&status), "{seq}/{h}: status {status}");
            text(mark, "why", seq);
            let has = with.iter().any(|w| w == h);
            match status {
                "captured" => assert!(has, "{seq}/{h}: captured but no case"),
                "not_captured" => assert!(!has, "{seq}/{h}: a case but marked not captured"),
                _ => {
                    text(mark, "missing", &format!("{seq}/{h}"));
                }
            }
        }
    }
}
