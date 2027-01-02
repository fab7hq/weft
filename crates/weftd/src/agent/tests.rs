//! The adapters against what the real harnesses said, recorded in HostLab
//! with a scripted model and cut to the messages that matter
//! (`tests/fixtures/agent/`).

use std::collections::VecDeque;
use std::sync::mpsc::channel;

use serde_json::{Value, json};

use super::*;

/// The call that opens an ACP session.
const SESSION: u64 = 2;

const FOUR: [&str; 4] = ["claude-code", "codex", "grok", "antigravity"];

fn speaking_of(harness: &str) -> Headless {
    Headless::of(&weft_core::harness::fixture::file(harness)["headless"]).expect("its [headless]")
}

/// The harness's protocol, as its own harness file declares it.
fn speaking(harness: &str, folder: PathBuf) -> Box<dyn Protocol> {
    speaking_to(harness, folder, false)
}

fn speaking_to(harness: &str, folder: PathBuf, only_lists: bool) -> Box<dyn Protocol> {
    let how = speaking_of(harness);
    let own_model = how.own_model.as_ref().map(|_| "Two (High)".into());
    protocol(
        &how,
        Start { folder, resume: None, env: Vec::new(), words: Vec::new(), only_lists },
        own_model,
    )
}

fn recording(harness: &str, op: &str) -> Vec<Value> {
    let root = env!("CARGO_MANIFEST_DIR");
    let text = std::fs::read_to_string(format!("{root}/tests/fixtures/agent/{harness}-{op}.jsonl"));
    text.unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

/// A message without what its sender may choose: how it names itself.
fn sent(mut v: Value) -> Value {
    // The recordings are from before Weft asked to be told of a turn's end.
    if let Some(request) = v.get_mut("request").and_then(Value::as_object_mut) {
        request.remove("hooks");
    }
    if let Some(params) = v.get_mut("params").and_then(Value::as_object_mut) {
        params.remove("clientInfo");
        params.remove("clientUserMessageId");
        // Weft's id of the prompt, which Grok Build takes and names it by.
        params.remove("_meta");
        // Asked for by the recorder in one prompt: Codex has no questions without it.
        params.remove("collaborationMode");
    }
    v
}

/// Asks about the harness, not the session: the recordings are from before
/// Weft did.
fn asks_about(v: &Value) -> bool {
    v["id"].is_string() || v["request_id"] == "settings"
}

/// Plays a recording: what the harness said goes in, and what was sent to it
/// then must be what the adapter sends now. `answers` are the person's, in
/// order. Returns every event.
fn play(harness: &str, op: &str, answers: Vec<Answer>) -> Vec<Event> {
    let lines = recording(harness, op);
    let folder = match &lines.iter().find(|l| l["v"]["params"]["cwd"].is_string()) {
        Some(l) => l["v"]["params"]["cwd"].as_str().unwrap().into(),
        None => PathBuf::new(),
    };
    let mut p = speaking(harness, folder);
    let mut out: VecDeque<Value> = p.open().into();
    let mut answers: VecDeque<Answer> = answers.into();
    let (mut events, mut open, mut prompts) = (Vec::new(), VecDeque::new(), 0);
    let ended = lines.clone();
    // The id a prompt had there, as its answer names it.
    let named = |call: &Value| {
        let answer = ended.iter().find(|l| l["way"] == "in" && l["v"]["id"] == *call)?;
        answer["v"]["result"]["_meta"]["promptId"].as_str().map(str::to_string)
    };
    for line in lines {
        let v = &line["v"];
        if line["way"] == "in" {
            let heard = p.hear(v);
            out.extend(heard.send.into_iter().filter(|v| !asks_about(v)));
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
            let id = id.map(str::to_string).or_else(|| named(&v["id"]));
            let id = id.unwrap_or(format!("prompt-{prompts}"));
            out.extend(p.prompt(&id, said, &[]));
        } else if v.get("method").is_none() && v["type"] != "control_request" {
            let ask = open.pop_front().expect("a request to answer");
            out.push_back(p.answer(&ask, &answers.pop_front().expect("an answer to it")));
        } else if v["method"] == "session/load" {
            out.extend(p.past(channel().0));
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
    let mut running: Vec<&Running> = Vec::new();
    let mut talking = false;
    for e in events {
        let by = |c: &Option<String>| if c.is_some() { "child " } else { "" };
        let line = match e {
            Event::Words { text, .. } if talking => {
                told.last_mut().unwrap().push_str(text);
                continue;
            }
            Event::Words { text, child } => format!("{}says: {text}", by(child)),
            Event::Thinking { child, .. } => format!("{}thinks", by(child)),
            Event::Session(_) => "session".into(),
            Event::Ready => "ready".into(),
            Event::Arrived(_) => "arrived".into(),
            Event::Next => "next".into(),
            Event::NotTaken(_) => "not taken".into(),
            Event::Tool { child, .. } => format!("{}runs", by(child)),
            Event::ToolEnded { ok, child, .. } => format!("{}ran {ok}", by(child)),
            Event::Asks(a) => match &a.what {
                What::Permission { .. } => format!("{}asks", by(&a.child)),
                What::Questions(q) => format!("asks {}: {}", q[0].text, {
                    let labels: Vec<&str> = q[0].options.iter().map(|o| o.label.as_str()).collect();
                    labels.join("/")
                }),
            },
            Event::Ended(how) => format!("ended {how:?}"),
            Event::Refused(why) => format!("refused {why}"),
            Event::Printed(..) | Event::Task { .. } => continue,
            Event::Models(_) | Event::Context(_) | Event::Limits(_) | Event::Listed(_) => continue,
            Event::Goal(going) => format!("goal {going}"),
            Event::SignedOut => "signed out".into(),
            Event::HooksToReview(n) => format!("{n} hooks to review"),
            Event::Gone(_) => "gone".into(),
            Event::Woke(_) => "woke".into(),
            Event::Began(r) => {
                running.retain(|was| was.id != r.id);
                running.push(r);
                match r.kind {
                    Kind::Agent => "child works".into(),
                    Kind::Command => format!("left {}", r.name),
                    Kind::Wake => format!("wakes at {}", r.at.unwrap()),
                }
            }
            Event::Over(id, _) => {
                let Some(at) = running.iter().position(|r| r.id == *id) else { continue };
                match running.remove(at).kind {
                    Kind::Agent => "child rests".into(),
                    Kind::Command => "left no more".into(),
                    Kind::Wake => "wakes no more".into(),
                }
            }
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
    for harness in FOUR {
        let told = told(&play(harness, "stream", op_answers("stream")));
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
/// the harness says it holds each, Antigravity by its answer alone, and is at
/// rest twice.
#[test]
fn prompts_sent_during_a_turn_arrive_and_the_turn_ends_once_all_are_answered() {
    for harness in FOUR {
        let events = play(harness, "arrival", Vec::new());
        let mut arrived: Vec<&str> = events
            .iter()
            .filter_map(|e| if let Event::Arrived(id) = e { Some(id.as_str()) } else { None })
            .collect();
        arrived.sort_unstable();
        arrived.dedup();
        assert_eq!(arrived.len(), 4, "{harness}");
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
    for harness in FOUR {
        let told = told(&play(harness, "permission", op_answers("permission")));
        assert_eq!(count(&told, "asks"), 3, "{harness}: {told:#?}");
        let ended = told.iter().filter(|t| t.starts_with("ended")).collect::<Vec<_>>();
        // Grok Build ends the turn on a no.
        let no = if harness == "grok" { "ended Cancelled" } else { "ended Done" };
        assert_eq!(ended, [no, "ended Done", no], "{harness}: {told:#?}");
    }
}

#[test]
fn a_question_comes_with_its_options_and_the_one_picked_goes_back() {
    for harness in FOUR {
        let told = told(&play(harness, "question", op_answers("question")));
        let asked = "asks Which colour should the page use?: Teal/Amber";
        assert_eq!(count(&told, asked), 1, "{harness}: {told:#?}");
    }
}

/// The harness's first request of a recording, heard by its adapter.
fn first_request(harness: &str, op: &str) -> (Box<dyn Protocol>, Ask) {
    let mut p = speaking(harness, "/w".into());
    for line in recording(harness, op).iter().filter(|l| l["way"] == "in") {
        for event in p.hear(&line["v"]).events {
            if let Event::Asks(ask) = event {
                return (p, ask);
            }
        }
    }
    panic!("{harness} asks nothing in {op}");
}

#[test]
fn the_persons_own_words_answer_a_question_where_each_harness_reads_them() {
    let own = Answer::Picked(vec![vec!["Plum".into()]]);
    let read = |harness: &str| {
        let (mut p, ask) = first_request(harness, "question");
        p.answer(&ask, &own)
    };
    let asked = "Which colour should the page use?";
    let claude = &read("claude-code")["response"]["response"]["updatedInput"]["answers"];
    assert_eq!(claude[asked], "Plum");
    let codex = read("codex");
    let codex = codex["result"]["answers"].as_object().unwrap();
    assert_eq!(codex.values().next().unwrap()["answers"], json!(["Plum"]));
    assert_eq!(read("grok")["result"]["answers"][asked], json!(["Plum"]));
    // Its form has a field beside each question for them.
    assert_eq!(read("antigravity")["result"]["content"], json!({"q1_other": "Plum"}));
}

/// Each harness's file says where a request holds its command, and that what
/// is only said of it is no part of what a yes allows.
#[test]
fn a_requests_command_is_what_a_yes_allows() {
    for harness in FOUR {
        let request = speaking_of(harness).request;
        let What::Permission { input, .. } = first_request(harness, "permission").1.what else {
            panic!("{harness}");
        };
        let command = request.command(&input).unwrap_or_else(|| panic!("{harness}: {input}"));
        assert!(command.contains("/etc/hostname"), "{harness}: {command}");
        let allows = request.allows(&input).to_string();
        assert!(allows.contains("/etc/hostname"), "{harness}: {allows}");
        assert!(!allows.contains("Run the step"), "{harness}: {allows}");
        assert!(!allows.contains("The step writes"), "{harness}: {allows}");
    }
}

#[test]
fn a_cancelled_turn_ends_as_cancelled_and_the_next_one_runs() {
    for harness in FOUR {
        let told = told(&play(harness, "interrupt", op_answers("interrupt")));
        let ended = told.iter().filter(|t| t.starts_with("ended")).collect::<Vec<_>>();
        assert_eq!(ended, ["ended Done", "ended Cancelled", "ended Done"], "{harness}: {told:#?}");
    }
}

/// The one it is listed by while it runs, so that its request goes with it.
#[test]
fn a_subagents_request_names_it_as_what_runs_does() {
    let mut p = speaking("claude-code", PathBuf::new());
    let lines = recording("claude-code", "subagent");
    let begun = lines.iter().find(|l| l["v"]["task_type"] == "local_agent").unwrap();
    let began = p.hear(&begun["v"]).events;
    let of = |e: &Event| if let Event::Began(r) = e { Some(r.id.clone()) } else { None };
    let agent = began.iter().find_map(of).unwrap();
    let asked = json!({"type": "control_request", "request_id": "r1", "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "ls"},
        "agent_id": begun["v"]["task_id"]}});
    let events = p.hear(&asked).events;
    let asks = |e: &Event| if let Event::Asks(ask) = e { ask.child.clone() } else { None };
    assert_eq!(events.iter().find_map(asks), Some(agent));
}

/// A command left running ended, and the harness went on by itself.
#[test]
fn a_turn_the_harness_began_itself_is_ended_as_any_other() {
    for (harness, ends) in
        [("claude-code", "/request/subtype"), ("grok", "/method"), ("antigravity", "/method")]
    {
        let mut p = speaking(harness, PathBuf::new());
        for line in recording(harness, "left") {
            p.hear(&line["v"]);
        }
        let sent = p.cancel();
        let how = sent[0].pointer(ends).and_then(Value::as_str);
        assert!(matches!(how, Some("interrupt" | "session/cancel")), "{harness}: {sent:?}");
    }
}

#[test]
fn what_a_subagent_does_is_told_apart_and_its_request_says_so() {
    for harness in FOUR {
        let told = told(&play(harness, "team", op_answers("team")));
        assert_eq!(count(&told, "child asks"), 1, "{harness}: {told:#?}");
        assert!(count(&told, "child runs") >= 1, "{harness}: {told:#?}");
        assert!(told.iter().any(|t| t.contains("says: LEAD HEARD")), "{harness}: {told:#?}");
    }
}

/// Every event of what the harness said in a recording.
fn heard(harness: &str, op: &str) -> Vec<Event> {
    let mut p = speaking(harness, PathBuf::new());
    recording(harness, op).iter().flat_map(|l| p.hear(&l["v"]).events).collect()
}

#[test]
fn a_subagent_is_at_work_from_its_start_to_its_end() {
    for harness in ["claude-code", "codex", "grok"] {
        let told = told(&heard(harness, "subagent"));
        let at = |line: &str| told.iter().position(|t| t == line);
        let (works, rests) = (at("child works"), at("child rests"));
        assert!(works.is_some() && works < rests, "{harness}: {told:#?}");
        assert_eq!((count(&told, "child works"), count(&told, "child rests")), (1, 1), "{harness}");
    }
    // Claude Code ends the lead's turn while its subagent still works.
    let claude = told(&heard("claude-code", "subagent"));
    let at = |line: &str| claude.iter().position(|t| t == line).unwrap();
    let meanwhile = &claude[at("child works")..at("child rests")];
    assert!(meanwhile.contains(&"ended Done".to_string()), "{claude:#?}");
    // Antigravity answers the prompt only once its subagent is done, so its
    // turn holds the subagent's work.
    let lines = recording("antigravity", "subagent");
    let child = |l: &Value| {
        l["v"]["params"]["update"]["toolCallId"].as_str().is_some_and(|id| id.contains(':'))
    };
    let last_child = lines.iter().rposition(child);
    let answered = lines.iter().rposition(|l| l["v"]["result"]["stopReason"].is_string());
    assert!(last_child.is_some() && last_child < answered);
    let told = told(&play("antigravity", "team", op_answers("team")));
    let at = |line: &str| told.iter().position(|t| t == line);
    assert!(at("child works").is_some() && at("child works") < at("child rests"), "{told:#?}");
    assert!(at("child rests") < at("ended Done"), "{told:#?}");
}

/// What it is started for is told as it begins, how it ended as it does, and
/// what it does and says carries the id it began with.
#[test]
fn a_subagent_has_a_name_and_an_end_and_its_steps_are_its_own() {
    for (harness, name, how) in [
        ("claude-code", "One step", Some(How::Finished)),
        ("codex", "Do the step. CASE:child FILE=/var/tmp/codex-child", Some(How::Finished)),
        ("grok", "One step", Some(How::Finished)),
        ("antigravity", "Step worker", None),
    ] {
        let events = match harness {
            "claude-code" => heard(harness, "subagent"),
            _ => play(harness, "team", op_answers("team")),
        };
        let began = events.iter().find_map(|e| match e {
            Event::Began(r) if r.kind == Kind::Agent => Some(r.clone()),
            _ => None,
        });
        let began = began.expect(harness);
        assert_eq!(began.name, name, "{harness}");
        let over = events.iter().find_map(|e| match e {
            Event::Over(id, how) if *id == began.id => Some(*how),
            _ => None,
        });
        assert_eq!(over, Some(how), "{harness}");
        let asked = events.iter().find_map(|e| match e {
            Event::Task { child, text } if *child == began.id => Some(text.as_str()),
            _ => None,
        });
        let asked = asked.unwrap_or_else(|| panic!("{harness}: its task is not told"));
        assert!(asked.contains("CASE:"), "{harness}: {asked}");
        let of = |e: &Event| match e {
            Event::Tool { child, .. } | Event::Words { child, .. } => child.clone(),
            Event::Asks(ask) => ask.child.clone(),
            _ => None,
        };
        let children: Vec<_> = events.iter().filter_map(of).collect();
        assert!(!children.is_empty(), "{harness}");
        assert!(children.iter().all(|c| *c == began.id), "{harness}: {children:?}");
    }
    let one = heard("codex", "leaves").into_iter().find_map(|e| match e {
        Event::Began(r) => Some(r.name),
        _ => None,
    });
    assert_eq!(one.as_deref(), Some("step"));
}

/// Two calls started a subagent before either did a thing: which one works is
/// not said, and none is given its steps.
#[test]
fn a_step_of_one_of_two_subagents_is_not_given_to_either() {
    let mut p = speaking("antigravity", PathBuf::new());
    let mut call = |id: &str, name: &str| {
        let input = json!({"Role": id, "Prompt": "Look"});
        let update = json!({"sessionUpdate": "tool_call", "toolCallId": id, "name": name, "rawInput": input});
        let params = json!({"update": update});
        p.hear(&json!({"method": "session/update", "params": params})).events
    };
    call("one", "invoke_subagent");
    call("two", "invoke_subagent");
    let steps = call("9b53:three", "run_command");
    let [Event::Tool { child: Some(child), .. }] = steps.as_slice() else { panic!("{steps:?}") };
    assert_eq!(child, "9b53");
}

/// Recorded: a tool is told by its own name, whatever the title of its call
/// says, and the harness's file says what a person calls it.
#[test]
fn a_tool_is_told_by_its_name_and_not_by_the_title_of_its_call() {
    for (harness, ops) in [
        ("grok", ["permission", "left", "subagent"]),
        ("antigravity", ["permission", "left", "subagent"]),
    ] {
        let names = speaking_of(harness).tools;
        for op in ops {
            let events = heard(harness, op);
            let told = events.iter().filter_map(|e| match e {
                Event::Tool { name, .. } => Some(name),
                _ => None,
            });
            let told: Vec<_> = told.collect();
            assert!(!told.is_empty(), "{harness} {op}");
            let unnamed: Vec<_> = told.iter().filter(|n| !names.contains_key(**n)).collect();
            assert!(unnamed.is_empty(), "{harness} {op}: {unnamed:?}");
        }
    }
}

/// Recorded as each was stopped alone, by the harness's own call: what the
/// adapter asks for is what was asked there, and the end is told after it.
#[test]
fn one_thing_that_runs_is_stopped_alone_where_its_harness_can() {
    for harness in ["claude-code", "codex", "grok"] {
        for op in ["stop-agent", "stop-command"] {
            let mut p = speaking(harness, PathBuf::new());
            let (mut asked, mut wanted) = (Vec::new(), Vec::new());
            let (mut runs, mut over) = (None, None);
            for line in recording(harness, op) {
                let v = &line["v"];
                if line["way"] == "out" {
                    let one: &Running = runs.as_ref().expect("it runs");
                    assert!(one.stops, "{harness} {op}");
                    if asked.is_empty() {
                        asked = p.stop(&one.id);
                    }
                    wanted.push(v.clone());
                    continue;
                }
                for event in p.hear(v).events {
                    match event {
                        Event::Began(r) if runs.is_none() => runs = Some(r),
                        Event::Over(id, how) if runs.as_ref().is_some_and(|r| r.id == id) => {
                            assert!(!asked.is_empty(), "{harness} {op}: over before its stop");
                            over = Some(how);
                        }
                        _ => {}
                    }
                }
            }
            let named = |all: Vec<Value>| -> Vec<Value> {
                let what = |v: Value| json!([v["method"], v["params"], v["request"]]);
                all.into_iter().map(what).collect()
            };
            assert_eq!(named(asked), named(wanted), "{harness} {op}");
            let how = over.unwrap_or_else(|| panic!("{harness} {op}: no end told"));
            if op == "stop-agent" {
                assert_eq!(how, Some(How::Stopped), "{harness}");
            }
        }
    }
    // Antigravity has no way to: nothing is asked, and its row offers none.
    let events = heard("antigravity", "team");
    let agent = events.iter().find_map(|e| match e {
        Event::Began(r) => Some(r.clone()),
        _ => None,
    });
    let agent = agent.expect("its subagent");
    assert!(!agent.stops);
    assert!(speaking("antigravity", PathBuf::new()).stop(&agent.id).is_empty());
}

/// A command that printed a line every 3 s, left running.
#[test]
fn what_a_command_left_running_prints_is_told_until_it_is_over() {
    for harness in ["claude-code", "codex", "grok"] {
        let mut p = speaking(harness, PathBuf::new());
        let (mut said, mut runs) = (Vec::new(), None);
        for line in recording(harness, "prints") {
            for event in p.hear(&line["v"]).events {
                match event {
                    Event::Began(r) => runs = Some(r.id),
                    Event::Over(id, _) if runs.as_ref() == Some(&id) => runs = None,
                    _ => {}
                }
            }
            for (id, print) in p.printed() {
                assert_eq!(Some(&id), runs.as_ref(), "{harness}");
                said.push(print);
            }
        }
        assert_eq!((runs, p.printed()), (None, Vec::new()), "{harness}");
        match said.pop().expect(harness) {
            Print::File(path) => assert!(path.ends_with("tasks/bctx4l2bt.output"), "{harness}"),
            Print::Said(text) => {
                assert_eq!(weft_core::session::last_printed(&text), "line 5", "{harness}");
            }
        }
    }
}

/// As `heard`, in a session with one prompt sent.
fn heard_prompted(harness: &str, op: &str) -> Vec<Event> {
    let mut p = speaking(harness, PathBuf::new());
    p.open();
    if harness == "grok" || harness == "antigravity" {
        p.hear(&json!({"id": 1, "result": {}}));
    }
    let mut events = Vec::new();
    for line in recording(harness, op) {
        events.extend(p.hear(&line["v"]).events);
        if line["v"]["result"]["sessionId"].is_string() {
            p.prompt("one", "Go on", &[]);
        }
    }
    events
}

#[test]
fn its_own_list_of_steps_is_told_with_how_each_stands() {
    for (harness, last) in [
        ("claude-code", vec![("Read it", Is::Done), ("Write it", Is::Now)]),
        ("codex", vec![("Read it", Is::Done), ("Write it", Is::Now)]),
        ("grok", vec![("Read it", Is::Done), ("Write it", Is::Now)]),
        ("antigravity", vec![("Read it", Is::Done), ("Write it", Is::Now), ("Check it", Is::ToDo)]),
    ] {
        let told = heard_prompted(harness, "list").into_iter().rev().find_map(|e| match e {
            Event::Listed(list) => Some(list),
            _ => None,
        });
        let told = told.expect(harness);
        let told: Vec<_> = told.iter().map(|l| (l.text.as_str(), l.is)).collect();
        assert_eq!(told, last, "{harness}");
    }
}

#[test]
fn how_full_the_conversation_is_is_told_with_what_it_can_hold() {
    for (harness, used, size) in [
        ("claude-code", 1000, 65_536),
        ("codex", 1020, 258_400),
        ("grok", 1020, 65_536),
        ("antigravity", 1020, 1_048_576),
    ] {
        let told = heard_prompted(harness, "list").into_iter().rev().find_map(|e| match e {
            Event::Context(context) => Some(context),
            _ => None,
        });
        assert_eq!(told.expect(harness), Some(Context { used, size }), "{harness}");
    }
    // Nothing is kept of what was said before the conversation was made shorter.
    let mut p = speaking("claude-code", PathBuf::new());
    let shorter = p.hear(&json!({"type": "system", "subtype": "compact_boundary"})).events;
    assert_eq!(shorter, [Event::Context(None)]);
}

/// What is left of a plan is asked for, never read from what an app says by
/// itself, which tells some limits and not others.
#[test]
fn what_is_left_of_a_plan_is_asked_for_and_its_answer_told_as_it_came() {
    let answer = json!({"any": "shape"});
    let mut p = speaking("claude-code", PathBuf::new());
    let asked = &p.limits()[0];
    assert_eq!(asked["request"], json!({"subtype": "get_usage"}));
    let said = |subtype: &str, response: &Value| {
        let of =
            json!({"subtype": subtype, "request_id": asked["request_id"], "response": response});
        json!({"type": "control_response", "response": of})
    };
    assert_eq!(p.hear(&said("success", &answer)).events, [Event::Limits(answer.clone())]);
    assert_eq!(p.hear(&said("error", &Value::Null)).events, [], "nothing of the person's");

    let mut p = speaking("codex", PathBuf::new());
    let asked = &p.limits()[0];
    assert_eq!(asked["method"], "account/rateLimits/read");
    let said = json!({"id": asked["id"], "result": answer});
    assert_eq!(p.hear(&said).events, [Event::Limits(answer)]);
    let no = json!({"id": asked["id"], "error": {"code": -32600, "message": "no plan"}});
    assert_eq!(p.hear(&no).events, []);

    for harness in ["antigravity", "grok"] {
        assert!(speaking(harness, PathBuf::new()).limits().is_empty(), "{harness}");
    }
}

#[test]
fn a_subagents_end_told_after_its_leads_turn_starts_no_turn() {
    let told = told(&heard("codex", "leaves"));
    let at = |line: &str| told.iter().position(|t| t == line).unwrap();
    assert!(at("ended Done") < at("child rests"), "{told:#?}");
    assert_eq!(count(&told[at("ended Done")..], "runs"), 0, "{told:#?}");
}

/// As `heard`, with what the harness answered the recorder's own question
/// given to the adapter's, which asks it at the same place.
fn heard_asking(harness: &str, op: &str) -> Vec<Event> {
    let mut p = speaking(harness, PathBuf::new());
    let (mut events, mut asked) = (Vec::new(), None);
    for line in recording(harness, op).iter().filter(|l| l["way"] == "in") {
        let mut v = line["v"].clone();
        if v["result"]["data"].is_array() {
            v["id"] = asked.take().expect("it asked what was left");
        }
        let heard = p.hear(&v);
        let left = heard.send.iter().find(|s| s["method"] == "thread/backgroundTerminals/list");
        asked = left.map(|s| s["id"].clone()).or(asked);
        events.extend(heard.events);
    }
    events
}

/// A command of 25 s, left running as the turn that started it ends.
#[test]
fn a_command_left_running_is_told_before_its_turn_ends_and_until_it_is_done() {
    for harness in ["claude-code", "codex", "grok"] {
        let told = told(&heard_asking(harness, "left"));
        let left: Vec<usize> = (0..told.len())
            .filter(|&i| told[i].starts_with("left sleep 25; date > /tmp"))
            .collect();
        let at = |line: &str| told.iter().position(|t| t == line);
        let done = told.iter().rposition(|t| t == "left no more");
        assert!(!left.is_empty() && *left.last().unwrap() < done.unwrap(), "{harness}: {told:#?}");
        let first = told.iter().position(|t| t.starts_with("left ")).unwrap();
        assert!(first < at("ended Done").unwrap(), "{harness}: {told:#?}");
        assert!(at("ended Done") < done, "{harness}: {told:#?}");
    }
    // Antigravity answers the prompt only once its command is done, so its
    // turn holds the command.
    let lines = recording("antigravity", "left");
    let done = lines.iter().rposition(|l| l["v"]["params"]["update"]["status"] == "completed");
    let answered = lines.iter().rposition(|l| l["v"]["result"]["stopReason"].is_string());
    assert!(done.is_some() && done < answered);
}

/// Recorded with a command it was told to run beside its turn. Its turn ends
/// with the call not done; once the command is, it begins a turn of its own,
/// whose end its hook alone tells.
#[test]
fn a_command_whose_call_outlives_its_turn_is_left_running_until_the_call_is_done() {
    let play = |op: &str| {
        let mut p = speaking("antigravity", PathBuf::new());
        p.open();
        p.hear(&json!({"id": 1, "result": {}}));
        p.hear(&json!({"id": 2, "result": {"sessionId": "none"}}));
        p.prompt("p1", "Go on.", &[]);
        let mut told: Vec<String> = Vec::new();
        for line in recording("antigravity", op) {
            if line["way"] == "out" {
                p.cancel();
                continue;
            }
            let mut v = line["v"].clone();
            if v["params"]["sessionId"].is_string() {
                v["params"]["sessionId"] = json!("none");
            }
            for event in p.hear(&v).events {
                told.extend(match event {
                    Event::Began(r) => {
                        assert!(r.stops);
                        assert_eq!(p.runs(), [(r.id, r.name.clone())]);
                        Some(format!("left {}", r.name))
                    }
                    Event::Over(_, how) => Some(format!("over {how:?}")),
                    Event::Ended(how) => {
                        assert_eq!(p.rests(), [], "its hook tells of the same end");
                        Some(format!("ended {how:?}"))
                    }
                    Event::Words { text, .. } => Some(text.trim().to_string()),
                    _ => None,
                });
            }
        }
        (told, p.rests(), p.rests())
    };
    let left = "left date > began.txt; sleep 8; date > done.txt";
    let (told, over, again) = play("leaves");
    let all = ["It runs.", left, "ended Done", "over Some(Finished)", "All of it is done."];
    assert_eq!(told, all);
    assert_eq!((over, again), (vec![Event::Ended(End::Done)], vec![]));
    let (told, over, _) = play("leaves-stopped");
    assert_eq!(told, ["It runs.", left, "ended Done", "over Some(Stopped)"]);
    assert_eq!(over, [], "no turn followed");
}

/// Grok Build says that its commands ended and began again each time the
/// session is loaded, as reading its past does: the command itself goes on.
#[test]
fn a_command_goes_on_as_its_sessions_past_is_read() {
    let told = told(&heard("grok", "left"));
    let of: Vec<&str> = told
        .iter()
        .filter(|t| t.starts_with("left"))
        .map(|t| if t == "left no more" { "over" } else { "left" })
        .collect();
    assert_eq!(of, ["left", "over", "left", "over"], "{told:#?}");
}

/// Where the app says how a command ended, so does Weft.
#[test]
fn a_command_left_running_ends_as_its_app_says() {
    use How::*;
    let recorded = [
        ("claude-code", "left", Finished),
        ("claude-code", "stop-command", Stopped),
        ("grok", "left", Finished),
        ("grok", "stop-command", Stopped),
    ];
    for (harness, op, how) in recorded {
        let events = heard(harness, op);
        let commands: Vec<&String> = events
            .iter()
            .filter_map(|e| match e {
                Event::Began(r) if r.kind == Kind::Command => Some(&r.id),
                _ => None,
            })
            .collect();
        let last = events.iter().rev().find_map(|e| match e {
            Event::Over(id, how) if commands.contains(&id) => Some(*how),
            _ => None,
        });
        assert_eq!(last, Some(Some(how)), "{harness} {op}");
    }
}

/// What happened beside the turn in a recording that has the harness's hooks
/// and the times: each a line, the times in seconds since it began.
fn beside(harness: &str, op: &str) -> Vec<String> {
    let lines = recording(harness, op);
    let began = lines[0]["at"].as_i64().unwrap();
    let hooks =
        weft_core::signal::Signal::of(&weft_core::harness::fixture::file(harness)["signal"]);
    let mut p = speaking(harness, PathBuf::new());
    p.open();
    if lines[0]["v"]["jsonrpc"].is_string() {
        let id = &lines[0]["v"]["params"]["sessionId"];
        p.hear(&json!({"id": 1, "result": {}}));
        p.hear(&json!({"id": SESSION, "result": {"sessionId": id}}));
    }
    let (mut told, mut names) = (Vec::new(), std::collections::HashMap::new());
    for line in lines {
        crate::turns::PLAYED.set(line["at"].as_i64());
        let v = &line["v"];
        let events = match line["way"].as_str().unwrap() {
            "in" => p.hear(v).events,
            "hook" => {
                let hook = line["hook"].as_str().unwrap();
                let sent = hooks.as_ref().unwrap().sent(harness, hook, v);
                sent.map(|s| p.hooked(&s)).unwrap_or_default()
            }
            _ if v["method"] == "session/cancel" => {
                p.cancel();
                continue;
            }
            _ => {
                p.prompt("p1", v["params"]["prompt"][0]["text"].as_str().unwrap(), &[]);
                continue;
            }
        };
        let after = |at: i64| (at - began) / 1000;
        told.extend(events.into_iter().filter_map(|e| match e {
            Event::Began(r) => {
                names.insert(r.id, r.name.clone());
                let at = r.at.map_or(String::new(), |at| format!(" at {}", after(at)));
                Some(format!("{} goes on{at}", r.name))
            }
            Event::Over(id, how) => Some(format!("{} is over {how:?}", names[&id])),
            Event::Woke(id) => Some(format!("{} woke it", names[&id])),
            Event::Tool { child: Some(c), input, .. } => {
                Some(format!("{} runs {}", names[&c], input["CommandLine"].as_str().unwrap()))
            }
            Event::Arrived(_) => Some("arrived".into()),
            Event::Ended(how) => Some(format!("ended {how:?}")),
            _ => None,
        }));
    }
    crate::turns::PLAYED.set(None);
    told
}

/// Antigravity says no more of a subagent than the call that started it: its
/// hooks do.
#[test]
fn each_subagent_at_once_is_told_by_what_it_does_and_how_it_ended() {
    assert_eq!(
        beside("antigravity", "two"),
        [
            "arrived",
            "First worker goes on",
            "Second worker goes on",
            "Second worker runs sleep 3; echo second",
            "First worker runs sleep 7; echo first",
            "Second worker is over Some(Failed)",
            "First worker is over Some(Finished)",
            "ended Done",
        ]
    );
    let told = beside("antigravity", "kills");
    let over = told.iter().filter(|t| t.contains("is over")).collect::<Vec<_>>();
    assert_eq!(over, ["Slow worker is over Some(Stopped)"], "{told:#?}");
}

/// The prompt is said to have arrived as its turn begins, not as it ends.
#[test]
fn a_timer_and_a_schedule_are_told_with_each_time_they_come() {
    let one = "It is time. CASE:woken-wake";
    let each = "It is time. CASE:woken-every";
    let line = |name: &str, rest: &str| format!("{name} {rest}");
    assert_eq!(
        beside("antigravity", "timer"),
        [
            "arrived".into(),
            line(one, "goes on at 60"),
            line(one, "woke it"),
            line(one, "is over None"),
            "ended Done".into()
        ]
    );
    let dropped = ["arrived".into(), line(one, "goes on at 50"), line(one, "is over None")];
    assert_eq!(beside("antigravity", "dropped")[..3], dropped);
    // Spread within its minute: its time is known once it came.
    assert_eq!(
        beside("antigravity", "every"),
        [
            "arrived".into(),
            line(each, "goes on"),
            line(each, "woke it"),
            line(each, "goes on at 115"),
            line(each, "woke it"),
            line(each, "is over None"),
            "ended Done".into()
        ]
    );
    let stands = "It is time. CASE:woken-standing";
    assert_eq!(
        beside("antigravity", "standing"),
        [
            "arrived".into(),
            line(stands, "goes on at 52"),
            "ended Done".into(),
            line(stands, "woke it"),
            line(stands, "goes on at 112"),
        ]
    );
}

/// Some models are given a pause by Codex, for up to twelve hours in a turn.
#[test]
fn a_pause_in_a_turn_is_told_with_its_end_until_it_is_over() {
    let told = told(&play("codex", "sleeps", Vec::new()));
    let at = |line: &str| told.iter().position(|t| t == line);
    let (sleeps, goes_on) = (at("wakes at 1798876229778"), at("wakes no more"));
    assert!(sleeps.is_some() && sleeps < goes_on && goes_on < at("ended Done"), "{told:#?}");

    let mut p = speaking("codex", PathBuf::new());
    p.open();
    p.hear(&json!({"id": 1, "result": {}}));
    p.hear(&json!({"id": 2, "result": {"thread": {"id": "t"}}}));
    let item = json!({"type": "sleep", "id": "s", "durationMs": 60_000, "startedAtMs": 1});
    let params = json!({"threadId": "t", "turnId": "u", "item": item});
    p.hear(&json!({"method": "item/started", "params": params}));
    let turn = json!({"threadId": "t", "turn": {"id": "u", "status": "interrupted"}});
    let over = p.hear(&json!({"method": "turn/completed", "params": turn})).events;
    assert_eq!(over, [Event::Over("s".into(), None), Event::Ended(End::Cancelled)]);
}

/// Claude Code says the next time of each schedule as a turn ends.
#[test]
fn a_schedule_that_repeats_is_told_with_its_next_time() {
    let told = beside("claude-code", "every");
    let times: Vec<_> = told.iter().filter_map(|t| t.split_once(" goes on")).map(|t| t.1).collect();
    assert_eq!(times.last(), Some(&" at 170"), "{told:#?}");
    assert_eq!(told.iter().filter(|t| t.ends_with("woke it")).count(), 2, "{told:#?}");
}

/// A wake that came is told from one that was taken back.
#[test]
fn a_wake_that_came_begins_a_turn() {
    let woke = |op: &str| count(&told(&heard("claude-code", op)), "woke");
    let came = ["wake", "schedule", "unset", "unschedule"].map(woke);
    assert_eq!(came, [1, 1, 0, 0]);
}

#[test]
fn a_wake_is_told_with_its_time_until_it_comes_or_is_taken_back() {
    let told_of = |op: &str| told(&heard("claude-code", op));
    let at = |told: &[String], line: &str| told.iter().position(|t| t == line).expect("told");
    let woke = told_of("wake");
    assert!(at(&woke, "wakes at 1798542720000") < at(&woke, "ended Done"), "{woke:#?}");
    assert!(at(&woke, "ended Done") < at(&woke, "wakes no more"), "{woke:#?}");
    let back = told_of("unset");
    assert!(at(&back, "wakes at 1798610700000") < at(&back, "wakes no more"), "{back:#?}");
    let came = told_of("schedule");
    assert!(at(&came, "wakes at 1798641720000") < at(&came, "ended Done"), "{came:#?}");
    assert!(at(&came, "ended Done") < at(&came, "wakes no more"), "{came:#?}");
    let dropped = told_of("unschedule");
    assert!(at(&dropped, "wakes at 1798709400000") < at(&dropped, "wakes no more"), "{dropped:#?}");
    let words = |op: &str| {
        heard("claude-code", op).into_iter().find_map(|e| match e {
            Event::Began(r) => Some(r.name),
            _ => None,
        })
    };
    assert_eq!(words("unschedule").as_deref(), Some("Look at the build again"));
    assert_eq!(words("schedule").as_deref(), Some("It is time. CASE:woken-cron"));
}

#[test]
fn a_turn_the_harness_begins_itself_as_a_subagent_ends_is_over_when_it_says_so() {
    let mut p = speaking("grok", PathBuf::new());
    p.open();
    let lines = recording("grok", "leaves");
    let (opened, rest) = lines.split_at(2);
    opened.iter().for_each(|l| drop(p.hear(&l["v"])));
    p.prompt("one", "Start one and leave. CASE:lead-leaves", &[]);
    let events: Vec<Event> = rest.iter().flat_map(|l| p.hear(&l["v"]).events).collect();
    let told = told(&events);
    assert_eq!(count(&told, "ended Done"), 2, "each turn of its own once: {told:#?}");
    assert_eq!(told.last().unwrap(), "ended Done", "{told:#?}");
}

/// Two of the same words, sent during a turn, are each told apart.
#[test]
fn grok_names_each_prompt_by_the_id_it_was_sent_with() {
    let lines = recording("grok", "past");
    let sent: Vec<&str> = lines
        .iter()
        .filter(|l| l["way"] == "out")
        .filter_map(|l| l["v"]["params"]["_meta"]["promptId"].as_str())
        .collect();
    let events = play("grok", "past", vec![Answer::Allow; 4]);
    let at = |id: &str| {
        let mut all = events.iter().enumerate();
        let first = all.find(|(_, e)| **e == Event::Arrived(id.into())).expect("it arrived").0;
        assert!(!all.any(|(_, e)| *e == Event::Arrived(id.into())), "once");
        first
    };
    let ended =
        |from: usize| events[from..].iter().filter(|e| matches!(e, Event::Ended(_))).count();
    assert_eq!(sent.len(), 6);
    // The second, and the two sent as it ran, came before that turn's end.
    assert_eq!([1, 2, 3].map(|n| ended(at(sent[n]))), [3; 3]);
    let told = told(&events);
    assert_eq!(count(&told, "ended Done"), 4, "{told:#?}");
    assert_eq!(told.last().unwrap(), "ended Done", "what it says again is no event: {told:#?}");
}

#[test]
fn a_session_that_is_told_again_reads_as_a_conversation() {
    use weft_core::conversation::Kind;
    let lines = recording("grok", "past");
    let of = |v: &Value| v["params"]["cwd"].as_str().map(PathBuf::from);
    let mut p = speaking("grok", lines.iter().find_map(|l| of(&l["v"])).unwrap());
    let (to, told) = channel();
    assert!(p.past(to).is_empty(), "no session yet");
    assert!(told.recv().is_err());
    p.hear(&json!({"id": 1, "result": {}}));
    let session = lines.iter().find_map(|l| l["v"]["result"]["sessionId"].as_str()).unwrap();
    p.hear(&json!({"id": SESSION, "result": {"sessionId": session}}));
    let (to, told) = channel();
    let load = p.past(to).remove(0);
    let from = lines.iter().position(|l| l["v"]["method"] == "session/load").unwrap();
    let mut again = lines[from + 1..].to_vec();
    let answer = again.iter_mut().find(|l| l["v"].get("id").is_some()).unwrap();
    answer["v"]["id"] = load["id"].clone();
    let events: Vec<Event> = again.iter().flat_map(|l| p.hear(&l["v"]).events).collect();
    assert!(!events.iter().any(|e| matches!(e, Event::Words { .. } | Event::Tool { .. })));

    let read = speaking_of("grok").replay.unwrap().read;
    let items = read.read_entries(&told.recv().unwrap());
    // What woke it is said again as a message too, and nobody said it.
    let update = json!({"sessionUpdate": "user_message_chunk",
        "content": {"text": "<system_notification>\nA task has notified.\n</system_notification>"},
        "_meta": {"hideFromScrollback": true}});
    assert_eq!(read.read_entries(&[json!({"params": {"update": update}})]), []);
    let texts = |kind: Kind| -> Vec<&str> {
        items.iter().filter(|i| i.kind == kind).filter_map(|i| i.text.as_deref()).collect()
    };
    let said = texts(Kind::Person);
    assert_eq!(said.len(), 6, "the subagent's own prompt is not the person's: {said:?}");
    assert_eq!(said[4], "Try it. CASE:fails");
    assert!(texts(Kind::Agent).contains(&"IT FAILED"));
    assert!(items.iter().all(|i| i.at.is_some()));
    let ran = |command: &str| {
        let step = items.iter().find(|i| i.command.as_deref() == Some(command)).expect(command);
        let outcome = items.iter().find(|i| i.kind == Kind::Outcome && i.call == step.call);
        outcome.and_then(|o| o.failed)
    };
    assert_eq!(ran("echo no; exit 3"), Some(true), "by its exit code");
    assert_eq!(ran("python3 -c 'import time; time.sleep(3)'"), Some(false));
}

/// An empty session says them, put on each model in turn.
#[test]
fn efforts_that_only_a_session_knows_are_asked_of_one() {
    let mut p = speaking_to("grok", "/tmp/walk".into(), true);
    let mut out: VecDeque<Value> = p.open().into();
    let mut events = Vec::new();
    for line in recording("grok", "lists") {
        if line["way"] == "in" {
            let heard = p.hear(&line["v"]);
            out.extend(heard.send);
            events.extend(heard.events);
        } else {
            let ours = out.pop_front().expect("something to send");
            let said = |v: &Value| {
                let params = &v["params"];
                (v["method"].clone(), params["configId"].clone(), params["value"].clone())
            };
            assert_eq!(said(&ours), said(&line["v"]));
        }
    }
    let Some(Event::Models(on)) = events.last() else { panic!("{events:?}") };
    assert_eq!((&on.model[..], &on.effort, &on.efforts[..]), ("gemma4:e4b-mxfp8", &None, &[][..]));
    assert_eq!(events.iter().filter(|e| matches!(e, Event::Models(_))).count(), 1);
    let able = p.able().unwrap();
    let efforts = |id: &str| ids(&able.iter().find(|m| m.id == id).expect(id).efforts).join(" ");
    let all = ["gemma4:e4b-mxfp8", "scripted-b", "scripted-c"].map(efforts);
    assert_eq!(all, ["", "low high", "medium max"]);
}

#[test]
fn a_codex_command_may_have_run_since_the_step_before_it() {
    use crate::turns::now_millis;
    let mut codex = speaking("codex", "/w".into());
    let pass = || std::thread::sleep(std::time::Duration::from_millis(5));
    let of = |thread: &str, method: &str, item: Value| {
        let params = json!({"threadId": thread, "turnId": "u", "item": item});
        json!({"method": method, "params": params})
    };
    codex.hear(&json!({"id": 2, "result": {"thread": {"id": "t"}}}));
    codex
        .hear(&json!({"method": "turn/started", "params": {"threadId": "t", "turn": {"id": "u"}}}));
    pass();
    let before = now_millis() as u64;
    codex.hear(&of("t", "item/completed", json!({"type": "reasoning", "id": "r"})));
    let after = now_millis() as u64;
    pass();
    // Neither another agent's step nor a count of tokens is one of its own.
    codex.hear(&of("other", "item/completed", json!({"type": "reasoning", "id": "r2"})));
    codex.hear(&json!({"method": "thread/tokenUsage/updated", "params": {"threadId": "t"}}));
    let ran = json!({"type": "commandExecution", "id": "c", "command": "printf made > a"});
    let heard = codex.hear(&of("t", "item/started", ran));
    let [Event::Tool { since: Some(since), .. }] = heard.events[..] else { panic!("{heard:?}") };
    assert!((before..=after).contains(&since), "{before} {since} {after}");
}

/// Codex, its thread open, then told each of `messages`.
fn codex(messages: &[Value]) -> Heard {
    let mut codex = speaking("codex", "/w".into());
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
    for harness in FOUR {
        let mut p = speaking(harness, "/w".into());
        let ask = json!({"type": "control_request", "request_id": "9", "id": 9,
            "method": "some/new/request", "request": {"subtype": "something_new"}, "params": {}});
        let heard = p.hear(&ask);
        assert_eq!(heard.send.len(), 1, "{harness}: {heard:?}");
        assert!(matches!(&heard.events[..], [Event::Refused(_)]), "{harness}: {heard:?}");
    }
}

/// Asked for its models alone, Codex is asked for no thread: it starts on the
/// person's settings, and what they leave open is its own default.
#[test]
fn codex_lists_its_models_with_no_thread() {
    let asked = |config: Value, account: Value| {
        let mut p = speaking_to("codex", "/w".into(), true);
        p.open();
        let efforts = json!([{"reasoningEffort": "low"}, {"reasoningEffort": "high"}]);
        let model = |id: &str, default: bool| {
            json!({"model": id, "displayName": id, "isDefault": default,
                "defaultReasoningEffort": "low", "supportedReasoningEfforts": efforts})
        };
        let listed = json!([model("one", true), model("two", false)]);
        let (on, sent) = runs_on(
            &mut p,
            &[
                json!({"id": 1, "result": {}}),
                json!({"id": "account", "result": account}),
                json!({"id": "config", "result": {"config": config}}),
                json!({"id": "models", "result": {"data": listed}}),
            ],
        );
        let methods: Vec<String> = sent.iter().map(|m| text(&m["method"])).collect();
        assert!(!methods.iter().any(|m| m.starts_with("thread/")), "{methods:?}");
        let on = on.unwrap();
        (on.model, on.effort.unwrap_or_default(), p.able().unwrap().len())
    };
    let own = json!({"account": null, "requiresOpenaiAuth": false});
    let set = json!({"model": "two", "model_reasoning_effort": "high"});
    assert_eq!(asked(set, own.clone()), ("two".into(), "high".into(), 2));
    let open = json!({"model": null, "model_reasoning_effort": null});
    assert_eq!(asked(open, own), ("one".into(), "low".into(), 2));
}

/// What `harness` runs on after it heard `messages`, and all that was sent.
fn runs_on(p: &mut Box<dyn Protocol>, messages: &[Value]) -> (Option<Models>, Vec<Value>) {
    let (mut on, mut sent) = (None, Vec::new());
    for heard in messages.iter().map(|m| p.hear(m)) {
        sent.extend(heard.send);
        on = heard.events.into_iter().fold(on, |on, e| match e {
            Event::Models(models) => Some(models),
            _ => on,
        });
    }
    (on, sent)
}

fn ids(named: &[Named]) -> Vec<&str> {
    named.iter().map(|n| n.id.as_str()).collect()
}

/// Two models, the second with two efforts: as each harness says it at the
/// start, after the second was picked, and after a higher effort was.
fn models_of(harness: &str) -> [Vec<Value>; 3] {
    let acp = |model: &str, effort: &str| {
        let levels: &[&str] = if model == "two" { &["low", "high"] } else { &["low"] };
        let levels: Vec<Value> = levels.iter().map(|l| json!({"value": l, "name": l})).collect();
        json!([
            {"id": "m", "category": "model", "currentValue": model,
             "options": [{"value": "one", "name": "One"}, {"value": "two", "name": "Two"}]},
            {"id": "t", "category": "thought_level", "currentValue": effort, "options": levels},
            {"id": "mode", "category": "mode", "currentValue": "default", "options": []},
        ])
    };
    let updated = |model: &str, effort: &str| {
        json!({"method": "session/update", "params": {"sessionId": "s", "update":
            {"sessionUpdate": "config_option_update", "configOptions": acp(model, effort)}}})
    };
    let settings = |model: &str, effort: &str| {
        json!({"type": "control_response", "response": {"subtype": "success",
            "request_id": "settings", "response":
            {"applied": {"model": model, "effort": effort}, "effective": {"model": "not this"}}}})
    };
    let thread = |model: &str, effort: &str| {
        json!({"method": "thread/settings/updated", "params": {"threadId": "t",
            "threadSettings": {"model": model, "effort": effort}}})
    };
    match harness {
        "claude-code" => {
            let models = json!([
                {"value": "default", "resolvedModel": "two-5[1m]", "displayName": "Default",
                 "supportedEffortLevels": ["low", "high"]},
                {"value": "one", "resolvedModel": "one-5", "displayName": "One",
                 "supportedEffortLevels": ["low"]},
                {"value": "two", "resolvedModel": "two-5", "displayName": "Two",
                 "supportedEffortLevels": ["low", "high"]},
            ]);
            let changed = |id: &str| {
                json!({"type": "control_response", "response":
                    {"subtype": "success", "request_id": id}})
            };
            let opened = json!({"type": "control_response", "response": {"subtype": "success",
                "request_id": "r1", "response": {"models": models}}});
            [
                vec![opened, settings("one-5", "low")],
                vec![changed("r2"), settings("two-5", "low")],
                vec![changed("r3"), settings("two-5", "high")],
            ]
        }
        "codex" => {
            let model = |id: &str, name: &str, efforts: &[&str]| {
                let efforts: Vec<Value> =
                    efforts.iter().map(|e| json!({"reasoningEffort": e})).collect();
                json!({"id": id, "model": id, "displayName": name,
                    "supportedReasoningEfforts": efforts})
            };
            let listed =
                json!([model("one", "One", &["low"]), model("two", "Two", &["low", "high"])]);
            [
                vec![
                    json!({"id": 1, "result": {}}),
                    json!({"id": 2, "result": {"thread": {"id": "t"}, "model": "one",
                        "reasoningEffort": "low"}}),
                    json!({"id": "models", "result": {"data": listed}}),
                ],
                vec![thread("two", "low")],
                vec![thread("two", "high")],
            ]
        }
        _ => [
            vec![
                json!({"id": 1, "result": {}}),
                json!({"id": 2, "result": {"sessionId": "s", "configOptions": acp("one", "low"),
                    "models": {"currentModelId": "one-low", "availableModels":
                        [{"modelId": "one-low", "name": "One (Low)"},
                         {"modelId": "two-high", "name": "Two (High)"}]}}}),
            ],
            vec![updated("two", "low")],
            vec![updated("two", "high")],
        ],
    }
}

#[test]
fn a_session_says_what_it_runs_on_and_changes_for_itself() {
    let picks = [Pick::Model("two".into()), Pick::Effort("high".into())];
    for harness in FOUR {
        let [opened, model, effort] = models_of(harness);
        let mut p = speaking(harness, "/w".into());
        p.open();
        let (on, _) = runs_on(&mut p, &opened);
        let on = on.unwrap_or_else(|| panic!("{harness} says no model"));
        assert_eq!((on.model.as_str(), on.effort.as_deref()), ("one", Some("low")), "{harness}");
        assert!(on.models.contains(&Named { id: "two".into(), name: "Two".into() }), "{harness}");
        assert_eq!(ids(&on.efforts), ["low"], "{harness}");
        // Where it lists each model's efforts, they are had with none picked.
        if let Some(able) = p.able() {
            let two = able.iter().find(|m| m.id == "two").expect("two");
            assert_eq!((two.name.as_str(), ids(&two.efforts)), ("Two", vec!["low", "high"]));
        } else {
            assert!(["grok", "antigravity"].contains(&harness), "{harness}");
        }

        let change = p.pick(&picks[0]);
        assert!(change[0].to_string().contains("\"two\""), "{harness}");
        // What is in effect is asked for once the change is: before, the
        // answer is the old model.
        assert!(!change.iter().any(asks_about), "{harness}");
        let (on, sent) = runs_on(&mut p, &model);
        assert_eq!(sent.iter().any(asks_about), harness == "claude-code", "{harness}");
        let on = on.unwrap();
        assert_eq!(on.model, "two", "{harness}");
        assert_eq!(ids(&on.efforts), ["low", "high"], "{harness}");

        assert!(p.pick(&picks[1])[0].to_string().contains("\"high\""), "{harness}");
        let (on, _) = runs_on(&mut p, &effort);
        assert_eq!(on.unwrap().effort.as_deref(), Some("high"), "{harness}");
    }
}

#[test]
fn a_harness_that_starts_on_its_own_default_is_set_to_the_persons_model() {
    let mut p = speaking("antigravity", "/w".into());
    p.open();
    let (_, sent) = runs_on(&mut p, &models_of("antigravity")[0]);
    let last = sent.last().unwrap();
    assert_eq!(last["method"], "session/set_model");
    assert_eq!(last["params"], json!({"sessionId": "s", "modelId": "two-high"}));
}

/// The protocol's answer to a change has all that can be set: an agent need
/// not tell it again.
#[test]
fn a_model_is_in_effect_by_the_answer_to_its_change() {
    for harness in ["grok", "antigravity"] {
        let [opened, told, _] = models_of(harness);
        let mut p = speaking(harness, "/w".into());
        p.open();
        runs_on(&mut p, &opened);
        let asked = p.pick(&Pick::Model("two".into()))[0]["id"].clone();
        let options = &told[0]["params"]["update"]["configOptions"];
        let answer = json!({"id": asked, "result": {"configOptions": options}});
        let (on, _) = runs_on(&mut p, &[answer]);
        assert_eq!(on.expect(harness).model, "two", "{harness}");
        assert!(runs_on(&mut p, &told).0.is_none(), "{harness}: told twice, said once");
    }
}

#[test]
fn a_refused_model_leaves_the_one_in_effect() {
    let mut p = speaking("grok", "/w".into());
    p.open();
    runs_on(&mut p, &models_of("grok")[0]);
    let asked = p.pick(&Pick::Model("three".into()))[0]["id"].clone();
    let refused = json!({"id": asked, "error": {"code": -32602, "message": "Invalid params",
        "data": "unknown model id"}});
    let heard = p.hear(&refused);
    assert_eq!(heard.events, [Event::Refused("unknown model id".into())]);
}

/// What each harness answers to a prompt while the person is signed out, and
/// to one that failed for another reason, its session open.
fn failed(harness: &str, signed_out: bool) -> Vec<Value> {
    match harness {
        "claude-code" => {
            let error = if signed_out { "authentication_failed" } else { "server_error" };
            vec![
                json!({"type": "assistant", "error": error, "message": {"content": []}}),
                json!({"type": "result", "is_error": true, "terminal_reason": "api_error",
                    "result": "OAuth session expired"}),
            ]
        }
        "codex" => {
            let status = if signed_out { 401 } else { 500 };
            vec![json!({"method": "turn/completed", "params": {"threadId": "t", "turn": {
                "status": "failed", "error": {"message": "unexpected status", "codexErrorInfo":
                    {"httpConnectionFailed": {"httpStatusCode": status}}}}}})]
        }
        "grok" => {
            let status = if signed_out { 401 } else { 500 };
            vec![json!({"id": 3, "error": {"code": -32603, "message": "Internal error",
                "data": {"message": "unexpected status", "http_status": status}}})]
        }
        _ => {
            let code = if signed_out { -32000 } else { -32603 };
            vec![json!({"id": 3, "error": {"code": code, "message": "not now"}})]
        }
    }
}

#[test]
fn a_prompt_that_fails_as_signed_out_is_told_from_any_other_failure() {
    for harness in FOUR {
        for signed_out in [true, false] {
            let mut p = speaking(harness, "/w".into());
            p.open();
            runs_on(&mut p, &models_of(harness)[0]);
            let prompt = p.prompt("p1", "hello", &[]).remove(0);
            let mut messages = failed(harness, signed_out);
            if messages[0].get("id").is_some() {
                messages[0]["id"] = prompt["id"].clone();
            }
            let events: Vec<Event> = messages.iter().flat_map(|m| p.hear(m).events).collect();
            assert_eq!(events.contains(&Event::SignedOut), signed_out, "{harness}: {events:?}");
            let failed = |e: &Event| matches!(e, Event::Ended(End::Failed(_)));
            assert_eq!(events.iter().filter(|e| failed(e)).count(), 1, "{harness}: {events:?}");
        }
    }
}

#[test]
fn a_session_that_does_not_open_says_that_the_person_is_signed_out() {
    let mut p = speaking("grok", "/w".into());
    p.open();
    p.hear(&json!({"id": 1, "result": {}}));
    let heard = p.hear(&json!({"id": 2, "error": {"code": -32000, "message":
        "Authentication required", "data": "no auth method id provided"}}));
    assert_eq!(
        heard.events,
        [Event::SignedOut, Event::Refused("no auth method id provided".into())]
    );

    for (account, signed_out) in [(json!(null), true), (json!({"type": "chatgpt"}), false)] {
        let mut p = speaking("codex", "/w".into());
        runs_on(&mut p, &models_of("codex")[0]);
        let answer = json!({"id": "account",
            "result": {"account": account, "requiresOpenaiAuth": true}});
        assert_eq!(p.hear(&answer).events.contains(&Event::SignedOut), signed_out);
    }
    // A provider of the person's own needs no account.
    let mut p = speaking("codex", "/w".into());
    let own = json!({"id": "account", "result": {"account": null, "requiresOpenaiAuth": false}});
    assert_eq!(p.hear(&own), Heard::default());
}

#[test]
fn hooks_that_wait_for_the_persons_review_are_counted() {
    let hook = |trust: &str, enabled: bool| json!({"trustStatus": trust, "enabled": enabled});
    let listed = |hooks: Vec<Value>| json!({"id": "hooks", "result": {"data": [{"hooks": hooks}]}});
    let mut p = speaking("codex", "/w".into());
    let all = [
        hook("trusted", true),
        hook("managed", true),
        hook("untrusted", true),
        hook("modified", true),
        hook("untrusted", false),
    ];
    assert_eq!(p.hear(&listed(all.to_vec())).events, [Event::HooksToReview(2)]);
    assert_eq!(p.hear(&listed(all[..2].to_vec())), Heard::default());
}

/// The app server has no typed commands: its own terminal turns them into
/// calls, and so does Weft.
#[test]
fn a_typed_command_is_the_app_servers_own_call() {
    let plan = json!({"mode": "plan", "settings":
        {"model": "one", "reasoning_effort": "low", "developer_instructions": null}});
    let cases = [
        ("/plan", "thread/settings/update", json!({"collaborationMode": plan})),
        (
            "/goal Ship it.\nThen rest.",
            "thread/goal/set",
            json!({"objective": "Ship it.\nThen rest."}),
        ),
        ("/goal clear", "thread/goal/clear", json!({})),
        ("/review", "review/start", json!({"target": {"type": "uncommittedChanges"}})),
        (
            "/review the parser",
            "review/start",
            json!({"target": {"type": "custom", "instructions": "the parser"}}),
        ),
    ];
    for (typed, method, mut params) in cases {
        let mut p = speaking("codex", "/w".into());
        p.open();
        runs_on(&mut p, &models_of("codex")[0]);
        let sent = p.prompt("p1", typed, &[]).remove(0);
        params["threadId"] = json!("t");
        assert_eq!((&sent["method"], &sent["params"]), (&json!(method), &params), "{typed}");
        // Taken once the app says so, and not when it refuses.
        let yes = p.hear(&json!({"id": sent["id"], "result": {}}));
        // A goal and a review start a turn; nothing else is to come of the others.
        let turn = ["thread/goal/set", "review/start"].contains(&method);
        let rest = (!turn).then_some(Event::Ended(End::Done));
        let arrived = Event::Arrived("p1".into());
        assert_eq!(yes.events, [Some(arrived), rest].into_iter().flatten().collect::<Vec<_>>());
        let sent = p.prompt("p2", typed, &[]).remove(0);
        let no = p.hear(&json!({"id": sent["id"], "error": {"message": "not now"}}));
        let failed = Event::Ended(End::Failed("not now".into()));
        let not_taken = Event::NotTaken("p2".into());
        assert_eq!(no.events, [not_taken, Event::Refused("not now".into()), failed], "{typed}");
    }
}

#[test]
fn the_app_server_says_whether_its_goal_goes_on() {
    let mut p = speaking("codex", "/w".into());
    p.open();
    runs_on(&mut p, &models_of("codex")[0]);
    let mut told = |method: &str, of: Value| {
        let mut params = json!({"threadId": "t"});
        params.as_object_mut().unwrap().extend(of.as_object().unwrap().clone());
        p.hear(&json!({"method": method, "params": params})).events
    };
    for (status, going) in [("active", true), ("paused", false), ("complete", false)] {
        let goal = json!({"goal": {"objective": "Ship it", "status": status}});
        assert_eq!(told("thread/goal/updated", goal), [Event::Goal(going)], "{status}");
    }
    assert_eq!(told("thread/goal/cleared", json!({})), [Event::Goal(false)]);
}

/// As each app took one in the lab.
#[test]
fn a_picture_goes_with_the_words_as_each_app_takes_one() {
    let mime = "image/jpeg";
    let picture = Picture { path: "/a/photo.jpg".into(), mime, data: "AAAA".into() };
    for harness in FOUR {
        let mut p = speaking(harness, "/w".into());
        p.open();
        runs_on(&mut p, &models_of(harness)[0]);
        if matches!(harness, "grok" | "antigravity") {
            let can = json!({"promptCapabilities": {"image": true}});
            p.hear(&json!({"id": 1, "result": {"agentCapabilities": can}}));
        }
        assert!(p.takes_pictures("Look"), "{harness}");
        let sent = p.prompt("p1", "Look", std::slice::from_ref(&picture)).remove(0);
        let (input, shown) = match harness {
            "codex" => {
                (&sent["params"]["input"], json!({"type": "localImage", "path": "/a/photo.jpg"}))
            }
            "grok" | "antigravity" => (
                &sent["params"]["prompt"],
                json!({"type": "image", "mimeType": mime, "data": "AAAA"}),
            ),
            _ => (
                &sent["message"]["content"],
                json!({"type": "image", "source": {"type": "base64", "media_type": mime, "data": "AAAA"}}),
            ),
        };
        assert_eq!((&input[0]["text"], &input[1]), (&json!("Look"), &shown), "{harness}");
    }
    // Codex's own commands take words alone.
    let p = speaking("codex", "/w".into());
    assert!(!p.takes_pictures("/goal Ship it") && !p.takes_pictures("/review the parser"));
    assert!(p.takes_pictures("/plan the parser"));
}

/// Antigravity's own words for a message said while its question is open.
#[test]
fn a_message_refused_in_a_turn_is_not_taken_and_the_turn_goes_on() {
    let mut p = speaking("antigravity", "/w".into());
    p.open();
    let one = p.prompt("p1", "Copy it.", &[]).remove(0);
    let two = p.prompt("p2", "And then?", &[]).remove(0);
    let why = "Can't add this prompt to session s1: the running prompt is waiting for a \
               permission or question answer";
    let error = json!({"code": -32600, "message": why});
    let no = p.hear(&json!({"id": two["id"], "error": error}));
    assert_eq!(no.events, [Event::NotTaken("p2".into()), Event::Refused(why.into())]);
    let done = p.hear(&json!({"id": one["id"], "result": {"stopReason": "end_turn"}}));
    assert_eq!(done.events, [Event::Arrived("p1".into()), Event::Ended(End::Done)]);
}

/// A prompt whose turn never starts leaves no turn to wait for.
#[test]
fn a_prompt_the_app_server_refuses_ends_its_turn() {
    let mut p = speaking("codex", "/w".into());
    p.open();
    runs_on(&mut p, &models_of("codex")[0]);
    let sent = p.prompt("p1", "hello", &[]).remove(0);
    assert_eq!(p.hear(&json!({"id": sent["id"], "result": {}})).events, []);
    let sent = p.prompt("p2", "hello", &[]).remove(0);
    let no = p.hear(&json!({"id": sent["id"], "error": {"message": "no"}}));
    let failed = Event::Ended(End::Failed("no".into()));
    assert_eq!(no.events, [Event::NotTaken("p2".into()), Event::Refused("no".into()), failed]);
}

#[test]
fn a_command_with_a_message_plans_it_and_other_words_stay_words() {
    let mut p = speaking("codex", "/w".into());
    p.open();
    runs_on(&mut p, &models_of("codex")[0]);
    let sent = p.prompt("p1", "/plan Move the parser.", &[]).remove(0);
    assert_eq!(sent["method"], "turn/start");
    assert_eq!(sent["params"]["input"][0]["text"], "Move the parser.");
    assert_eq!(sent["params"]["collaborationMode"]["mode"], "plan");
    for words in ["/goals are fine", "Do it.\n/goal Ship it", "/w/src/main.rs fails", "/goal"] {
        let sent = p.prompt("p2", words, &[]).remove(0);
        assert_eq!(sent["method"], "turn/start", "{words}");
        assert_eq!(sent["params"]["input"][0]["text"], words);
        assert!(sent["params"].get("collaborationMode").is_none(), "{words}");
    }
}

/// One that takes no `/plan` without its terminal has its mode set; one that
/// does gets it as typed.
#[test]
fn a_typed_plan_is_the_harnesss_own_mode() {
    for harness in ["claude-code", "grok"] {
        let mut p = speaking(harness, "/w".into());
        p.open();
        runs_on(&mut p, &models_of(harness)[0]);
        let sent = p.prompt("p1", "/plan", &[]);
        assert_eq!(sent.len(), 1, "{harness}: no turn runs");
        assert!(sent[0].to_string().contains("\"plan\""), "{harness}: {sent:?}");
        let id = sent[0].get("request_id").or(sent[0].get("id"));
        let yes = json!({"id": id, "type": "control_response", "result": {},
            "response": {"subtype": "success", "request_id": id}});
        let done = [Event::Arrived("p1".into()), Event::Ended(End::Done)];
        assert_eq!(p.hear(&yes).events, done, "{harness}");

        let sent = p.prompt("p2", "/plan Move the parser.", &[]);
        assert_eq!(sent.len(), 2, "{harness}");
        assert!(sent[1].to_string().contains("\"Move the parser.\""), "{harness}: {sent:?}");
        for words in ["/planning is hard", "Then /plan it"] {
            assert_eq!(p.prompt("p3", words, &[]).len(), 1, "{harness}");
        }
    }
    let mut p = speaking("antigravity", "/w".into());
    assert!(p.prompt("p1", "/plan", &[])[0].to_string().contains("\"/plan\""));
}

/// Work asked of a session that plans is put back to the mode it was in
/// before, and one that does not plan is told nothing.
#[test]
fn work_takes_a_session_out_of_planning_first() {
    let said = |v: &[Value]| v.iter().map(Value::to_string).collect::<Vec<_>>().join("\n");
    // Told by the app itself, as when the person approves a plan or picks a mode.
    let claude = |mode| json!({"type": "system", "subtype": "status", "permissionMode": mode});
    let acp = |mode| {
        json!({"method": "session/update", "params": {"sessionId": "s",
            "update": {"sessionUpdate": "current_mode_update", "currentModeId": mode}}})
    };
    let codex = |mode| {
        json!({"method": "thread/settings/updated", "params": {"threadId": "t",
            "threadSettings": {"collaborationMode": {"mode": mode}}}})
    };
    type Tells<'a> = &'a dyn Fn(&'static str) -> Value;
    let apps: [(&str, Tells, &str); 4] = [
        ("claude-code", &claude, "acceptEdits"),
        ("grok", &acp, "default"),
        ("antigravity", &acp, "default"),
        ("codex", &codex, "default"),
    ];
    for (app, tells, before) in apps {
        let mut p = speaking(app, "/w".into());
        p.open();
        runs_on(&mut p, &models_of(app)[0]);
        p.hear(&tells(before));
        assert!(p.leave_plan().is_empty(), "{app}: it does not plan");
        p.hear(&tells("plan"));
        let left = p.leave_plan();
        assert_eq!(left.len(), 1, "{app}");
        assert!(said(&left).contains(&format!("\"{before}\"")), "{app}: {left:?}");
        assert!(p.leave_plan().is_empty(), "{app}: it is out already");

        // Weft's own `/plan` counts before the app says so.
        if app != "antigravity" {
            p.prompt("p1", "/plan Move it.", &[]);
            assert!(said(&p.leave_plan()).contains(&format!("\"{before}\"")), "{app}");
        }
    }
}

/// Grok asks for a plan's approval by a request of its own: the person's yes
/// lets it out of plan mode, and a no keeps it planning.
#[test]
fn a_plan_asked_for_by_a_request_beside_the_protocol_waits_for_the_persons_yes() {
    let (mut p, ask) = first_request("grok", "plan");
    let asks_it =
        matches!(&ask.what, What::Permission { tool, .. } if tool == "_x.ai/exit_plan_mode");
    assert!(asks_it, "{ask:?}");
    let What::Permission { tool, input } = &ask.what else { unreachable!() };
    // The fields that Grok keeps above a plan are no part of it.
    let plan = speaking_of("grok").plan(tool, input);
    assert_eq!(plan, Some(("# The plan\n\nOne step.".into(), Default::default())));
    // Any other line there is shown with the plan.
    let mut more = input.clone();
    more["planContent"] = json!("---\nname: The plan\nFirst delete it all.\n---\n\nOne step.");
    let (plan, _) = speaking_of("grok").plan(tool, &more).unwrap();
    assert!(plan.contains("First delete it all."), "{plan}");
    assert_eq!(p.answer(&ask, &Answer::Allow)["result"], json!({"outcome": "approved"}));
    assert_eq!(p.answer(&ask, &Answer::Deny)["result"], json!({"outcome": "rejected"}));
}

/// Claude Code asks it as a permission for its tool, which has the plan. One
/// that came with none is a permission as any other.
#[test]
fn a_plan_is_read_from_the_request_that_asks_for_its_yes() {
    let how = speaking_of("claude-code");
    let allowed = json!([{"tool": "Bash", "prompt": "run tests"}]);
    let given = json!({"plan": "# The plan\n\n---\n\nOne step.\n", "planFilePath": "/p.md",
                       "allowedPrompts": allowed});
    let (plan, also) = how.plan("ExitPlanMode", &given).unwrap();
    assert_eq!(plan, "# The plan\n\n---\n\nOne step.");
    assert_eq!(json!(also), json!({"allowedPrompts": allowed}), "a yes allows these too");
    assert_eq!(how.plan("Write", &given), None);
    assert_eq!(how.plan("ExitPlanMode", &json!({})), None);
    assert_eq!(how.plan("ExitPlanMode", &json!({"plan": " "})), None);
}

/// The model's reasoning, as each protocol tells of it, is thinking: no
/// words of the reply. The recordings' scripted model does not reason, so
/// these are the protocols' own messages.
#[test]
fn reasoning_is_thinking_on_each_protocol() {
    let lines = [
        (
            "claude-code",
            json!({"type": "stream_event", "event": {"type": "content_block_delta",
            "index": 0, "delta": {"type": "thinking_delta", "thinking": "Let me see"}}}),
        ),
        (
            "codex",
            json!({"method": "item/started", "params": {"threadId": "t",
            "item": {"type": "reasoning", "id": "r1"}}}),
        ),
        (
            "grok",
            json!({"method": "session/update", "params": {"sessionId": "s",
            "update": {"sessionUpdate": "agent_thought_chunk",
                       "content": {"type": "text", "text": "Let me see"}}}}),
        ),
        (
            "antigravity",
            json!({"method": "session/update", "params": {"sessionId": "s",
            "update": {"sessionUpdate": "agent_thought_chunk",
                       "content": {"type": "text", "text": "Let me see"}}}}),
        ),
    ];
    for (harness, mut line) in lines {
        // Its session as the recording opened it: what is not its own is a
        // subagent's.
        let mut p = speaking(harness, PathBuf::new());
        let _ = p.open();
        let heard = recording(harness, "stream").into_iter().filter(|l| l["way"] == "in");
        let mut ids = Vec::new();
        for l in
            heard.take_while(|l| !l["v"]["method"].as_str().is_some_and(|m| m.contains("item")))
        {
            ids.extend(
                ["threadId", "sessionId"].map(|k| l["v"]["params"][k].as_str().map(String::from)),
            );
            let _ = p.hear(&l["v"]);
        }
        let params = &mut line["params"];
        for (key, id) in ["threadId", "sessionId"].iter().zip(ids.iter().flatten()) {
            if params.get(*key).is_some() {
                params[*key] = id.clone().into();
            }
        }
        let told = told(&p.hear(&line).events);
        assert_eq!(told, ["thinks"], "{harness}");
    }
}

#[test]
fn a_prompt_that_comes_during_a_turn_of_its_own_has_its_own_end() {
    // A command that was left running ends, the harness begins a turn to say
    // so, and the prompt arrives before that turn is over.
    let told = told(&play("claude-code", "left-asked", Vec::new()));
    let from = told.iter().rposition(|t| t == "arrived").unwrap();
    let after = ["arrived", "says: LEFT IT NOW", "next", "says: HELLO TO YOU", "ended Done"];
    assert_eq!(told[from..], after, "{told:#?}");
}
