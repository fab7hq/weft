//! The frozen event sequences (`tests/fixtures/baseline/events`), each case
//! sent to weftd as its harness sent it, on that harness's file without
//! `[headless]`: what Weft types and what it asks the person is what the
//! case's `contract` says, whatever the pane shows or how long it is still.
//!
//! The pane of each case leads a team. What waits to be typed into it is its
//! playbook where the case is an agent's start, else a report of the team's
//! other agent.
//!
//! The harness's dialogs send no event, so a `ready-then-dialog` case replays
//! what came before the dialog. `reconnect` has no captured case: see
//! [`a_client_that_connects_again_and_a_project_opened_again_send_nothing`].

use serde_json::Value;

use super::*;

const PLAYBOOK: &str = "then wait for what wakes you.";
const REPORT: &str = "REPORT-OF-THE-HELPER";
/// Past every wait Weft had for a silent or a still pane.
const SILENCE: Duration = Duration::from_secs(33);

fn sequence(name: &str) -> (PathBuf, Vec<Value>) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = dir.join("tests/fixtures/baseline/events").join(name);
    let manifest = std::fs::read_to_string(dir.join("manifest.json")).unwrap();
    let manifest: Value = serde_json::from_str(&manifest).unwrap();
    (dir, manifest["cases"].as_array().unwrap().clone())
}

/// What a harness said at one moment of a case.
#[derive(Clone)]
enum Said {
    /// A hook, as its harness ran it.
    Hook(Value),
    /// The lead's turn, where the case kept no hook of it: from its
    /// harness's server, or from Weft's receipts.
    Turn(String),
    /// Weft stopped.
    Shutdown,
}

/// A case's pane in a daemon of its own, up to the moment it is replayed.
struct Replay {
    d: Daemon,
    case: Value,
    said: Vec<Said>,
    harness: String,
    session: String,
    lead: u32,
    helper: u32,
}

/// What one case said, in order, and the lead's session.
fn said_in(dir: &Path, case: &Value) -> (Vec<Said>, String) {
    let folder = dir.join(case["folder"].as_str().unwrap());
    let lines = |file: &str| -> Vec<Value> {
        let text = std::fs::read_to_string(folder.join(file)).unwrap_or_default();
        text.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    };
    let at = |v: &Value| v["t_ms"].as_i64().unwrap();
    let hooks = lines("hooks.jsonl");
    let weftd = lines("weftd.jsonl");
    let mut said: Vec<(i64, Said)> = hooks.iter().map(|h| (at(h), Said::Hook(h.clone()))).collect();
    // With hooks, only a server's word is missing from them: it is ready.
    for turn in case["observed"]["session_turn"].as_array().unwrap() {
        let (when, state) = (turn[0].as_i64().unwrap(), turn[1].as_str().unwrap());
        if hooks.is_empty() || (case["harness"] == "codex" && state == "ready") {
            said.push((when, Said::Turn(state.into())));
        }
    }
    let stops = weftd.iter().filter(|e| e["event"] == "shutdown");
    said.extend(stops.map(|e| (at(e), Said::Shutdown)));
    said.sort_by_key(|(t, _)| *t);
    let id = |p: &Value| {
        ["session_id", "conversationId"].iter().find_map(|k| p[*k].as_str()).map(str::to_string)
    };
    let kept = lines("receipts.jsonl");
    let of_hook = hooks.first().and_then(|h| id(&h["payload"]));
    let of_receipt = kept.first().and_then(|r| r["data"]["session"].as_str().map(str::to_string));
    let session = of_hook.or(of_receipt).unwrap_or_else(|| "lead-of-the-case".into());
    (said.into_iter().map(|(_, s)| s).collect(), session)
}

impl Replay {
    /// The case's team, its lead on the case's harness. `gaps`: whether its
    /// file still names the dialog it may show after it is ready.
    fn start(dir: &Path, case: &Value, gaps: bool) -> Self {
        let harness = case["harness"].as_str().unwrap().to_string();
        let all = ["claude-code", "codex", "grok", "antigravity"];
        let mut d = Daemon::with_files(TEAM_MD, &all, &all, |_, table| {
            table.remove("headless");
            if !gaps {
                no_dialog(table);
            }
        });
        d.says_ready.store(false, std::sync::atomic::Ordering::SeqCst);
        let agents = d.root.join(".fab7/weaves/demo/agents");
        let lead = LEAD_MD.replace("harness: claude-code", &format!("harness: {harness}"));
        std::fs::write(agents.join("lead.md"), lead).unwrap();
        let native = HELPER_MD.replace("harness: claude-code", "runs: native");
        std::fs::write(agents.join("finder.md"), native.replace("helper", "finder")).unwrap();
        let files = d.dir.path().join("harnesses");
        std::fs::create_dir_all(&files).unwrap();
        for name in all {
            let text = weft_core::harness::fixture::text(name);
            std::fs::write(files.join(format!("{name}.toml")), text).unwrap();
        }
        let (said, session) = said_in(dir, case);
        let lead = d.start_demo();
        d.token(lead);
        Replay { d, case: case.clone(), said, harness, session, lead, helper: u32::MAX }
    }

    /// The lead took its playbook in a turn that goes on, and the helper has
    /// a step it is at work on.
    fn at_work(mut self) -> Self {
        for state in ["working", "turn_ended"] {
            self.turn(state, None);
        }
        self.d.typed(self.lead, PLAYBOOK);
        self.turn("working", None);
        let ask = WeaveVerb::Ask {
            agent: "helper".into(),
            from: None,
            after: None,
            text: "Reply OK.".into(),
            build: None,
        };
        let step = self.d.lead_verb(self.lead, ask).unwrap()["step"].as_str().unwrap().to_string();
        let pane = item_in(&self.d.state(), step)["steps"][0]["pane"].as_u64().unwrap();
        self.helper = pane as u32;
        for state in ["working", "turn_ended"] {
            self.d.signal(self.d.hook(self.helper, "helper-1", state));
        }
        self.d.typed(self.helper, "Reply OK.");
        self.d.signal(self.d.hook(self.helper, "helper-1", "working"));
        self
    }

    /// The helper reports: what Weft types into the lead once it may.
    fn helper_reports(&mut self) {
        self.d.signal(weft_core::signal::Sent {
            said: Some(REPORT.into()),
            ..self.d.hook(self.helper, "helper-1", "turn_ended")
        });
        until("the report is the lead's mail", || !self.d.mail_states().is_empty());
    }

    /// The lead's turn, as its harness's server says it.
    fn turn(&mut self, state: &str, outcome: Option<&str>) {
        let sent = weft_core::signal::Sent {
            harness: self.harness.clone(),
            outcome: outcome.map(str::to_string),
            ..self.d.hook(self.lead, &self.session, state)
        };
        self.d.signal(sent);
    }

    /// `weft signal` with the hook's own payload, in this daemon's project,
    /// about `step` where the case names one of its own.
    fn hook(&mut self, hook: &Value, step: Option<&str>) {
        let args: Vec<String> = serde_json::from_value(hook["args"].clone()).unwrap();
        let mut payload = hook["payload"].to_string();
        if let Some(cwd) = hook["payload"]["cwd"].as_str() {
            payload = payload.replace(cwd, &self.d.root.display().to_string());
        }
        if let Some(step) = step {
            payload = named(&payload, step);
        }
        let at = crate::signal::Where {
            socket: self.d.dir.path().join("weft/weft.sock"),
            harnesses: self.d.dir.path().join("harnesses"),
            pane: Some(self.lead.to_string()),
            token: Some(self.d.token(self.lead)),
        };
        crate::signal::run(&args[1..], &mut payload.as_bytes(), &mut Vec::new(), &at);
    }

    fn say(&mut self, said: &Said) {
        match said {
            Said::Hook(hook) => self.hook(hook, None),
            Said::Turn(state) => self.turn(state, None),
            Said::Shutdown => self.d.stop_now(),
        }
    }

    fn typed_in(&self, words: &str) -> usize {
        let file = self.d.dir.path().join(format!("typed-{}", self.lead));
        std::fs::read_to_string(file).unwrap_or_default().matches(words).count()
    }

    /// How many times the person is asked: the panes waiting for them, the
    /// team's cards of an app that asks, and its agents that wait.
    fn asks(&self) -> (usize, usize, usize) {
        let now = self.d.watcher().opened;
        let waits = |v: &Value| v == "waiting";
        let panes = now["agents"]["panes"].as_array().unwrap().iter().filter(|p| waits(p)).count();
        let view = &now["weaves"][0];
        let cards = view["cards"].as_array().unwrap().iter().filter(|c| c["kind"] == "asks_you");
        let agents = view["agents"].as_array().unwrap().iter();
        let agents = agents.filter(|a| a["state"] == "waits_for_you").count();
        (panes, cards.count(), agents)
    }

    fn lead_turn(&self) -> Value {
        let now = self.d.watcher().opened;
        let sessions = now["agents"]["sessions"].as_array().unwrap().clone();
        let mine = sessions.into_iter().find(|s| s["id"] == self.session.as_str());
        mine.unwrap_or_default()["turn"].clone()
    }

    fn id(&self) -> &str {
        self.case["id"].as_str().unwrap()
    }

    fn contract(&self, column: &str) -> &str {
        self.case["contract"][column].as_str().unwrap()
    }
}

/// A hook's payload about one of the case's steps, about this one instead.
fn named(payload: &str, step: &str) -> String {
    let mut out = payload.to_string();
    while let Some(at) = out.find("ask_01M") {
        let end = out[at + 4..].find(|c: char| !c.is_ascii_alphanumeric());
        let end = end.map_or(out.len(), |e| at + 4 + e);
        out.replace_range(at..end, step);
    }
    out
}

/// Whether this is the prompt that says a send arrived: what a case holds
/// from there on came of Weft having typed.
fn confirms(said: &Said, case: &Value) -> bool {
    let by = case["contract"]["confirm_by"].as_str().unwrap_or("none");
    match said {
        Said::Hook(h) => h["args"].as_array().unwrap().last().unwrap() == by,
        Said::Turn(state) => state == "working",
        Said::Shutdown => false,
    }
}

/// Each start, where the harness's file names its dialog as shipped, and
/// where one would name none.
fn starts(name: &str) {
    let (dir, cases) = sequence(name);
    let mut shipped = Vec::new();
    let mut vouched = Vec::new();
    for case in &cases {
        shipped.push(Replay::start(&dir, case, true));
        vouched.push(Replay::start(&dir, case, false));
    }
    for r in shipped.iter_mut().chain(&mut vouched) {
        for said in r.said.clone() {
            if confirms(&said, &r.case) {
                break;
            }
            let ends = match &said {
                Said::Hook(h) => h["args"][2] == "SessionEnd",
                Said::Turn(_) => false,
                Said::Shutdown => true,
            };
            if !ends {
                r.say(&said);
            }
        }
    }
    std::thread::sleep(SILENCE);
    for r in &shipped {
        assert_eq!(r.typed_in(PLAYBOOK), 0, "{}: nothing vouches for its input", r.id());
        assert_eq!(r.asks(), (0, 0, 0), "{}: no silence asks the person", r.id());
        let opening = r.d.watcher().opened["opening"][0].clone();
        assert_eq!(opening["pane"], r.lead, "{}", r.id());
        assert_eq!(opening["steps"][1]["key"], weft_core::turns::UNKNOWN, "{}", r.id());
    }
    for r in &vouched {
        // Its file vouches for a start signal: it goes on that, once, and
        // never where none came.
        let ready = r.said.iter().take_while(|s| !confirms(s, &r.case)).any(|s| match s {
            Said::Hook(h) => h["args"].as_array().unwrap().last().unwrap() == "SessionStart",
            Said::Turn(state) => state == "ready",
            Said::Shutdown => false,
        });
        assert_eq!(r.typed_in(PLAYBOOK), usize::from(ready), "{}: vouched for", r.id());
    }
}

#[test]
fn a_first_prompt_waits_unless_its_harness_vouches_for_the_start() {
    starts("first-launch");
}

#[test]
fn a_dialog_after_ready_is_never_typed_into_nor_guessed_at() {
    starts("ready-then-dialog");
}

/// The cases of a sequence, each lead at work and with a report waiting.
fn at_work(name: &str) -> Vec<Replay> {
    let (dir, cases) = sequence(name);
    let mut all: Vec<Replay> =
        cases.iter().map(|c| Replay::start(&dir, c, true).at_work()).collect();
    for r in &mut all {
        r.helper_reports();
    }
    all
}

#[test]
fn a_silent_turn_stays_at_work_and_what_waits_goes_once_it_ends() {
    let mut all = at_work("quiet-work");
    std::thread::sleep(SILENCE);
    for r in &all {
        assert_eq!(r.contract("delivery"), "hold");
        assert_eq!(r.typed_in(REPORT), 0, "{}: typed into a silent turn", r.id());
        assert_eq!((r.lead_turn(), r.asks()), ("working".into(), (0, 0, 0)), "{}", r.id());
    }
    for r in &mut all {
        for said in r.said.clone() {
            r.say(&said);
        }
        r.d.typed(r.lead, REPORT);
        assert_eq!(r.typed_in(REPORT), 1, "{}: once, at its end", r.id());
    }
}

#[test]
fn an_interrupt_frees_the_agent_only_where_its_harness_says_so() {
    let mut all = at_work("interruption");
    for r in &mut all {
        for said in r.said.clone() {
            r.say(&said);
        }
    }
    std::thread::sleep(SILENCE);
    for r in &all {
        let freed = r.contract("delivery") == "allow_once_if_verified";
        assert_eq!(r.typed_in(REPORT), usize::from(freed), "{}", r.id());
        assert_eq!(r.asks(), (0, 0, 0), "{}", r.id());
        if !freed {
            assert_eq!(r.lead_turn(), "working", "{}: the last it said", r.id());
        }
    }
}

#[test]
fn a_question_asks_the_person_once_and_holds_what_waits() {
    let (dir, cases) = sequence("question");
    for case in &cases {
        let mut r = Replay::start(&dir, case, true).at_work();
        let said = r.said.clone();
        let asked = said.iter().position(|s| matches!(s, Said::Turn(t) if t == "waiting"));
        let (before, after) = said.split_at(asked.unwrap() + 1);
        for s in before {
            r.say(s);
        }
        r.helper_reports();
        until("the person is asked", || r.asks() == (1, 1, 1));
        std::thread::sleep(Duration::from_secs(3));
        assert_eq!((r.asks(), r.typed_in(REPORT)), ((1, 1, 1), 0), "{}", r.id());
        r.say(&after[0]);
        until("answered", || r.asks() == (0, 0, 0));
        r.say(&after[1]);
        r.d.typed(r.lead, REPORT);
        assert_eq!(r.typed_in(REPORT), 1, "{}", r.id());
    }
}

impl Replay {
    /// The lead asks its native agent; the step's id.
    fn asks_finder(&mut self) -> String {
        let ask = WeaveVerb::Ask {
            agent: "finder".into(),
            from: None,
            after: None,
            text: "List the files in this folder, one per line.".into(),
            build: None,
        };
        self.d.lead_verb(self.lead, ask).unwrap()["step"].as_str().unwrap().to_string()
    }
}

#[test]
fn a_subagents_permission_asks_the_person_and_moves_no_turn_of_its_leads() {
    let (dir, cases) = sequence("permission");
    for case in &cases {
        let mut r = Replay::start(&dir, case, true).at_work();
        let step = r.asks_finder();
        r.helper_reports();
        let said = r.said.clone();
        let asks = |s: &Said| {
            matches!(s, Said::Hook(h) if matches!(h["args"].as_array()
            .unwrap().last().unwrap().as_str(), Some("PermissionRequest" | "Notification")))
        };
        let asked = said.iter().position(asks).unwrap();
        for s in &said[..asked] {
            // A turn of the lead's that ends lets the report go before anything asks.
            let Said::Hook(h) = s else { continue };
            r.hook(h, Some(&step));
        }
        let turn = r.lead_turn();
        if turn == "turn_ended" {
            r.d.typed(r.lead, REPORT);
        }
        let before = r.typed_in(REPORT);
        let Said::Hook(h) = &said[asked] else { unreachable!() };
        r.hook(h, Some(&step));
        until("the person is asked", || r.asks().2 == 1);
        std::thread::sleep(Duration::from_secs(3));
        assert_eq!(r.typed_in(REPORT), before, "{}: held while it asks", r.id());
        match r.harness.as_str() {
            // Its payload names no subagent: the pane it is in asks.
            "grok" => assert_eq!(r.asks(), (1, 1, 1), "{}", r.id()),
            _ => assert_eq!((r.asks(), r.lead_turn()), ((0, 0, 1), turn), "{}", r.id()),
        }
    }
}

#[test]
fn a_turn_that_ended_on_an_error_holds_what_waits_and_asks_no_one() {
    let mut all = at_work("error");
    for r in &mut all {
        let said = r.said.clone();
        let (last, before) = said.split_last().unwrap();
        for s in before {
            r.say(s);
        }
        // The case kept what weftd showed of its end, not its hook, which
        // said the turn failed.
        assert!(matches!(last, Said::Turn(t) if t == "turn_ended"));
        r.turn("turn_ended", Some("failed"));
    }
    std::thread::sleep(SILENCE);
    for r in &all {
        assert_eq!(r.typed_in(REPORT), 0, "{}: held", r.id());
        assert_eq!(r.asks(), (0, 0, 0), "{}", r.id());
        let cards = r.d.state()["cards"].as_array().unwrap().clone();
        assert_eq!(cards.iter().filter(|c| c["kind"] == "failed").count(), 1, "{cards:?}");
    }
}

#[test]
fn a_late_childs_report_is_its_steps_once_and_no_turn_of_its_leads() {
    let (dir, cases) = sequence("late-child-report");
    for case in &cases {
        let mut r = Replay::start(&dir, case, true).at_work();
        let step = r.asks_finder();
        for said in r.said.clone() {
            let Said::Hook(h) = &said else { continue };
            r.hook(h, Some(&step));
        }
        until("the step has its report", || step_of(&r.d, &step)["state"] == "reported");
        let last = case["observed"]["session_turn"].as_array().unwrap().last().unwrap()[1].clone();
        // The case's last turn, but Antigravity's, whose Stop came after it.
        let last = if r.harness == "antigravity" { "turn_ended".into() } else { last };
        until("the lead's own last turn", || r.lead_turn() == last);
        assert_eq!(r.asks(), (0, 0, 0), "{}", r.id());
        let mail = std::fs::read_to_string(r.d.root.join(".fab7/weft/weave/demo/mail.jsonl"));
        let reports: std::collections::BTreeSet<String> = mail
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .filter(|m| m["step"] == step.as_str() && m["kind"] == "report")
            .map(|m| m["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(reports.len(), 1, "{}: reported once", r.id());
    }
}

#[test]
fn an_agent_that_exits_takes_what_waited_for_it_with_no_other_try() {
    for (i, case) in sequence("exit").1.iter().enumerate() {
        let (dir, _) = sequence("exit");
        let mut r = Replay::start(&dir, case, true).at_work();
        r.helper_reports();
        if case["folder"].as_str().unwrap().ends_with("after-stop") {
            for s in r.said.clone() {
                r.say(&s);
            }
            assert_eq!(r.d.watcher().opened["weaves"][0]["running"], false, "{}", r.id());
        } else {
            r.d.call(Call::CloseAgent { pane: r.lead }).unwrap();
        }
        // One of each: a case waits out the silence once.
        std::thread::sleep(if i == 0 { SILENCE } else { Duration::from_secs(3) });
        assert_eq!(r.typed_in(REPORT), 0, "{}", r.id());
        assert_eq!(r.asks(), (0, 0, 0), "{}", r.id());
        assert_ne!(r.lead_turn(), "ready", "{}", r.id());
    }
}

/// A prompt that waits is sent by no window that opens, leaves and opens the
/// project again: only the agent's own word lets it go.
#[test]
fn a_client_that_connects_again_and_a_project_opened_again_send_nothing() {
    let (dir, cases) = sequence("first-launch");
    let mut r = Replay::start(&dir, &cases[0], true);
    r.turn("ready", None);
    for _ in 0..3 {
        let w = r.d.watcher();
        std::thread::sleep(Duration::from_millis(300));
        drop(w);
    }
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(r.typed_in(PLAYBOOK), 0);
    // The person's own turn in it ends well: that is its word.
    r.turn("working", None);
    r.turn("turn_ended", None);
    r.d.typed(r.lead, PLAYBOOK);
    assert_eq!(r.typed_in(PLAYBOOK), 1);
}
