//! The frozen event sequences (`tests/fixtures/baseline/events`) of a lead's
//! native subagent, each hook sent to weftd as its harness sent it: the lead
//! runs with no terminal, so its own turns are what its harness's protocol
//! says, and its subagent's hooks move only that subagent's step.

use serde_json::Value;

use super::*;

fn sequence(name: &str) -> (PathBuf, Vec<Value>) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = dir.join("tests/fixtures/baseline/events").join(name);
    let manifest = std::fs::read_to_string(dir.join("manifest.json")).unwrap();
    let manifest: Value = serde_json::from_str(&manifest).unwrap();
    (dir, manifest["cases"].as_array().unwrap().clone())
}

/// A case's lead in a daemon of its own, at work on its playbook, the case's
/// session its own.
struct Replay {
    d: Daemon,
    case: Value,
    hooks: Vec<Value>,
    lead: u32,
}

/// The hooks of one case, in order, and the lead's session.
fn hooks_in(dir: &Path, case: &Value) -> (Vec<Value>, String) {
    let folder = dir.join(case["folder"].as_str().unwrap());
    let text = std::fs::read_to_string(folder.join("hooks.jsonl")).unwrap();
    let hooks: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let id = |p: &Value| {
        ["session_id", "conversationId"].iter().find_map(|k| p[*k].as_str()).map(str::to_string)
    };
    let session = hooks.first().and_then(|h| id(&h["payload"])).unwrap();
    (hooks, session)
}

impl Replay {
    fn start(dir: &Path, case: &Value) -> Self {
        let harness = case["harness"].as_str().unwrap();
        let all = ["claude-code", "codex", "grok", "antigravity"];
        let mut d = Daemon::with_programs(TEAM_MD, &all, &all);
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
        let (hooks, session) = hooks_in(dir, case);
        // The team's first pane is its lead's.
        std::fs::write(d.dir.path().join("id-0"), &session).unwrap();
        let lead = d.start_demo();
        assert_eq!(lead, 0);
        d.typed(lead, "then wait for what wakes you.");
        Replay { d, case: case.clone(), hooks, lead }
    }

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

    /// `weft signal` with the hook's own payload, in this daemon's project,
    /// about `step` where the case names one of its own.
    fn hook(&mut self, hook: &Value, step: &str) {
        let args: Vec<String> = serde_json::from_value(hook["args"].clone()).unwrap();
        let mut payload = hook["payload"].to_string();
        if let Some(cwd) = hook["payload"]["cwd"].as_str() {
            payload = payload.replace(cwd, &self.d.root.display().to_string());
        }
        let payload = named(&payload, step);
        let at = crate::signal::Where {
            socket: self.d.dir.path().join("weft/weft.sock"),
            harnesses: self.d.dir.path().join("harnesses"),
            pane: Some(self.lead.to_string()),
            token: Some(self.d.token(self.lead)),
        };
        crate::signal::run(&args[1..], &mut payload.as_bytes(), &mut Vec::new(), &at);
    }

    /// How the person is asked: what the lead's session asks them, the
    /// team's cards of an agent that asks, and its agents that wait.
    fn asks(&self) -> (usize, usize, usize) {
        let mine = self.d.session_of(self.lead)["asks"].as_array().map_or(0, Vec::len);
        let view = &self.d.watcher().opened["weaves"][0];
        let cards = view["cards"].as_array().unwrap().iter().filter(|c| c["kind"] == "asks_you");
        let agents = view["agents"].as_array().unwrap().iter();
        let agents = agents.filter(|a| a["state"] == "waits_for_you").count();
        (mine, cards.count(), agents)
    }

    /// Whether the lead's own turn runs, as its harness last said.
    fn lead_turn(&self) -> Value {
        self.d.session_of(self.lead)["turn"].clone()
    }

    fn id(&self) -> &str {
        self.case["id"].as_str().unwrap()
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

#[test]
fn a_late_childs_report_is_its_steps_once_and_no_turn_of_its_leads() {
    let (dir, cases) = sequence("late-child-report");
    for case in &cases {
        let mut r = Replay::start(&dir, case);
        let step = r.asks_finder();
        for hook in r.hooks.clone() {
            r.hook(&hook, &step);
        }
        r.d.wait_for("the step has its report", |d| d.step_of(&step)["state"] == "reported");
        assert_eq!(r.lead_turn(), true, "{}: the lead's own turn goes on", r.id());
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
fn a_subagents_permission_asks_the_person_and_moves_no_turn_of_its_leads() {
    let (dir, cases) = sequence("permission");
    for case in &cases {
        let mut r = Replay::start(&dir, case);
        let step = r.asks_finder();
        let asks = |h: &Value| {
            let last = h["args"].as_array().unwrap().last().unwrap().as_str();
            matches!(last, Some("PermissionRequest" | "Notification"))
        };
        let asked = r.hooks.iter().position(asks).unwrap();
        let hooks = r.hooks.clone();
        for hook in &hooks[..=asked] {
            r.hook(hook, &step);
        }
        if r.case["harness"] == "grok" {
            // Its payload names no subagent: it is the lead's own, which its
            // protocol speaks for. The person is asked as that says.
            std::thread::sleep(Duration::from_secs(2));
            assert_eq!((r.asks(), r.lead_turn()), ((0, 0, 0), Value::Bool(true)), "{}", r.id());
            r.d.says(r.lead, &[permission("ls")]);
            // The pane it is in asks.
            until("the person is asked", || r.asks() == (1, 1, 1));
            continue;
        }
        until("the person is asked", || r.asks().2 == 1);
        assert_eq!((r.asks(), r.lead_turn()), ((0, 0, 1), Value::Bool(true)), "{}", r.id());
        assert_eq!(r.d.handed(r.lead), 1, "{}: the lead is handed nothing more", r.id());
    }
}
