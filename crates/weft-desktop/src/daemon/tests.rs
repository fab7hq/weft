//! A project's connection to a daemon.

use super::*;

fn job(id: &str, kind: &str, work: &str, age_ms: u64) -> Job {
    serde_json::from_value(serde_json::json!({
        "id": id, "kind": kind, "on": {"work": work}, "age_ms": age_ms,
        "steps": [{"key": "step.reading_change", "state": "now", "ms": 1000,
                   "done": 38, "total": 103, "unit": "files"}],
    }))
    .unwrap()
}

/// Opening a project, the daemon names the jobs that run: they show at
/// once, timed from their age, and each keeps its time as it moves.
#[test]
fn the_jobs_come_with_the_project_and_keep_their_time() {
    let mut c = ProjectClient::disconnected("/work/weft", "weft");
    c.take_opened(&serde_json::json!({"jobs": [job("job_1", "eval_open", "ask_1", 18_000)]}));
    let first = c.jobs[0].since;
    assert!(first.elapsed() >= Duration::from_secs(18), "begun 18 s ago");
    assert!(c.opens_eval(Some("ask_1")));
    c.take(Line::Event(Event::Progress { job: job("job_1", "eval_open", "ask_1", 19_000) }));
    c.take(Line::Event(Event::Progress { job: job("job_2", "seal", "ask_3", 500) }));
    assert_eq!(c.jobs.len(), 2);
    assert_eq!(c.jobs[0].since, first, "the same job keeps its time");
    // Ended well: it goes.
    let mut done = job("job_1", "eval_open", "ask_1", 20_000);
    done.end = Some(weft_proto::JobEnd { ok: true, why: None });
    c.take(Line::Event(Event::Progress { job: done }));
    assert!(!c.opens_eval(Some("ask_1")));
    assert!(c.jobs_failed.is_empty());
}

/// A job that failed stays, said once in the bar when no wait here
/// asked for it, until one on the same thing begins or the person acts.
#[test]
fn a_failed_job_stays_and_is_said_once() {
    let mut c = ProjectClient::disconnected("/work/weft", "weft");
    let mut failed = job("job_1", "eval_open", "ask_1", 3_000);
    failed.end = Some(weft_proto::JobEnd { ok: false, why: Some("git exited 128".into()) });
    c.take_opened(&serde_json::json!({"jobs": [failed]}));
    let said = weft_core::words::fill("wait.could_not_open_eval", &[("why", "git exited 128")]);
    assert_eq!(c.jobs_failed, vec![said]);
    c.take(Line::Event(Event::Progress { job: failed }));
    assert_eq!(c.jobs_failed.len(), 1, "said once");
    assert!(c.job_failed(|j| j.kind == "eval_open").is_some());
    assert!(!c.opens_eval(Some("ask_1")), "it no longer runs");
    // Opened again: the new job takes the failed one's place.
    c.take(Line::Event(Event::Progress { job: job("job_2", "eval_open", "ask_1", 400) }));
    assert!(c.job_failed(|j| j.kind == "eval_open").is_none());
    assert_eq!(c.jobs.len(), 1);
    // Acted on: forgotten.
    let mut again = job("job_2", "eval_open", "ask_1", 900);
    again.end = Some(weft_proto::JobEnd { ok: false, why: Some("no".into()) });
    c.take(Line::Event(Event::Progress { job: again }));
    c.forget_failed(|j| j.on.work.as_deref() == Some("ask_1"));
    assert!(c.jobs.is_empty());
}

/// An Eval dialog's payload says what it will read; it types nothing.
#[test]
fn an_eval_dialogs_payload_says_what_it_reads_and_types_nothing() {
    let staged = |payload: &[u8]| Staged {
        id: "p1".into(),
        pane: 0,
        what: String::new(),
        why: String::new(),
        payload: payload.to_vec(),
        go: None,
    };
    let eval = staged(br#"{"reads": {"commits": 3, "files": 14}}"#);
    assert_eq!(eval.data().unwrap()["reads"]["files"], 14);
    assert!(eval.typed().is_empty());
    let prompt = staged(b"{ not json, a prompt");
    assert!(prompt.data().is_none());
    assert_eq!(prompt.typed(), b"{ not json, a prompt");
}

/// A dialog the daemon says again, under the same id, takes the place of
/// the one it was: it is never shown twice.
#[test]
fn a_dialog_said_again_replaces_the_one_with_its_id() {
    let pending = |id: &str, files: u64| {
        Line::Event(Event::Pending {
            id: id.into(),
            pane: u32::MAX,
            what: "Eval this work?".into(),
            why: String::new(),
            payload: serde_json::to_vec(&serde_json::json!({"reads": {"files": files}})).unwrap(),
            go: None,
        })
    };
    let mut c = ProjectClient::disconnected("/work/weft", "weft");
    c.take(pending("p1", 14_181));
    c.take(pending("p2", 3));
    c.take(pending("p1", 13_852));
    let ids: Vec<&str> = c.waiting.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(ids, ["p1", "p2"], "once each, in its place");
    assert_eq!(c.waiting[0].data().unwrap()["reads"]["files"], 13_852, "as said again");
    // Said again as a project opens: the same.
    let again = weft_proto::pending_json("p2", u32::MAX, "Eval", "", b"x", None);
    c.take_opened(&serde_json::json!({ "pendings": [again] }));
    assert_eq!(c.waiting.len(), 2);
    assert_eq!(c.waiting[1].payload, b"x");
}

/// A line is asked for once while it is written, and one refused says why
/// until another is asked for.
#[test]
fn a_line_refused_says_why() {
    let mut c = ProjectClient::disconnected("/work/weft", "weft");
    c.owed.insert(
        7,
        Owed {
            then: Then::SkipAdd { file: ".gitignore".into(), line: "/a/".into() },
            since: Instant::now(),
            act: None,
        },
    );
    assert!(c.skip_add(".gitignore", "/a/").unwrap().is_none(), "once while it is written");
    c.take(Line::Error { id: 7, code: "refused".into(), message: "read-only".into() });
    assert_eq!(c.skip_refused.as_deref(), Some("RingFrame said no"));
}

/// A `weft` this app starts is waited for once it ends, so none lingers
/// as a zombie: one that found a daemon already listening ends at once.
#[test]
fn a_weft_this_app_started_is_reaped_when_it_ends() {
    let child = std::process::Command::new("/bin/sh").args(["-c", "exit 0"]).spawn().unwrap();
    let pid = child.id().to_string();
    reaped(child);
    let gone = || {
        !std::process::Command::new("/bin/kill")
            .args(["-0", &pid])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while !gone() {
        assert!(std::time::Instant::now() < until, "{pid} is still there, unreaped");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_newer_weft_is_the_installed_one_of_another_version() {
    let home = std::env::temp_dir().join(format!("weft-newer-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let bin = home.join(".local/bin");
    std::fs::create_dir_all(&bin).unwrap();
    assert_eq!(newer_weft(&home), None, "nothing installed");
    let link = bin.join("weft");
    for (version, newer) in [(env!("CARGO_PKG_VERSION"), false), ("99.0.0", true)] {
        let folder = home.join(".fab7/weft/versions").join(version);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("weft"), "").unwrap();
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(folder.join("weft"), &link).unwrap();
        assert_eq!(newer_weft(&home), newer.then(|| link.clone()), "{version}");
    }
    let _ = std::fs::remove_dir_all(&home);
}
