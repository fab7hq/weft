//! The Eval view: what an Eval leaves for the person, one item per line.
//!
//! "To look at" comes first: a question carried from an earlier Seal the
//! person was not sure at, then each change nothing asked for and each
//! requirement the change does not meet, then what the readings could not
//! settle. "Settled" follows: each requirement the change meets, and the
//! changes the Asks explain, gathered in one line. Each item opens to its own
//! detail, in plain words: what it is, why it is here, how sure the readings
//! are as one dot per reading, what the agent said of it, and the lines that
//! show it.
//!
//! Built from RingFrame's own files and never re-judged: a closed Eval's items
//! are its record's; while one runs, the readings in so far settle each item
//! the way RingFrame will, and an item being read again says so. What an item
//! means is decided here; the clients only draw it.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::words::{fill, word};

mod items;
mod payload;
mod settle;
mod sources;
#[cfg(test)]
mod tests;

use items::*;
pub use payload::*;
use settle::*;
use sources::*;

/// What an item is, by the shape and colour it is drawn with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A question the person was not sure at, at an earlier Seal: ↺ teal.
    Before,
    /// A change nothing asked for, a requirement not met, or a change against
    /// one of the person's decisions: ■ amber.
    #[default]
    Look,
    /// The readings differ on it: ◆ blue.
    Unsettled,
    /// No reading could tell: ? in the text's colour.
    Unchecked,
    /// ● grey.
    Settled,
}

impl Kind {
    pub fn mark(self) -> &'static str {
        match self {
            Kind::Before => "↺",
            Kind::Look => "■",
            Kind::Unsettled => "◆",
            Kind::Unchecked => "?",
            Kind::Settled => "●",
        }
    }

    /// What it is, in words: the start of its detail's first line.
    pub fn words(self) -> &'static str {
        word(match self {
            Kind::Before => "eval_view.kind.before",
            Kind::Look => "eval_view.kind.look",
            Kind::Unsettled => "eval_view.kind.unsettled",
            Kind::Unchecked => "eval_view.kind.unchecked",
            Kind::Settled => "eval_view.kind.settled",
        })
    }

    /// Listed under "To look at".
    pub fn to_look_at(self) -> bool {
        !matches!(self, Kind::Unchecked | Kind::Settled)
    }
}

/// What one reading said of an item, in plain words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Read {
    /// `First read`, `Second read`, `Third read`.
    pub who: String,
    pub said: String,
}

/// One line of the list, and its detail.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Item {
    /// `w|<unit>`, `r|<requirement>`, `c|<decision>`, `check|<command>`, or
    /// `settled|<what>` for the changes gathered in one line.
    pub key: String,
    pub kind: Kind,
    /// The line in the list.
    pub text: String,
    /// How many things it stands for: 1, or the changes it gathers.
    #[serde(default)]
    pub count: usize,
    /// One per reading, filled when that reading agrees with the result.
    #[serde(default)]
    pub dots: Vec<bool>,
    /// It is being read again: no dots yet.
    #[serde(default)]
    pub again: bool,
    /// The detail's first line, after the mark.
    #[serde(default)]
    pub head: String,
    /// The detail's sentence.
    #[serde(default)]
    pub big: String,
    /// Why it is here, a sentence each.
    #[serde(default)]
    pub why: Vec<String>,
    /// How sure, beside the dots: `read twice, both agree`.
    #[serde(default)]
    pub sure: String,
    /// What the agent said of it, in its own words.
    #[serde(default)]
    pub said: Option<String>,
    /// The check that would settle it.
    #[serde(default)]
    pub check: Option<String>,
    /// The changes whose lines show it, by window id.
    #[serde(default)]
    pub windows: Vec<String>,
    /// What each reading said of it.
    #[serde(default)]
    pub reads: Vec<Read>,
    /// The rule of the project it goes against, or that explained it before
    /// and has changed since.
    #[serde(default)]
    pub rule: Option<Rule>,
    /// The lines the change took out of a test, as they stood.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gone: Vec<String>,
}

/// Why an Eval ended with nothing read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Failed {
    /// The harness that read.
    pub reader: String,
    /// It answered, and no answer checked; else it gave none.
    pub refused: bool,
    /// How many lines it had to read, when that is known.
    #[serde(default)]
    pub lines: Option<u64>,
    /// The same in words, a sentence each.
    #[serde(default)]
    pub said: Vec<String>,
}

impl Failed {
    /// As the `eval.failed` of the record says it.
    fn of(data: &Value) -> Failed {
        let failed = Failed {
            reader: s(&data["reader"], "host"),
            refused: s(data, "why") == "refused",
            lines: data["size"]["lines"].as_u64(),
            said: Vec::new(),
        };
        let reader = failed.reader.clone();
        failed.by(&reader)
    }

    /// Said of the reader by its title.
    pub fn by(mut self, title: &str) -> Failed {
        let key = match self.refused {
            true => "eval_view.failed_refused",
            false => "eval_view.failed_no_answer",
        };
        self.said = vec![fill(key, &[("harness", title)])];
        let size = self.lines.map(|n| fill("eval_view.failed_size", &[("n", &thousands(n))]));
        self.said.extend(size);
        self
    }
}

/// `10412` as `10,412`.
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A rule an item names: where it is written, and its words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Rule {
    /// `AGENTS.md`, or `docs/security.md, as it was on 10 Nov`.
    pub label: String,
    pub quote: String,
}

/// The changes cited, by window id, with the words quoted from each. A
/// command, a reply or a file may be cited instead: no change shows those.
fn cited(of: &Value) -> impl Iterator<Item = (String, String)> {
    let windows = list(of, "citations").iter().filter(|c| c["window"].is_string());
    windows.map(|c| (s(c, "window"), s(c, "quote")))
}

/// A rule's file as the person reads it: `./AGENTS.md@3f2a…` is `AGENTS.md`,
/// `api/docs/rules.md@…` stays `api/docs/rules.md`.
fn rule_file(source: &str) -> String {
    let path = source.rsplit_once('@').map_or(source, |(p, _)| p);
    path.strip_prefix("./").unwrap_or(path).to_string()
}

/// A change an item points at: its file, and the words the readings quoted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub id: String,
    pub path: String,
    pub quotes: Vec<String>,
}

/// A fault, for a follow-up's words: a requirement not met, or a change
/// nothing asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fault {
    pub requirement: bool,
    /// A requirement's text, or a change's file.
    pub what: String,
    /// Why, as the reading that decided it said.
    pub why: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Light {
    Done,
    /// Under way: drawn breathing.
    Now,
    Next,
}

/// One step of an Eval, in quiet text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lit {
    pub name: String,
    pub light: Light,
    /// Its words, as a key of `words.json`.
    #[serde(default)]
    pub key: String,
}

/// A running Eval's progress: one ring with an arc per reading, and its steps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    /// The readings, up to three: each in, under way, or still to come.
    pub arcs: Vec<Light>,
    /// Inside the ring: `2nd read`, and under it `reading`.
    pub label: String,
    pub note: String,
    pub steps: Vec<Lit>,
    /// How many of the items to read have a reading in, of how many.
    #[serde(default)]
    pub reads: (usize, usize),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct EvalView {
    pub eval_id: String,
    /// The work it is of, by its first Ask's title.
    #[serde(default)]
    pub title: String,
    /// The harness whose work it is, when that is known.
    #[serde(default)]
    pub agent: String,
    /// The record is written: every item below is final.
    pub closed: bool,
    /// "To look at" first, then "Settled".
    #[serde(default)]
    pub items: Vec<Item>,
    /// The changes the items point at.
    #[serde(default)]
    pub windows: Vec<Window>,
    #[serde(default)]
    pub faults: Vec<Fault>,
    /// How many questions the Seal asks.
    #[serde(default)]
    pub questions: usize,
    /// The harnesses that read it.
    #[serde(default)]
    pub readers: Vec<String>,
    /// While it runs.
    #[serde(default)]
    pub progress: Option<Progress>,
    /// While it runs, before the first reading is in: the rest of the list
    /// comes with it.
    #[serde(default)]
    pub waiting: bool,
    /// The checks an earlier RingFrame ran, one line each.
    #[serde(default)]
    pub checks: Vec<String>,
    /// Every check RingFrame ran succeeded, and none ran out of time.
    #[serde(default)]
    pub checks_passed: bool,
    #[serde(default)]
    pub limitations: Vec<String>,
    /// It ended with nothing read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<Failed>,
}

/// RingFrame's files for one Eval, as they are on disk now.
#[derive(Debug, Clone, Copy)]
pub struct Sources<'a> {
    pub eval_id: &'a str,
    /// `changes.json`: the requirements.
    pub changes: &'a Value,
    /// `evidence.json`: every unit's id, path and class.
    pub evidence: &'a Value,
    /// `brief.json`: the Asks' titles, and the questions carried.
    pub brief: &'a Value,
    /// `record.json`, once the Eval has closed.
    pub record: Option<&'a Value>,
    /// What its `eval.failed` says, once it ended with nothing read.
    pub failed: Option<&'a Value>,
    /// Every accepted task output so far.
    pub outputs: &'a [Value],
    /// The tasks handed out so far, and those in (accepted or failed).
    pub planned: &'a [String],
    pub done: &'a [String],
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn strs(v: &Value, k: &str) -> Vec<String> {
    list(v, k).iter().filter_map(Value::as_str).map(str::to_string).collect()
}

/// A text, plain and short: its first sentence, without Markdown's emphasis.
fn first_sentence(text: &str) -> String {
    let plain = text.replace("**", "");
    let end = plain.find(". ").map_or(plain.len(), |i| i + 1);
    plain[..end].trim().to_string()
}

/// A date as the person reads it: `2026-11-03` is `3 Nov`.
pub fn day(date: &str) -> String {
    const MONTHS: [&str; 12] =
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut parts = date.get(..10).unwrap_or(date).split('-');
    let (_, m, d) = (parts.next(), parts.next(), parts.next());
    match (m.and_then(|m| m.parse::<usize>().ok()), d.and_then(|d| d.parse::<u32>().ok())) {
        (Some(m @ 1..=12), Some(d)) => format!("{d} {}", MONTHS[m - 1]),
        _ => date.to_string(),
    }
}

/// How a record begins the limitation it writes for checks it stopped
/// waiting for.
const UNFINISHED_CHECKS: &str = "the checks did not finish in their time";

/// Every check in the record succeeded, and none ran out of time before it
/// closed.
fn checks_passed(record: &Value) -> bool {
    list(record, "checks").iter().all(|c| s(c, "outcome") == "succeeded")
        && !strs(record, "limitations").iter().any(|l| l.starts_with(UNFINISHED_CHECKS))
}

/// The classes RingFrame never asks a reader about.
const MECHANICAL: [&str; 5] = ["lock", "generated", "binary", "whitespace", "moved"];

/// An Ask's own sentence, `<ask>/s<n>`.
fn is_sentence(id: &str) -> bool {
    id.rsplit_once('/').is_some_and(|(ask, n)| {
        ask.starts_with("ask_")
            && n.strip_prefix('s')
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
    })
}

// ---- settling, as RingFrame does --------------------------------------------------

/// A task's own part of its id: `rd1` of `evl_1~rd1`.
fn local(task: &str) -> &str {
    task.split_once('~').map_or(task, |(_, l)| l)
}

impl EvalView {
    pub fn build(src: Sources<'_>) -> EvalView {
        // One of a session or an item has no Ask: the words it answers to.
        let said = || list(&src.brief["unit"], "messages").first().map(|m| s(m, "text"));
        let title = list(src.brief, "asks").first().map(|a| s(a, "title"));
        let title = title.or_else(|| said().map(|t| crate::offers::first_line(&t)));
        let title = title.unwrap_or_default();
        match (src.record, src.failed) {
            (Some(record), _) => EvalView { title, ..EvalView::of_record(src.eval_id, record) },
            (None, Some(failed)) => EvalView {
                eval_id: src.eval_id.to_string(),
                title,
                closed: true,
                failed: Some(Failed::of(failed)),
                ..EvalView::default()
            },
            (None, None) => EvalView::live(src, title),
        }
    }

    /// A closed Eval, from its record alone.
    pub fn of_record(eval_id: &str, record: &Value) -> EvalView {
        let reads = recorded_reads(record);
        let (items, quoted) = items_of(&reads, &recorded_report(record));
        let paths = paths_of(list(record, "units"));
        EvalView {
            eval_id: eval_id.to_string(),
            title: String::new(),
            agent: String::new(),
            closed: true,
            items,
            windows: windows_of(quoted, |id| paths.get(id).cloned().unwrap_or_default()),
            faults: recorded_faults(record, &reads, &paths),
            questions: list(record, "questions").len(),
            readers: recorded_readers(record),
            progress: None,
            waiting: false,
            checks: list(record, "checks")
                .iter()
                .map(|c| {
                    format!("`{}`: {} in {} s", s(c, "command"), s(c, "outcome"), c["seconds"])
                })
                .collect(),
            checks_passed: checks_passed(record),
            limitations: strs(record, "limitations"),
            failed: None,
        }
    }

    /// A running Eval: the readings in so far, settled as RingFrame will.
    fn live(src: Sources<'_>, title: String) -> EvalView {
        let readings = src.readings();
        let mut reads = src.reads(&readings);
        let rep = src.report_so_far(&readings, &reads);
        let answered = reads.iter().filter(|r| r.answers.iter().any(Option::is_some)).count();
        let progress = Progress {
            reads: (answered, reads.len()),
            ..progress(&|task| src.handed_out(task), &|task| src.is_in(task), readings.len())
        };
        let waiting = readings.is_empty();
        if waiting {
            reads.clear();
        } else {
            // The units RingFrame never asks about follow from the rest.
            reads.extend(src.never_asked());
        }
        let (items, quoted) = items_of(&reads, &rep);
        let paths = paths_of(list(src.evidence, "windows"));
        EvalView {
            eval_id: src.eval_id.to_string(),
            title,
            agent: String::new(),
            closed: false,
            items,
            windows: windows_of(quoted, |id| paths.get(id).cloned().unwrap_or_default()),
            faults: Vec::new(),
            questions: 0,
            readers: Vec::new(),
            progress: Some(progress),
            waiting,
            checks: Vec::new(),
            checks_passed: false,
            limitations: Vec::new(),
            failed: None,
        }
    }

    /// How many items are to look at.
    pub fn to_look_at(&self) -> usize {
        self.items.iter().filter(|i| i.kind.to_look_at()).count()
    }

    /// How many no reading could tell.
    pub fn unchecked(&self) -> usize {
        self.items.iter().filter(|i| i.kind == Kind::Unchecked).count()
    }

    /// How many things are settled: each requirement, and each change gathered.
    pub fn settled(&self) -> usize {
        self.items.iter().filter(|i| i.kind == Kind::Settled).map(|i| i.count.max(1)).sum()
    }

    /// One sentence: `5 things to look at · 12 settled`.
    pub fn headline(&self) -> String {
        let look = match self.to_look_at() {
            0 => word("eval_view.look_none").to_string(),
            1 => word("eval_view.look_one").to_string(),
            n => fill("eval_view.look_n", &[("n", &n.to_string())]),
        };
        match self.settled() {
            0 => look,
            n => format!("{look} · {}", fill("eval_view.settled_n", &[("n", &n.to_string())])),
        }
    }

    /// While it runs, its progress. None once it has closed.
    pub fn running(&self) -> Option<&Progress> {
        self.progress.as_ref().filter(|_| !self.closed)
    }

    pub fn item(&self, key: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.key == key)
    }

    pub fn window(&self, id: &str) -> Option<&Window> {
        self.windows.iter().find(|w| w.id == id)
    }
}

/// One ring with an arc per reading, and the steps in quiet text.
fn progress(
    planned: &dyn Fn(&str) -> bool,
    done: &dyn Fn(&str) -> bool,
    reads_in: usize,
) -> Progress {
    let reads = ["rd1", "rr1", "rr2"];
    let arcs: Vec<Light> = reads
        .iter()
        .enumerate()
        .map(|(i, l)| match (done(l), planned(l) || i == 0) {
            (true, _) => Light::Done,
            (false, true) => Light::Now,
            (false, false) => Light::Next,
        })
        .collect();
    let rings = ["eval_view.ring.1", "eval_view.ring.2", "eval_view.ring.3"];
    let questions_now = planned("qs1") && !done("qs1");
    let (label, note) = match arcs.iter().position(|a| *a == Light::Now) {
        _ if questions_now => (word("eval_view.ring.questions"), word("eval_view.ring.writing")),
        Some(i) => (word(rings[i]), word("eval_view.ring.reading")),
        None => (word(rings[reads_in.clamp(1, 3) - 1]), word("eval_view.ring.read")),
    };
    let lit = |light: Light, [done_, now, next]: [&str; 3]| {
        let key = match light {
            Light::Done => done_,
            Light::Now => now,
            Light::Next => next,
        };
        Lit { name: word(key).into(), light, key: key.into() }
    };
    let asked = if planned("q1") && !done("q1") { Light::Now } else { Light::Done };
    let read = if done("rd1") {
        Light::Done
    } else if asked == Light::Done {
        Light::Now
    } else {
        Light::Next
    };
    let rereads: Vec<&str> = ["rr1", "rr2"].into_iter().filter(|l| planned(l)).collect();
    let again = if rereads.iter().any(|l| !done(l)) {
        lit(Light::Now, ["", "eval_view.step.again_now", ""])
    } else if !rereads.is_empty() {
        lit(Light::Done, ["eval_view.step.again", "", ""])
    } else if done("rd1") && (planned("qs1") || reads_in > 0) {
        lit(Light::Done, ["eval_view.step.again_none", "", ""])
    } else {
        lit(Light::Next, ["", "", "eval_view.step.again_next"])
    };
    let questions = if done("qs1") {
        Light::Done
    } else if questions_now {
        Light::Now
    } else {
        Light::Next
    };
    Progress {
        arcs,
        label: label.into(),
        note: note.into(),
        steps: vec![
            lit(asked, ["eval_view.step.asked", "eval_view.step.asking", "eval_view.step.asked"]),
            lit(read, ["eval_view.step.read", "eval_view.step.reading", "eval_view.step.reading"]),
            again,
            lit(
                questions,
                [
                    "eval_view.step.questions",
                    "eval_view.step.questions_now",
                    "eval_view.step.questions_next",
                ],
            ),
        ],
        reads: (0, 0),
    }
}

// ---- what a device is sent --------------------------------------------------------
