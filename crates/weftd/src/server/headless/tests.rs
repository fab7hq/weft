//! Agents through a real daemon, on a stand-in app.

use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use weft_core::harness::{Harnesses, fixture::file};
use weft_core::signal::Sent;
use weft_proto::{Call, Line, Lines, PROTOCOL};

use super::*;

/// A harness that speaks ACP with `headless` as its first word, and else
/// is a terminal. Each process writes a line as it starts and one as it
/// ends, so that two at once would show. What it waits for only its test
/// writes: it goes when the test's process has.
const APP: &str = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 1
echo "$WEFT_PANE_TOKEN" > token
if [ "$1" = usage ]; then echo asked >> usages; exec cat usage; fi
own() { /usr/bin/perl -MPOSIX -e 'POSIX::setsid(); exec @ARGV' "$@"; }
if [ "$1" != headless ]; then
  # A helper of its own, there before it says that it runs.
  rm -f helps; own /bin/sh -c 'touch helps; exec /bin/sleep 605' &
  while [ ! -e helps ]; do sleep 0.01; done
  echo "terminal $*" >> log
  trap 'echo "terminal ends" >> log; exit' HUP TERM
  stty -echo
  while read -r line; do
    [ "$line" = work ] && { own /bin/sleep 604 & }
    [ "$line" = quit ] && { echo "terminal ends" >> log; exit; }
    echo "typed $line" >> log
  done
fi
echo "$*" >> log
while read -r line; do
  case "$line" in *'"session/prompt"'* | *'"session/set_mode"'*) printf '%s\n' "$line" >> told ;; esac
  id=$(printf '%s\n' "$line" | sed 's/.*"id":\([0-9]*\).*/\1/')
  case "$line" in
    *'"initialize"'*) if [ -e sees ]; then can='"promptCapabilities":{"image":true}'; fi
      echo "{\"id\":$id,\"result\":{\"agentCapabilities\":{$can}}}" ;;
    *'"session/set_config_option"'*) echo "picked $line" >> log ;;
    *'"session/new"'*) if [ -e shut ]; then echo "{\"id\":$id,\"error\":{\"code\":-32603,\"message\":\"no such model\"}}"; continue; fi
      while [ -e slow ]; do kill -0 $PPID 2> /dev/null || exit; sleep 0.05; done; if mkdir first 2> /dev/null; then s=s1; else s=s$$; fi
      echo "{\"id\":$id,\"result\":{\"sessionId\":\"$s\"}}" ;;
    *'"session/load"'*) echo "loads" >> log; cat past 2> /dev/null; echo "{\"id\":$id,\"result\":{}}" ;;
    *'Eval task'*) task=$(echo "$line" | sed 's/.*Eval task \([^:]*\):.*/\1/')
      while [ ! -e "done-$task" ]; do kill -0 $PPID 2> /dev/null || exit; sleep 0.05; done
      echo "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}" ;;
    *ask*) echo "$id" > prompt; more=; case "$line" in *wider*) more=',"cwd":"/"' ;; *slowly*) touch slowly ;; esac
      echo '{"id":"q1","method":"session/request_permission","params":{"sessionId":"s1","toolCall":{"title":"rm","rawInput":{"command":"rm it","description":"step '$id'"'$more'}},"options":[{"optionId":"y","kind":"allow_once"},{"optionId":"n","kind":"reject_once"}]}}' ;;
    *'"q1"'*) echo "answered $line" >> log; [ -e slowly ] && { sleep 0.5; echo refused >> log; }; echo "{\"id\":$(cat prompt),\"result\":{\"stopReason\":\"end_turn\"}}" ;;
    *"no room"*) if [ -e stays ]; then echo "{\"id\":$id,\"error\":{\"code\":-32600,\"message\":\"not now\"}}"; else echo "took it" >> log; echo "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"; fi ;;
    *stay*) echo "$id" > stays ;;
    *linger*) echo "lingers $$" >> log; while [ ! -e go-on ]; do kill -0 $PPID 2> /dev/null || exit; sleep 0.05; done
      echo "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}" ;;
    *think*) echo '{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_thought_chunk","content":{"text":"hm"}}}}'
      while [ ! -e tool ]; do kill -0 $PPID 2> /dev/null || exit; sleep 0.05; done
      echo '{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call","toolCallId":"t9","title":"Bash","rawInput":{"command":"cargo test -p login"}}}}'
      while [ ! -e ran ]; do kill -0 $PPID 2> /dev/null || exit; sleep 0.05; done
      echo '{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call_update","toolCallId":"t9","status":"completed"}}}'
      while [ ! -e write ]; do kill -0 $PPID 2> /dev/null || exit; sleep 0.05; done
      echo '{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"text":"done"}}}}'
      while [ ! -e end ]; do kill -0 $PPID 2> /dev/null || exit; sleep 0.05; done
      echo "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}" ;;
    *edit*) echo "$id" > prompt
      echo '{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call","toolCallId":"t1","title":"run","rawInput":{"command":"edit"}}}}'
      sleep 0.1; echo "made by the edit tool $id" > proj/made.txt
      case "$line" in *data*) mkdir -p proj/out; for i in $(seq 40); do
        yes "a line of output" | head -c 40000 > "proj/out/$i.log"; done ;; esac; sleep 0.1
      echo '{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"completed"}}}'
      echo "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}" ;;
    *leave*)
      echo '{"method":"_x.ai/task_backgrounded","params":{"sessionId":"s1","update":{"task_id":"t1","command":"cargo test"}}}'
      echo "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
      (while [ ! -e left-done ]; do kill -0 $PPID 2> /dev/null || exit; sleep 0.05; done
       echo '{"method":"_x.ai/task_completed","params":{"sessionId":"s1","update":{"task_snapshot":{"task_id":"t1"}}}}') & ;;
    *ampersand*)
      own /bin/sh -c '/bin/sleep 603 &'
      echo "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}" ;;
    *rouse*)
      echo '{"method":"_x.ai/task_backgrounded","params":{"sessionId":"s1","update":{"task_id":"t1","command":"cargo test"}}}'
      echo "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
      (while [ ! -e left-done ]; do kill -0 $PPID 2> /dev/null || exit; sleep 0.05; done
       echo '{"method":"_x.ai/task_completed","params":{"sessionId":"s1","update":{"task_snapshot":{"task_id":"t1","exit_code":1}}}}'
       echo '{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"text":"One failed."}}}}'
       case "$line" in *"until stopped"*) touch own; while [ -e own ]; do kill -0 $PPID 2> /dev/null || exit; sleep 0.05; done; how=cancelled ;; *) how=end_turn ;; esac
       echo '{"method":"_x.ai/session_notification","params":{"sessionId":"s1","update":{"sessionUpdate":"turn_completed","stop_reason":"'$how'"}}}') & ;;
    *delegate*)
      echo '{"method":"_x.ai/session_notification","params":{"sessionId":"s1","update":{"sessionUpdate":"subagent_spawned","subagent_id":"c1","description":"Look"}}}'
      echo '{"method":"session/update","params":{"sessionId":"c1","update":{"sessionUpdate":"user_message_chunk","content":{"text":"Find who calls it."}}}}'
      case "$line" in *"may it"*) for q in c-first c-again; do echo '{"id":"'$q'","method":"session/request_permission","params":{"sessionId":"c1","toolCall":{"toolCallId":"t3","title":"rm","rawInput":{"command":"rm it"}},"options":[{"optionId":"y","kind":"allow_once"},{"optionId":"n","kind":"reject_once"}]}}'; done ;; esac
      echo "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
      echo '{"method":"session/update","params":{"sessionId":"c1","update":{"sessionUpdate":"tool_call","toolCallId":"t2","title":"Read","rawInput":{"path":"src/sync.rs"}}}}'
      (while [ ! -e child-done ]; do kill -0 $PPID 2> /dev/null || exit; sleep 0.05; done
       echo '{"method":"session/update","params":{"sessionId":"c1","update":{"sessionUpdate":"agent_message_chunk","content":{"text":"Two callers.\\nBoth in sync."}}}}'
       echo '{"method":"_x.ai/session_notification","params":{"sessionId":"s1","update":{"sessionUpdate":"subagent_finished","subagent_id":"c1","status":"completed"}}}') & ;;
    *die*) exit ;;
    *'"session/cancel"'*) rm -f own; if [ -e stays ]; then echo "{\"id\":$(cat stays),\"result\":{\"stopReason\":\"cancelled\"}}"; rm stays; fi ;;
    *'"_x.ai/subagent/cancel"'*) printf '%s\n' "$line" > told-stop ;;
    *'"session/prompt"'*)
      echo '{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"text":"hi"}}}}'
      echo "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}" ;;
  esac
done
echo "headless ends" >> log
"#;

struct Bench {
    dir: tempfile::TempDir,
    root: PathBuf,
    h: Harness,
    daemon: std::thread::JoinHandle<()>,
    writer: UnixStream,
    lines: Lines<UnixStream>,
    calls: u64,
    /// The last state told of the agent, and what it said.
    state: Value,
    said: Vec<Value>,
    /// The last state told of each reader of an Eval, by its pane.
    readers: std::collections::BTreeMap<u64, Value>,
    /// How often clients were told that the agent began to wait for its
    /// person.
    waits: usize,
}

fn serve(dir: &Path, h: Harness) -> (std::thread::JoinHandle<()>, UnixStream) {
    let (sock, config) = (dir.join("s"), dir.join("weft/config.toml"));
    let at = sock.clone();
    let daemon = std::thread::spawn(move || {
        Session::serve_with(&at, &config, Some(Harnesses(vec![h]))).unwrap();
    });
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(stream) = UnixStream::connect(&sock) {
            return (daemon, stream);
        }
        assert!(Instant::now() < until, "no daemon");
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl Bench {
    /// A daemon with one harness, whose record trusts the project or not.
    fn new(trusted: bool) -> Self {
        Self::made(trusted, |_| {})
    }

    fn made(trusted: bool, change: impl Fn(&mut Harness)) -> Self {
        let dir = tempfile::Builder::new().prefix("hl").tempdir_in("/tmp").unwrap();
        let root = dir.path().join("proj").canonicalize().unwrap_or_else(|_| {
            std::fs::create_dir_all(dir.path().join("proj")).unwrap();
            dir.path().join("proj").canonicalize().unwrap()
        });
        std::fs::write(dir.path().join("app.sh"), APP).unwrap();
        let mut table = file("grok");
        table["program"] = json!("/bin/sh");
        table["args"] = json!([dir.path().join("app.sh")]);
        table["headless"]["command"] = json!(["headless"]);
        table["headless"].as_object_mut().unwrap().remove("replay");
        table.as_object_mut().unwrap().remove("limits");
        table["conversation"] = weft_core::harness::fixture::record();
        let mut h = Harness::of("app", &table).unwrap();
        change(&mut h);
        // SAFETY: nextest runs each test in a process of its own.
        unsafe { std::env::set_var(h.config_env.as_ref().unwrap(), dir.path()) };
        std::fs::create_dir_all(dir.path().join("weft")).unwrap();
        let (daemon, writer) = serve(dir.path(), h.clone());
        let lines = Lines::new(writer.try_clone().unwrap());
        let mut b = Bench {
            dir,
            root,
            h,
            daemon,
            writer,
            lines,
            calls: 0,
            state: Value::Null,
            said: Vec::new(),
            readers: Default::default(),
            waits: 0,
        };
        if trusted {
            b.trust();
        }
        b.hello("weft-desktop");
        b
    }

    fn hello(&mut self, client: &str) {
        self.call(Call::Hello { client: client.into(), protocol: PROTOCOL }).unwrap();
        let path = self.root.display().to_string();
        self.call(Call::Open { path, rows: 24, cols: 80, raw: true }).unwrap();
    }

    /// What another client is answered as it opens the project.
    fn opened_again(&self, to: &mut UnixStream) -> Value {
        use std::io::Write as _;
        let path = self.root.display().to_string();
        for (id, call) in [
            (1, Call::Hello { client: "weft-desktop".into(), protocol: PROTOCOL }),
            (2, Call::Open { path, rows: 24, cols: 80, raw: true }),
        ] {
            to.write_all(&Line::Call { id, call }.encode()).unwrap();
        }
        let mut lines = Lines::new(to.try_clone().unwrap());
        loop {
            if let Line::Result { id: 2, result } = lines.next().unwrap().unwrap() {
                return result;
            }
        }
    }

    fn trust(&self) {
        let text = format!("[folders.\"{}\"]\ntrusted = true\n", self.root.display());
        std::fs::write(self.dir.path().join("trusted_folders.toml"), text).unwrap();
    }

    fn send(&mut self, id: u64, call: Call) {
        use std::io::Write as _;
        self.writer.write_all(&Line::Call { id, call }.encode()).unwrap();
    }

    /// What `name` beside the app holds, once it holds something.
    fn file(&self, name: &str) -> String {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            match std::fs::read_to_string(self.dir.path().join(name)) {
                Ok(text) if !text.is_empty() => return text,
                _ => assert!(Instant::now() < until, "no {name}"),
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn call(&mut self, call: Call) -> Result<Value, String> {
        self.calls += 1;
        let id = self.calls;
        self.send(id, call);
        loop {
            match self.next() {
                Line::Result { id: of, result } if of == id => return Ok(result),
                Line::Error { id: of, code, .. } if of == id => return Err(code),
                _ => {}
            }
        }
    }

    fn next(&mut self) -> Line {
        let line = self.lines.next().expect("a line").expect("the daemon");
        match &line {
            Line::Event(Out::Session { state }) if state["pane"] != json!(0) => {
                self.readers.insert(state["pane"].as_u64().unwrap(), state.clone());
            }
            Line::Event(Out::Session { state }) => {
                let waits = |state: &Value| {
                    let shown = serde_json::from_value::<session::Session>(state.clone());
                    shown.is_ok_and(|s| s.turn_now() == Some(Turn::Waiting))
                };
                self.waits += usize::from(waits(state) && !waits(&self.state));
                self.state = state.clone();
            }
            Line::Event(Out::Said { said, .. }) => self.said.push(said.clone()),
            _ => {}
        }
        line
    }

    /// The daemon stops and another one starts, and the project is opened
    /// in it: what its answer says of the first agent.
    fn restart(mut self) -> (Self, Value) {
        self.call(Call::Shutdown).unwrap();
        self.daemon.join().unwrap();
        (self.daemon, self.writer) = serve(self.dir.path(), self.h.clone());
        self.lines = Lines::new(self.writer.try_clone().unwrap());
        self.call(Call::Hello { client: "weft-desktop".into(), protocol: PROTOCOL }).unwrap();
        let opened = self.open();
        (self, opened["sessions"][0].clone())
    }

    /// Have it ask before a tool, and give the request's id.
    fn asks(&mut self) -> u64 {
        self.say("ask first");
        while self.state["asks"] == json!([]) {
            self.next();
        }
        self.state["asks"][0]["id"].as_u64().unwrap()
    }

    /// What was sent to its app, in order.
    fn prompts(&self) -> Vec<&str> {
        self.said.iter().filter_map(|s| s["prompt"].as_str()).collect()
    }

    /// Each message that is not with the agent, and why.
    fn inbox(&self) -> Vec<(String, String)> {
        let text = |v: &Value| v.as_str().unwrap().to_string();
        let all = self.state["inbox"].as_array().unwrap();
        all.iter().map(|m| (text(&m["text"]), text(&m["state"]))).collect()
    }

    fn first(&self) -> String {
        self.state["inbox"][0]["id"].as_str().unwrap().into()
    }

    fn act(&mut self, id: &str, act: &str) -> Result<Value, String> {
        self.verb(SessionVerb::Inbox { id: id.into(), act: act.into() })
    }

    fn start(&mut self, session: Option<&str>) -> u32 {
        let session = session.map(str::to_string);
        let call =
            Call::StartSession { harness: "app".into(), session, folder: None, account: None };
        self.call(call).unwrap()["pane"].as_u64().unwrap() as u32
    }

    fn verb(&mut self, verb: SessionVerb) -> Result<Value, String> {
        self.call(Call::Session { pane: 0, verb })
    }

    fn say(&mut self, text: &str) {
        self.verb(SessionVerb::Prompt { text: text.into(), step: None, files: vec![] }).unwrap();
    }

    /// Hear until the agent stands so.
    fn until(&mut self, runs: &str, turn: Option<bool>) {
        let quiet = Some(Duration::from_secs(20));
        self.writer.set_read_timeout(quiet).unwrap();
        while self.state["runs"] != runs || self.state["turn"] != json!(turn) {
            self.next();
        }
    }

    /// The same of an agent that is not the first.
    fn other(&mut self, pane: u32, runs: &str, turn: Option<bool>) {
        self.writer.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let is = |s: &Value| s["runs"] == runs && s["turn"] == json!(turn);
        while !self.readers.get(&u64::from(pane)).is_some_and(is) {
            self.next();
        }
    }

    fn terminal(&mut self) {
        self.verb(SessionVerb::Terminal { rows: 24, cols: 80, light: false }).unwrap();
    }

    fn types(&mut self, line: &str) {
        let bytes = format!("{line}\n").into_bytes();
        self.call(Call::Input { pane: 0, bytes }).unwrap();
    }

    /// A hook of the app's, as `weft-signal` sends one.
    fn hook(&mut self, session: &str, state: &str) {
        use std::io::Write as _;
        let token = std::fs::read_to_string(self.dir.path().join("token")).unwrap();
        let sent = Sent {
            harness: "app".into(),
            hook: "h".into(),
            session: session.into(),
            workspace: Some(self.root.display().to_string()),
            state: Some(state.into()),
            pane: Some(0),
            token: Some(token.trim().into()),
            goal_going: None,
            ..Default::default()
        };
        let mut to = UnixStream::connect(self.dir.path().join("s")).unwrap();
        to.write_all(&Line::Event(Out::Signal(Box::new(sent))).encode()).unwrap();
    }

    fn log(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.dir.path().join("log")).unwrap_or_default();
        text.lines().map(str::to_string).collect()
    }

    fn logs(&self, line: &str) {
        let until = Instant::now() + Duration::from_secs(20);
        while !self.log().iter().any(|l| l == line) {
            assert!(Instant::now() < until, "no {line:?} in {:?}", self.log());
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn a_new_session_offers_the_apps_models_while_it_starts_and_runs_on_the_one_picked() {
    let b = Bench::new(true);
    let model = |id: &str, efforts: &[&str]| {
        let named = |id: &&str| json!({"id": id, "name": id});
        let efforts: Vec<Value> = efforts.iter().map(named).collect();
        json!({"id": id, "name": id.to_uppercase(), "efforts": efforts})
    };
    let models = [model("big", &["low", "max"]), model("small", &["low"])];
    let kept = json!({"app": {"model": "big", "effort": "max", "models": models}});
    std::fs::write(b.dir.path().join("weft/models.json"), kept.to_string()).unwrap();
    let (mut b, _) = b.restart();

    std::fs::write(b.dir.path().join("slow"), "").unwrap();
    b.start(None);
    b.until("starting", Some(false));
    assert_eq!((&b.state["model"], &b.state["effort"]), (&json!("big"), &json!("max")));
    assert_eq!(b.state["models"][1], json!({"id": "small", "name": "SMALL"}));
    let pick = |model: Option<&str>, effort: Option<&str>| SessionVerb::Pick {
        model: model.map(str::to_string),
        effort: effort.map(str::to_string),
    };
    b.verb(pick(None, Some("max"))).unwrap();
    b.verb(pick(Some("small"), None)).unwrap();
    b.verb(pick(None, Some("low"))).unwrap();
    assert_eq!((&b.state["model"], &b.state["effort"]), (&json!("small"), &json!("low")));
    assert_eq!(b.state["efforts"], json!([{"id": "low", "name": "low"}]));

    std::fs::remove_file(b.dir.path().join("slow")).unwrap();
    b.until("headless", Some(false));
    let picked = || b.log().iter().filter(|l| l.starts_with("picked")).count();
    while picked() < 2 {
        std::thread::sleep(Duration::from_millis(20));
    }
    let said: Vec<String> = b.log().into_iter().filter(|l| l.starts_with("picked")).collect();
    assert!(said[0].contains("\"small\"") && said[1].contains("\"low\""), "{said:?}");
}

#[test]
fn a_session_that_starts_brings_its_apps_kept_models_up_to_date() {
    let mut b = Bench::made(true, |h| {
        // It lists its models as each of its sessions starts.
        let mut how = Harness::of("claude", &file("claude-code")).unwrap().headless;
        how.command = vec!["headless".into()];
        h.headless = how;
    });
    let app = r#"while read -r line; do
  id=$(printf '%s\n' "$line" | sed 's/.*"request_id":"\([^"]*\)".*/\1/')
  case "$line" in
    *'"initialize"'*) said='"models":[{"value":"new","resolvedModel":"new","displayName":"New","supportedEffortLevels":["low"]}]' ;;
    *) said='"applied":{"model":"new","effort":"low"}' ;;
  esac
  echo '{"type":"control_response","response":{"subtype":"success","request_id":"'$id'","response":{'$said'}}}'
done
"#;
    std::fs::write(b.dir.path().join("app.sh"), app).unwrap();
    // The app did not say what a new session starts on.
    let kept = b.dir.path().join("weft/models.json");
    let old = json!({"app": {"model": "", "effort": null, "models": []}});
    std::fs::write(&kept, old.to_string()).unwrap();
    (b, _) = b.restart();

    b.start(None);
    b.until("headless", Some(false));
    let said = || -> Value { serde_json::from_slice(&std::fs::read(&kept).unwrap()).unwrap() };
    let until = Instant::now() + Duration::from_secs(20);
    while said()["app"]["models"] == json!([]) {
        assert!(Instant::now() < until, "{}", said());
        std::thread::sleep(Duration::from_millis(20));
    }
    let efforts = json!([{"id": "low", "name": "low"}]);
    assert_eq!(said()["app"]["model"], "new");
    assert_eq!(said()["app"]["models"], json!([{"id": "new", "name": "New", "efforts": efforts}]));
}

#[test]
fn a_prompt_is_answered_and_a_request_waits_for_the_person() {
    let begun = now_millis() as u64;
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("hello");
    b.until("headless", Some(true));
    b.until("headless", Some(false));
    assert!(b.said.contains(&json!({"words": "hi", "child": null})), "{:?}", b.said);

    b.say("ask first");
    while b.state["asks"] == json!([]) {
        b.next();
    }
    let ask = b.state["asks"][0]["id"].as_u64().unwrap();
    assert_eq!(b.state["asks"][0]["command"], json!("rm it"));
    assert!(ask > begun, "never the number of one asked before weftd began: {ask}");
    let yes = SessionVerb::Answer { ask, allow: true, for_session: false, picked: Vec::new() };
    b.verb(yes.clone()).unwrap();
    b.until("headless", Some(false));
    assert_eq!(b.state["asks"], json!([]));
    assert_eq!(b.verb(yes), Err("no_ask".into()), "one answer each");
    let answered = b.log().into_iter().find(|l| l.starts_with("answered")).unwrap();
    assert!(answered.contains("\"y\""), "{answered}");
}

/// Each step of a turn is said as its app tells it, and nothing is said
/// once the app says nothing more of it.
#[test]
fn a_turn_says_what_it_does_by_its_apps_events() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("think");
    let doing = |b: &mut Bench, kind: &str| {
        while b.state["doing"]["kind"] != kind {
            b.next();
        }
        b.state["doing"].clone()
    };
    let thinking = doing(&mut b, "thinking");
    std::fs::write(b.dir.path().join("tool"), "").unwrap();
    let tool = doing(&mut b, "tool");
    assert_eq!((&tool["tool"], &tool["arg"]), (&json!("Bash"), &json!("cargo test -p login")));
    assert!(tool["since"].as_i64() >= thinking["since"].as_i64(), "{tool} {thinking}");
    std::fs::write(b.dir.path().join("ran"), "").unwrap();
    while !b.state["doing"].is_null() {
        b.next();
    }
    assert_eq!(b.state["turn"], json!(true), "a turn that goes on says only that it works");
    std::fs::write(b.dir.path().join("write"), "").unwrap();
    doing(&mut b, "writing");
    std::fs::write(b.dir.path().join("end"), "").unwrap();
    b.until("headless", Some(false));
    assert!(b.state["doing"].is_null(), "{}", b.state);
}

/// A tool its app names otherwise is said by what a person calls it.
#[test]
fn a_tool_is_said_by_what_a_person_calls_it() {
    let mut b = Bench::made(true, |h| {
        h.headless.tools.insert("Bash".into(), "Shell".into());
    });
    b.start(None);
    b.until("headless", Some(false));
    b.say("think");
    std::fs::write(b.dir.path().join("tool"), "").unwrap();
    while b.state["doing"]["kind"] != "tool" {
        b.next();
    }
    assert_eq!(b.state["doing"]["tool"], json!("Shell"), "{}", b.state);
    std::fs::write(b.dir.path().join("end"), "").unwrap();

    let mut b = Bench::made(true, |h| {
        h.headless.tools.insert("rm".into(), "Remove".into());
    });
    b.start(None);
    b.until("headless", Some(false));
    b.say("ask first");
    while b.state["asks"][0].is_null() {
        b.next();
    }
    assert_eq!(b.state["asks"][0]["tool"], json!("Remove"), "{}", b.state);
}

/// An app that says what `harness` was recorded to say, each time once
/// Weft has said what it was told then. What Weft asks about the app
/// itself is no part of the recording. How many prompts it takes.
fn recorded(dir: &Path, harness: &str, op: &str) -> usize {
    let from = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/agent");
    let text = std::fs::read_to_string(format!("{from}/{harness}-{op}.jsonl")).unwrap();
    let mut app = String::from(
        r#"heard() {
  while read -r l; do
    case "$l" in
      *'"id":"models"'*|*'"id":"account"'*|*'"id":"hooks"'*|*'"request_id":"settings"'*) ;;
      *) return ;;
    esac
  done
  exit
}
"#,
    );
    // It names a prompt by the id it came with.
    let mut prompt = "none".to_string();
    for line in text.lines() {
        let line: Value = serde_json::from_str(line).unwrap();
        if line["way"] == "out" {
            app += "heard\n";
            if let Some(id) = line["v"]["uuid"].as_str() {
                app += r#"id=$(echo "$l" | sed 's/.*"uuid":"\([^"]*\)".*/\1/')"#;
                app += "\n";
                prompt = id.to_string();
            }
        } else {
            let said = line["v"].to_string().replace('\'', r"'\''");
            let said = said.replace(&prompt, r#"'"$id"'"#);
            app += &format!("printf '%s\\n' '{said}'\n");
        }
    }
    std::fs::write(dir.join("app.sh"), app + "cat > /dev/null\n").unwrap();
    let prompts = |l: &&str| l.starts_with(r#"{"way":"out""#) && l.contains("Please do it.");
    text.lines().filter(prompts).count()
}

/// Each interface, by the recordings of the harnesses that speak it: the
/// person is told once of each request, and a client that connects while
/// one waits is shown the same one and tells no one again.
#[test]
fn a_request_is_told_once_and_a_client_that_connects_adds_none() {
    for harness in ["claude-code", "codex", "grok", "antigravity"] {
        for (op, answers) in [("permission", vec![false, true, false]), ("question", vec![true])] {
            let mut b = Bench::made(true, |h| {
                let mut how = Harness::of(harness, &file(harness)).unwrap().headless;
                how.command = vec!["headless".into()];
                how.own_model = None;
                h.headless = how;
            });
            let prompts = recorded(b.dir.path(), harness, op);
            b.start(None);
            b.until("headless", Some(false));
            let mut answers = answers.into_iter();
            let (mut asked, mut seen) = (0, Vec::new());
            for _ in 0..prompts {
                b.say("Please do it.");
                b.until("headless", Some(true));
                while b.state["asks"] == json!([]) && b.state["turn"] == json!(true) {
                    b.next();
                }
                let Some(ask) = b.state["asks"].get(0).cloned() else { continue };
                asked += 1;
                assert!(!seen.contains(&ask["id"]), "{harness} {op}: another request");
                seen.push(ask["id"].clone());
                let mut to = UnixStream::connect(b.dir.path().join("s")).unwrap();
                let opened = b.opened_again(&mut to);
                assert_eq!(opened["sessions"][0]["asks"], json!([ask]), "{harness} {op}");
                let (id, allow) = (ask["id"].as_u64().unwrap(), answers.next().unwrap());
                let picked = vec![vec!["Amber".into()]];
                let answer = SessionVerb::Answer { ask: id, allow, for_session: false, picked };
                b.verb(answer).unwrap();
                b.until("headless", Some(false));
                assert_eq!(b.state["asks"], json!([]), "{harness} {op}");
            }
            assert_eq!(answers.next(), None, "{harness} {op}: every request came");
            assert_eq!(b.waits, asked, "{harness} {op}: told once each");
        }
    }
}

#[test]
fn an_agent_works_while_its_subagent_does_after_its_turn() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("delegate");
    b.until("headless", Some(true));
    while b.state["turn"] != json!(false) || b.state["running"][0]["doing"].is_null() {
        b.next();
    }
    let works = b.state["running"][0].clone();
    assert_eq!([&works["kind"], &works["name"]], ["agent", "Look"]);
    let doing = &works["doing"];
    assert_eq!([&doing["kind"], &doing["tool"], &doing["arg"]], ["tool", "Read", "src/sync.rs"]);
    assert_eq!(b.state["done"], json!([]));
    b.verb(SessionVerb::Stop { id: "c1".into() }).unwrap();
    let told = b.dir.path().join("told-stop");
    while !told.exists() {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(std::fs::read_to_string(told).unwrap().contains(r#""subagentId":"c1""#));
    std::fs::write(b.dir.path().join("child-done"), "").unwrap();
    while b.state["running"] != json!([]) {
        b.next();
    }
    assert_eq!(b.state["turn"], json!(false));
    let done = &b.state["done"][0];
    let told = [&done["name"], &done["how"], &done["said"]];
    assert_eq!(told, ["Look", "finished", "Two callers."]);

    // Its own conversation is read as any other, once it is over too.
    let mut child = |id: &str| {
        let (what, unit, pane) = ("child".into(), id.into(), Some(0));
        b.call(Call::Read { what, unit, pane, before: None, after: None, q: None }).unwrap()
    };
    let read = child("c1");
    let items = read["conversation"]["items"].as_array().unwrap();
    let shown: Vec<_> = items.iter().map(|i| json!([i["kind"], i["text"], i["arg"]])).collect();
    assert_eq!(
        json!(shown),
        json!([
            ["person", "Find who calls it.", null],
            ["step", null, "src/sync.rs"],
            ["agent", "Two callers.\nBoth in sync.", null],
        ])
    );
    assert_eq!(items[1]["failed"], json!(null), "how it ended was not said");
    assert_eq!(child("another")["conversation"]["readable"], json!(false));
    // The person pressed as it ended.
    let late = b.verb(SessionVerb::Stop { id: "c1".into() });
    assert_eq!(late, Err("not_running".into()));
}

/// Words with no step go on in the plan. Any other step picked switches the
/// session to it, out of plan mode.
#[test]
fn a_session_plans_until_another_step_is_picked() {
    let mut b = Bench::made(true, |_| ());
    b.start(None);
    b.until("headless", Some(false));
    let mut sent = 0;
    let mut modes = |b: &mut Bench, step| {
        b.verb(SessionVerb::Prompt { text: "Go on.".into(), step, files: vec![] }).unwrap();
        b.until("headless", Some(true));
        b.until("headless", Some(false));
        sent += 1;
        while b.file("told").matches("\"session/prompt\"").count() < sent {
            std::thread::sleep(Duration::from_millis(20));
        }
        let told: Vec<Value> =
            b.file("told").lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        let mode = |v: &Value| v["params"]["modeId"].as_str().map(str::to_string);
        told.iter().filter_map(mode).collect::<Vec<_>>()
    };
    let mut want = Vec::new();
    for step in [Step::Brainstorm, Step::Review, Step::Implement] {
        want.push("plan");
        assert_eq!(modes(&mut b, Some(Step::Plan)), want);
        assert_eq!(modes(&mut b, None), want, "words alone stay in the plan");
        want.push("default");
        assert_eq!(modes(&mut b, Some(step)), want, "{step:?}");
    }
}

/// A picture goes as a picture where the app takes one, and any other
/// file by its path under the words. One that is not there sends nothing.
#[test]
fn files_go_with_a_message() {
    for sees in [true, false] {
        let mut b = Bench::made(true, |_| ());
        let at = |name: &str| b.dir.path().join(name);
        let (shot, log) = (at("shot.png"), at("a log.txt"));
        std::fs::write(&shot, b"picture").unwrap();
        std::fs::write(&log, b"words").unwrap();
        if sees {
            std::fs::write(at("sees"), "").unwrap();
        }
        b.start(None);
        b.until("headless", Some(false));
        let files = vec![shot.clone(), log.clone()];
        let prompt = |files: &[PathBuf]| SessionVerb::Prompt {
            text: "Why?".into(),
            step: None,
            files: files.to_vec(),
        };
        assert_eq!(b.verb(prompt(&["/gone.png".into()])), Err("no_file".into()));
        assert_eq!(b.verb(prompt(&["shot.png".into()])), Err("no_file".into()));
        b.verb(prompt(&files)).unwrap();
        b.until("headless", Some(true));
        b.until("headless", Some(false));
        let told: Value = serde_json::from_str(b.file("told").lines().next().unwrap()).unwrap();
        let (shot, log) = (shot.display(), log.display());
        let want = match sees {
            true => json!([{"type": "text", "text": format!("Why?\n\n{log}")},
                    {"type": "image", "mimeType": "image/png", "data": "cGljdHVyZQ=="}]),
            false => json!([{"type": "text", "text": format!("Why?\n\n{shot}\n{log}")}]),
        };
        assert_eq!(told["params"]["prompt"], want);
        assert!(b.said.iter().any(|s| s["files"] == json!(files)), "{:?}", b.said);
    }
}

/// Each message is read back with the files it went with, though its app
/// keeps a path or nothing of them, also by a new daemon. One that was
/// deleted since is said to be gone.
#[test]
fn what_an_agent_thinks_is_taken_out_of_its_replies_by_its_own_messages() {
    let mut b = Bench::made(true, |h| {
        let grok = Harness::of("grok", &file("grok")).unwrap();
        h.headless.replay = grok.headless.replay;
    });
    let said = |kind: &str, text: &str| {
        let update = json!({"sessionUpdate": kind, "content": {"text": text}});
        let of = json!({"sessionId": "s1", "update": update, "_meta": {"isReplay": true}});
        format!("{}\n", json!({"method": "session/update", "params": of}))
    };
    let past = [
        said("user_message_chunk", "Is it dry?"),
        said("agent_thought_chunk", "Look at\nthe plant."),
        said("agent_message_chunk", "Yes, water it. "),
    ];
    std::fs::write(b.dir.path().join("past"), past.concat()).unwrap();
    let kept = b.dir.path().join("sessions/p/s1");
    std::fs::create_dir_all(&kept).unwrap();
    let wrote = |by: &str, text: &str| {
        let line = json!({"at": "2026-01-01T00:00:00Z", "by": by, "text": text});
        let mut to = std::fs::OpenOptions::new();
        let mut to = to.create(true).append(true).open(kept.join("record.jsonl")).unwrap();
        std::io::Write::write_all(&mut to, format!("{line}\n").as_bytes()).unwrap();
    };
    wrote("person", "Is it dry?");
    wrote("agent", "Yes, water it.\n\nLook at\nthe plant.");
    let shown = |b: &mut Bench| -> Vec<String> {
        let call = Call::Read {
            what: "conversation".into(),
            pane: Some(0),
            unit: String::new(),
            before: None,
            after: None,
            q: None,
        };
        let read = b.call(call).unwrap();
        let items = read["conversation"]["items"].as_array().unwrap().clone();
        items.iter().map(|i| i["text"].as_str().unwrap().to_string()).collect()
    };
    let loads = |b: &Bench| {
        std::fs::read_to_string(b.dir.path().join("log")).unwrap().matches("loads").count()
    };
    b.start(None);
    b.until("headless", Some(false));
    // Said before Weft heard it: its app says it once more, and only once.
    for _ in 0..2 {
        assert_eq!(shown(&mut b), ["Is it dry?", "Yes, water it."]);
    }
    assert_eq!(loads(&b), 1);

    // What it thinks from then on is heard as it comes.
    for f in ["tool", "ran", "write", "end"] {
        std::fs::write(b.dir.path().join(f), "").unwrap();
    }
    b.say("think again");
    b.until("headless", Some(true));
    b.until("headless", Some(false));
    wrote("agent", "hm");
    wrote("agent", "done");
    assert_eq!(shown(&mut b), ["Is it dry?", "Yes, water it.", "done"]);
    assert_eq!(loads(&b), 1);

    // What nothing says is thinking stays as it is, and is asked for once
    // in each reading of it.
    wrote("agent", "From elsewhere.");
    assert_eq!(shown(&mut b).last().unwrap(), "From elsewhere.");
    assert_eq!(loads(&b), 2);

    // Closed, and in a new daemon: one started for it says it.
    let all =
        past.concat() + &said("agent_thought_chunk", "hm") + &said("agent_message_chunk", "done");
    std::fs::write(b.dir.path().join("past"), all).unwrap();
    b.verb(SessionVerb::End).unwrap();
    b.until("ended", Some(false));
    let (mut b, _) = b.restart();
    let read = b.read("conversation", "app/s1").unwrap();
    let items = read["conversation"]["items"].as_array().unwrap().clone();
    let texts: Vec<_> = items.iter().map(|i| i["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["Is it dry?", "Yes, water it.", "done", "From elsewhere."]);
}

#[test]
fn a_conversation_has_the_files_its_messages_went_with() {
    let mut b = Bench::made(true, |_| ());
    let files = ["shot.png", "a log.txt"].map(|name| b.dir.path().join(name));
    files.iter().for_each(|f| std::fs::write(f, b"it").unwrap());
    std::fs::write(b.dir.path().join("sees"), "").unwrap();
    b.start(None);
    b.until("headless", Some(false));
    let sends: [(&str, &[PathBuf]); 4] =
        [("Why?", &files[..1]), ("Why?", &[]), ("And here?", &files), ("", &files[..1])];
    for (text, files) in sends {
        let files = files.to_vec();
        b.verb(SessionVerb::Prompt { text: text.into(), step: None, files }).unwrap();
        b.until("headless", Some(true));
        b.until("headless", Some(false));
        std::thread::sleep(Duration::from_millis(5));
    }
    let kept = b.dir.path().join("sessions/p/s1");
    std::fs::create_dir_all(&kept).unwrap();
    let told = b.file("told");
    let line = |l: &str| {
        let text = serde_json::from_str::<Value>(l).unwrap()["params"]["prompt"][0]["text"].clone();
        format!("{}\n", json!({"at": "2100-01-01T00:00:00Z", "by": "person", "text": text}))
    };
    std::fs::write(kept.join("record.jsonl"), told.lines().map(line).collect::<String>()).unwrap();
    std::fs::remove_file(&files[1]).unwrap();
    let shown = |b: &mut Bench| {
        let read = b.read("conversation", "app/s1").unwrap();
        let of = |i: &Value| {
            let files = i["files"].as_array().cloned().unwrap_or_default();
            let of = |f: &Value| {
                let name = f["path"].as_str().unwrap().rsplit('/').next().unwrap().to_string();
                json!([name, f["now"]["kind"]])
            };
            json!([i["text"], files.iter().map(of).collect::<Vec<_>>()])
        };
        let items = read["conversation"]["items"].as_array().unwrap().clone();
        json!(items.iter().map(of).collect::<Vec<_>>())
    };
    let want = json!([
        ["Why?", [["shot.png", "image"]]],
        ["Why?", []],
        ["And here?", [["shot.png", "image"], ["a log.txt", null]]],
        ["", [["shot.png", "image"]]],
    ]);
    b.verb(SessionVerb::End).unwrap();
    b.until("ended", Some(false));
    assert_eq!(shown(&mut b), want);
    let (mut b, _) = b.restart();
    assert_eq!(shown(&mut b), want, "a new daemon");
}

/// Files with no words go under their names, which the person never typed.
#[test]
fn files_alone_go_as_their_names() {
    let mut b = Bench::made(true, |_| ());
    let files = ["shot.png", "a log.txt"].map(|name| b.dir.path().join(name)).to_vec();
    files.iter().for_each(|f| std::fs::write(f, b"it").unwrap());
    std::fs::write(b.dir.path().join("sees"), "").unwrap();
    b.start(None);
    b.until("headless", Some(false));
    let prompt = SessionVerb::Prompt { text: " ".into(), step: None, files: files.clone() };
    b.verb(prompt.clone()).unwrap();
    b.until("headless", Some(true));
    b.until("headless", Some(false));
    let told: Value = serde_json::from_str(b.file("told").lines().next().unwrap()).unwrap();
    let words = format!("[shot.png] [a log.txt]\n\n{}", files[1].display());
    assert_eq!(told["params"]["prompt"][0]["text"], json!(words));

    b.asks();
    b.verb(prompt).unwrap();
    while b.state["inbox"].as_array().is_none_or(Vec::is_empty) {
        b.next();
    }
    let id = b.state["inbox"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(b.act(&id, "edit").unwrap(), json!({"text": "", "step": null, "files": files}));
}

/// Copies past their days go as Weft starts, but not those of a message
/// that still waits, which may be another project's.
#[test]
fn old_copies_of_files_go_but_those_of_a_message_that_waits() {
    let b = Bench::made(true, |_| ());
    let weft = b.dir.path().join("weft");
    let old = |name: &str| {
        let file = weft.join("files").join(name).join("shot.png");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let week = Duration::from_secs(8 * 86_400);
        let made = std::fs::File::create(&file).unwrap();
        made.set_modified(std::time::SystemTime::now() - week).unwrap();
        file
    };
    let (sent, waits) = (old("a"), old("b"));
    let kept = json!({"project": "/another", "harness": "stand-in", "folder": "/another",
            "session": null, "messages": [{"id": "m", "text": "Why?", "at": 0, "state": "waiting",
            "team": false, "files": [waits]}]});
    std::fs::create_dir_all(weft.join("inboxes")).unwrap();
    std::fs::write(weft.join("inboxes/x.json"), kept.to_string()).unwrap();
    let (_b, _) = b.restart();
    let until = Instant::now() + Duration::from_secs(20);
    while sent.exists() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!sent.exists() && waits.exists());
}

/// One gone before its message goes: that is not sent, and says which.
#[test]
fn a_message_whose_file_is_gone_is_not_sent_and_stays_with_its_files() {
    ["shot.png", "a log.txt"].into_iter().for_each(a_file_goes);
}

fn a_file_goes(name: &str) {
    let mut b = Bench::made(true, |_| ());
    let shot = b.dir.path().join(name);
    std::fs::write(&shot, b"it").unwrap();
    std::fs::write(b.dir.path().join("sees"), "").unwrap();
    std::fs::write(b.dir.path().join("slow"), "").unwrap();
    b.start(None);
    let files = vec![shot.clone()];
    b.verb(SessionVerb::Prompt { text: "Why?".into(), step: None, files }).unwrap();
    std::fs::remove_file(&shot).unwrap();
    std::fs::remove_file(b.dir.path().join("slow")).unwrap();
    while b.state["inbox"].as_array().is_none_or(Vec::is_empty) {
        b.next();
    }
    let waits = b.state["inbox"][0].clone();
    assert_eq!(waits["gone"], json!(name));
    assert_eq!((&waits["state"], &waits["files"]), (&json!("not_sent"), &json!([shot])));
    assert!(!b.dir.path().join("told").exists());
    let id = b.first();
    assert_eq!(b.act(&id, "edit").unwrap()["files"], json!([shot]));
}

/// The step a person picks goes with that one message: its command before
/// their words and its rules under them. Weft keeps the words apart.
#[test]
fn a_step_goes_with_one_message_and_the_words_stay_the_persons() {
    let mut b = Bench::made(true, |h| _ = h.steps.most.insert("/goal".into(), 40));
    std::fs::create_dir_all(b.dir.path().join("weft/steps")).unwrap();
    let shipped = "[plan]\nrules = [\"Keep it short.\"]\n[implement]\nrules = [\"One by one.\"]\n";
    std::fs::write(b.dir.path().join("weft/steps/steps.toml"), shipped).unwrap();
    b.start(None);
    b.until("headless", Some(false));
    let say = |b: &mut Bench, text: &str, step| {
        b.verb(SessionVerb::Prompt { text: text.into(), step, files: vec![] })?;
        b.until("headless", Some(true));
        b.until("headless", Some(false));
        Ok::<_, String>(())
    };
    say(&mut b, "Move it.", Some(Step::Plan)).unwrap();
    say(&mut b, "Build it.", Some(Step::Implement)).unwrap();
    say(&mut b, "Thanks.", None).unwrap();
    let long = "It is twenty-nine letters, so.";
    assert_eq!(say(&mut b, long, Some(Step::Implement)), Err("too_long".into()));

    while b.file("told").lines().count() < 5 {
        std::thread::sleep(Duration::from_millis(20));
    }
    let told: Vec<Value> =
        b.file("told").lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let whole = ["Move it.\n\nKeep it short.", "/goal Build it.\n\nOne by one.", "Thanks."];
    let mode = |v: &Value| v["params"]["modeId"].as_str().map(|m| format!("mode {m}"));
    let text = |v: &Value| v["params"]["prompt"][0]["text"].as_str().map(str::to_string);
    assert_eq!(
        told.iter().filter_map(|v| mode(v).or(text(v))).collect::<Vec<_>>(),
        ["mode plan", whole[0], "mode default", whole[1], whole[2]]
    );
    let said: Vec<_> = b.said.iter().filter(|s| s["prompt"].is_string()).collect();
    let said: Vec<_> = said.iter().map(|s| (&s["prompt"], &s["sent"]["step"])).collect();
    assert_eq!(
        json!(said),
        json!([["Move it.", "plan"], ["Build it.", "implement"], ["Thanks.", null]])
    );

    // The app's own record has all of it, the last with its lines run together.
    let kept = b.dir.path().join("sessions/p/s1");
    std::fs::create_dir_all(&kept).unwrap();
    let line = |text: &str| json!({"at": "2100-01-01T00:00:00Z", "by": "person", "text": text});
    let run = "One by one. Build it. One by one.";
    let all = [&format!("/plan {}", whole[0]), "Build it. One by one.", whole[2], run];
    let record: String = all.iter().map(|t| format!("{}\n", line(t))).collect();
    std::fs::write(kept.join("record.jsonl"), record).unwrap();
    let want = json!([
        ["Move it.", {"step": "plan", "command": "/plan", "rules": ["Keep it short."]}],
        ["Build it.", {"step": "implement", "command": "/goal", "rules": ["One by one."]}],
        ["Thanks.", null],
        [run, null],
    ]);
    let shown = |read: &Value| {
        let items = read["conversation"]["items"].as_array().unwrap().clone();
        json!(items.iter().map(|i| (&i["text"], &i["sent"])).collect::<Vec<_>>())
    };
    b.verb(SessionVerb::End).unwrap();
    b.until("ended", Some(false));
    assert_eq!(shown(&b.read("conversation", "app/s1").unwrap()), want);
    let (mut b, _) = b.restart();
    assert_eq!(shown(&b.read("conversation", "app/s1").unwrap()), want, "a new daemon");
}

/// Opening it ends the process that holds the session, and all that the
/// process started.
#[test]
fn a_command_left_running_is_not_ended_by_the_apps_terminal() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("leave");
    while b.state["turn"] != json!(false) || b.state["running"][0]["name"] != "cargo test" {
        b.next();
    }
    let open = SessionVerb::Terminal { rows: 24, cols: 80, light: false };
    assert_eq!(b.verb(open.clone()), Err("still_runs".into()));
    assert_eq!(b.state["runs"], "headless");
    std::fs::write(b.dir.path().join("left-done"), "").unwrap();
    while b.state["running"] != json!([]) {
        b.next();
    }
    assert!(b.verb(open).is_ok());
}

/// Left with `&`, which no app tells of: the processes do.
#[test]
fn a_command_no_app_tells_of_holds_the_terminal_until_it_is_stopped() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("ampersand");
    while b.state["running"][0]["name"] != "sleep 603" {
        b.next();
    }
    let open = SessionVerb::Terminal { rows: 24, cols: 80, light: false };
    assert_eq!(b.verb(open.clone()), Err("still_runs".into()));
    let id = b.state["running"][0]["id"].as_str().unwrap().to_string();
    b.verb(SessionVerb::Stop { id }).unwrap();
    while b.state["running"] != json!([]) {
        b.next();
    }
    assert!(b.verb(open).is_ok());
}

/// Nor does an app in its own terminal tell of its commands. What runs
/// there before any turn is the app's own.
#[test]
fn a_command_left_in_the_apps_terminal_is_not_ended_by_going_back() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.terminal();
    b.until("terminal", Some(false));
    std::thread::sleep(Duration::from_millis(2500));
    b.hook("s1", "working");
    b.until("terminal", Some(true));
    b.types("work");
    // It is told of a moment later, when the turn may be over.
    b.logs("typed work");
    b.hook("s1", "turn_ended");
    b.until("terminal", Some(false));
    while b.state["running"][0]["name"] != "sleep 604" {
        b.next();
    }
    assert_eq!(b.state["running"].as_array().unwrap().len(), 1, "{}", b.state["running"]);
    assert_eq!(b.verb(SessionVerb::Back), Err("still_runs".into()));
    let id = b.state["running"][0]["id"].as_str().unwrap().to_string();
    b.verb(SessionVerb::Stop { id }).unwrap();
    while b.state["running"] != json!([]) {
        b.next();
    }
    b.verb(SessionVerb::Back).unwrap();
    b.until("headless", Some(false));
}

#[test]
fn what_is_allowed_for_the_session_is_asked_once_in_it() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    let asks = |b: &mut Bench, text: &str| -> Option<Value> {
        b.say(text);
        b.until("headless", Some(true));
        while b.state["asks"] == json!([]) && b.state["turn"] == json!(true) {
            b.next();
        }
        b.state["asks"].get(0).cloned()
    };
    let answer = |b: &mut Bench, ask: &Value, (allow, for_session): (bool, bool)| {
        let (ask, picked) = (ask["id"].as_u64().unwrap(), Vec::new());
        b.verb(SessionVerb::Answer { ask, allow, for_session, picked }).unwrap();
        b.until("headless", Some(false));
    };
    let first = asks(&mut b, "ask one").unwrap();
    assert_eq!((&first["command"], &first["for_session"]), (&json!("rm it"), &json!(true)));
    answer(&mut b, &first, (true, false));
    let second = asks(&mut b, "ask two").expect("a yes to one is for that one");
    answer(&mut b, &second, (true, true));
    assert_eq!(asks(&mut b, "ask three"), None, "said otherwise, and the same command");
    b.until("headless", Some(false));
    // More than was allowed is asked, and a session begun anew allows nothing.
    let wider = asks(&mut b, "ask wider").unwrap();
    assert_eq!((&first["also"], &wider["also"]), (&Value::Null, &json!({"cwd": "/"})));
    answer(&mut b, &wider, (false, true));
    assert!(asks(&mut b, "ask wider").is_some(), "a no is never kept as a yes");
    b.start(None);
    b.call(Call::Session {
        pane: 1,
        verb: SessionVerb::Prompt { text: "ask one".into(), step: None, files: vec![] },
    })
    .unwrap();
    while b.readers.get(&1).is_none_or(|s| s["asks"] == json!([])) {
        b.next();
    }
}

#[test]
fn a_message_said_as_a_no_ends_the_turn_goes_after_it() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("ask slowly");
    while b.state["asks"] == json!([]) {
        b.next();
    }
    let ask = b.state["asks"][0]["id"].as_u64().unwrap();
    let no = SessionVerb::Answer { ask, allow: false, for_session: false, picked: vec![] };
    b.verb(no).unwrap();
    b.say("hello instead");
    let of = |b: &Bench, word: &str| b.said.iter().position(|s| s.to_string().contains(word));
    while of(&b, "hello instead").is_none() {
        assert_eq!(b.state["inbox"], json!([]), "it waits, and is not the person's again");
        b.next();
    }
    assert!(b.log().contains(&"refused".to_string()), "the turn was over first");
    while of(&b, "\"hi\"").is_none() {
        b.next();
    }
}

#[test]
fn the_list_has_each_agent_once_until_it_is_closed() {
    let mut b = Bench::new(true);
    let pane = b.start(None);
    let rows = |b: &mut Bench| b.open()["agents"]["sessions"].as_array().unwrap().clone();
    let row = |b: &mut Bench| rows(b)[0].clone();
    b.until("headless", Some(false));
    // Its app's hooks name each session it starts, also one nothing is said in.
    b.hook("s1", "ready");
    b.terminal();
    b.until("terminal", Some(false));
    b.hook("t1", "ready");
    b.hook("t1", "ended");
    b.types("quit");
    b.until("headless", Some(false));
    let now = rows(&mut b);
    assert_eq!((now.len(), &now[0]["pane"]), (1, &json!(pane)), "{now:?}");
    b.say("hello");
    b.until("headless", Some(true));
    b.until("headless", Some(false));
    let listed = row(&mut b);
    assert_eq!((&listed["id"], &listed["state"]), (&b.state["session"], &json!("running")));
    b.verb(SessionVerb::End).unwrap();
    b.until("ended", Some(false));
    let listed = row(&mut b);
    assert_eq!((&listed["pane"], &listed["state"]), (&json!(pane), &json!("ended")));
}

/// An `agents` event carries only what moved: the agent's own row, never
/// the session beside it; a client applying them holds what opening again
/// answers.
#[test]
fn an_agents_event_carries_only_the_rows_that_changed() {
    use std::io::Write as _;
    use weft_core::sessions::Row;
    let mut b = Bench::new(true);
    let beside = Sent {
        harness: "app".into(),
        session: "beside".into(),
        workspace: Some(b.root.display().to_string()),
        state: Some("turn_ended".into()),
        ..Default::default()
    };
    let mut to = UnixStream::connect(b.dir.path().join("s")).unwrap();
    to.write_all(&Line::Event(Out::Signal(Box::new(beside))).encode()).unwrap();
    b.start(None);
    b.until("headless", Some(false));
    let rows_of = |opened: &Value| -> Vec<Row> {
        serde_json::from_value(opened["agents"]["sessions"].clone()).unwrap()
    };
    let mut rows = rows_of(&b.open());
    assert!(rows.iter().any(|r| r.id == "beside"), "{rows:?}");
    let session = b.state["session"].as_str().unwrap().to_string();
    b.hook(&session, "working");
    let (changed, gone) = loop {
        if let Line::Event(Out::Agents { changed, gone, .. }) = b.next() {
            break (changed, gone);
        }
    };
    let ids: Vec<_> = changed.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, [session.as_str()], "only the row that moved");
    weft_core::sessions::apply(&mut rows, &changed, &gone);
    let keys = |rows: &[Row]| rows.iter().map(Row::key).collect::<Vec<_>>();
    assert_eq!(keys(&rows), keys(&rows_of(&b.open())));
}

/// Nothing runs while its app would ask about the folder, and the person may leave it there.
#[test]
fn an_agent_whose_folder_is_not_trusted_can_be_ended_and_closed() {
    let mut b = Bench::new(false);
    let pane = b.start(None);
    b.until("untrusted", Some(false));
    b.verb(SessionVerb::End).unwrap();
    b.until("ended", Some(false));
    b.verb(SessionVerb::Resume).unwrap();
    b.until("untrusted", Some(false));
    b.call(Call::CloseAgent { pane }).unwrap();
    b.until("closed", None);
    assert_eq!(b.open()["agents"]["sessions"], json!([]));
}

/// The project names two servers the person has not answered about.
fn with_servers() -> Bench {
    let mut b = Bench::made(true, |h| {
        h.servers = serde_json::from_value(json!({
                "file": "servers.json", "named": "all", "settings": ["answers.json"],
                "project": [], "yes": "yes", "no": "no", "all": "every",
                "without": ["--without", "{names}"]}))
        .unwrap();
    });
    std::fs::write(b.root.join("servers.json"), r#"{"all": {"a": {}, "b": {}}}"#).unwrap();
    b.start(None);
    b.until("headless", Some(false));
    assert_eq!(b.state["servers_to_review"], 2);
    b
}

#[test]
fn a_server_the_person_has_not_answered_about_is_not_started() {
    let mut b = with_servers();
    b.say("hello");
    b.until("headless", Some(true));
    b.until("headless", Some(false));
    b.terminal();
    // It may stand at its question: nobody knows.
    b.until("terminal", None);
    let kept = |text: &str| std::fs::write(b.dir.path().join("answers.json"), text).unwrap();
    kept(r#"{"no": ["a"]}"#);
    std::thread::sleep(Duration::from_secs(2));
    kept(r#"{"no": ["a"], "yes": ["b"]}"#);
    b.until("headless", Some(false));
    assert_eq!(b.state["servers_to_review"], 0);
    let log = b.log();
    assert_eq!(log[0], r#"headless --without ["a","b"]"#);
    assert_eq!(log[2..], ["terminal --resume s1", "terminal ends", "headless", "loads"]);
}

/// Its terminal takes prompts with no answer in its record: it had
/// nothing to ask, so it is not held back again.
#[test]
fn a_server_its_terminal_does_not_ask_about_is_settled() {
    let mut b = with_servers();
    b.terminal();
    b.until("terminal", None);
    b.hook("t1", "ready");
    b.until("headless", Some(false));
    assert_eq!(b.state["servers_to_review"], 0);
    assert_eq!(b.log().last().unwrap(), "headless");
}

impl Bench {
    /// While a window opens a project it is told nothing: the answer says
    /// how each agent stands.
    fn open(&mut self) -> Value {
        let path = self.root.display().to_string();
        let opened = self.call(Call::Open { path, rows: 24, cols: 80, raw: true }).unwrap();
        if let Some(state) = opened["sessions"].get(0) {
            self.state = state.clone();
        }
        opened
    }

    fn git(&self) {
        let git = |args: &[&str]| {
            let who = ["-c", "user.name=p", "-c", "user.email=p@x"];
            let mut git = std::process::Command::new("git");
            assert!(git.current_dir(&self.root).args(who).args(args).status().unwrap().success());
        };
        git(&["init", "-q"]);
        // The daemon's own git finds who writes here: this home has nobody.
        git(&["config", "user.name", "p"]);
        git(&["config", "user.email", "p@x"]);
        git(&["commit", "-q", "--allow-empty", "-m", "first"]);
    }

    /// The person asks in the session for a file, and gets it.
    fn edit(&mut self) {
        self.say("edit");
        self.until("headless", Some(true));
        self.until("headless", Some(false));
    }

    /// A session that was asked for a file, as its app keeps it, and made
    /// it: its unit.
    fn asked_and_made(&mut self) -> String {
        let kept = self.dir.path().join("sessions/p/s1");
        std::fs::create_dir_all(&kept).unwrap();
        let said = json!({"at": "2026-01-01T00:00:00Z", "by": "person",
                "text": "Add made.txt, please."});
        std::fs::write(kept.join("record.jsonl"), format!("{said}\n")).unwrap();
        self.start(None);
        self.until("headless", Some(false));
        self.edit();
        format!("session:{}", self.review()["unit"].as_str().unwrap())
    }

    /// Its Eval line, once it is as `is` says.
    fn line(&mut self, is: impl Fn(&Value) -> bool) -> Value {
        while !is(&self.state["eval"]) {
            self.next();
        }
        self.state["eval"].clone()
    }

    fn review(&mut self) -> Value {
        let (what, unit) = ("review".into(), String::new());
        let (before, after, q) = (None, None, None);
        self.call(Call::Read { what, unit, pane: Some(0), before, after, q }).unwrap()
    }

    fn eval(&mut self, unit: &str, request: &str) -> Result<String, String> {
        let (unit, request) = (unit.into(), request.into());
        let (harness, model, effort) = (None, None, None);
        let opened = self.call(Call::EvalOpen { unit, request, harness, model, effort })?;
        Ok(opened["eval"].as_str().unwrap().into())
    }

    fn read(&mut self, what: &str, unit: &str) -> Result<Value, String> {
        let (what, unit) = (what.into(), unit.into());
        let (pane, before, after, q) = (None, None, None, None);
        self.call(Call::Read { what, unit, pane, before, after, q })
    }

    fn on_eval(&mut self, act: &str, eval: &str) -> Result<Value, String> {
        self.on_eval_with(act, eval, None)
    }

    fn on_eval_with(&mut self, act: &str, eval: &str, text: Option<&str>) -> Result<Value, String> {
        let (act, eval, text) = (act.into(), Some(eval.into()), text.map(String::from));
        self.call(Call::Act { act, unit: None, text, eval, draft: None })
    }

    /// Answer each task its readers are given, as they would, until the
    /// Eval has completed.
    /// Its readers answer, until its Eval line says what it found. The line
    /// is waited on, not the review: that is read off the run loop, so an
    /// older answer may come after the last thing heard.
    fn readers_answer(&mut self) -> Value {
        use super::super::judges::tests::answer_prompt;
        let mut heard = 0;
        while self.state["eval"]["is"] != "found" {
            let Some(said) = self.said.get(heard) else {
                self.next();
                continue;
            };
            heard += 1;
            let asked = said["prompt"].as_str().and_then(|s| answer_prompt(&self.root, s));
            let Some(id) = asked else { continue };
            std::fs::write(self.dir.path().join(format!("done-{id}")), "").unwrap();
        }
        self.review()
    }
}

#[test]
fn an_evals_readers_start_on_the_model_and_effort_it_was_opened_with() {
    crate::ringframe::tests::fixture_home();
    let mut b = Bench::new(true);
    b.git();
    let unit = b.asked_and_made();
    let (unit, request) = (unit, "q1".into());
    let (harness, model, effort) = (None, Some("small".into()), Some("high".into()));
    b.call(Call::EvalOpen { unit, request, harness, model, effort }).unwrap();
    let picked = || b.log().into_iter().filter(|l| l.starts_with("picked")).collect::<Vec<_>>();
    let until = Instant::now() + Duration::from_secs(20);
    while picked().len() < 2 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    let said = picked();
    assert!(said.iter().any(|l| l.contains("\"small\"")), "{said:?}");
    assert!(said.iter().any(|l| l.contains("\"high\"")), "{said:?}");
}

#[test]
fn a_sessions_eval_is_read_by_sessions_of_its_own_then_sealed_or_stopped() {
    crate::ringframe::tests::fixture_home();
    let mut b = Bench::new(true);
    b.git();
    let unit = b.asked_and_made();
    assert_eq!(b.eval("session:other", "q1"), Err("no_unit".into()));
    assert_eq!(b.line(|l| l["is"] == "check"), json!({"is": "check", "files": 1}));
    assert_eq!(b.state["unit"], json!(unit));

    let eval = b.eval(&unit, "q1").unwrap();
    assert_eq!(b.eval(&unit, "q1").unwrap(), eval, "the same request opens one");
    assert_eq!(b.on_eval("seal", &eval), Err("refused".into()), "not completed yet");
    assert_eq!(b.line(|l| l["is"] == "reading")["eval"], json!(eval));
    let read = b.readers_answer();
    assert_eq!(read["review"]["completed"]["eval_id"], json!(eval));
    assert_eq!(read["review"]["completed"]["current"], json!(true));
    assert!(b.readers.values().all(|r| r["judge"] == json!(eval) || r["runs"] == "closed"));
    assert_eq!(b.state["judge"], Value::Null, "the session is the person's");
    assert_eq!(b.line(|l| l["is"] == "found")["eval"], json!(eval));

    b.on_eval("seal", &eval).unwrap();
    let sealed = b.review();
    assert_eq!(sealed["review"]["completed"]["seal"]["disposition"], json!("accepted"));

    b.edit();
    let more = b.line(|l| l["is"] == "more");
    assert_eq!(more, json!({"is": "more", "eval": eval, "files": 1}));
    let again = b.eval(&unit, "q2").unwrap();
    assert_ne!(again, eval);
    assert_eq!(b.review()["review"]["open"]["eval_id"], json!(again));
    let pending = b.on_eval("stop", &again).unwrap()["pending"].as_str().unwrap().to_string();
    b.call(Call::Resolve { pending, yes: true }).unwrap();
    while b.readers.values().any(|r| r["runs"] != "closed") {
        b.next();
    }
    let stopped = b.review();
    assert_eq!(stopped["review"]["open"], Value::Null);
    assert_eq!(stopped["review"]["completed"]["eval_id"], json!(eval), "it moved no start");
    assert_eq!(b.on_eval("stop", &again), Err("not_running".into()));
    assert_eq!(b.line(|l| l["is"] == "stopped")["files"], json!(1));
}

/// A project closed while an Eval is read stops the Eval: no reader takes
/// it up again when the project opens.
#[test]
fn a_closed_project_stops_the_eval_that_is_read_in_it() {
    crate::ringframe::tests::fixture_home();
    let mut b = Bench::new(true);
    b.git();
    let unit = b.asked_and_made();
    let eval = b.eval(&unit, "q1").unwrap();
    assert_eq!(b.line(|l| l["is"] == "reading")["eval"], json!(eval));
    b.call(Call::CloseProject).unwrap();
    while !matches!(b.lines.next(), Ok(None) | Err(_)) {}

    let stream = UnixStream::connect(b.dir.path().join("s")).unwrap();
    (b.writer, b.lines) = (stream.try_clone().unwrap(), Lines::new(stream));
    b.readers.clear();
    b.hello("weft-desktop");
    let open = || {
        let mut ledger = crate::ledger::Ledger::at(&b.root);
        ledger.refresh();
        ledger.record().evals.iter().any(|e| e.id == eval && e.open())
    };
    let until = Instant::now() + Duration::from_secs(20);
    while open() {
        assert!(Instant::now() < until, "its Eval is still open");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(b.readers.values().all(|r| r["runs"] == "closed"), "{:?}", b.readers);
}

/// A message its agent never took does not keep a closed project open:
/// it is there again when the project opens.
#[test]
fn a_message_not_taken_does_not_keep_a_closed_project() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("ask first");
    while b.state["asks"] == json!([]) {
        b.next();
    }
    b.say("later");
    while !b.state["inbox"].to_string().contains("later") {
        b.next();
    }
    b.call(Call::CloseProject).unwrap();
    while !matches!(b.lines.next(), Ok(None) | Err(_)) {}
    let listed = std::fs::read_to_string(b.dir.path().join("weft/projects.json")).unwrap();
    assert!(!listed.contains("/proj\""), "{listed}");
}

/// A project an earlier release kept its Asks, Evals and Seals in, with
/// none of its panes or teams.
fn recorded_in(root: &Path, state: &str) {
    let archive = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/baseline/state")
        .join(state)
        .join("state.tar.gz");
    let tar = std::process::Command::new("tar")
        .args(["--strip-components=1", "--exclude=ws/.fab7/weft", "--exclude=ws/.fab7/weaves"])
        .args(["-xzf".as_ref(), archive.as_os_str(), "-C".as_ref(), root.as_os_str()])
        .arg("ws")
        .status()
        .unwrap();
    assert!(tar.success());
}

/// Beside the Asks of an earlier release, work in a session is reviewed
/// and decided on its own, each result apart: the old records stay as they
/// were, open or sealed, and all of it reads the same once Weft restarts.
#[test]
fn a_session_is_reviewed_beside_old_asks_and_all_of_it_outlives_a_restart() {
    crate::ringframe::tests::fixture_home();
    for state in ["v0.8.5/active", "v0.8.5/settled", "dev/active", "dev/settled"] {
        let b = Bench::new(true);
        recorded_in(&b.root, state);
        let (mut b, _) = b.restart();
        let ledger = b.root.join(".fab7/rf/ledger.jsonl");
        let old = std::fs::read(&ledger).unwrap();
        let past = |b: &mut Bench| b.read("past", "").unwrap();
        let before = past(&mut b);
        let unit = b.asked_and_made();
        assert!(std::fs::read(&ledger).unwrap() == old, "a message records nothing");

        let first = b.eval(&unit, "q1").unwrap();
        b.readers_answer();
        for theirs in String::from_utf8(old.clone()).unwrap().lines() {
            let e: Value = serde_json::from_str(theirs).unwrap();
            if e["type"] == "eval.opened" {
                let id = e["id"].as_str().unwrap();
                assert!(b.on_eval("seal", id).is_err() && b.on_eval("stop", id).is_err());
            }
        }
        b.on_eval_with("seal", &first, Some("rejected")).unwrap();
        assert_eq!(b.on_eval("seal", &first), Err("refused".into()), "decided already");
        b.edit();
        let second = b.eval(&unit, "q2").unwrap();
        assert_eq!(b.eval(&unit, "q3"), Ok(second.clone()), "one at a time: the one open");
        b.line(|l| l["is"] == "reading");
        b.readers_answer();
        let open = b.review()["review"]["completed"].clone();
        assert_eq!((&open["eval_id"], &open["seal"]), (&json!(second), &Value::Null));

        let kept = (std::fs::read(&ledger).unwrap(), past(&mut b));
        let (mut b, _) = b.restart();
        assert!(std::fs::read(&ledger).unwrap() == kept.0, "{state}: a restart writes nothing");
        // What a session is called is read again from its app's own file.
        let until = Instant::now() + Duration::from_secs(10);
        while past(&mut b) != kept.1 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(past(&mut b), kept.1, "{state}");
        b.on_eval("seal", &second).unwrap();
        let now = past(&mut b);
        let (old_ones, own): (Vec<Value>, Vec<Value>) =
            now["evals"].as_array().unwrap().iter().cloned().partition(|r| r["earlier"] == true);
        assert_eq!(json!(old_ones), before["evals"], "{state}: the old work stands");
        let decided: Vec<_> = own.iter().map(|r| &r["decided"]).collect();
        assert_eq!(decided[1], "rejected");
        assert_ne!(decided[0], "no decision", "each result has its own Seal");
        assert!(std::fs::read(&ledger).unwrap().starts_with(&old));
    }
}

#[test]
fn rejected_work_can_be_put_back_by_the_session_that_did_it() {
    crate::ringframe::tests::fixture_home();
    let mut b = Bench::new(true);
    b.git();
    let unit = b.asked_and_made();
    let eval = b.eval(&unit, "q1").unwrap();
    b.readers_answer();
    let commits = |b: &mut Bench| b.read("commits", &eval);
    assert_eq!(commits(&mut b), Err("not_offered".into()), "nothing is decided yet");
    assert_eq!(b.on_eval("undo", &eval), Err("not_offered".into()));
    b.on_eval_with("seal", &eval, Some("rejected")).unwrap();

    let offered = commits(&mut b).unwrap();
    let start = offered["commits"][0].clone();
    assert_eq!((&start["start"], offered["commits"][1].is_null()), (&json!(true), true));
    assert_eq!(b.on_eval_with("undo", &eval, Some("HEAD")), Err("no_commit".into()));
    b.on_eval("undo", &eval).unwrap();
    let asked = format!("at commit {}.", start["id"].as_str().unwrap());
    while !b.said.iter().any(|s| s["prompt"].as_str().is_some_and(|p| p.contains(&asked))) {
        b.next();
    }
}

/// Asked for with a Seal, on the commit its dialog named; the next Seal's
/// is asked for again.
#[test]
fn a_seals_git_note_goes_on_the_commit_that_holds_the_work() {
    crate::ringframe::tests::fixture_home();
    let mut b = Bench::new(true);
    b.git();
    let unit = b.asked_and_made();
    let git = |b: &Bench, args: &[&str]| {
        let who = ["-c", "user.name=p", "-c", "user.email=p@x"];
        let mut git = std::process::Command::new("git");
        let out = git.current_dir(&b.root).args(who).args(args).output().unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let seal = |b: &mut Bench, eval: &str, git_note| {
        let draft = Some(weft_core::ask::Draft { git_note, ..Default::default() });
        let (act, eval) = ("seal".into(), Some(eval.to_string()));
        b.call(Call::Act { act, unit: None, text: None, eval, draft }).unwrap()["note"].clone()
    };
    let first = b.eval(&unit, "q1").unwrap();
    b.readers_answer();
    let nowhere = json!({"commit": null, "repo": null});
    assert_eq!(b.read("questions", &first).unwrap()["git"], nowhere, "it is not committed");
    git(&b, &["add", "made.txt"]);
    git(&b, &["commit", "-qm", "made"]);
    let head = git(&b, &["rev-parse", "HEAD"]);
    let repo = b.root.file_name().unwrap().to_string_lossy().into_owned();
    let place = json!({"commit": head, "repo": repo});
    assert_eq!(b.read("questions", &first).unwrap()["git"], place);
    assert_eq!(seal(&mut b, &first, true), json!({"commit": head, "repo": repo, "failed": null}));
    let kept = git(&b, &["notes", "--ref", "ringframe", "show", &head]);
    assert!(kept.contains("Decision: accepted") && kept.contains("Work: "), "{kept}");

    b.edit();
    let second = b.eval(&unit, "q2").unwrap();
    b.line(|l| l["is"] == "reading");
    b.readers_answer();
    assert_eq!(seal(&mut b, &second, false), Value::Null);
}

#[test]
fn history_lists_each_eval_with_its_decision_and_reads_a_session_no_pane_holds() {
    crate::ringframe::tests::fixture_home();
    let mut b = Bench::new(true);
    b.git();
    let unit = b.asked_and_made();
    let eval = b.eval(&unit, "q1").unwrap();
    // Asked again while it is open, it is that one: RingFrame opens no second.
    assert_eq!(b.eval(&unit, "q2").unwrap(), eval, "the one open");
    assert_eq!(b.read("past", "").unwrap()["evals"], json!([]), "it reads still");
    b.readers_answer();
    let listed = b.read("past", "").unwrap()["evals"].clone();
    let row = &listed[0];
    assert_eq!((&row["id"], &row["by"]), (&json!(eval), &json!("app")), "{listed}");
    assert_eq!(row["decided"], json!("no decision"));
    b.on_eval_with("seal", &eval, Some("rejected")).unwrap();
    assert_eq!(b.read("past", "").unwrap()["evals"][0]["decided"], json!("rejected"));

    let call = |before| Call::Read {
        what: "conversation".into(),
        pane: Some(0),
        unit: String::new(),
        before,
        after: None,
        q: None,
    };
    let shown = b.call(call(None)).unwrap();
    assert_eq!(
        shown["conversation"]["items"][0]["text"],
        json!("Add made.txt, please."),
        "{shown}"
    );

    // Its agent ended: the app's own file is read.
    b.verb(SessionVerb::End).unwrap();
    b.until("ended", Some(false));
    let read = b.read("conversation", "app/s1").unwrap();
    assert_eq!(read["conversation"]["items"][0]["text"], json!("Add made.txt, please."), "{read}");
    assert_eq!(b.read("conversation", "app/other"), Err("no_session".into()));
}

#[test]
fn a_file_an_ended_session_named_opens_and_no_other() {
    crate::ringframe::tests::fixture_home();
    let mut b = Bench::new(true);
    b.git();
    b.asked_and_made();
    let kept = b.dir.path().join("sessions/p/s1/record.jsonl");
    let line = json!({"at": "2026-01-01T00:00:01Z", "by": "agent",
            "text": "Wrote `made.txt`."});
    let said = std::fs::read_to_string(&kept).unwrap();
    std::fs::write(&kept, format!("{said}{line}\n")).unwrap();
    b.verb(SessionVerb::End).unwrap();
    b.until("ended", Some(false));
    let read = |b: &mut Bench, session: Option<&str>, unit: &str| {
        b.call(Call::Read {
            what: "file".into(),
            pane: None,
            unit: unit.into(),
            before: None,
            after: None,
            q: session.map(str::to_string),
        })
    };
    // Not read here yet, as after the daemon started again.
    let file = read(&mut b, Some("app/s1"), "made.txt").unwrap();
    assert_eq!(file["file"]["path"], json!("made.txt"), "{file}");
    assert_eq!(read(&mut b, Some("app/s1"), "a.txt"), Err("no_file".into()), "never named");
    assert_eq!(read(&mut b, Some("app/other"), "made.txt"), Err("no_session".into()));
    assert_eq!(read(&mut b, None, "made.txt"), Err("no_file".into()), "no team's file");
}

/// Said while a request is open, each waits where the person sees it and
/// can take it back, and goes in its order once that is answered.
#[test]
fn a_message_said_while_a_request_is_open_goes_once_it_is_answered() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    let ask = b.asks();
    for text in ["one", "not this", "two"] {
        b.say(text);
    }
    let waits = |text: &str| (text.to_string(), "waiting".to_string());
    assert_eq!(b.inbox(), [waits("one"), waits("not this"), waits("two")]);
    assert!(!b.state["sending"].to_string().contains("one"), "it is not on its way");
    let id = b.state["inbox"][1]["id"].as_str().unwrap().to_string();
    b.act(&id, "delete").unwrap();
    b.verb(SessionVerb::Answer { ask, allow: true, for_session: false, picked: vec![] }).unwrap();
    while !b.said.iter().any(|s| s["prompt"] == json!("two")) {
        b.next();
    }
    assert_eq!(b.prompts(), ["ask first", "one", "two"]);
    assert_eq!(b.inbox(), []);
}

/// Its session ends, then weftd does: what the agent never had goes once,
/// in its order, as the session runs again.
#[test]
fn what_never_reached_the_agent_goes_as_its_session_runs_again() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("hello");
    b.until("headless", Some(true));
    b.until("headless", Some(false));
    b.asks();
    b.say("one");
    b.say("two");
    b.verb(SessionVerb::End).unwrap();
    while b.state["runs"] != "ended" {
        b.next();
    }
    let waits = |b: &Bench| {
        let all = b.inbox().into_iter().filter(|m| m.1 == "waiting");
        all.map(|m| m.0).collect::<Vec<_>>()
    };
    assert_eq!(waits(&b), ["one", "two"]);

    let (mut b, agent) = b.restart();
    assert!(agent["inbox"].as_array().unwrap().len() >= 2, "{agent}");
    b.said.clear();
    b.start(Some("s1"));
    while b.prompts().len() < 2 {
        b.next();
    }
    assert_eq!(b.prompts(), ["one", "two"]);
    assert_eq!(waits(&b), [""; 0]);
}

/// A turn nobody prompted says what began it, also in a new daemon; one
/// the person prompted says nothing.
#[test]
fn a_turn_the_agent_begins_itself_says_what_ended() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("rouse later");
    while b.state["running"] == json!([]) || b.state["turn"] != json!(false) {
        b.next();
    }
    assert_eq!(b.state["woken"], Value::Null);
    std::fs::write(b.dir.path().join("left-done"), "").unwrap();
    while !b.said.iter().any(|s| s["words"] == json!("One failed.")) {
        b.next();
    }
    b.until("headless", Some(false));
    b.say("hello");
    while !b.said.iter().any(|s| s["words"] == json!("hi")) {
        b.next();
    }
    b.until("headless", Some(false));
    let woken = b.state["woken"].as_array().unwrap().clone();
    assert_eq!(woken.len(), 1, "{woken:?}");
    let said = |k: &str| woken[0][k].clone();
    assert_eq!(
        json!([said("kind"), said("name"), said("how")]),
        json!(["command", "cargo test", "failed"])
    );
    let (mut b, _) = b.restart();
    b.start(Some("s1"));
    b.until("headless", Some(false));
    assert_eq!(b.state["woken"], json!(woken));
}

/// Every message of the person is answered by then: what runs is the
/// agent's own.
#[test]
fn a_turn_the_agent_begins_itself_can_be_stopped() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    assert_eq!(b.verb(SessionVerb::Cancel), Err("not_running".into()));
    b.say("rouse until stopped");
    while b.state["running"] == json!([]) || b.state["turn"] != json!(false) {
        b.next();
    }
    std::fs::write(b.dir.path().join("left-done"), "").unwrap();
    b.until("headless", Some(true));
    while !b.dir.path().join("own").exists() {
        std::thread::sleep(Duration::from_millis(20));
    }
    b.verb(SessionVerb::Cancel).unwrap();
    b.until("headless", Some(false));
}

/// Its app asks a second time for the same call as the lead rests: only
/// that one takes an answer.
#[test]
fn what_a_subagent_asks_stays_as_its_lead_rests_and_goes_with_the_subagent() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("delegate it: may it?");
    b.until("headless", Some(true));
    b.until("headless", Some(false));
    let agent = b.state["asks"].clone();
    assert_eq!(agent.as_array().unwrap().len(), 1, "{agent}");
    assert_eq!(agent[0]["child"], json!("c1"));
    std::fs::write(b.dir.path().join("child-done"), "").unwrap();
    while b.state["running"] != json!([]) {
        b.next();
    }
    assert_eq!(b.state["asks"], json!([]));
}

/// A message waits behind a subagent's question. The subagent ends, or is
/// told no, which ends no turn of the agent's own: then it goes.
#[test]
fn what_waits_behind_a_subagents_question_goes_once_nobody_asks() {
    for told_no in [false, true] {
        let mut b = Bench::made(true, |h| h.headless.no_ends_turn = true);
        b.start(None);
        b.until("headless", Some(false));
        b.say("delegate it: may it?");
        b.until("headless", Some(true));
        b.until("headless", Some(false));
        b.say("and then this");
        assert_eq!(b.inbox(), [("and then this".into(), "waiting".into())]);
        if told_no {
            let ask = b.state["asks"][0]["id"].as_u64().unwrap();
            let no = SessionVerb::Answer { ask, allow: false, for_session: false, picked: vec![] };
            b.verb(no).unwrap();
        } else {
            std::fs::write(b.dir.path().join("child-done"), "").unwrap();
        }
        while !b.prompts().contains(&"and then this") {
            b.next();
        }
    }
}

#[test]
fn a_session_that_cannot_be_opened_says_why_and_can_be_resumed() {
    let mut b = Bench::new(true);
    std::fs::write(b.dir.path().join("shut"), "").unwrap();
    b.start(None);
    b.until("ended", Some(false));
    assert!(b.state["error"].as_str().unwrap().contains("no such model"), "{}", b.state);
    std::fs::remove_file(b.dir.path().join("shut")).unwrap();
    b.verb(SessionVerb::Resume).unwrap();
    b.until("headless", Some(false));
}

/// End pressed twice, then Resume: the next process waits for the first
/// to be gone.
#[test]
fn a_session_ended_twice_is_free_once_its_process_is_gone() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("linger");
    b.logs("headless");
    let until = Instant::now() + Duration::from_secs(20);
    let first: i32 = loop {
        if let Some(pid) = b.log().iter().find_map(|l| l.strip_prefix("lingers ")?.parse().ok()) {
            break pid;
        }
        assert!(Instant::now() < until, "{:?}", b.log());
        std::thread::sleep(Duration::from_millis(20));
    };
    b.verb(SessionVerb::End).unwrap();
    b.verb(SessionVerb::End).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    b.verb(SessionVerb::Resume).unwrap();
    while b.log().iter().filter(|l| *l == "headless").count() < 2 {
        assert!(Instant::now() < until, "{:?}", b.log());
        std::thread::sleep(Duration::from_millis(20));
    }
    // SAFETY: signal 0 only asks whether the process is there.
    assert_ne!(unsafe { libc::kill(first, 0) }, 0, "one process at a time");
}

#[test]
fn stopping_an_agent_ends_the_subagent_that_works_past_its_turn() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("delegate it");
    while b.state["running"] == json!([]) || b.state["turn"] != json!(false) {
        b.next();
    }
    b.verb(SessionVerb::Cancel).unwrap();
    let told = b.dir.path().join("told-stop");
    let until = Instant::now() + Duration::from_secs(20);
    while !std::fs::read_to_string(&told).is_ok_and(|t| t.contains(r#""subagentId":"c1""#)) {
        assert!(Instant::now() < until, "its subagent was not stopped");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn what_an_eval_would_read_is_the_sessions_own_work() {
    let mut b = Bench::new(true);
    b.git();
    b.start(None);
    b.until("headless", Some(false));
    assert_eq!(b.review()["review"], Value::Null, "nothing to check yet");
    b.edit();
    // A person is not this fast: times here are milliseconds.
    std::thread::sleep(Duration::from_millis(5));
    std::fs::write(b.root.join("editor.txt"), "the person's\n").unwrap();
    let read = b.review();
    assert_eq!(read["works"], json!(false));
    assert_eq!(read["review"]["files"][0]["path"], json!("made.txt"), "{read}");
    assert_eq!(read["review"]["files"][0]["status"], json!("added"));
    assert_eq!(read["review"]["files"].as_array().unwrap().len(), 1);
    assert_eq!(read["review"]["unattributed"], json!([]));
}

/// Its turn is over with its process, and so is a subagent that works past it.
#[test]
fn nothing_of_an_agent_ended_at_work_is_left_at_work() {
    for (asked, turn) in [("think", true), ("delegate it", false)] {
        let mut b = Bench::new(true);
        b.git();
        b.start(None);
        b.until("headless", Some(false));
        b.edit();
        std::fs::write(b.dir.path().join("tool"), "").unwrap();
        b.say(asked);
        let at_work = |s: &Value| s["doing"]["kind"] == "tool" || s["running"] != json!([]);
        while !at_work(&b.state) || b.state["turn"] != json!(turn) {
            b.next();
        }
        b.verb(SessionVerb::End).unwrap();
        while b.state["runs"] != "ended" {
            b.next();
        }
        // Said as ended, its process may still be ending.
        let until = Instant::now() + Duration::from_secs(10);
        while b.review()["works"] != json!(false) {
            assert!(Instant::now() < until, "{asked}");
            std::thread::sleep(Duration::from_millis(20));
        }
        b.verb(SessionVerb::Resume).unwrap();
        b.until("headless", Some(false));
        assert_eq!(b.line(|l| l["is"] != "works")["is"], json!("check"), "{asked}");
    }
}

#[test]
fn an_eval_offers_the_line_that_skips_the_sessions_own_data() {
    let mut b = Bench::new(true);
    b.git();
    b.start(None);
    b.until("headless", Some(false));
    b.edit();
    assert_eq!(b.review()["review"]["skip"], json!([]));

    // Made since the project was last checked.
    b.say("edit data");
    b.until("headless", Some(true));
    b.until("headless", Some(false));
    let review = b.review()["review"].clone();
    assert_eq!(review["to_read"]["files"], json!(41));
    assert_eq!(review["skip"][0]["files"], json!(40), "{review}");
    let line = Call::SkipAdd { file: ".gitignore".into(), line: "/out/".into() };
    assert_eq!(review["skip"][0]["fix"], json!({"file": ".gitignore", "line": "/out/"}));
    let other = Call::SkipAdd { file: ".gitignore".into(), line: "/src/".into() };
    assert!(b.call(other).is_err(), "not offered");
    assert!(!b.root.join(".gitignore").exists(), "nothing written");
    b.call(line).unwrap();
    let review = b.review()["review"].clone();
    assert_eq!((&review["to_read"]["files"], &review["skip"]), (&json!(1), &json!([])));
}

#[test]
fn nothing_runs_in_a_folder_the_app_would_ask_about() {
    let mut b = Bench::new(false);
    b.start(None);
    b.until("untrusted", Some(false));
    assert_eq!(b.log(), [""; 0]);
    // Asked again with no yes, still nothing.
    b.verb(SessionVerb::Resume).unwrap();
    assert_eq!(b.log(), [""; 0]);
    // The person's yes is the app's own record, made in its terminal.
    b.terminal();
    b.until("terminal", None);
    b.logs("terminal ");
    b.trust();
    b.until("headless", Some(false));
    assert_eq!(b.log(), ["terminal ", "terminal ends", "headless"]);
}

#[test]
fn an_app_that_asks_nothing_about_the_folder_goes_on_after_its_terminal() {
    let mut b = Bench::new(false);
    b.start(None);
    b.terminal();
    b.until("terminal", None);
    b.logs("terminal ");
    b.hook("s7", "working");
    b.until("terminal", Some(true));
    b.types("quit");
    b.until("headless", Some(false));
    assert_eq!(b.state["session"], "s7", "the session begun there");
    assert_eq!(b.log(), ["terminal ", "terminal ends", "headless", "loads"]);
}

#[test]
fn the_session_goes_to_the_apps_terminal_and_back_one_process_at_a_time() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("hello");
    b.until("headless", Some(true));
    b.until("headless", Some(false));
    b.terminal();
    b.until("terminal", Some(false));
    b.say("not now");
    assert_eq!(b.inbox(), [("not now".into(), "waiting".into())]);
    b.types("a word");
    b.logs("typed a word");
    // Its hooks tell its turns: it is not taken back during one.
    b.hook("s1", "working");
    b.until("terminal", Some(true));
    assert_eq!(b.verb(SessionVerb::Back), Err("turn_runs".into()));
    b.hook("s1", "turn_ended");
    b.until("terminal", Some(false));
    b.verb(SessionVerb::Back).unwrap();
    b.until("headless", Some(false));
    while !b.said.iter().any(|s| s["prompt"] == json!("not now")) {
        b.next();
    }
    assert_eq!(b.inbox(), [], "it goes as the session is back");
    let log: Vec<_> = b.log().into_iter().filter(|l| !l.starts_with("typed")).collect();
    assert_eq!(
        log,
        ["headless", "headless ends", "terminal --resume s1", "terminal ends", "headless", "loads"]
    );
}

/// An app that asks something as it starts, such as about its hooks,
/// tells nothing once that is answered: the person sees its terminal.
#[test]
fn a_terminal_whose_turn_nobody_can_tell_is_left_at_the_persons_word() {
    let mut b = Bench::new(false);
    b.start(None);
    b.until("untrusted", Some(false));
    b.terminal();
    b.until("terminal", None);
    b.types("2");
    b.logs("typed 2");
    b.verb(SessionVerb::Back).unwrap();
    b.until("untrusted", Some(false));
}

#[test]
fn no_terminal_opens_during_a_turn_nor_for_a_device() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("stay");
    b.until("headless", Some(true));
    let open = SessionVerb::Terminal { rows: 24, cols: 80, light: false };
    assert_eq!(b.verb(open.clone()), Err("turn_runs".into()));
    b.hello("weft-remote/1");
    assert_eq!(b.verb(open), Err("at_the_machine".into()));
}

#[test]
fn an_ended_agent_is_resumed_by_its_session_and_never_held_twice() {
    let mut b = Bench::new(true);
    let pane = b.start(Some("s1"));
    b.until("headless", Some(false));
    assert_eq!(b.start(Some("s1")), pane, "the one that holds it");
    b.verb(SessionVerb::End).unwrap();
    b.until("ended", Some(false));
    b.logs("headless ends");
    assert_eq!(b.start(Some("s1")), pane);
    b.until("headless", Some(false));
    assert_eq!(b.log(), ["headless", "loads", "headless ends", "headless", "loads"]);
}

/// No hook runs here: its app's plugin may be missing.
/// Each agent the person has open is there again, ended, in the next daemon,
/// under the number its tab names, until the person closes it.
#[test]
fn an_open_agent_is_there_again_after_a_restart_until_it_is_closed() {
    let mut b = Bench::new(true);
    // Nothing is said in the first: there is nothing to go on with.
    b.start(None);
    b.until("headless", Some(false));
    let pane = b.start(None);
    b.other(pane, "headless", Some(false));
    let verb = SessionVerb::Prompt { text: "hello".into(), step: None, files: vec![] };
    b.call(Call::Session { pane, verb }).unwrap();
    b.other(pane, "headless", Some(true));
    b.other(pane, "headless", Some(false));
    let session = b.readers[&u64::from(pane)]["session"].as_str().unwrap().to_string();
    for _ in 0..2 {
        (b, _) = b.restart();
        let all = b.open()["sessions"].clone();
        let of = |a: &Value| (a["pane"].clone(), a["runs"].clone(), a["session"].clone());
        let all: Vec<_> = all.as_array().unwrap().iter().map(of).collect();
        assert_eq!(all, [(json!(pane), json!("ended"), json!(session))]);
    }
    let next = b.start(None);
    assert!(next > pane, "no other agent takes its number");

    assert_eq!(b.start(Some(&session)), pane, "the same agent goes on");
    b.other(pane, "headless", Some(false));
    b.call(Call::CloseAgent { pane }).unwrap();
    b.other(pane, "closed", None);
    let (b, agent) = b.restart();
    assert_eq!(agent, Value::Null, "closed, it stays closed");
    let kept = std::fs::read_dir(b.dir.path().join("weft/inboxes")).unwrap();
    assert_eq!(kept.count(), 0, "and nothing of it is kept");
}

/// What another program runs is not run here too, though its tab is.
#[test]
fn an_agent_kept_open_does_not_go_on_while_another_program_runs_its_session() {
    use std::io::Write as _;
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("hello");
    b.until("headless", Some(true));
    b.until("headless", Some(false));
    let (mut b, _) = b.restart();
    // A process with a life of its own, as another terminal's is.
    let mut other = std::process::Command::new("sleep").arg("60").spawn().unwrap();
    let sent = Sent {
        harness: "app".into(),
        hook: "h".into(),
        session: "s1".into(),
        workspace: Some(b.root.display().to_string()),
        state: Some("working".into()),
        pid: Some(other.id()),
        pid_start: crate::process::life(other.id()).map(|l| l.start),
        ..Default::default()
    };
    let mut to = UnixStream::connect(b.dir.path().join("s")).unwrap();
    to.write_all(&Line::Event(Out::Signal(Box::new(sent))).encode()).unwrap();
    while !matches!(b.next(), Line::Event(Out::Agents { .. })) {}
    assert_eq!(b.verb(SessionVerb::Resume), Err("running".into()));
    let start = |session: &str| Call::StartSession {
        harness: "app".into(),
        session: Some(session.into()),
        folder: None,
        account: None,
    };
    assert_eq!(b.call(start("s1")), Err("running".into()));
    other.kill().unwrap();
    other.wait().unwrap();
    b.verb(SessionVerb::Resume).unwrap();
    b.until("headless", Some(false));
}

#[test]
fn a_session_no_hook_told_of_is_listed_after_its_agent_and_the_daemon_are_gone() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    let rows = |b: &mut Bench| b.open()["agents"]["sessions"].as_array().unwrap().clone();
    b.say("hello");
    b.until("headless", Some(true));
    b.until("headless", Some(false));
    let (mut b, agent) = b.restart();
    assert_eq!(agent["runs"], "ended");
    let pane = agent["pane"].as_u64().unwrap() as u32;
    b.call(Call::CloseAgent { pane }).unwrap();
    let now = rows(&mut b);
    let of = |r: &Value| (r["id"].clone(), r["state"].clone(), r["resumable"].clone());
    let ended = [(json!("s1"), json!("ended"), json!(true))];
    assert_eq!(now.iter().map(of).collect::<Vec<_>>(), ended, "{now:?}");

    // Gone on with and closed, with nothing more said: it stays.
    for _ in 0..2 {
        (b, _) = b.restart();
        let pane = b.start(Some("s1"));
        b.until("headless", Some(false));
        b.call(Call::CloseAgent { pane }).unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        let now = loop {
            let now = rows(&mut b);
            if now.iter().all(|r| r["pane"] != json!(pane)) {
                break now;
            }
            assert!(Instant::now() < until, "still held: {now:?}");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(now.iter().map(of).collect::<Vec<_>>(), ended, "{now:?}");
    }
    let project = crate::receipts::project_dir(&b.dir.path().join("weft/sessions"), &b.root);
    let text = std::fs::read_to_string(project.join("app/s1.jsonl")).unwrap();
    let events: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let events: Vec<_> = events.iter().map(|e| e["event"].as_str().unwrap()).collect();
    assert_eq!(events, ["working", "turn_ended", "ended", "ready", "ended"]);
}

#[test]
fn a_message_goes_at_its_sign_and_one_without_a_sign_is_the_persons() {
    let mut b = Bench::new(true);
    b.start(None);
    // Said before the app takes prompts, it waits for that.
    b.say("hello");
    b.until("headless", Some(true));
    b.until("headless", Some(false));
    assert_eq!((&b.state["sending"], &b.state["inbox"]), (&json!([]), &json!([])));

    b.say("die now");
    b.until("ended", Some(false));
    assert_eq!(b.inbox(), [("die now".into(), "unconfirmed".into())]);
    let id = b.first();
    assert_eq!(b.act(&id, "send"), Err("not_running".into()));
    assert_eq!(
        b.verb(SessionVerb::Prompt { text: "x".into(), step: None, files: vec![] }),
        Err("not_running".into())
    );
    // It goes on with the session, and the message stays the person's.
    b.verb(SessionVerb::Resume).unwrap();
    b.until("headless", Some(false));
    assert_eq!(b.inbox().len(), 1);
    assert_eq!(b.act(&id, "edit").unwrap()["text"], "die now");
    assert_eq!(b.state["inbox"], json!([]));
    assert_eq!(b.act(&id, "send"), Err("no_message".into()));
    let said = b.said.iter().filter(|s| s["prompt"] == "die now").count();
    assert_eq!(said, 1, "handed over once");
}

/// How a turn was cut short is told until the next message goes.
#[test]
fn a_turn_cut_short_is_told_until_the_next_message_goes() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("die now");
    b.until("ended", Some(false));
    assert!(b.state["stopped"].is_i64(), "{}", b.state);
    b.verb(SessionVerb::Resume).unwrap();
    b.until("headless", Some(false));
    assert!(b.state["stopped"].is_i64(), "still, with nothing said since: {}", b.state);
    b.say("stay with me");
    b.until("headless", Some(true));
    assert_eq!((&b.state["stopped"], &b.state["error"]), (&Value::Null, &Value::Null));
}

#[test]
fn a_message_its_app_refuses_in_a_turn_is_not_sent_and_goes_as_the_person_resends_it() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("stay with me");
    b.until("headless", Some(true));
    b.say("no room for it");
    while b.state["inbox"] == json!([]) {
        b.next();
    }
    assert_eq!(b.inbox(), [("no room for it".into(), "not_sent".into())]);
    assert_eq!((&b.state["turn"], &b.state["error"]), (&json!(true), &Value::Null));
    assert_eq!(b.state["sending"][0]["text"], "stay with me", "the turn goes on");

    b.verb(SessionVerb::Cancel).unwrap();
    b.until("headless", Some(false));
    let id = b.first();
    b.act(&id, "send").unwrap();
    while b.state["inbox"] != json!([]) || b.state["sending"] != json!([]) {
        b.next();
    }
    let took = std::fs::read_to_string(b.dir.path().join("log")).unwrap();
    assert_eq!(took.matches("took it").count(), 1);
}

#[test]
fn what_gave_no_sign_outlives_the_daemon_and_is_sent_only_by_the_person() {
    let mut b = Bench::new(true);
    b.start(None);
    b.until("headless", Some(false));
    b.say("hello");
    b.until("headless", Some(true));
    b.until("headless", Some(false));
    b.say("stay with me");
    b.until("headless", Some(true));
    let (mut b, agent) = b.restart();
    assert_eq!((&agent["runs"], &agent["session"]), (&json!("ended"), &json!("s1")));
    assert_eq!(agent["inbox"][0]["state"], "unconfirmed");
    b.start(Some("s1"));
    b.until("headless", Some(false));
    assert_eq!(b.inbox().len(), 1);
    let id = b.first();
    b.act(&id, "delete").unwrap();
    let (_, agent) = b.restart();
    assert_eq!(agent["inbox"], json!([]), "nothing of it is kept any more");
}

#[test]
fn an_app_s_own_login_runs_in_the_window_that_opened_it_and_is_looked_at_again() {
    let login = "echo go to https://x; read code; echo took $code > code; exit 0";
    let mut b = Bench::made(true, |h| {
        let words = ["-c", login].map(String::from).to_vec();
        h.sign_in = Some(weft_core::harness::SignIn { command: words, ..Default::default() });
    });
    // SAFETY: nextest runs each test in a process of its own.
    unsafe { std::env::set_var("HOME", b.dir.path()) };
    let setup = |act: &str, harness: &str| Call::Setup {
        act: act.into(),
        harness: harness.into(),
        path: String::new(),
        account: String::new(),
        light: false,
    };
    assert_eq!(b.call(setup("sign_in", "nobody")), Err("unknown_harness".into()));

    b.calls += 1;
    let asked = b.calls;
    b.send(asked, setup("sign_in", "app"));
    let mut printed = Vec::new();
    while !String::from_utf8_lossy(&printed).contains("https://x") {
        if let Line::Event(Out::Output { pane: weft_proto::SIGN_IN, bytes, .. }) = b.next() {
            printed.extend(bytes);
        }
    }
    b.send(asked + 1, Call::Input { pane: weft_proto::SIGN_IN, bytes: b"1234\n".to_vec() });
    b.calls += 1;
    let (mut over, mut looked) = (false, false);
    while !(over && looked) {
        match b.next() {
            Line::Result { id, .. } if id == asked => over = true,
            Line::Event(Out::Setup { .. }) => looked = true,
            _ => {}
        }
    }
    let took = std::fs::read_to_string(b.dir.path().join("code")).unwrap();
    assert_eq!(took, "took 1234\n");
}

#[test]
fn closing_a_login_ends_it_and_a_phone_opens_none() {
    let mut b = Bench::made(true, |h| {
        let words = ["-c", "echo $$ > login; exec sleep 600"].map(String::from).to_vec();
        h.sign_in = Some(weft_core::harness::SignIn { command: words, ..Default::default() });
    });
    // SAFETY: nextest runs each test in a process of its own.
    unsafe { std::env::set_var("HOME", b.dir.path()) };
    let setup = |act: &str| Call::Setup {
        act: act.into(),
        harness: "app".into(),
        path: String::new(),
        account: String::new(),
        light: false,
    };
    b.calls += 1;
    let asked = b.calls;
    b.send(asked, setup("sign_in"));
    let pid = b.file("login");
    b.calls += 1;
    b.send(asked + 1, setup("sign_in_close"));
    while !matches!(b.next(), Line::Result { id, .. } if id == asked) {}
    let until = Instant::now() + Duration::from_secs(20);
    let runs = || {
        let ps = std::process::Command::new("ps").args(["-p", pid.trim()]).output().unwrap();
        ps.status.success()
    };
    while runs() {
        assert!(Instant::now() < until, "the login still runs");
        std::thread::sleep(Duration::from_millis(20));
    }
    b.hello("weft-remote");
    assert_eq!(b.call(setup("sign_in")), Err("not_here".into()));
}

/// What an app says is left of its plan reaches the agents and the apps' view
/// of each client: as it starts, and after each turn. One that cannot tell
/// takes nothing back.
#[test]
fn what_is_left_of_the_plan_is_asked_as_an_agent_starts_and_after_its_turns() {
    let limits = Harness::of("grok", &file("grok")).unwrap().limits;
    let mut b = Bench::made(true, |h| h.limits.clone_from(&limits));
    let says = |b: &Bench, used: Option<u8>| {
        let said = json!({"status": "ok", "plan": "Free", "period": null, "usedPercent": used});
        let said = used.map_or("not now".into(), |_| said.to_string());
        std::fs::write(b.dir.path().join("usage"), said).unwrap();
    };
    let asked = |b: &Bench, times: usize| {
        let until = Instant::now() + Duration::from_secs(20);
        while b.file("usages").lines().count() < times {
            assert!(Instant::now() < until, "asked {:?}", b.file("usages"));
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let is = |b: &mut Bench, used: u8| {
        while b.state["limits"][0]["percent"] != json!(used) {
            b.next();
        }
    };
    says(&b, Some(40));
    b.start(None);
    is(&mut b, 40);
    assert_eq!(b.state["limits"], json!([{"plan": "Free", "percent": 40}]));
    let before = b.file("usages").lines().count();

    says(&b, Some(61));
    b.say("hello");
    is(&mut b, 61);
    // Said just now, a look asks nothing.
    b.verb(SessionVerb::Limits).unwrap();
    says(&b, None);
    b.say("again");
    asked(&b, before + 2);
    b.until("headless", Some(false));
    assert_eq!(b.state["limits"][0]["percent"], 61);
    assert_eq!(b.file("usages").lines().count(), before + 2);

    // An agent that starts later knows them from its start.
    let pane = b.start(None);
    let opened = b.open();
    let all = opened["sessions"].as_array().unwrap();
    let second = all.iter().find(|s| s["pane"] == pane).unwrap();
    assert_eq!(second["limits"][0]["percent"], 61);
}
