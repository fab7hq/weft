//! A message spoken into a phone or a tab: its sound goes to the daemon, and
//! what was heard comes back to that device alone.

mod common;

use std::sync::mpsc::Receiver;

use base64ct::{Base64, Encoding};
use common::{Device, Harness};
use serde_json::{Value, json};
use weft_core::voice::{Fault, Heard};
use weftd::voice::{Reads, Said, Sound};

/// Tells what it was given: each part as its first sample.
struct Tells;

impl Reads for Tells {
    fn read(
        &self,
        sound: Receiver<Sound>,
        _names: &[String],
        told: &dyn Fn(Said),
    ) -> Result<(), Fault> {
        let mut parts = Vec::new();
        while let Ok(Sound::More(more)) = sound.recv() {
            parts.push(((more[0] * 32_768.0) as i16 & 0xff).to_string());
        }
        told(Said::Heard(Heard { text: parts.join(" "), open: String::new() }));
        Ok(())
    }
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
    let mut h = Harness::that_reads("voice", std::sync::Arc::new(Tells));
    let _app = h.session("work");
    let (mut one, welcome) = h.allowed("d_1");
    assert_eq!(welcome["voice"]["ready"], true);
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
    assert_eq!((&heard["text"], &heard["fault"]), (&json!("2"), &Value::Null), "only its own");

    sound(&mut one, first, &[1; 640]);
    one.send(json!({"type": "voice", "act": "stop", "listening": first}));
    let all = loop {
        let m = one.next_of("heard");
        if m["done"] == true {
            break m;
        }
    };
    assert_eq!(all["text"], "1 1", "what was said before the other's stop, and after");
}

#[test]
fn a_language_taken_out_on_a_device_is_told_to_every_one() {
    let mut h = Harness::that_reads("voice-set", std::sync::Arc::new(Tells));
    let _app = h.session("work");
    let (mut one, _) = h.allowed("d_1");
    let (mut two, welcome) = h.allowed("d_2");
    assert_eq!(welcome["voice"]["ready"], true);
    let agent = one.agents(1)[0]["agent"].clone();
    one.send(json!({"type": "voice", "act": "remove", "pack": "vi", "req": 1}));
    assert_eq!(one.answer(1)["answer"]["ready"], false);
    assert_eq!(two.next_of("voice")["voice"]["ready"], false);
    one.send(json!({"type": "voice", "act": "listen", "agent": agent, "req": 2}));
    assert_eq!(one.answer(2)["code"], "not_ready");
    one.send(json!({"type": "voice", "act": "sing", "req": 3}));
    assert_eq!(one.answer(3)["code"], "bad_request");
}
