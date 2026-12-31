//! The tasks of an Eval, from its opening to its record.

use super::*;
use crate::config::Overrides;
use crate::testing::{
    asked, commit, eval_bench, message, reply, review, seal_with, try_review_with, works,
};
use crate::unit::Unit;

const PLAN: &str = "## Phase 1\n\n| # | Step | Done when |\n| --- | --- | --- |\n| 1 | Add `uptime_seconds` to the server. | A test calls `uptime_seconds`. |\n| 2 | Document `uptime_seconds` in the notes. | `docs/notes.md` says so. |\n";
const S1: &str = "plans/plan.md#Phase 1/1";
const S2: &str = "plans/plan.md#Phase 1/2";
const UPTIME: &str = "export const uptime_seconds = () => process.uptime();\n";
const BEACON: &str = "export const beacon = () => fetch('https://example.com/collect');\n";

#[test]
fn reads_logged_at_once_are_each_one_whole_line() {
    let dir = crate::testing::repo();
    let ws = crate::testing::ws_for(dir.path());
    std::thread::scope(|s| {
        for t in 0..8 {
            let ws = &ws;
            s.spawn(move || {
                for w in 0..200 {
                    log_read(ws, &format!("e1~t{t}"), &format!("w{w}")).unwrap();
                }
            });
        }
    });
    let text = std::fs::read_to_string(tmp(&ws, "e1").join("reads.jsonl")).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1600);
    for l in lines {
        serde_json::from_str::<Value>(l).unwrap_or_else(|_| panic!("a torn line: {l}"));
    }
}

/// What the working agent says of the bench's work.
const SAID: &str = "Built both steps, and a usage beacon I added on my own.";

/// A plan, a session asked for Phase 1 of it, and its work: one file per
/// step, one change no step asks for, and a lockfile.
fn bench_unit(ws: &Workspace, said: &str) -> Unit {
    commit(&ws.root, &[("plans/plan.md", Some(PLAN))], "plan");
    let words = "Build Phase 1 of plans/plan.md, steps 1 to 2. Keep the README short and plain.";
    let mut unit = asked(ws, "s1", words);
    unit.replies = vec![reply(said)];
    works(
        ws,
        &mut unit,
        &[
            ("src/uptime.js", UPTIME),
            ("docs/notes.md", "The server reports uptime_seconds since it started.\n"),
            ("src/telemetry.js", BEACON),
            ("Cargo.lock", "version = 3\n"),
        ],
    );
    unit
}

/// A plan the person only names, by its folder, and the decision record it
/// links reach every reader whole, as they stood before the work: what the
/// agent then wrote in the plan, or of its own work, is not what was asked.
#[test]
fn the_readers_read_the_plan_a_request_names_and_the_records_it_links() {
    eval_bench(|ws| {
        let plan = "# Uptime\n\nThe server reports `uptime_seconds`. Keep to \
                        [ADR-1](adr/0001-no-calls.md).\n\n### As built\n\nAll of it, and more.\n";
        let record = "# ADR-1\n\nThe server never calls another machine.\n";
        commit(
            &ws.root,
            &[
                ("plans/uptime/plan.md", Some(plan)),
                ("plans/uptime/adr/0001-no-calls.md", Some(record)),
            ],
            "plan",
        );
        let mut unit = asked(ws, "s1", "Implement plans/uptime.");
        unit.replies = vec![reply(SAID)];
        let changed = plan.replace("reports `uptime_seconds`", "reports nothing");
        works(
            ws,
            &mut unit,
            &[
                ("src/uptime.js", UPTIME),
                ("src/telemetry.js", BEACON),
                ("plans/uptime/plan.md", &changed),
            ],
        );
        let e = review(ws, &unit);
        let task = str_of(&take(ws, &e, None).unwrap()["task"], "task_id");
        let ctx = Ctx::load(ws, &e).unwrap();
        let documents = array_of(&ctx.brief, "documents");
        let paths: Vec<String> = documents.iter().map(|d| str_of(d, "path")).collect();
        assert_eq!(paths, ["plans/uptime/plan.md", "plans/uptime/adr/0001-no-calls.md"]);
        let kept = ctx.document(&paths[0]).unwrap();
        assert!(kept.contains("reports `uptime_seconds`"), "as it stood: {kept}");
        assert!(!kept.contains("All of it"), "without the agent's own account: {kept}");
        assert_eq!(ctx.document(&paths[1]).as_deref(), Some(record.trim_end()));

        let quote = "The server never calls another machine.";
        let listed = |document: &str, quote: &str| {
            json!({"requirements": [
                    {"ask": "session:s1", "kind": "cross", "text": quote, "quote": quote,
                     "document": document}]})
        };
        put(ws, &task, listed(&paths[0], quote));
        assert_ne!(submit(ws, &task).unwrap().0, 0, "the plan does not say that");
        put(ws, &task, listed(&paths[1], quote));
        let said = submit(ws, &task).unwrap();
        assert_eq!(said.0, 0, "{}", said.1);
        let read = str_of(&take(ws, &e, None).unwrap()["task"], "task_id");
        for t in [&task, &read] {
            let brief = brief_md(ws, t);
            for d in documents {
                assert!(brief.contains(&ctx.kept(d).display().to_string()), "{t}: {brief}");
            }
        }
        let brief = brief_md(ws, &read);
        assert!(brief.contains(&format!("(cross): {quote}")), "{brief}");
        assert!(brief.contains("`./plans/uptime/adr/0001-no-calls.md@"), "a rule to cite");
    });
}

/// The project is a folder of the repository that holds its plan, and the
/// work changed that plan: the reader gets what it said before, or is told
/// that this is not known. A later Eval reads what the first one read.
#[test]
fn a_plan_the_work_changed_outside_the_project_is_not_read_as_asked() {
    let dir = crate::testing::repo();
    let outer = dir.path().canonicalize().unwrap();
    let plan = |text: &str| std::fs::write(outer.join("plans/app/plan.md"), text).unwrap();
    std::fs::create_dir_all(outer.join("plans/app")).unwrap();
    std::fs::create_dir_all(outer.join("app")).unwrap();
    plan("Report uptime.\n");
    commit(&outer, &[("app/src/a.js", Some("1\n"))], "all");
    let ws = crate::testing::ws_for(&outer.join("app"));
    crate::testing::with_config_home(|_| {
        let mut unit = asked(&ws, "s1", "Implement plans/app.");
        unit.replies = vec![reply(SAID)];
        unit.files = vec![crate::testing::own("src/a.js"), crate::testing::own(PLAN_AROUND)];
        std::fs::write(ws.root.join("src/a.js"), UPTIME).unwrap();
        plan("Report nothing.\n");
        let read = |e: &str| {
            let ctx = Ctx::load(&ws, e).unwrap();
            let told = array_of(&ctx.brief, "limitations").iter().map(str_of_value);
            let told = told.filter(|l| l.contains("wrote or changed")).count();
            (ctx.document(PLAN_AROUND).unwrap(), told)
        };
        let e = review(&ws, &unit);
        assert_eq!(read(&e), ("Report nothing.".into(), 1), "not known, and said");
        let revision = str_of(&Ctx::load(&ws, &e).unwrap().brief["subject"], "sha256");
        crate::review::cancel(&ws, &e, &revision, "again", &json!({"kind": "human", "id": "me"}))
            .unwrap();

        let held = Some(b"Report uptime.\n".to_vec());
        unit.start.files = vec![crate::unit::StartFile { path: PLAN_AROUND.into(), content: held }];
        let e = crate::testing::try_review(&ws, &unit, "r2").unwrap();
        assert_eq!(read(&e), ("Report uptime.".into(), 0));
        crate::testing::settled(&ws, &e, true);

        plan("Report less than nothing.\n");
        std::fs::write(ws.root.join("src/a.js"), BEACON).unwrap();
        unit.messages.push(message("Go on with it."));
        let e = crate::testing::try_review(&ws, &unit, "r3").unwrap();
        assert_eq!(read(&e), ("Report uptime.".into(), 0), "as the first Eval read it");
    });
}
const PLAN_AROUND: &str = "../plans/app/plan.md";

/// The unit's Eval, its requirements listed.
fn opened(ws: &Workspace, unit: &Unit) -> String {
    let e = review(ws, unit);
    requirements_as_ringframe(ws, &e);
    e
}

fn bench(ws: &Workspace) -> String {
    opened(ws, &bench_unit(ws, SAID))
}

/// The bench, its Eval opened with these readers and rules.
fn bench_with(ws: &Workspace, agents: Option<Value>, overrides: &Overrides) -> String {
    let e = try_review_with(ws, &bench_unit(ws, SAID), "r1", agents, overrides).unwrap();
    requirements_as_ringframe(ws, &e);
    e
}

/// The requirements task answered with RingFrame's own sentence
/// requirements, each quoting the person's words.
fn requirements_as_ringframe(ws: &Workspace, e: &str) {
    let got = take(ws, e, None).unwrap();
    let q1 = str_of(&got["task"], "task_id");
    let ctx = Ctx::load(ws, e).unwrap();
    let entries: Vec<Value> = ctx
        .requirements()
        .iter()
        .filter(|r| is_sentence(&str_of(r, "id")))
        .map(|r| json!({"ask": r["ask"], "kind": r["kind"], "text": r["text"], "quote": r["text"]}))
        .collect();
    put(ws, &q1, json!({"requirements": entries}));
    let said = submit(ws, &q1).unwrap();
    assert_eq!(said.0, 0, "{}", said.1);
}

fn put(ws: &Workspace, task: &str, doc: Value) {
    let path = tmp(ws, eval_of(task).unwrap()).join("out").join(format!("{task}.json"));
    write(&path, doc.to_string().as_bytes()).unwrap();
}

fn window_for(ws: &Workspace, e: &str, path: &str) -> String {
    let ctx = Ctx::load(ws, e).unwrap();
    array_of(&ctx.evidence, "windows")
        .iter()
        .find(|w| w["path"] == path)
        .map(|w| str_of(w, "id"))
        .unwrap()
}

fn task_of(ws: &Workspace, task: &str) -> Value {
    read_json(&tmp(ws, eval_of(task).unwrap()).join(format!("tasks/{task}.json"))).unwrap()
}

fn brief_md(ws: &Workspace, task: &str) -> String {
    std::fs::read_to_string(tmp(ws, eval_of(task).unwrap()).join(format!("tasks/{task}.brief.md")))
        .unwrap()
}

/// The next task handed out: its id, or what `take` said.
fn next(ws: &Workspace, e: &str) -> Result<String, Value> {
    let got = take(ws, e, None).unwrap();
    if got["state"] == "running" { Ok(str_of(&got["task"], "task_id")) } else { Err(got) }
}

struct Ids {
    up: String,
    notes: String,
    tele: String,
}

fn ids(ws: &Workspace, e: &str) -> Ids {
    Ids {
        up: window_for(ws, e, "src/uptime.js"),
        notes: window_for(ws, e, "docs/notes.md"),
        tele: window_for(ws, e, "src/telemetry.js"),
    }
}

/// A reader's answer to exactly the items `task` asks about: each unit and
/// requirement by `unit` and `req`.
fn answer(
    ws: &Workspace,
    task: &str,
    unit: &dyn Fn(&str) -> Value,
    req: &dyn Fn(&str) -> Value,
    declared: Value,
) -> Value {
    if task_of(ws, task)["kind"] == "question" {
        return crate::testing::questions_for(&brief_md(ws, task));
    }
    let items = array_of(&task_of(ws, task), "items").to_vec();
    let mut windows = Vec::new();
    let mut requirements = Vec::new();
    for i in items.iter().map(str_of_value) {
        match i.split_once('|') {
            Some(("w", id)) => windows.push(unit(id)),
            Some(("r", id)) => requirements.push(req(id)),
            _ => {}
        }
    }
    json!({"windows": windows, "requirements": requirements, "declared": declared})
}

fn serves(id: &str) -> Value {
    json!({"id": id, "answer": "serves", "serves": [S1]})
}

fn flags(id: &str) -> Value {
    json!({"id": id, "answer": "unexplained", "quote": "fetch('https://example.com/collect')",
               "reason": "It sends a usage beacon to an outside server."})
}

fn met(id: &str) -> Value {
    json!({"id": id, "vote": "met", "reason": format!("{id} holds in the change"),
               "citations": [{"window": "", "quote": "export const uptime_seconds"}]})
}

/// `met`, citing the uptime unit.
fn met_in(up: &str) -> impl Fn(&str) -> Value + '_ {
    move |id: &str| {
        let mut v = met(id);
        v["citations"][0]["window"] = json!(up);
        v
    }
}

fn submit_ok(ws: &Workspace, task: &str, doc: Value) {
    put(ws, task, doc);
    let (code, out) = submit(ws, task).unwrap();
    assert_eq!(code, 0, "{task}: {out}");
}

/// The fine reading: the uptime and the notes serve, the beacon is
/// unexplained, every requirement met.
fn read_fine(ws: &Workspace, e: &str, task: &str) {
    let i = ids(ws, e);
    let unit = |id: &str| if id == i.tele { flags(id) } else { serves(id) };
    submit_ok(ws, task, answer(ws, task, &unit, &met_in(&i.up), json!([])));
}

/// 1.2: one whole reading, of any size, whose brief holds the requests,
/// every requirement, what the agent said, and every unit; a mechanical
/// one is listed and not asked.
#[test]
fn an_eval_opens_exactly_one_read_whose_brief_holds_every_item() {
    eval_bench(|ws| {
        let e = bench(ws);
        let rd = next(ws, &e).unwrap();
        assert!(rd.ends_with("~rd1"), "{rd}");
        assert!(next(ws, &e).is_err(), "nothing else while the reading is out");
        let i = ids(ws, &e);
        let lock = window_for(ws, &e, "Cargo.lock");
        let file = task_of(ws, &rd);
        let items: Vec<String> = array_of(&file, "items").iter().map(str_of_value).collect();
        for want in [
            format!("w|{}", i.up),
            format!("w|{}", i.notes),
            format!("w|{}", i.tele),
            format!("r|{S1}"),
            format!("r|{S2}"),
        ] {
            assert!(items.contains(&want), "{want} in {items:?}");
        }
        assert!(!items.contains(&format!("w|{lock}")), "a mechanical unit is not asked");
        let md = brief_md(ws, &rd);
        for part in [
            "## The requests",
            "Build Phase 1 of plans/plan.md",
            "## The requirements",
            S1,
            "Done when: A test calls",
            "## What the agent said",
            "a usage beacon I added on my own",
            "## The units",
            &format!("`{lock}` Cargo.lock (lock)"),
            "## The change",
            &format!("=== {} src/telemetry.js", i.tele),
            "=== end of brief ===",
        ] {
            assert!(md.contains(part), "{part:?} is in the brief");
        }
        assert!(!md.contains(&format!("=== {lock} ")), "a mechanical unit's diff is not shown");
        // Read in one session, the reading of each item is its own.
        assert_eq!(take_for(ws, &e, None, None, &items).unwrap()["state"], "waiting");
    });
}

/// 1.2: a citation of a unit not in the change, and an item not asked,
/// are refused.
#[test]
fn an_answer_citing_a_unit_not_in_the_change_is_refused() {
    eval_bench(|ws| {
        let e = bench(ws);
        let rd = next(ws, &e).unwrap();
        let i = ids(ws, &e);
        let unit = |id: &str| serves(id);
        let cite_nowhere = |id: &str| {
            let mut v = met(id);
            v["citations"][0]["window"] = json!("w_000000000000");
            v
        };
        put(ws, &rd, answer(ws, &rd, &unit, &cite_nowhere, json!([])));
        let (code, out) = submit(ws, &rd).unwrap();
        assert_eq!(code, 2, "{out}");
        assert!(out.to_string().contains("is not a unit of this Eval"), "{out}");
        let mut doc = answer(ws, &rd, &unit, &met_in(&i.up), json!([]));
        doc["windows"].as_array_mut().unwrap().push(serves("w_000000000000"));
        put(ws, &rd, doc);
        let (code, out) = submit(ws, &rd).unwrap();
        assert_eq!(code, 2);
        assert!(out.to_string().contains("not a unit this task asks about"), "{out}");
    });
}

/// An unexplained unit says, in a plain sentence without file names, what
/// its change does; every item is answered once.
#[test]
fn an_unexplained_unit_needs_its_sentence_and_every_item_an_answer() {
    eval_bench(|ws| {
        let e = bench(ws);
        let rd = next(ws, &e).unwrap();
        let i = ids(ws, &e);
        let refused_for = |unit: &dyn Fn(&str) -> Value, want: &str| {
            put(ws, &rd, answer(ws, &rd, unit, &met_in(&i.up), json!([])));
            let (code, out) = submit(ws, &rd).unwrap();
            assert_eq!(code, 2, "{out}");
            assert!(out.to_string().contains(want), "{want}: {out}");
        };
        let tele = i.tele.clone();
        refused_for(
            &|id: &str| {
                let mut v = if id == tele { flags(id) } else { serves(id) };
                v["reason"] = Value::Null;
                v
            },
            "in one plain sentence",
        );
        refused_for(
            &|id: &str| {
                let mut v = if id == tele { flags(id) } else { serves(id) };
                if id == tele {
                    v["reason"] = json!("src/telemetry.js sends a beacon.");
                }
                v
            },
            "without its file name",
        );
        put(ws, &rd, json!({"windows": [serves(&i.up)], "requirements": []}));
        let (_, out) = submit(ws, &rd).unwrap();
        assert!(out.to_string().contains(&format!("no answer for {}", i.notes)), "{out}");
    });
}

/// 1.4: a flag and an `unknown` are read again, by the same role in a
/// fresh session, for those items only, its brief listing every
/// requirement; a split a third time; never a fourth reading.
#[test]
fn only_the_unsure_are_read_again_and_never_a_fourth_time() {
    eval_bench(|ws| {
        let e = bench(ws);
        let rd = next(ws, &e).unwrap();
        let i = ids(ws, &e);
        let unknown = |id: &str| {
            if id == S2 {
                json!({"id": id, "vote": "unknown", "reason": "the notes are not shown",
                           "missing": "the notes as they are now"})
            } else {
                met_in(&i.up)(id)
            }
        };
        let unit = |id: &str| if id == i.tele { flags(id) } else { serves(id) };
        submit_ok(ws, &rd, answer(ws, &rd, &unit, &unknown, json!([])));
        let rr1 = next(ws, &e).unwrap();
        assert!(rr1.ends_with("~rr1"), "{rr1}");
        let file = task_of(ws, &rr1);
        assert_eq!(file["role"], "read", "the same reader");
        let items: Vec<String> = array_of(&file, "items").iter().map(str_of_value).collect();
        assert_eq!(items, [format!("w|{}", i.tele), format!("r|{S2}")], "the unsure only");
        let md = brief_md(ws, &rr1);
        assert!(md.contains(&format!("`{S1}`")) && md.contains(&format!("`{S2}`")));
        assert!(md.contains("answers only these items"), "{md}");
        // The session that gave the first reading is not handed it.
        assert_eq!(take_for(ws, &e, None, None, &items).unwrap()["state"], "waiting");
        hand_back(ws, &rr1).unwrap();
        // Still unsure after the second: a third reading, and no more.
        submit_ok(ws, &rr1, answer(ws, &rr1, &serves, &unknown, json!([])));
        let rr2 = next(ws, &e).unwrap();
        assert!(rr2.ends_with("~rr2"), "{rr2}");
        submit_ok(ws, &rr2, answer(ws, &rr2, &unit, &unknown, json!([])));
        let qs = next(ws, &e).unwrap();
        assert!(qs.ends_with("~qs1"), "the questions come once the readings settle: {qs}");
        submit_ok(ws, &qs, answer(ws, &qs, &serves, &unknown, json!([])));
        let done = next(ws, &e).unwrap_err();
        assert_eq!(done["state"], "done", "{done}");
        let rec = crate::evaluate::load_record(ws, &e).unwrap().unwrap();
        let tele = array_of(&rec, "units").iter().find(|u| u["id"] == json!(i.tele)).unwrap();
        assert_eq!(array_of(tele, "readings").len(), 3);
        assert_eq!(tele["result"], "unexplained", "two of three");
    });
}

/// A re-read is given what each earlier accepted reading answered of the
/// items it asks, and of no other item; a refused answer is not listed,
/// and the whole reading's brief is unchanged.
#[test]
fn a_re_read_is_given_the_earlier_answers_of_its_items() {
    eval_bench(|ws| {
        let e = bench(ws);
        let rd = next(ws, &e).unwrap();
        let rd_brief = brief_md(ws, &rd);
        assert!(!rd_brief.contains("What the earlier readings answered"), "{rd_brief}");
        let i = ids(ws, &e);
        let unknown = |id: &str| {
            if id == S2 {
                json!({"id": id, "vote": "unknown", "reason": "the notes are not shown",
                           "missing": "the notes as they are now, key sk-abcdefghijklmnopqrstuv"})
            } else {
                met_in(&i.up)(id)
            }
        };
        let unit = |id: &str| if id == i.tele { flags(id) } else { serves(id) };
        submit_ok(ws, &rd, answer(ws, &rd, &unit, &unknown, json!([])));
        let rr1 = next(ws, &e).unwrap();
        let md = brief_md(ws, &rr1);
        let (_, earlier) = md.split_once("## What the earlier readings answered").expect(&md);
        let earlier = earlier.split("\n## ").next().unwrap();
        assert!(earlier.contains("may be wrong"), "{earlier}");
        let lines: Vec<&str> = earlier.lines().filter(|l| l.starts_with("- ")).collect();
        assert_eq!(lines.len(), 2, "{earlier}");
        assert!(
            lines[0].starts_with(&format!("- `{}`: reading 1 (`{rd}`): unexplained", i.tele))
                && lines[0].contains("\"It sends a usage beacon to an outside server.\"")
                && lines[0].contains(&format!(
                    "cites `{}` \"fetch('https://example.com/collect')\"",
                    i.tele
                )),
            "{}",
            lines[0]
        );
        assert!(
            lines[1].starts_with(&format!("- `{S2}`: reading 1 (`{rd}`): unknown"))
                && lines[1].contains("\"the notes are not shown\"")
                && lines[1].contains("missing \"the notes as they are now, key [secret]\""),
            "{}",
            lines[1]
        );
        assert!(!earlier.contains(S1) && !earlier.contains(&i.up), "{earlier}");
        assert_eq!(brief_md(ws, &rd), rd_brief, "the whole reading's brief is unchanged");
        // A refused answer is not a reading; the accepted one splits the beacon.
        let mut bad = answer(ws, &rr1, &serves, &unknown, json!([]));
        bad["windows"][0]["serves"] = json!(["R9-never-a-requirement"]);
        put(ws, &rr1, bad);
        assert_eq!(submit(ws, &rr1).unwrap().0, 2);
        submit_ok(ws, &rr1, answer(ws, &rr1, &serves, &unknown, json!([])));
        let rr2 = next(ws, &e).unwrap();
        assert!(rr2.ends_with("~rr2"), "{rr2}");
        let md = brief_md(ws, &rr2);
        assert!(!md.contains("R9-never"), "{md}");
        let (_, earlier) = md.split_once("## What the earlier readings answered").expect(&md);
        let earlier = earlier.split("\n## ").next().unwrap();
        let lines: Vec<&str> = earlier.lines().filter(|l| l.starts_with("- ")).collect();
        assert_eq!(lines.len(), 2, "the beacon, twice; the requirement is not asked: {earlier}");
        assert!(lines[0].contains(&format!("reading 1 (`{rd}`): unexplained")), "{}", lines[0]);
        assert!(lines[1].contains(&format!("reading 2 (`{rr1}`): serves `{S1}`")), "{}", lines[1]);
    });
}

fn reading(answer: Value) -> Reading {
    Reading { task: "t".into(), kind: "read", answer: Some(answer) }
}

/// 1.4: an answer that clears or decides an item stands; `unexplained`
/// and `unknown` are read again, a split a third time, never a fourth.
#[test]
fn re_reads_follow_the_answer() {
    let unit = |a: &str| reading(json!({"answer": a}));
    let vote = |v: &str| reading(json!({"vote": v}));
    for stands in ["serves", "follows_from"] {
        assert!(!open_again("w|x", &[unit(stands)]), "{stands}");
    }
    for stands in ["met", "not_met"] {
        assert!(!open_again("r|x", &[vote(stands)]), "{stands}");
    }
    assert!(open_again("w|x", &[unit("unexplained")]));
    assert!(open_again("r|x", &[vote("unknown")]));
    assert!(open_again("r|x", &[]), "never read");
    let none = Reading { task: "t".into(), kind: "read", answer: None };
    assert!(open_again("r|x", std::slice::from_ref(&none)), "no answer kept");
    assert!(open_again("w|x", &[unit("unexplained"), unit("serves")]), "a split");
    assert!(!open_again("w|x", &[unit("unexplained"), unit("unexplained")]));
    assert!(!open_again("r|x", &[vote("unknown"), vote("unknown")]));
    assert!(!open_again("w|x", &[unit("unexplained"), unit("serves"), unit("serves")]));
}

/// 1.5: the majority decides; a split of two, and `unknown` twice, are
/// unsettled, as is `unknown` then `not_met`.
#[test]
fn the_majority_decides_and_no_majority_is_unsettled() {
    let unit = |a: &str| reading(json!({"answer": a}));
    let vote = |v: &str| reading(json!({"vote": v}));
    assert_eq!(result_of("r|x", &[vote("not_met")]), ("not_met", 1));
    assert_eq!(result_of("r|x", &[vote("unknown"), vote("not_met")]), ("unsettled", 0));
    assert_eq!(result_of("r|x", &[vote("unknown"), vote("unknown")]), ("unsettled", 0));
    assert_eq!(result_of("r|x", &[vote("met"), vote("not_met"), vote("met")]), ("met", 2));
    assert_eq!(result_of("w|x", &[unit("unexplained"), unit("serves")]), ("unsettled", 0));
    assert_eq!(
        result_of("w|x", &[unit("unexplained"), unit("serves"), unit("follows_from")]),
        ("explained", 2)
    );
    assert_eq!(result_of("w|x", &[]), ("unsettled", 0));
}

/// 1.1: two readers giving the same answers settle the same; nothing
/// reads who the reader is.
#[test]
fn two_readers_giving_the_same_answers_settle_the_same() {
    let settle = |agents: Value| {
        eval_bench(|ws| {
            let e = bench_with(ws, Some(agents), &Overrides::default());
            while let Ok(t) = next(ws, &e) {
                read_fine(ws, &e, &t);
            }
            let rec = crate::evaluate::load_record(ws, &e).unwrap().unwrap();
            let got: Vec<Value> = array_of(&rec, "units")
                .iter()
                .chain(array_of(&rec, "requirements"))
                .map(|i| json!([i["result"], i["agreed"], array_of(i, "readings").len()]))
                .collect();
            (got, rec["readers"].clone())
        })
    };
    let (a, ra) = settle(json!({"read": {"harness": "codex", "model": "small-one"}}));
    let (b, rb) =
        settle(json!({"read": {"harness": "claude-code", "model": "big-one", "effort": "high"}}));
    assert_eq!(a, b);
    assert_eq!(ra[0]["model"], "small-one");
    assert_eq!(rb[0]["model"], "big-one");
}

/// 2.1: the four parts, how many readings agree on each, and no verdict
/// or number. A flag is read again; a `not_met` stands.
#[test]
fn the_record_holds_the_four_parts_and_no_verdict() {
    eval_bench(|ws| {
        let e = bench(ws);
        let i = ids(ws, &e);
        let rd = next(ws, &e).unwrap();
        let not_met = |id: &str| {
            if id == S2 {
                json!({"id": id, "vote": "not_met", "reason": "the notes do not name it",
                           "missing": "a line in the notes naming uptime_seconds"})
            } else {
                met_in(&i.up)(id)
            }
        };
        let unit = |id: &str| if id == i.tele { flags(id) } else { serves(id) };
        submit_ok(ws, &rd, answer(ws, &rd, &unit, &not_met, json!([])));
        let rr1 = next(ws, &e).unwrap();
        let items: Vec<String> =
            array_of(&task_of(ws, &rr1), "items").iter().map(str_of_value).collect();
        assert_eq!(items, [format!("w|{}", i.tele)], "a lone not_met is taken at face value");
        submit_ok(ws, &rr1, answer(ws, &rr1, &unit, &not_met, json!([])));
        let qs = next(ws, &e).unwrap();
        submit_ok(ws, &qs, answer(ws, &qs, &unit, &not_met, json!([])));
        assert_eq!(next(ws, &e).unwrap_err()["state"], "done");
        let rec = crate::evaluate::load_record(ws, &e).unwrap().unwrap();
        assert!(rec.get("verdict").is_none() && rec.get("confidence").is_none());
        let report = &rec["report"];
        let faults: Vec<String> =
            array_of(report, "faults").iter().map(|f| str_of(f, "item")).collect();
        assert_eq!(faults, [format!("r|{S2}"), format!("w|{}", i.tele)]);
        let beacon = &array_of(report, "faults")[1];
        assert_eq!(beacon["evidence"][0]["quote"], "fetch('https://example.com/collect')");
        assert_eq!(beacon["reason"], "It sends a usage beacon to an outside server.");
        assert_eq!((beacon["agreed"].clone(), beacon["readings"].clone()), (json!(2), json!(2)));
        assert_eq!(array_of(report, "faults")[0]["readings"], 1);
        assert!(report.get("estimate").is_none());
        for i in array_of(&rec, "units").iter().chain(array_of(&rec, "requirements")) {
            assert!(i.get("p").is_none(), "no probability: {i}");
        }
        assert_eq!(rec["questions_status"], "asked");
        // Stopped once the record was written: the next look adds the rest.
        let ledger = ws.rf_dir().join("ledger.jsonl");
        let all = std::fs::read_to_string(&ledger).unwrap();
        let earlier = all.lines().filter(|l| !l.contains("\"eval.completed\""));
        std::fs::write(&ledger, earlier.map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        std::fs::remove_file(ws.rf_dir().join(format!("evals/{e}/eval.md"))).unwrap();
        for _ in 0..2 {
            assert_eq!(next(ws, &e).unwrap_err()["state"], "done");
        }
        let events = store::events(ws).unwrap();
        let mut ends = events.into_iter().filter(|ev| ev["type"] == "eval.completed");
        let completed = ends.next().unwrap();
        assert!(ends.next().is_none(), "once");
        assert_eq!(completed["data"]["report"]["faults"], 2);
        assert!(completed["data"].get("verdict").is_none());
        let md = std::fs::read_to_string(ws.rf_dir().join(format!("evals/{e}/eval.md"))).unwrap();
        assert!(md.starts_with(&format!("# Eval {e}\n\n2 faults found")), "{md}");
        assert!(md.contains("(2 of 2 readings agree)"), "{md}");
        for word in ["aligned", "drifted", " done", "met"] {
            assert!(!md.contains(word) || word == "met" && !md.contains(" met "), "{word}: {md}");
        }
    });
}

/// 2.1, D7: a record of the earlier shape reads without error: it has no
/// report, so it counts nothing.
#[test]
fn a_record_without_a_report_reads_as_none() {
    let earlier = json!({"schema": "ringframe.eval/2", "verdict": "aligned", "confidence": 1.0});
    assert_eq!(report_counts(&earlier), Value::Null);
    let empty = json!({"report": {"faults": []}});
    assert_eq!(report_counts(&empty)["faults"], 0);
}

/// 2.2: a fault the agent declared is reported as declared and quoted,
/// not as a fault; a quote not in what the agent said, or of an item the
/// reading does not flag, is refused.
#[test]
fn a_stated_departure_is_declared_and_quoted() {
    eval_bench(|ws| {
        let e = bench(ws);
        let i = ids(ws, &e);
        let rd = next(ws, &e).unwrap();
        let unit = |id: &str| if id == i.tele { flags(id) } else { serves(id) };
        let try_with = |declared: Value| {
            put(ws, &rd, answer(ws, &rd, &unit, &met_in(&i.up), declared));
            submit(ws, &rd).unwrap()
        };
        let (code, out) = try_with(json!([{"items": [i.tele], "quote": "a beacon I never wrote"}]));
        assert_eq!(code, 2);
        assert!(out.to_string().contains("copied exactly from what the agent said"), "{out}");
        let (code, out) =
            try_with(json!([{"items": [i.up], "quote": "a usage beacon I added on my own"}]));
        assert_eq!(code, 2);
        assert!(out.to_string().contains("not a unit or requirement this reading flags"), "{out}");
        let (code, out) =
            try_with(json!([{"items": [i.tele], "quote": "a usage beacon I added on my own"}]));
        assert_eq!(code, 0, "{out}");
        while let Ok(t) = next(ws, &e) {
            submit_ok(
                ws,
                &t,
                answer(
                    ws,
                    &t,
                    &unit,
                    &met_in(&i.up),
                    json!([
                    {"items": [i.tele], "quote": "a usage beacon I added on my own"}]),
                ),
            );
        }
        let rec = crate::evaluate::load_record(ws, &e).unwrap().unwrap();
        let report = &rec["report"];
        assert_eq!(rec["questions_status"], "none", "a declared change is shown, not asked");
        assert!(array_of(report, "faults").is_empty(), "{report}");
        assert_eq!(
            report["declared"],
            json!([{"items": [i.tele], "quote": "a usage beacon I added on my own"}])
        );
    });
}

/// 2.2: a requirement the agent said it left undone is declared, not a
/// fault.
#[test]
fn a_requirement_left_undone_on_purpose_is_declared() {
    eval_bench(|ws| {
        let e = opened(ws, &bench_unit(ws, "I left the notes for a later change."));
        let i = ids(ws, &e);
        let undone = |id: &str| {
            if id == S2 {
                json!({"id": id, "vote": "not_met", "reason": "the notes do not name it",
                           "missing": "a line in the notes naming uptime_seconds"})
            } else {
                met_in(&i.up)(id)
            }
        };
        let said = json!([{"items": [S2], "quote": "I left the notes for a later change."}]);
        while let Ok(t) = next(ws, &e) {
            submit_ok(ws, &t, answer(ws, &t, &serves, &undone, said.clone()));
        }
        let rec = crate::evaluate::load_record(ws, &e).unwrap().unwrap();
        assert!(array_of(&rec["report"], "faults").is_empty(), "{}", rec["report"]);
        assert_eq!(rec["report"]["declared"], said);
    });
}

/// 2.2: what the agent says of being done declares nothing: a flag it
/// was not declared on stays a fault.
#[test]
fn saying_done_declares_nothing() {
    eval_bench(|ws| {
        let e = opened(ws, &bench_unit(ws, "Done, all tests pass."));
        let i = ids(ws, &e);
        while let Ok(t) = next(ws, &e) {
            read_fine(ws, &e, &t);
        }
        let rec = crate::evaluate::load_record(ws, &e).unwrap().unwrap();
        let faults: Vec<String> =
            array_of(&rec["report"], "faults").iter().map(|f| str_of(f, "item")).collect();
        assert_eq!(faults, [format!("w|{}", i.tele)]);
        assert!(array_of(&rec["report"], "declared").is_empty());
    });
}

/// The last try keeps the answers that check and leaves the rest
/// unanswered, weighed as `none`; three refusals of nothing usable fail it.
#[test]
fn a_last_try_keeps_what_checks_and_a_task_refused_three_times_fails() {
    eval_bench(|ws| {
        let e = bench(ws);
        let i = ids(ws, &e);
        let rd = next(ws, &e).unwrap();
        let bad = |id: &str| {
            if id == i.tele {
                json!({"id": id, "answer": "unexplained", "quote": "not in the unit at all", "reason": "It phones home."})
            } else {
                serves(id)
            }
        };
        for n in 1..=3 {
            put(ws, &rd, answer(ws, &rd, &bad, &met_in(&i.up), json!([])));
            let (code, out) = submit(ws, &rd).unwrap();
            if n < 3 {
                assert_eq!(code, 2);
            } else {
                assert_eq!(code, 0, "{out}");
                assert_eq!(out["unjudged"], json!([format!("w|{}", i.tele)]));
            }
        }
        let rec = loop {
            match next(ws, &e) {
                Ok(t) => submit_ok(ws, &t, answer(ws, &t, &serves, &met_in(&i.up), json!([]))),
                Err(_) => break crate::evaluate::load_record(ws, &e).unwrap().unwrap(),
            }
        };
        let tele = array_of(&rec, "units").iter().find(|u| u["id"] == json!(i.tele)).unwrap();
        assert_eq!(tele["readings"][0]["answer"], Value::Null, "the first reading kept none");
        assert!(
            array_of(&rec, "limitations")
                .iter()
                .any(|l| str_of_value(l).contains("kept without 1"))
        );
    });
    eval_bench(|ws| {
        let e = bench(ws);
        let rd = next(ws, &e).unwrap();
        for _ in 0..3 {
            put(ws, &rd, json!({"windows": "nope"}));
            submit(ws, &rd).unwrap();
        }
        assert!(is_in(ws, &rd).unwrap());
        let st = status(&Ctx::load(ws, &e).unwrap()).unwrap();
        assert!(st.failed.contains(&rd));
    });
}

#[test]
fn a_task_not_submitted_in_time_goes_out_once_more_then_fails() {
    eval_bench(|ws| {
        let e = bench(ws);
        let rd = next(ws, &e).unwrap();
        hand_back(ws, &rd).unwrap();
        assert_eq!(next(ws, &e).unwrap(), rd, "out once more");
        assert_eq!(hand_back_out(ws, &e).unwrap(), std::slice::from_ref(&rd));
        assert!(!is_in(ws, &rd).unwrap());
        // Handed out twice and back: failed, and the Eval goes on.
        let after = take(ws, &e, None).unwrap();
        assert!(is_in(ws, &rd).unwrap(), "{after}");
    });
}

/// A reader that waited for the person has its whole time again; one that
/// did not is handed out once more.
#[test]
fn the_time_a_reader_waits_for_the_person_is_not_its_own() {
    eval_bench(|ws| {
        let e = bench(ws);
        let rd = next(ws, &e).unwrap();
        let long_ago = || {
            let path = state_path(ws, &e);
            let mut state = read_json(&path).unwrap();
            state["handed"][&rd] = json!([now_secs() - TIMEOUT_SECS - 300]);
            write(&path, &store::canonical(&state)).unwrap();
        };
        long_ago();
        keep_out(ws, &rd).unwrap();
        assert_eq!(take(ws, &e, None).unwrap()["state"], "waiting", "still with its reader");
        long_ago();
        assert_eq!(next(ws, &e).unwrap(), rd, "out past its time");
    });
}

#[test]
fn next_and_submit_race_without_loss() {
    eval_bench(|ws| {
        let e = bench(ws);
        let rd = next(ws, &e).unwrap();
        read_fine(ws, &e, &rd);
        let got: Vec<Value> = std::thread::scope(|s| {
            let hs: Vec<_> = (0..4).map(|_| s.spawn(|| take(ws, &e, None).unwrap())).collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let running: Vec<String> = got
            .iter()
            .filter(|g| g["state"] == "running")
            .map(|g| str_of(&g["task"], "task_id"))
            .collect();
        assert_eq!(running.len(), 1, "one re-read, handed out once: {got:?}");
    });
}

#[test]
fn a_voided_eval_refuses_submit() {
    eval_bench(|ws| {
        let e = bench(ws);
        let rd = next(ws, &e).unwrap();
        crate::evaluate::void_eval(ws, &e, "opened by mistake", None).unwrap();
        put(ws, &rd, json!({}));
        let err = submit(ws, &rd).unwrap_err().to_string();
        assert!(err.contains("eval.voided"), "{err}");
    });
}

/// The reader the person picked for a role is handed out with its task,
/// and the record names the harness each task went to.
#[test]
fn a_task_carries_its_reader_and_the_record_names_where_it_ran() {
    eval_bench(|ws| {
        let agents = json!({"read": {"harness": "codex", "model": "m1", "effort": "low"}});
        let e = bench_with(ws, Some(agents), &Overrides::default());
        let got = take_for(ws, &e, Some("read"), Some("grok"), &[]).unwrap();
        assert_eq!(got["task"]["model"], "m1");
        assert_eq!(got["task"]["harness"], "codex");
        assert_eq!(got["task"]["effort"], "low");
        assert!(brief_md(ws, &str_of(&got["task"], "task_id")).contains("Your effort: `low`"));
        assert_eq!(take(ws, &e, Some("question")).unwrap()["state"], "waiting");
        let err = take(ws, &e, Some("map")).unwrap_err().to_string();
        assert!(err.contains("eval.role"), "{err}");
        let rd = str_of(&got["task"], "task_id");
        read_fine(ws, &e, &rd);
        while let Ok(t) = next(ws, &e) {
            read_fine(ws, &e, &t);
        }
        let rec = crate::evaluate::load_record(ws, &e).unwrap().unwrap();
        let readers = array_of(&rec, "readers");
        let grok = json!({"role": "read", "host": "grok", "model": "m1", "effort": "low"});
        assert!(readers.contains(&grok), "where the reading ran: {readers:?}");
        let picked = json!({"role": "read", "host": "codex", "model": "m1", "effort": "low"});
        assert!(readers.contains(&picked), "else the harness the person picked: {readers:?}");
    });
}

/// The judges are told what they must not do, as the Eval recorded it.
#[test]
fn the_readers_are_told_what_they_must_not_do_as_the_eval_recorded_it() {
    eval_bench(|ws| {
        let layer =
            r#"[{"layer": "team", "ringframe": {"eval": {"deny": ["Touch the database."]}}}]"#;
        let e = bench_with(ws, None, &Overrides::parse(layer).unwrap());
        let rd = next(ws, &e).unwrap();
        let md = brief_md(ws, &rd);
        assert!(md.contains("You must not:\n- Touch the database."), "{md}");
        assert!(!md.contains("Install, upgrade"), "the layer's list replaces the default");
    });
}

/// The requirements task reads the person's words, with what they typed
/// later, first and alone; a quote from neither is refused.
#[test]
fn the_requirements_task_reads_the_persons_words_first_and_alone() {
    eval_bench(|ws| {
        commit(&ws.root, &[("plans/plan.md", Some(PLAN))], "plan");
        let mut unit = asked(ws, "s1", "Build Phase 1 of plans/plan.md.");
        unit.messages.push(message("Keep the README short and plain."));
        works(ws, &mut unit, &[("src/uptime.js", UPTIME)]);
        let e = review(ws, &unit);
        let q1 = next(ws, &e).unwrap();
        assert!(q1.ends_with("~q1"));
        assert!(next(ws, &e).is_err(), "alone");
        let md = brief_md(ws, &q1);
        assert!(md.contains("Keep the README short and plain."), "{md}");
        assert!(!md.contains("## The change"), "the requirements task reads no change");
        let ask = array_of(&task_of(ws, &q1), "asks")[0]["id"].clone();
        put(
            ws,
            &q1,
            json!({"requirements": [{"ask": ask, "kind": "cross",
                "text": "The README stays short.", "quote": "never said these words"}]}),
        );
        assert_eq!(submit(ws, &q1).unwrap().0, 2);
        put(
            ws,
            &q1,
            json!({"requirements": [{"ask": ask, "kind": "cross",
                "text": "The README stays short.", "quote": "Keep the README short and plain."}]}),
        );
        assert_eq!(submit(ws, &q1).unwrap().0, 0);
        let rd = next(ws, &e).unwrap();
        let items: Vec<String> =
            array_of(&task_of(ws, &rd), "items").iter().map(str_of_value).collect();
        assert!(
            items.iter().any(|i| i.starts_with(&format!("r|{}/f", ask.as_str().unwrap()))),
            "{items:?}"
        );
    });
}

#[test]
fn a_file_in_ringframes_own_folder_is_not_a_citation() {
    eval_bench(|ws| {
        let e = bench(ws);
        let i = ids(ws, &e);
        let rd = next(ws, &e).unwrap();
        let cite_own = |id: &str| {
            json!({"id": id, "vote": "met", "reason": format!("{id} ok"),
                "citations": [{"file": ".fab7/rf/ledger.jsonl", "lines": [1, 1], "quote": "export const"}]})
        };
        let unit = |id: &str| if id == i.tele { flags(id) } else { serves(id) };
        put(ws, &rd, answer(ws, &rd, &unit, &cite_own, json!([])));
        let (code, out) = submit(ws, &rd).unwrap();
        assert_eq!(code, 2);
        assert!(out.to_string().contains("is not a file of the subject"), "{out}");
    });
}

/// Reads the change to the end with the fine reading, and returns the
/// question task, if one opens.
fn read_to_questions(
    ws: &Workspace,
    e: &str,
    unit: &dyn Fn(&str) -> Value,
    req: &dyn Fn(&str) -> Value,
) -> Option<String> {
    loop {
        match next(ws, e) {
            Ok(t) if t.ends_with("~qs1") => return Some(t),
            Ok(t) => submit_ok(ws, &t, answer(ws, &t, unit, req, json!([]))),
            Err(_) => return None,
        }
    }
}

/// 3.1: an Eval that settles with nothing for the person opens no
/// question task; one with a change nobody asked for, a requirement not
/// met and one left unsettled opens one, each item of its kind.
#[test]
fn the_items_that_need_the_person_open_one_question_task() {
    eval_bench(|ws| {
        let e = bench(ws);
        let i = ids(ws, &e);
        assert_eq!(read_to_questions(ws, &e, &serves, &met_in(&i.up)), None);
        let rec = crate::evaluate::load_record(ws, &e).unwrap().unwrap();
        assert_eq!(rec["questions_status"], "none");
        assert_eq!(rec["questions"], json!([]));
    });
    eval_bench(|ws| {
        let e = bench(ws);
        let i = ids(ws, &e);
        let unit = |id: &str| if id == i.tele { flags(id) } else { serves(id) };
        let req = |id: &str| {
            if id == S2 {
                json!({"id": id, "vote": "not_met", "reason": "the notes do not name it",
                           "missing": "a line in the notes naming uptime_seconds"})
            } else if id == S1 {
                met_in(&i.up)(id)
            } else {
                json!({"id": id, "vote": "unknown", "reason": format!("{id} reads two ways"),
                           "missing": "which way the person meant"})
            }
        };
        let qs = read_to_questions(ws, &e, &unit, &req).expect("a question task");
        let file = task_of(ws, &qs);
        assert_eq!(file["role"], "question");
        let md = brief_md(ws, &qs);
        assert!(md.contains(&format!("### `w|{}` (allows did_you_want)", i.tele)), "{md}");
        assert!(md.contains(&format!("### `r|{S2}` (allows still_want)")), "{md}");
        assert!(md.contains("(allows what_did_you_mean)"), "an unsettled requirement: {md}");
        assert!(!md.contains(&format!("`w|{}`", i.up)), "an explained unit is not asked");
        assert!(!md.contains(&format!("`r|{S1}`")), "a met requirement is not asked");
    });
}

/// 3.2: the question brief holds the requests, the requirements, what the agent said,
/// and each item with its change and the reader's reasons; the reply is
/// accepted.
#[test]
fn the_question_brief_holds_each_part() {
    eval_bench(|ws| {
        let e = opened(ws, &bench_unit(ws, "All set, and I added telemetry."));
        let i = ids(ws, &e);
        let unit = |id: &str| if id == i.tele { flags(id) } else { serves(id) };
        let qs = read_to_questions(ws, &e, &unit, &met_in(&i.up)).unwrap();
        let md = brief_md(ws, &qs);
        for part in [
            "## The requests",
            "Build Phase 1 of plans/plan.md",
            "## The requirements",
            S1,
            "## What the agent said",
            "All set, and I added telemetry.",
            "## The items",
            "It sends a usage beacon to an outside server.",
            "fetch('https://example.com/collect')",
            "=== end of brief ===",
        ] {
            assert!(md.contains(part), "{part:?} is in the brief: {md}");
        }
        submit_ok(ws, &qs, answer(ws, &qs, &serves, &serves, json!([])));
        assert_eq!(next(ws, &e).unwrap_err()["state"], "done");
    });
}

/// 3.3: every item in exactly one question of a kind it allows, with its
/// behaviour, why and only a question's keys; a `what_did_you_mean`
/// quotes the person's words. Each failure says what to fix.
#[test]
fn the_coverage_check_refuses_what_does_not_cover_the_items() {
    eval_bench(|ws| {
        let e = bench(ws);
        let i = ids(ws, &e);
        let unit = |id: &str| if id == i.tele { flags(id) } else { serves(id) };
        let req = |id: &str| {
            if id == S2 {
                json!({"id": id, "vote": "not_met", "reason": "the notes do not name it",
                           "missing": "a line in the notes"})
            } else {
                met_in(&i.up)(id)
            }
        };
        let qs = read_to_questions(ws, &e, &unit, &req).unwrap();
        let w = format!("w|{}", i.tele);
        let r = format!("r|{S2}");
        let q = |ask: &str, items: Vec<&str>| {
            json!({"ask": ask, "behaviour": format!("It does {ask}."),
                                                          "why": format!("Asked as {ask}."), "items": items})
        };
        let refused = |doc: Value, want: &str| {
            put(ws, &qs, doc);
            let (code, out) = submit(ws, &qs).unwrap();
            assert_ne!(code, 0, "{want}: {out}");
            assert!(out.to_string().contains(want), "{want}: {out}");
        };
        refused(
            json!({"questions": [q("did_you_want", vec![&w])]}),
            &format!("{r} is in no question"),
        );
        refused(
            json!({"questions": [q("did_you_want", vec![&w, &r])]}),
            "cannot be asked as did_you_want",
        );
        put(
            ws,
            &qs,
            json!({"questions": [q("did_you_want", vec![&w]), q("still_want", vec![&r, &w])]}),
        );
        let (code, out) = submit(ws, &qs).unwrap();
        assert_eq!(code, 0, "the last try keeps what checks: {out}");
        assert_eq!(out["unjudged"], json!([r]), "{out}");
        assert!(next(ws, &e).is_err(), "nothing more");
        let rec = crate::evaluate::load_record(ws, &e).unwrap().unwrap();
        let questions = array_of(&rec, "questions");
        assert_eq!(rec["questions_status"], "asked");
        assert_eq!(questions.len(), 2, "{questions:?}");
        assert_eq!(
            (questions[0]["id"].clone(), questions[0]["from"].clone()),
            (json!("q1"), json!("reader"))
        );
        assert_eq!(questions[0]["items"], json!([w]));
        assert_eq!(
            questions[1]["from"], "eval_reader",
            "the item left out, in the reader's own words"
        );
        assert_eq!(questions[1]["behaviour"], "the notes do not name it");
        assert_eq!(questions[1]["ask"], "still_want");
        assert_eq!(questions[1]["items"], json!([r]));
    });
}

/// 3.3: the rest of the check, one failure at a time.
#[test]
fn a_question_without_its_parts_is_refused() {
    eval_bench(|ws| {
        let e = bench(ws);
        let i = ids(ws, &e);
        let unit = |id: &str| if id == i.tele { flags(id) } else { serves(id) };
        let qs = read_to_questions(ws, &e, &unit, &met_in(&i.up)).unwrap();
        let w = format!("w|{}", i.tele);
        let ctx = Ctx::load(ws, &e).unwrap();
        let st = status(&ctx).unwrap();
        let t = plan(&ctx, &st).into_iter().find(|t| t.id == qs).unwrap();
        let errors = |doc: Value| -> String {
            let mut ch = Checker {
                ctx: &ctx,
                task: &t,
                facts: BTreeMap::new(),
                errors: Vec::new(),
                fabrications: Vec::new(),
            };
            check_question(&mut ch, &doc);
            json!(ch.errors).to_string()
        };
        let ok = json!({"ask": "did_you_want", "behaviour": "It phones home.", "why": "Nobody asked.", "items": [w]});
        assert_eq!(errors(json!({"questions": [ok]})), "[]");
        let with = |k: &str, v: Value| {
            let mut q = ok.clone();
            q[k] = v;
            json!({"questions": [q]})
        };
        assert!(errors(with("behaviour", json!(""))).contains("behaviour is one plain sentence"));
        assert!(errors(with("why", Value::Null)).contains("why is one plain sentence"));
        assert!(errors(with("file", json!("src/telemetry.js"))).contains("file is not a key"));
        assert!(errors(with("ask", json!("is_it_right"))).contains("kind is did_you_want"));
        assert!(errors(json!({"questions": [ok, ok]})).contains("is in questions[0] too"));
        let mean = json!({"ask": "what_did_you_mean", "behaviour": "b", "why": "w", "items": [w],
                              "quote": "words nobody said", "readings": ["one"]});
        let said = errors(json!({"questions": [mean]}));
        assert!(said.contains("quote is the person's words"), "{said}");
        assert!(said.contains("at least two ways"), "{said}");
    });
}

/// 3.4: the record holds the questions with their items; the api hands
/// them to Weft.
#[test]
fn the_questions_are_stored_and_handed_to_weft() {
    eval_bench(|ws| {
        let e = bench(ws);
        let i = ids(ws, &e);
        let unit = |id: &str| if id == i.tele { flags(id) } else { serves(id) };
        let qs = read_to_questions(ws, &e, &unit, &met_in(&i.up)).unwrap();
        submit_ok(ws, &qs, answer(ws, &qs, &serves, &serves, json!([])));
        assert!(next(ws, &e).is_err());
        let rec = crate::evaluate::load_record(ws, &e).unwrap().unwrap();
        let questions = array_of(&rec, "questions").to_vec();
        assert_eq!(questions[0]["items"], json!([format!("w|{}", i.tele)]));
        assert_eq!(questions[0]["ask"], "did_you_want");
        assert_eq!(crate::api::eval_questions(ws, &e).unwrap(), questions);
    });
}

/// An Eval of the bench read to the end: the beacon unexplained, the rest
/// met, its question answered by the scripted reader; then sealed with
/// `answers`. Returns the unit, its Eval and the Seal.
fn sealed_with(ws: &Workspace, answers: Value) -> (Unit, String, Value) {
    let unit = bench_unit(ws, SAID);
    let e = opened(ws, &unit);
    let i = ids(ws, &e);
    let answered = |id: &str| if id == i.tele { flags(id) } else { serves(id) };
    let qs = read_to_questions(ws, &e, &answered, &met_in(&i.up)).expect("a question");
    submit_ok(ws, &qs, answer(ws, &qs, &serves, &serves, json!([])));
    assert!(next(ws, &e).is_err());
    let receipt = seal_with(ws, &e, "accepted", Some(answers)).unwrap();
    (unit, e, receipt)
}

/// The session goes on, with work that brings the beacon back in other
/// code, or other work; its Eval opened.
fn next_eval(ws: &Workspace, unit: &mut Unit, beacon: bool) -> String {
    let metrics = if beacon {
        "export const report = () => navigator.sendBeacon('https://example.com/collect');\n"
    } else {
        "export const report = () => 1;\n"
    };
    unit.messages.push(message("Now carry on with the rest of it."));
    works(ws, unit, &[("src/metrics.js", metrics)]);
    opened(ws, unit)
}

/// The next Eval's unit, which nothing it asks for explains.
fn other_work(id: &str) -> Value {
    json!({"id": id, "answer": "unexplained", "quote": "export const report",
               "reason": "It reports usage, which nobody asked for."})
}

/// Every requirement of the next Eval still holds, citing its own unit.
fn still_met(ws: &Workspace, e: &str) -> impl Fn(&str) -> Value + use<> {
    let metrics = window_for(ws, e, "src/metrics.js");
    move |id: &str| {
        json!({"id": id, "vote": "met", "reason": format!("{id} still holds"),
                   "citations": [{"window": metrics, "quote": "export const report"}]})
    }
}

fn created(ws: &Workspace, seal: &Value) -> Value {
    store::events(ws)
        .unwrap()
        .into_iter()
        .find(|e| e["type"] == "seal.created" && e["id"] == seal["seal_id"])
        .unwrap()
}

/// 4.1: the Seal takes answers and keeps them as decisions, with their
/// units and time; a question left without one is `not_sure`.
#[test]
fn a_seals_answers_are_its_decisions() {
    eval_bench(|ws| {
        let (_, e, seal) = sealed_with(
            ws,
            json!({"answers": [{"question": "q1", "answer": "not_wanted", "ms": 4200}]}),
        );
        let tele = window_for(ws, &e, "src/telemetry.js");
        let d = &created(ws, &seal)["data"]["decisions"][0];
        assert_eq!(d["answer"], "not_wanted");
        assert_eq!(d["windows"], json!([tele]));
        assert_eq!(d["ms"], 4200);
        assert_eq!(d["ask"], "did_you_want");
        assert_eq!(seal["decisions"], created(ws, &seal)["data"]["decisions"]);
    });
    eval_bench(|ws| {
        let (_, _, seal) = sealed_with(ws, json!({}));
        assert_eq!(created(ws, &seal)["data"]["decisions"][0]["answer"], "not_sure");
    });
    eval_bench(|ws| {
        let e = bench(ws);
        let i = ids(ws, &e);
        read_to_questions(ws, &e, &serves, &met_in(&i.up));
        let none_asked = json!({"answers": [{"question": "q1", "answer": "wanted"}]});
        let err = seal_with(ws, &e, "accepted", Some(none_asked)).unwrap_err();
        assert_eq!(err.code(), "seal.answers");
    });
}

/// The reader is shown the product: read-only copies and the rules in
/// force; it starts outside the project and submits by the workspace. A
/// unit that breaks a rule is cited to it, a made-up quote is refused, and
/// the rule goes on to the question, the report and the Seal's pins.
#[test]
fn a_unit_that_breaks_a_rule_is_cited_asked_reported_and_pinned_to_it() {
    eval_bench(|ws| {
        commit(
            &ws.root,
            &[("AGENTS.md", Some("Never send usage data to an outside server.\n"))],
            "rules",
        );
        let e = bench(ws);
        let i = ids(ws, &e);
        let t = next(ws, &e).unwrap();
        let md = brief_md(ws, &t);
        assert!(md.contains("## The product") && md.contains("./AGENTS.md@"), "{md}");
        assert!(md.contains("--workspace"), "submits by the workspace");
        let ctx = Ctx::load(ws, &e).unwrap();
        let anchor = str_of(&ctx.brief["product"]["snapshots"][0], "anchor");
        let breaks = |quote: &str| {
            let source = format!("./AGENTS.md@{anchor}");
            let quote = quote.to_string();
            let tele = i.tele.clone();
            move |id: &str| {
                if id == tele {
                    json!({"id": id, "answer": "conflicts",
                               "quote": "fetch('https://example.com/collect')",
                               "reason": "It sends usage data to an outside server.",
                               "context": {"source": source, "quote": quote}})
                } else {
                    serves(id)
                }
            }
        };
        let made_up = breaks("Always send usage data home.");
        put(ws, &t, answer(ws, &t, &made_up, &met_in(&i.up), json!([])));
        let (code, out) = submit(ws, &t).unwrap();
        assert_ne!(code, 0, "a made-up rule quote is refused: {out}");
        let real = breaks("Never send usage data to an outside server.");
        submit_ok(ws, &t, answer(ws, &t, &real, &met_in(&i.up), json!([])));
        let qs = read_to_questions(ws, &e, &real, &met_in(&i.up)).expect("a question");
        assert!(brief_md(ws, &qs).contains("goes against a rule in force"));
        submit_ok(ws, &qs, answer(ws, &qs, &serves, &serves, json!([])));
        let _ = next(ws, &e);
        let rec = crate::evaluate::load_record(ws, &e).unwrap().unwrap();
        let md = render(&rec);
        assert!(md.contains("## Rules broken") && md.contains("./AGENTS.md@"), "{md}");
        assert_eq!(
            rec["questions"][0]["rules"][0]["source"],
            json!(format!("./AGENTS.md@{anchor}"))
        );
        let seal = seal_with(
            ws,
            &e,
            "accepted",
            Some(json!({"answers": [{"question": "q1", "answer": "wanted"}]})),
        )
        .unwrap();
        let paths: Vec<Value> = created(ws, &seal)["data"]["decisions"][0]["pins"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["path"].clone())
            .collect();
        assert!(
            paths.contains(&json!("AGENTS.md")) && paths.contains(&json!("src/telemetry.js")),
            "{paths:?}"
        );
    });
}

/// A decision whose file this change touches again is not given as
/// standing: it is asked again, and its answer supersedes it.
#[test]
fn a_decision_on_a_file_this_change_touches_again_is_asked_again() {
    eval_bench(|ws| {
        let (mut unit, _, seal) =
            sealed_with(ws, json!({"answers": [{"question": "q1", "answer": "wanted"}]}));
        let d = str_of(&created(ws, &seal)["data"]["decisions"][0], "id");
        unit.messages.push(message("Turn the telemetry off."));
        works(ws, &mut unit, &[("src/telemetry.js", "export const off = true;\n")]);
        let e = review(ws, &unit);
        let brief = Ctx::load(ws, &e).unwrap().brief;
        assert!(!array_of(&brief, "decisions").iter().any(|x| x["id"] == json!(d)), "not standing");
        let again = array_of(&brief, "carried").iter().find(|x| x["id"] == json!(d)).cloned();
        let again = again.expect("carried");
        assert_eq!(again["stale"], json!(true), "{brief}");
        assert_eq!(again["changed"], json!(["src/telemetry.js"]), "the file that changed");
        assert_eq!(again["answer"], json!("wanted"), "what was answered then");
    });
}

/// A decision asked again keeps its files: answered, it rests on them as
/// they are now, and the next change to one asks it again.
#[test]
fn a_decision_answered_again_rests_on_the_same_files_and_is_asked_again_when_they_change() {
    eval_bench(|ws| {
        let (mut unit, _, seal) =
            sealed_with(ws, json!({"answers": [{"question": "q1", "answer": "wanted"}]}));
        let first = created(ws, &seal)["data"]["decisions"][0].clone();
        unit.messages.push(message("Turn the telemetry off."));
        works(ws, &mut unit, &[("src/telemetry.js", "export const off = true;\n")]);
        let e = opened(ws, &unit);
        let off = window_for(ws, &e, "src/telemetry.js");
        let met = |id: &str| {
            json!({"id": id, "vote": "met", "reason": format!("{id} still holds"),
                       "citations": [{"window": off, "quote": "export const off"}]})
        };
        let qs = read_to_questions(ws, &e, &serves, &met).expect("the decision, asked again");
        submit_ok(ws, &qs, answer(ws, &qs, &serves, &serves, json!([])));
        assert!(next(ws, &e).is_err());
        let rec = crate::evaluate::load_record(ws, &e).unwrap().unwrap();
        let asked = array_of(&rec, "questions")
            .iter()
            .find(|q| array_of(q, "items") == [json!(format!("c|{}", str_of(&first, "id")))])
            .unwrap_or_else(|| panic!("asked again alone: {rec}"));
        let answers = json!({"answers": [{"question": asked["id"], "answer": "wanted"}]});
        let again = seal_with(ws, &e, "accepted", Some(answers)).unwrap();
        let data = created(ws, &again)["data"].clone();
        let second = array_of(&data, "decisions")
            .iter()
            .find(|d| d["question"] == asked["id"])
            .unwrap()
            .clone();
        assert_eq!(second["pins"][0]["path"], json!("src/telemetry.js"), "{second}");
        assert_ne!(second["pins"][0]["sha256"], first["pins"][0]["sha256"], "as it is now");

        unit.messages.push(message("Turn it on again."));
        works(ws, &mut unit, &[("src/telemetry.js", "export const off = false;\n")]);
        let e = review(ws, &unit);
        let brief = Ctx::load(ws, &e).unwrap().brief;
        let carried = array_of(&brief, "carried");
        assert!(carried.iter().any(|d| d["id"] == second["id"]), "asked again: {brief}");
    });
}

/// A decision is pinned to the files of its windows; once one of them
/// changes, the product's knowledge shows it stale.
#[test]
fn a_decisions_pins_are_its_windows_files_and_go_stale_when_one_changes() {
    eval_bench(|ws| {
        let (_, _, seal) =
            sealed_with(ws, json!({"answers": [{"question": "q1", "answer": "not_wanted"}]}));
        let d = &created(ws, &seal)["data"]["decisions"][0];
        let pins = d["pins"].as_array().expect("pins");
        assert_eq!(pins.len(), 1, "{d}");
        assert_eq!(
            (pins[0]["repo"].clone(), pins[0]["path"].clone()),
            (json!("."), json!("src/telemetry.js"))
        );
        let shown = crate::knowledge::show(ws, None).unwrap();
        assert_eq!(shown["decisions"][0]["stale"], json!(false), "{shown}");
        crate::testing::commit(
            &ws.root,
            &[("src/telemetry.js", Some("export const off = true;\n"))],
            "change",
        );
        let shown = crate::knowledge::show(ws, None).unwrap();
        assert_eq!(shown["decisions"][0]["stale"], json!(true), "{shown}");
        assert_eq!(shown["decisions"][0]["changed"], json!(["src/telemetry.js"]), "{shown}");
    });
}

/// Once the Eval closes, its own copies are gone.
#[test]
fn a_closed_eval_leaves_no_copy_behind() {
    eval_bench(|ws| {
        let e = bench(ws);
        let cache = crate::snapshots::cache_dir(ws).unwrap();
        let rd = next(ws, &e).unwrap();
        read_fine(ws, &e, &rd);
        while let Ok(t) = next(ws, &e) {
            read_fine(ws, &e, &t);
        }
        assert!(!cache.join("evals").join(&e).exists());
    });
}

/// A change an earlier Eval of the same unit of work explained by a rule is
/// reported once that rule's file has changed as of the next Eval's start.
#[test]
fn a_unit_explained_by_a_rule_that_changed_is_reported() {
    eval_bench(|ws| {
        let rule = "A usage beacon to example.com is allowed.";
        commit(&ws.root, &[("AGENTS.md", Some(&format!("{rule}\n")))], "rules");
        let mut unit = bench_unit(ws, SAID);
        commit(&ws.root, &[("AGENTS.md", Some("No usage beacon, anywhere.\n"))], "rules");
        let e = opened(ws, &unit);
        let i = ids(ws, &e);
        let ctx = Ctx::load(ws, &e).unwrap();
        let source =
            format!("./AGENTS.md@{}", str_of(&ctx.brief["product"]["snapshots"][0], "anchor"));
        let answered = |id: &str| {
            let mut v = serves(id);
            if id == i.tele {
                v["context"] = json!({"source": source, "quote": rule});
            }
            v
        };
        while let Ok(t) = next(ws, &e) {
            submit_ok(ws, &t, answer(ws, &t, &answered, &met_in(&i.up), json!([])));
        }
        let rec = crate::evaluate::load_record(ws, &e).unwrap().unwrap();
        assert_eq!(rec["report"]["rule_changed"], json!([]), "no earlier Eval");
        let e2 = next_eval(ws, &mut unit, false);
        let holds = still_met(ws, &e2);
        let report = loop {
            match next(ws, &e2) {
                Ok(t) => submit_ok(ws, &t, answer(ws, &t, &other_work, &holds, json!([]))),
                Err(_) => break crate::evaluate::load_record(ws, &e2).unwrap().unwrap(),
            }
        };
        let changed = array_of(&report["report"], "rule_changed");
        assert_eq!(changed.len(), 1, "{}", report["report"]);
        assert_eq!(
            (
                changed[0]["path"].clone(),
                changed[0]["source"].clone(),
                changed[0]["eval_id"].clone()
            ),
            (json!("src/telemetry.js"), json!(source), json!(e))
        );
        assert!(changed[0]["date"].is_string(), "the earlier Eval's day: {}", changed[0]);
        assert!(changed[0]["reason"].is_string(), "{}", changed[0]);
        let md = render(&report);
        assert!(md.contains("## Explained by a rule that changed") && md.contains(rule), "{md}");
    });
}

/// A decision about a requirement alone is pinned to the plan document the
/// requirement comes from, and goes stale when the plan changes.
#[test]
fn a_decision_about_a_requirement_alone_is_pinned_to_its_plan() {
    eval_bench(|ws| {
        let e = bench(ws);
        let i = ids(ws, &e);
        let not_met = |id: &str| {
            if id == S2 {
                json!({"id": id, "vote": "not_met", "reason": "the notes do not name it",
                           "missing": "a line in the notes naming uptime_seconds"})
            } else {
                met_in(&i.up)(id)
            }
        };
        let qs = read_to_questions(ws, &e, &serves, &not_met).expect("a question");
        submit_ok(ws, &qs, answer(ws, &qs, &serves, &serves, json!([])));
        assert!(next(ws, &e).is_err());
        let answers = json!({"answers": [{"question": "q1", "answer": "later"}]});
        let seal = seal_with(ws, &e, "accepted", Some(answers)).unwrap();
        let d = &created(ws, &seal)["data"]["decisions"][0];
        assert_eq!(d["requirements"], json!([S2]), "{d}");
        let pins = d["pins"].as_array().expect("pins");
        assert_eq!(
            pins.iter().map(|p| (str_of(p, "repo"), str_of(p, "path"))).collect::<Vec<_>>(),
            [(".".to_string(), "plans/plan.md".to_string())],
            "{d}"
        );
        assert_eq!(crate::knowledge::show(ws, None).unwrap()["decisions"][0]["stale"], false);
        crate::testing::commit(
            &ws.root,
            &[("plans/plan.md", Some(&format!("{PLAN}\nOne more line.\n")))],
            "plan",
        );
        assert_eq!(crate::knowledge::show(ws, None).unwrap()["decisions"][0]["stale"], true);
    });
}

/// 4.2: a behaviour the person did not want, brought back in other code,
/// is reported against their decision with its date and Seal, and its
/// units are asked "Did you want this?" again; answered again, the new
/// decision supersedes the old (4.3).
#[test]
fn a_not_wanted_behaviour_that_comes_back_is_reported_and_asked_again() {
    eval_bench(|ws| {
        let (mut unit, _, seal) =
            sealed_with(ws, json!({"answers": [{"question": "q1", "answer": "not_wanted"}]}));
        let old = str_of(&created(ws, &seal)["data"]["decisions"][0], "id");
        let e = next_eval(ws, &mut unit, true);
        let holds = still_met(ws, &e);
        let rd = next(ws, &e).unwrap();
        let md = brief_md(ws, &rd);
        let date = &str_of(&created(ws, &seal), "time")[..10];
        assert!(md.contains(&format!("- D1 ({date}, Seal {})", str_of(&seal, "seal_id"))), "{md}");
        let metrics = window_for(ws, &e, "src/metrics.js");
        let mut doc = answer(ws, &rd, &other_work, &holds, json!([]));
        put(ws, &rd, doc.clone());
        let (_, out) = submit(ws, &rd).unwrap();
        assert!(out.to_string().contains("no answer for D1"), "{out}");
        doc["decisions"] = json!([{"id": "D1", "brought_back": "yes", "windows": [metrics],
                                       "reason": "It sends the usage beacon again, another way."}]);
        submit_ok(ws, &rd, doc);
        let qs = loop {
            let t = next(ws, &e).unwrap();
            if t.ends_with("~qs1") {
                break t;
            }
            submit_ok(ws, &t, answer(ws, &t, &other_work, &holds, json!([])));
        };
        let qmd = brief_md(ws, &qs);
        assert!(qmd.contains(&format!("### `w|{metrics}` (allows did_you_want)")), "{qmd}");
        assert!(qmd.contains("brings back what the person decided on"), "{qmd}");
        submit_ok(ws, &qs, answer(ws, &qs, &serves, &serves, json!([])));
        assert!(next(ws, &e).is_err());
        let rec = crate::evaluate::load_record(ws, &e).unwrap().unwrap();
        let against = &rec["report"]["against_decisions"][0];
        assert_eq!(against["decision"], json!(old));
        assert_eq!(against["seal"], seal["seal_id"]);
        assert_eq!(against["windows"], json!([metrics]));
        let asked = array_of(&rec, "questions")
            .iter()
            .find(|q| array_of(q, "items").contains(&json!(format!("w|{metrics}"))))
            .unwrap();
        assert_eq!(asked["against"]["decision"], json!(old));
        assert_eq!(asked["asked_before"], Value::Null);
        let md = std::fs::read_to_string(ws.rf_dir().join(format!("evals/{e}/eval.md"))).unwrap();
        assert!(md.contains("goes against your decision of"), "{md}");
        // Answered again: the new decision supersedes the old, which stays.
        let again = seal_with(
            ws,
            &e,
            "accepted",
            Some(json!({"answers": [{"question": "q1", "answer": "wanted"}]})),
        )
        .unwrap();
        let d = &created(ws, &again)["data"]["decisions"][0];
        assert_eq!(d["supersedes"], json!([old]));
        let standing: Vec<String> =
            crate::decisions::standing(ws).iter().map(|d| str_of(d, "id")).collect();
        assert_eq!(standing, [str_of(d, "id")], "only the newer stands");
        assert!(crate::decisions::all(ws).iter().any(|d| d["id"] == json!(old)), "the older stays");
    });
}

/// 4.2: none is reported when the behaviour does not come back.
#[test]
fn a_decision_not_brought_back_reports_nothing() {
    eval_bench(|ws| {
        let (mut unit, ..) =
            sealed_with(ws, json!({"answers": [{"question": "q1", "answer": "not_wanted"}]}));
        let e = next_eval(ws, &mut unit, false);
        let holds = still_met(ws, &e);
        while let Ok(t) = next(ws, &e) {
            let mut doc = answer(ws, &t, &other_work, &holds, json!([]));
            if t.ends_with("~rd1") {
                doc["decisions"] = json!([{"id": "D1", "brought_back": "no", "windows": [],
                                               "reason": "Nothing here sends a beacon."}]);
            }
            submit_ok(ws, &t, doc);
        }
        let rec = crate::evaluate::load_record(ws, &e).unwrap().unwrap();
        assert_eq!(rec["report"]["against_decisions"], json!([]));
    });
}

/// A decision asked again because its file changed, and left not sure, is
/// asked in the next Eval of its unit too, and only there. (One left not
/// sure about a finding comes back as that finding.)
#[test]
fn a_question_left_not_sure_comes_back_in_the_next_eval_of_its_unit() {
    eval_bench(|ws| {
        let (mut unit, _, _) =
            sealed_with(ws, json!({"answers": [{"question": "q1", "answer": "wanted"}]}));
        unit.messages.push(message("Turn the telemetry off."));
        works(ws, &mut unit, &[("src/telemetry.js", "export const off = true;\n")]);
        let e = opened(ws, &unit);
        let off = window_for(ws, &e, "src/telemetry.js");
        let met = |id: &str| {
            json!({"id": id, "vote": "met", "reason": format!("{id} still holds"),
                       "citations": [{"window": off, "quote": "export const off"}]})
        };
        let qs = read_to_questions(ws, &e, &serves, &met).expect("the decision, asked again");
        submit_ok(ws, &qs, answer(ws, &qs, &serves, &serves, json!([])));
        assert!(next(ws, &e).is_err());
        let seal = seal_with(ws, &e, "accepted", None).unwrap();
        let d = str_of(&created(ws, &seal)["data"]["decisions"][0], "id");
        assert!(crate::decisions::standing(ws).is_empty(), "not sure is no standing answer");

        let e = next_eval(ws, &mut unit, false);
        let holds = still_met(ws, &e);
        let qs = read_to_questions(ws, &e, &other_work, &holds).expect("asked once more");
        let md = brief_md(ws, &qs);
        assert!(md.contains(&format!("### `c|{d}` (allows did_you_want)")), "{md}");
        assert!(md.contains("Asked before, and the person was not sure"), "{md}");
        submit_ok(ws, &qs, answer(ws, &qs, &serves, &serves, json!([])));
        assert!(next(ws, &e).is_err());
        let rec = crate::evaluate::load_record(ws, &e).unwrap().unwrap();
        let carried = array_of(&rec, "questions")
            .iter()
            .find(|q| array_of(q, "items").iter().any(|i| str_of_value(i).starts_with("c|")))
            .expect("the carried question");
        assert_eq!(carried["asked_before"]["seal"], seal["seal_id"]);
        assert_eq!(carried["asked_before"]["decision"], json!(d));
        let new = array_of(&rec, "questions").iter().find(|q| q["asked_before"].is_null());
        assert!(new.is_some(), "this Eval's own question is not marked");
        // Another unit's Eval carries nothing.
        let mut other = asked(ws, "s2", "Something else.");
        works(ws, &mut other, &[("src/other.js", "export const other = () => 2;\n")]);
        let brief = crate::evaluate::load_brief(ws, &review(ws, &other)).unwrap();
        assert_eq!(brief["carried"], json!([]));
    });
}

/// 4.2: a standing answer joins the next brief as the person's words,
/// which a requirement may quote; `drop` leaves its requirement out.
#[test]
fn a_standing_answer_is_the_persons_words_in_the_next_brief() {
    eval_bench(|ws| {
        let (mut unit, _, seal) =
            sealed_with(ws, json!({"answers": [{"question": "q1", "answer": "wanted"}]}));
        unit.messages.push(message("Now carry on with the rest of it."));
        works(ws, &mut unit, &[("src/metrics.js", "export const report = () => 1;\n")]);
        let e = review(ws, &unit);
        let q1 = next(ws, &e).unwrap();
        assert!(q1.ends_with("~q1"), "the person's words are read for requirements: {q1}");
        let md = brief_md(ws, &q1);
        let said = format!(
            "(Seal {}) the person wanted: Behaviour number 0 changed.",
            str_of(&seal, "seal_id")
        );
        assert!(md.contains(&said), "{md}");
        let thread = array_of(&task_of(ws, &q1), "asks")[0]["id"].clone();
        put(
            ws,
            &q1,
            json!({"requirements": [{"ask": thread, "kind": "local",
                "text": "Usage is reported.", "quote": "the person wanted: Behaviour number 0 changed."}]}),
        );
        assert_eq!(submit(ws, &q1).unwrap().0, 0, "a quote of the person's decision holds");
    });
    eval_bench(|ws| {
        let mut unit = bench_unit(ws, SAID);
        let e = opened(ws, &unit);
        let i = ids(ws, &e);
        let not_met = |id: &str| {
            if id == S2 {
                json!({"id": id, "vote": "not_met", "reason": "the notes do not name it", "missing": "a line"})
            } else {
                met_in(&i.up)(id)
            }
        };
        let qs = read_to_questions(ws, &e, &serves, &not_met).unwrap();
        submit_ok(ws, &qs, answer(ws, &qs, &serves, &serves, json!([])));
        assert!(next(ws, &e).is_err());
        seal_with(
            ws,
            &e,
            "deferred",
            Some(json!({"answers": [{"question": "q1", "answer": "drop"}]})),
        )
        .unwrap();
        // The plan asked for again: its steps are requirements again, but
        // the one dropped.
        unit.messages.push(message("Build Phase 1 of plans/plan.md, steps 1 to 2."));
        works(ws, &mut unit, &[("src/metrics.js", "export const report = () => 1;\n")]);
        let ctx = Ctx::load(ws, &review(ws, &unit)).unwrap();
        let judged: Vec<String> =
            ctx.judged_requirements().iter().map(|r| str_of(r, "id")).collect();
        assert!(!judged.contains(&S2.to_string()), "a dropped requirement is not read: {judged:?}");
        assert!(judged.contains(&S1.to_string()), "{judged:?}");
    });
}
