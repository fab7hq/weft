//! An agent with no terminal, from a device: its session comes
//! whole as it stands and again each time it changes, and the person's
//! message, answer and end go to it.

mod common;

use common::{Device, Harness, with_agent};
use serde_json::{Value, json};

/// The next `session` message `pick` takes.
fn told(d: &mut Device, pick: impl Fn(&Value) -> bool) -> Value {
    loop {
        let m = d.next_of("session");
        if pick(&m["session"]) {
            return m;
        }
    }
}

#[test]
fn a_device_talks_to_an_agent_and_answers_what_it_asks() {
    let mut h = Harness::with("session", with_agent);
    let _app = h.session("work");
    let (mut d, _) = h.allowed("d_1");
    let agent = d.agents(1)[0]["agent"].clone();
    d.send(json!({"type": "session", "agent": agent, "verb": {"verb": "resume"}, "req": 1}));
    d.answer(1);

    d.send(json!({"type": "text", "agent": agent, "text": "ask me first", "req": 2}));
    assert_eq!(d.answer(2)["type"], "ok");
    let asks = told(&mut d, |s| s["asks"][0].is_object());
    assert_eq!(asks["agent"], agent);
    assert_eq!(asks["session"]["asks"][0]["command"], "rm it");
    assert_eq!(asks["stands"], json!({"mark": "needs", "said": "asks permission"}));
    assert_eq!(d.agents(1)[0]["turn"], "waiting");

    // Another device that connects now is welcomed with it as it stands.
    let (_, welcome) = h.allowed("d_2");
    let held = &welcome["sessions"][0];
    assert_eq!((&held["agent"], &held["session"]["asks"]), (&agent, &asks["session"]["asks"]));

    let ask = asks["session"]["asks"][0]["id"].clone();
    let answer = json!({"verb": "answer", "ask": ask, "allow": true, "picked": []});
    d.send(json!({"type": "session", "agent": agent, "verb": answer, "req": 3}));
    assert_eq!(d.answer(3)["type"], "ok");
    let done = told(&mut d, |s| s["turn"] == false && s["asks"] == json!([]));
    assert_eq!(done["stands"]["mark"], "idle");

    d.send(json!({"type": "session", "agent": agent, "verb": {"verb": "end"}, "req": 4}));
    assert_eq!(d.answer(4)["type"], "ok");
    told(&mut d, |s| s["runs"] == "ended" || s["runs"] == "closed");
}

/// Its app's own terminal is for the machine: no device opens it or types
/// into it, and none is sent what it shows.
#[test]
fn no_device_reaches_an_agents_terminal() {
    let mut h = Harness::with("session-terminal", with_agent);
    let _app = h.session("work");
    let (mut d, _) = h.allowed("d_1");
    let agent = d.agents(1)[0]["agent"].clone();
    let terminal = json!({"verb": "terminal", "rows": 24, "cols": 80});
    let attempts = [
        (json!({"type": "session", "agent": agent, "verb": terminal, "req": 1}), "not_allowed"),
        (
            json!({"type": "session", "agent": agent, "verb": {"verb": "back"}, "req": 2}),
            "not_allowed",
        ),
        (
            json!({"type": "session", "agent": agent, "verb": {"verb": "sudo"}, "req": 3}),
            "bad_request",
        ),
        (json!({"type": "keys", "agent": agent, "bytes": "MQ==", "req": 4}), "bad_request"),
        (json!({"type": "watch", "agent": agent, "req": 5}), "bad_request"),
        (json!({"type": "read", "what": "history", "agent": agent, "req": 6}), "not_allowed"),
    ];
    for (n, (attempt, code)) in attempts.iter().enumerate() {
        d.send(attempt.clone());
        assert_eq!(d.answer(n as i64 + 1)["code"], *code, "{attempt}");
    }
}

/// A file added to a message on a device: its place, its bytes over HTTP, and
/// the message that names it. A message names no other file of the machine.
#[test]
fn a_file_of_a_devices_goes_with_its_message() {
    let mut h = Harness::with("session-added", with_agent);
    let _app = h.session("work");
    let (mut d, _) = h.allowed("d_1");
    let agent = d.agents(1)[0]["agent"].clone();
    d.send(json!({"type": "session", "agent": agent, "verb": {"verb": "resume"}, "req": 1}));
    d.answer(1);

    let place = |size: u64, req: i64| json!({"type": "place", "agent": agent, "name": "../a log.txt", "size": size, "req": req});
    d.send(place(50 * 1024 * 1024 + 1, 2));
    assert_eq!(d.answer(2)["code"], "too_big");
    d.send(place(5, 3));
    let place = d.answer(3)["place"].clone();
    let (url, file) = (place["url"].as_str().unwrap(), place["file"].as_str().unwrap());
    assert!(url.starts_with("/u/") && file.ends_with("/a log.txt"), "{place}");

    let say = |file: &str, req: i64| json!({"type": "text", "agent": agent, "text": "hello", "files": [file], "req": req});
    d.send(say(file, 4));
    assert_eq!(d.answer(4)["code"], "no_file", "it has not arrived");
    assert_eq!(put(h.port, url, "wor"), 400, "cut off");
    assert_eq!(put(h.port, url, "words"), 204);
    assert_eq!(std::fs::read_to_string(file).unwrap(), "words");
    d.send(say(file, 5));
    assert_eq!(d.answer(5)["type"], "ok");

    let other = h.dir.join("work/secret.txt");
    std::fs::write(&other, "x").unwrap();
    let around = format!("{file}/../../../../work/secret.txt");
    let verb = json!({"verb": "prompt", "text": "hello", "files": [other]});
    d.send(say(other.to_str().unwrap(), 6));
    assert_eq!(d.answer(6)["code"], "no_file");
    d.send(say(&around, 7));
    assert_eq!(d.answer(7)["code"], "no_file");
    d.send(json!({"type": "session", "agent": agent, "verb": verb, "req": 8}));
    assert_eq!(d.answer(8)["code"], "no_file");
}

/// A device is told what a message may ask for, and one it holds for an agent
/// that is ready goes at once.
#[test]
fn a_device_may_hold_a_message() {
    let mut h = Harness::with("session-held", with_agent);
    let _app = h.session("work");
    let (mut d, _) = h.allowed("d_1");
    let agent = d.agents(1)[0]["agent"].clone();
    d.send(json!({"type": "session", "agent": agent, "verb": {"verb": "resume"}, "req": 1}));
    d.answer(1);
    d.send(json!({"type": "text", "agent": agent, "text": "hello", "hold": true, "req": 2}));
    assert_eq!(d.answer(2)["type"], "ok");
}

/// The bytes sent to a place, which was told of five; what it answers.
fn put(port: u16, path: &str, bytes: &str) -> u16 {
    use std::io::{Read, Write};
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(s, "PUT {path} HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\n{bytes}").unwrap();
    s.shutdown(std::net::Shutdown::Write).unwrap();
    let mut answer = String::new();
    s.read_to_string(&mut answer).unwrap();
    answer.split(' ').nth(1).unwrap().parse().unwrap()
}

/// `+` in the message field: the names of the project's files that match,
/// the best first, and nothing of what is in them.
#[test]
fn a_device_lists_the_files_of_a_project_by_name() {
    let mut h = Harness::with("session-files", with_agent);
    let _app = h.session("work");
    let work = h.dir.join("work");
    std::fs::create_dir_all(work.join("src")).unwrap();
    std::fs::write(work.join("src/login.rs"), "fn secret() {}").unwrap();
    std::fs::write(work.join("notes.md"), "x").unwrap();
    let (mut d, _) = h.allowed("d_1");
    let agent = d.agents(1)[0]["agent"].clone();
    d.send(json!({"type": "read", "what": "files", "agent": agent, "q": "log", "req": 1}));
    let said = d.answer(1);
    assert_eq!(said["files"], json!(["src/login.rs"]), "{said}");
    d.send(json!({"type": "read", "what": "files", "agent": "nobody-1", "q": "", "req": 2}));
    assert_eq!(d.answer(2)["code"], "no_agent");
}

/// An Eval of the session is opened by what it is of, and acted on by its id.
#[test]
fn an_eval_is_opened_by_its_work_and_acted_on_by_its_id() {
    let mut h = Harness::with("session-eval", with_agent);
    let _app = h.session("work");
    let (mut d, _) = h.allowed("d_1");
    let agent = d.agents(1)[0]["agent"].clone();
    d.send(json!({"type": "read", "what": "review", "agent": agent, "req": 1}));
    assert_eq!(d.answer(1)["type"], "ok");
    let open = |unit: &str, n: i64| json!({"type": "eval", "project": "work", "unit": unit, "request": "r1", "req": n});
    // weftd's own word: there is no such session.
    d.send(open("session:nothing", 2));
    let said = d.answer(2);
    assert_eq!((&said["type"], &said["code"]), (&json!("error"), &json!("no_unit")), "{said}");
    d.send(json!({"type": "eval", "project": "work", "unit": "session:x", "req": 3}));
    assert_eq!(d.answer(3)["code"], "bad_request", "each Eval asked for names its request");
    for (n, act) in ["seal", "undo", "stop"].iter().enumerate() {
        let req = 4 + 2 * n as i64;
        d.send(json!({"type": "act", "act": act, "project": "work", "req": req}));
        assert_eq!(d.answer(req)["code"], "bad_request", "{act} names its Eval");
        d.send(json!({"type": "act", "act": act, "project": "work", "eval": "evl_9",
                      "text": "accepted", "req": req + 1}));
        let said = d.answer(req + 1);
        assert_eq!(said["type"], "error", "{act}: {said}");
        assert_ne!(said["code"], "bad_request", "{act} reached the daemon: {said}");
    }
    for (n, act) in ["ask", "follow_up", "proceed", "eval", "notice.read"].iter().enumerate() {
        let req = 20 + n as i64;
        d.send(
            json!({"type": "act", "act": act, "project": "work", "agent": agent, "unit": "ask_1",
                      "text": "x", "req": req}),
        );
        assert_eq!(d.answer(req)["code"], "not_allowed", "{act}");
    }
}
