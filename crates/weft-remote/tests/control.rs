//! A message from a device to an agent in a terminal (remote.md §4).

mod common;

use std::time::{Duration, Instant};

use common::Harness;
use serde_json::json;
use weft_proto::Call;

/// A `text` message is the bracketed paste, then Enter in a
/// write of its own, once the program has taken the paste: Enter in the
/// paste's burst is read as a new line by a harness, and the message sits
/// unsent.
#[test]
fn a_message_is_a_bracketed_paste_then_a_separate_enter() {
    let mut h = Harness::start("text");
    let mut shell = h.shell("work");
    let (mut d, _) = h.allowed("d_1");
    let agent = d.agents(1)[0]["agent"].as_str().unwrap().to_string();
    let log = shell.project.join("reads.log");
    // Each read the program gets, with when, as hex.
    let recorder = format!(
        "exec python3 -u -c \"import os,sys,time,tty; tty.setraw(0); f=open('{}','w'); os.write(1,(chr(27)+'[?2004hready').encode())\n\
         while True:\n b=os.read(0,4096)\n f.write('%.3f %s\\\\n'%(time.time(),b.hex())); f.flush(); os.write(1,b'.')\"\r",
        log.display()
    );
    shell.app.call(Call::Input { pane: 0, bytes: recorder.into_bytes() });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !log.exists() {
        assert!(Instant::now() < deadline, "the recorder never started");
        std::thread::sleep(Duration::from_millis(50));
    }

    d.send(json!({"type": "text", "agent": agent, "text": "ship it", "req": 2}));
    assert_eq!(d.answer(2)["type"], "ok");
    let reads = loop {
        let text = std::fs::read_to_string(&log).unwrap();
        let reads: Vec<(f64, String)> = text
            .lines()
            .map(|l| {
                let (t, hex) = l.split_once(' ').unwrap();
                (t.parse().unwrap(), hex.to_string())
            })
            .collect();
        if reads.iter().any(|(_, h)| h == "0d") {
            break reads;
        }
        assert!(Instant::now() < deadline, "no Enter: {reads:?}");
        std::thread::sleep(Duration::from_millis(50));
    };
    let paste = format!("{}{}{}", hex(b"\x1b[200~"), hex(b"ship it"), hex(b"\x1b[201~"));
    let all: String = reads.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(all, format!("{paste}0d"), "the paste, then Enter, and nothing else");
    let enter = reads.iter().find(|(_, h)| h == "0d").unwrap();
    let pasted = reads.iter().find(|(_, h)| h.ends_with(&hex(b"\x1b[201~"))).unwrap();
    // The paste drew on the screen, which then held still before Enter.
    assert!(enter.0 - pasted.0 >= 0.3, "Enter came on its own, {:.3} s later", enter.0 - pasted.0);
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
