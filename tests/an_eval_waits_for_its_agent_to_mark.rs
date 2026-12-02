//! A large change handled with the Eval: Weft types what the read check
//! found into the work's agent, once it may be typed into, and opens the
//! Eval only when that agent's turn ends. A cancel drops the Eval held,
//! and that agent's turn ending then opens nothing.
//!
//! Its own test binary because it sets `HOME`, which is global: one test, one
//! process.

mod support;

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use weft::protocol::{self, Call, Event, Line, Lines, PROTOCOL};
use weft::server;

/// The ledger's events of `kind`.
fn events(ledger: &Path, kind: &str) -> Vec<serde_json::Value> {
    std::fs::read_to_string(ledger)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|e| e["type"] == kind)
        .collect()
}

fn wait<T>(
    frames: &mut Lines<UnixStream>,
    stream: &UnixStream,
    mut pick: impl FnMut(Event) -> Option<T>,
) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        stream.set_read_timeout(Some(Duration::from_millis(100))).expect("timeout");
        match frames.next() {
            Ok(Some(Line::Event(e))) => {
                if let Some(found) = pick(e) {
                    return found;
                }
            }
            Ok(Some(Line::Error { code, message, .. })) => {
                eprintln!("answered no: {code} {message}")
            }
            _ => {}
        }
    }
    panic!("nothing arrived");
}

/// What the stub agent in `pane` has been typed, once it holds `part`.
fn typed(dir: &Path, pane: u32, part: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let text = std::fs::read_to_string(dir.join(format!("typed-{pane}"))).unwrap_or_default();
        if text.contains(part) || Instant::now() >= deadline {
            return text;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_marked_eval_opens_when_its_agent_s_turn_ends() {
    let tmp = std::env::temp_dir().join(format!("weft-marks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let (root, home) = (tmp.join("project"), tmp.join("home"));
    // SAFETY: this binary holds exactly one test.
    unsafe {
        std::env::set_var("HOME", &home);
    }
    let ask = support::real_ask(&root, &home, "sh");
    // Data committed in bulk after the Ask: over what the readers read.
    let rows: String =
        (0..60_000).map(|i| format!("{{\"row\": {i}, \"text\": \"some data here\"}}\n")).collect();
    std::fs::create_dir_all(root.join("data")).unwrap();
    std::fs::write(root.join("data/rows.jsonl"), rows).unwrap();
    for args in [&["add", "data"][..], &["commit", "-q", "-m", "data"]] {
        let ok = std::process::Command::new("/usr/bin/git")
            .arg("-C")
            .arg(&root)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .status()
            .unwrap();
        assert!(ok.success());
    }
    let ledger = root.join(".fab7/rf/ledger.jsonl");

    let socket = protocol::private_socket("weft-marks");
    let judges = socket.with_extension("judges");
    let harnesses = support::stub_harness(&judges, "sh");
    let listening = socket.clone();
    std::thread::spawn(move || {
        let config = listening.with_extension("no-config.toml");
        let _ = server::Session::serve_with(&listening, &config, Some(harnesses));
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut stream = loop {
        if let Ok(s) = UnixStream::connect(&socket) {
            break s;
        }
        assert!(Instant::now() < deadline, "no daemon");
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut frames = Lines::new(stream.try_clone().expect("clone"));
    let mut id = 0;
    let mut call = |stream: &mut UnixStream, c: Call| {
        id += 1;
        stream.write_all(&Line::Call { id, call: c }.encode()).expect("write");
    };
    call(&mut stream, Call::Hello { client: "test".into(), protocol: PROTOCOL });
    call(
        &mut stream,
        Call::Open { rows: 24, cols: 80, path: root.to_string_lossy().into_owned(), raw: true },
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        stream.set_read_timeout(Some(Duration::from_millis(100))).expect("timeout");
        if let Ok(Some(Line::Result { id: 2, .. })) = frames.next() {
            break;
        }
        assert!(Instant::now() < deadline, "the project was never opened");
    }
    let check = || Call::Act {
        act: "check".into(),
        unit: Some(ask.clone()),
        pane: None,
        text: None,
        eval: None,
        start: None,
        draft: None,
    };
    // The dialog says the change is large.
    let large = |frames: &mut Lines<UnixStream>, stream: &UnixStream| {
        wait(frames, stream, |e| match e {
            Event::Pending { id, payload, .. } => {
                let data: serde_json::Value = serde_json::from_slice(&payload).ok()?;
                Some((id, data["reads"]["large"] == true))
            }
            _ => None,
        })
    };
    let added = |frames: &mut Lines<UnixStream>, stream: &UnixStream| {
        wait(frames, stream, |e| match e {
            Event::Added { pane, .. } => Some(pane),
            _ => None,
        })
    };
    let says = |pane: u32, session: &str, event: &str| {
        support::pane_says(&socket, &judges, &root, "sh", pane, session, event)
    };

    // Handled with the Eval: no agent of the work runs, so one of its
    // harness starts, and is typed into once it says it is ready.
    call(&mut stream, check());
    let (pnd, is_large) = large(&mut frames, &stream);
    assert!(is_large, "the work's change is large");
    call(&mut stream, Call::Resolve { pending: pnd, yes: true, to: None, start: None, mark: true });
    let marker = added(&mut frames, &stream);
    says(marker, "m1", "ready");
    let prompt = typed(&judges, marker, "What Weft found");
    assert!(prompt.contains("Weft's Eval of this work would read"), "{prompt}");
    assert!(prompt.contains("data/"), "the read check's finding: {prompt}");
    assert!(prompt.contains("Never mark code, docs or config"), "{prompt}");
    std::thread::sleep(Duration::from_millis(300));
    assert!(events(&ledger, "eval.opened").is_empty(), "held until its turn ends");

    // Cancelled: its turn ending opens nothing.
    call(&mut stream, Call::EvalCancel { work: ask.clone() });
    std::thread::sleep(Duration::from_millis(200));
    says(marker, "m1", "turn_ended");
    std::thread::sleep(Duration::from_millis(500));
    assert!(events(&ledger, "eval.opened").is_empty(), "a cancelled Eval opens nothing");

    // Again, to its end: the agent's turn ends and the Eval opens, its
    // judge a pane of its own.
    call(&mut stream, check());
    let (pnd, _) = large(&mut frames, &stream);
    call(&mut stream, Call::Resolve { pending: pnd, yes: true, to: None, start: None, mark: true });
    let marker = added(&mut frames, &stream);
    says(marker, "m2", "ready");
    let prompt = typed(&judges, marker, "What Weft found");
    assert!(prompt.contains("What Weft found"), "typed into its agent: {prompt}");
    says(marker, "m2", "turn_ended");
    let judge = added(&mut frames, &stream);
    assert!(judge != marker, "the judge is not the agent that marked");
    let opened = events(&ledger, "eval.opened");
    assert_eq!(opened.len(), 1, "{opened:?}");
}
