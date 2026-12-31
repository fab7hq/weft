//! A change opened and kept as files.

use super::*;
use crate::testing::{a_sessions_work, asked, commit, eval_bench, review, works};

fn kept(ws: &Workspace, id: &str, name: &str) -> Value {
    let path = ws.rf_dir().join(format!("evals/{id}/{name}.json"));
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn open_publishes_the_windows_and_the_ledger_stays_whole() {
    eval_bench(|ws| {
        let id = review(ws, &a_sessions_work(ws));
        let ev = kept(ws, &id, "evidence");
        assert_eq!(ev["repos"][0]["name"], ".");
        let windows = ev["windows"].as_array().unwrap();
        let paths: BTreeSet<&str> = windows.iter().map(|w| w["path"].as_str().unwrap()).collect();
        assert_eq!(paths, ["docs/notes.md", "src/uptime.js", "tests/uptime.test.js"].into());
        let test = windows.iter().find(|w| w["path"] == "tests/uptime.test.js").unwrap();
        assert_eq!(test["class"], "test");
        let first = str_of(&windows[0], "id");
        assert!(window_text(ws, &id, &first).unwrap().starts_with("--- "));
        let unknown = window_text(ws, &id, "w_nope").unwrap_err().to_string();
        assert!(unknown.contains("eval.window_unknown"), "{unknown}");
        let hits = grep(ws, &id, "uptime = ()").unwrap();
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].contains("src/uptime.js:1"), "{hits:?}");
        assert_eq!(kept(ws, &id, "brief")["evidence"]["windows"], json!(windows.len()));
        let found = store::verify(ws).unwrap();
        assert_eq!(found, Vec::<Value>::new(), "every artifact referenced");
    });
}

#[test]
fn a_message_that_names_a_plan_part_gets_its_rows_and_their_evidence() {
    eval_bench(|ws| {
        let plan = "## Phase 1\n\n| # | Step | Done when |\n| --- | --- | --- |\n| 1 | Add `uptime_seconds` to the server. | A test calls `uptime_seconds`. |\n| 2 | Document it. | `docs/notes.md` says so. |\n";
        commit(&ws.root, &[("plans/plan.md", Some(plan))], "plan");
        let mut unit = asked(ws, "s1", "Build Phase 1 of plans/plan.md, steps 1 to 2.");
        works(
            ws,
            &mut unit,
            &[
                ("src/uptime.js", "export const uptime_seconds = () => 1;\n"),
                ("docs/notes.md", "uptime\n"),
            ],
        );
        let ev = kept(ws, &review(ws, &unit), "evidence");
        let ids: Vec<String> =
            ev["obligations"].as_array().unwrap().iter().map(|o| str_of(o, "id")).collect();
        assert_eq!(ids, ["plans/plan.md#Phase 1/1", "plans/plan.md#Phase 1/2"]);
        let set = &ev["evidence_sets"]["plans/plan.md#Phase 1/1"]["windows"];
        let win = ev["windows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["path"] == "src/uptime.js")
            .unwrap();
        assert_eq!(set, &json!([win["id"]]));
        assert!(
            !ev["trace"].as_array().unwrap().contains(&win["id"]),
            "claimed windows are not traced"
        );
    });
}
