//! What the readings come to, as RingFrame settles them.

use super::*;

/// What one reading said of an item, as RingFrame classes it: a unit
/// `explained`, `unexplained` or `elsewhere`; a requirement `met`, `not_met`
/// or `unknown`.
pub(super) fn class(unit: bool, answer: &Value) -> &'static str {
    if unit {
        match answer["answer"].as_str() {
            Some("unexplained" | "conflicts") => "unexplained",
            Some("elsewhere") => "elsewhere",
            _ => "explained",
        }
    } else {
        match answer["vote"].as_str() {
            Some("met") => "met",
            Some("not_met") => "not_met",
            _ => "unknown",
        }
    }
}

/// An item's result at face value: what most of its readings said. No
/// majority, or a majority of `unknown`, is `unsettled`.
pub(super) fn result_of(said: &[Option<&'static str>]) -> &'static str {
    let mut count: BTreeMap<&'static str, usize> = BTreeMap::new();
    for s in said.iter().flatten() {
        *count.entry(s).or_default() += 1;
    }
    let answered: usize = count.values().sum();
    match count.into_iter().find(|(_, n)| 2 * n > answered) {
        Some((s, _)) if s != "unknown" => s,
        _ => "unsettled",
    }
}

/// Whether RingFrame reads an item again: never read, or read once with no
/// answer, as `unexplained` or as `unknown`; or read twice and split.
pub(super) fn open_again(said: &[Option<&'static str>]) -> bool {
    match said {
        [] => true,
        [one] => matches!(one, None | Some("unexplained" | "unknown")),
        [a, b] => a.is_none() || a != b,
        _ => false,
    }
}

/// A unit or a requirement, with its result and each reading's answer.
pub(super) struct Read1 {
    pub(super) key: String,
    pub(super) unit: bool,
    /// A unit's file, or a requirement's text.
    pub(super) what: String,
    pub(super) result: String,
    pub(super) answers: Vec<Option<Value>>,
}

impl Read1 {
    pub(super) fn said(&self) -> Vec<Option<&'static str>> {
        self.answers.iter().map(|a| a.as_ref().map(|a| class(self.unit, a))).collect()
    }

    pub(super) fn id(&self) -> &str {
        self.key.split_once('|').map_or(&self.key, |(_, id)| id)
    }

    /// The last answer that says `result`, else the last answer.
    pub(super) fn deciding(&self, result: &str) -> Option<&Value> {
        let all = || self.answers.iter().rev().flatten();
        all().find(|a| class(self.unit, a) == result).or_else(|| all().next())
    }

    pub(super) fn dots(&self) -> Vec<bool> {
        self.said().iter().map(|s| *s == Some(class_word(&self.result))).collect()
    }

    /// How sure, beside the dots.
    pub(super) fn sure(&self) -> String {
        let said = self.said();
        let n = said.len();
        if n == 0 {
            return String::new();
        }
        let times = word(match n {
            1 => "eval_view.times.1",
            2 => "eval_view.times.2",
            _ => "eval_view.times.3",
        });
        if self.result == "unsettled" {
            let key = if self.agree() { "eval_view.sure.cant" } else { "eval_view.sure.differ" };
            return fill(key, &[("times", times)]);
        }
        let agreed = self.dots().iter().filter(|d| **d).count();
        match (n, agreed) {
            (1, _) => word("eval_view.sure.once").into(),
            (n, a) if a == n && n == 2 => word("eval_view.sure.both").into(),
            (n, a) if a == n => fill("eval_view.sure.all", &[("times", times)]),
            (_, a) => fill(
                "eval_view.sure.some",
                &[
                    ("times", times),
                    ("n", word(if a == 1 { "eval_view.n.1" } else { "eval_view.n.2" })),
                ],
            ),
        }
    }

    /// No two readings say different things of it.
    pub(super) fn agree(&self) -> bool {
        self.said().iter().flatten().collect::<BTreeSet<_>>().len() < 2
    }

    /// What each reading said, in plain words.
    pub(super) fn reads(&self) -> Vec<Read> {
        let who = ["eval_view.read.1", "eval_view.read.2", "eval_view.read.3"];
        self.answers
            .iter()
            .zip(who)
            .map(|(a, who)| Read { who: word(who).into(), said: self.read_words(a.as_ref()) })
            .collect()
    }

    pub(super) fn read_words(&self, answer: Option<&Value>) -> String {
        let Some(a) = answer else { return word("eval_view.read.none").into() };
        let reason = s(a, "reason");
        let or = |key: &str| if reason.is_empty() { word(key).to_string() } else { reason.clone() };
        if self.unit {
            return match s(a, "answer").as_str() {
                "serves" => or("eval_view.read.serves"),
                "follows_from" => or("eval_view.read.follows"),
                "elsewhere" => or("eval_view.read.elsewhere"),
                _ => reason,
            };
        }
        let missing = s(a, "missing");
        match class(false, a) {
            "unknown" => {
                let why = if reason.is_empty() { missing } else { reason };
                fill("eval_view.read.cant", &[("why", &why)])
            }
            _ if reason.is_empty() => missing,
            _ => reason,
        }
    }

    /// The changes whose lines show it, with the words quoted from each.
    pub(super) fn quotes(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for a in self.answers.iter().flatten() {
            if self.unit {
                out.push((self.id().to_string(), s(a, "quote")));
            }
            out.extend(cited(a));
        }
        if self.unit && out.is_empty() {
            out.push((self.id().to_string(), String::new()));
        }
        out
    }
}

/// A result's class as a reading says it: a unit `explained` is `explained`.
pub(super) fn class_word(result: &str) -> &'static str {
    match result {
        "explained" => "explained",
        "unexplained" => "unexplained",
        "elsewhere" => "elsewhere",
        "met" => "met",
        "not_met" => "not_met",
        _ => "",
    }
}
