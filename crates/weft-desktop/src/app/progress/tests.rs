//! Every wait shows its progress: the machine's jobs, taken from its
//! `progress` events and from a project's opening, show their steps, their
//! count and how far along they are, on the wait each belongs to.

use std::time::{Duration, Instant};

use serde_json::json;
use weft_core::onboarding::{Row as SetupRow, State as SetupState, View as SetupView};
use weft_core::turns::Turn;
use weft_proto::{Call, Event, Job};

use super::tests::{answer_view, pumped, start, wired_app};
use super::waiting_tests::{act_call, call_of, fails_until_acted, weft, working_bar};
use super::*;
use crate::action::{BarAct, SheetAct, TreeAct};

/// A job as the daemon sends it.
fn job(v: serde_json::Value) -> Job {
    serde_json::from_value(v).expect("a job")
}

fn step(key: &str, state: &str) -> serde_json::Value {
    json!({"key": key, "state": state})
}

/// A Seal under way: reading the change, 38 of 103 files, 9 new.
fn sealing(call: Option<u64>, work: &str) -> Job {
    let mut reading = step("step.reading_change", "now");
    reading["ms"] = json!(18_000);
    reading["done"] = json!(38);
    reading["total"] = json!(103);
    reading["unit"] = json!("files");
    reading["args"] = json!({"new": "9"});
    job(json!({
        "id": "job_1", "kind": "seal", "on": {"work": work}, "call": call,
        "steps": [reading, step("step.writing_decision", "next"), step("step.noting_git", "next")],
        "share": 0.2, "age_ms": 18_000,
    }))
}

/// A yes's job, by the call that began it: the bar lists its steps, the one
/// under way with its count, and fills by the share done.
#[test]
fn a_yes_shows_the_steps_of_the_job_its_call_began() {
    let (_tmp, mut app, mut wire) = wired_app();
    super::seal_tests::no_questions(&mut app, &mut wire);
    app.dispatch(BarAct::ConfirmSeal {
        project: weft(),
        eval: "evl_3".into(),
        disposition: "accepted".into(),
        reason: None,
    });
    let id = act_call(&mut wire, "seal");
    // Before its job comes: no steps.
    let bar = app.render().find_layer("working bar").unwrap().clone();
    assert!(bar.find_layer("steps").is_none());

    // Another call's job is not this wait's.
    let other = job(json!({"id": "job_9", "kind": "send", "on": {"pane": 4}, "call": id + 99,
                           "steps": [step("step.typing_prompt", "now")], "age_ms": 500}));
    wire.event(Event::Progress { job: other });
    pumped(&mut app, |a| !a.clients[0].jobs.is_empty());
    assert!(app.working().unwrap().progress.is_none(), "not this wait's job");

    // Its own, by its call, though it names another work.
    wire.event(Event::Progress { job: sealing(Some(id), "ask_9") });
    pumped(&mut app, |a| a.working().is_some_and(|w| w.progress.is_some()));
    assert_eq!(app.working().unwrap().progress.unwrap().job.id, "job_1");
    let bar = app.render().find_layer("working bar").unwrap().clone();
    let now = bar.find_layer("step now").expect("the step under way").all_text();
    for said in ["Reading the change", "38 of 103 files", "· 9 of them new", "0:18"] {
        assert!(now.contains(said), "{said} in {now}");
    }
    let next = bar
        .find_layer("steps")
        .unwrap()
        .children
        .iter()
        .filter(|c| c.layer_name.as_deref() == Some("step next"));
    assert_eq!(next.count(), 2);
    let filled = bar.find_layer("filled").expect("the bar fills by the share done");
    assert!(filled.attrs.contains(&("data-share".into(), "0.20".into())), "{:?}", filled.attrs);
    assert!(bar.find_layer("moving bar").is_none());

    // It moves on: the step read is ticked, with its time.
    let mut moved = sealing(Some(id), "ask_9");
    moved.steps[0].state = weft_proto::StepState::Done;
    moved.steps[1].state = weft_proto::StepState::Now;
    wire.event(Event::Progress { job: moved });
    pumped(&mut app, |a| {
        a.render().find_layer("working bar").and_then(|b| b.find_layer("step done")).is_some()
    });
    let bar = app.render().find_layer("working bar").unwrap().clone();
    let done = bar.find_layer("step done").unwrap().all_text();
    assert!(done.contains("✓") && done.contains("Reading the change") && done.contains("0:18"));
    assert!(!done.contains("38 of 103"), "a count shows only while it counts: {done}");
    assert!(bar.find_layer("step now").unwrap().all_text().contains("Writing your decision"));
}

/// Sealing: its steps with their times, the files read counted.
#[test]
fn a_seal_lists_its_steps_with_their_times_and_its_count() {
    let (_tmp, mut app, mut wire) = wired_app();
    super::seal_tests::no_questions(&mut app, &mut wire);
    app.dispatch(BarAct::ConfirmSeal {
        project: weft(),
        eval: "evl_3".into(),
        disposition: "accepted".into(),
        reason: None,
    });
    let id = act_call(&mut wire, "seal");
    let mut checking = step("step.checking_work", "done");
    checking["ms"] = json!(2_000);
    let mut reading = step("step.reading_files_now", "now");
    reading["ms"] = json!(7_000);
    reading["done"] = json!(8_412);
    reading["total"] = json!(15_902);
    reading["unit"] = json!("files");
    wire.event(Event::Progress {
        job: job(json!({
            "id": "job_2", "kind": "seal", "on": {"work": "ask_3"}, "call": id,
            "steps": [checking, reading, step("step.writing_decision", "next"),
                      step("step.noting_git", "next")],
            "share": 0.53, "age_ms": 9_000,
        })),
    });
    pumped(&mut app, |a| a.working().is_some_and(|w| w.progress.is_some()));
    let bar = app.render().find_layer("working bar").unwrap().clone();
    let text = bar.all_text();
    assert!(text.contains(words::word("wait.sealing")), "{text}");
    assert!(text.contains("health endpoint · accepted"), "{text}");
    let done = bar.find_layer("step done").unwrap().all_text();
    assert!(done.contains("Checking the work and its Eval") && done.contains("0:02"), "{done}");
    let now = bar.find_layer("step now").unwrap().all_text();
    assert!(now.contains("8,412 of 15,902 files"), "{now}");
    assert!(bar.find_layer("step next").unwrap().all_text().contains("Writing your decision"));
    let row = app.render().find_layer("row unit health endpoint").unwrap().all_text();
    assert!(row.contains(words::word("wait.row_sealing")), "{row}");
}

/// A job on a work, from anywhere, says so on the work's row until it ends.
#[test]
fn a_jobs_work_says_so_on_its_row() {
    let (_tmp, mut app, mut wire) = wired_app();
    let sealing = |end: Option<serde_json::Value>| {
        job(json!({"id": "job_5", "kind": "seal", "on": {"work": "ask_3"},
                   "steps": [step("step.checking_work", "now")], "age_ms": 600, "end": end}))
    };
    wire.event(Event::Progress { job: sealing(None) });
    pumped(&mut app, |a| !a.clients[0].jobs.is_empty());
    let row = app.render().find_layer("row unit health endpoint").unwrap().all_text();
    assert!(row.contains(words::word("wait.row_sealing")), "{row}");
    let other = app.render().find_layer("row unit fix login").unwrap().all_text();
    assert!(!other.contains(words::word("wait.row_sealing")), "{other}");
    wire.event(Event::Progress { job: sealing(Some(json!({"ok": true}))) });
    pumped(&mut app, |a| a.clients[0].jobs.is_empty());
    let row = app.render().find_layer("row unit health endpoint").unwrap().all_text();
    assert!(!row.contains(words::word("wait.row_sealing")), "{row}");
}

/// An open that failed, begun elsewhere, says why in amber until the
/// person acts.
#[test]
fn a_failed_job_says_why_until_the_person_acts() {
    let (_tmp, mut app, mut wire) = wired_app();
    let mut failed = sealing(None, "session:s1");
    failed.kind = "eval_open".into();
    failed.end = Some(weft_proto::JobEnd { ok: false, why: Some("git exited 128".into()) });
    wire.event(Event::Progress { job: failed });
    fails_until_acted(&mut app, "RingFrame could not open the Eval: git exited 128");
    assert!(app.clients[0].job_failed(|j| j.kind == "eval_open").is_some(), "kept");
}

/// The jobs a project's opening carries restore what runs and what failed.
#[test]
fn the_jobs_a_project_opens_with_restore_its_waits() {
    let (_tmp, mut app, _wire) = wired_app();
    let mut failed = job(json!({"id": "job_7", "kind": "seal", "on": {"work": "ask_1"},
                                "steps": [], "age_ms": 4_000}));
    failed.end = Some(weft_proto::JobEnd { ok: false, why: Some("the record moved".into()) });
    let c = &app.clients[0];
    let mut opening = sealing(None, "session:s1");
    opening.kind = "eval_open".into();
    let open = json!({"units": c.units, "work": c.work, "jobs": [opening, failed]});
    app.clients[0].take_opened(&open);
    app.pump();
    assert_eq!(app.failed.as_deref(), Some("the record moved"));
    let c = &app.clients[0];
    assert!(c.opens_eval(Some("session:s1")) && !c.opens_eval(Some("session:s2")));
    assert!(c.jobs[0].since <= Instant::now() - Duration::from_secs(18), "timed by its age");
    assert!(working_bar(&app).is_none(), "said on its session's own line");
    assert!(app.tick(Instant::now() + Duration::from_secs(2)), "redrawn each second while it runs");
}

/// The readers: each step with its time, how many reads are in, and
/// how long the reader has read.
#[test]
fn the_eval_view_shows_its_readers_steps_counted() {
    use weft_core::eval_view::{EvalView, Sources};
    let (_tmp, mut app, mut wire) = wired_app();
    let brief = json!({"asks": [{"ask_id": "a", "title": "fix login"}]});
    let planned = ["evl_3~rd1".to_string()];
    let running = EvalView::build(Sources {
        eval_id: "evl_3",
        changes: &json!({}),
        evidence: &json!({}),
        brief: &brief,
        record: None,
        outputs: &[],
        planned: &planned,
        done: &[],
        checks_running: &[],
    });
    let mut judge = PaneView::new(9, "claude".into(), "claude".into());
    (judge.judge, judge.turn) = (Some("evl_3".into()), Some(Turn::Working));
    app.clients[0].panes.push(judge);
    let mut asked = step("eval_view.step.asked", "done");
    asked["ms"] = json!(6_000);
    let mut reading = step("eval_view.step.reading", "now");
    reading["ms"] = json!(271_000);
    reading["done"] = json!(3);
    reading["total"] = json!(7);
    reading["unit"] = json!("reads");
    wire.event(Event::Progress {
        job: job(json!({
            "id": "job_3", "kind": "readers", "on": {"eval": "evl_3", "work": "ask_1"},
            "steps": [asked, reading, step("eval_view.step.again_next", "next"),
                      step("eval_view.step.questions_next", "next")],
            "age_ms": 252_000,
        })),
    });
    pumped(&mut app, |a| !a.clients[0].jobs.is_empty());
    app.dispatch(SheetAct::EvalView { project: weft(), eval: "evl_3".into() });
    answer_view(&mut app, &mut wire, &running);
    let progress = app.render().find_layer("eval progress").expect("it runs").clone();
    let done = progress.find_layer("step done").unwrap().all_text();
    assert!(done.contains("What you asked") && done.contains("0:06"), "{done}");
    let now = progress.find_layer("step now").unwrap().all_text();
    assert!(now.contains("Reading the change, all of it at once"), "{now}");
    assert!(now.contains("4:31") && now.contains("3 of 7 read"), "{now}");
    let next = progress.find_layer("step next").unwrap().all_text();
    assert!(next.contains("Reading again where unsure, if needed"), "{next}");
    let judge = progress.find_layer("judge 9").unwrap().all_text();
    assert!(judge.starts_with("claude is reading · 4:12"), "{judge}");
}

fn setup_row(name: &str, title: &str, state: SetupState) -> SetupRow {
    SetupRow { name: name.into(), title: title.into(), program: name.into(), state, version: None }
}

/// An agent app's failed update says why under its row while the app is not
/// ready, and nothing once it reads ready.
#[test]
fn a_failed_update_is_said_until_its_app_reads_ready() {
    let (_tmp, mut app, mut wire) = wired_app();
    let view = |state| SetupView {
        rows: vec![setup_row("antigravity", "Antigravity", state)],
        ..Default::default()
    };
    app.clients[0].setup = Some(view(SetupState::NotSetUp));
    app.active_sheet = Some(ActiveSheet::Settings { tab: crate::action::SettingsTab::Apps });
    wire.event(Event::Progress {
        job: job(json!({"id": "job_a", "kind": "update", "on": {"harness": "antigravity"},
                        "steps": [], "age_ms": 1, "end": {"ok": false, "why": "directory not empty"}})),
    });
    pumped(&mut app, |a| a.clients[0].jobs.len() == 1);
    let row =
        |app: &mut WeftDesktopApp| app.render().find_layer("job failed").map(|e| e.all_text());
    assert!(
        row(&mut app).is_some_and(|t| t.contains("directory not empty")),
        "said while not set up"
    );
    app.clients[0].setup = Some(view(SetupState::Ready { version: None }));
    assert_eq!(row(&mut app), None, "ready: nothing failed to say");
}

/// Updates: RingFrame's steps on one line, Sense's MB counted; Agent apps:
/// a harness's step of three; a failed update says why until run again.
#[test]
fn updates_show_each_updates_steps_and_count() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.clients[0].setup = Some(SetupView {
        weft: "0.8.0".into(),
        weft_latest: Some("0.8.0".into()),
        configuration: "local → 0.8.0".into(),
        configuration_behind: true,
        latest: Some("0.8.0".into()),
        sense: "0.1.3 → 0.1.4".into(),
        sense_latest: Some("0.1.4".into()),
        sense_behind: true,
        rows: vec![setup_row(
            "claude",
            "Claude Code",
            SetupState::Running("claude plugin install rf@fab7".into()),
        )],
        ..Default::default()
    });
    app.active_sheet = Some(ActiveSheet::Updates);
    let mut found = step("step.finding_release", "done");
    found["ms"] = json!(3_000);
    wire.event(Event::Progress {
        job: job(json!({"id": "job_r", "kind": "update", "on": {"harness": "ringframe"},
                        "steps": [found, step("step.downloading", "now"),
                                  step("step.installing", "next")],
                        "share": 0.45, "age_ms": 12_000})),
    });
    let mut downloading = step("step.downloading", "now");
    downloading["ms"] = json!(21_000);
    downloading["done"] = json!(41_000_000);
    downloading["total"] = json!(94_000_000);
    downloading["unit"] = json!("bytes");
    wire.event(Event::Progress {
        job: job(json!({"id": "job_s", "kind": "update", "on": {"harness": "sense"},
                        "steps": [downloading], "share": 0.44, "age_ms": 21_000})),
    });
    let mut running = step("step.running", "now");
    running["ms"] = json!(5_000);
    running["args"] = json!({"command": "claude plugin install rf@fab7"});
    wire.event(Event::Progress {
        job: job(json!({"id": "job_c", "kind": "update", "on": {"harness": "claude"},
                        "steps": [step("step.finding_release", "done"), running,
                                  step("step.installing", "next")],
                        "age_ms": 9_000})),
    });
    pumped(&mut app, |a| a.clients[0].jobs.len() == 3);
    let sheet = app.render().find_layer("sheet Updates").unwrap().clone();
    let rf = sheet.find_layer("update row RingFrame").unwrap();
    assert!(rf.all_text().contains(words::word("wait.updating")), "{}", rf.all_text());
    assert!(rf.find_layer("btn Update RingFrame").is_none(), "no button while it runs");
    assert!(rf.find_layer("filled").is_some());
    let steps = rf.find_layer("steps").unwrap();
    assert!(steps.find_layer("step done").unwrap().all_text().contains("Finding the newest"));
    assert!(steps.find_layer("step now").unwrap().all_text().contains("Downloading"));
    assert!(steps.find_layer("step next").unwrap().all_text().contains("Installing"));
    assert_eq!(rf.find_layer("working time").unwrap().all_text(), "0:12");
    let sense = sheet.find_layer("update row Sense").unwrap();
    let said = sense.all_text();
    assert!(said.contains("Downloading") && said.contains("41 of 94 MB"), "{said}");
    assert_eq!(sense.find_layer("working time").unwrap().all_text(), "0:21", "its step's own");
    assert!(sheet.find_layer("update row Claude Code").is_none(), "a harness is Agent apps'");
    app.active_sheet = Some(ActiveSheet::Settings { tab: crate::action::SettingsTab::Apps });
    let apps = app.render();
    let claude = apps.find_layer("harness Claude Code").unwrap().all_text();
    app.active_sheet = Some(ActiveSheet::Updates);
    assert!(claude.contains("step 2 of 3"), "{claude}");
    assert!(claude.contains("running: claude plugin install rf@fab7"), "{claude}");
    assert!(claude.contains("0:05"), "{claude}");
    assert!(app.updating().is_some(), "an update runs, as the machine says");

    // RingFrame's update failed: why, under its row, until it runs again.
    let failed = job(json!({"id": "job_r", "kind": "update", "on": {"harness": "ringframe"},
                            "steps": [], "age_ms": 30_000,
                            "end": {"ok": false, "why": "the release could not be read"}}));
    for id in ["job_s", "job_c"] {
        wire.event(Event::Progress {
            job: job(json!({"id": id, "kind": "update", "steps": [], "age_ms": 1,
                            "end": {"ok": true}})),
        });
    }
    wire.event(Event::Progress { job: failed });
    pumped(&mut app, |a| a.clients[0].jobs.len() == 1 && a.updating().is_none());
    assert!(app.failed.is_none(), "said in its row, not the bar");
    let sheet = app.render().find_layer("sheet Updates").unwrap().clone();
    let why = sheet.find_layer("job failed").expect("why").all_text();
    assert!(why.contains("the release could not be read"), "{why}");
    app.dispatch(SheetAct::SetupRun("ringframe".into()));
    call_of(&mut wire, |c| matches!(c, Call::Setup { .. }));
    assert!(app.clients[0].jobs.is_empty(), "run again");
}

/// A Seal's receipt check: its files counted and a small bar.
#[test]
fn a_receipt_check_counts_its_files() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.clients[0].work.record.seals = vec![weft_core::work::Seal {
        id: "sel_4".into(),
        n: 4,
        at: String::new(),
        disposition: "accepted".into(),
        by: "you".into(),
        eval: Some("evl_2".into()),
        reason: None,
    }];
    app.dispatch(TreeAct::SelectSeal { project: weft(), seal: "sel_4".into() });
    call_of(&mut wire, |c| matches!(c, Call::Read { what, .. } if what == "seal"));
    let mut reading = step("step.reading_files_now", "now");
    reading["done"] = json!(8_412);
    reading["total"] = json!(15_902);
    reading["unit"] = json!("files");
    wire.event(Event::Progress {
        job: job(json!({"id": "job_k", "kind": "seal_check", "on": {"seal": "sel_4"},
                        "steps": [reading], "share": 0.53, "age_ms": 2_000})),
    });
    pumped(&mut app, |a| !a.clients[0].jobs.is_empty());
    let line = app.render().find_layer("receipt checking").expect("checking").clone();
    let text = line.all_text();
    assert!(text.contains(words::word("wait.checking_receipt")), "{text}");
    assert!(text.contains("8,412 of 15,902 files"), "{text}");
    assert!(line.find_layer("receipt progress").is_some());
}

/// Remote turning on: its steps with their times, and the note of
/// the one that can take a while.
#[test]
fn remote_turning_on_lists_its_steps() {
    let (_tmp, mut app, mut wire) = wired_app();
    app.dispatch(crate::action::WindowAct::OpenRemote);
    app.dispatch(SheetAct::RemoteOn);
    call_of(&mut wire, |c| matches!(c, Call::Remote { .. }));
    let done = |key: &str, ms: u64| json!({"key": key, "state": "done", "ms": ms});
    let mut waiting = step("step.waiting_address", "now");
    waiting["ms"] = json!(41_000);
    wire.event(Event::Progress {
        job: job(json!({"id": "job_m", "kind": "remote",
                        "steps": [done("step.starting_remote", 2_000),
                                  done("step.signing_in", 31_000),
                                  done("step.starting_tunnel", 4_000), waiting],
                        "share": 0.75, "age_ms": 78_000})),
    });
    pumped(&mut app, |a| !a.clients[0].jobs.is_empty());
    let sheet = app.render().find_layer("sheet Remote").unwrap().clone();
    let on = sheet.find_layer("remote turning on").expect("turning on").clone();
    let text = on.all_text();
    assert!(text.contains(words::word("wait.turning_on_remote")), "{text}");
    assert!(text.contains("Starting Weft's remote 0:02"), "{text}");
    let now = on.find_layer("step now").unwrap().all_text();
    assert!(now.contains("Waiting until the address answers"), "{now}");
    assert!(now.contains(words::word("step.waiting_address_note")), "{now}");
    assert_eq!(on.find_layer("working time").unwrap().all_text(), "1:18");
    assert!(sheet.find_layer("remote asked").is_none(), "its steps say it");

    let failed = job(json!({"id": "job_m", "kind": "remote", "steps": [], "age_ms": 80_000,
                            "end": {"ok": false, "why": "the tunnel did not answer"}}));
    wire.event(Event::Progress { job: failed });
    pumped(&mut app, |a| a.clients[0].job_failed(|_| true).is_some());
    let why = app.render().find_layer("remote failed").expect("why").all_text();
    assert!(why.contains("the tunnel did not answer"), "{why}");
}

/// A send's job breathes on its agent's tab.
#[test]
fn a_send_breathes_on_its_agents_tab() {
    let (_tmp, mut app, mut wire) = wired_app();
    let pane = start(&mut app, &mut wire, "claude");
    let tab = |app: &WeftDesktopApp| {
        app.render().find_layer("tab strip").unwrap().find_layer("tab working").is_some()
    };
    assert!(!tab(&app));
    wire.event(Event::Progress {
        job: job(json!({"id": "job_t", "kind": "send", "on": {"pane": pane},
                        "steps": [step("step.typing_prompt", "now")], "age_ms": 500})),
    });
    pumped(&mut app, |a| !a.clients[0].jobs.is_empty());
    assert!(tab(&app));
}

/// A folder with no Git being prepared: two steps done, `.gitignore` under
/// way.
fn preparing(end: Option<serde_json::Value>) -> Job {
    job(json!({
        "id": "job_p", "kind": "prepare", "on": {},
        "steps": [step("step.prep_checking", "done"), step("step.prep_git", "done"),
                  step("step.prep_ignore", "now"), step("step.prep_commit", "next"),
                  step("step.prep_ringframe", "next")],
        "share": 0.4, "age_ms": 3_000, "end": end,
    }))
}

/// While its folder is prepared, the bar shows the project being prepared
/// with its steps, and the tree says so in the checklist's place.
#[test]
fn a_folder_being_prepared_shows_its_steps_and_the_tree_says_so() {
    let (_tmp, mut app, mut wire) = wired_app();
    let needs = weft_core::workspace::Needs::refused(Some("workspace.no_git"));
    wire.event(Event::Workspace { setup: Some(needs), gap: None });
    pumped(&mut app, |a| a.clients[0].needs.is_some());
    assert!(app.render().find_layer("setup checklist").is_some(), "not set up");

    wire.event(Event::Progress { job: preparing(None) });
    pumped(&mut app, |a| a.clients[0].preparing().is_some());
    let name = app.clients[0].name.clone();
    let bar = working_bar(&app).expect("the bar works while it prepares");
    assert!(bar.contains(&words::fill("prepare.title", &[("project", &name)])), "{bar}");
    assert!(bar.contains(words::word("prepare.for")), "{bar}");
    for key in ["step.prep_checking", "step.prep_git", "step.prep_ignore", "step.prep_commit"] {
        assert!(bar.contains(words::word(key)), "{key}: {bar}");
    }
    let shown = app.render().find_layer("working bar").unwrap().clone();
    assert!(shown.find_layer("step now").unwrap().all_text().contains(".gitignore"));
    assert!(shown.find_layer("filled bar").is_some(), "filled by the share done");

    let tree = app.render();
    let line = tree.find_layer("preparing").expect("the tree says it prepares").all_text();
    assert_eq!(line, words::word("tree.preparing"));
    assert!(tree.find_layer("setup checklist").is_none(), "in the checklist's place");
    assert!(app.tick(Instant::now() + Duration::from_secs(2)), "redrawn each second");
}

/// A preparing that failed says why in amber, and the checklist shows again.
#[test]
fn a_failed_preparing_says_why_and_the_checklist_comes_back() {
    let (_tmp, mut app, mut wire) = wired_app();
    let needs = weft_core::workspace::Needs::refused(Some("workspace.no_commit"));
    wire.event(Event::Workspace { setup: Some(needs), gap: None });
    wire.event(Event::Progress { job: preparing(None) });
    pumped(&mut app, |a| a.clients[0].preparing().is_some());
    assert!(app.render().find_layer("setup checklist").is_none());

    let why = words::word("why.git_identity");
    wire.event(Event::Progress { job: preparing(Some(json!({"ok": false, "why": why}))) });
    wire.event(Event::Workspace { setup: Some(needs), gap: None });
    fails_until_acted(&mut app, &words::fill("wait.could_not_prepare", &[("why", why)]));
    let tree = app.render();
    assert!(tree.find_layer("preparing").is_none(), "it no longer prepares");
    assert!(tree.find_layer("setup checklist").is_some(), "the checklist again");
}
