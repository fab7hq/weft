//! One agent session by hand or by a script, for HostLab: a command a line in,
//! an event a line out. Nothing of Weft's own state is read or written.
//!
//!   agent_session <harness file> asks <folder>
//!   agent_session <harness file> run <folder> <mark> [session]
//!   agent_session <harness file> conversation <folder> <session>
//!   agent_session <harness file> offers <folder>
//!   agent_session <harness file> limits <folder>
//!   agent_session <harness file> end-all <folder>   (after a kill of `run`)
//!
//! Commands: `prompt <text>`, `cancel`, `allow`, `deny`, `pick <option>`,
//! `model <id>`, `effort <id>`, `end`.

use std::collections::VecDeque;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use weftd::agent::{Answer, Ask, Event, Pick, Session, Start};
use weftd::conversation::Answer::Page;
use weftd::harness::{Harness, OnThisMachine};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, op, folder, rest @ ..] = &args[..] else { panic!("see the top of this file") };
    let h = harness(Path::new(file));
    match op.as_str() {
        "asks" => println!("{}", weftd::trust::asks(&h, Path::new(folder))),
        "conversation" => conversation(&h, &rest[0]),
        "offers" => {
            println!("{:#?}", weftd::agent::offers(&h, Path::new(folder), "offers", &kept()))
        }
        "limits" => println!("{:#?}", weftd::agent::limits(&h, Path::new(folder))),
        "end-all" => weftd::agent::end_all(&kept()),
        _ => run(&h, folder, &rest[0], rest.get(1).cloned()),
    }
}

/// What the session's record holds, an item a line: who, then their words or
/// the tool.
fn conversation(h: &Harness, session: &str) {
    let c = h.conversation.as_ref().expect("its [conversation]");
    let file = weftd::conversation::file(c, &h.config_home(), session);
    match weftd::conversation::page(c, file.as_deref(), None) {
        Page { items, .. } => items.iter().for_each(|i| {
            let said = i.text.as_ref().or(i.tool.as_ref());
            println!("{:?} {:?}", i.kind, said.map_or("", String::as_str));
        }),
        other => println!("{other:?}"),
    }
}

/// Where the processes of its sessions are kept.
fn kept() -> PathBuf {
    std::env::temp_dir().join("agent-session")
}

fn harness(file: &Path) -> Harness {
    let text = std::fs::read_to_string(file).expect("the harness file");
    let table: toml::Table = text.parse().expect("toml");
    let id = file.file_stem().and_then(|s| s.to_str()).expect("its name");
    Harness::of(id, &serde_json::to_value(table).expect("json")).expect("a harness")
}

fn run(h: &Harness, folder: &str, mark: &str, resume: Option<String>) {
    let start = Start {
        folder: folder.into(),
        resume,
        env: Vec::new(),
        words: Vec::new(),
        only_lists: false,
    };
    let (mut session, events) = Session::start(h, start, mark, &kept()).expect("a session");
    let asks: Arc<Mutex<VecDeque<Ask>>> = Arc::default();
    let standing = asks.clone();
    std::thread::spawn(move || {
        for event in events {
            println!("{event:?}");
            if let Event::Asks(ask) = event {
                standing.lock().expect("asks").push_back(ask);
            }
        }
    });
    let answer = |session: &Session, answer: Answer| {
        let ask = asks.lock().expect("asks").pop_front();
        if let Some(ask) = ask {
            session.answer(&ask, &answer);
        }
    };
    // A harness takes no prompt whose id the session already holds.
    let began = std::time::UNIX_EPOCH.elapsed().expect("a clock").as_millis();
    let mut sent = 0;
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        match line.split_once(' ').unwrap_or((&line, "")) {
            ("prompt", text) => {
                sent += 1;
                session.prompt(&format!("{sent:08}-0000-4000-8000-{began:012x}"), text, &[], false);
            }
            ("model", id) => session.pick(&Pick::Model(id.into())),
            ("effort", id) => session.pick(&Pick::Effort(id.into())),
            ("cancel", _) => session.cancel(),
            ("allow", _) => answer(&session, Answer::Allow),
            ("deny", _) => answer(&session, Answer::Deny),
            ("pick", option) => answer(&session, Answer::Picked(vec![vec![option.into()]])),
            _ => break,
        }
    }
    session.end();
}
