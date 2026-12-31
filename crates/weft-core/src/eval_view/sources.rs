//! RingFrame's files of an Eval as the readings and the report its items are
//! made of.

use super::*;

/// The file of each change, by its id.
pub(super) fn paths_of(windows: &[Value]) -> BTreeMap<String, String> {
    windows.iter().map(|w| (s(w, "id"), s(w, "path"))).collect()
}

/// A unit of the change, with no answer yet.
fn unit(w: &Value, result: &str) -> Read1 {
    Read1 {
        key: format!("w|{}", s(w, "id")),
        unit: true,
        what: s(w, "path"),
        result: result.into(),
        answers: Vec::new(),
    }
}

/// A requirement, with no answer yet.
fn requirement(r: &Value, result: &str) -> Read1 {
    Read1 {
        key: format!("r|{}", s(r, "id")),
        unit: false,
        what: s(r, "text"),
        result: result.into(),
        answers: Vec::new(),
    }
}

/// What the agent said of its own departures: the items, and its words.
fn declared(of: &Value) -> impl Iterator<Item = (Vec<String>, String)> {
    list(of, "declared").iter().map(|d| (strs(d, "items"), s(d, "quote")))
}

// ---- a closed Eval, from its record -------------------------------------------

/// Every unit and requirement of a record, with its result and its answers.
pub(super) fn recorded_reads(record: &Value) -> Vec<Read1> {
    let answers = |x: &Value| -> Vec<Option<Value>> {
        list(x, "readings")
            .iter()
            .map(|r| r.get("answer").filter(|a| !a.is_null()).cloned())
            .collect()
    };
    let units = list(record, "units")
        .iter()
        .map(|u| Read1 { answers: answers(u), ..unit(u, &s(u, "result")) });
    let requirements = list(record, "requirements").iter().map(|r| {
        let said = s(r, "result");
        let result = if said == "unknown" { "unsettled" } else { &said };
        Read1 { answers: answers(r), ..requirement(r, result) }
    });
    units.chain(requirements).collect()
}

/// What a record's report adds to its readings.
pub(super) fn recorded_report(record: &Value) -> Report<'_> {
    let report = &record["report"];
    let questions = list(record, "questions");
    Report {
        declared: declared(report).collect(),
        against: list(report, "against_decisions").iter().collect(),
        checks: list(report, "cannot_settle")
            .iter()
            .map(|c| (s(c, "item"), s(c, "check")))
            .collect(),
        questions,
        carried: questions
            .iter()
            .filter(|q| q["asked_before"].is_object())
            .map(asked_before)
            .collect(),
        earlier: list(report, "earlier").iter().filter(|f| s(f, "now") != "settled").collect(),
        again: BTreeSet::new(),
        failed_checks: list(record, "checks")
            .iter()
            .filter(|c| s(c, "outcome") != "succeeded")
            .map(|c| s(c, "command"))
            .collect(),
        changed: list(report, "rule_changed").iter().collect(),
        removed: list(record, "test_integrity"),
    }
}

/// A question of the record that an earlier Seal left unsure.
fn asked_before(q: &Value) -> Carried {
    let items = strs(q, "items");
    let decision = items.iter().find(|i| i.starts_with("c|")).cloned();
    Carried {
        key: decision.unwrap_or_else(|| format!("q|{}", s(q, "id"))),
        behaviour: s(q, "behaviour"),
        date: s(&q["asked_before"], "date"),
        windows: items.iter().filter_map(|i| i.strip_prefix("w|")).map(str::to_string).collect(),
    }
}

/// The record's faults, for a follow-up's words. One of an item the record
/// does not hold is left out.
pub(super) fn recorded_faults(
    record: &Value,
    reads: &[Read1],
    paths: &BTreeMap<String, String>,
) -> Vec<Fault> {
    let fault = |f: &Value| {
        let item = s(f, "item");
        let (q, id) = item.split_once('|')?;
        let r = reads.iter().find(|r| r.key == item)?;
        Some(Fault {
            requirement: q == "r",
            what: if q == "r" { first_sentence(&r.what) } else { paths.get(id)?.clone() },
            why: s(f, "reason"),
        })
    };
    list(&record["report"], "faults").iter().filter_map(fault).collect()
}

/// The harnesses that read, once each.
pub(super) fn recorded_readers(record: &Value) -> Vec<String> {
    let mut readers: Vec<String> = Vec::new();
    for r in list(record, "readers") {
        let host = s(r, "host");
        if !host.is_empty() && !readers.contains(&host) {
            readers.push(host);
        }
    }
    readers
}

// ---- a running Eval, from its files so far ------------------------------------

impl<'a> Sources<'a> {
    /// The readings in so far, in the order of their tasks.
    pub(super) fn readings(&self) -> Vec<&'a Value> {
        let mut readings: Vec<&Value> = self
            .outputs
            .iter()
            .filter(|o| matches!(s(o, "kind").as_str(), "read" | "reread"))
            .collect();
        readings.sort_by_key(|o| local(&s(o, "task_id")).to_string());
        readings
    }

    /// Every unit and requirement a reader is asked about, with what the
    /// readings said of each and what that comes to.
    pub(super) fn reads(&self, readings: &[&Value]) -> Vec<Read1> {
        let units = list(self.evidence, "windows").iter().filter(|w| !mechanical(w));
        let mut reads: Vec<Read1> = units.map(|w| unit(w, "")).collect();
        reads.extend(
            requirements(self.changes, self.outputs)
                .iter()
                .filter(|r| matches!(s(r, "kind").as_str(), "local" | "cross"))
                .map(|r| requirement(r, "")),
        );
        // Each reading answers the items RingFrame handed it: every item
        // first, then those still open.
        for (k, out) in readings.iter().enumerate() {
            let said = answers_of(out);
            for r in &mut reads {
                if k == 0 || open_again(&r.said()) {
                    let answer = said.get(&r.key).map(|v| (*v).clone());
                    r.answers.push(answer);
                }
            }
        }
        for r in reads.iter_mut().filter(|r| !r.answers.is_empty()) {
            r.result = result_of(&r.said()).to_string();
        }
        reads
    }

    /// The units RingFrame never asks about.
    pub(super) fn never_asked(&self) -> impl Iterator<Item = Read1> {
        let windows = list(self.evidence, "windows").iter();
        windows.filter(|w| mechanical(w)).map(|w| unit(w, "mechanical"))
    }

    /// What is known of the report before there is one.
    pub(super) fn report_so_far(&self, readings: &[&Value], reads: &[Read1]) -> Report<'a> {
        let carried = list(self.brief, "carried").iter().map(|d| Carried {
            key: format!("c|{}", s(d, "id")),
            behaviour: s(d, "behaviour"),
            date: s(d, "date"),
            windows: Vec::new(),
        });
        let rereading = ["rr1", "rr2"].iter().any(|l| self.handed_out(l) && !self.is_in(l));
        let again = reads
            .iter()
            .filter(|_| rereading && !readings.is_empty())
            .filter(|r| open_again(&r.said()))
            .map(|r| r.key.clone());
        Report {
            declared: readings.iter().flat_map(|o| declared(o)).collect(),
            carried: carried.collect(),
            again: again.collect(),
            ..Report::default()
        }
    }

    /// Whether RingFrame has handed out this task of the Eval: `rd1`.
    pub(super) fn handed_out(&self, task: &str) -> bool {
        self.planned.contains(&format!("{}~{task}", self.eval_id))
    }

    /// Whether this task of the Eval is in, accepted or failed.
    pub(super) fn is_in(&self, task: &str) -> bool {
        self.done.contains(&format!("{}~{task}", self.eval_id))
    }
}

/// Whether RingFrame settles a unit by its class, with no reader.
fn mechanical(window: &Value) -> bool {
    MECHANICAL.contains(&s(window, "class").as_str())
}

/// One reading's answers, by the key of the item each is of.
fn answers_of(reading: &Value) -> BTreeMap<String, &Value> {
    let units = list(reading, "windows").iter().map(|w| (format!("w|{}", s(w, "id")), w));
    let requirements =
        list(reading, "requirements").iter().map(|r| (format!("r|{}", s(r, "id")), r));
    units.chain(requirements).collect()
}
