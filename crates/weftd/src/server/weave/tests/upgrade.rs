//! A team kept by an earlier release starts again as it was: what was asked,
//! made ready, sealed or proposed then keeps its meaning, and nothing starts.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use weft_proto::{Call, WeaveVerb};

use super::{COACH_MD, Daemon, TEAM_MD, act};

/// A project an earlier build left, its teams and its ledger, in this
/// daemon's own: `settled`, or `active` while a team was at work.
fn left_by(build: &str, state: &str, root: &Path) {
    let archive = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/baseline/state")
        .join(build)
        .join(state)
        .join("state.tar.gz");
    let tar = std::process::Command::new("tar")
        .args(["--strip-components=1", "-xzf"])
        .args([archive.as_os_str(), "-C".as_ref(), root.as_os_str()])
        .arg("ws/.fab7")
        .status()
        .unwrap();
    assert!(tar.success());
}

fn state_of(file: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

/// What stands on the team's work: each item with its state and its steps'.
fn work(state: &Value) -> Vec<(String, (Value, Vec<Value>))> {
    let items = state["items"].as_object().unwrap();
    let of = |i: &Value| {
        let steps = i["steps"].as_array().unwrap();
        (i["state"].clone(), steps.iter().map(|s| s["state"].clone()).collect())
    };
    items.iter().map(|(id, i)| (id.clone(), of(i))).collect()
}

#[test]
fn a_team_of_an_earlier_release_goes_on_as_it_was_and_starts_nothing() {
    for build in ["v0.8.5", "dev"] {
        let mut d = Daemon::with_weave(TEAM_MD);
        left_by(build, "settled", &d.root);
        let team = d.root.join(".fab7/weaves/panes");
        let (team_md, kept) =
            (team.join("team.md"), d.root.join(".fab7/weft/weave/panes/state.json"));
        let opted = std::fs::read_to_string(&team_md).unwrap().replace(
            "starts_work: true\n",
            "starts_work: true\nauto_eval: true\nauto_coach: true\n",
        );
        std::fs::write(&team_md, &opted).unwrap();
        std::fs::write(team.join("agents/coach.md"), COACH_MD).unwrap();
        // Beside its own open run: one waiting for a review, one sealed, a
        // change waiting for Save, and a round due for that Seal.
        let mut state = state_of(&kept);
        let own = state["items"].as_object().unwrap().values().next().unwrap().clone();
        for old in ["ready", "sealed"] {
            let mut item = own.clone();
            (item["state"], item["ready_at"]) = (old.into(), json!(2));
            state["items"][old] = item;
        }
        let proposal = json!({"id": "panes/c-1", "kind": "proposal", "line": "one line",
                              "files": [".fab7/weaves/panes/agents/helper.md"], "at": 3});
        state["cards"] = json!([proposal]);
        state["coach"]["due"] = false.into();
        std::fs::write(&kept, state.to_string()).unwrap();
        let ledger = d.root.join(".fab7/rf/ledger.jsonl");
        let (before, was) = (std::fs::read(&ledger).unwrap(), work(&state));

        let path = d.root.display().to_string();
        d.call(Call::Open { path, rows: 24, cols: 80, raw: false }).unwrap();
        let folder = d.folder();
        let started = d.verb(WeaveVerb::Start { folder, name: "panes".into() }).unwrap();
        let lead = started["lead"].as_u64().unwrap() as u32;
        let typed = d.dir.path().join(format!("typed-{lead}"));
        d.wait_for("its playbook", |_| {
            let text = std::fs::read_to_string(&typed).unwrap_or_default();
            text.contains("then wait for what wakes you.")
        });
        d.signal(d.hook(lead, "lead-1", "turn_ended"));
        let later = Instant::now() + Duration::from_millis(2000);
        d.wait_for("a while", |_| Instant::now() > later);

        let state = state_of(&kept);
        assert_eq!(work(&state), was, "{build}: its work stands as it did");
        assert_eq!(state["cards"], json!([proposal]), "{build}: its change still waits");
        assert_eq!((&state["staged"], &state["queued"]), (&json!([]), &json!([])), "{build}");
        assert!(std::fs::read(&ledger).unwrap() == before, "{build}: no Eval, no Seal");
        assert_eq!(std::fs::read_to_string(&team_md).unwrap(), opted, "{build}");

        d.call(act("weave.drop_proposal", &"panes/c-1".into(), None)).unwrap();
        assert_eq!(state_of(&kept)["cards"], json!([]), "{build}: the person lets it go");
        let later = Instant::now() + Duration::from_millis(1500);
        d.wait_for("a while", |_| Instant::now() > later);
        let coach = &state_of(&kept)["coach"];
        assert_eq!(coach["pane"], Value::Null, "{build}: a Seal starts no round: {coach}");
    }
}

/// What `file` holds, or nothing.
fn bytes(file: &Path) -> Vec<u8> {
    std::fs::read(file).unwrap_or_default()
}

/// Left while a team was at work, with its helper's report waiting in the
/// lead's mail: opened, nothing starts and nothing is recorded. The post-release native
/// step keeps its subagent. Started by the person, the new lead is told the
/// waiting report once, after its first turn.
#[test]
fn a_team_left_at_work_starts_nothing_and_its_waiting_report_is_told_once() {
    for build in ["v0.8.5", "dev"] {
        let mut d = Daemon::with_weave(TEAM_MD);
        left_by(build, "active", &d.root);
        let kept = d.root.join(".fab7/weft/weave");
        let ledger = d.root.join(".fab7/rf/ledger.jsonl");
        let files = || {
            ["active/state.json", "active/mail.jsonl", "native/state.json"]
                .map(|f| bytes(&kept.join(f)))
                .to_vec()
        };
        let (was, old_ledger) = (files(), bytes(&ledger));
        let waiting = state_of(&kept.join("active/state.json"))["unread"][0]["id"].clone();
        assert!(waiting.is_string(), "{build}: a report waits");
        let child = |state: &Value| {
            let items = state["items"].as_object().unwrap().values();
            items.flat_map(|i| i["steps"].as_array().unwrap().clone()).next().unwrap()["child"]
                .clone()
        };
        let left_child = child(&state_of(&kept.join("native/state.json")));
        assert_eq!(left_child.is_string(), build == "dev", "{build}: {left_child}");

        let path = d.root.display().to_string();
        let opened = d.call(Call::Open { path, rows: 24, cols: 80, raw: false }).unwrap();
        let later = Instant::now() + Duration::from_millis(1500);
        d.wait_for("a while", |_| Instant::now() > later);
        let weaves = opened["weaves"].as_array().unwrap();
        let of = |name: &str| weaves.iter().find(|w| w["weave"] == name).unwrap().clone();
        assert_eq!(of("active")["running"], false, "{build}: shown stopped");
        let steps = &of("active")["work"][0]["assigned"];
        assert_eq!(steps[0]["said"], "An early report.", "{build}: its report shows");
        assert_eq!(child(&of("native")), left_child, "{build}: its subagent");
        let started = std::fs::read_dir(d.dir.path()).unwrap().flatten();
        let pids = started.filter(|e| e.file_name().to_string_lossy().starts_with("pid-"));
        assert_eq!(pids.count(), 0, "{build}: no agent started");
        assert_eq!(files(), was, "{build}: its team as it was left");
        assert!(bytes(&ledger) == old_ledger, "{build}: nothing recorded");

        let folder = d.folder();
        let started = d.verb(WeaveVerb::Start { folder, name: "active".into() }).unwrap();
        let lead = started["lead"].as_u64().unwrap() as u32;
        let typed = d.dir.path().join(format!("typed-{lead}"));
        let told = |typed: &Path| {
            std::fs::read_to_string(typed).unwrap_or_default().matches("- helper finished").count()
        };
        d.wait_for("its playbook", |_| {
            let text = std::fs::read_to_string(&typed).unwrap_or_default();
            text.contains("then wait for what wakes you.")
        });
        assert_eq!(told(&typed), 0, "{build}: not while its first turn goes on");
        d.signal(d.hook(lead, "lead-1", "turn_ended"));
        d.wait_for("the waiting report", |_| told(&typed) > 0);
        let later = Instant::now() + Duration::from_millis(2000);
        d.wait_for("a while", |_| Instant::now() > later);
        assert_eq!(told(&typed), 1, "{build}: told once");
        // Its harness names the batch it took: nothing waits unread.
        let unread = &state_of(&kept.join("active/state.json"))["unread"];
        assert_eq!(unread, &json!([]), "{build}: handed over and received");
        let mail = std::fs::read_to_string(kept.join("active/mail.jsonl")).unwrap();
        let mut rows = mail.lines().map(|l| serde_json::from_str::<Value>(l).unwrap());
        let last = rows.rfind(|m| m["id"] == waiting).unwrap();
        assert_eq!(last["state"], "received", "{build}: {mail}");
        assert!(bytes(&ledger).starts_with(&old_ledger), "{build}: the old records stand");
    }
}
