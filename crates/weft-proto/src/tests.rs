//! Each message, there and back.

use super::*;
use weft_core::turns::Turn;

fn roundtrip(line: Line) {
    let wire = line.encode();
    assert_eq!(*wire.last().expect("a line"), b'\n', "one line, newline ended");
    assert_eq!(Line::decode(&wire), Some(line));
}

#[test]
fn every_call_survives_the_wire() {
    for call in [
        Call::Hello { client: "weft-desktop/0.1".into(), protocol: PROTOCOL },
        Call::Open { path: "/home/me/work/a thing".into(), rows: 40, cols: 120, raw: true },
        Call::Open { path: "/home/me/work".into(), rows: 40, cols: 120, raw: false },
        Call::CloseAgent { pane: 3 },
        Call::StartSession {
            harness: "grok".into(),
            session: Some("s1".into()),
            folder: Some("/w".into()),
            account: Some("x".into()),
        },
        Call::Session {
            pane: 3,
            verb: SessionVerb::Prompt { text: "Hi.\nNow.".into(), step: None, files: vec![] },
        },
        Call::Session {
            pane: 3,
            verb: SessionVerb::Prompt { text: "Hi.".into(), step: Some(Step::Plan), files: vec![] },
        },
        Call::Session {
            pane: 3,
            verb: SessionVerb::Answer {
                ask: 2,
                allow: true,
                for_session: true,
                picked: vec![vec!["Red".into()], Vec::new()],
            },
        },
        Call::Session { pane: 3, verb: SessionVerb::Cancel },
        Call::Session { pane: 3, verb: SessionVerb::Stop { id: "t1".into() } },
        Call::Session { pane: 3, verb: SessionVerb::Inbox { id: "m1".into(), act: "edit".into() } },
        Call::Session {
            pane: 3,
            verb: SessionVerb::Pick { model: None, effort: Some("low".into()) },
        },
        Call::Session { pane: 3, verb: SessionVerb::Terminal { rows: 24, cols: 80, light: true } },
        Call::Session { pane: 3, verb: SessionVerb::Back },
        Call::Session { pane: 3, verb: SessionVerb::Resume },
        Call::Session { pane: 3, verb: SessionVerb::End },
        // Arbitrary bytes, including what JSON cannot hold as text.
        Call::Input { pane: 2, bytes: vec![0x00, 0x1b, 0xff, b'a'] },
        Call::Resize { pane: 1, rows: 24, cols: 80 },
        Call::Resolve { pending: "pnd_1".into(), yes: false },
        Call::Resolve { pending: "pnd_1".into(), yes: true },
        Call::EvalOpen {
            unit: "session:1".into(),
            request: "r1".into(),
            harness: Some("codex".into()),
            model: None,
            effort: Some("high".into()),
        },
        Call::Act {
            act: "send".into(),
            unit: Some("ask_1".into()),
            text: None,
            eval: None,
            draft: None,
        },
        Call::Act {
            act: "ask".into(),
            unit: None,
            text: Some("do it".into()),
            eval: None,
            draft: None,
        },
        Call::Act {
            act: "ask".into(),
            unit: None,
            text: Some("do it".into()),
            eval: None,
            draft: None,
        },
        Call::Act {
            act: "decide".into(),
            unit: None,
            text: None,
            eval: Some("evl_1".into()),
            draft: None,
        },
        Call::Read {
            what: "judges".into(),
            unit: "ask_1".into(),
            pane: None,
            before: None,
            after: None,
            q: None,
        },
        Call::Read {
            what: "sessions".into(),
            unit: String::new(),
            pane: None,
            before: None,
            after: Some("codex/s9".into()),
            q: Some("login".into()),
        },
        Call::Setup {
            act: "locate".into(),
            harness: "codex".into(),
            path: "/opt/codex".into(),
            account: "x".into(),
            light: false,
        },
        Call::Available,
        Call::Turbo { on: true },
        Call::ConfigGet,
        Call::ConfigRetire,
        Call::PutAway { notices: vec![("eval evl_1".into(), 9)] },
        Call::Voice(VoiceAct::Look),
        Call::Voice(VoiceAct::Add("vi".into())),
        Call::Voice(VoiceAct::Remove("vi".into())),
        Call::Voice(VoiceAct::Key(Some("sk-1".into()))),
        Call::Voice(VoiceAct::Key(None)),
        Call::Voice(VoiceAct::Test),
        Call::Voice(VoiceAct::Listen),
        Call::Voice(VoiceAct::Sound { listening: 4, sound: vec![0, 1, 255] }),
        Call::Voice(VoiceAct::Stop { listening: 4 }),
        Call::Voice(VoiceAct::Drop { listening: 4 }),
        Call::ConfigSet {
            scope: "machine".into(),
            key: vec!["routing".into(), "eval".into()],
            value: Some(json!("codex")),
        },
        Call::ConfigSet { scope: "machine".into(), key: vec!["turbo".into()], value: None },
        Call::Weave {
            pane: Some(2),
            token: Some("t0k".into()),
            verb: WeaveVerb::Ask {
                agent: "helper".into(),
                from: Some("board:601".into()),
                after: None,
                text: "reply OK".into(),
                build: None,
            },
        },
        Call::Weave {
            pane: Some(2),
            token: Some("t0k".into()),
            verb: WeaveVerb::Ask {
                agent: "helper".into(),
                from: None,
                after: Some("ask_1".into()),
                text: "go".into(),
                build: Some(".fab7/rf/plans/p.md".into()),
            },
        },
        Call::Weave {
            pane: Some(2),
            token: Some("t0k".into()),
            verb: WeaveVerb::Ready {
                item: "ask_1".into(),
                text: "done".into(),
                without: vec!["helper".into()],
                not_done: true,
            },
        },
        Call::Weave {
            pane: Some(2),
            token: Some("t0k".into()),
            verb: WeaveVerb::Unask { step: "demo/q-1".into() },
        },
        Call::Weave {
            pane: Some(3),
            token: None,
            verb: WeaveVerb::Wake {
                item: "ask_1".into(),
                at: "15:00".into(),
                text: "Check the deploy.".into(),
            },
        },
        Call::Weave {
            pane: Some(2),
            token: Some("t0k".into()),
            verb: WeaveVerb::Learned { text: "pricer cites its source".into(), weft: false },
        },
        Call::Weave {
            pane: Some(5),
            token: Some("t0k".into()),
            verb: WeaveVerb::Coach { name: "research".into() },
        },
        Call::Weave {
            pane: Some(2),
            token: Some("t0k".into()),
            verb: WeaveVerb::State { item: None, step: Some("ask_2".into()) },
        },
        Call::Weave {
            pane: None,
            token: None,
            verb: WeaveVerb::Start { folder: "/home/me/work".into(), name: "delivery".into() },
        },
        Call::Weave {
            pane: None,
            token: None,
            verb: WeaveVerb::Stop { folder: "/home/me/work".into(), name: "delivery".into() },
        },
        Call::Weave {
            pane: None,
            token: None,
            verb: WeaveVerb::Check { folder: "/w".into(), name: "delivery".into() },
        },
        Call::Weave {
            pane: None,
            token: None,
            verb: WeaveVerb::New {
                folder: "/w".into(),
                name: "d".into(),
                template: Some("research".into()),
                self_lead: false,
                write: true,
            },
        },
        Call::Weave {
            pane: None,
            token: None,
            verb: WeaveVerb::Save {
                folder: "/w".into(),
                name: "delivery".into(),
                file: "agents/builder.md".into(),
                text: "---\nname: builder\n---\n".into(),
                base: Some("9f86d0".into()),
            },
        },
        Call::Weave {
            pane: None,
            token: None,
            verb: WeaveVerb::Save {
                folder: "/w".into(),
                name: "delivery".into(),
                file: "agents/new.md".into(),
                text: "x".into(),
                base: None,
            },
        },
        Call::Weave {
            pane: None,
            token: None,
            verb: WeaveVerb::Make {
                folder: "/w".into(),
                harness: "codex".into(),
                name: Some("delivery".into()),
            },
        },
        Call::Weave { pane: Some(4), token: Some("t".into()), verb: WeaveVerb::Making },
        Call::Weave {
            pane: Some(0),
            token: Some("t".into()),
            verb: WeaveVerb::State { item: None, step: None },
        },
        Call::Weave {
            pane: None,
            token: None,
            verb: WeaveVerb::Status { folder: "/w".into(), name: "delivery".into() },
        },
        Call::Weave {
            pane: None,
            token: None,
            verb: WeaveVerb::Apply { folder: "/w".into(), pane: 4 },
        },
        Call::Weave {
            pane: None,
            token: None,
            verb: WeaveVerb::Delete { folder: "/w".into(), name: "delivery".into() },
        },
        Call::RemoteView { view: json!({"state": "off"}) },
        Call::Remote { act: json!({"act": "allow", "device": "d_1", "yes": true}) },
        Call::StartAtLogin { on: true, program: "/w/weft".into(), path: "/usr/bin".into() },
        Call::Dismiss,
        Call::CloseProject,
        Call::StopProject,
        Call::Prepare,
        Call::SkipAdd { file: ".gitignore".into(), line: "/output/".into() },
        Call::Update { version: "0.2.1".into(), program: "/w/weft".into() },
        Call::Detach,
        Call::Shutdown,
        Call::Became { act: "a1".into() },
    ] {
        assert!(matches!(call.clone().once(), Call::Once { .. }) == call.changes());
        roundtrip(Line::Call { id: 7, call: call.clone() });
        roundtrip(Line::Call {
            id: 7,
            call: Call::Once { act: "a1".into(), call: Box::new(call) },
        });
    }
}

#[test]
fn a_staged_prompt_survives_the_wire() {
    roundtrip(Line::Call {
        id: 1,
        call: Call::Stage {
            pane: 0,
            bytes: b"/plan ship it".to_vec(),
            what: "Ready to send to codex".into(),
            why: "This is the exact wording.".into(),
        },
    });
}

#[test]
fn every_event_survives_the_wire() {
    for event in [
        Event::Progress {
            job: Job {
                id: "job_1".into(),
                kind: "eval_open".into(),
                on: JobOn { work: Some("ask_1".into()), ..JobOn::default() },
                call: Some(4),
                steps: vec![
                    JobStep {
                        key: "step.reading_change".into(),
                        args: Default::default(),
                        state: StepState::Now,
                        ms: Some(1800),
                        done: Some(38),
                        total: Some(103),
                        unit: Some("files".into()),
                    },
                    JobStep {
                        key: "step.starting_readers".into(),
                        args: [("harness".to_string(), "codex".to_string())].into(),
                        state: StepState::Next,
                        ms: None,
                        done: None,
                        total: None,
                        unit: None,
                    },
                ],
                share: Some(0.25),
                age_ms: 1800,
                end: None,
            },
        },
        Event::Progress {
            job: Job {
                id: "job_2".into(),
                kind: "seal".into(),
                on: JobOn::default(),
                call: None,
                steps: Vec::new(),
                share: None,
                age_ms: 9000,
                end: Some(JobEnd { ok: false, why: Some("the record moved".into()) }),
            },
        },
        Event::Output { pane: 0, seq: 7, bytes: vec![0x1b, b'[', b'2', b'J', 0xfe] },
        Event::Units { units: Vec::new(), records: json!({}), work: Default::default() },
        Event::Units {
            units: Vec::new(),
            records: json!({}),
            work: weft_core::work::Work {
                units: vec![weft_core::work::UnitOfWork {
                    root: "ask_2".into(),
                    asks: vec!["ask_2".into()],
                    open: vec!["ask_2".into()],
                    evals: Vec::new(),
                    seals: Vec::new(),
                    status: weft_core::work::Status::Asked,
                    at: "2026-10-18T10:00:00Z".into(),
                }],
                ..Default::default()
            },
        },
        Event::Pending {
            id: "pnd_1".into(),
            pane: 2,
            what: "Ready to send".into(),
            why: "the exact wording".into(),
            payload: b"/plan ship it".to_vec(),
            go: None,
        },
        Event::Pending {
            id: "pnd_2".into(),
            pane: u32::MAX,
            what: "Stop this Eval?".into(),
            why: "The judges stop.".into(),
            payload: Vec::new(),
            go: Some(Go { word: "dialog.stop_eval.go".into(), warn: true }),
        },
        Event::Resolved { id: "pnd_1".into(), yes: true },
        Event::Presence { at: 1_790_000_000_000 },
        Event::Turbo { on: true },
        Event::Config { config: json!({"machine": {"turbo": true}, "project": null}) },
        Event::Notices {
            away: weft_core::notice::Away {
                before: 5,
                ids: [("eval evl_1".to_string(), 9)].into(),
                seen: [("update Weft 0.9.2".to_string(), 7)].into(),
            },
        },
        Event::StartAtLogin { on: false },
        Event::Reopened { since: Some(1_790_000_000_000) },
        Event::Weave { state: json!({"weave": "demo", "staged": [], "cards": []}) },
        Event::Session { state: json!({"pane": 3, "runs": "headless"}) },
        Event::Said { pane: 3, said: json!({"words": "hi"}) },
        Event::Voice { view: weft_core::voice::View::default() },
        Event::Heard {
            listening: 4,
            text: "Now show it".into(),
            open: "on the".into(),
            done: false,
            fault: None,
        },
        Event::Reopened { since: None },
        Event::Closed,
        Event::Update { version: Some("0.2.1".into()) },
        Event::Update { version: None },
        Event::Remote { view: json!({"state": "on"}) },
        Event::RemoteAct { act: json!({"act": "stop"}) },
        Event::Readiness { states: json!({"codex": "ready"}) },
        Event::Setup { view: json!({"rows": []}) },
        Event::Workspace {
            setup: Some(weft_core::workspace::Needs::refused(Some("workspace.no_commit"))),
        },
        Event::Workspace { setup: None },
        Event::Agents {
            gone: vec!["codex/s0".into(), "grok/pane 3".into()],
            earlier: 1_204,
            changed: vec![weft_core::sessions::Row {
                id: "s1".into(),
                harness: "claude-code".into(),
                account: None,
                state: weft_core::sessions::State::Quiet,
                turn: Some(Turn::TurnEnded),
                started: 1,
                last: 2,
                title: None,
                asks: 0,
                pane: None,
                resumable: true,
            }],
            zone: 7 * 3_600_000,
        },
        Event::Signal(Box::new(weft_core::signal::Sent {
            harness: "claude-code".into(),
            hook: "Stop".into(),
            session: "s1".into(),
            workspace: Some("/w".into()),
            state: Some("turn_ended".into()),
            pid: Some(4821),
            pid_start: Some("1790000000.120000".into()),
            pane: Some(2),
            token: Some("0f".repeat(16)),
            ..Default::default()
        })),
    ] {
        roundtrip(Line::Event(event));
    }
}

#[test]
fn an_answer_is_a_result_or_an_error_and_carries_its_id() {
    roundtrip(Line::Result { id: 9, result: json!({"pending": "pnd_2"}) });
    roundtrip(Line::Error {
        id: 9,
        code: "no_pane".into(),
        message: "No codex pane is open here.".into(),
    });
}

#[test]
fn base64_carries_any_byte_at_any_length() {
    for len in 0..=32usize {
        let bytes: Vec<u8> = (0..len).map(|i| (i * 37 % 256) as u8).collect();
        assert_eq!(un_b64(&b64(&bytes)).as_deref(), Some(&bytes[..]), "{len} bytes");
    }
    assert_eq!(b64(b"Man"), "TWFu");
    assert_eq!(b64(b"Ma"), "TWE=");
    assert_eq!(b64(b"M"), "TQ==");
}

#[test]
fn a_line_that_does_not_parse_is_skipped_rather_than_fatal() {
    let mut wire = b"not json\n".to_vec();
    wire.extend(Line::Event(Event::Presence { at: 4 }).encode());
    let mut lines = Lines::new(&wire[..]);
    assert_eq!(lines.next().unwrap(), Some(Line::Event(Event::Presence { at: 4 })));
    assert_eq!(lines.next().unwrap(), None);
}

#[test]
fn a_pending_listed_on_opening_reads_as_the_event_it_was() {
    let go = Go { word: "act.eval".into(), warn: false };
    let listed = pending_json("pnd_3", 1, "Ready to send", "why", b"/plan \x1b", Some(&go));
    let event = Event::Pending {
        id: "pnd_3".into(),
        pane: 1,
        what: "Ready to send".into(),
        why: "why".into(),
        payload: b"/plan \x1b".to_vec(),
        go: Some(go),
    };
    assert_eq!(pending_of(&listed), Some(event));
}

#[test]
fn a_project_opened_without_saying_how_streams_raw_output() {
    let line = br#"{"id":1,"method":"project.open","params":{"path":"/p","rows":24,"cols":80}}"#;
    let Some(Line::Call { call: Call::Open { raw, .. }, .. }) = Line::decode(line) else {
        panic!("an open")
    };
    assert!(raw, "a client that names no output gets raw");
    let other = br#"{"id":1,"method":"project.open","params":{"path":"/p","rows":24,"cols":80,"output":"some"}}"#;
    assert_eq!(Line::decode(other), None, "only raw or none");
}

#[test]
fn a_method_this_daemon_does_not_know_is_not_a_guess() {
    assert_eq!(Line::decode(br#"{"id":1,"method":"unit.teleport","params":{}}"#), None);
    assert_eq!(Line::decode(br#"{"method":"nothing.happened","params":{}}"#), None);
}

#[test]
fn a_key_is_not_written_where_a_call_is() {
    let call = Call::Voice(VoiceAct::Key(Some("sk-secret".into())));
    assert!(!format!("{call:?}").contains("secret"));
}
