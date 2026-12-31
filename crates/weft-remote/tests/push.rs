//! Push (remote.md §10): §14 test 6, against a recording push endpoint.

mod common;

use std::time::Duration;

use base64ct::{Base64UrlUnpadded, Encoding};
use common::{Device, Fake, Harness, with_agent};
use serde_json::{Value, json};
use web_push_native::p256;
use weft_proto::{Call, SessionVerb};

/// The agent asks the person before it goes on, at a message from the device.
fn asks(d: &mut Device, agent: &str, req: i64) -> Value {
    d.send(json!({"type": "text", "agent": agent, "text": "ask", "req": req}));
    loop {
        let m = d.next_of("session");
        if m["session"]["asks"][0].is_object() {
            return m["session"]["asks"][0]["id"].clone();
        }
    }
}

/// The device says yes to what it asked, and the agent is at its input again.
fn answered(d: &mut Device, agent: &str, ask: Value, req: i64) {
    let verb = json!({"verb": "answer", "ask": ask, "allow": true, "picked": []});
    d.send(json!({"type": "session", "agent": agent, "verb": verb, "req": req}));
    turn_is(d, "ready");
}

/// Agents lists until this agent's turn is `turn`.
fn turn_is(d: &mut Device, turn: &str) {
    while d.next_of("agents")["agents"][0]["turn"] != turn {}
}

#[test]
fn a_push_goes_when_an_agent_waits_for_a_person_who_is_away() {
    let mut h = Harness::with("push", with_agent);
    let mut shell = h.session("work");
    let (mut d, welcome) = h.allowed("d_1");
    let vapid = welcome["vapid"].as_str().unwrap().to_string();
    assert_eq!(Base64UrlUnpadded::decode_vec(&vapid).unwrap().len(), 65, "a P-256 point");
    let agent = d.agents(1)[0]["agent"].as_str().unwrap().to_string();

    // The browser's side of the subscription.
    let browser = p256::SecretKey::from_slice(&[3; 32]).unwrap();
    let public = browser.public_key().to_sec1_bytes();
    let auth = [5u8; 16];
    let endpoint = Fake::start();
    endpoint.route("POST", "/push/d_1", &[(201, "")]);
    d.send(json!({"type": "push", "subscription": {
        "endpoint": format!("{}/push/d_1", endpoint.url),
        "keys": {"p256dh": Base64UrlUnpadded::encode_string(&public), "auth": Base64UrlUnpadded::encode_string(&auth)}
    }}));
    let pushes = || endpoint.requests("POST", "/push/d_1");
    let wait_for = |n: usize| {
        for _ in 0..60 {
            if pushes().len() >= n {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("{} pushes, not {n}", pushes().len());
    };

    // Waiting, and nobody has typed on the Mac: sent.
    let ask = asks(&mut d, &agent, 1);
    wait_for(1);
    let push = &pushes()[0];
    let plain = web_push_native::decrypt(push.body.clone(), &browser, &auth).unwrap();
    let payload: Value = serde_json::from_slice(&plain).unwrap();
    assert_eq!(
        payload,
        json!({"agent": agent, "title": "Grok Build in work", "body": "needs your input", "count": 1})
    );
    assert_eq!(push.headers["ttl"], "3600");
    assert_eq!(push.headers["urgency"], "high");
    assert_eq!(push.headers["topic"].len(), 32, "what a push service takes");
    assert_eq!(push.headers["content-encoding"], "aes128gcm");
    let authorization = &push.headers["authorization"];
    assert!(
        authorization.starts_with("vapid t=") && authorization.ends_with(&format!(", k={vapid}"))
    );

    // Once per change.
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(pushes().len(), 1);

    // Not while a device has the agent in front of the person.
    answered(&mut d, &agent, ask, 2);
    d.send(json!({"type": "seen", "foreground": true, "agent": agent}));
    std::thread::sleep(Duration::from_millis(200));
    let ask = asks(&mut d, &agent, 3);
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(pushes().len(), 1, "it was on the person's screen");

    // Held while the person is at the Mac.
    answered(&mut d, &agent, ask, 4);
    d.send(json!({"type": "seen", "foreground": false, "agent": null}));
    let pane = agent.rsplit_once('-').unwrap().1.parse().unwrap();
    let prompt = SessionVerb::Prompt { text: "ask".into(), step: None, files: vec![] };
    shell.app.call(Call::Session { pane, verb: prompt });
    turn_is(&mut d, "waiting");
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(pushes().len(), 1, "the person typed on the Mac a moment ago");
    // The JWT is one per push service, not one per push.
    let _ = &h;
}

#[test]
fn a_subscription_the_push_service_says_is_gone_is_dropped() {
    let mut h = Harness::with("push-gone", with_agent);
    let _app = h.session("work");
    let (mut d, _) = h.allowed("d_1");
    let agent = d.agents(1)[0]["agent"].as_str().unwrap().to_string();
    let browser = p256::SecretKey::from_slice(&[3; 32]).unwrap();
    let endpoint = Fake::start();
    endpoint.route("POST", "/push/d_1", &[(410, "")]);
    d.send(json!({"type": "push", "subscription": {
        "endpoint": format!("{}/push/d_1", endpoint.url),
        "keys": {"p256dh": Base64UrlUnpadded::encode_string(&browser.public_key().to_sec1_bytes()),
                 "auth": Base64UrlUnpadded::encode_string(&[5u8; 16])}
    }}));
    std::thread::sleep(Duration::from_millis(200));
    let devices = || std::fs::read_to_string(h.dir.join("remote/devices.toml")).unwrap();
    assert!(devices().contains("push"), "kept with the device");
    asks(&mut d, &agent, 1);
    for _ in 0..50 {
        if !devices().contains("push") {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("the subscription was kept: {}", devices());
}
