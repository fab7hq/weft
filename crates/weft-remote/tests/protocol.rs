//! The remote protocol (remote.md §4, §6): §14 test 5, and a `req` always
//! answered.

mod common;

use std::time::Duration;

use common::{Harness, with_agent};
use serde_json::{Value, json};

#[test]
fn nothing_the_never_sent_list_names_reaches_the_daemon() {
    let mut h = Harness::with("never", with_agent);
    let mut shell = h.session("work");
    let (mut d, _) = h.allowed("d_1");
    let agent = d.agents(1)[0]["agent"].as_str().unwrap().to_string();
    let attempts = [
        json!({"type": "act", "agent": agent, "act": "send", "req": 1}),
        json!({"type": "act", "agent": agent, "act": "follow_up", "text": "x", "req": 2}),
        json!({"type": "act", "agent": agent, "act": "start", "req": 3}),
        json!({"type": "act", "agent": agent, "act": "confirm", "req": 4}),
        json!({"type": "read", "agent": agent, "what": "wording", "req": 5}),
        json!({"type": "start", "harness": "sh", "spec": "/bin/sh", "req": 6}),
        json!({"type": "agent.start", "harness": "sh", "req": 7}),
        json!({"type": "close", "agent": agent, "req": 8}),
        json!({"type": "stage", "agent": agent, "text": "rm -rf", "req": 9}),
        json!({"type": "setup", "req": 10}),
        json!({"type": "turbo", "on": true, "req": 11}),
        json!({"type": "shutdown", "req": 12}),
        json!({"type": "confirm", "unit": "ask_1", "req": 13}),
        // A resume names a session's id, never "the latest" (remote.md §6).
        json!({"type": "start", "project": "work", "harness": "sh", "resume": true, "req": 14}),
    ];
    for (n, attempt) in attempts.iter().enumerate() {
        d.send(attempt.clone());
        let answer = d.answer(n as i64 + 1);
        assert_eq!(answer["type"], "error", "{attempt}");
        assert!(
            answer["code"] == "not_allowed" || answer["code"] == "bad_request",
            "{attempt}: {answer}"
        );
    }
    // The daemon is as it was: one agent, still running, and nothing added.
    d.send(json!({"type": "ping", "t": 7}));
    assert_eq!(d.next_of("pong")["t"], 7);
    let _ = shell.app.views(Duration::from_millis(300));
    let (mut fresh, welcome) = h.allowed("d_2");
    let _ = &mut fresh;
    assert_eq!(welcome["agents"].as_array().map(Vec::len), Some(1), "no agent started or closed");
    assert_eq!(welcome["agents"][0]["turn"], "ready", "still running");
}

#[test]
fn the_tree_comes_in_welcome_and_again_when_an_agent_ends() {
    let mut h = Harness::with("tree", with_agent);
    let _app = h.session("work");
    let (mut first, _) = h.allowed("d_1");
    first.agents(1);
    // Once the project is open, a device is welcomed with its tree.
    let (mut d, welcome) = h.allowed("d_2");
    let agent = welcome["agents"][0]["agent"].clone();
    let tree = &welcome["tree"];
    assert_eq!(tree.as_array().map(Vec::len), Some(1), "{tree}");
    assert_eq!(tree[0]["project"], "work");
    assert!(tree[0].get("setup").is_some(), "whether RingFrame is set up here: {tree}");
    assert!(tree[0].get("harnesses").is_none(), "no harness rows");

    // Its session is a row, its agent the session's.
    let row_of = |tree: &Value| tree[0]["agents"]["rows"][0].clone();
    let mut tree = welcome["tree"].clone();
    while row_of(&tree)["session"] != json!("work") {
        tree = d.next_of("tree")["tree"].clone();
    }
    let row = row_of(&tree);
    assert_eq!(
        (row["state"].clone(), row["agent"].clone()),
        (json!("running"), agent.clone()),
        "{tree}"
    );

    // The tree comes again as it ends, in either order with the answer.
    d.send(json!({"type": "session", "agent": agent, "verb": {"verb": "end"}, "req": 1}));
    let (mut answered, mut ended) = (false, Value::Null);
    while !answered || ended.is_null() {
        let m = d.next();
        if m["req"] == 1 {
            assert_eq!(m["type"], "ok", "{m}");
            answered = true;
        } else if m["type"] == "tree" && row_of(&m["tree"])["state"] == "ended" {
            ended = m;
        }
    }
    let a = &ended["tree"][0]["agents"];
    assert_eq!((a["running"].clone(), a["ended"].clone()), (json!(0), json!(1)), "{ended}");
}

#[test]
fn a_device_starts_only_a_harness_the_machine_offers() {
    let mut h = Harness::with("start", with_agent);
    let _app = h.session("work");
    let (mut first, _) = h.allowed("d_1");
    first.agents(1);
    let (mut d, welcome) = h.allowed("d_2");
    // No harness file here is set up for RingFrame, so none can be started.
    assert_eq!(welcome["harnesses"], json!([]), "{welcome}");
    for (n, (start, code)) in [
        (json!({"type": "start", "project": "work", "harness": "sh", "req": 1}), "no_harness"),
        (json!({"type": "start", "project": "elsewhere", "harness": "sh", "req": 2}), "no_project"),
        (json!({"type": "start", "harness": "sh", "req": 3}), "bad_request"),
    ]
    .into_iter()
    .enumerate()
    {
        d.send(start.clone());
        let answer = d.answer(n as i64 + 1);
        assert_eq!(
            (answer["type"].clone(), answer["code"].clone()),
            (json!("error"), json!(code)),
            "{start}"
        );
    }
}

#[test]
fn every_req_gets_ok_or_error() {
    let mut h = Harness::with("reqs", with_agent);
    let _app = h.session("work");
    let (mut d, _) = h.allowed("d_1");
    let agent = d.agents(1)[0]["agent"].as_str().unwrap().to_string();
    let requests = [
        (json!({"type": "weave", "project": "work", "verb": {"verb": "none"}, "req": 1}), "error"),
        (json!({"type": "session", "agent": agent, "req": 2}), "error"),
        (json!({"type": "text", "agent": "000000000000-9", "text": "x", "req": 3}), "error"),
        (json!({"type": "text", "agent": agent, "text": "echo hi", "req": 4}), "ok"),
        (json!({"type": "text", "agent": agent, "text": "", "req": 5}), "error"),
        (json!({"type": "act", "agent": agent, "act": "eval", "req": 6}), "error"),
        (json!({"type": "act", "agent": agent, "act": "ask", "req": 7}), "error"),
        (json!({"type": "resolve", "pending": "pnd_404", "yes": false, "req": 8}), "error"),
        (json!({"type": "read", "project": "work", "what": "past", "req": 9}), "ok"),
        (json!({"type": "read", "agent": agent, "what": "eval", "req": 10}), "error"),
        (json!({"type": "nonsense", "req": 11}), "error"),
        (json!({"type": "read", "what": "detail", "unit": "ask_404", "req": 12}), "error"),
        (json!({"type": "read", "what": "eval_view", "req": 13}), "error"),
        (json!({"type": "read", "what": "sessions", "project": "work", "q": "x", "req": 14}), "ok"),
        (json!({"type": "read", "what": "commits", "project": "work", "req": 15}), "error"),
        (
            json!({"type": "read", "what": "session", "project": "work", "session": "s_9", "req": 16}),
            "error",
        ),
        (
            json!({"type": "read", "what": "eval", "project": "work", "eval": "evl_9", "req": 17}),
            "error",
        ),
        (
            json!({"type": "read", "what": "seal", "project": "work", "seal": "sel_9", "req": 18}),
            "error",
        ),
        (
            json!({"type": "start", "project": "work", "harness": "sh", "resume": "s_9", "req": 19}),
            "error",
        ),
        (json!({"type": "act", "act": "eval", "project": "nowhere", "req": 20}), "error"),
    ];
    for (n, (request, want)) in requests.iter().enumerate() {
        d.send(request.clone());
        let answer = d.answer(n as i64 + 1);
        assert_eq!(answer["type"], *want, "{request}: {answer}");
    }
    // Exactly one answer each: nothing more for any of them.
    d.send(json!({"type": "ping", "t": 1}));
    loop {
        let m = d.next();
        assert!(m["type"] != "ok" && m["type"] != "error", "a second answer: {m}");
        if m["type"] == "pong" {
            break;
        }
    }
    // Without a req, a message the protocol does not allow ends the socket.
    d.send(json!({"type": "nonsense"}));
    assert!(d.closed_within(Duration::from_secs(1)));
}

/// With no project open, a device's Settings go through the machine's own
/// link: its settings read and changed, every device told, each harness Weft
/// has a file for listed, and RingFrame asked.
#[test]
fn a_device_s_settings_need_no_project_open() {
    let mut h = Harness::with("bare-settings", |dir| {
        std::fs::create_dir_all(dir.join("harnesses")).unwrap();
        let grok = weft_core::harness::fixture::text("grok");
        std::fs::write(dir.join("harnesses/grok.toml"), grok).unwrap();
    });
    let (mut d, _) = h.allowed("d_1");
    let (mut other, _) = h.allowed("d_2");
    d.send(json!({"type": "settings", "req": 1}));
    let got = d.answer(1);
    assert_eq!(got["type"], "ok", "{got}");
    assert_eq!(got["settings"]["effective"]["turbo"], false);
    d.send(json!({"type": "set", "scope": "machine", "key": ["turbo"],
                  "value": true, "req": 2}));
    assert_eq!(d.answer(2)["settings"]["effective"]["turbo"], true);
    let told = other.next_of("settings");
    assert_eq!(told["settings"]["machine"]["turbo"], json!(true));
    // A device that still speaks of a project's own settings changes none.
    for (req, scope, code) in [
        (30, json!("project"), "scope"),
        (31, Value::Null, "scope"),
        (32, json!("machine"), "not_allowed"),
    ] {
        let key = if req == 32 { json!(["projects", "/p", "turbo"]) } else { json!(["turbo"]) };
        d.send(json!({"type": "set", "project": "", "scope": scope, "key": key, "value": false,
                      "req": req}));
        assert_eq!(d.answer(req)["code"], code);
    }
    d.send(json!({"type": "settings", "req": 33}));
    let kept = d.answer(33)["settings"]["machine"].clone();
    assert_eq!((&kept["turbo"], &kept["projects"]), (&json!(true), &Value::Null));
    d.send(json!({"type": "retire", "req": 34}));
    assert_eq!(d.answer(34)["settings"]["retired"], json!([]));
    d.send(json!({"type": "settings", "what": "harnesses", "req": 4}));
    let listed = d.answer(4);
    let names: Vec<&str> = listed["settings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|h| h["harness"].as_str())
        .collect();
    assert_eq!(names, ["grok"], "{listed}");
    d.send(json!({"type": "settings", "what": "rules", "req": 20}));
    assert_eq!(d.answer(20)["type"], "ok");
}

/// The machine's settings, read and changed from a device: every device is
/// told what changed, Turbo included.
#[test]
fn a_device_reads_and_changes_the_machine_s_settings() {
    let mut h = Harness::with("settings", |dir| {
        std::fs::create_dir_all(dir.join("harnesses")).unwrap();
        let grok = weft_core::harness::fixture::text("grok");
        std::fs::write(dir.join("harnesses/grok.toml"), grok).unwrap();
        with_agent(dir);
    });
    let _app = h.session("work");
    let (mut d, _) = h.allowed("d_1");
    d.agents(1);
    let (mut other, _) = h.allowed("d_2");
    other.agents(1);
    d.send(json!({"type": "settings", "req": 1}));
    let got = d.answer(1);
    assert_eq!(got["type"], "ok", "{got}");
    assert_eq!(got["settings"]["effective"]["turbo"], false);
    let set = json!({"type": "set", "scope": "machine", "key": ["turbo"],
                     "value": true, "req": 2});
    d.send(set);
    let changed = d.answer(2);
    assert_eq!(changed["settings"]["effective"]["turbo"], true, "{changed}");
    let told = other.next_of("settings");
    assert_eq!(told["settings"]["machine"]["turbo"], true);
    d.send(json!({"type": "set", "scope": "machine", "key": ["turbo"],
                  "value": "yes", "req": 3}));
    assert_eq!(d.answer(3)["type"], "error", "what Weft would not read is refused");
    // RingFrame's rules reach the daemon too, which asks RingFrame.
    d.send(json!({"type": "settings", "what": "rules", "req": 20}));
    assert_eq!(d.answer(20)["type"], "ok");
    // Every harness this Weft supports, each with how it stands as the
    // machine last said it: answered by the remote from what it holds.
    d.send(json!({"type": "settings", "what": "harnesses", "req": 30}));
    let listed = d.answer(30);
    let rows = listed["settings"].as_array().unwrap();
    let grok = rows.iter().find(|r| r["harness"] == "grok").unwrap();
    assert_eq!(
        (&grok["harness"], &grok["title"]),
        (&json!("grok"), &json!("Grok Build")),
        "{listed}"
    );
    for field in ["verified", "not_ready", "state"] {
        assert!(grok[field].is_string(), "{field}: {grok}");
    }
    // Which program runs, for a harness or the tunnel, is set on the machine
    // only: a device naming one is refused before the daemon hears it.
    for (n, key) in
        [json!(["harnesses", "codex", "program"]), json!(["remote", "program"]), json!(["remote"])]
            .into_iter()
            .enumerate()
    {
        let req = 10 + n as i64;
        d.send(json!({"type": "set", "scope": "machine", "key": key,
                      "value": "/tmp/anything", "req": req}));
        let answer = d.answer(req);
        assert_eq!(answer["code"], "not_allowed", "{key}: {answer}");
    }
}

/// A job in a project, as weftd sends it: one step, its count, how it ended.
fn job(kind: &str, state: weft_proto::StepState, done: u64, end: Option<&str>) -> weft_proto::Job {
    weft_proto::Job {
        id: "job_1".into(),
        kind: kind.into(),
        on: weft_proto::JobOn { work: Some("session:a".into()), ..Default::default() },
        call: None,
        steps: vec![weft_proto::JobStep {
            key: "step.reading_change".into(),
            args: Default::default(),
            state,
            ms: Some(500),
            done: Some(done),
            total: Some(100),
            unit: Some("files".into()),
        }],
        share: None,
        age_ms: 500,
        end: end.map(|why| weft_proto::JobEnd { ok: false, why: Some(why.into()) }),
    }
}

/// An app can take long to say what is left of a plan: a device that read the
/// list before is told it then, and nothing when nothing moved.
#[test]
fn a_device_is_told_when_how_an_app_stands_moves() {
    use weft_proto::Event;
    let mut h = Harness::proxied("apps");
    let _app = h.session("work");
    let (mut d, _) = h.allowed("d_1");
    d.agents(1);
    let app = "app";
    let view = |used: u8| {
        json!({"rows": [{"name": app, "title": app, "program": app,
            "state": {"ready": {"version": null}},
            "limits": [{"plan": "Free", "percent": used}]}]})
    };
    for used in [3, 3, 4] {
        h.said.event(Event::Setup { view: view(used) });
    }
    for used in [3, 4] {
        let told = d.next_of("apps");
        let limits = &told["apps"][0]["limits"];
        assert_eq!(*limits, json!([{"plan": "Free", "percent": used}]), "{told}");
    }
}

#[test]
fn a_device_is_told_each_job_and_the_jobs_there_when_it_connects() {
    use weft_proto::{Event, StepState};
    let mut h = Harness::proxied("jobs");
    let _app = h.session("work");
    let (mut d, _) = h.allowed("d_1");
    d.agents(1);

    h.said.event(Event::Progress { job: job("seal", StepState::Now, 1, None) });
    let told = d.next_of("progress");
    assert_eq!(
        (told["project"].clone(), told["job"]["id"].clone()),
        (json!("work"), json!("job_1"))
    );
    assert!(told.get("req").is_none(), "no device asked for it: {told}");

    // A device that connects while it runs is told it right after its welcome.
    let (mut late, _) = h.allowed("d_2");
    let jobs = late.next_of("jobs");
    assert_eq!(
        (jobs["project"].clone(), jobs["jobs"][0]["id"].clone()),
        (json!("work"), json!("job_1"))
    );

    // Counts within a second are held back; a step change is not.
    h.said.event(Event::Progress { job: job("seal", StepState::Now, 2, None) });
    h.said.event(Event::Progress { job: job("seal", StepState::Done, 100, None) });
    let next = d.next_of("progress");
    assert_eq!(next["job"]["steps"][0]["state"], "done", "the count was held back: {next}");
}

#[test]
fn the_device_that_asked_is_told_its_job_and_an_eval_that_could_not_open_is_kept() {
    use weft_proto::{Event, StepState};
    let mut h = Harness::proxied("refused");
    let _app = h.session("work");
    let (mut asking, _) = h.allowed("d_1");
    asking.agents(1);
    let (mut other, _) = h.allowed("d_2");
    other.agents(1);
    // The opening's job ends failed, then RingFrame's refusal, as
    // weftd does; the job carries the call it began with.
    let mut failed = job("eval_open", StepState::Failed, 3, Some("git exited 128"));
    failed.call = Some(common::Said::THIS_CALL);
    h.said.refuse(
        "eval.open",
        vec![Event::Progress { job: failed }],
        "refused",
        "RingFrame could not read the change",
    );
    let open = |req: i64| json!({"type": "eval", "project": "work", "unit": "session:a", "request": "r", "req": req});
    asking.send(open(1));
    let own = asking.next_of("progress");
    assert_eq!((own["req"].clone(), own["job"]["end"]["ok"].clone()), (json!(1), json!(false)));
    assert!(own["job"].get("call").is_none(), "the daemon's call is not the device's");
    assert_eq!(asking.answer(1)["code"], "refused");
    let theirs = other.next_of("progress");
    assert!(theirs.get("req").is_none(), "{theirs}");
    assert_eq!(theirs["job"]["end"]["why"], "git exited 128");

    // The asking phone went to the background and came back: its welcome is
    // followed by the Eval that could not open, kept until acted on again.
    let token = asking.token.clone();
    drop(asking);
    std::thread::sleep(Duration::from_millis(1100));
    let (mut back, _) = h.again("d_1", &token);
    let kept = back.next_of("jobs");
    assert_eq!(kept["jobs"][0]["end"]["why"], "git exited 128", "{kept}");
    back.send(open(2));
    let cleared = other.next_of("jobs");
    assert_eq!(cleared["jobs"], json!([]), "{cleared}");
}

/// A device takes a line that skips files through the daemon, which writes
/// only one it offered.
#[test]
fn a_device_takes_only_a_line_that_was_offered() {
    let mut h = Harness::proxied("skip");
    let _app = h.session("work");
    let (mut d, _) = h.allowed("d_1");
    // Told once the project is open here.
    d.next_of("weaves");
    d.send(json!({"type": "skip_add", "project": "work", "file": ".gitignore",
                  "line": "/src/", "req": 1}));
    assert_eq!(d.answer(1)["code"], "not_proposed");
    d.send(json!({"type": "skip_add", "project": "work", "file": ".gitignore", "req": 2}));
    assert_eq!(d.answer(2)["code"], "bad_request");
}

/// A project whose ledger holds one Ask, the Eval that judged it and the Seal
/// that accepted it, `sel_1`.
fn sealed(project: &std::path::Path) {
    let rf = project.join(".fab7/rf");
    std::fs::create_dir_all(&rf).unwrap();
    let events = [
        json!({"type": "ask.compiled", "id": "ask_1", "time": "2026-10-08T09:00:00Z",
               "data": {"title": "build number", "delivery_mode": "native_dispatch",
                        "host": {"name": "sh"}}}),
        json!({"type": "eval.opened", "id": "evl_1", "time": "2026-10-08T10:00:00Z",
               "data": {"basis": {"asks": ["ask_1"]}}}),
        json!({"type": "eval.completed", "id": "evl_1", "time": "2026-10-08T10:05:00Z",
               "data": {"basis": {"asks": ["ask_1"]}, "report": {"faults": 0}}}),
        json!({"type": "seal.created", "id": "sel_1", "time": "2026-10-08T10:06:00Z",
               "actor": {"kind": "human", "id": "local-user"},
               "links": [{"rel": "seals", "id": "ask_1"}, {"rel": "seals", "id": "evl_1"}],
               "data": {"basis": {"asks": ["ask_1"]}, "disposition": "accepted"}}),
    ];
    let lines: String = events.iter().map(|e| format!("{e}\n")).collect();
    std::fs::write(rf.join("ledger.jsonl"), lines).unwrap();
}

/// A Seal's Details come at once, from what weft remote holds, with nothing
/// said yet of its receipt; whether the receipt holds is its own read, which
/// the daemon answers once RingFrame has checked it. Its count reaches the
/// device that asked, and a check that failed carries RingFrame's reason.
#[test]
fn a_seals_facts_come_at_once_and_a_failed_receipt_check_says_why() {
    use weft_proto::{Event, StepState};
    let mut h = Harness::proxied("receipt");
    sealed(&h.dir.join("work"));
    let _app = h.session("work");
    let (mut d, _) = h.allowed("d_1");
    d.agents(1);
    // The daemon's next read is not heard: RingFrame's count, then its refusal.
    let mut check = job("seal_check", StepState::Now, 40, None);
    check.on = weft_proto::JobOn { seal: Some("sel_1".into()), ..Default::default() };
    check.call = Some(common::Said::THIS_CALL);
    let why = "RingFrame could not read the Seal's record (seals/sel_1.json is missing)";
    h.said.refuse("read", vec![Event::Progress { job: check }], "refused", why);

    d.send(json!({"type": "read", "what": "seal", "project": "work", "seal": "sel_1", "req": 1}));
    let facts = d.answer(1);
    assert_eq!(facts["type"], "ok", "{facts}");
    let seal = &facts["seal"];
    assert_eq!(
        (seal["n"].clone(), seal["decision"].clone(), seal["eval"]["eval"].clone()),
        (json!(1), json!("accepted"), json!("evl_1"))
    );
    assert_eq!((seal["receipt"].clone(), seal["holds"].clone()), (json!("sel_1"), Value::Null));
    assert_eq!(
        (seal["total"].clone(), seal["asks"][0]["unit"].clone()),
        (json!(1), json!("ask_1"))
    );

    d.send(
        json!({"type": "read", "what": "receipt", "project": "work", "seal": "sel_1", "req": 2}),
    );
    let told = d.next_of("progress");
    assert_eq!(
        (told["req"].clone(), told["job"]["kind"].clone(), told["job"]["on"]["seal"].clone()),
        (json!(2), json!("seal_check"), json!("sel_1")),
        "{told}"
    );
    let failed = d.answer(2);
    assert_eq!(
        (failed["type"].clone(), failed["code"].clone(), failed["message"].clone()),
        (json!("error"), json!("refused"), json!(why))
    );

    // Through to the daemon: RingFrame checks it, and finds no receipt on disk.
    d.send(
        json!({"type": "read", "what": "receipt", "project": "work", "seal": "sel_1", "req": 3}),
    );
    let checked = d.answer(3);
    assert_eq!(
        checked["receipt"],
        json!({"receipt": "sel_1", "holds": false, "broken": ["the receipt is not on disk"]}),
        "{checked}"
    );

    // A Seal that is not here is refused before anything is checked.
    d.send(
        json!({"type": "read", "what": "receipt", "project": "work", "seal": "sel_9", "req": 4}),
    );
    assert_eq!(d.answer(4)["code"], "no_seal");
}

/// A notification one device puts away goes on every other, on the machine's
/// own window too, and stays away for whoever connects next.
#[test]
fn a_notification_put_away_on_a_device_is_away_everywhere() {
    let mut h = Harness::start("put-away");
    let (mut phone, welcome) = h.allowed("d_1");
    assert!(welcome["notices"]["before"].as_i64().unwrap() > 0, "what came before is no news");
    let (mut other, _) = h.allowed("d_2");
    let at = welcome["notices"]["before"].as_i64().unwrap() + 1;
    phone.send(json!({"type": "act", "act": "put_away", "notices": [["eval evl_1", at]]}));
    for d in [&mut phone, &mut other] {
        assert_eq!(d.next_of("notices")["away"]["ids"], json!({"eval evl_1": at}));
    }
    let window = h.app.ask(weft_proto::Call::Hello {
        client: "weft-desktop/test".into(),
        protocol: weft_proto::PROTOCOL,
    });
    assert_eq!(window["notices"]["ids"], json!({"eval evl_1": at}));
    let (_, welcome) = h.allowed("d_3");
    assert_eq!(welcome["notices"]["ids"], json!({"eval evl_1": at}));

    phone.send(json!({"type": "act", "act": "put_away", "notices": "all", "req": 5}));
    assert_eq!(phone.answer(5)["code"], "bad_request");
}

/// Two open projects whose folders have one name have two here: what is done
/// in the second goes to the second.
#[test]
fn projects_of_one_name_are_told_apart() {
    let mut h = Harness::with("one-name", with_agent);
    let _one = h.session("client-a/web");
    let _two = h.session("client-b/web");
    let (mut d, welcome) = h.allowed("d_1");
    let named = |tree: &Value| -> Vec<String> {
        let all = tree.as_array().into_iter().flatten();
        all.map(|p| p["project"].as_str().unwrap().to_string()).collect()
    };
    let mut names = named(&welcome["tree"]);
    while names.len() < 2 {
        names = named(&d.next_of("tree")["tree"]);
    }
    assert_eq!(names, ["web", "web (client-b)"]);
}
