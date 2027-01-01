//! A team whose agents run with no terminal: its steps are messages of their
//! queues, and what its harness says is what the team hears.

use serde_json::{Value, json};
use weft_proto::SessionVerb;

use super::*;

/// Speaks ACP, keeping each prompt it was handed by pane. What a prompt says
/// decides what it does: opening with `XHOLD` it runs until it is stopped,
/// `XDIE` ends the process the first time, `XFAIL` fails the first time,
/// `XASK` asks first, `XEDIT` makes a file, `XLEFT` leaves a command running
/// until `left-done` is there. An Eval's reader answers once its answer is there.
/// Each session's transcript is kept where its harness keeps it.
const APP: &str = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 1
me=$WEFT_PANE
printf '%s' "$WEFT_PANE_TOKEN" > "token-$me"
echo starts >> "log-$me"
mkdir -p "sessions/p/s$me"
keeps() { printf '%s\n' "{\"at\":\"$(date -u +%Y-%m-%dT%H:%M:%SZ)\",\"by\":\"$1\",\"text\":\"$2\"}" >> "sessions/p/s$me/record.jsonl"; }
say() { keeps agent "$1"; echo "{\"method\":\"session/update\",\"params\":{\"sessionId\":\"s$me\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"text\":\"$1\"}}}}"; }
ends() { echo "{\"id\":$1,\"result\":{\"stopReason\":\"$2\"}}"; }
signs() {
  named=$(printf '%s\n' "$line" | sed 's/.*"promptId":"\([^"]*\)".*/\1/')
  printf '%s\n' "{\"method\":\"_x.ai/queue/changed\",\"params\":{\"sessionId\":\"s$me\",\"entries\":[],\"runningPromptId\":\"$named\"}}"
}
once() { [ ! -e "$1-$me" ] && : > "$1-$me"; }
while read -r line; do
  id=$(printf '%s\n' "$line" | sed 's/.*"id":\([0-9]*\).*/\1/')
  case "$line" in *'"session/prompt"'*) printf '%s\n' "$line" >> "prompts-$me"
    keeps person "$(printf '%s\n' "$line" | sed 's/.*"text":"\(.*\)"}\].*/\1/')" ;; esac
  case "$line" in
    *'"initialize"'*) echo "{\"id\":$id,\"result\":{\"agentCapabilities\":{}}}" ;;
    *'"session/new"'*) echo "{\"id\":$id,\"result\":{\"sessionId\":\"s$me\",\"configOptions\":[{\"id\":\"m\",\"category\":\"model\",\"currentValue\":\"a\",\"options\":[]},{\"id\":\"e\",\"category\":\"thought_level\",\"currentValue\":\"low\",\"options\":[]}]}}" ;;
    *'"session/set_config_option"'*) printf '%s\n' "$line" >> "prompts-$me" ;;
    *'"session/load"'*) echo loads >> "log-$me"; echo "{\"id\":$id,\"result\":{}}" ;;
    *'"session/cancel"'*) ends "$(cat "turn-$me")" cancelled ;;
    *'"q1"'*) say allowed; ends "$(cat "turn-$me")" end_turn ;;
    *'"session/prompt"'*'Eval task'*) task=$(printf '%s\n' "$line" | sed 's/.*Eval task \([^:]*\):.*/\1/')
      while [ ! -e "done-$task" ]; do kill -0 $PPID 2> /dev/null || exit; sleep 0.05; done; ends "$id" end_turn ;;
    *'"session/prompt"'*'"text":"XHOLD'*) echo "$id" > "turn-$me"; signs ;;
    *'"session/prompt"'*XASK*) echo "$id" > "turn-$me"
      what=rm; case "$line" in *XASKPLAN*) what="the plan" ;; esac
      echo "{\"id\":\"q1\",\"method\":\"session/request_permission\",\"params\":{\"sessionId\":\"s$me\",\"toolCall\":{\"title\":\"$what\",\"rawInput\":{}},\"options\":[{\"optionId\":\"y\",\"kind\":\"allow_once\"}]}}" ;;
    *'"session/prompt"'*)
      case "$line" in *XDIE*) once died && exit ;; esac
      case "$line" in *XFAIL*) once failed && { signs; echo "{\"id\":$id,\"error\":{\"code\":-1,\"message\":\"overloaded\"}}"; continue; } ;; esac
      case "$line" in *XLEFT*)
        echo '{"method":"_x.ai/task_backgrounded","params":{"update":{"task_id":"c1","command":"cargo test"}}}'
        ( while [ ! -e left-done ]; do kill -0 $PPID 2> /dev/null || exit; sleep 0.05; done
          echo '{"method":"_x.ai/task_completed","params":{"update":{"task_snapshot":{"task_id":"c1"}}}}' ) & ;; esac
      say "first words"
      case "$line" in *XEDIT*)
        echo "{\"method\":\"session/update\",\"params\":{\"sessionId\":\"s$me\",\"update\":{\"sessionUpdate\":\"tool_call\",\"toolCallId\":\"e\",\"title\":\"run\",\"rawInput\":{\"command\":\"edit\"}}}}"
        sleep 0.1; echo "made by the edit tool $id" > proj/made.txt; sleep 0.1
        echo "{\"method\":\"session/update\",\"params\":{\"sessionId\":\"s$me\",\"update\":{\"sessionUpdate\":\"tool_call_update\",\"toolCallId\":\"e\",\"status\":\"completed\"}}}" ;; esac
      echo "{\"method\":\"session/update\",\"params\":{\"sessionId\":\"s$me\",\"update\":{\"sessionUpdate\":\"tool_call\",\"toolCallId\":\"t\",\"title\":\"ls\"}}}"
      say "It is "; say "done."; ends "$id" end_turn ;;
  esac
done
"#;

impl Daemon {
    /// Grok and Claude Code are both the script, with no terminal; the team's
    /// two agents run on Grok.
    pub(super) fn headless(trusted: bool) -> Self {
        let d = Self::with_files(TEAM_MD, &["grok"], &["grok"], |_, table| {
            let Some(headless) = table["headless"].as_table_mut() else { return };
            headless.insert("command".into(), toml::Value::Array(Vec::new()));
            headless.insert("plan_ready".into(), "the plan".into());
            headless.remove("replay");
            table["conversation"] =
                weft_core::harness::fixture::RECORD.parse::<toml::Table>().unwrap().into();
        });
        std::fs::write(d.dir.path().join("agent.sh"), APP).unwrap();
        for file in ["lead", "helper"] {
            let file = d.root.join(format!(".fab7/weaves/demo/agents/{file}.md"));
            let text = std::fs::read_to_string(&file).unwrap();
            std::fs::write(&file, text.replace("claude-code", "grok")).unwrap();
        }
        // SAFETY: nextest runs each test in a process of its own.
        unsafe { std::env::set_var("GROK_HOME", d.dir.path()) };
        if trusted {
            let text = format!("[folders.\"{}\"]\ntrusted = true\n", d.root.display());
            std::fs::write(d.dir.path().join("trusted_folders.toml"), text).unwrap();
        }
        d
    }

    fn open(&mut self) -> Value {
        let path = self.root.display().to_string();
        self.call(Call::Open { path, rows: 24, cols: 80, raw: false }).unwrap()
    }

    /// Start the team and have its lead ask the helper this; the step's id.
    pub(super) fn asked(&mut self, text: &str) -> (u32, String) {
        self.open();
        let lead = self.start_demo();
        self.wait_for("the lead is at rest", |d| d.state()["lead"]["received"] == true);
        let verb = WeaveVerb::Ask {
            agent: "helper".into(),
            from: None,
            after: None,
            text: text.into(),
            build: None,
        };
        let step = self.lead_verb(lead, verb).unwrap()["step"].as_str().unwrap().to_string();
        (lead, step)
    }

    fn step(&self) -> Value {
        let state = self.state();
        let item = state["items"].as_object().and_then(|i| i.values().next().cloned());
        item.map(|i| i["steps"][0].clone()).unwrap_or_default()
    }

    pub(super) fn step_is(&mut self, state: &str) -> Value {
        self.wait_for(&format!("the step is {state}"), |d| d.step()["state"] == state);
        self.step()
    }

    /// The prompts handed to this agent.
    fn prompts(&self, pane: u64) -> Vec<String> {
        let text = std::fs::read_to_string(self.dir.path().join(format!("prompts-{pane}")));
        text.unwrap_or_default().lines().map(str::to_string).collect()
    }

    fn session(&mut self, pane: u64, verb: SessionVerb) -> Result<Value, String> {
        self.call(Call::Session { pane: pane as u32, verb })
    }

    /// Whether this agent has a process, as a window that opens is told.
    fn is_open(&mut self, pane: u64) -> bool {
        let path = self.root.to_string_lossy().into_owned();
        let open = Call::Open { rows: 24, cols: 80, path, raw: false };
        let sessions = self.call(open).unwrap()["sessions"].clone();
        let mut all = sessions.as_array().unwrap().iter();
        all.any(|s| s["pane"] == pane && s["runs"] == "headless")
    }

    /// What this agent asks the person now, as a window that opens is told.
    fn asks(&mut self, pane: u64) -> Value {
        let path = self.root.to_string_lossy().into_owned();
        let open = Call::Open { rows: 24, cols: 80, path, raw: false };
        let sessions = self.call(open).unwrap()["sessions"].clone();
        let mine = sessions.as_array().unwrap().iter().find(|s| s["pane"] == pane);
        mine.unwrap()["asks"].clone()
    }

    fn inbox(&mut self, pane: u64, id: &str, act: &str) -> Result<Value, String> {
        self.session(pane, SessionVerb::Inbox { id: id.into(), act: act.into() })
    }

    /// The team's one item: its id and how it stands.
    pub(super) fn item(&self) -> (String, Value) {
        let items = self.state()["items"].as_object().cloned().unwrap_or_default();
        items.into_iter().next().unwrap()
    }

    /// What an Eval of this unit would read now, and how its last one stands.
    fn review(&mut self, unit: &str) -> Value {
        let (what, unit, pane) = ("review".into(), unit.into(), None);
        let (before, after, q) = (None, None, None);
        self.call(Call::Read { what, unit, pane, before, after, q }).unwrap()
    }

    pub(super) fn eval(&mut self, unit: &str, request: &str) -> Result<String, String> {
        let (unit, request) = (unit.into(), request.into());
        let (harness, model, effort) = (None, None, None);
        let opened = self.call(Call::EvalOpen { unit, request, harness, model, effort })?;
        Ok(opened["eval"].as_str().unwrap().into())
    }

    /// Answer each task its readers are given, until this unit's Eval has
    /// completed.
    fn readers_answer(&mut self, unit: &str) -> Value {
        let until = Instant::now() + Duration::from_secs(20);
        let mut done = std::collections::BTreeSet::new();
        loop {
            assert!(Instant::now() < until, "its readers are done in time");
            for pane in 0..20 {
                for line in self.prompts(pane) {
                    let sent: Value = serde_json::from_str(&line).unwrap();
                    let said = sent["params"]["prompt"][0]["text"].as_str().unwrap_or_default();
                    if !said.starts_with("Eval task ") || !done.insert(said.to_string()) {
                        continue;
                    }
                    let id = crate::server::judges::tests::answer_prompt(&self.root, said).unwrap();
                    std::fs::write(self.dir.path().join(format!("done-{id}")), "").unwrap();
                }
            }
            let review = self.review(unit);
            if review["review"]["completed"].is_object() && review["review"]["open"].is_null() {
                return review;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// What the Eval was opened on, as its readers are told it.
    fn read_by(&self, eval: &str, key: &str) -> Vec<String> {
        let file = self.root.join(format!(".fab7/rf/evals/{eval}/brief.json"));
        let brief: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        let said = brief["unit"][key].as_array().cloned().unwrap_or_default();
        said.iter().map(|m| m["text"].as_str().unwrap().to_string()).collect()
    }

    fn cards(&self, kind: &str) -> Vec<Value> {
        let all = self.state()["cards"].as_array().cloned().unwrap_or_default();
        all.into_iter().filter(|c| c["kind"] == kind).collect()
    }
}

/// A hook of the lead's, as its harness's plugin sends one.
fn of_lead(d: &Daemon, lead: u32, hook: &str, forward: Option<&str>) -> weft_core::signal::Sent {
    weft_core::signal::Sent {
        hook: hook.into(),
        harness: "grok".into(),
        state: None,
        forward: forward.map(str::to_string),
        agent: Some("helper".into()),
        ..d.hook(lead, "lead-1", "working")
    }
}

#[test]
fn a_subagent_of_a_lead_with_no_terminal_takes_its_step_and_reports_by_its_hooks() {
    let mut d = Daemon::headless(true);
    let native = HELPER_MD.replace("harness: claude-code", "runs: native");
    std::fs::write(d.root.join(".fab7/weaves/demo/agents/helper.md"), native).unwrap();
    let (lead, _) = d.asked("List the files.");
    let line = std::fs::read_dir(d.root.join(".fab7/weft/weave/demo/steps")).unwrap();
    let file = line.flatten().next().unwrap().path();
    let step = d.step()["id"].as_str().unwrap().to_string();
    let mut spawn = of_lead(&d, lead, "PreToolUse", Some("native_spawn"));
    spawn.prompt = Some(super::super::spawn_line(&step, &file));
    d.signal(spawn);
    d.step_is("delivered");
    let mut starts = of_lead(&d, lead, "SubagentStart", None);
    (starts.started, starts.child) = (true, Some("a7".into()));
    d.signal(starts);
    let mut ends = of_lead(&d, lead, "SubagentStop", Some("native_report"));
    (ends.child, ends.said) = (Some("a7".into()), Some("a.rs".into()));
    d.signal(ends);
    assert_eq!(d.step_is("reported")["reply"], "a.rs");
}

#[test]
fn an_agent_runs_on_the_model_and_effort_its_file_names() {
    let mut d = Daemon::headless(true);
    let file = d.root.join(".fab7/weaves/demo/agents/helper.md");
    let text = std::fs::read_to_string(&file).unwrap();
    let text = text.replace("harness: grok", "harness: grok\n  model: big\n  effort: high");
    std::fs::write(&file, text).unwrap();
    d.asked("Reply OK.");
    let pane = d.step_is("reported")["pane"].as_u64().unwrap();
    let sent = d.prompts(pane);
    assert!(sent[0].contains("\"m\"") && sent[0].contains("\"big\""), "{}", sent[0]);
    assert!(sent[1].contains("\"e\"") && sent[1].contains("\"high\""), "{}", sent[1]);
    assert!(sent[2].contains("session/prompt"), "the choice goes first");
}

#[test]
fn in_turbo_what_an_agent_asks_to_do_is_allowed_at_once() {
    let mut d = Daemon::headless(true);
    let config = d.dir.path().join("weft/config.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&config, format!("turbo = true\n{text}")).unwrap();
    let (lead, _) = d.asked("XASK");
    assert_eq!(d.step_is("reported")["reply"], "allowed");
    assert_eq!(d.cards("asks_you"), [] as [Value; 0]);
    // One turn at a time: the report, which its words allow too, goes first.
    d.wait_for("the lead has the report", |d| {
        d.prompts(lead as u64).len() == 2 && d.session_of(lead)["turn"] == false
    });
    // A plan is the person's to approve.
    d.session(
        lead as u64,
        SessionVerb::Prompt { text: "XASKPLAN".into(), step: None, files: vec![] },
    )
    .unwrap();
    d.wait_for("it asks", |d| d.cards("asks_you").len() == 1);
    d.session(lead as u64, SessionVerb::Cancel).unwrap();
    d.wait_for("stopped", |d| d.cards("asks_you").is_empty());
    // Turned off, an agent that runs already asks its person again.
    let (scope, key) = ("machine".into(), vec!["turbo".into()]);
    d.call(Call::ConfigSet { scope, key, value: Some(json!(false)) }).unwrap();
    d.session(lead as u64, SessionVerb::Prompt { text: "XASK".into(), step: None, files: vec![] })
        .unwrap();
    d.wait_for("it asks", |d| d.cards("asks_you").len() == 1);
}

#[test]
fn a_step_is_a_message_of_its_agents_and_what_it_says_last_is_its_report() {
    let mut d = Daemon::headless(true);
    let (lead, step) = d.asked("Reply OK.");
    let done = d.step_is("reported");
    assert_eq!((&done["id"], &done["reply"]), (&json!(step), &json!("It is done.")));
    let pane = done["pane"].as_u64().unwrap();
    assert_eq!(d.prompts(pane).len(), 1);
    // Its lead is handed the report, once.
    d.wait_for("the lead has the report", |d| d.prompts(lead as u64).len() == 2);
    assert!(d.prompts(lead as u64)[1].contains("It is done."));
    d.wait_for("its mail is received", |d| d.mail_states().values().all(|s| s == "received"));
    let opened = d.open();
    assert_eq!(opened["sessions"].as_array().unwrap().len(), 2);
    d.stop_now();
    d.wait_for("both are gone", |d| {
        let mut w = d.watcher();
        std::mem::take(&mut w.opened)["sessions"] == json!([])
    });
}

#[test]
fn a_step_that_gave_no_sign_waits_for_the_person_on_its_team_and_goes_again_as_another() {
    let mut d = Daemon::headless(true);
    let (_, step) = d.asked("XDIE then reply OK.");
    let held = d.step_is("unconfirmed");
    let pane = held["pane"].as_u64().unwrap();
    let card = d.cards("unconfirmed");
    assert_eq!((card.len(), &card[0]["step"]), (1, &json!(step)), "{card:?}");
    // Its agent goes on with its session, and is handed nothing by itself.
    d.wait_for("its agent runs again", |d| {
        read_when(&d.dir.path().join(format!("log-{pane}")), |_| true).matches("starts").count()
            == 2
    });
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(d.prompts(pane).len(), 1);

    d.inbox(pane, &step, "send").unwrap();
    let done = d.step_is("reported");
    assert_ne!(done["id"], json!(step), "another send has another id");
    assert_eq!(done["tried"][0][0], json!(step));
    assert_eq!(d.cards("unconfirmed"), [] as [Value; 0]);
    assert_eq!(d.prompts(pane).len(), 2);
}

#[test]
fn a_step_the_person_takes_back_is_stopped_and_its_lead_told() {
    let mut d = Daemon::headless(true);
    let (lead, step) = d.asked("XDIE then reply OK.");
    let pane = d.step_is("unconfirmed")["pane"].as_u64().unwrap();
    d.inbox(pane, &step, "delete").unwrap();
    assert_eq!(d.step_is("stopped")["cause"], "the person took it back");
    assert_eq!(d.cards("unconfirmed"), [] as [Value; 0]);
    d.wait_for("the lead is told", |d| {
        d.prompts(lead as u64).iter().any(|p| p.contains("the person took it back"))
    });
}

#[test]
fn a_step_whose_turn_the_person_stops_is_no_report() {
    let mut d = Daemon::headless(true);
    d.asked("XHOLD");
    let pane = d.step_is("delivered")["pane"].as_u64().unwrap();
    d.session(pane, SessionVerb::Cancel).unwrap();
    let step = d.step_is("stopped");
    assert_eq!((&step["reply"], &step["tried"]), (&Value::Null, &json!([])));
}

/// Closing it would end the command.
#[test]
fn an_idle_agent_stays_open_while_a_command_it_started_still_runs() {
    // SAFETY: nextest runs each test in a process of its own.
    unsafe { std::env::set_var("WEFT_TEST_IDLE_MS", "300") };
    let mut d = Daemon::headless(true);
    let (lead, _) = d.asked("XLEFT test it");
    let left = d.step_is("reported")["pane"].as_u64().unwrap();
    let (agent, text) = ("helper".into(), "Read it".into());
    let verb = WeaveVerb::Ask { agent, from: None, after: None, text, build: None };
    d.lead_verb(lead, verb).unwrap();
    let other = move |d: &Daemon| {
        let items = d.state()["items"].as_object().cloned().unwrap_or_default();
        let mut steps = items.values().map(|i| &i["steps"][0]);
        steps.find(|s| s["pane"] != left && s["state"] == "reported")?["pane"].as_u64()
    };
    d.wait_for("the other's report", |d| other(d).is_some());
    let other = other(&d).unwrap();
    let closes = |d: &mut Daemon, pane| {
        let until = Instant::now() + Duration::from_secs(15);
        while d.is_open(pane) {
            assert!(Instant::now() < until, "pane {pane} closes in time");
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    closes(&mut d, other);
    assert!(d.is_open(left), "it rested first, and its command still runs");
    std::fs::write(d.dir.path().join("left-done"), "").unwrap();
    closes(&mut d, left);
}

#[test]
fn a_failed_step_holds_the_team_and_goes_again_as_another_once_the_person_resumes_it() {
    let mut d = Daemon::headless(true);
    let (_, step) = d.asked("XFAIL then reply OK.");
    assert_eq!(d.step_is("failed")["cause"], "overloaded");
    d.call(Call::Act {
        act: "weave.resume".into(),
        unit: Some("demo".into()),
        text: None,
        eval: None,
        draft: None,
    })
    .unwrap();
    let done = d.step_is("reported");
    assert_ne!(done["id"], json!(step));
}

#[test]
fn an_agent_that_asks_is_on_its_team_until_the_person_answers() {
    let mut d = Daemon::headless(true);
    d.asked("XASK");
    d.wait_for("it asks", |d| d.cards("asks_you").len() == 1);
    let pane = d.step()["pane"].as_u64().unwrap();
    let yes = SessionVerb::Answer {
        ask: d.asks(pane)[0]["id"].as_u64().unwrap(),
        allow: true,
        for_session: false,
        picked: Vec::new(),
    };
    d.session(pane, yes).unwrap();
    assert_eq!(d.step_is("reported")["reply"], "allowed");
    d.wait_for("it asks no more", |d| d.cards("asks_you").is_empty());
}

#[test]
fn a_lead_in_a_folder_its_app_would_ask_about_stands_there_for_the_person() {
    let mut d = Daemon::headless(false);
    d.open();
    let lead = d.start_demo();
    d.wait_for("the team says so", |d| d.cards("asks_you").len() == 1);
    assert_eq!(d.cards("not_sent")[0]["pane"], json!(lead), "its first words wait");
    assert!(d.prompts(lead as u64).is_empty());
}

#[test]
fn a_step_kept_from_an_earlier_weft_still_waits_on_its_team() {
    let mut d = Daemon::headless(true);
    let step = "6f1c2b7e-0000-4000-8000-000000000001";
    let run = json!({"from": null, "state": "open", "at": 1, "steps":
        [{"id": step, "agent": "helper", "pane": 3, "state": "sending"}]});
    let state = json!({"weave": "demo", "running": true, "trial": false, "items": {"i1": run},
        "lead": null, "staged": [], "queued": [], "triggers": [], "cards": []});
    let kept = d.root.join(".fab7/weft/weave/demo/state.json");
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    std::fs::write(&kept, state.to_string()).unwrap();
    let inboxes = d.dir.path().join("weft/inboxes");
    std::fs::create_dir_all(&inboxes).unwrap();
    for (id, session) in [(step, "s9"), ("6f1c2b7e-0000-4000-8000-000000000002", "s8")] {
        let message =
            json!({"id": id, "text": "Reply OK.", "at": 1, "state": "handed", "team": true});
        let kept = json!({"project": d.root, "harness": "grok", "folder": d.root,
            "session": session, "messages": [message]});
        std::fs::write(inboxes.join(format!("{session}.json")), kept.to_string()).unwrap();
    }

    // The other was its last lead's mail, which the next lead is told again.
    assert_eq!(d.open()["sessions"].as_array().unwrap().len(), 1);
    d.start_demo();
    let held = d.step_is("unconfirmed");
    assert_eq!(d.cards("unconfirmed").len(), 1);
    // Only the person sends it, in its own session once that runs.
    let pane = held["pane"].as_u64().unwrap();
    assert_eq!(d.inbox(pane, step, "send"), Err("not_running".into()));
    d.session(pane, SessionVerb::Resume).unwrap();
    d.inbox(pane, step, "send").unwrap();
    assert_eq!(d.step_is("reported")["tried"][0][0], json!(step));
}

#[test]
fn an_item_is_reviewed_by_what_it_is_for_and_a_decision_is_of_one_result() {
    crate::ringframe::tests::fixture_home();
    let mut d = Daemon::headless(true);
    d.open();
    let lead = d.start_demo();
    d.wait_for("the lead is at rest", |d| d.state()["lead"]["received"] == true);
    let prompt = SessionVerb::Prompt {
        text: "XHOLD Greet them in made.txt.".into(),
        step: None,
        files: vec![],
    };
    d.session(lead.into(), prompt).unwrap();
    d.wait_for("the lead works", |d| d.prompts(lead.into()).len() == 2);
    let ask = |after: Option<String>, text: &str| WeaveVerb::Ask {
        agent: "helper".into(),
        from: None,
        after,
        text: text.into(),
        build: None,
    };
    d.lead_verb(lead, ask(None, "XEDIT Write it.")).unwrap();
    d.step_is("reported");
    let (item, _) = d.item();
    let unit = format!("item:{item}");
    assert_eq!(d.review(&unit)["review"], Value::Null, "not done yet");
    assert_eq!(d.eval(&unit, "q0"), Err("nothing".into()));
    let ready = |item: &str| WeaveVerb::Ready {
        item: item.into(),
        text: "The greeting is there.".into(),
        without: vec![],
        not_done: false,
    };
    assert_eq!(d.lead_verb(lead, ready(&item)).unwrap()["state"], "done");
    let review = d.review(&unit)["review"].clone();
    assert_eq!(review["files"][0]["path"], "made.txt", "{review}");
    // With auto_eval off, what is done is the person's to review.
    assert_eq!((&review["open"], &review["completed"]), (&Value::Null, &Value::Null));

    let eval = d.eval(&unit, "q1").unwrap();
    let asked = d.read_by(&eval, "messages");
    assert_eq!(asked, ["Ask the helper to reply OK.", "XHOLD Greet them in made.txt."]);
    let said = d.read_by(&eval, "replies");
    assert_eq!(said[0], "XEDIT Write it.");
    assert!(said.contains(&"The greeting is there.".into()), "{said:?}");
    let read = d.readers_answer(&unit);
    assert_eq!(read["review"]["completed"]["eval_id"], json!(eval));
    assert_eq!(d.item().1["state"], "done", "an Eval decides nothing");

    let (act, text) = ("seal".into(), Some("rejected".into()));
    let draft = Some(weft_core::ask::Draft { git_note: true, ..Default::default() });
    let sealed = d.call(Call::Act { act, unit: None, text, eval: Some(eval), draft }).unwrap();
    assert_eq!(sealed["note"]["commit"], Value::Null, "nothing is committed");
    assert!(sealed["note"]["failed"].is_string(), "{sealed}");
    d.wait_for("it is recorded", |d| d.ledger().iter().any(|e| e["type"] == "seal.created"));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(d.item().1["state"], "done", "a decision closes nothing and asks for nothing");

    d.lead_verb(lead, ask(Some(item.clone()), "Say it once more.")).unwrap();
    d.wait_for("it goes on", |d| {
        let i = d.item().1;
        i["state"] == "working" && i["steps"][1]["state"] == "reported"
    });
    assert_eq!(d.review(&unit)["review"], Value::Null);
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(d.lead_verb(lead, ready(&item)).unwrap()["state"], "done");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(d.item().1["state"], "done", "that Seal was of what it was");
    let now = d.review(&unit)["review"]["completed"]["current"].clone();
    assert_eq!(now, json!(false));
}
