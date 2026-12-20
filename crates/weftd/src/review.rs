//! A session as RingFrame reviews it: its person's messages, what it said and
//! ran, from its harness's own transcripts, and the files that are its own.
//! Read when an Eval is opened or its line is shown, never kept.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ringframe::api;
use weft_core::conversation::{Conversation, Item, Kind};
use weft_core::own::{Turn, Unit};
use weft_core::turns::stamp;

use crate::units::Units;

/// Where each harness keeps its sessions' transcripts.
pub struct Transcripts(pub HashMap<String, (Conversation, PathBuf)>);

impl Transcripts {
    /// All that was said and run in a session, oldest first.
    fn items(&self, (harness, session): &(String, String)) -> Option<Vec<Item>> {
        let (map, home) = self.0.get(harness)?;
        let file = crate::conversation::file(map, home, session, None)?;
        Some(map.read(&std::fs::read(file).ok()?, 0).ok()?.items)
    }
}

/// A session up to the end of its last finished turn; none when it has none.
pub fn session(units: &Units, id: &str, transcripts: &Transcripts) -> Option<api::Unit> {
    let unit = units.get(id).filter(|u| !u.item)?;
    let mut out = begun(units, unit)?;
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
        let said = items.remove(session).unwrap_or_default();
        if said.iter().any(|i| i.kind == Kind::Agent && before(i, unit.began)) {
            out.gaps.push(format!(
                "{} session {} began before Weft saw it: what it changed until {} is not known.",
                session.0,
                session.1,
                stamp(unit.began as i64)
            ));
        }
        add(&mut out, &said, &turns);
    }
    out.messages.sort_by(|a, b| a.at.cmp(&b.at));
    out.replies.sort_by(|a, b| a.at.cmp(&b.at));
    out.checks.sort_by(|a, b| a.at.cmp(&b.at));
    Some(out)
}

/// A unit's start, its cutoff and its files, with nothing said yet.
fn begun(units: &Units, unit: &Unit) -> Option<api::Unit> {
    let cutoff = unit.turns.iter().map(|t| t.to).max()?;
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

/// Put what was said in one session with the unit, where the turn it was said
/// in is the unit's own. A message comes before its turn begins, and a reply
/// after.
fn add(out: &mut api::Unit, said: &[Item], turns: &[(&Turn, bool)]) {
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
        let says = |by: &str| text.map(|text| api::Said { at: stamp(at), by: by.into(), text });
        match i.kind {
            Kind::Person => out.messages.extend(says("person")),
            Kind::Agent => out.replies.extend(says("agent")),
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
            session(&self.units, "a", &Transcripts(all.into())).unwrap()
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
