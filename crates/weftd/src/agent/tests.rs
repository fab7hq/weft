//! The adapters against what the real harnesses said, recorded in HostLab
//! with a scripted model and cut to the messages that matter
//! (`tests/fixtures/agent/`).

use std::collections::VecDeque;

use serde_json::{Value, json};

use super::*;

const FOUR: [(&str, Speaks); 4] = [
    ("claude-code", Speaks::StreamJson),
    ("codex", Speaks::AppServer),
    ("grok", Speaks::Acp),
    ("antigravity", Speaks::Acp),
];

fn recording(harness: &str, op: &str) -> Vec<Value> {
    let root = env!("CARGO_MANIFEST_DIR");
    let text = std::fs::read_to_string(format!("{root}/tests/fixtures/agent/{harness}-{op}.jsonl"));
    text.unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

/// A message without what its sender may choose: how it names itself.
fn sent(mut v: Value) -> Value {
    if let Some(params) = v.get_mut("params").and_then(Value::as_object_mut) {
        params.remove("clientInfo");
        params.remove("clientUserMessageId");
        // Asked for by the recorder in one prompt: Codex has no questions without it.
        params.remove("collaborationMode");
    }
    v
}

/// Plays a recording: what the harness said goes in, and what was sent to it
/// then must be what the adapter sends now. `answers` are the person's, in
/// order. Returns every event.
fn play(harness: &str, speaks: Speaks, op: &str, answers: Vec<Answer>) -> Vec<Event> {
    let lines = recording(harness, op);
    let folder = match &lines.iter().find(|l| l["v"]["params"]["cwd"].is_string()) {
        Some(l) => l["v"]["params"]["cwd"].as_str().unwrap().into(),
        None => PathBuf::new(),
    };
    let mut p = protocol(speaks, Start { folder, resume: None });
    let mut out: VecDeque<Value> = p.open().into();
    let mut answers: VecDeque<Answer> = answers.into();
    let (mut events, mut open, mut prompts) = (Vec::new(), VecDeque::new(), 0);
    for line in lines {
        let v = &line["v"];
        if line["way"] == "in" {
            let heard = p.hear(v);
            out.extend(heard.send);
            for e in &heard.events {
                if let Event::Asks(ask) = e {
                    open.push_back(ask.clone());
                }
            }
            events.extend(heard.events);
            continue;
        }
        let said = v["message"]["content"][0]["text"]
            .as_str()
            .or(v["params"]["input"][0]["text"].as_str())
            .or(v["params"]["prompt"][0]["text"].as_str());
        if let Some(said) = said {
            prompts += 1;
            let id = v["uuid"].as_str().or(v["params"]["clientUserMessageId"].as_str());
            let id = id.map_or(format!("prompt-{prompts}"), str::to_string);
            out.push_back(p.prompt(&id, said));
        } else if v.get("method").is_none() && v["type"] != "control_request" {
            let ask = open.pop_front().expect("a request to answer");
            out.push_back(p.answer(&ask, &answers.pop_front().expect("an answer to it")));
        } else if out.is_empty() {
            out.extend(p.cancel());
        }
        let ours = out.pop_front().unwrap_or_default();
        assert_eq!(sent(ours), sent(v.clone()), "{harness} {op}");
    }
    assert!(out.is_empty(), "{harness} {op}: sent beyond the recording: {out:?}");
    events
}

/// The events as a person would tell them, words joined.
fn told(events: &[Event]) -> Vec<String> {
    let mut told: Vec<String> = Vec::new();
    let mut talking = false;
    for e in events {
        let by = |c: &Option<String>| if c.is_some() { "child " } else { "" };
        let line = match e {
            Event::Words { text, .. } if talking => {
                told.last_mut().unwrap().push_str(text);
                continue;
            }
            Event::Words { text, child } => format!("{}says: {text}", by(child)),
            Event::Session(_) => "session".into(),
            Event::Ready => "ready".into(),
            Event::Arrived(_) => "arrived".into(),
            Event::Tool { child, .. } => format!("{}runs", by(child)),
            Event::ToolEnded { ok, child, .. } => format!("{}ran {ok}", by(child)),
            Event::Asks(a) => match &a.what {
                What::Permission { .. } => format!("{}asks", by(&a.child)),
                What::Questions(q) => format!("asks {}: {}", q[0].text, q[0].options.join("/")),
            },
            Event::Ended(how) => format!("ended {how:?}"),
            Event::Refused(why) => format!("refused {why}"),
            Event::Gone(_) => "gone".into(),
        };
        talking = matches!(e, Event::Words { .. });
        told.push(line);
    }
    told
}

fn count(told: &[String], line: &str) -> usize {
    told.iter().filter(|t| t.as_str() == line).count()
}

#[test]
fn a_prompt_streams_its_words_and_its_command_to_the_end_of_the_turn() {
    for (harness, speaks) in FOUR {
        let told = told(&play(harness, speaks, "stream", op_answers("stream")));
        assert_eq!(count(&told, "ready"), 1, "{harness}: {told:#?}");
        assert!(count(&told, "session") >= 1, "{harness}: {told:#?}");
        let at = |start: &str| told.iter().position(|t| t.starts_with(start));
        let (runs, ran) = (at("runs"), at("ran true"));
        assert!(runs.is_some() && runs < ran, "{harness}: {told:#?}");
        assert!(told.iter().any(|t| t.contains("says: word0 ")), "{harness}: {told:#?}");
        assert_eq!(told.last().unwrap(), "ended Done", "{harness}: {told:#?}");
    }
}

/// One prompt, then three more, the last two sent during the second's turn:
/// the harness says it holds each, and is at rest twice.
#[test]
fn prompts_sent_during_a_turn_arrive_and_the_turn_ends_once_all_are_answered() {
    for (harness, speaks) in FOUR {
        let events = play(harness, speaks, "arrival", Vec::new());
        let mut arrived: Vec<&str> = events
            .iter()
            .filter_map(|e| if let Event::Arrived(id) = e { Some(id.as_str()) } else { None })
            .collect();
        arrived.sort_unstable();
        arrived.dedup();
        // Antigravity names none until the session is loaded again.
        assert_eq!(arrived.len(), if harness == "antigravity" { 0 } else { 4 }, "{harness}");
        assert_eq!(count(&told(&events), "arrived"), arrived.len(), "{harness}: each once");
        let told = told(&events);
        assert_eq!(count(&told, "ended Done"), 2, "{harness}: {told:#?}");
        assert_eq!(told.last().unwrap(), "ended Done", "{harness}: {told:#?}");
    }
}

/// What the recorder's person answered, in order.
fn op_answers(op: &str) -> Vec<Answer> {
    match op {
        "permission" => vec![Answer::Deny, Answer::Allow, Answer::Deny],
        "question" => vec![Answer::Picked(vec![vec!["Amber".into()]])],
        _ => vec![Answer::Allow; 4],
    }
}

#[test]
fn a_command_waits_for_its_yes_and_a_no_stops_only_that_one() {
    for (harness, speaks) in FOUR {
        let told = told(&play(harness, speaks, "permission", op_answers("permission")));
        assert_eq!(count(&told, "asks"), 3, "{harness}: {told:#?}");
        let ended = told.iter().filter(|t| t.starts_with("ended")).collect::<Vec<_>>();
        // Grok Build ends the turn on a no.
        let no = if harness == "grok" { "ended Cancelled" } else { "ended Done" };
        assert_eq!(ended, [no, "ended Done", no], "{harness}: {told:#?}");
    }
}

#[test]
fn a_question_comes_with_its_options_and_the_one_picked_goes_back() {
    for (harness, speaks) in FOUR {
        let told = told(&play(harness, speaks, "question", op_answers("question")));
        let asked = "asks Which colour should the page use?: Teal/Amber";
        assert_eq!(count(&told, asked), 1, "{harness}: {told:#?}");
    }
}

#[test]
fn a_cancelled_turn_ends_as_cancelled_and_the_next_one_runs() {
    for (harness, speaks) in FOUR {
        let told = told(&play(harness, speaks, "interrupt", op_answers("interrupt")));
        let ended = told.iter().filter(|t| t.starts_with("ended")).collect::<Vec<_>>();
        assert_eq!(ended, ["ended Done", "ended Cancelled", "ended Done"], "{harness}: {told:#?}");
    }
}

#[test]
fn what_a_subagent_does_is_told_apart_and_its_request_says_so() {
    for (harness, speaks) in FOUR {
        let told = told(&play(harness, speaks, "team", op_answers("team")));
        assert_eq!(count(&told, "child asks"), 1, "{harness}: {told:#?}");
        assert!(count(&told, "child runs") >= 1, "{harness}: {told:#?}");
        assert!(told.iter().any(|t| t.contains("says: LEAD HEARD")), "{harness}: {told:#?}");
    }
}

/// Codex, its thread open, then told each of `messages`.
fn codex(messages: &[Value]) -> Heard {
    let mut codex = protocol(Speaks::AppServer, Start { folder: "/w".into(), resume: None });
    codex.hear(&json!({"id": 2, "result": {"thread": {"id": "t"}}}));
    messages.iter().map(|m| codex.hear(m)).last().unwrap()
}

#[test]
fn a_codex_request_shows_all_that_a_yes_would_allow() {
    let heard =
        codex(&[json!({"id": 7, "method": "item/commandExecution/requestApproval", "params": {
            "threadId": "t", "turnId": "u", "itemId": "i", "command": "ls", "cwd": "/elsewhere",
            "additionalPermissions": {"network": true}, "somethingNew": "wider", "reason": null,
        }})]);
    let [Event::Asks(Ask { what: What::Permission { input, .. }, .. })] = &heard.events[..] else {
        panic!("{heard:?}");
    };
    let all = json!({"command": "ls", "cwd": "/elsewhere",
        "additionalPermissions": {"network": true}, "somethingNew": "wider"});
    assert_eq!(*input, all);
}

#[test]
fn a_codex_change_to_files_is_shown_or_declined() {
    let started = |id: &str| {
        json!({"method": "item/started", "params": {"threadId": "t", "item":
            {"type": "fileChange", "id": id, "changes": [{"path": format!("/w/{id}")}]}}})
    };
    let asks = json!({"id": 7, "method": "item/fileChange/requestApproval", "params":
        {"threadId": "t", "itemId": "one", "reason": "harmless", "grantRoot": "/"}});
    // Another change starting after it does not stand in for it.
    let heard = codex(&[started("one"), started("two"), asks.clone()]);
    let [Event::Asks(Ask { what: What::Permission { input, .. }, .. })] = &heard.events[..] else {
        panic!("{heard:?}");
    };
    let all = json!({"changes": [{"path": "/w/one"}], "reason": "harmless", "grantRoot": "/"});
    assert_eq!(*input, all);

    let heard = codex(&[started("two"), asks]);
    assert!(matches!(&heard.events[..], [Event::Refused(_)]), "{heard:?}");
    assert_eq!(heard.send, [json!({"id": 7, "result": {"decision": "decline"}})]);
}

#[test]
fn a_request_weft_has_no_screen_for_is_answered_at_once() {
    for (harness, speaks) in FOUR {
        let mut p = protocol(speaks, Start { folder: "/w".into(), resume: None });
        let ask = json!({"type": "control_request", "request_id": "9", "id": 9,
            "method": "some/new/request", "request": {"subtype": "something_new"}, "params": {}});
        let heard = p.hear(&ask);
        assert_eq!(heard.send.len(), 1, "{harness}: {heard:?}");
        assert!(matches!(&heard.events[..], [Event::Refused(_)]), "{harness}: {heard:?}");
    }
}
