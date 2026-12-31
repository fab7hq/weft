//! A team's folder, its gates and its clock.

use super::*;

const HARNESSES: [&str; 4] = ["claude-code", "codex", "grok", "agy"];

macro_rules! fixture {
    ($path:literal) => {
        include_str!(concat!("../../tests/fixtures/weaves/", $path))
    };
}

fn software_delivery() -> (&'static str, Vec<(&'static str, &'static str)>) {
    let agents = vec![
        ("builder.md", fixture!("software-delivery/agents/builder.md")),
        ("coach.md", fixture!("software-delivery/agents/coach.md")),
        ("lead.md", fixture!("software-delivery/agents/lead.md")),
        ("reviewer.md", fixture!("software-delivery/agents/reviewer.md")),
    ];
    (fixture!("software-delivery/team.md"), agents)
}

fn only(problems: Vec<Problem>) -> Problem {
    assert_eq!(problems.len(), 1, "{problems:?}");
    problems.into_iter().next().unwrap()
}

const ONE: &str = "---\nname: w\ndoes: d\n---\n";

fn agent(front: &str) -> String {
    format!("---\nname: a\ndoes: d\n{front}output:\n  expect: e\n---\n")
}

#[test]
fn the_software_delivery_template_reads() {
    let (team_md, agents) = software_delivery();
    let folder = read("software-delivery", team_md, &agents, &HARNESSES).unwrap();
    let t = &folder.team;
    assert_eq!((t.you_decide, t.starts_work), (YouDecide::WithinLimits, true), "on its own");
    assert_eq!(t.limits, Limits { steps_per_item: 6, ..Limits::default() }, "room to merge");
    let board = Trigger::Watch { every: Duration::from_secs(600), watch: "tools/board".into() };
    assert_eq!(t.on, [board]);
    assert!(t.body.starts_with("\nKeep delivery moving"), "{:?}", t.body);
    let names: Vec<&str> = folder.agents.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["builder", "coach", "lead", "reviewer"]);
    assert_eq!(folder.coach().map(|c| c.name.as_str()), Some("coach"));
    let lead = folder.lead().unwrap();
    assert_eq!(lead.name, "lead");
    assert!(lead.body.contains("# What counts as a work item"), "{}", lead.body);
    let builder = &folder.agents[0];
    assert_eq!(builder.execution.harness, "claude-code", "the team's");
    assert_eq!(
        (builder.execution.route, builder.execution.repos.as_slice()),
        (Some(Route::Goal), &[".".to_string()][..])
    );
    assert!(builder.output.expect.starts_with("The branch"), "merged only once reviewed");
    assert!(lead.body.contains("then the builder merged the branch"), "{}", lead.body);
    assert!(builder.body.contains("git worktree of your own"), "builders side by side");
    let reviewer = &folder.agents[3];
    assert_eq!(reviewer.execution.harness, "codex", "its own");
    assert!(reviewer.execution.read_only && !builder.execution.read_only, "the reviewer reads");
    assert!(
        !folder.changes_nothing(&["builder", "reviewer"]) && folder.changes_nothing(&["reviewer"])
    );
}

/// The templates for work beyond software: each on one harness, the
/// team's, with a lead and its agents in order, the checker last.
#[test]
fn the_business_templates_read() {
    macro_rules! template {
            ($t:literal, [$($a:literal),*]) => {
                read(
                    $t,
                    include_str!(concat!("../../tests/fixtures/weaves/", $t, "/team.md")),
                    &[$((
                        $a,
                        include_str!(concat!("../../tests/fixtures/weaves/", $t, "/agents/", $a)),
                    )),*],
                    &HARNESSES,
                )
                .unwrap()
            };
        }
    let market = template!(
        "market-research",
        ["analyst.md", "checker.md", "coach.md", "lead.md", "scout.md"]
    );
    let content = template!("content-writing", ["coach.md", "editor.md", "lead.md", "writer.md"]);
    let sales = template!(
        "sales-prospecting",
        ["checker.md", "coach.md", "lead.md", "researcher.md", "writer.md"]
    );
    for (folder, order, reads) in [
        (&market, &["scout", "analyst", "checker"][..], "checker"),
        (&content, &["writer", "editor"][..], "editor"),
        (&sales, &["researcher", "writer", "checker"][..], "checker"),
    ] {
        assert!(folder.coach().is_some(), "{}: a coach", folder.team.name);
        let read_only: Vec<&str> = folder
            .agents
            .iter()
            .filter(|a| a.execution.read_only)
            .map(|a| a.name.as_str())
            .collect();
        assert_eq!(read_only, [reads], "{}: changes nothing", folder.team.name);
        let t = &folder.team;
        assert_eq!(t.defaults.harness.as_deref(), Some("claude-code"), "{}", t.name);
        assert!(folder.agents.iter().all(|a| a.execution.harness == "claude-code"));
        assert_eq!(folder.lead().unwrap().name, "lead");
        let steps: Vec<String> = t.steps().into_iter().map(|s| s.agent).collect();
        assert_eq!(steps, order, "{}", t.name);
        let lead = &folder.lead().unwrap().body;
        for heading in ["# Priorities", "# At a limit", "# When reports disagree"] {
            assert!(lead.contains(heading), "{}: {heading}", t.name);
        }
    }
    // Started three ways: by the person, each day, and by what changes.
    assert!(market.team.on.is_empty());
    assert_eq!(market.team.steps()[1].for_each.as_deref(), Some("rival"));
    let day = Trigger::Every {
        every: Duration::from_secs(86_400),
        say: "Write the next post due on content/calendar.md.".into(),
    };
    assert_eq!(content.team.on, [day]);
    let leads = Trigger::Watch { every: Duration::from_secs(1800), watch: "cat leads.csv".into() };
    assert_eq!(sales.team.on, [leads]);
}

#[test]
fn an_agent_takes_the_teams_defaults_it_does_not_set() {
    let team_md = "---\nname: w\ndoes: d\ndefaults:\n  harness: codex\n  model: m1\n  \
                       effort: high\n  skills: [deploy]\n---\n";
    let own = agent(
        "input:\n  skills: []\n  tools: [gh]\n  mcp: [linear]\nexecution:\n  \
                         harness: claude-code\n  model: m2\n",
    );
    let a = &read("w", team_md, &[("a.md", &own)], &HARNESSES).unwrap().agents[0];
    assert_eq!(
        (a.execution.harness.as_str(), a.execution.model.as_deref()),
        ("claude-code", Some("m2"))
    );
    assert_eq!(a.execution.effort.as_deref(), Some("high"));
    assert!(a.input.skills.is_empty(), "its own, even empty");
    assert_eq!(
        (a.input.tools.as_slice(), a.input.mcp.as_slice()),
        (&["gh".to_string()][..], &["linear".to_string()][..])
    );
    let bare = agent("");
    let a = &read("w", team_md, &[("a.md", &bare)], &HARNESSES).unwrap().agents[0];
    assert_eq!(
        (a.execution.harness.as_str(), a.input.skills.as_slice()),
        ("codex", &["deploy".to_string()][..])
    );
    assert!(!a.execution.needs_me);
}

#[test]
fn an_agent_with_no_harness_of_its_own_or_the_teams_is_refused() {
    let p = only(read("w", ONE, &[("a.md", &agent(""))], &HARNESSES).unwrap_err());
    assert_eq!((p.check, p.file.as_str(), p.line), ("harness", "agents/a.md", Some(2)));
    assert!(p.fix.contains("defaults: harness:"), "{}", p.fix);
}

#[test]
fn two_agents_take_exactly_one_lead_and_one_agent_none() {
    let worker = |name: &str, extra: &str| {
        format!(
            "---\nname: {name}\n{extra}does: d\nexecution:\n  harness: codex\noutput:\n  expect: e\n---\n"
        )
    };
    let (a, b, lead) = (worker("a", ""), worker("b", ""), worker("b", "role: lead\n"));
    let p = only(read("w", ONE, &[("a.md", &a), ("b.md", &b)], &HARNESSES).unwrap_err());
    assert_eq!((p.check, p.file.as_str()), ("lead", "agents/"));
    let folder = read("w", ONE, &[("a.md", &a), ("b.md", &lead)], &HARNESSES).unwrap();
    assert_eq!(folder.lead().unwrap().name, "b");
    let second = worker("a", "role: lead\n");
    let p = only(read("w", ONE, &[("a.md", &second), ("b.md", &lead)], &HARNESSES).unwrap_err());
    assert_eq!((p.check, p.file.as_str(), p.line), ("lead", "agents/b.md", Some(3)));
    let p = only(read("w", ONE, &[("b.md", &lead)], &HARNESSES).unwrap_err());
    assert_eq!((p.check, p.file.as_str(), p.line), ("lead", "agents/b.md", Some(3)));
    let folder = read("w", ONE, &[("a.md", &a)], &HARNESSES).unwrap();
    assert_eq!(folder.lead(), None, "one agent leads no one");
}

/// A native agent is a subagent of the lead's harness: it runs on the
/// lead's harness, takes no route of its own, and needs a lead to spawn
/// it; the lead and the coach run in panes of their own.
#[test]
fn a_native_agent_runs_on_the_leads_harness_and_takes_no_harness_or_route() {
    let file = |name: &str, front: &str| {
        format!("---\nname: {name}\ndoes: d\n{front}output:\n  expect: e\n---\n")
    };
    let lead = file("lead", "role: lead\nexecution:\n  harness: codex\n");
    let native = file("a", "execution:\n  runs: native\n");
    let folder = read("w", ONE, &[("a.md", &native), ("lead.md", &lead)], &HARNESSES).unwrap();
    let a = &folder.agents[0];
    assert!(a.execution.native, "read as native");
    assert_eq!(a.execution.harness, "codex", "the lead's harness");
    assert!(!folder.lead().unwrap().execution.native);

    let refused = |agent: String, with_lead: &str| {
        let files = [("a.md", agent.as_str()), ("lead.md", with_lead)];
        let p = only(read("w", ONE, &files, &HARNESSES).unwrap_err());
        (p.check, p.file, p.message)
    };
    let named = file("a", "execution:\n  runs: native\n  harness: grok\n");
    let (check, f, message) = refused(named, &lead);
    assert_eq!((check, f.as_str()), ("native", "agents/a.md"));
    assert!(message.contains("lead's harness"), "{message}");
    let routed = file("a", "execution:\n  runs: native\n  route: goal\n");
    let (check, _, message) = refused(routed, &lead);
    assert_eq!(check, "native");
    assert!(message.contains("route"), "{message}");
    let native_lead = file("lead", "role: lead\nexecution:\n  harness: codex\n  runs: native\n");
    let (check, f, _) = refused(file("a", "execution:\n  harness: codex\n"), &native_lead);
    assert_eq!((check, f.as_str()), ("native", "agents/lead.md"));

    let alone = file("a", "execution:\n  runs: native\n");
    let p = only(read("w", ONE, &[("a.md", &alone)], &HARNESSES).unwrap_err());
    assert_eq!(p.check, "native", "no lead to spawn it: {p:?}");
}

/// A team's steps name its agents once each; a plain name follows the
/// step before it, `after` names earlier steps (a list waits for all of
/// them), `back` an earlier step; settings default to the person's
/// Eval and Seal, and the coach off.
#[test]
fn steps_wait_for_earlier_steps_only_and_name_each_agent_once() {
    let worker = |name: &str, extra: &str| {
        format!(
            "---\nname: {name}\n{extra}does: d\nexecution:\n  harness: codex\noutput:\n  expect: e\n---\n"
        )
    };
    let files = [
        ("lead.md", worker("lead", "role: lead\n")),
        ("scout.md", worker("scout", "")),
        ("analyst.md", worker("analyst", "")),
        ("pricer.md", worker("pricer", "")),
        ("designer.md", worker("designer", "")),
        ("critic.md", worker("critic", "")),
    ];
    let files: Vec<(&str, &str)> = files.iter().map(|(f, t)| (*f, t.as_str())).collect();
    let team = |steps: &str| format!("---\nname: w\ndoes: d\n{steps}---\n");
    let good = team(
        "steps:\n  - scout\n  - agent: analyst\n    for_each: rival\n  - agent: pricer\n    after: scout\n  \
             - agent: designer\n    after: [analyst, pricer]\n  - agent: critic\n    back: designer\nauto_eval: true\n",
    );
    let folder = read("w", &good, &files, &HARNESSES).unwrap();
    let step = |agent: &str, after: &[&str], for_each: Option<&str>, back: Option<&str>| Step {
        agent: agent.into(),
        after: after.iter().map(|a| a.to_string()).collect(),
        for_each: for_each.map(Into::into),
        back: back.map(Into::into),
    };
    assert_eq!(
        folder.team.steps(),
        [
            step("scout", &[], None, None),
            step("analyst", &["scout"], Some("rival"), None),
            step("pricer", &["scout"], None, None),
            step("designer", &["analyst", "pricer"], None, None),
            step("critic", &["designer"], None, Some("designer")),
        ]
    );
    let t = &folder.team;
    assert_eq!((t.auto_eval, t.auto_coach), (true, false));

    for (steps, says) in [
        ("steps: [scout, lead]\n", "'lead', which is no agent of this team that takes steps"),
        ("steps: [scout, scout]\n", "'scout' twice"),
        (
            "steps:\n  - scout\n  - agent: critic\n    after: designer\n",
            "after 'designer', which is no step listed before it",
        ),
        (
            "steps:\n  - agent: scout\n    back: critic\n  - critic\n",
            "back to 'critic', which is no step listed before it",
        ),
        ("steps:\n  - agent: scout\n    for_each: ' '\n", "for each of nothing"),
    ] {
        let p = only(read("w", &team(steps), &files, &HARNESSES).unwrap_err());
        assert_eq!((p.check, p.file.as_str()), ("steps", "team.md"), "{steps}");
        assert!(p.message.contains(says), "{steps}: {}", p.message);
    }
}

/// A step goes once every copy of the steps it comes after reported;
/// it is held while one works, and refused when one was never asked,
/// unless a step is still being recorded.
#[test]
fn a_step_waits_for_every_copy_of_its_earlier_steps() {
    let team =
        |steps: &str| yaml_serde::from_str::<Team>(&format!("name: w\ndoes: d\n{steps}")).unwrap();
    let t = team(
        "steps:\n  - scout\n  - agent: analyst\n    for_each: rival\n  - pricer\n  \
                      - agent: designer\n    after: [analyst, pricer]\n",
    );
    assert_eq!(waits(&t, "scout", &[]), Wait::Go);
    assert_eq!(waits(&t, "analyst", &[("scout", false)]), Wait::Held(vec!["scout".into()]));
    let round = [("scout", true), ("analyst", true), ("analyst", false), ("pricer", true)];
    assert_eq!(waits(&t, "designer", &round), Wait::Held(vec!["analyst".into()]));
    let round = [("scout", true), ("analyst", true), ("analyst", true), ("pricer", true)];
    assert_eq!(waits(&t, "designer", &round), Wait::Go);
    let round = [("scout", true), ("analyst", true)];
    assert_eq!(waits(&t, "designer", &round), Wait::Never(vec!["pricer".into()]));
    assert_eq!(waits(&team(""), "anyone", &[]), Wait::Go);
}

#[test]
fn route_repos_and_needs_me_are_refused_on_the_lead() {
    let (_, agents) = software_delivery();
    for (key, value) in [("route", "goal"), ("repos", "[.]"), ("needs_me", "false")] {
        let (team_md, mut agents) = (software_delivery().0, agents.clone());
        let lead = fixture!("software-delivery/agents/lead.md")
            .replace("output:", &format!("execution:\n  {key}: {value}\noutput:"));
        agents[2] = ("lead.md", &lead);
        let p = only(read("software-delivery", team_md, &agents, &HARNESSES).unwrap_err());
        assert_eq!(
            (p.check, p.file.as_str(), p.line),
            ("lead", "agents/lead.md", Some(6)),
            "{key}"
        );
    }
}

#[test]
fn a_missing_does_or_expect_is_named_with_its_file_and_line() {
    let text = "---\nname: builder\noutput:\n  expect: e\n---\nWork.\n";
    let (team_md, _) = software_delivery();
    // One agent alone: no steps naming the others.
    let steps = "steps:\n  - builder\n  - agent: reviewer\n    back: builder\n";
    let team_md = &team_md.replace(steps, "");
    let p =
        only(read("software-delivery", team_md, &[("builder.md", text)], &HARNESSES).unwrap_err());
    assert_eq!((p.file.as_str(), p.line), ("agents/builder.md", Some(2)));
    assert!(p.message.contains("does"), "{}", p.message);
    let text = "---\nname: builder\ndoes: d\n---\n";
    let p =
        only(read("software-delivery", team_md, &[("builder.md", text)], &HARNESSES).unwrap_err());
    assert!(p.message.contains("output"), "{}", p.message);
}

#[test]
fn a_repeated_name_is_named_with_its_file_and_line() {
    let (team_md, mut agents) = software_delivery();
    let twin = "---\ndoes: Another builder\nname: builder\noutput:\n  expect: e\n---\n";
    agents.push(("builder-2.md", twin));
    let p = only(read("software-delivery", team_md, &agents, &HARNESSES).unwrap_err());
    assert_eq!((p.file.as_str(), p.line), ("agents/builder-2.md", Some(3)));
    assert!(p.message.contains("another agent's"), "{}", p.message);
}

#[test]
fn an_unknown_harness_is_named_with_its_file_and_line() {
    let (team_md, agents) = software_delivery();
    let team_md = team_md.replace("harness: claude-code", "harness: cursor");
    let p = only(read("software-delivery", &team_md, &agents, &HARNESSES).unwrap_err());
    assert_eq!((p.file.as_str(), p.line), ("team.md", Some(8)));
    assert!(p.message.contains("'cursor' is not an installed harness"), "{}", p.message);
    assert_eq!(p.fix, "write one of: claude-code, codex, grok, agy");
}

#[test]
fn an_at_trigger_fires_at_its_time_on_its_days_in_its_zone() {
    let (team_md, agents) = software_delivery();
    let at = "  - at: \"15:00\"\n    zone: Europe/Paris\n    days: [mon, tue, wed, thu, fri]\n    \
                  say: Round.";
    let text = team_md.replacen("  - watch: tools/board\n    every: 10m", at, 1);
    let folder = read("software-delivery", &text, &agents, &HARNESSES).unwrap();
    let days = ["mon", "tue", "wed", "thu", "fri"].map(String::from).to_vec();
    let paris = Trigger::At {
        at: "15:00".into(),
        zone: Some("Europe/Paris".into()),
        days,
        say: "Round.".into(),
    };
    assert_eq!(folder.team.on, [paris]);
    let in_paris = |d: i8, h: i8| {
        let t = jiff::civil::date(2026, 12, d).at(h, 0, 0, 0).in_tz("Europe/Paris").unwrap();
        t.timestamp().as_millisecond()
    };
    // Friday 11 December, 14:00 in Paris.
    let mut next = Vec::new();
    let here = TimeZone::get("Asia/Tokyo").unwrap();
    assert!(due(&folder.team.on, &mut next, in_paris(11, 14), &here).is_empty());
    assert_eq!(next, [Some(in_paris(11, 15))], "today at 15:00 Paris time");
    assert_eq!(due(&folder.team.on, &mut next, in_paris(11, 15), &here), [0]);
    assert_eq!(next, [Some(in_paris(14, 15))], "then Monday: no weekend");
    // Any day, in the machine's zone.
    let daily = Trigger::At { at: "09:30".into(), zone: None, days: vec![], say: "s".into() };
    let first = daily.next(in_paris(12, 0), &here).unwrap();
    let tokyo = jiff::civil::date(2026, 12, 12).at(9, 30, 0, 0).in_tz("Asia/Tokyo").unwrap();
    assert_eq!(first, tokyo.timestamp().as_millisecond(), "Saturday 09:30 in Tokyo");
    assert_eq!(daily.next(first, &here), Some(first + 86_400_000), "the next day");
    for (from, to) in [
        ("zone: Europe/Paris", "zone: Mars/Base"),
        ("\"15:00\"", "\"25:00\""),
        ("[mon, tue, wed, thu, fri]", "[funday]"),
    ] {
        let bad = text.replacen(from, to, 1);
        let p = only(read("software-delivery", &bad, &agents, &HARNESSES).unwrap_err());
        assert_eq!((p.file.as_str(), p.line), ("team.md", Some(5)), "{to}: {}", p.message);
    }
}

#[test]
fn a_changed_team_keeps_each_triggers_schedule_unless_its_times_changed() {
    let every =
        |e: u64, say: &str| Trigger::Every { every: Duration::from_secs(e), say: say.into() };
    let watch = |e: u64, w: &str| Trigger::Watch { every: Duration::from_secs(e), watch: w.into() };
    let old = [watch(600, "bin/board"), every(3600, "Round.")];
    let kept = (&[Some(10), Some(20)][..], &[Some("a".to_string()), None][..], &[true, false][..]);

    // The round's words changed, and the watch moved after it: both keep theirs.
    let new = [every(3600, "Observation round."), watch(600, "bin/board")];
    let (next, last, failing) = carry_schedule(&old, &new, kept);
    assert_eq!(next, [Some(20), Some(10)]);
    assert_eq!(last, [None, Some("a".to_string())]);
    assert_eq!(failing, [false, true]);

    // A new period, a new watch command, a new trigger: each starts again,
    // and a watch with a new command reads its output afresh.
    let new = [every(1800, "Round."), watch(600, "bin/tasks"), every(60, "Ping.")];
    let (next, last, failing) = carry_schedule(&old, &new, kept);
    assert_eq!(next, [None, None, None]);
    assert_eq!(last, [None, None, None]);
    assert_eq!(failing, [false, false, false]);

    // A trigger taken out leaves the others as they were.
    let (next, last, _) = carry_schedule(&old, &old[1..], kept);
    assert_eq!((next, last), (vec![Some(20)], vec![None]));
}

#[test]
fn a_wake_is_a_time_of_day_or_a_while_from_now() {
    let here = TimeZone::get("America/New_York").unwrap();
    let now = jiff::civil::date(2026, 12, 11).at(14, 0, 0, 0).to_zoned_datetime(here.clone());
    let now = now.unwrap().timestamp().as_millisecond();
    assert_eq!(wake_time("30m", now, &here), Some(now + 30 * 60_000));
    assert_eq!(wake_time("2h", now, &here), Some(now + 2 * 3_600_000));
    assert_eq!(wake_time("15:00", now, &here), Some(now + 3_600_000), "today, here");
    assert_eq!(wake_time("13:00", now, &here), Some(now + 23 * 3_600_000), "tomorrow");
    assert_eq!(wake_time("soon", now, &here), None);

    // A Z reads the time in UTC: 14:00 in New York is 19:00Z.
    assert_eq!(wake_time("20:00Z", now, &here), Some(now + 3_600_000), "today, UTC");
    assert_eq!(wake_time("18:00Z", now, &here), Some(now + 23 * 3_600_000), "tomorrow");
    assert_eq!(wake_time("25:00Z", now, &here), None);

    // Said in both zones, and found again by either.
    let due = now + 3_600_000;
    assert_eq!(wake_said(due, &here), "2026-12-11 15:00 -05 (20:00Z)");
    assert!(wake_at(due, "15:00", &here) && wake_at(due, "20:00Z", &here));
    assert!(!wake_at(due, "20:00", &here) && !wake_at(due, "15:00Z", &here));
    assert!(!wake_at(due, "30m", &here));
}

#[test]
fn a_wrong_field_value_or_duration_is_refused_on_its_line() {
    let cases = [
        ("on:", "you_decide: sometimes\non:", 4),
        ("steps_per_item: 6", "silent_after: 30s", 10),
        ("defaults:", "colour: blue\ndefaults:", 7),
        ("steps_per_item: 6", "agents: 2", 10),
    ];
    let (team_md, agents) = software_delivery();
    for (from, to, line) in cases {
        let text = team_md.replacen(from, to, 1);
        let p = only(read("software-delivery", &text, &agents, &HARNESSES).unwrap_err());
        assert_eq!((p.file.as_str(), p.line), ("team.md", Some(line)), "{to}: {}", p.message);
    }
    let rules = agent("execution:\n  harness: codex\nrules: [x]\n");
    let p = only(read("w", ONE, &[("a.md", &rules)], &HARNESSES).unwrap_err());
    assert!(p.message.contains("rules"), "rules are RingFrame's: {}", p.message);
}

#[test]
fn a_file_with_no_frontmatter_is_refused_on_its_first_line() {
    let p = only(
        read("w", "# Purpose\n", &[("a.md", &agent("execution:\n  harness: codex\n"))], &HARNESSES)
            .unwrap_err(),
    );
    assert_eq!((p.file.as_str(), p.line), ("team.md", Some(1)));
    let p = only(read("w", ONE, &[], &HARNESSES).unwrap_err());
    assert_eq!(p.file, "agents/", "a team has an agent");
}

#[test]
fn durations_are_minutes_hours_or_days() {
    assert_eq!(parse_duration("1m"), Some(Duration::from_secs(60)));
    assert_eq!(parse_duration("2h"), Some(Duration::from_secs(7200)));
    assert_eq!(parse_duration("1d"), Some(Duration::from_secs(86400)));
    for bad in ["", "m", "0m", "30s", "1.5h", "-1m"] {
        assert_eq!(parse_duration(bad), None, "{bad}");
    }
}

#[test]
fn each_row_of_the_gate_gives_its_outcome() {
    let (team_md, agents) = software_delivery();
    let folder = read("software-delivery", team_md, &agents, &HARNESSES).unwrap();
    let mut t = folder.team.clone();
    let mut builder = folder.agents[0].clone();
    (t.you_decide, t.starts_work) = (YouDecide::WithinLimits, true);
    assert_eq!(gate(&t, &builder, None, 0), Gate::Sent, "6: within the limits");
    assert_eq!(gate(&t, &builder, Some(3), 0), Gate::Sent, "a step under the limit");

    t.starts_work = false;
    assert_eq!(gate(&t, &builder, None, 0), Gate::Staged(state::Waits::StartsWork), "1: new work");
    assert_eq!(gate(&t, &builder, Some(1), 0), Gate::Sent, "a later step is not new work");
    builder.execution.needs_me = true;
    assert_eq!(gate(&t, &builder, Some(1), 0), Gate::Staged(state::Waits::NeedsMe), "2");
    builder.execution.needs_me = false;
    assert_eq!(gate(&t, &builder, Some(6), 0), Gate::Refused("steps_per_item"), "3: the lead's");
    t.you_decide = YouDecide::EachStep;
    assert_eq!(gate(&t, &builder, Some(1), 0), Gate::Staged(state::Waits::EachStep), "4");
    t.you_decide = YouDecide::WithinLimits;
    assert_eq!(gate(&t, &builder, Some(1), 2), Gate::Queued, "5: two of two working");
    assert_eq!(gate(&t, &builder, Some(1), 1), Gate::Sent, "6");
}

#[test]
fn a_trigger_fires_on_time_once_and_again_after_a_restart_without_firing_twice() {
    let minute = 60_000;
    let every = |m: u64| Trigger::Every { every: Duration::from_secs(m * 60), say: "round".into() };
    let triggers = [every(30), every(10)];
    let mut next = Vec::new();
    assert!(due(&triggers, &mut next, 0, &TimeZone::UTC).is_empty(), "starting fires nothing");
    assert_eq!(next, [Some(30 * minute), Some(10 * minute)]);
    assert!(due(&triggers, &mut next, 10 * minute - 1, &TimeZone::UTC).is_empty(), "not yet");
    assert_eq!(due(&triggers, &mut next, 10 * minute, &TimeZone::UTC), [1], "on time");
    assert!(due(&triggers, &mut next, 10 * minute + 250, &TimeZone::UTC).is_empty(), "once");
    // weftd restarts at 15 min with the times it kept: nothing fires twice.
    let mut kept = next.clone();
    assert!(due(&triggers, &mut kept, 15 * minute, &TimeZone::UTC).is_empty());
    assert_eq!(due(&triggers, &mut kept, 20 * minute, &TimeZone::UTC), [1]);
    assert_eq!(
        due(&triggers, &mut kept, 30 * minute, &TimeZone::UTC),
        [0, 1],
        "both are due at 30"
    );
}

#[test]
fn an_edit_sets_and_takes_out_keys_and_keeps_the_rest() {
    let team = fixture!("software-delivery/team.md");
    let sets = [
        ("does", Some(serde_json::json!("Fixes the bugs on our board"))),
        ("limits.agents_at_once", Some(serde_json::json!(3))),
        ("you_decide", Some(serde_json::json!("within_limits"))),
        ("defaults.model", None),
    ];
    let edited = edit(team, &sets, None).unwrap();
    let folder = read("software-delivery", &edited, &software_delivery().1, &HARNESSES).unwrap();
    assert_eq!(folder.team.does, "Fixes the bugs on our board");
    assert_eq!(folder.team.limits.agents_at_once, 3);
    assert_eq!(folder.team.you_decide, YouDecide::WithinLimits);
    let before = read("software-delivery", team, &software_delivery().1, &HARNESSES).unwrap();
    assert_eq!(
        (folder.team.on, folder.team.body),
        (before.team.on, before.team.body),
        "what it did not name stays"
    );
    assert_eq!(
        edit(team, &[], None).map(|t| hash(&t)),
        edit(&edit(team, &[], None).unwrap(), &[], None).map(|t| hash(&t))
    );
}

/// A person's setting changes its own line: their comments, order and
/// words elsewhere stay as they wrote them.
#[test]
fn a_setting_changes_its_line_and_keeps_the_persons_comments() {
    let text = "---\nname: w   # the team's name\n# Who decides\nauto_coach: false  # off for now\n\
                    limits:\n  agents_at_once: 2   # the Mac is small\n---\n\nWords.\n";
    let sets = [
        ("auto_coach", Some(serde_json::json!(true))),
        ("auto_eval", Some(serde_json::json!(true))),
    ];
    let edited = edit(text, &sets, None).unwrap();
    assert_eq!(
        edited,
        "---\nname: w   # the team's name\n# Who decides\nauto_coach: true  # off for now\n\
             limits:\n  agents_at_once: 2   # the Mac is small\nauto_eval: true\n---\n\nWords.\n"
    );
    let out = edit(&edited, &[("auto_eval", None)], None).unwrap();
    assert!(!out.contains("auto_eval") && out.contains("# Who decides"), "{out}");
}

#[test]
fn an_edit_replaces_the_body_and_drops_a_mapping_it_emptied() {
    let text = "---\nname: w\ndoes: d\ndefaults:\n  harness: codex\n---\n\nOld words.\n";
    let edited = edit(text, &[("defaults.harness", None)], Some("New words. ")).unwrap();
    assert_eq!(edited, "---\nname: w\ndoes: d\n---\n\nNew words.\n");
    assert_eq!(edit("no frontmatter", &[], None), None);
}

#[test]
fn a_change_is_shown_file_by_file_with_its_lines_alone() {
    let diff = "diff --git a/.fab7/weaves/w/agents/pricer.md b/.fab7/weaves/w/agents/pricer.md\n\
                    index 1..2 100644\n--- a/.fab7/weaves/w/agents/pricer.md\n\
                    +++ b/.fab7/weaves/w/agents/pricer.md\n@@ -1,2 +1,2 @@\n ## Work\n-2. Find it.\n\
                    +2. Find it, and its page.\n@@ -9 +9 @@ last\n--- a rule\n+\n\
                    diff --git a/.fab7/weaves/w/new.md b/.fab7/weaves/w/new.md\nnew file mode 100644\n";
    let expected = serde_json::json!([
            {"file": "agents/pricer.md", "lines": [[" ", "## Work"], ["-", "2. Find it."],
                ["+", "2. Find it, and its page."], [" ", "⋯"], ["-", "-- a rule"], ["+", ""]]},
            {"file": "new.md", "lines": []}]);
    assert_eq!(edits(diff, "w"), expected);
    assert_eq!(edits("", "w"), serde_json::json!([]));
}

/// An agent that changes nothing says so, a coach is an agent of the team
/// that the lead never sends a step, and coaching on its own is off until
/// the person turns it on.
#[test]
fn a_read_only_agent_and_the_coach_read_and_are_checked() {
    let worker = |name: &str, extra: &str, exec: &str| {
        format!(
            "---\nname: {name}\n{extra}does: d\nexecution:\n  harness: codex\n{exec}output:\n  expect: e\n---\n"
        )
    };
    let files = [
        ("lead.md", worker("lead", "role: lead\n", "")),
        ("watcher.md", worker("watcher", "", "  changes: nothing\n")),
        ("builder.md", worker("builder", "", "")),
        ("coach.md", worker("coach", "role: coach\n", "")),
    ];
    let files: Vec<(&str, &str)> = files.iter().map(|(f, t)| (*f, t.as_str())).collect();
    let folder = read("w", ONE, &files, &HARNESSES).unwrap();
    let by = |n: &str| folder.agents.iter().find(|a| a.name == n).unwrap();
    assert_eq!(
        (by("watcher").execution.read_only, by("builder").execution.read_only),
        (true, false)
    );
    assert_eq!(by("coach").role, Some(Role::Coach));
    assert_eq!(folder.lead().unwrap().name, "lead", "a coach is no second lead");
    assert!(!folder.team.auto_coach, "off by default");
    let on = read("w", "---\nname: w\ndoes: d\nauto_coach: true\n---\n", &files, &HARNESSES);
    assert!(on.unwrap().team.auto_coach);

    let bad = worker("watcher", "", "  changes: little\n");
    let p =
        only(read("w", ONE, &[files[0], ("watcher.md", &bad), files[2]], &HARNESSES).unwrap_err());
    assert_eq!((p.check, p.file.as_str()), ("reads", "agents/watcher.md"));

    let second = worker("builder", "role: coach\n", "");
    let p = only(
        read("w", ONE, &[files[0], files[1], files[3], ("builder.md", &second)], &HARNESSES)
            .unwrap_err(),
    );
    assert_eq!((p.check, p.file.as_str()), ("coach", "agents/builder.md"));
    assert!(p.message.contains("second coach"), "{}", p.message);

    let alone = only(read("w", ONE, &[files[2], files[3]], &HARNESSES).unwrap_err());
    assert_eq!((alone.check, alone.file.as_str()), ("coach", "agents/coach.md"));

    let steps = "---\nname: w\ndoes: d\nsteps: [builder, coach]\n---\n";
    let p = only(read("w", steps, &files, &HARNESSES).unwrap_err());
    assert!(p.message.contains("'coach', which is no agent of this team that takes steps"));

    let team = &folder.team;
    assert_eq!(gate(team, by("coach"), Some(0), 0), Gate::Refused("coach"));
    assert_eq!(gate(team, by("builder"), Some(0), 0), Gate::Sent);
}

/// A run whose every step went to agents that change nothing ends done:
/// there is nothing to review.
#[test]
fn a_run_of_read_only_steps_needs_no_review() {
    let worker = |name: &str, exec: &str| {
        format!(
            "---\nname: {name}\ndoes: d\nexecution:\n  harness: codex\n{exec}output:\n  expect: e\n---\n"
        )
    };
    let (lead, watcher, builder) = (
            "---\nname: lead\nrole: lead\ndoes: d\nexecution:\n  harness: codex\noutput:\n  expect: e\n---\n".to_string(),
            worker("watcher", "  changes: nothing\n"),
            worker("builder", ""),
        );
    let files = [("lead.md", lead.as_str()), ("watcher.md", &watcher), ("builder.md", &builder)];
    let folder = read("w", ONE, &files, &HARNESSES).unwrap();
    assert!(folder.changes_nothing(&["watcher", "watcher"]));
    assert!(!folder.changes_nothing(&["watcher", "builder"]));
    assert!(
        !folder.changes_nothing(&["gone"]),
        "an agent no longer in the team may have changed things"
    );
    assert!(!folder.changes_nothing(&[]), "no step, no proof it changed nothing");
}

#[test]
fn a_files_hash_is_the_sha256_of_its_bytes() {
    assert_eq!(hash(""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_ne!(hash("a\n"), hash("a"));
}

#[test]
fn a_duration_is_written_as_it_reads() {
    for text in ["1m", "45m", "2h", "90m", "1d", "36h"] {
        assert_eq!(duration_text(parse_duration(text).unwrap()), text);
    }
}

#[test]
fn a_watch_says_only_the_lines_that_changed() {
    let last = "#601 assigned me\n#593 comments 7\n";
    assert!(changed_lines(last, last).is_empty(), "unchanged");
    let now = "#601 assigned me\n#593 comments 8\n#610 new\n";
    assert_eq!(changed_lines(last, now), ["+ #593 comments 8", "+ #610 new", "- #593 comments 7"]);
}
