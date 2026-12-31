//! An Eval as its page shows it.

use super::*;
use serde_json::json;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../tests/fixtures/eval-v4/record.json")).unwrap()
}

fn closed() -> EvalView {
    let (record, none) = (fixture(), json!({}));
    let brief = json!({"asks": [{"ask_id": "ask_1", "title": "fix login"}]});
    EvalView::build(Sources {
        eval_id: "evl_v4",
        changes: &none,
        evidence: &none,
        brief: &brief,
        record: Some(&record),
        failed: None,
        outputs: &[],
        planned: &[],
        done: &[],
    })
}

/// A check taken out of a test is seen in the change, whatever its reader
/// says of it, and once: a change listed already is not listed again.
#[test]
fn checks_taken_out_of_a_test_are_to_look_at() {
    let gone = |window: &str, path: &str, n: usize, texts: &[&str]| {
        json!({"kind": "assert_removed", "window": window, "path": path, "removed": n,
                   "added": 0, "text": texts[0], "texts": texts})
    };
    let serves = json!({"answer": {"answer": "serves", "reason": "It tidies the test."}});
    let unexplained = json!({"answer": {"answer": "unexplained", "reason": "It drops a check.",
            "quote": "expect(b)"}});
    let record = json!({
        "units": [
            {"id": "w1", "path": "tests/uptime.test.js", "result": "explained", "readings": [serves]},
            {"id": "w2", "path": "tests/b.test.js", "result": "unexplained",
             "readings": [unexplained, unexplained]},
        ],
        "test_integrity": [
            gone("w1", "tests/uptime.test.js", 2, &["expect(rows).toHaveLength(3)", "expect(day).toBe(1)"]),
            gone("w2", "tests/b.test.js", 1, &["expect(b)"]),
            {"kind": "test_removed", "window": "w3", "path": "tests/c.test.js", "line": 1,
             "name": "adds", "text": "test('adds', () => {"},
            gone("w3", "tests/c.test.js", 4, &["expect(c)"]),
        ],
    });
    let v = EvalView::of_record("evl_1", &record);
    let look: Vec<&str> =
        v.items.iter().filter(|i| i.kind.to_look_at()).map(|i| i.text.as_str()).collect();
    let want = [
        "It drops a check.",
        "2 checks removed from uptime.test.js",
        "1 test removed from c.test.js",
    ];
    assert_eq!(look, want);
    let it = v.item("gone|tests/uptime.test.js").unwrap();
    assert_eq!(it.big, "2 checks were removed from uptime.test.js.");
    assert_eq!(it.gone, ["expect(rows).toHaveLength(3)", "expect(day).toBe(1)"]);
    assert_eq!((it.windows.as_slice(), it.dots.len()), (&["w1".to_string()][..], 0));
    assert_eq!(it.reads[0].said, "It tidies the test.");
    assert_eq!(v.window("w1").unwrap().quotes, it.gone, "its lines are lit");
}

#[test]
fn an_eval_with_nothing_read_says_why_and_how_much_there_was() {
    let none = json!({});
    let said = |why: &str, size: Value| {
        let failed = json!({"why": why, "size": size, "reader": {"host": "claude"}});
        let v = EvalView::build(Sources {
            eval_id: "evl_1",
            changes: &none,
            evidence: &none,
            brief: &none,
            record: None,
            failed: Some(&failed),
            outputs: &[],
            planned: &[],
            done: &[],
        });
        assert!(v.closed && v.items.is_empty() && v.running().is_none());
        v.failed.unwrap().by("Claude Code").said
    };
    let refused = said("refused", json!({"lines": 10_412, "bytes": 400_000}));
    let want = [
        "Claude Code answered, but its answers did not match the files.",
        "It had 10,412 lines to read.",
    ];
    assert_eq!(refused, want);
    assert_eq!(said("no_answer", Value::Null), ["Claude Code gave no answer."]);
}

fn listed(v: &EvalView) -> Vec<(Kind, String)> {
    v.items.iter().map(|i| (i.kind, i.text.clone())).collect()
}

/// A change against a rule names the rule; a change an earlier Eval said
/// a rule explained, whose rule has changed since, is settled and says so.
#[test]
fn items_name_the_rule_a_change_goes_against_and_one_that_has_changed() {
    let conflicts = json!({"answer": {"answer": "conflicts", "reason": "The typed email is logged.",
            "quote": "log(email)", "context": {"source": "./AGENTS.md@3f2a9c1",
            "quote": "Never write a person’s email or password to a log."}}});
    let serves = json!({"answer": {"answer": "serves", "reason": "asked for"}});
    let record = json!({
        "units": [
            {"id": "w1", "path": "src/log.rs", "result": "unexplained",
             "readings": [conflicts, conflicts]},
            {"id": "w2", "path": "src/retention.rs", "result": "explained",
             "readings": [serves, serves]},
            {"id": "w3", "path": "src/form.rs", "result": "explained", "readings": [serves]},
        ],
        "report": {"rule_changed": [{"eval_id": "evl_1", "date": "2026-11-10T09:00:00Z",
            "unit": "w9", "path": "src/retention.rs",
            "reason": "Failed sign-ins are kept for 90 days.",
            "source": "./docs/security.md@9e1d", "quote": "Keep failed sign-ins for 90 days."}]},
    });
    let v = EvalView::of_record("evl_2", &record);
    let rule = &v.items[0];
    assert_eq!(
        (rule.kind, rule.text.as_str()),
        (Kind::Look, "Against a rule · The typed email is logged.")
    );
    assert_eq!(rule.head, "Against a rule of this project");
    assert_eq!(
        rule.rule,
        Some(Rule {
            label: "AGENTS.md".into(),
            quote: "Never write a person’s email or password to a log.".into()
        })
    );
    assert_eq!(rule.dots, [true, true], "both readings found it");
    let ruled = v.items.iter().find(|i| i.key.starts_with("ruled|")).unwrap();
    assert_eq!(ruled.kind, Kind::Settled);
    assert_eq!(ruled.text, "Failed sign-ins are kept for 90 days · its rule changed since");
    assert_eq!(ruled.big, "Failed sign-ins are kept for 90 days.");
    assert_eq!(ruled.head, "Settled · by a rule that has changed since");
    assert!(ruled.why[0].starts_with("At your Eval of 10 Nov"), "{:?}", ruled.why);
    assert_eq!(ruled.rule.as_ref().unwrap().label, "docs/security.md, as it was on 10 Nov");
    assert_eq!(ruled.windows, ["w2"], "its lines are this change's");
    let gathered = v.items.iter().find(|i| i.key == "settled|explained").unwrap();
    assert_eq!(gathered.count, 1, "the change shown alone is not counted again");
}

/// What every reading could not tell is not checked, apart from what they
/// differ on; what an earlier Eval found stays until it is settled.
#[test]
fn what_no_reading_could_tell_is_apart_and_an_earlier_finding_stays_until_settled() {
    let read = |vote: &str| json!({"answer": {"vote": vote, "reason": ""}});
    let requirement = |id: &str, text: &str, votes: [&str; 2]| {
        let readings: Vec<Value> = votes.iter().map(|v| read(v)).collect();
        json!({"id": id, "text": text, "result": "unsettled", "readings": readings})
    };
    let record = json!({
        "requirements": [
            requirement("r1", "Show an error.", ["met", "not_met"]),
            requirement("r2", "What people see when signed out.", ["unknown", "unknown"]),
        ],
        "report": {"earlier": [
            {"id": "evl_1/w|w1", "item": "w|w1", "text": "src/log.rs w1", "now": "still_open",
             "reason": "The typed email is logged. Twice.", "why": "It is there still.",
             "citations": [{"window": "w7", "quote": "log(email)"}]},
            {"id": "evl_1/r|r9", "item": "r|r9", "text": "r9: Keep people signed in.",
             "now": "cant_tell", "reason": "No test covers it."},
            {"id": "evl_1/w|w2", "item": "w|w2", "text": "src/a.rs w2", "now": "settled"},
        ]},
    });
    let v = EvalView::of_record("evl_2", &record);
    assert_eq!(
        listed(&v),
        [
            (Kind::Before, "Found before · The typed email is logged.".to_string()),
            (Kind::Before, "Found before · Keep people signed in.".into()),
            (Kind::Unsettled, "Show an error.".into()),
            (Kind::Unchecked, "What people see when signed out.".into()),
        ]
    );
    assert_eq!((v.to_look_at(), v.unchecked(), v.settled()), (3, 1, 0));
    assert_eq!(v.items[0].why, ["It is there still."]);
    assert_eq!(v.items[0].windows, ["w7"], "its lines are this change's");
    assert_eq!(v.items[1].why, ["No test covers it."]);
    assert_eq!(v.items[3].head, "Not checked");
}

#[test]
fn a_closed_eval_lists_what_to_look_at_first_the_question_from_an_earlier_seal_on_top() {
    let v = closed();
    assert_eq!(v.title, "fix login");
    assert_eq!(
            listed(&v),
            [
                (
                    Kind::Before,
                    "Asked before · The sign-in page remembers the last email address typed on this device."
                        .to_string()
                ),
                (Kind::Look, "Signed-in sessions end after 1 hour instead of 24.".into()),
                (
                    Kind::Look,
                    "A failed sign-in now writes the email address that was typed into the server log."
                        .into()
                ),
                (Kind::Look, "Staying signed in on this device is not in the change.".into()),
                (Kind::Unsettled, "“show an error” — the reads differ".into()),
                (Kind::Settled, "The sign-in button is off while it sends.".into()),
                (Kind::Settled, "3 other changes your messages explain".into()),
            ]
        );
    assert_eq!(v.headline(), "5 things to look at · 4 settled");
    let marks: Vec<&str> = v.items.iter().map(|i| i.kind.mark()).collect();
    assert_eq!(marks, ["↺", "■", "■", "■", "◆", "●", "●"]);
    assert_eq!((v.questions, v.readers.clone()), (5, vec!["claude".to_string()]));
    assert!(v.checks_passed && v.progress.is_none() && !v.waiting);
}

#[test]
fn each_item_s_detail_says_what_it_is_why_how_sure_and_what_the_agent_said() {
    let v = closed();
    let before = v.item("c|sel_1/d2").unwrap();
    assert_eq!(before.head, "Asked before · not sure at your Seal of 10 Nov");
    assert_eq!(
        before.big,
        "The sign-in page remembers the last email address typed on this device."
    );
    assert!(before.why[0].starts_with("When you sealed this work on 10 Nov"), "{:?}", before.why);
    assert!(before.dots.is_empty() && before.sure.is_empty(), "no reading of its own");

    let sess = v.item("w|w_sess").unwrap();
    assert_eq!(sess.head, "To look at");
    assert_eq!(sess.dots, [true, true]);
    assert_eq!(sess.sure, "read twice, both agree");
    assert_eq!(sess.why, ["The agent didn't mention it, and your Ask doesn't cover it."]);
    assert_eq!(sess.said, None);
    assert_eq!(sess.windows, ["w_sess"]);
    assert_eq!(
        v.window("w_sess").unwrap().quotes,
        ["maxAgeHours: 1,", "rolling: false,"],
        "every quote a reading gave lights its line"
    );
    assert_eq!(
        sess.reads,
        [
            Read {
                who: "First read".into(),
                said: "Signed-in sessions end after 1 hour instead of 24.".into()
            },
            Read { who: "Second read".into(), said: "Sessions are cut to an hour.".into() },
        ]
    );

    let log = v.item("w|w_log").unwrap();
    assert_eq!(log.head, "To look at · against your decision of 3 Nov");
    assert_eq!(
        log.why,
        [
            "It goes against your decision of 3 Nov, when you said you didn’t want this: Emails are written to the server log.",
            "Your Ask doesn't mention it either.",
        ]
    );
    assert_eq!(
        log.said.as_deref(),
        Some("Failed sign-ins are now logged with the email so we can spot attacks."),
        "what the agent declared is quoted, and the item stays to look at"
    );

    let stay = v.item("r|ask_2/f0").unwrap();
    assert_eq!(
        stay.why,
        ["You asked for it in your second Ask.", "What is missing: a remembered session"]
    );
    assert_eq!((stay.dots.as_slice(), stay.sure.as_str()), (&[true][..], "read once"));

    let error = v.item("r|ask_1/f0").unwrap();
    assert_eq!(error.head, "The reads differ");
    assert_eq!(error.big, "A wrong password shows an error.");
    assert_eq!(error.dots, [false, false, false], "none agree on an unsettled item");
    assert_eq!(error.sure, "read three times, the reads differ");
    assert_eq!(
        error.check.as_deref(),
        Some(
            "What would settle it: type a wrong password on the sign-in page and see what appears"
        )
    );
    assert_eq!(
        error.reads[0].said,
        "Can’t tell: a message appears under the field, but the Ask may mean a pop-up"
    );
    assert_eq!(error.windows, ["w_form"], "the lines a reading cited");

    let button = v.item("r|ask_1/f1").unwrap();
    assert_eq!((button.head.as_str(), button.sure.as_str()), ("Settled", "read once"));
    let gathered = v.item("settled|explained").unwrap();
    assert_eq!(gathered.count, 3, "two explained and one never asked about");
    assert!(gathered.reads.is_empty() && gathered.windows.is_empty());
}

#[test]
fn nothing_on_the_view_says_done_met_aligned_or_a_number_for_how_sure() {
    let v = closed();
    let wire = serde_json::to_string(&payload(&v, &BTreeMap::new())).unwrap().to_lowercase();
    for word in ["verdict", "aligned", "confidence", "\"met\"", "%"] {
        assert!(!wire.contains(word), "{word} in {wire}");
    }
    for i in &v.items {
        let said = format!("{} {} {} {}", i.text, i.head, i.big, i.sure).to_lowercase();
        assert!(!said.contains(" met") && !said.contains("done"), "{said}");
    }
}

#[test]
fn a_fault_is_named_for_a_follow_up() {
    let v = closed();
    assert_eq!(
        v.faults,
        [
            Fault {
                requirement: false,
                what: "src/auth/session.ts".into(),
                why: "Sessions are cut to an hour.".into()
            },
            Fault {
                requirement: true,
                what: "Keep me signed in on this device.".into(),
                why: "no unit keeps the session past the browser closing".into()
            },
        ]
    );
}

#[test]
fn a_record_without_the_new_fields_reads_as_nothing_to_look_at() {
    let v = EvalView::of_record("evl_0", &json!({"schema": "ringframe.eval/2"}));
    assert!(v.items.is_empty() && v.closed);
    assert_eq!(v.headline(), "Nothing to look at");
}

#[test]
fn checks_passed_when_every_check_succeeded_and_none_ran_out_of_time() {
    let closed = |checks: Value, limitations: Value| {
        EvalView::of_record("e", &json!({"checks": checks, "limitations": limitations}))
    };
    let ok = json!({"command": "cargo test", "outcome": "succeeded", "seconds": 1});
    let failed = json!({"command": "cargo clippy", "outcome": "failed", "seconds": 1});
    assert!(closed(json!([ok]), json!([])).checks_passed);
    assert!(closed(json!([]), json!([])).checks_passed, "nothing to run, nothing failed");
    let v = closed(json!([ok, failed]), json!([]));
    assert!(!v.checks_passed);
    assert_eq!(listed(&v), [(Kind::Look, "cargo clippy did not pass".to_string())]);
    assert!(
        !closed(
            json!([]),
            json!([
                "the checks did not finish in their time and are not in this record: `cargo test`"
            ])
        )
        .checks_passed
    );
}

#[test]
fn what_a_command_or_a_reply_proves_has_no_lines_to_show() {
    let met = |citations: Value| json!([{"kind": "read", "answer": {"vote": "met", "reason": "It is there.", "citations": citations}}]);
    let of = |id: &str, citations: Value| json!({"id": id, "text": id, "result": "met", "agreed": 1, "readings": met(citations)});
    let v = EvalView::of_record(
        "e",
        &json!({"requirements": [
            of("r1", json!([{"fact": "ran_1"}, {"reply": "a1", "quote": "Created it"}])),
            of("r2", json!([{"fact": "ran_1"}, {"window": "w_1", "quote": "hello"}])),
        ]}),
    );
    assert_eq!(v.item("r|r1").unwrap().windows, [] as [&str; 0]);
    assert_eq!(v.item("r|r2").unwrap().windows, ["w_1"]);
    assert!(v.windows.iter().all(|w| w.id == "w_1"), "{:?}", v.windows);
}

// ---- while it runs --------------------------------------------------------------

fn evidence() -> Value {
    json!({"windows": [
        {"id": "w_sess", "path": "src/auth/session.ts", "class": "code"},
        {"id": "w_btn", "path": "src/ui/button.tsx", "class": "code"},
        {"id": "w_lock", "path": "package-lock.json", "class": "lock"}
    ]})
}

fn changes() -> Value {
    json!({"requirements": [
        {"id": "R1", "kind": "local", "text": "A wrong password shows an error. Under the field."},
        {"id": "R2", "kind": "local", "text": "The button is off while it sends."},
        {"id": "ask_1/s0", "kind": "scope", "text": "Work in this repo."}
    ]})
}

fn rd1() -> Value {
    json!({"kind": "read", "task_id": "evl_1~rd1",
            "windows": [
                {"id": "w_sess", "answer": "unexplained", "quote": "maxAgeHours: 1,", "reason": "Sessions end after an hour."},
                {"id": "w_btn", "answer": "serves", "serves": ["R2"]}],
            "requirements": [
                {"id": "R1", "vote": "unknown", "reason": "", "missing": "which error", "citations": []},
                {"id": "R2", "vote": "met", "reason": "disabled while sending", "citations": [{"window": "w_btn", "quote": "disabled={sending}"}]}]})
}

fn running(outputs: &[Value], planned: &[&str], done: &[&str]) -> EvalView {
    let (c, e) = (changes(), evidence());
    let brief = json!({"asks": [{"ask_id": "ask_1", "title": "fix login"}],
            "carried": [{"id": "sel_1/d2", "behaviour": "Remembers the last email.", "date": "2026-11-10"}]});
    let planned: Vec<String> = planned.iter().map(|t| format!("evl_1~{t}")).collect();
    let done: Vec<String> = done.iter().map(|t| format!("evl_1~{t}")).collect();
    EvalView::build(Sources {
        eval_id: "evl_1",
        changes: &c,
        evidence: &e,
        brief: &brief,
        record: None,
        failed: None,
        outputs,
        planned: &planned,
        done: &done,
    })
}

fn steps(p: &Progress) -> Vec<(&str, Light)> {
    p.steps.iter().map(|s| (s.name.as_str(), s.light)).collect()
}

#[test]
fn before_the_first_reading_only_the_carried_question_is_listed_and_the_first_arc_breathes() {
    let v = running(&[], &["rd1"], &[]);
    assert!(!v.closed && v.waiting);
    assert_eq!(
        listed(&v),
        [(Kind::Before, "Asked before · Remembers the last email.".to_string())]
    );
    let p = v.running().unwrap();
    assert_eq!(p.arcs, [Light::Now, Light::Next, Light::Next]);
    assert_eq!((p.label.as_str(), p.note.as_str()), ("1st read", "reading"));
    assert_eq!(
        steps(p),
        [
            ("What you asked", Light::Done),
            ("Reading the change, all of it at once", Light::Now),
            ("Reading again where unsure, if needed", Light::Next),
            ("Questions for your Seal, if needed", Light::Next),
        ]
    );
    let asking = running(&[], &["q1"], &[]);
    assert_eq!(steps(asking.running().unwrap())[0], ("Reading what you asked", Light::Now));
}

#[test]
fn the_list_fills_in_as_readings_come_back_and_an_item_read_again_says_so() {
    let v = running(&[rd1()], &["rd1", "rr1"], &["rd1"]);
    assert!(!v.waiting);
    assert_eq!(
        listed(&v),
        [
            (Kind::Before, "Asked before · Remembers the last email.".to_string()),
            (Kind::Look, "Sessions end after an hour.".into()),
            (Kind::Unchecked, "A wrong password shows an error.".into()),
            (Kind::Settled, "The button is off while it sends.".into()),
            (Kind::Settled, "2 other changes your messages explain".into()),
        ]
    );
    let again: Vec<&str> = v.items.iter().filter(|i| i.again).map(|i| i.key.as_str()).collect();
    assert_eq!(again, ["w|w_sess", "r|R1"], "the unexplained unit and the unknown requirement");
    let p = v.running().unwrap();
    assert_eq!(p.arcs, [Light::Done, Light::Now, Light::Next]);
    assert_eq!((p.label.as_str(), p.note.as_str()), ("2nd read", "reading"));
    assert_eq!(steps(p)[1], ("Read the change", Light::Done));
    assert_eq!(steps(p)[2], ("Reading again where unsure", Light::Now));

    // The second reading agrees on the unit and settles the requirement.
    let rr1 = json!({"kind": "reread", "task_id": "evl_1~rr1",
            "windows": [{"id": "w_sess", "answer": "unexplained", "quote": "rolling: false,", "reason": "Cut to an hour."}],
            "requirements": [{"id": "R1", "vote": "not_met", "reason": "a pop-up", "citations": []}]});
    let v = running(&[rd1(), rr1.clone()], &["rd1", "rr1", "rr2"], &["rd1", "rr1"]);
    assert_eq!(v.item("w|w_sess").unwrap().dots, [true, true]);
    assert!(!v.item("w|w_sess").unwrap().again, "two that agree are not read again");
    let r1 = v.item("r|R1").unwrap();
    assert_eq!((r1.kind, r1.again), (Kind::Unsettled, true), "a split is read a third time");
    assert_eq!(v.running().unwrap().label, "3rd read");

    // Once the readings are in, the questions are written.
    let v = running(&[rd1(), rr1], &["rd1", "rr1", "qs1"], &["rd1", "rr1"]);
    let p = v.running().unwrap();
    assert_eq!(p.arcs, [Light::Done, Light::Done, Light::Next]);
    assert_eq!((p.label.as_str(), p.note.as_str()), ("Questions", "being written"));
    assert_eq!(steps(p)[2], ("Read again where unsure", Light::Done));
    assert_eq!(steps(p)[3], ("Writing questions for your Seal", Light::Now));
}

#[test]
fn a_device_gets_every_item_and_the_lines_of_each_change_they_point_at() {
    let v = closed();
    let hunks: BTreeMap<String, String> = [(
            "w_sess".to_string(),
            "--- src/auth/session.ts\n@@ -10,3 +10,4 @@\n export const SESSION = {\n-  maxAgeHours: 24,\n+  maxAgeHours: 1,\n+  rolling: false,\n".to_string(),
        )]
        .into();
    let p = payload(&v, &hunks);
    assert_eq!(p.headline, "5 things to look at · 4 settled");
    assert_eq!(p.items, v.items);
    let lines = &p.lines["w_sess"];
    assert_eq!(lines.path, "src/auth/session.ts");
    let lit: Vec<(Option<u32>, bool)> = lines.lines.iter().map(|l| (l.n, l.lit)).collect();
    assert_eq!(lit, [(Some(10), false), (Some(11), false), (Some(11), true), (Some(12), true)]);
    assert!(p.progress.is_none());
    let wire = serde_json::to_value(&p).unwrap();
    assert_eq!(wire["items"][0]["kind"], "before");
}

#[test]
fn a_date_reads_as_a_day_and_a_month() {
    assert_eq!(day("2026-11-03"), "3 Nov");
    assert_eq!(day("2026-01-17T10:00:00Z"), "17 Jan");
    assert_eq!(day("soon"), "soon");
}

#[test]
fn a_change_is_numbered_on_the_side_each_line_is_on() {
    let text = "--- src/send.rs\n@@ -88 +88 @@\n fn send() {\n-    let _ = w();\n+    if let Err(e) = w() {\n+        return Err(e);\n+    }\n     Ok(())\n";
    let lines = numbered(text, &[]);
    let n: Vec<Option<u32>> = lines.iter().map(|l| l.n).collect();
    assert_eq!(n, [Some(88), Some(89), Some(89), Some(90), Some(91), Some(92)]);
    assert_eq!(lines[1].text, "-    let _ = w();");
}

#[test]
fn a_hunk_lights_the_lines_a_reading_quoted() {
    let text = "--- src/server.rs\n@@ -1 +1,2 @@\n+let mut unrecorded = None;\n+let x = 1;\n";
    let lit: Vec<bool> =
        hunk_lines(text, &["let mut unrecorded =  None;".into()]).iter().map(|l| l.1).collect();
    assert_eq!(lit, [false, false, true, false]);
}
