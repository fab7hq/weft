//! The side pane: what one session has running, beside its conversation. Its
//! subagents, the commands it left running, what it waits for, and its own
//! list of steps.

use crate::session::{Doing, Done, How, Is, Kind, Listed, Running, Session};
use crate::sessions::next_when;
use crate::words::{fill, word};

/// The colour a row's mark is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Works,
    Waits,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub mark: &'static str,
    pub tone: Tone,
    pub name: String,
    /// Its name is a command.
    pub code: bool,
    /// How long it runs or ran, or when it comes. Empty when not known.
    pub time: String,
    /// What it does now, said last, or printed last.
    pub under: String,
    /// What stops this one alone, where its app can.
    pub stop: Option<String>,
    /// The subagent it is, whose conversation it opens.
    pub agent: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub title: String,
    pub rows: Vec<Row>,
}

/// The number on its button: the subagents and commands that run now.
pub fn runs_in(s: &Session) -> usize {
    s.running.iter().filter(|r| r.kind != Kind::Wake).count()
}

/// What the pane shows, a part with nothing in it left out. `offset` is the
/// distance from UTC, in milliseconds.
pub fn groups(s: &Session, now: i64, offset: i64) -> Vec<Group> {
    let of = |kind: Kind| s.running.iter().filter(move |r| r.kind == kind);
    let works = of(Kind::Agent).map(|r| Row {
        under: does(&r.doing),
        agent: Some(r.id.clone()),
        ..runs(r, "side.agent", now)
    });
    let over = s.done.iter().rev().map(over);
    let commands = of(Kind::Command).map(|r| Row {
        code: !r.name.trim().is_empty(),
        under: r.printed.clone(),
        ..runs(r, "side.command", now)
    });
    let waits = of(Kind::Wake).map(|r| Row {
        mark: "◆",
        tone: Tone::Waits,
        time: r.at.map(|at| next_when(at, now, offset)).unwrap_or_default(),
        ..runs(r, "side.timer", now)
    });
    let kept = s.list.iter().filter(|l| l.is != Is::Dropped).count().to_string();
    let done = s.list.iter().filter(|l| l.is == Is::Done).count().to_string();
    let parts = [
        (word("side.agents").to_string(), works.chain(over).collect::<Vec<_>>()),
        (word("side.commands").to_string(), commands.collect()),
        (word("side.waits").to_string(), waits.collect()),
        (fill("side.list", &[("n", &done), ("of", &kept)]), s.list.iter().map(step).collect()),
    ];
    let filled = parts.into_iter().filter(|(_, rows)| !rows.is_empty());
    filled.map(|(title, rows)| Group { title, rows }).collect()
}

/// A subagent of a session, by its id: what it is called, how it stands, and
/// whether it works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Child {
    pub name: String,
    pub said: String,
    pub works: bool,
}

pub fn child(s: &Session, id: &str, now: i64) -> Option<Child> {
    let of = |name: &str, key: &str, ms: i64, works| Child {
        name: named(name, "side.agent"),
        said: fill(key, &[("time", &span(ms))]),
        works,
    };
    if let Some(r) = s.running.iter().find(|r| r.kind == Kind::Agent && r.id == id) {
        return Some(of(&r.name, "side.is_working", now - r.since, true));
    }
    let d = s.done.iter().rev().find(|d| d.id == id)?;
    let how = match d.how {
        Some(How::Finished) => "side.is_finished",
        Some(How::Stopped) => "side.is_stopped",
        Some(How::Failed) => "side.is_failed",
        None => "side.is_over",
    };
    Some(of(&d.name, how, d.at - d.since, false))
}

fn runs(r: &Running, none: &str, now: i64) -> Row {
    Row {
        mark: "●",
        tone: Tone::Works,
        name: named(&r.name, none),
        code: false,
        time: span(now - r.since),
        under: String::new(),
        stop: r.stops.then(|| r.id.clone()),
        agent: None,
    }
}

fn over(d: &Done) -> Row {
    let (mark, tone, under) = match d.how {
        Some(How::Finished) => ("✓", Tone::Plain, d.said.clone()),
        Some(How::Failed) if d.said.is_empty() => {
            ("!", Tone::Failed, word("side.failed").to_string())
        }
        Some(How::Failed) => ("!", Tone::Failed, d.said.clone()),
        Some(How::Stopped) => ("□", Tone::Plain, word("side.stopped").to_string()),
        None => ("□", Tone::Plain, d.said.clone()),
    };
    let (name, time) = (named(&d.name, "side.agent"), span(d.at - d.since));
    Row { mark, tone, name, code: false, time, under, stop: None, agent: Some(d.id.clone()) }
}

fn step(l: &Listed) -> Row {
    let (mark, tone) = match l.is {
        Is::Done => ("✓", Tone::Plain),
        Is::Now => ("●", Tone::Works),
        Is::ToDo => ("–", Tone::Plain),
        Is::Dropped => ("✗", Tone::Plain),
    };
    let (time, under) = (String::new(), String::new());
    Row { mark, tone, name: l.text.clone(), code: false, time, under, stop: None, agent: None }
}

/// The first line of its name, or what it is when its app gave none.
fn named(name: &str, none: &str) -> String {
    name.trim().lines().next().unwrap_or(word(none)).to_string()
}

fn does(doing: &Option<Doing>) -> String {
    match doing {
        Some(Doing::Thinking { .. }) => word("session.now_thinking").into(),
        Some(Doing::Writing { .. }) => word("session.now_writing").into(),
        Some(Doing::Tool { tool, arg, .. }) => format!("{tool} {arg}").trim().into(),
        None => String::new(),
    }
}

/// How long something took or takes: `40 s`, `4 min`, `1 h 5 min`.
fn span(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    let min = s / 60;
    match (s, min) {
        (0..60, _) => fill("session.now_seconds", &[("n", &s.to_string())]),
        (_, 0..60) => fill("side.minutes", &[("n", &min.to_string())]),
        _ => fill("side.hours", &[("h", &(min / 60).to_string()), ("n", &(min % 60).to_string())]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_has_a_part_for_each_thing_that_is_there_and_guesses_nothing_its_app_left_out() {
        let now = 1_767_268_800_000; // 2026-01-01 12:00 UTC
        assert_eq!(groups(&Session::default(), now, 0), []);
        let run = |id: &str, kind, since| Running::new(id.into(), kind, String::new(), since);
        let done = |name: &str, how, said: &str| Done {
            id: name.into(),
            name: name.into(),
            since: 0,
            at: 5_000,
            how,
            said: said.into(),
        };
        let listed = |text: &str, is| Listed { text: text.into(), is };
        let s = Session {
            running: vec![
                run("w", Kind::Wake, now),
                Running { printed: "ok".into(), ..run("c", Kind::Command, now - 61_000) },
                Running {
                    doing: Some(Doing::Thinking { since: now }),
                    stops: true,
                    ..run("a", Kind::Agent, now - 3_700_000)
                },
            ],
            done: vec![
                done("one", None, ""),
                done("two", Some(How::Stopped), "half"),
                done("three", Some(How::Failed), ""),
            ],
            list: vec![listed("a", Is::Done), listed("b", Is::Dropped), listed("c", Is::ToDo)],
            ..Default::default()
        };
        assert_eq!(runs_in(&s), 2);
        let said = |r: &Row| {
            let stop = r.stop.as_deref().unwrap_or_default();
            [r.mark, &r.name, &r.time, &r.under, stop].join("|")
        };
        let all: Vec<(String, Vec<String>)> = groups(&s, now, 0)
            .into_iter()
            .map(|g| (g.title, g.rows.iter().map(said).collect()))
            .collect();
        let part = |title: &str, rows: &[&str]| {
            (title.to_string(), rows.iter().map(|r| r.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(
            all,
            [
                part(
                    "Sub Agents",
                    &[
                        "●|Sub agent|1 h 1 min|Thinking|a",
                        "!|three|5 s|Failed|",
                        "□|two|5 s|Stopped|",
                        "□|one|5 s||",
                    ]
                ),
                part("Commands", &["●|A command|1 min|ok|"]),
                part("Waiting for", &["◆|Its timer|||"]),
                part("Its list · 1 of 2", &["✓|a|||", "✗|b|||", "–|c|||"]),
            ]
        );
    }

    #[test]
    fn a_wake_says_its_time_of_day_and_its_day_when_that_is_not_today() {
        let now = 1_767_268_800_000;
        let wake = |at| Session {
            running: vec![Running {
                at: Some(at),
                ..Running::new("w".into(), Kind::Wake, "Look again".into(), now)
            }],
            ..Default::default()
        };
        let time = |s: &Session| groups(s, now, 0)[0].rows[0].time.clone();
        assert_eq!(time(&wake(now + 9_000_000)), "14:30");
        assert_eq!(time(&wake(now + 20 * 3_600_000)), "Tomorrow 08:00");
    }

    #[test]
    fn a_subagent_says_how_it_stands_until_nothing_is_told_of_it() {
        let run = |id: &str, kind| Running::new(id.into(), kind, "Look\nround".into(), 0);
        let done = |id: &str, how| Done {
            id: id.into(),
            name: String::new(),
            since: 0,
            at: 120_000,
            how,
            said: String::new(),
        };
        let s = Session {
            running: vec![run("a", Kind::Agent), run("b", Kind::Command)],
            done: vec![done("c", Some(How::Stopped)), done("d", None)],
            ..Session::default()
        };
        let of = |id| child(&s, id, 130_000).map(|c| (c.name, c.said, c.works));
        let is = |name: &str, said: &str, works| Some((name.into(), said.into(), works));
        assert_eq!(of("a"), is("Look", "working · 2 min", true));
        assert_eq!(of("b"), None, "a command has no conversation");
        assert_eq!(of("c"), is("Sub agent", "stopped · 2 min", false));
        assert_eq!(of("d"), is("Sub agent", "ended · 2 min", false));
        assert_eq!(of("e"), None);
    }
}
