//! The scripted agent that Weft Dev runs (`checks/`) is a harness as any
//! other: its file reads, and its program answers a message.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

#[test]
fn the_scripted_agents_file_reads_and_it_answers() {
    let checks = Path::new(env!("CARGO_MANIFEST_DIR")).join("checks");
    let file = std::fs::read_to_string(checks.join("scripted.toml")).unwrap();
    let (read, unread) = weft_core::harness::Harnesses::read(vec![("scripted".into(), file)]);
    assert!(unread.is_empty(), "its file reads");
    let agent = read.find("scripted").expect("it is there");
    let words = agent.headless.argv(None).unwrap();

    let home = tempfile::tempdir().unwrap();
    let mut runs = Command::new("python3")
        .arg(checks.join(&agent.program))
        .args(words)
        .env("HOME", home.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut to = runs.stdin.take().unwrap();
    for line in [
        r#"{"id":1,"method":"initialize"}"#,
        r#"{"id":2,"method":"session/new","params":{"cwd":"/w"}}"#,
        r#"{"id":3,"method":"session/prompt","params":{"prompt":[{"type":"text","text":"Hi"}]}}"#,
    ] {
        writeln!(to, "{line}").unwrap();
    }
    let said = BufReader::new(runs.stdout.take().unwrap()).lines().map(Result::unwrap);
    let said: Vec<String> = said.take(5).collect();
    drop(to);
    runs.wait().unwrap();
    assert!(said[3].contains("You said: Hi"), "{said:?}");
    assert!(said[4].contains("end_turn"), "{said:?}");
}
