//! A team's work, step by step.

use super::super::Wait;
use super::*;

/// A team that runs its analyst once for each of many, then its writer.
fn team() -> Work {
    let agent = |name: &str, role: &str| {
        let runs = "execution:\n  harness: codex\noutput:\n  expect: e";
        format!("---\nname: {name}\n{role}does: d\n{runs}\n---\nDo it.\n")
    };
    let (lead, analyst, writer) =
        (agent("lead", "role: lead\n"), agent("analyst", ""), agent("writer", ""));
    let team = "---\nname: w\ndoes: d\nsteps:\n  - agent: analyst\n    for_each: stock\n  \
                    - writer\nlimits:\n  steps_per_item: 4\n---\nDo it.\n";
    let files = [
        ("lead.md", lead.as_str()),
        ("analyst.md", analyst.as_str()),
        ("writer.md", writer.as_str()),
    ];
    let folder = super::super::read("w", team, &files, &["codex"]);
    Work {
        folder: folder.unwrap_or_else(|p| panic!("{p:?}")),
        items: vec![Item { id: "i".into(), state: ItemState::Open, ..Default::default() }],
        mail: Vec::new(),
        staged: Vec::new(),
        queued: Vec::new(),
        exited: Vec::new(),
        taken_back: Vec::new(),
        spawned: Vec::new(),
        heard: Vec::new(),
        asked_at: None,
    }
}

/// What the person says is for the steps the lead asks next, in the turn
/// it is said or a later one; what came after its last step, for the next.
#[test]
fn what_the_person_says_is_for_the_steps_asked_after_it() {
    let mut work = team();
    let texts = |said: Vec<Said>| said.into_iter().map(|s| s.text).collect::<Vec<_>>();
    work.person_said("Split a bill.\n", 1);
    work.person_said("/clear", 2);
    work.lead_turn_ended();
    work.person_said("In euros.", 3);
    work.person_said("Never sent.", 4);
    work.person_took_back("Never sent.");
    assert_eq!(texts(work.asks(5)), ["Split a bill.", "In euros."]);
    assert_eq!(texts(work.asks(6)), ["Split a bill.", "In euros."], "each item of that turn");
    work.person_said("/goal Add a readme.", 7);
    work.lead_turn_ended();
    assert_eq!(texts(work.asks(8)), ["/goal Add a readme."]);
    work.lead_turn_ended();
    assert_eq!(texts(work.asks(9)), Vec::<String>::new());
}

fn step(agent: &str, worker: Option<u32>, state: StepState) -> Step {
    Step { agent: agent.into(), worker, state, ..Default::default() }
}

fn waits(agent: &str, worker: Option<u32>) -> Staged {
    Staged { worker, ..Staged::new(agent, Some("i".into()), String::new(), None, 0) }
}

#[test]
fn each_copy_has_a_number_of_its_own_also_while_it_waits() {
    let mut work = team();
    assert_eq!(work.new_worker(Some(&work.items[0]), "analyst"), Some(1));
    assert_eq!(work.new_worker(Some(&work.items[0]), "writer"), None, "it is run once");
    work.items[0].steps.push(step("analyst", Some(1), StepState::Reported));
    work.queued.push(waits("analyst", Some(2)));
    work.staged.push(waits("analyst", Some(3)));
    let item = &work.items[0];
    assert_eq!(work.workers(Some(item), "analyst"), [Some(1), Some(2), Some(3)]);
    assert_eq!(work.new_worker(Some(item), "analyst"), Some(4));
    assert_eq!(work.new_worker(None, "analyst"), Some(1), "new work begins its own");
    let named = |name: &str| work.folder.worker_named(name).map(|(a, n)| (a.name.clone(), n));
    assert_eq!(named("analyst.2"), Some(("analyst".into(), Some(2))));
    assert_eq!(named("analyst"), Some(("analyst".into(), None)));
    assert_eq!((named("analyst.x"), named("nobody.1")), (None, None));
}

/// The step after them waits for every copy, sent or still to go; one that
/// is lost is named, and gone once another is asked in its place.
#[test]
fn the_step_after_them_waits_for_every_copy() {
    let mut work = team();
    let held = |w: &Work| matches!(w.after_steps(Some(&w.items[0]), "writer"), Wait::Held(_));
    work.items[0].steps.push(step("analyst", Some(1), StepState::Reported));
    work.queued.push(waits("analyst", Some(2)));
    assert!(held(&work), "one is still to go");
    work.queued.clear();
    work.items[0].steps.push(step("analyst", Some(2), StepState::Delivered));
    assert!(held(&work), "one is at work");
    work.items[0].steps[1].state = StepState::Failed;
    assert!(!held(&work));
    assert_eq!(work.lost_before(&work.items[0], "writer"), ["analyst.2"]);
    work.items[0].replace("analyst.2");
    assert!(work.lost_before(&work.items[0], "writer").is_empty());
}

#[test]
fn a_step_that_waits_counts_against_its_items_limit() {
    let mut work = team();
    work.items[0].steps.push(step("analyst", Some(1), StepState::Reported));
    work.queued.push(waits("analyst", Some(2)));
    assert_eq!(work.steps_of(&work.items[0]), 2);
    assert!(work.over_limit(&work.items[0]).contains("has had 2 steps"));
    assert!(work.over_limit(&work.items[0]).contains("limits.steps_per_item: 4"));
}

/// Both steps of an item are taken back, and it with the second: the first
/// comes after all, then the second, and both are on it again.
#[test]
fn a_step_taken_back_before_its_item_went_comes_back_with_it() {
    let mut work = team();
    for id in ["a", "b"] {
        let step = step(if id == "a" { "analyst" } else { "writer" }, None, StepState::Sending);
        work.items[0].steps.push(Step { id: id.into(), pane: NATIVE, ..step });
    }
    assert!(work.withdraw("a", Step::unstarted) && work.withdraw("b", Step::unstarted));
    assert!(work.items.is_empty());
    for agent in ["analyst", "writer"] {
        let Some(Started::TakenBack(k)) = work.started(Some(agent)) else { panic!("{agent}") };
        assert!(work.bring_back(k).is_some(), "{agent}");
    }
    let ids: Vec<_> = work.items[0].steps.iter().map(|s| s.id.as_str()).collect();
    assert_eq!((work.items.len(), ids), (1, vec!["a", "b"]));
}

/// Stop keeps what is open where it is, and nothing of it goes until its
/// Resume: then a step that was at work goes again, and what waited can go.
#[test]
fn stopped_work_keeps_all_it_had_and_goes_on_only_when_resumed() {
    let mut work = team();
    work.folder.team.steps.clear();
    let sent = |id: &str, state| Step {
        id: id.into(),
        pane: 3,
        typed: Some(b"Count.".to_vec()),
        ..step("analyst", None, state)
    };
    work.items[0].steps = vec![sent("a", StepState::Reported), sent("b", StepState::Delivered)];
    work.queued.push(Staged { id: "q".into(), ..waits("writer", None) });
    work.staged.push(Staged { id: "new".into(), item: None, ..waits("analyst", None) });
    let mail = |item: &str| Mail {
        id: "m".into(),
        kind: MailKind::Report,
        from: "analyst".into(),
        item: item.into(),
        step: "a".into(),
        text: "OK".into(),
        state: MailState::Typed,
    };
    work.mail = vec![mail("i"), mail("")];
    work.stop("why", 9, || Some("j".into()));

    let states: Vec<_> = work.items.iter().map(|i| (i.id.as_str(), i.state)).collect();
    assert_eq!(states, [("i", ItemState::Stopped), ("j", ItemState::Stopped)]);
    assert_eq!(work.items[0].stopped_at, Some(9));
    let steps: Vec<_> = work.items[0].steps.iter().map(|s| (s.state, s.pane)).collect();
    assert_eq!(steps, [(StepState::Reported, GONE), (StepState::Stopped, GONE)]);
    assert_eq!(work.staged[0].item.as_deref(), Some("j"), "it was no item's yet");
    let of: Vec<_> = work.mail.iter().map(|m| (m.item.as_str(), m.state)).collect();
    assert_eq!(of, [("i", MailState::Queued)], "to tell again; the run's own is over");
    assert!(work.next(false).is_none(), "nothing of it goes");
    assert!(work.to_go_again().is_empty());

    assert_eq!(work.resume("i"), Some(vec![("b".into(), "analyst".into(), false)]));
    assert_eq!(work.resume("i"), None, "once");
    assert_eq!(work.items[0].state, ItemState::Working);
    assert!(work.rests("j"), "the other work rests on");
    let again = work.go_again("b", Some((7, "b2".into())), 1);
    let Some(GoesAgain::Sent { words, .. }) = again else { panic!("it goes again") };
    assert!(String::from_utf8(words).unwrap().starts_with(RESUMED));
    assert!(matches!(work.next(false), Some((Next::Send(q), _)) if q.id == "q"));
}

/// What woke the lead is an item before its first step: the step it asks
/// next is that item's. A Start its lead asks nothing on is done; one of
/// the team's triggers leaves nothing.
#[test]
fn what_wakes_the_lead_begins_an_item_its_next_step_is_of() {
    let mut work = team();
    work.items.clear();
    let mail = |item: &str, state| Mail {
        id: item.into(),
        kind: MailKind::Trigger,
        from: "Start".into(),
        item: item.into(),
        step: String::new(),
        text: "Go.".into(),
        state,
    };
    work.begin("one".into(), "Go.", Began::Person, false, 1);
    work.mail.push(mail("one", MailState::Queued));
    assert!(work.begun().is_none(), "its lead does not know of it yet");
    assert!(!work.nothing_asked(None, &[], 2));
    work.mail[0].state = MailState::Received;
    assert_eq!(work.begun().map(|i| i.id.as_str()), Some("one"));
    assert!(!work.nothing_asked(None, &["one".into()], 2), "it set a time to look again");
    assert!(work.nothing_asked(Some("Nothing new."), &[], 2));
    let one = &work.items[0];
    assert_eq!((one.state, one.said.as_deref()), (ItemState::Done, Some("Nothing new.")));

    work.begin("two".into(), "Go.", Began::Team, false, 3);
    work.mail.push(mail("two", MailState::Received));
    assert!(work.nothing_asked(Some("Nothing new."), &[], 4));
    assert_eq!(work.items.len(), 1);
    work.begin("three".into(), "Go.", Began::Team, false, 5);
    work.items[1].steps.push(step("analyst", None, StepState::Delivered));
    assert!(!work.nothing_asked(None, &[], 6), "it is at work");
    assert_eq!(work.begun().map(|i| i.id.as_str()), None);
}

/// Any order of what can happen to a team's steps, Stop, Resume and
/// sending again among it: each step asked is in one place at any time, is
/// sent once, and nothing of stopped work moves.
#[test]
fn no_order_of_events_loses_a_step_or_sends_it_twice() {
    for seed in 1..=2_000u64 {
        let mut rng = seed;
        let mut any = |n: usize| {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            (rng % n.max(1) as u64) as usize
        };
        let mut work = team();
        work.folder.team.limits.steps_per_item = 12;
        work.folder.team.limits.agents_at_once = 3;
        let (mut asked, mut sent, mut refused) = (Vec::new(), Vec::new(), Vec::new());
        let mut gone = 0;
        let mut log = Vec::new();
        for n in 0..60 {
            let act = any(13);
            log.push(act);
            let open: Vec<(usize, usize)> = work
                .items
                .iter()
                .enumerate()
                .flat_map(|(i, it)| (0..it.steps.len()).map(move |s| (i, s)))
                .filter(|&(i, s)| !work.items[i].steps[s].ended())
                .collect();
            let one = (!open.is_empty()).then(|| open[any(open.len())]);
            match act {
                0..=2 => {
                    let agent = ["analyst", "writer"][any(2)];
                    let on = work.items.iter().find(|i| i.state != ItemState::Stopped);
                    let item = on.map(|i| i.id.clone());
                    let worker = work.new_worker(on, agent);
                    let step = Staged::new(agent, item, format!("t{n}"), None, 0);
                    work.queued.push(Staged { id: format!("t{n}"), worker, ..step });
                    asked.push(format!("t{n}"));
                }
                // What can go goes, to a pane or as a native step.
                3..=5 => {
                    work.hold_staged();
                    match work.next(false) {
                        Some((Next::Send(q), _)) => {
                            assert!(!work.step_rests(&q), "{seed} {log:?}");
                            sent.push(q.id.clone());
                            let who = q.who();
                            let step = Step {
                                id: q.id.clone(),
                                agent: q.agent.clone(),
                                worker: q.worker,
                                pane: if any(2) == 0 { NATIVE } else { n },
                                state: StepState::Sending,
                                typed: Some(b"words".to_vec()),
                                ..Default::default()
                            };
                            let on = work.items.iter().position(|i| Some(&i.id) == q.item.as_ref());
                            let i = on.unwrap_or_else(|| {
                                let state = ItemState::Working;
                                work.items.push(Item { id: q.id, state, ..Default::default() });
                                work.items.len() - 1
                            });
                            work.items[i].replace(&who);
                            work.items[i].steps.push(step);
                        }
                        Some((Next::Stage(q), _)) => work.staged.push(q),
                        Some((Next::Refused, tells)) => refused.push(tells.len()),
                        None => {}
                    }
                }
                6 => {
                    let Some((i, s)) = one else { continue };
                    let id = work.items[i].steps[s].id.clone();
                    let verdict = [Ok(true), Ok(false), Err("why".to_string())][any(3)].clone();
                    work.received(&id, &verdict);
                    assert!(work.received(&id, &Ok(true)).is_none() || verdict.is_err());
                }
                7 => {
                    let Some(at) = one else { continue };
                    let step = &work.items[at.0].steps[at.1];
                    let child = step.child.clone().filter(|_| step.native_open());
                    if let Some(child) = child.filter(|_| any(2) == 0) {
                        assert!(work.native_stop(&child).is_some(), "{seed} {log:?}");
                    } else {
                        let mail = work.native_report(at, None, 0);
                        assert!(!work.mail.iter().any(|m| m.step == mail.step), "{seed} {log:?}");
                        work.mail.push(mail);
                    }
                }
                8 => {
                    let Some(at) = one else { continue };
                    match any(3) {
                        0 => _ = work.fail(at, None, 0),
                        1 => _ = work.stop_step(at, "why"),
                        _ => gone += work.end_natives("why").1.len(),
                    }
                }
                10 => {
                    gone += work.taken_back.len();
                    let mut new = 0;
                    work.stop("why", 0, || {
                        new += 1;
                        Some(format!("i{n}.{new}"))
                    });
                    let steps = work.items.iter().flat_map(|i| &i.steps);
                    let quiet = steps.clone().all(|s| !s.state.in_flight() && !s.native_open());
                    assert!(quiet, "at work after Stop: {seed} {log:?}");
                    assert!(work.next(false).is_none(), "{seed} {log:?}");
                }
                // A failed step sent again by itself, or by a Resume.
                11 | 12 => {
                    let rest = work.items.iter().filter(|i| i.state == ItemState::Stopped);
                    let rest: Vec<String> = rest.map(|i| i.id.clone()).collect();
                    let steps = match (act, rest.is_empty()) {
                        (11, false) => work.resume(&rest[any(rest.len())]).unwrap_or_default(),
                        _ => work.to_go_again(),
                    };
                    for (k, (id, _, native)) in steps.into_iter().enumerate() {
                        let new = format!("{id}.{n}.{k}");
                        let to = (any(4) > 0).then_some((if native { NATIVE } else { n }, new));
                        if let Some((_, new)) = &to {
                            sent.push(new.clone());
                        }
                        assert!(work.go_again(&id, to, 0).is_some(), "{seed} {log:?}");
                        let more = work.to_go_again();
                        assert!(!more.iter().any(|(i, ..)| *i == id), "{seed} {log:?}");
                    }
                }
                _ => {
                    if let Some((i, s)) = one {
                        let id = work.items[i].steps[s].id.clone();
                        work.withdraw(&id, Step::unstarted);
                    }
                    match work.started(Some("analyst")) {
                        Some(Started::Step(i, s)) => {
                            work.items[i].steps[s].child = Some(format!("c{n:03}"));
                        }
                        Some(Started::TakenBack(k)) if any(2) == 0 => {
                            work.bring_back(k);
                        }
                        _ => {}
                    }
                }
            }
            let kept = work.items.iter().flat_map(|i| &i.steps);
            let whole = work.taken_back.iter().map(|t| &t.step);
            let waits = work.queued.iter().chain(&work.staged).map(|q| &q.id);
            let mut all: Vec<_> = kept.chain(whole).map(|s| &s.id).chain(waits).collect();
            let places = all.len();
            all.sort();
            all.dedup();
            assert_eq!(all.len(), places, "one is in two places: {seed} {log:?}");
            let mut once = sent.clone();
            once.sort();
            once.dedup();
            assert_eq!(once.len(), sent.len(), "one was sent twice: {seed} {log:?}");
        }
        let here = work.items.iter().map(|i| i.steps.len()).sum::<usize>()
            + work.taken_back.len()
            + work.queued.len()
            + work.staged.len();
        assert_eq!(here + refused.len() + gone, asked.len(), "one is lost: {seed} {log:?}");
    }
}
