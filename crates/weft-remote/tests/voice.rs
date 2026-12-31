//! A message spoken into a phone or a tab: its sound goes to the daemon, and
//! what was heard comes back to that device alone.

mod common;

use base64ct::{Base64, Encoding};
use common::{Device, Fake, Harness, with_agent};
use serde_json::{Value, json};

/// Voice read by a service of the person's own, at this address.
fn read_by(dir: &std::path::Path, service: &str) {
    with_agent(dir);
    let file = dir.join("config.toml");
    let config = std::fs::read_to_string(&file).unwrap();
    let voice = format!("\n[voice]\nby = \"service\"\naddress = \"{service}/v1\"\n");
    std::fs::write(file, config + &voice).unwrap();
}

/// A device begins to speak: the number of its recording.
fn listen(d: &mut Device, agent: &Value, req: i64) -> u64 {
    d.send(json!({"type": "voice", "act": "listen", "agent": agent, "req": req}));
    let answer = d.answer(req);
    answer["answer"]["listening"].as_u64().unwrap_or_else(|| panic!("{answer}"))
}

fn sound(d: &mut Device, listening: u64, bytes: &[u8]) {
    let sound = Base64::encode_string(bytes);
    d.send(json!({"type": "voice", "act": "sound", "listening": listening, "sound": sound}));
}

#[test]
fn each_device_hears_only_what_was_said_to_it() {
    let service = Fake::start();
    service.route("POST", "/v1/audio/transcriptions", &[(200, r#"{"text": "Show it"}"#)]);
    let url = service.url.clone();
    let mut h = Harness::with("voice", |dir| read_by(dir, &url));
    let _app = h.session("work");
    let (mut one, welcome) = h.allowed("d_1");
    assert_eq!(
        (&welcome["voice"]["ready"], &welcome["voice"]["by"]),
        (&json!(true), &json!("service"))
    );
    let agent = one.agents(1)[0]["agent"].clone();
    let (mut two, _) = h.allowed("d_2");

    let (first, second) = (listen(&mut one, &agent, 1), listen(&mut two, &agent, 1));
    assert_ne!(first, second);
    sound(&mut one, first, &[1; 640]);
    sound(&mut two, second, &[2; 640]);
    // Another device's recording is not one's own to end.
    two.send(json!({"type": "voice", "act": "stop", "listening": first, "req": 2}));
    assert_eq!(two.answer(2)["type"], "ok");
    two.send(json!({"type": "voice", "act": "stop", "listening": second}));
    let heard = loop {
        let m = two.next_of("heard");
        assert_eq!(m["listening"], json!(second), "{m}");
        if m["done"] == true {
            break m;
        }
    };
    assert_eq!((&heard["text"], &heard["fault"]), (&json!("Show it"), &Value::Null));
    assert_eq!(service.requests("POST", "/v1/audio/transcriptions").len(), 1, "only its own");

    sound(&mut one, first, &[1; 640]);
    one.send(json!({"type": "voice", "act": "stop", "listening": first}));
    while one.next_of("heard")["done"] != true {}
    let sent = &service.requests("POST", "/v1/audio/transcriptions")[1].body;
    let ones = sent.windows(1280).any(|w| w.iter().all(|b| *b == 1));
    assert!(ones, "all that was said to it before the other's stop, and after");
}

#[test]
fn what_reads_speech_is_set_from_a_device_and_told_to_every_one() {
    let mut h = Harness::with("voice-set", with_agent);
    let _app = h.session("work");
    let (mut one, welcome) = h.allowed("d_1");
    assert_eq!(welcome["voice"]["ready"], false);
    let agent = one.agents(1)[0]["agent"].clone();
    let (mut two, _) = h.allowed("d_2");
    one.send(json!({"type": "voice", "act": "listen", "agent": agent, "req": 1}));
    assert_eq!(one.answer(1)["code"], "not_ready");
    one.send(json!({"type": "voice", "act": "sing", "req": 2}));
    assert_eq!(one.answer(2)["code"], "bad_request");

    one.send(json!({"type": "set", "scope": "machine", "key": ["voice", "by"],
                    "value": "service", "req": 3}));
    assert_eq!(one.answer(3)["type"], "ok");
    one.send(json!({"type": "voice", "act": "key", "key": "sk-secret", "req": 4}));
    let answer = one.answer(4);
    assert_eq!(answer["answer"]["service"]["key"], true, "{answer}");
    let told = loop {
        let m = two.next_of("voice");
        if m["voice"]["ready"] == true {
            break m;
        }
    };
    assert!(!told.to_string().contains("sk-secret") && !answer.to_string().contains("sk-secret"));
}
