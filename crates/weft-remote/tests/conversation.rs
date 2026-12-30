//! An agent's conversation through weft remote (remote.md §6d): a device
//! reads the newest page, follows the agent while the file grows, gets a long
//! message whole in parts, and is told to start over when the file is
//! replaced. A harness without `[conversation]` reads as unreadable.

mod common;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{Harness, Shell, with_agent};
use serde_json::{Value, json};

const FIXTURE: &str = include_str!("../../weft-core/tests/fixtures/conversation/stand-in.jsonl");

/// A project with an agent of the stand-in app, with its own
/// record: the agent, and where its session's transcript goes.
fn agent_in(h: &Harness, project: &str) -> (Shell, PathBuf) {
    let shell = h.session(project);
    // The stand-in names its session for its project's folder.
    let transcript = h.dir.join(format!("app-home/sessions/here/{project}/record.jsonl"));
    std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    (shell, transcript)
}

/// A transcript line written three days ago.
fn line(by: &str, text: &str) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
    let at = now.as_secs() - 3 * 86_400;
    json!({"at": at, "by": by, "text": text}).to_string()
}

#[test]
fn a_device_reads_and_follows_a_conversation() {
    let mut h = Harness::with("conversation", with_agent);
    let (shell, transcript) = agent_in(&h, "conversation");
    let (mut d, _) = h.allowed("d_1");
    let agent = d.agents(1)[0]["agent"].as_str().unwrap().to_string();
    let read = |d: &mut common::Device, req: i64, before: Value| {
        d.send(json!({"type": "read", "what": "conversation", "agent": agent, "before": before, "req": req}));
        d.answer(req)
    };

    // Its app has written no record yet.
    assert_eq!(read(&mut d, 1, Value::Null)["conversation"]["readable"], false);

    let lines: Vec<&str> = FIXTURE.lines().collect();
    std::fs::write(&transcript, format!("{}\n", lines[..5].join("\n"))).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let page = loop {
        let page = read(&mut d, 2, Value::Null)["conversation"].clone();
        if page["readable"] == true {
            break page;
        }
        assert!(Instant::now() < deadline, "weftd never found the record");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(page["items"][0]["text"], "Reply with the single word ok.");
    assert_eq!(page["before"], Value::Null);
    let after = page["after"].as_str().unwrap().to_string();

    // Followed: what the file adds comes once, with the next cursor.
    d.send(json!({"type": "seen", "foreground": true}));
    d.send(json!({"type": "follow", "agent": agent, "after": after}));
    std::fs::write(&transcript, FIXTURE).unwrap();
    let grown = d.next_of("conversation");
    assert!(grown["items"].as_array().unwrap().iter().any(|i| i["kind"] == "step"), "{grown}");
    assert!(!grown.to_string().contains("transcript") && !grown.to_string().contains("app-home"));

    // A reply too long for one message comes in parts, whole.
    let long = "word ".repeat(30_000);
    let mut f = std::fs::OpenOptions::new().append(true).open(&transcript).unwrap();
    writeln!(f, "{}", line("agent", &long)).unwrap();
    let mut text = String::new();
    while text.len() < long.len() {
        let m = d.next_of("conversation");
        for part in m["items"].as_array().unwrap() {
            assert!(part["parts"].as_u64().unwrap() > 1, "{part}");
            text.push_str(part["text"].as_str().unwrap());
        }
    }
    assert_eq!(text, long);

    // The file replaced: the device starts over from the newest page.
    let other = transcript.with_file_name("new.jsonl");
    std::fs::write(&other, FIXTURE).unwrap();
    std::fs::rename(&other, &transcript).unwrap();
    assert_eq!(
        d.next_of("conversation"),
        json!({"type": "conversation", "agent": agent, "reset": true})
    );

    // Not followed: the file grows, and nothing is sent.
    writeln!(
        std::fs::OpenOptions::new().append(true).open(&transcript).unwrap(),
        "{}",
        line("agent", "late")
    )
    .unwrap();
    d.ws.get_mut().set_read_timeout(Some(Duration::from_millis(2_500))).unwrap();
    while let Ok(tungstenite::Message::Text(t)) = d.ws.read() {
        let m: Value = serde_json::from_str(t.as_str()).unwrap();
        assert_ne!(m["type"], "conversation", "{m}");
    }
    let _ = shell;
}

#[test]
fn a_harness_without_a_mapping_reads_as_unreadable() {
    let mut h = Harness::with("conversation-none", |dir| {
        with_agent(dir);
        let file = dir.join("harnesses/app.toml");
        let mut table: toml::Table = std::fs::read_to_string(&file).unwrap().parse().unwrap();
        table.remove("conversation");
        std::fs::write(&file, toml::to_string(&table).unwrap()).unwrap();
    });
    let _app = h.session("p");
    let (mut d, _) = h.allowed("d_1");
    let agent = d.agents(1)[0]["agent"].as_str().unwrap().to_string();
    d.send(json!({"type": "read", "what": "conversation", "agent": agent, "req": 1}));
    let ok = d.answer(1);
    assert_eq!(ok["conversation"], json!({"readable": false, "items": []}), "{ok}");
    // One of its subagents', of which nothing was told: its own answers say whose.
    d.send(
        json!({"type": "read", "what": "conversation", "agent": agent, "child": "c1", "req": 4}),
    );
    let ok = d.answer(4);
    assert_eq!(ok["conversation"], json!({"readable": false, "items": []}), "{ok}");
    d.send(json!({"type": "follow", "agent": agent, "child": "c1", "after": "1-0"}));
    assert_eq!(
        d.next_of("conversation"),
        json!({"type": "conversation", "agent": agent, "child": "c1", "readable": false})
    );
    d.send(json!({"type": "read", "what": "conversation", "agent": agent, "child": 5, "req": 5}));
    assert_eq!(d.answer(5)["code"], "bad_request");
    d.send(json!({"type": "read", "what": "conversation", "agent": agent, "before": 5, "req": 2}));
    assert_eq!(d.answer(2)["code"], "bad_request");
    d.send(json!({"type": "read", "what": "conversation", "agent": "nobody-9", "req": 3}));
    assert_eq!(d.answer(3)["code"], "no_agent");
}

/// A device that would fall behind (more than its queue holds at once) is
/// told to start over from the newest page, and stays connected.
#[test]
fn a_device_that_falls_behind_starts_over() {
    let mut h = Harness::with("conversation-behind", with_agent);
    let (_shell, transcript) = agent_in(&h, "conversation");
    let (mut d, _) = h.allowed("d_1");
    let agent = d.agents(1)[0]["agent"].as_str().unwrap().to_string();
    std::fs::write(&transcript, format!("{}\n", line("person", "hi"))).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let after = loop {
        d.send(json!({"type": "read", "what": "conversation", "agent": agent, "req": 1}));
        let page = d.answer(1)["conversation"].clone();
        if let Some(after) = page["after"].as_str() {
            break after.to_string();
        }
        assert!(Instant::now() < deadline, "weftd never found the record");
        std::thread::sleep(Duration::from_millis(50));
    };
    d.send(json!({"type": "follow", "agent": agent, "after": after}));
    let burst: String = (0..100)
        .map(|n| format!("{}\n", line("agent", &format!("{n}{}", "x".repeat(50_000)))))
        .collect();
    let mut f = std::fs::OpenOptions::new().append(true).open(&transcript).unwrap();
    f.write_all(burst.as_bytes()).unwrap();
    assert_eq!(
        d.next_of("conversation"),
        json!({"type": "conversation", "agent": agent, "reset": true})
    );
    d.send(json!({"type": "read", "what": "conversation", "agent": agent, "req": 2}));
    assert_eq!(d.answer(2)["type"], "ok", "still connected");
}

/// A device with two panes in Conversation follows both agents; when one
/// pane leaves Conversation the other is still followed.
#[test]
fn a_device_follows_each_of_its_panes_and_one_closing_leaves_the_other() {
    let mut h = Harness::with("conversation-panes", with_agent);
    let (_one, t1) = agent_in(&h, "one");
    let (_two, t2) = agent_in(&h, "two");
    let (mut d, _) = h.allowed("d_1");
    let rows = d.agents(2);
    let id = |p: &str| {
        rows.iter().find(|r| r["project"] == p).unwrap()["agent"].as_str().unwrap().to_string()
    };
    let (a1, a2) = (id("one"), id("two"));
    std::fs::write(&t1, format!("{}\n", line("person", "one"))).unwrap();
    std::fs::write(&t2, format!("{}\n", line("person", "two"))).unwrap();
    let after = |d: &mut common::Device, agent: &str, req: i64| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            d.send(json!({"type": "read", "what": "conversation", "agent": agent, "req": req}));
            if let Some(a) = d.answer(req)["conversation"]["after"].as_str() {
                return a.to_string();
            }
            assert!(Instant::now() < deadline, "weftd never found the record");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let (c1, c2) = (after(&mut d, &a1, 1), after(&mut d, &a2, 2));
    d.send(
        json!({"type": "follow", "agent": a1, "after": c1, "also": [{"agent": a2, "after": c2}]}),
    );
    let grow = |t: &Path, text: &str| {
        let mut f = std::fs::OpenOptions::new().append(true).open(t).unwrap();
        writeln!(f, "{}", line("agent", text)).unwrap();
    };
    grow(&t1, "reply one");
    grow(&t2, "reply two");
    let mut heard = std::collections::BTreeSet::new();
    while heard.len() < 2 {
        let m = d.next_of("conversation");
        heard.insert(m["agent"].as_str().unwrap().to_string());
    }
    assert_eq!(heard, [a1.clone(), a2.clone()].into());

    // The first pane leaves Conversation: the second is still followed.
    d.send(json!({"type": "follow", "agent": a2, "after": c2}));
    grow(&t1, "unheard");
    grow(&t2, "still heard");
    let m = d.next_of("conversation");
    assert_eq!(m["agent"], a2.as_str(), "{m}");
    assert!(m.to_string().contains("still heard"), "{m}");
    d.ws.get_mut().set_read_timeout(Some(Duration::from_millis(2_500))).unwrap();
    while let Ok(tungstenite::Message::Text(t)) = d.ws.read() {
        let m: Value = serde_json::from_str(t.as_str()).unwrap();
        assert!(m["type"] != "conversation" || m["agent"] != a1.as_str(), "{m}");
    }
}

#[test]
fn a_device_asking_for_a_suggestion_is_told_there_is_no_such_message() {
    let mut h = Harness::with("nosuggest", with_agent);
    let _app = h.session("watched");
    let (mut d, _) = h.allowed("d_1");
    let agent = d.agents(1)[0]["agent"].as_str().unwrap().to_string();
    d.send(json!({"type": "suggest", "agent": agent, "draft": "run the", "req": 1}));
    let refused = d.answer(1);
    assert_eq!(
        (refused["type"].as_str(), refused["code"].as_str()),
        (Some("error"), Some("bad_request")),
        "{refused}"
    );
}

/// The files an agent names come with its conversation, wherever they are,
/// and a device reads one a page at a time; a path the agent never named is
/// refused.
#[test]
fn a_device_reads_the_files_an_agent_named() {
    let mut h = Harness::with("conversation", with_agent);
    let (shell, transcript) = agent_in(&h, "conversation");
    let (mut d, _) = h.allowed("d_1");
    let agent = d.agents(1)[0]["agent"].as_str().unwrap().to_string();

    std::fs::create_dir_all(shell.project.join("out")).unwrap();
    std::fs::write(shell.project.join("out/report.md"), "# Q3\n").unwrap();
    std::fs::write(shell.project.join("out/secret.md"), "not named\n").unwrap();
    let outside = h.dir.join("tmp/board.pdf");
    std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
    let pdf: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&outside, &pdf).unwrap();
    let said = format!("Wrote `out/report.md` and `{}`.", outside.display());
    std::fs::write(&transcript, format!("{}\n", line("agent", &said))).unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    let refs = loop {
        d.send(json!({"type": "read", "what": "conversation", "agent": agent, "req": 1}));
        let page = d.answer(1)["conversation"].clone();
        if page["readable"] == true {
            break page["items"][0]["refs"].clone();
        }
        assert!(Instant::now() < deadline, "weftd never found the record");
        std::thread::sleep(Duration::from_millis(50));
    };
    let board = outside.canonicalize().unwrap().to_string_lossy().into_owned();
    assert_eq!(refs[0]["path"], "out/report.md");
    assert_eq!(refs[0]["kind"], "markdown");
    assert_eq!(refs[1]["path"], board.as_str());
    assert_eq!(refs[1]["kind"], "pdf");
    assert_eq!(refs[1]["size"], 100_000);

    d.send(json!({"type": "read", "what": "file", "agent": agent, "path": board, "req": 10}));
    let file = d.answer(10)["file"].clone();
    assert_eq!((file["kind"].as_str(), file["size"].as_u64()), (Some("pdf"), Some(100_000)));
    assert!(file.get("abs").is_none(), "the machine's own path stays on it");
    let url = file["url"].as_str().unwrap();
    assert!(url.starts_with("/f/") && url.ends_with("/board.pdf"), "{url}");

    let (head, body) = fetch(h.port, url, None);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("Content-Type: application/pdf"), "{head}");
    assert_eq!(body, pdf);
    let (head, body) = fetch(h.port, url, Some("bytes=99990-"));
    assert!(
        head.starts_with("HTTP/1.1 206")
            && head.contains("Content-Range: bytes 99990-99999/100000")
    );
    assert_eq!(body, &pdf[99_990..]);
    let forged = url.replace("/f/", "/f/x");
    assert!(fetch(h.port, &forged, None).0.starts_with("HTTP/1.1 404"));

    d.send(
        json!({"type": "read", "what": "file", "agent": agent, "path": "out/secret.md", "req": 99}),
    );
    let refused = d.answer(99);
    assert_eq!(
        (refused["type"].as_str(), refused["code"].as_str()),
        (Some("error"), Some("no_file"))
    );

    // Its session read once no agent has it, and a team's own file: by the
    // project, no agent named.
    let project = "conversation";
    let session = "app/conversation";
    let mut file = |of: Value, req: i64| {
        let mut m = json!({"type": "read", "what": "file", "project": project, "req": req});
        m.as_object_mut().unwrap().extend(of.as_object().unwrap().clone());
        d.send(m);
        d.answer(req)
    };
    let of_session = file(json!({"session": session, "path": "out/report.md"}), 100);
    assert_eq!(of_session["file"]["path"], "out/report.md", "{of_session}");
    let secret = file(json!({"session": session, "path": "out/secret.md"}), 101);
    assert_eq!(secret["code"], "no_file", "{secret}");
    let of_team = file(json!({"path": "out/report.md"}), 102);
    assert_eq!(of_team["code"], "no_file", "asked of the teams, and none has it: {of_team}");
}

/// A GET on the tunnel's port, as the tunnel would pass it: the head and the
/// body, read to the end.
fn fetch(port: u16, path: &str, range: Option<&str>) -> (String, Vec<u8>) {
    use std::io::{Read, Write};
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let range = range.map(|r| format!("Range: {r}\r\n")).unwrap_or_default();
    write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n{range}Connection: close\r\n\r\n").unwrap();
    let mut all = Vec::new();
    s.read_to_end(&mut all).unwrap();
    let split = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    (String::from_utf8_lossy(&all[..split]).into_owned(), all[split + 4..].to_vec())
}
