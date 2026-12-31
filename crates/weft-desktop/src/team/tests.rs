//! A team as its page shows it.

use serde_json::{Value, json};

use super::*;

/// Noon, 30 November 2026, UTC.
const NOON: i64 = 1_796_040_000_000;
const HOUR: i64 = 3_600_000;

/// A view as the daemon tells it, its rows and work laid out as it lays
/// them.
fn told(mut view: Value) -> Value {
    view["rows"] = weft_core::weave::rows::of(&view);
    view["work"] = weft_core::weave::rows::work(&view).into();
    view
}

/// A running team: a lead at work, then builder, reviewer (its findings
/// back to builder) and promoter, a step staged and two cards.
fn delivery() -> Value {
    told(json!({
        "weave": "delivery", "running": true,
        "team": {"does": "Fixes the bugs assigned to you on your board", "you_decide": "each_step",
                 "on": [{"watch": "tools/board", "every": "10m", "next": NOON + 2 * 60_000},
                        {"every": "30m", "say": "observation round", "next": NOON + 12 * 60_000}],
                 "steps": [{"agent": "builder", "after": []},
                           {"agent": "reviewer", "after": ["builder"], "back": "builder"},
                           {"agent": "promoter", "after": ["reviewer"]}],
                 "auto_eval": true, "auto_coach": true,
                 "limits": {"silent_after": "10m"}},
        "agents": [
            {"name": "lead", "role": "lead", "state": "working", "panes": [1],
             "execution": {"title": "Claude Code"}},
            {"name": "builder", "role": null, "state": "working", "panes": [2, 3],
             "execution": {"title": "Claude Code"}},
            {"name": "reviewer", "role": null, "state": "idle", "panes": [],
             "execution": {"title": "Codex"}},
            {"name": "promoter", "role": null, "state": "waits_for_you", "panes": [],
             "execution": {"title": "Claude Code"}}
        ],
        "items": {
            "ask_1": {"state": "working", "said": "sent it back to builder, the test was missing",
                      "at": NOON - 3 * HOUR, "steps": [{"id": "ask_1", "agent": "builder", "pane": 2}]},
            "ask_2": {"state": "ready", "said": "ready, reviewer found nothing wrong",
                      "at": NOON - 26 * HOUR, "ready_at": NOON - 25 * HOUR,
                      "steps": [{"id": "ask_2", "agent": "reviewer", "pane": 4}]},
            "ask_3": {"state": "working", "said": null, "at": NOON - HOUR,
                      "steps": [{"id": "ask_3", "agent": "builder", "pane": 3}]}
        },
        "staged": [{"id": "delivery/st-1", "agent": "promoter", "item": "ask_1", "at": NOON - 2 * HOUR,
                    "text": "Promote the PROD stop fix\nto PROD.", "why": "you_decide"}],
        "cards": [
            {"id": "delivery/c-2", "kind": "proposal", "at": NOON - 3 * 24 * HOUR,
             "line": "builder runs the tests before it hands back", "edits": []}
        ]
    }))
}

fn titles(item: &str) -> Option<String> {
    let t = match item {
        "ask_1" => "Missing PROD stop",
        "ask_2" => "Fill check skip",
        "ask_3" => "Retention job",
        _ => return None,
    };
    Some(t.into())
}

type Said<'a> = (&'a str, &'a str, &'a str, Option<RowAct>, bool);

/// Where each row that needs the person sits in WORK: under its work,
/// or first, about no work.
fn under(team: &Team) -> Vec<String> {
    let at = |w: Option<usize>| match w {
        Some(i) => format!("work {}", team.work[i].title),
        None => "first".into(),
    };
    team.needs_you.iter().map(|r| at(r.work)).collect()
}

/// Each NEEDS YOU row: its title, its line, its time, its button, its ✕.
fn said(rows: &[Row]) -> Vec<Said<'_>> {
    rows.iter()
        .map(|r| (r.title.as_str(), r.about.as_str(), r.when.as_str(), r.button, r.dismiss))
        .collect()
}

#[test]
fn needs_you_is_one_list_newest_first_each_row_with_its_time_and_one_button() {
    let team = Team::of(&TeamView::read(&delivery()), &titles, NOON, 0);
    assert_eq!((team.standing, team.needs), (Standing::Working, 1), "a proposal is no need");
    assert_eq!(
        said(&team.needs_you),
        [(
            "Next step waits for your yes: Promote the PROD stop fix",
            "Click to read or change it before it goes",
            "Today 10:00",
            Some(RowAct::Send),
            false
        )],
        "a change offered is the coach's, a ready run its work's"
    );
    assert_eq!(under(&team), ["work Missing PROD stop"]);
    let mut lost = delivery();
    lost["staged"][0]["lost"] = json!(["analyst.2"]);
    let row = &Team::of(&TeamView::read(&lost), &titles, NOON, 0).needs_you[0];
    assert_eq!(row.about, "analyst.2 gave no report. Proceed goes on without it");
    lost["staged"][0]["why"] = json!("not_started");
    let row = &Team::of(&TeamView::read(&lost), &titles, NOON, 0).needs_you[0];
    assert_eq!(row.about, "Weft could not start promoter. Proceed tries again");
    assert_eq!(team.needs_you[0].agent.as_deref(), Some("promoter"), "the bell names it");
    // A click opens the step; Edit and Drop live in the opened step.
    let r = &team.needs_you[0];
    assert_eq!((r.click, &r.more[..]), (Some(RowAct::Show), &[RowAct::Edit, RowAct::Drop][..]));
    assert_eq!(r.text, "Promote the PROD stop fix\nto PROD.", "Edit starts from all of it");
    assert!(team.auto_eval && team.auto_coach);

    // Read, it stays with its Send and no longer counts.
    let mut view = delivery();
    view["staged"][0]["read"] = true.into();
    let team = Team::of(&TeamView::read(&view), &titles, NOON, 0);
    let r = &team.needs_you[0];
    assert_eq!((r.read, r.notice, r.button, team.needs), (true, true, Some(RowAct::Send), 0));
}

/// A ready run is work done, not a card: nothing in it asks the person.
/// Its page has its result, and how that was read and decided.
#[test]
fn a_ready_run_is_done_with_its_result_and_its_row_says_what_was_decided() {
    let mut team = Team::of(&TeamView::read(&delivery()), &titles, NOON, 0);
    let w = &mut team.work[2];
    assert_eq!((w.status.as_str(), w.tone, w.over, w.done), ("✓ done", Tone::Teal, true, true));
    assert_eq!(
        w.said,
        Some(super::Said {
            by: "lead".into(),
            when: "Yesterday 11:00".into(),
            text: "ready, reviewer found nothing wrong".into(),
        })
    );
    assert_eq!(w.ended(), [("Yesterday 10:00".to_string(), Tone::Faint)], "not read");

    w.read.now = Some(weft_core::eval_page::ItemEval {
        eval: "evl_1".into(),
        at: NOON,
        found: Some("1 found".into()),
        clear: false,
        failed: false,
        seal: Some("rejected · broke something".into()),
        decision: Some("rejected".into()),
    });
    let ended: String = w.ended().into_iter().map(|(said, _)| said).collect();
    assert_eq!(ended, "rejected · 1 found · Yesterday 10:00");
    assert_eq!(w.ended()[2].1, Tone::Amber, "there is something to see");
    w.read.now.as_mut().unwrap().clear = true;
    assert_eq!(w.ended()[2].1, Tone::Faint);
}

/// Work its team gave up on says why, in the words of the agent that
/// last said something of it.
#[test]
fn work_not_done_is_red_and_ends_with_why() {
    let mut view = delivery();
    view["items"]["ask_2"]["state"] = "not_done".into();
    view["items"]["ask_2"]["steps"][0]["reply"] = "2 prices still have no source\nSee it.".into();
    let team = Team::of(&TeamView::read(&told(view)), &titles, NOON, 0);
    let w = &team.work[2];
    assert_eq!((w.status.as_str(), w.tone, w.over, w.done), ("□ not done", Tone::Red, true, false));
    let stage: String = w.stage.iter().map(|(s, _)| s.as_str()).collect();
    assert!(stage.ends_with("reviewer: 2 prices still have no source"), "{stage}");
}

/// The page shows what is open and the newest three that are over; an
/// older one stays while something in it needs the person.
#[test]
fn older_work_is_folded_away_unless_it_needs_the_person() {
    let mut view = delivery();
    for n in 1..=5 {
        view["items"][format!("old_{n}")] =
            json!({"state": "ready", "at": NOON - (30 + n) * HOUR, "steps": []});
    }
    view["cards"] = json!([{"id": "delivery/c-9", "kind": "stalled", "item": "old_5",
                                "step": "s", "at": NOON}]);
    let team = Team::of(&TeamView::read(&told(view)), &|item| Some(item.into()), NOON, 0);
    let folded: Vec<&str> =
        team.earlier().into_iter().map(|i| team.work[i].item.as_str()).collect();
    assert_eq!(folded, ["old_3", "old_4"]);
}

#[test]
fn work_its_team_stopped_before_it_was_ready_reads_stopped() {
    let mut view = delivery();
    view["running"] = false.into();
    view["items"]["ask_1"]["state"] = "stopped".into();
    let team = Team::of(&TeamView::read(&told(view)), &titles, NOON, 0);
    let w = team.work.iter().find(|w| w.item == "ask_1").unwrap();
    assert_eq!((w.status.as_str(), w.tone), ("□ stopped", Tone::Muted));
}

#[test]
fn each_work_says_how_it_stands_and_its_time() {
    let team = Team::of(&TeamView::read(&delivery()), &titles, NOON, 0);
    let work: Vec<(&str, &str, &str)> =
        team.work.iter().map(|w| (w.title.as_str(), w.status.as_str(), w.when.as_str())).collect();
    assert_eq!(
        work,
        [
            ("Retention job", "● working", "Today 11:00"),
            ("Missing PROD stop", "■ asks", "Today 09:00"),
            ("Fill check skip", "✓ done", "Yesterday 10:00"),
        ],
        "a step staged for your yes asks"
    );
    let mut view = delivery();
    view["items"]["ask_2"]["trial"] = true.into();
    let tried = Team::of(&TeamView::read(&told(view)), &titles, NOON, 0);
    assert_eq!((tried.work[2].status.as_str(), tried.work[2].tone), ("ended", Tone::Muted));
}

const MIN: i64 = 60_000;
const DAY: i64 = 24 * HOUR;

/// The game research team, as the cards show it: a scout on one run,
/// three analysts and a listener on another with the designer queued
/// after them, one waiting on its own until a set time, two done; its
/// coach mid-round with a change proposed, three changes
/// made (one undone), and what went wrong since its last round.
fn game_research() -> Value {
    let step = |agent: &str, after: &[&str]| json!({"agent": agent, "after": after});
    let agent = |name: &str, role: &str, state: &str, app: &str| {
        json!({"name": name, "role": role, "state": state, "panes": [],
                   "execution": {"title": app}})
    };
    let done = |ask: &str, agent: &str, sent: i64, reported: i64| json!({"id": ask, "agent": agent, "state": "reported", "sent_at": sent, "reported_at": reported});
    let open = |ask: &str, agent: &str, sent: i64| json!({"id": ask, "agent": agent, "state": "delivered", "sent_at": sent});
    let mut view = json!({
        "weave": "game-research", "running": true, "trial": false,
        "team": {"does": "Looks at what rival games ship", "on": [],
                 "steps": [step("scout", &[]), step("analyst", &["scout"]), step("pricer", &["scout"]),
                           step("listener", &["scout"]),
                           step("designer", &["analyst", "pricer", "listener"]),
                           step("critic", &["designer"])]},
        "agents": [agent("lead", "lead", "working", "Claude Code"), agent("scout", "", "working", "Codex"),
                   agent("analyst", "", "working", "Antigravity"), agent("pricer", "", "idle", "Grok Build"),
                   agent("listener", "", "working", "Claude Code"), agent("designer", "", "idle", "Claude Code"),
                   agent("critic", "", "idle", "Codex"), agent("coach", "coach", "idle", "Claude Code")],
        "items": {
            "bp": {"state": "working", "at": NOON - 20 * MIN, "said": "scout finds the passes",
                   "steps": [open("b1", "scout", NOON - 4 * MIN)]},
            "r30": {"state": "working", "at": NOON - 3 * HOUR, "said": "three rivals shipped",
                    "steps": [done("r1", "scout", NOON - 3 * HOUR, NOON - 2 * HOUR),
                              open("r2", "analyst", NOON - 14 * MIN), open("r3", "analyst", NOON - 13 * MIN),
                              open("r4", "analyst", NOON - 12 * MIN),
                              done("r5", "pricer", NOON - 12 * MIN, NOON - 5 * MIN),
                              open("r6", "listener", NOON - 8 * MIN)]},
            "pn": {"state": "working", "at": NOON - 4 * HOUR,
                   "steps": [done("p1", "scout", NOON - 4 * HOUR, NOON - 230 * MIN)]},
            "r29": {"state": "ready", "at": NOON - 27 * HOUR, "ready_at": NOON - 25 * HOUR, "said": "ready, critic found nothing",
                    "steps": [done("q1", "scout", NOON - 27 * HOUR, NOON - 26 * HOUR)]},
            "r28": {"state": "ready", "at": NOON - 51 * HOUR, "ready_at": NOON - 48 * HOUR, "said": "ready, one price unsourced",
                    "steps": [done("o1", "scout", NOON - 51 * HOUR, NOON - 50 * HOUR),
                              done("o2", "analyst", NOON - 50 * HOUR, NOON - 49 * HOUR),
                              done("o3", "analyst", NOON - 50 * HOUR, NOON - 49 * HOUR)]}},
        "queued": [{"id": "g/q-1", "agent": "designer", "item": "r30", "why": "after"}],
        "wakes": [{"item": "pn", "at": NOON + 3 * HOUR, "text": "waits for the store's 15:00 update"}],
        "staged": [],
        "cards": [
            {"id": "g/c-1", "kind": "proposal", "line": "pricer cites the store page for every price",
             "edits": [{"file": "agents/pricer.md", "lines": [["-", "2. Find each price."],
                                                              ["+", "2. Find each price and its page."]]},
                       {"file": "team.md", "lines": [[" ", "critic checks that:"]]}],
             "at": NOON - MIN},
            {"id": "g/c-2", "kind": "coach_off", "at": NOON - 2 * MIN},
            {"id": "g/c-3", "kind": "coach_failed", "text": "the folder does not read", "at": NOON - 3 * MIN}],
        "friction": [
            {"kind": "stall", "item": "r30", "agent": "analyst", "at": NOON - 3 * DAY},
            {"kind": "stall", "item": "r30", "agent": "analyst", "at": NOON - 3 * DAY + 1},
            {"kind": "stall", "item": "r30", "agent": "analyst", "at": NOON - 3 * DAY + 2},
            {"kind": "stall", "item": "r30", "agent": "analyst", "at": NOON - 3 * DAY + 3},
            {"kind": "stall", "item": "r30", "agent": "analyst", "at": NOON - 30 * MIN},
            {"kind": "stall", "item": "r30", "agent": "analyst", "at": NOON - 20 * MIN},
            {"kind": "typed", "item": "bp", "agent": "scout", "at": NOON - 10 * MIN}],
        "coach": {"pane": 9, "round": true, "at": NOON - 2 * DAY,
                  "issues": [{"text": "a step's pane closed before its report", "at": NOON - HOUR}],
                  "changes": [
                      {"commit": "a1", "line": "listener reads Discord too", "at": NOON - 8 * DAY,
                       "undone": true, "undone_at": NOON - 6 * DAY},
                      {"commit": "b2", "line": "critic checks one rival at a time", "at": NOON - 5 * DAY,
                       "undone": false},
                      {"commit": "c3", "line": "analyst reads the patch notes first", "at": NOON - 2 * DAY,
                       "undone": false}]}
    });
    view["team"]["steps"][1]["for_each"] = "rival".into();
    view["agents"][7]["execution"]["effort"] = "high".into();
    // As the daemon tells it: what went wrong since the coach's last
    // round, and what each change did since.
    view["went_wrong"] = weft_core::weave::rows::friction(&view, NOON - 2 * DAY);
    view["coach"]["changes"] = weft_core::weave::rows::changes(&view).into();
    told(view)
}

fn game_titles(item: &str) -> Option<String> {
    let t = match item {
        "bp" => "Battle-pass prices",
        "r30" => "Round · Nov 30",
        "pn" => "Patch notes digest",
        "r29" => "Round · Nov 29",
        "r28" => "Round · Nov 28",
        _ => return None,
    };
    Some(t.into())
}

/// Each agent's row says every open run it is on, how many of its
/// steps are at work, and a queued step after whom; the coach comes last,
/// with its last change.
#[test]
fn each_row_says_every_run_it_is_on_and_the_coach_its_last_change() {
    let team = Team::of(&TeamView::read(&game_research()), &game_titles, NOON, 0);
    let rows: Vec<(&str, Option<&str>, Option<&str>)> = team
        .rows
        .lines
        .iter()
        .map(|l| (l.name.as_str(), l.state.as_ref().map(|s| s.0.as_str()), l.on.as_deref()))
        .collect();
    assert_eq!(
        rows,
        [
            ("lead", Some("● deciding"), None),
            ("scout", Some("● working"), Some("Battle-pass prices · 4m")),
            ("analyst", Some("● 3 working"), Some("Round · Nov 30 · 14m")),
            ("pricer", Some("✓ reported"), None),
            ("listener", Some("● working"), Some("Round · Nov 30 · 8m")),
            ("designer", Some("◌ queued"), Some("Round · Nov 30 · after analyst, listener")),
            ("critic", Some("○ not asked yet"), None),
            ("coach", Some("■ 2 asks"), Some("last change Nov 28")),
        ]
    );
    assert_eq!(team.rows.lines[7].app, "Claude Code · effort high");
    assert_eq!(team.rows.lines[0].app, "Claude Code", "no effort, none said");
    let mut quiet = game_research();
    quiet["cards"] = json!([]);
    let team = Team::of(&TeamView::read(&quiet), &game_titles, NOON, 0);
    assert_eq!(team.rows.lines[7].state, Some(("● coaching".into(), Tone::Teal)));
    quiet["coach"]["round"] = json!(false);
    let team = Team::of(&TeamView::read(&quiet), &game_titles, NOON, 0);
    assert_eq!(team.rows.lines[7].state, Some(("○ ready".into(), Tone::Teal)), "never asked");
    assert_eq!((team.rows.lines[7].kind, team.rows.lines[7].dot), (Kind::Coach, Dot::None));
}

/// Each of many is a row by its own name, on what it was asked itself; its
/// pane has that name, and on the work's page it is a step of its own.
#[test]
fn each_of_many_is_a_row_a_tab_and_a_step_by_its_own_name() {
    let mut view = game_research();
    view["cards"] = json!([]);
    view["agents"][2]["panes"] = json!([5, 6]);
    let mut n = 0;
    for s in view["items"]["r30"]["steps"].as_array_mut().unwrap() {
        if s["agent"] == "analyst" {
            (s["worker"], s["title"]) = ((n + 1).into(), ["NVDA", "AMD", "TSLA"][n].into());
            (s["pane"], s["mark"]) = ((5 + n).into(), "working".into());
            n += 1;
        }
    }
    view["items"]["r30"]["steps"][3]["state"] = "failed".into();
    view["items"]["r30"]["steps"][3]["failed_at"] = json!([NOON - MIN]);
    let view = TeamView::read(&told(view));
    let team = Team::of(&view, &game_titles, NOON, 0);
    let mine = team.rows.lines.iter().filter(|l| l.agent == "analyst");
    let rows: Vec<(&str, &str, &str, Option<u32>, usize)> = mine
        .map(|l| {
            let said = l.state.as_ref().unwrap().0.as_str();
            (l.name.as_str(), said, l.on.as_deref().unwrap(), l.pane, l.lane)
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("analyst.1", "● working", "NVDA · 14m", Some(5), 0),
            ("analyst.2", "● working", "AMD · 13m", Some(6), 1),
            ("analyst.3", "■ failed", "TSLA", Some(7), 2),
        ]
    );
    assert_eq!(team.rows.state_of("analyst").unwrap().0, "■ failed");
    let work = team.work.iter().find(|w| w.item == "r30").unwrap();
    let step = |n: usize| (work.given[n].agent.as_str(), work.given[n].asides[0].as_str());
    assert_eq!(step(2).0, "analyst.2");
    assert_eq!(step(3).0, "analyst.3");
    assert!(step(3).1.contains(" · failed 11:59"), "{}", step(3).1);
    assert_eq!(pane_of(&[view], 6).unwrap().1, "analyst.2");
}

/// Each work row: its state, its stage (steps in the order sent, side
/// by side while one was at work, then what comes next or what it waits
/// for on its own).
#[test]
fn each_work_row_says_its_state_and_its_stage() {
    let team = Team::of(&TeamView::read(&game_research()), &game_titles, NOON, 0);
    let stage = |w: &Work| w.stage.iter().map(|(s, _)| s.as_str()).collect::<String>();
    let rows: Vec<(&str, &str, Tone, String)> =
        team.work.iter().map(|w| (w.title.as_str(), w.status.as_str(), w.tone, stage(w))).collect();
    assert_eq!(
            rows,
            [
                ("Battle-pass prices", "● working · 4m", Tone::Teal, "scout ● › analyst ◌ after scout".into()),
                (
                    "Round · Nov 30",
                    "● 4 at work",
                    Tone::Teal,
                    "scout ✓ › analyst ● ×3 · pricer ✓ · listener ● › designer ◌ after analyst, listener"
                        .into(),
                ),
                (
                    "Patch notes digest",
                    "◆ pending · 15:00",
                    Tone::Orange,
                    "scout ✓ › waits for the store's 15:00 update".into(),
                ),
                ("Round · Nov 29", "✓ done", Tone::Teal, "scout ✓".into()),
                ("Round · Nov 28", "✓ done", Tone::Teal, "scout ✓ › analyst ✓ ×2".into()),
            ]
        );
    let tones: Vec<Tone> = team.work[1].stage.iter().map(|(_, t)| *t).collect();
    assert_eq!(tones[2], Tone::Teal, "analysts at work");
}

/// The coach's screen: what went wrong since its last round, largest
/// first, then Weft's own defects with no count; the change it proposed;
/// every change newest first, with what it did since, and an undone one
/// with no Undo. Its cards are the bell's, by the coach.
#[test]
fn the_coach_shows_what_went_wrong_its_proposal_and_every_change() {
    let team = Team::of(&TeamView::read(&game_research()), &game_titles, NOON, 0);
    let c = team.coach.clone().expect("a coach");
    assert_eq!(
        (c.name.as_str(), c.app.as_str(), c.pane, c.state.as_deref()),
        ("coach", "Claude Code · effort high", Some(9), Some("proposing"))
    );
    assert_eq!(c.since, "WHAT WENT WRONG · SINCE NOV 28");
    assert_eq!(c.since_day.as_deref(), Some("Nov 28"));
    let wrong: Vec<(&str, &str, Option<usize>)> =
        c.wrong.iter().map(|w| (w.title.as_str(), w.about.as_str(), w.count)).collect();
    assert_eq!(
        wrong,
        [
            ("analyst stalled", "Round · Nov 30", Some(2)),
            ("you wrote to scout yourself", "Battle-pass prices", Some(1)),
            ("Weft: a step's pane closed before its report", "", None),
        ]
    );
    assert_eq!(
        c.proposed,
        Some(Proposed {
            id: "g/c-1".into(),
            line: "pricer cites the store page for every price".into(),
            edits: vec![
                Edit {
                    file: "agents/pricer.md".into(),
                    lines: vec![
                        ('-', "2. Find each price.".into()),
                        ('+', "2. Find each price and its page.".into()),
                    ],
                },
                Edit { file: "team.md".into(), lines: vec![(' ', "critic checks that:".into())] },
            ],
            when: "Today 11:59".into(),
            testing: false,
        })
    );
    let changes: Vec<(&str, &str, bool)> =
        c.changes.iter().map(|ch| (ch.commit.as_str(), ch.about.as_str(), ch.undone)).collect();
    assert_eq!(
        changes,
        [
            ("c3", "Nov 28 · stalls since: 4 → 2", false),
            ("b2", "Nov 25", false),
            ("a1", "Nov 22 · undone Nov 24", true),
        ]
    );

    // Its change under test: Test waits for the test round.
    let mut view = game_research();
    view["cards"][0]["testing"] = true.into();
    let p =
        Team::of(&TeamView::read(&view), &game_titles, NOON, 0).coach.unwrap().proposed.unwrap();
    assert!(p.testing);

    // No proposal: it coaches while its round runs; none, it says nothing.
    let mut view = game_research();
    view["cards"] = json!([]);
    let coach =
        |v: &Value| Team::of(&TeamView::read(v), &game_titles, NOON, 0).coach.unwrap().state;
    assert_eq!(coach(&view).as_deref(), Some("coaching"));
    view["coach"]["round"] = false.into();
    assert_eq!(coach(&view), None);
    // A team with no coach has none.
    assert!(Team::of(&TeamView::read(&delivery()), &titles, NOON, 0).coach.is_none());

    // Its failing and its turning off are the bell's, by the coach.
    let rows: Vec<(&str, &str, Option<&str>, bool)> = team
        .needs_you
        .iter()
        .map(|r| (r.title.as_str(), r.about.as_str(), r.agent.as_deref(), r.notice))
        .collect();
    assert_eq!(
        rows,
        [
            ("Two changes undone: it no longer coaches on its own", "", Some("coach"), true),
            (
                "The coach's change did not read, twice",
                "the folder does not read",
                Some("coach"),
                true
            ),
        ]
    );
}

/// Each time one kind of thing went wrong: whom it happened to and when,
/// what was said, and the work it was on. The one who sent work back is
/// named in the title.
#[test]
fn what_went_wrong_has_each_time_newest_first() {
    let mut view = game_research();
    view["went_wrong"] = json!([{"kind": "send_back", "cases": [
            {"item": "r28", "agent": "pricer", "by": "critic", "at": NOON - DAY, "text": "One price has no source\nmore"},
            {"item": "bp", "agent": "pricer", "by": "critic", "at": NOON - HOUR, "text": null}]}]);
    let c = Team::of(&TeamView::read(&view), &game_titles, NOON, 0).coach.unwrap();
    let w = &c.wrong[0];
    assert_eq!(
        (w.title.as_str(), w.count, w.kind.as_deref()),
        ("critic sent back", Some(2), Some("send_back"))
    );
    let cases: Vec<(&str, &str, &str, &str)> = w
        .cases
        .iter()
        .map(|c| (c.said.by.as_str(), c.said.when.as_str(), c.said.text.as_str(), c.title.as_str()))
        .collect();
    assert_eq!(
        cases,
        [
            ("pricer", "Today 11:00", "Battle-pass prices", "Battle-pass prices"),
            ("pricer", "Yesterday 12:00", "One price has no source", "Round · Nov 28"),
        ]
    );
}

#[test]
fn a_time_at_work_says_itself_short() {
    assert_eq!([4 * MIN, 125 * MIN, 50 * HOUR].map(lasted), ["4m", "2h", "2d"]);
}

#[test]
fn a_team_of_one_has_no_lead() {
    let view = told(json!({
        "weave": "release-notes", "running": true,
        "team": {"does": "Drafts the notes for each merged change", "on": []},
        "agents": [{"name": "writer", "state": "working", "panes": [7], "execution": {"title": "Codex"}}],
        "items": {"ask_9": {"state": "ready", "said": "left out the internal refactor, users see no change",
                            "steps": [{"id": "ask_9", "agent": "writer", "pane": 7}]}},
        "staged": [], "cards": []
    }));
    let team = Team::of(&TeamView::read(&view), &|_| Some("Notes for #409".into()), 0, 0);
    assert!(team.starts.is_empty() && team.needs_you.is_empty());
    let names: Vec<&str> = team.rows.lines.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["writer"], "no lead");
    assert_eq!(team.work[0].said.as_ref().unwrap().by, "writer", "its result is its own");
}

/// Each row as the screens say it: name, app line, state, note.
fn lines(team: &Team) -> Vec<(&str, &str, Option<&str>, Option<&str>)> {
    team.rows
        .lines
        .iter()
        .map(|l| {
            (
                l.name.as_str(),
                l.app.as_str(),
                l.state.as_ref().map(|s| s.0.as_str()),
                l.note.as_deref(),
            )
        })
        .collect()
}

#[test]
fn each_row_says_its_app_its_state_in_the_agents_words_and_who_it_waits_for() {
    let team = Team::of(&TeamView::read(&delivery()), &titles, NOON, 0);
    assert_eq!(
        lines(&team),
        [
            ("lead", "Claude Code", Some("● deciding"), Some("hands out each step")),
            ("builder", "Claude Code", Some("● working"), None),
            ("reviewer", "Codex", Some("○ not asked yet"), Some("findings back to builder")),
            ("promoter", "Claude Code", Some("■ waits for you"), None),
        ]
    );
    let dots: Vec<(Dot, Option<u32>)> = team.rows.lines.iter().map(|l| (l.dot, l.pane)).collect();
    assert_eq!(
        dots,
        [(Dot::None, Some(1)), (Dot::Working, Some(3)), (Dot::Ring, None), (Dot::NeedsYou, None)]
    );
    // Between its turns the lead of a running team is ready, still with no dot.
    let mut idle = delivery();
    idle["agents"][0]["state"] = "idle".into();
    let lead = &Team::of(&TeamView::read(&told(idle)), &titles, NOON, 0).rows.lines[0];
    assert_eq!((lead.state.as_ref().map(|s| s.0.as_str()), lead.dot), (Some("○ ready"), Dot::None));
    let back: Vec<(usize, usize)> =
        team.rows.edges.iter().filter(|e| e.back).map(|e| (e.from, e.to)).collect();
    assert_eq!(back, [(2, 1)]);

    // A step run for each of a kind, waiting for two.
    let mut view = delivery();
    view["team"]["steps"][2] =
        json!({"agent": "promoter", "after": ["reviewer", "builder"], "for_each": "fix"});
    let team = Team::of(&TeamView::read(&told(view)), &titles, NOON, 0);
    assert_eq!(
        lines(&team)[3],
        (
            "promoter",
            "Claude Code · ↻ for each fix",
            Some("■ waits for you"),
            Some("waits for all 2")
        )
    );
}

#[test]
fn a_pane_is_known_by_its_team_and_agent() {
    let views = [json!({"weave": "research", "agents": []}), delivery()];
    let views = views.each_ref().map(TeamView::read);
    assert_eq!(pane_of(&views, 3), Some(("delivery".into(), "builder".into())));
    assert_eq!(pane_of(&views, 1), Some(("delivery".into(), "lead".into())));
    assert_eq!(pane_of(&views, 4), None, "a step's pane is no agent's");
}

#[test]
fn what_starts_the_work_says_when_it_comes_next() {
    let team = Team::of(&TeamView::read(&delivery()), &titles, NOON, 0);
    let starts: Vec<&str> = team.starts.iter().map(|s| s.said.as_str()).collect();
    assert_eq!(
        starts,
        ["watches tools/board · next in 2 min", "every 30 min · next in 12 min", "or Start"]
    );

    let mut view = delivery();
    view["team"]["on"] = json!([
        {"every": "1d", "say": "the day's notes", "next": 9 * HOUR},
        {"every": "7d", "say": "the week's notes", "next": 71 * HOUR}
    ]);
    // Now is midnight where the Mac is, two hours from UTC.
    let team = Team::of(&TeamView::read(&told(view)), &titles, 0, 2 * HOUR);
    let starts: Vec<&str> = team.starts.iter().map(|s| s.said.as_str()).collect();
    assert_eq!(starts, ["every day · next at 11:00", "every 7 days · next in 3 days", "or Start"]);
}

/// A failed step holds the team: its leaf names the agent and the cause,
/// with Resume; the work says held and how many leaves need the person,
/// a held work with none says held, a work waiting for a wake is pending.
#[test]
fn a_failed_step_is_a_leaf_with_resume_and_a_held_teams_work_says_so() {
    let mut view = delivery();
    view["held"] = true.into();
    view["staged"] = json!([]);
    view["items"]["ask_1"]["steps"][0]["state"] = "failed".into();
    view["items"]["ask_1"]["steps"][0]["cause"] = "API error 529, overloaded".into();
    view["cards"] = json!([{"id": "delivery/c-9", "kind": "failed", "item": "ask_1",
                                "step": "ask_1", "pane": 2, "at": NOON - 60_000,
                                "why": "builder's step failed: API error 529, overloaded"}]);
    view["wakes"] = json!([{"item": "ask_3", "at": NOON + 3 * HOUR, "text": "Check again."}]);
    let team = Team::of(&TeamView::read(&told(view.clone())), &titles, NOON, 0);
    assert_eq!(team.standing, Standing::Held);
    let r = &team.needs_you[0];
    assert_eq!(
        (r.title.as_str(), r.about.as_str(), r.button, r.dismiss),
        (
            "builder's step failed: the team is held",
            "API error 529, overloaded",
            Some(RowAct::Resume),
            true
        )
    );
    assert_eq!(
        (r.short.as_str(), r.agent.as_deref()),
        ("Stopped, and the team waits for it", Some("builder"))
    );
    assert_eq!(under(&team), ["work Missing PROD stop"]);
    // Its agent's row says how many of its steps failed.
    let builder = team.rows.lines.iter().find(|l| l.name == "builder").unwrap();
    assert_eq!(builder.state.as_ref().map(|s| s.0.as_str()), Some("■ 1 failed"));
    // What a held work does next waits, held.
    let stages: Vec<String> =
        team.work.iter().map(|w| w.stage.iter().map(|(s, _)| s.as_str()).collect()).collect();
    assert!(stages.iter().any(|s| s.ends_with("◌ held")), "{stages:?}");
    let work: Vec<(&str, &str, Tone)> =
        team.work.iter().map(|w| (w.title.as_str(), w.status.as_str(), w.tone)).collect();
    assert_eq!(
        work,
        [
            ("Retention job", "◌ held", Tone::Muted),
            ("Missing PROD stop", "■ held · 1 ask", Tone::Amber),
            ("Fill check skip", "✓ done", Tone::Teal),
        ]
    );
    // Not held: the work its lead will be woken for is pending till then.
    view["held"] = false.into();
    view["cards"] = json!([]);
    let team = Team::of(&TeamView::read(&told(view.clone())), &titles, NOON, 0);
    assert_eq!(team.standing, Standing::Working);
    assert_eq!(
        (team.work[0].status.as_str(), team.work[0].tone),
        ("◆ pending · 15:00", Tone::Orange)
    );
    // Stopping: Stop was pressed and turns are ending.
    view["stopping"] = true.into();
    assert_eq!(
        Team::of(&TeamView::read(&told(view)), &titles, NOON, 0).standing,
        Standing::Stopping
    );
}

#[test]
fn an_at_trigger_says_its_days_its_time_and_its_zone() {
    let mut view = delivery();
    view["team"]["on"] = json!([
        {"at": "15:00", "zone": "Europe/Paris", "days": ["mon", "tue", "wed", "thu", "fri"], "say": "s"},
        {"at": "09:30", "zone": null, "days": [], "say": "s"},
        {"at": "18:00", "zone": "America/New_York", "days": ["mon", "wed"], "say": "s"}
    ]);
    let team = Team::of(&TeamView::read(&told(view)), &titles, NOON, 0);
    let starts: Vec<&str> = team.starts.iter().map(|s| s.said.as_str()).collect();
    assert_eq!(
        starts,
        [
            "Mon–Fri at 15:00 Paris time",
            "every day at 09:30",
            "Mon, Wed at 18:00 New York time",
            "or Start",
        ]
    );
}

#[test]
fn healing_cards_offer_open_and_dismiss_and_their_agents_say_what_went_wrong() {
    let mut view = delivery();
    view["staged"] = json!([]);
    view["agents"][0]["state"] = json!("stopped");
    view["agents"][1]["state"] = json!("stopped_twice");
    view["agents"][2]["state"] = json!("silent");
    view["cards"] = json!([
        {"id": "delivery/c-3", "kind": "lead_gone", "at": 5},
        {"id": "delivery/c-4", "kind": "exited", "item": "ask_1", "pane": 2, "at": 4},
        {"id": "delivery/c-5", "kind": "stalled", "item": "ask_2", "step": "ask_2", "pane": 4, "at": 3},
        {"id": "delivery/c-6", "kind": "unproven", "step": "ask_3", "pane": 3, "at": 2},
        {"id": "delivery/c-7", "kind": "watch_failed", "watch": "tools/board",
         "why": "gh: not logged in to github.com", "at": 1}
    ]);
    let team = Team::of(&TeamView::read(&told(view)), &titles, NOON, 0);
    assert_eq!((team.standing, team.needs), (Standing::WaitsForYou, 5));
    let rows: Vec<(&str, &str, Option<RowAct>, bool)> = team
        .needs_you
        .iter()
        .map(|r| (r.title.as_str(), r.about.as_str(), r.button, r.dismiss))
        .collect();
    assert_eq!(
        rows,
        [
            (
                "Stopped and could not restart",
                "The team waits until it runs again",
                Some(RowAct::Restart),
                true
            ),
            ("Stopped twice", "On Missing PROD stop", Some(RowAct::Open), true),
            ("No news for 10 min", "On Fill check skip", Some(RowAct::Open), true),
            ("A step may not have reached it", "On Retention job", Some(RowAct::Open), true),
            ("Watching tools/board failed", "gh: not logged in to github.com", None, true),
        ]
    );
    // Each a leaf of its work; the lead's and the watch's are about none.
    assert_eq!(
        under(&team),
        ["first", "work Missing PROD stop", "work Fill check skip", "work Retention job", "first"]
    );
    assert!(team.starts[0].failed);
    assert_eq!(team.starts[0].said, "■ watches tools/board: failed");
    // An agent's row with two says how many.
    let states: Vec<Option<&str>> = lines(&team)[..4].iter().map(|l| l.2).collect();
    assert_eq!(
        states,
        [
            Some("■ stopped"),
            Some("■ 2 asks"),
            Some("■ no news for 10 min"),
            Some("■ waits for you")
        ]
    );
}

/// An agent app that asks its person: one row naming its agent, Open to
/// answer it in its pane, and ✕ for one they will leave be. The lead's
/// own app asks about no work.
#[test]
fn an_agent_app_that_asks_the_person_is_opened_to_answer_it() {
    let mut view = delivery();
    view["staged"] = json!([]);
    view["cards"] = json!([
        {"id": "delivery/c-8", "kind": "asks_you", "agent": "builder", "item": "ask_1",
         "step": "ask_1", "pane": 2, "at": 2},
        {"id": "delivery/c-9", "kind": "asks_you", "agent": "lead", "item": null,
         "step": null, "pane": 1, "at": 1}
    ]);
    let team = Team::of(&TeamView::read(&told(view)), &titles, NOON, 0);
    type Said<'a> = (&'a str, &'a str, Option<RowAct>, bool, Option<u32>);
    let rows: Vec<Said> = team
        .needs_you
        .iter()
        .map(|r| (r.title.as_str(), r.about.as_str(), r.button, r.dismiss, r.pane))
        .collect();
    assert_eq!(
        rows,
        [
            (
                "builder's agent app asks you",
                "On Missing PROD stop",
                Some(RowAct::Open),
                true,
                Some(2)
            ),
            ("lead's agent app asks you", "", Some(RowAct::Open), true, Some(1)),
        ]
    );
    assert_eq!(under(&team), ["work Missing PROD stop", "first"]);
    let short: Vec<&str> = team.needs_you.iter().map(|r| r.short.as_str()).collect();
    assert_eq!(short, ["Its agent app asks you"; 2], "the bell says it shorter");
}

#[test]
fn a_running_team_with_nothing_at_work_is_ready_not_working() {
    let mut view = json!({
        "weave": "plant-watering", "running": true,
        "team": {"does": "Says whether to water", "on": [{"at": "07:00", "say": "Check."}]},
        "agents": [{"name": "gardener", "state": "idle", "panes": [], "execution": {"title": "Claude Code"}}],
        "items": {}, "staged": [], "cards": []
    });
    assert_eq!(
        Team::of(&TeamView::read(&told(view.clone())), &titles, 0, 0).standing,
        Standing::Ready
    );
    view["items"] = json!({"i1": {"state": "working", "steps": []}});
    assert_eq!(
        Team::of(&TeamView::read(&told(view.clone())), &titles, 0, 0).standing,
        Standing::Working
    );
    view["items"] = json!({"i1": {"state": "done", "steps": []}});
    view["agents"][0]["state"] = json!("working");
    assert_eq!(Team::of(&TeamView::read(&told(view)), &titles, 0, 0).standing, Standing::Working);
}

#[test]
fn a_stopped_team_says_no_state() {
    let view = told(json!({
        "weave": "release-notes", "running": false,
        "team": {"does": "Drafts the notes", "on": [{"every": "1d", "say": "Do the day's round."}]},
        "agents": [{"name": "writer", "state": "stopped", "panes": [], "execution": {"title": "Codex"}}],
        "items": {}, "staged": [], "cards": []
    }));
    let team = Team::of(&TeamView::read(&view), &titles, 0, 0);
    assert_eq!((team.title.as_str(), team.standing), ("release notes", Standing::Stopped));
    assert!(team.rows.lines.iter().all(|l| l.state.is_none()));
    assert_eq!(team.starts[0].said, "every day");
}

#[test]
fn a_making_pane_shows_the_team_its_view_names_and_its_files_team_md_first() {
    let mut view = delivery();
    view["making"] = json!({"pane": 9, "kind": "change", "ready": true,
            "files": {"agents/builder.md": "changed", "agents/checker.md": "new",
                      "agents/old.md": "gone", "agents/promoter.md": "changed",
                      "agents/lead.md": "changed", "team.md": "changed"}});
    let view = told(view);
    let other = json!({"weave": "research", "making": null});
    let views = [other, view].each_ref().map(TeamView::read);
    assert_eq!(Making::of(&views, 8, 0, 0), None, "no view names pane 8");
    let m = Making::of(&views, 9, 0, 0).unwrap();
    assert!(m.ready && !m.testing && !m.trial);
    let files: Vec<(&str, &str)> =
        m.files.iter().map(|(f, s)| (f.as_str(), file_said(*s))).collect();
    assert_eq!(
        files,
        [
            ("team.md", "changed"),
            ("agents/lead.md", "changed"),
            ("agents/builder.md", "changed"),
            ("agents/promoter.md", "changed"),
            ("agents/checker.md", "✓"),
            ("agents/old.md", "removed")
        ]
    );
    assert!(m.changed("team.md"));
    let team = m.team.unwrap();
    let changed: Vec<&str> =
        team.rows.lines.iter().filter(|l| l.changed).map(|l| l.name.as_str()).collect();
    assert_eq!(changed, ["lead", "builder", "promoter"]);

    // A new team, not yet ready.
    let new = json!({"weave": "game-research", "running": false, "team": null,
            "making": {"pane": 4, "kind": "new", "ready": false, "files": {"team.md": "new"}}});
    let m = Making::of(&[TeamView::read(&told(new))], 4, 0, 0).unwrap();
    assert!(!m.ready);
    assert_eq!(m.files, [("team.md".to_string(), FileState::New)]);

    // A file as it was is listed too, with no mark, and is not changed.
    let same = json!({"weave": "game-research", "running": false, "team": null,
            "making": {"pane": 4, "kind": "change", "files": {"team.md": "same"}}});
    let m = Making::of(&[TeamView::read(&told(same))], 4, 0, 0).unwrap();
    assert_eq!(m.files, [("team.md".to_string(), FileState::Same)]);
    assert_eq!((file_said(m.files[0].1), m.changed("team.md")), ("", false));
}

/// What both apps must read alike of each sample team, in one shape.
fn reads(view: &Value) -> Value {
    let t = Team::of(&TeamView::read(view), &|_| None, NOON, 0);
    let standing = match t.standing {
        Standing::Working => "working",
        Standing::Ready => "ready",
        Standing::WaitsForYou => "waits",
        Standing::Held => "held",
        Standing::Stopping => "stopping",
        Standing::Stopped => "stopped",
    };
    let asks = t.needs_you.iter();
    let asks = asks.map(|r| json!([r.id, r.title, r.about, r.when, r.read, r.agent, r.work]));
    let rows = t.rows.lines.iter();
    let rows = rows.map(|l| {
        let state = l.state.as_ref().map(|(said, _)| said);
        json!([l.name, l.app, state, l.lane, l.pane, l.missing])
    });
    let edges = t.rows.edges.iter().map(|e| json!([e.from, e.to, e.back]));
    let work = t.work.iter().map(|w| {
        let stage: String = w.stage.iter().map(|(said, _)| said.as_str()).collect();
        let given = w.given.iter().map(|g| json!([g.agent, g.text, g.asides]));
        let given: Vec<Value> = given.collect();
        json!([
            w.item, w.title, w.status, stage, w.when, w.at, w.over, w.done, w.files, w.resumes,
            w.test, given
        ])
    });
    json!({
        "name": t.name, "title": t.title, "does": t.does, "standing": standing,
        "draft": t.draft, "needs": t.needs, "next": t.next,
        "starts": t.starts.first().map(|s| &s.said),
        "asks": asks.collect::<Vec<_>>(), "rows": rows.collect::<Vec<_>>(),
        "edges": edges.collect::<Vec<_>>(), "work": work.collect::<Vec<_>>(),
    })
}

/// The samples the web app reads too. `WEFT_WRITE_TEAMS=1` writes what is
/// read of each again.
#[test]
fn each_sample_team_reads_as_both_apps_read_it() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../weft-proto/tests/fixtures/teams");
    let mut read = 0;
    for file in std::fs::read_dir(dir).unwrap().flatten() {
        let mut sample: Value =
            serde_json::from_slice(&std::fs::read(file.path()).unwrap()).unwrap();
        let reads = reads(&sample["view"]);
        if std::env::var_os("WEFT_WRITE_TEAMS").is_some() {
            sample["reads"] = reads;
            let text = serde_json::to_string_pretty(&sample).unwrap() + "\n";
            std::fs::write(file.path(), text).unwrap();
        } else {
            assert_eq!(reads, sample["reads"], "{}", file.path().display());
        }
        read += 1;
    }
    assert!(read >= 6, "{read} samples");
}
