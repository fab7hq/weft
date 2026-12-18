//! The scope examples under `tests/fixtures/baseline/scope` hold together: each
//! example keeps what its Eval took in beside what the review unit requires,
//! names its verdict, and points into its own ledger; the legacy example
//! points into the v0.8.5 state.

use std::path::{Path, PathBuf};

use serde_json::Value;

const EXAMPLES: [&str; 11] = [
    "selected-reply",
    "corrected-request",
    "two-goals-one-session",
    "one-change-across-panes",
    "team-strategy-one-worker",
    "team-strategy-two-workers",
    "team-strategy-one-retry",
    "reply-without-request",
    "fresh-reply-then-correction",
    "fresh-panes-separate-commits",
    "fresh-strategy-new-file",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/baseline/scope")
}

fn manifest() -> Value {
    let text = std::fs::read_to_string(root().join("manifest.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn ledger(example: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(root().join(example).join("ledger.jsonl")).unwrap();
    text.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

#[test]
fn every_example_keeps_both_columns_and_its_ledger_backs_what_was_observed() {
    let m = manifest();
    let examples = m["examples"].as_array().unwrap();
    let ids: Vec<&str> = examples.iter().map(|e| e["id"].as_str().unwrap()).collect();
    assert_eq!(ids, EXAMPLES);
    for e in examples {
        let id = e["id"].as_str().unwrap();
        for field in ["result", "intent", "evidence", "gaps"] {
            assert!(
                e["contract"][field].as_str().is_some_and(|s| !s.is_empty()),
                "{id}: contract.{field}"
            );
        }
        assert!(e["verdict"].as_str().is_some_and(|s| !s.is_empty()), "{id}: verdict");
        let records = ledger(id);
        let observed = e["observed"].as_array().unwrap();
        assert!(!observed.is_empty(), "{id}: an Eval was opened");
        for v in observed {
            let eval = v["eval"].as_str().unwrap();
            let opened = records
                .iter()
                .find(|r| r["type"] == "eval.opened" && r["id"] == eval)
                .unwrap_or_else(|| panic!("{id}: {eval} is in its ledger"));
            let asks: Vec<&Value> =
                v["asks"].as_array().unwrap().iter().map(|a| &a["ask"]).collect();
            let basis: Vec<&Value> =
                opened["data"]["basis"]["asks"].as_array().unwrap().iter().collect();
            assert_eq!(asks, basis, "{id}: the Asks observed are the Eval's basis");
        }
    }
}

#[test]
fn the_team_variants_differ_today_where_the_contract_gives_one_scope() {
    let m = manifest();
    let by = |id: &str| {
        m["examples"].as_array().unwrap().iter().find(|e| e["id"] == id).unwrap().clone()
    };
    let variants =
        ["team-strategy-one-worker", "team-strategy-two-workers", "team-strategy-one-retry"];
    let asks: Vec<usize> =
        variants.iter().map(|v| by(v)["observed"][0]["asks"].as_array().unwrap().len()).collect();
    assert_eq!(asks, [2, 2, 3], "a retry adds a request today");
    let files: Vec<Value> =
        variants.iter().map(|v| by(v)["observed"][0]["files"].clone()).collect();
    assert!(files.iter().all(|f| *f == files[0]), "the same deliverable: {files:?}");
}

#[test]
fn an_eval_with_no_ask_named_is_refused_by_weft_and_takes_every_open_ask_in_ringframe() {
    let m = manifest();
    let e = m["examples"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == "reply-without-request")
        .unwrap();
    assert_eq!(e["refused"][0]["code"], "no_unit");
    let open: Vec<&Value> = e["asks"].as_array().unwrap().iter().map(|a| &a["ask"]).collect();
    let taken: Vec<&Value> =
        e["observed"][0]["asks"].as_array().unwrap().iter().map(|a| &a["ask"]).collect();
    assert_eq!(taken, open);
}

#[test]
fn the_legacy_example_points_into_the_v085_state() {
    let m = manifest();
    let made = std::fs::read_to_string(root().join("../state/v0.8.5/made.json")).unwrap();
    let made: Value = serde_json::from_str(&made).unwrap();
    assert_eq!(m["legacy"]["ask"], made["ids"]["ask1"]);
    assert_eq!(m["legacy"]["eval"], made["ids"]["eval1"]);
    assert!(root().join(m["legacy"]["fixture"].as_str().unwrap()).is_file());
}
