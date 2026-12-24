//! A device and a project's weaves: each one's view reaches it, and it acts
//! on them with the person's verbs and card answers, as the desktop does.

mod common;

use common::{Harness, with_agent};
use serde_json::{Value, json};

const TEAM_MD: &str = "---\nname: demo\ndoes: Replies on its own\n---\nReply when asked.\n";
const AGENT_MD: &str = "---\nname: agent\ndoes: Replies\nexecution:\n  harness: fake\n\
                        output:\n  expect: OK\n---\nAnswer in one word.\n";

/// A team of one agent in project `work`, on a harness whose program is not
/// on this machine: nothing here starts it.
fn with_weave(name: &str) -> Harness {
    let h = Harness::with(name, |dir| {
        std::fs::create_dir_all(dir.join("harnesses")).unwrap();
        let file = weft_core::harness::fixture::text("claude-code")
            .replace("program = \"claude\"", "program = \"/nonexistent/weft-test-harness\"");
        std::fs::write(dir.join("harnesses/fake.toml"), file).unwrap();
        for template in ["software-delivery", "research"] {
            std::fs::create_dir_all(dir.join("weaves").join(template)).unwrap();
        }
        with_agent(dir);
    });
    let weave = h.dir.join("work/.fab7/weaves/demo");
    std::fs::create_dir_all(weave.join("agents")).unwrap();
    std::fs::write(weave.join("team.md"), TEAM_MD).unwrap();
    std::fs::write(weave.join("agents/agent.md"), AGENT_MD).unwrap();
    h
}

fn hash_of<'a>(weave: &'a Value, file: &str) -> &'a Value {
    let files = weave["files"].as_array().unwrap();
    &files.iter().find(|f| f["file"] == file).unwrap_or_else(|| panic!("{weave}"))["hash"]
}

#[test]
fn a_weave_and_the_templates_reach_a_device_and_the_persons_save_goes_through() {
    let mut h = with_weave("weave");
    let _app = h.session("work");
    let (mut d, _) = h.allowed("d_1");
    let told = loop {
        let m = d.next_of("weaves");
        if m["project"] == "work" && m["weaves"].as_array().is_some_and(|w| !w.is_empty()) {
            break m;
        }
    };
    assert_eq!(told["templates"], json!(["research", "software-delivery"]), "{told}");
    let weave = &told["weaves"][0];
    assert_eq!((&weave["weave"], &weave["running"]), (&json!("demo"), &json!(false)), "{told}");
    assert_eq!(weave["agents"][0]["output"]["expect"], "OK");
    let base = hash_of(weave, "team.md").clone();

    let mine = TEAM_MD.replace("Replies on its own", "Replies when asked");
    let save = |req: i64, base: &Value| {
        json!({"type": "weave", "req": req, "project": "work",
               "verb": {"verb": "save", "name": "demo", "file": "team.md", "text": mine,
                        "base": base}})
    };
    d.send(save(1, &base));
    // Its answer, and every device told of the weave as it is now, in
    // either order.
    let (mut saved, mut changed) = (Value::Null, Value::Null);
    while saved.is_null() || changed.is_null() {
        let m = d.next();
        if m["req"] == 1 {
            saved = m;
        } else if m["type"] == "weave" && m["weave"]["team"]["does"] == "Replies when asked" {
            changed = m;
        }
    }
    assert_eq!(
        (&saved["type"], &saved["answer"]["saved"]),
        (&json!("ok"), &json!(true)),
        "{saved}"
    );
    assert_eq!(changed["project"], "work");
    assert_eq!(hash_of(&changed["weave"], "team.md"), &saved["answer"]["hash"]);
    let on_disk = std::fs::read_to_string(h.dir.join("work/.fab7/weaves/demo/team.md")).unwrap();
    assert_eq!(on_disk, mine);

    // Over the text first read: stale, with the text as it is now.
    d.send(save(2, &base));
    let stale = d.answer(2);
    assert_eq!(stale["answer"]["refused"], "stale", "{stale}");
    assert_eq!(stale["answer"]["text"], json!(mine));

    // A card's answer goes to weftd as the desktop's does; a lead's verb is
    // never a device's.
    d.send(json!({"type": "act", "req": 3, "project": "work", "act": "weave.dismiss",
                  "id": "demo/c-1"}));
    assert_eq!(d.answer(3)["code"], "gone");
    d.send(json!({"type": "act", "req": 6, "project": "work", "act": "weave.dismiss_all",
                  "id": "demo"}));
    assert_eq!(d.answer(6)["type"], "ok", "Dismiss all goes too");
    d.send(json!({"type": "act", "req": 7, "project": "work", "act": "weave.resume",
                  "id": "demo"}));
    assert_eq!(d.answer(7)["code"], "gone", "Resume goes too: this team is not held");
    d.send(json!({"type": "act", "req": 4, "project": "work", "act": "weave.anything",
                  "id": "demo/c-1"}));
    assert_eq!(d.answer(4)["code"], "not_allowed");
    d.send(json!({"type": "weave", "req": 5, "project": "work",
                  "verb": {"verb": "ask", "agent": "agent", "text": "go"}}));
    assert_eq!(d.answer(5)["code"], "not_allowed");
}

/// An act the connection dropped under is asked after on the next one: it is
/// answered as it was, done once, and one never heard of is said so.
#[test]
fn an_act_is_done_once_and_asked_after_on_another_connection() {
    let mut h = with_weave("became");
    let _app = h.session("work");
    let (mut d, _) = h.allowed("d_1");
    let token = d.token.clone();
    d.next_of("weaves");
    let settings = |req: i64, auto_eval: bool| {
        json!({"type": "weave", "req": req, "act_id": "a1", "project": "work",
               "verb": {"verb": "settings", "name": "demo", "auto_eval": auto_eval}})
    };
    d.send(settings(1, true));
    let first = d.answer(1);
    assert_eq!(first["type"], "ok", "{first}");
    d.send(settings(2, false));
    assert_eq!(d.answer(2)["answer"], first["answer"], "the same id is not done again");
    drop(d);

    let (mut d, _) = h.again("d_1", &token);
    d.send(json!({"type": "became", "of": "weave", "req": 3, "act_id": "a1", "project": "work"}));
    assert_eq!(d.answer(3)["answer"], first["answer"]);
    d.send(json!({"type": "became", "of": "weave", "req": 4, "act_id": "a2", "project": "work"}));
    assert_eq!(d.answer(4)["code"], "unknown_act_id");
    // So is a start in a project that is not open now.
    d.send(json!({"type": "became", "of": "start", "req": 5, "act_id": "a3", "project": "shut"}));
    assert_eq!(d.answer(5)["code"], "unknown_act_id");
}
