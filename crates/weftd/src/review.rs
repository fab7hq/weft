//! A session or a team's item as RingFrame reviews it: what it has to
//! satisfy, what was said and run, from the harnesses' own transcripts, and
//! the files that are its own. Read when an Eval is opened or its line is
//! shown, never kept.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ringframe::api;
use weft_core::conversation::{Conversation, Item, Kind};
use weft_core::own::{Turn, Unit, Words};
use weft_core::turns::stamp;

use crate::units::{Units, prompt_digest};

/// Where each harness keeps its sessions' transcripts, and the sessions whose
/// harness told their past itself.
#[derive(Default)]
pub struct Transcripts {
    pub kept: HashMap<String, (Conversation, PathBuf)>,
    /// The folder of each session that is in another account's.
    pub homes: HashMap<String, PathBuf>,
    pub told: HashMap<(String, String), Vec<Item>>,
}

impl Transcripts {
    /// All that was said and run in a session, oldest first.
    fn items(&self, of: &(String, String)) -> Option<Vec<Item>> {
        if let Some(told) = self.told.get(of) {
            return Some(told.clone());
        }
        let (harness, session) = of;
        let (map, own) = self.kept.get(harness)?;
        let home = self.homes.get(session).unwrap_or(own);
        let file = crate::conversation::file(map, home, session)?;
        Some(map.read(&std::fs::read(file).ok()?, 0).ok()?.items)
    }
}

/// The sessions that [`of`] reads for this unit, each with a folder of its.
pub fn sessions(units: &Units, id: &str) -> Vec<((String, String), PathBuf)> {
    let Some(unit) = units.get(id) else { return Vec::new() };
    let leads = unit.led.iter().filter_map(|(lead, _)| units.get(lead));
    let all = std::iter::once(unit).chain(leads);
    let each = all.flat_map(|u| u.sessions.iter().map(|s| (s.clone(), u.project.clone())));
    each.collect::<std::collections::BTreeMap<_, _>>().into_iter().collect()
}

/// A session up to the end of its last finished turn, or an item as it was
/// when it was said ready; none before that.
pub fn of(units: &Units, id: &str, transcripts: &Transcripts) -> Option<api::Unit> {
    let unit = units.get(id)?;
    let mut out = begun(units, unit)?;
    if unit.item {
        asked(&mut out, units, unit, transcripts);
    }
    let mut items = HashMap::new();
    for session in &unit.sessions {
        match transcripts.items(session) {
            Some(read) => drop(items.insert(session, read)),
            None => out.gaps.push(format!(
                "What was said in {} session {} could not be read.",
                session.0, session.1
            )),
        }
    }
    for session in &unit.sessions {
        let mut turns: Vec<(&Turn, bool)> = units
            .all()
            .flat_map(|u| u.turns.iter().map(move |t| (t, u.id == unit.id)))
            .filter(|(t, _)| t.session == *session)
            .collect();
        turns.sort_by_key(|(t, _)| t.from);
        let mut said = items.remove(session).unwrap_or_default();
        // A team's agent may have worked for others before.
        said.retain(|i| !unit.item || !before(i, unit.began));
        let earlier = |i: &Item| i.kind == Kind::Agent && before(i, unit.began);
        if !unit.item && said.iter().any(earlier) {
            out.gaps.push(format!(
                "{} session {} began before Weft saw it: what it changed until {} is not known.",
                session.0,
                session.1,
                stamp(unit.began as i64)
            ));
        }
        add(&mut out, &said, &turns, unit);
    }
    // What a team is for stood before anything was said to it.
    let first = out.messages.iter().map(|m| m.at.clone()).min();
    let need = out.messages.first_mut().filter(|m| unit.item && m.by == "team");
    if let (Some(need), Some(at)) = (need, first) {
        need.at = at;
    }
    out.messages.sort_by(|a, b| a.at.cmp(&b.at));
    out.replies.sort_by(|a, b| a.at.cmp(&b.at));
    out.checks.sort_by(|a, b| a.at.cmp(&b.at));
    Some(out)
}

/// Where the stretch of a lead's session began that led to what it asked
/// for at `at`: what the person says to it after it has sent a step is for
/// the one it sends next.
fn since(units: &Units, lead: &Unit, at: u64) -> u64 {
    let led = |t: &&Turn| {
        let here = |(session, asked): &(String, u64)| {
            *session == lead.id && (t.from..=t.to).contains(asked)
        };
        units.all().flat_map(|u| &u.led).any(here)
    };
    lead.turns.iter().filter(|t| t.to < at).filter(led).map(|t| t.to).max().unwrap_or(0)
}

/// What an item has to satisfy, as its team's need and the person said it,
/// and what its lead and its agents said of it.
fn asked(out: &mut api::Unit, units: &Units, item: &Unit, transcripts: &Transcripts) {
    let mut put = |w: &Words| {
        let said = api::Said { at: stamp(w.at as i64), by: w.by.clone(), text: w.text.clone() };
        if w.asked { &mut out.messages } else { &mut out.replies }.push(said);
    };
    item.words.iter().for_each(&mut put);
    let mut heard = item.words.iter().any(|w| w.asked && w.by != "team");
    let (mut stretches, mut unread) = (std::collections::BTreeSet::new(), Vec::new());
    for (session, at) in &item.led {
        let Some(lead) = units.get(session) else { continue };
        let from = since(units, lead, *at);
        let within = |t: u64| from < t && t <= *at;
        let first = stretches.insert((session, from));
        for w in lead.words.iter().filter(|w| within(w.at) && first) {
            heard |= w.asked;
            put(w);
        }
        for said in &lead.sessions {
            let Some(items) = transcripts.items(said) else {
                unread.push(said);
                continue;
            };
            let before = item.led.iter().filter(|l| l.0 == *session && l.1 < *at);
            let before = before.filter(|l| since(units, lead, l.1) == from).map(|l| l.1).max();
            for i in items.iter().filter(|i| i.kind == Kind::Person) {
                let (Some(t), Some(text)) = (i.at, &i.text) else { continue };
                let new = from < until(t) as u64 && t as u64 <= *at;
                let new = new && before.is_none_or(|b| t as u64 > b);
                if let Some(text) = persons(lead, text).filter(|_| new) {
                    heard = true;
                    put(&Words { at: t as u64, by: "person".into(), text, asked: true });
                }
            }
        }
    }
    unread.sort();
    unread.dedup();
    out.gaps.extend(unread.iter().map(|(harness, session)| {
        format!("What the team's lead was told in {harness} session {session} could not be read.")
    }));
    if !heard && !item.led.is_empty() {
        out.gaps.push(
            "What the lead started this for is not known: nobody asked it for this in words."
                .into(),
        );
    }
    let also = |u: &&Unit| {
        let same = |(session, at): &(String, u64)| {
            let lead = units.get(session);
            lead.is_some_and(|l| stretches.contains(&(session, since(units, l, *at))))
        };
        u.item && u.id != item.id && u.led.iter().any(same)
    };
    match units.all().filter(also).count() {
        0 => {}
        n => out.gaps.push(format!(
            "The lead started {n} more of what the person said to it: a part may be theirs."
        )),
    }
}

/// A unit's start, its cutoff and its files, with nothing said yet.
fn begun(units: &Units, unit: &Unit) -> Option<api::Unit> {
    let cutoff = match unit.item {
        true => unit.ready?,
        false => unit.turns.iter().map(|t| t.to).max()?,
    };
    let others = |p: &PathBuf| {
        let too = |u: &Unit| u.files.get(p).is_some_and(|at| *at >= unit.began);
        units.all().any(|u| u.id != unit.id && too(u))
    };
    let shown = |p: &Path| p.strip_prefix(&unit.project).unwrap_or(p).display().to_string();
    let files = unit.files.keys().map(|p| api::OwnFile { path: shown(p), shared: others(p) });
    let start = unit.files.keys().filter_map(|p| {
        Some(api::StartFile { path: shown(p), content: units.start_content(unit, p)? })
    });
    let home = unit.commits.iter().filter(|(top, _)| unit.project.starts_with(top));
    let home = home.max_by_key(|(top, _)| top.as_os_str().len());
    let unknown = unit.not_held.iter().filter(|p| unit.files.contains_key(*p));
    Some(api::Unit {
        kind: if unit.item { api::Kind::Item } else { api::Kind::Session },
        id: unit.id.clone(),
        harness_sessions: unit.sessions.iter().map(|(_, s)| s.clone()).collect(),
        start: api::Start { commit: home.and_then(|(_, c)| c.clone()), files: start.collect() },
        cutoff: stamp(cutoff as i64),
        messages: Vec::new(),
        replies: Vec::new(),
        files: files.collect(),
        unattributed: unit.doubt.keys().map(|p| shown(p)).collect(),
        checks: Vec::new(),
        gaps: unknown
            .map(|p| format!("{} already held changes that were not kept.", shown(p)))
            .collect(),
    })
}

fn before(i: &Item, began: u64) -> bool {
    i.at.is_some_and(|at| until(at) < began as i64)
}

/// The last moment that a time may mean: some harnesses write whole seconds.
fn until(at: i64) -> i64 {
    if at % 1000 == 0 { at + 999 } else { at }
}

/// The person's own words of a message in the unit's session: none where Weft
/// wrote it, and without what a step sent with them.
fn persons(unit: &Unit, text: &str) -> Option<String> {
    if unit.told.contains(&prompt_digest(text)) {
        return None;
    }
    let sent = unit.said.iter().rev().find_map(|s| s.is(text));
    Some(sent.unwrap_or_else(|| text.to_string()))
}

/// Put what was said in one session with the unit, where the turn it was said
/// in is the unit's own. A message comes before its turn begins, and a reply
/// after.
fn add(out: &mut api::Unit, said: &[Item], turns: &[(&Turn, bool)], unit: &Unit) {
    let mut last = 0;
    for i in said {
        let at = i.at.unwrap_or(last);
        last = at;
        let of = match i.kind {
            Kind::Person => turns.iter().find(|(t, _)| t.to as i64 >= at),
            _ => {
                let begun = turns.iter().rev().find(|(t, _)| t.from as i64 <= until(at));
                begun.or(turns.first())
            }
        };
        if !of.is_some_and(|(_, own)| *own) {
            continue;
        }
        let text = i.text.clone().filter(|t| !t.trim().is_empty());
        let says = |by: &str, text| api::Said { at: stamp(at), by: by.into(), text };
        match i.kind {
            Kind::Person => {
                let words = text.and_then(|t| persons(unit, &t));
                out.messages.extend(words.map(|w| says("person", w)));
            }
            Kind::Agent => out.replies.extend(text.map(|t| says("agent", t))),
            Kind::Step => out.checks.extend(i.command.clone().map(|command| {
                let settles = |o: &&Item| o.kind == Kind::Outcome && o.call == i.call;
                let later = || said.iter().find(settles).filter(|_| i.call.is_some())?.failed;
                let failed = i.failed.or_else(later);
                let outcome = failed.map(|f| if f { "failed" } else { "succeeded" }.to_string());
                api::RanCheck { at: stamp(at), command, outcome, tree: None }
            })),
            Kind::Outcome => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use weft_core::steps::Said;

    use super::*;

    fn turn(from: u64, to: u64) -> Turn {
        Turn { session: ("h".into(), "s".into()), from, to }
    }

    /// The bench of a session that began at 5000: its units, its transcript
    /// and the project.
    struct Bench {
        dir: tempfile::TempDir,
        units: Units,
    }

    impl Bench {
        fn new(units: &[Unit]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            for u in units {
                let at = dir.path().join("units").join(&u.id);
                std::fs::create_dir_all(&at).unwrap();
                std::fs::write(at.join("unit.json"), serde_json::to_string(u).unwrap()).unwrap();
            }
            let units = Units::new(dir.path().join("units"));
            Bench { dir, units }
        }

        fn review(&self, lines: &[(&str, i64, &str)]) -> api::Unit {
            self.reviewed("a", lines)
        }

        fn reviewed(&self, id: &str, lines: &[(&str, i64, &str)]) -> api::Unit {
            let map = serde_json::json!({
                "verified": "", "path": "", "find": "{session}.jsonl", "time": "at",
                "person": {"when": {"type": "person"}, "text": "text"},
                "agent": {"when": {"type": "agent"}, "text": "text"},
                "steps": {"when": {"type": "tool"}, "tool": "type", "input": "text", "call": "text"},
                "outcomes": {"when": {"type": ["ok", "bad"]}, "call": "text",
                             "failed": {"type": "bad"}},
                "commands": ["tool"],
            });
            let line = |(kind, at, text): &(&str, i64, &str)| {
                serde_json::json!({"type": kind, "at": stamp(*at), "text": text}).to_string() + "\n"
            };
            let text: String = lines.iter().map(line).collect();
            std::fs::write(self.dir.path().join("s.jsonl"), text).unwrap();
            let map = Conversation::of(&map).unwrap();
            let all = [("h".to_string(), (map, self.dir.path().to_path_buf()))];
            of(&self.units, id, &Transcripts { kept: all.into(), ..Default::default() }).unwrap()
        }
    }

    fn unit(id: &str, turns: &[Turn]) -> Unit {
        let sessions = vec![("h".into(), "s".into())];
        let project = "/p".into();
        Unit {
            id: id.into(),
            began: 5000,
            sessions,
            project,
            turns: turns.into(),
            ..Default::default()
        }
    }

    fn texts(said: &[api::Said]) -> Vec<&str> {
        said.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn a_session_is_what_was_said_and_run_in_its_own_finished_turns() {
        let item_s = Unit { item: true, ..unit("i", &[turn(7000, 7900)]) };
        let b = Bench::new(&[unit("a", &[turn(5010, 6000), turn(8010, 9000)]), item_s]);
        let got = b.review(&[
            ("person", 5005, "Fix it."),
            ("tool", 5100, "make test"),
            ("ok", 5200, "make test"),
            ("agent", 5900, "Fixed."),
            ("person", 6990, "A step of a team's."),
            ("agent", 7800, "The step's report."),
            ("person", 8001, "Once more."),
            ("tool", 8100, "make lint"),
            ("bad", 8200, "make lint"),
            ("agent", 8000, "In whole seconds."),
            ("person", 9500, "Not finished."),
        ]);
        assert_eq!(texts(&got.messages), ["Fix it.", "Once more."]);
        assert_eq!(texts(&got.replies), ["Fixed.", "In whole seconds."]);
        let ran = |c: &api::RanCheck| format!("{} {}", c.command, c.outcome.as_deref().unwrap());
        let ran: Vec<String> = got.checks.iter().map(ran).collect();
        assert_eq!(ran, ["make test succeeded", "make lint failed"]);
        assert_eq!(got.cutoff, stamp(9000));
        assert_eq!(got.gaps, Vec::<String>::new());
    }

    fn words(at: u64, by: &str, text: &str, asked: bool) -> Words {
        Words { at, by: by.into(), text: text.into(), asked }
    }

    /// The bench of an item `a`, whose lead is the session `lead`.
    fn item(led: &[u64]) -> Unit {
        let led = led.iter().map(|at| ("lead".to_string(), *at)).collect();
        let words = vec![
            words(5000, "team", "Keep the docs right.", true),
            words(5000, "lead", "Write plan.txt.", false),
        ];
        Unit { item: true, sessions: Vec::new(), ready: Some(9000), led, words, ..unit("a", &[]) }
    }

    #[test]
    fn an_item_answers_to_its_team_and_to_what_the_person_said_for_it() {
        let a = item(&[5000, 8500]);
        let mut lead = unit("lead", &[turn(1000, 2000), turn(3000, 4000), turn(4500, 6000)]);
        lead.told = [prompt_digest("[weave docs] 1 updates\n- done")].into();
        lead.words = vec![words(8050, "team", "Look at what is stale.", true)];
        let earlier = Unit { led: vec![("lead".into(), 1500)], ..item(&[]) };
        let b = Bench::new(&[a, lead, Unit { id: "e".into(), ..earlier }]);
        let got = b.review(&[
            ("person", 900, "Another item."),
            ("person", 2900, "Plan the release."),
            ("person", 4400, "With dates."),
            ("person", 8000, "[weave docs] 1 updates - done"),
            ("person", 8100, "In UTC."),
            ("person", 8800, "How is it going?"),
        ]);
        let said = [
            "Keep the docs right.",
            "Plan the release.",
            "With dates.",
            "Look at what is stale.",
            "In UTC.",
        ];
        assert_eq!(texts(&got.messages), said);
        assert_eq!(texts(&got.replies), ["Write plan.txt."]);
        assert_eq!((got.kind, got.cutoff), (api::Kind::Item, stamp(9000)));
        assert_eq!(got.gaps, Vec::<String>::new());
    }

    #[test]
    fn an_item_says_when_its_goal_is_not_known_or_is_shared() {
        let other = Unit { id: "b".into(), ..item(&[5500]) };
        let b = Bench::new(&[item(&[5000]), other, unit("lead", &[turn(4500, 6000)])]);
        let got = b.review(&[]);
        assert_eq!(got.gaps.len(), 2, "{:?}", got.gaps);
        assert!(got.gaps[0].contains("nobody asked"), "{:?}", got.gaps);
        assert!(got.gaps[1].contains("started 1 more"), "{:?}", got.gaps);
    }

    #[test]
    fn an_item_holds_what_was_said_to_its_agents_and_not_what_weft_wrote_them() {
        let mut a = item(&[]);
        a.sessions = vec![("h".into(), "s".into())];
        a.turns = vec![turn(6000, 7000)];
        a.told = [prompt_digest("Write plan.txt. [step 1]")].into();
        let got = Bench::new(&[a]).review(&[
            ("agent", 1000, "Long ago."),
            ("person", 5990, "Write plan.txt. [step 1]"),
            ("person", 6500, "Name the owner too."),
            ("agent", 6900, "Written."),
        ]);
        assert_eq!(texts(&got.messages), ["Keep the docs right.", "Name the owner too."]);
        assert_eq!(texts(&got.replies), ["Write plan.txt.", "Written."]);
    }

    /// A step's command and rules are Weft's, not what the person asked for.
    #[test]
    fn a_review_reads_the_words_of_a_step_and_not_its_rules() {
        use weft_core::steps::{Step, Stepped};
        let sent = Stepped {
            step: Step::Implement,
            command: "/goal".into(),
            rules: vec!["Do one step at a time.".into()],
        };
        let (session, lead) = ("Fix the login.", "Ship the docs.");
        let whole = |words: &str| sent.whole(words);
        let said = |words: &str| {
            vec![Said { words: words.into(), sent: Some(sent.clone()), files: Vec::new(), at: 0 }]
        };

        let mut own = unit("s", &[turn(1000, 2000)]);
        own.said = said(session);
        let got = Bench::new(&[own]).reviewed("s", &[("person", 900, &whole(session))]);
        assert_eq!(texts(&got.messages), [session]);

        let mut leads = unit("lead", &[turn(1000, 9000)]);
        leads.said = said(lead);
        let got = Bench::new(&[item(&[5000]), leads]).review(&[("person", 900, &whole(lead))]);
        assert_eq!(texts(&got.messages), ["Keep the docs right.", lead]);
    }

    #[test]
    fn an_item_is_nothing_to_review_until_it_is_ready() {
        let b = Bench::new(&[Unit { ready: None, ..item(&[]) }]);
        assert_eq!(of(&b.units, "a", &Transcripts::default()), None);
    }

    #[test]
    fn what_weft_did_not_see_is_said() {
        let mut a = unit("a", &[turn(5010, 6000)]);
        a.sessions.push(("h".into(), "gone".into()));
        a.files = [("/p/own.txt".into(), 5500), ("/p/both.txt".into(), 5500)].into();
        a.not_held = ["/p/own.txt".into()].into();
        a.doubt = [("/p/whose.txt".into(), 5500)].into();
        let b = Unit { files: [("/p/both.txt".into(), 5600)].into(), ..unit("b", &[]) };
        let old = Unit { files: [("/p/own.txt".into(), 4000)].into(), ..unit("c", &[]) };
        let got = Bench::new(&[a, b, old]).review(&[
            ("person", 1000, "Long ago."),
            ("agent", 2000, "Done then."),
            ("person", 5005, "Again."),
        ]);
        assert_eq!(texts(&got.messages), ["Long ago.", "Again."]);
        let files: Vec<_> = got.files.iter().map(|f| (f.path.as_str(), f.shared)).collect();
        assert_eq!(files, [("both.txt", true), ("own.txt", false)]);
        assert_eq!(got.unattributed, ["whose.txt"]);
        let gap = |part: &str| assert!(got.gaps.iter().any(|g| g.contains(part)), "{:?}", got.gaps);
        gap("own.txt already held");
        gap("h session gone could not");
        gap("h session s began before");
        assert_eq!(got.gaps.len(), 3);
    }
}
