//! `weft hear`, as the daemon runs it: it answers each recording on its own
//! line, and ends when its input does.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

#[test]
fn it_answers_a_recording_and_ends_with_its_input() {
    let packs = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_weft"))
        .arg("hear")
        .arg(packs.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut to = child.stdin.take().unwrap();
    let mut said = BufReader::new(child.stdout.take().unwrap()).lines();
    to.write_all(b"not a line of ours\n{\"begin\":{\"id\":7,\"names\":[]}}\n").unwrap();
    let ended: serde_json::Value = serde_json::from_str(&said.next().unwrap().unwrap()).unwrap();
    assert_eq!(ended, serde_json::json!({"ended": {"id": 7, "fault": "not_ready"}}));
    drop(to);
    assert!(said.next().is_none());
    assert!(child.wait().unwrap().success());
}
