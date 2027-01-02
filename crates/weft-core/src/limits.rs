//! What is left of a person's plan, as each app tells it. Where an app says it
//! and how is data, its harness file's `[limits]`: one reader for all.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How much is used of what the person's plan allows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limit {
    /// The models that share it, by the app's own name of them, where it parts
    /// them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The one model it is for, where it is for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The plan it is of, where the app names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// The span of time it is for. None when the app does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
    /// Of 100. None when the app does not say, or only counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
    /// What is left, for an app that counts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets: Option<i64>,
}

/// Where an app says its limits. Each place is a JSON pointer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Says {
    /// The words after the program that print them as JSON, for an app whose
    /// protocol does not answer that.
    #[serde(default)]
    pub command: Vec<String>,
    /// The groups of models that share limits: a list, or each by its id. The
    /// first of these places that holds something counts. None: the answer is
    /// the only one.
    #[serde(default)]
    pub groups: Vec<String>,
    /// From here on, in a group: its name.
    #[serde(default)]
    pub group: Option<String>,
    /// The limits: each place holds one, or a list of them.
    pub each: Vec<String>,
    /// From here on, in a limit: its span in minutes, or as a word of `spans`.
    #[serde(default)]
    pub minutes: Option<String>,
    #[serde(default)]
    pub span: Option<String>,
    #[serde(default)]
    pub spans: BTreeMap<String, u32>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub plan: Option<String>,
    /// How much is used, or is left, of `whole`.
    #[serde(default)]
    pub used: Option<String>,
    #[serde(default)]
    pub left: Option<String>,
    #[serde(default = "hundred")]
    pub whole: u32,
    /// What is left, where it is counted.
    #[serde(default)]
    pub count: Option<String>,
    /// When it starts again: a date with its time, or seconds since 1970.
    #[serde(default)]
    pub resets: Option<String>,
}

fn hundred() -> u32 {
    100
}

/// More than any app tells: an answer of any size stays small.
const MOST: usize = 24;

impl Says {
    /// Every limit of `answer`, shortest first in each group; those no group
    /// is named for come first. One it names and does not say how much of is
    /// kept as not known.
    pub fn read(&self, answer: &Value) -> Vec<Limit> {
        let groups = match self.groups.iter().filter_map(|at| held(answer, at)).next() {
            Some(Value::Array(all)) => all.iter().collect(),
            // The limits of one group, or each group by its id.
            Some(one) if self.each.iter().any(|at| held(one, at).is_some()) => vec![one],
            Some(Value::Object(all)) => all.values().collect(),
            Some(_) => Vec::new(),
            None if self.groups.is_empty() => vec![answer],
            None => Vec::new(),
        };
        let mut read: Vec<Vec<Limit>> = groups.into_iter().map(|g| self.group(g)).collect();
        read.sort_by_key(|g| g.first().is_some_and(|l| l.group.is_some()));
        read.into_iter().flatten().take(MOST).collect()
    }

    fn group(&self, group: &Value) -> Vec<Limit> {
        let name = self.group.as_deref().and_then(|at| words(group, at));
        let each = self.each.iter().filter_map(|at| held(group, at));
        let each = each.flat_map(|found| match found {
            Value::Array(all) => all.iter().collect(),
            one => vec![one],
        });
        let of = |l| Some(Limit { group: name.clone(), ..self.limit(l)? });
        let mut limits: Vec<Limit> = each.filter_map(of).collect();
        limits.sort_by_key(|l| (l.minutes.unwrap_or(u32::MAX), l.model.is_some()));
        limits
    }

    fn limit(&self, l: &Value) -> Option<Limit> {
        let words = |at: &Option<String>| words(l, at.as_deref()?);
        let number = |at: &Option<String>| l.pointer(at.as_deref()?)?.as_f64();
        let share = |n: f64| n * 100.0 / f64::from(self.whole.max(1));
        let left = number(&self.left).map(share);
        let left = left.or_else(|| number(&self.used).map(|used| 100.0 - share(used)));
        // Never more than there is: down to the whole, though an app may print
        // the nearest, so that a little use shows.
        let left = left.map(|left| (left + 1e-6).floor().clamp(0.0, 100.0) as u8);
        let minutes = number(&self.minutes).filter(|m| *m >= 1.0).map(|m| m as u32);
        let limit = Limit {
            group: None,
            model: words(&self.model),
            plan: words(&self.plan),
            minutes: minutes.or_else(|| self.spans.get(&words(&self.span)?).copied()),
            percent: left.map(|left| 100 - left),
            count: number(&self.count).filter(|n| *n >= 0.0).map(|n| n as u64),
            resets: self.resets.as_deref().and_then(|at| time(l.pointer(at)?)),
        };
        let said = limit.percent.is_some() || limit.count.is_some();
        (said || limit.minutes.is_some() || limit.resets.is_some()).then_some(limit)
    }
}

/// What is there, and is something.
fn held<'a>(of: &'a Value, at: &str) -> Option<&'a Value> {
    of.pointer(at).filter(|v| match v {
        Value::Array(all) => !all.is_empty(),
        Value::Object(all) => !all.is_empty(),
        _ => false,
    })
}

fn words(of: &Value, at: &str) -> Option<String> {
    let said = of.pointer(at)?.as_str()?.trim();
    (!said.is_empty()).then(|| said.chars().take(80).collect())
}

/// In milliseconds since 1970.
fn time(at: &Value) -> Option<i64> {
    match at {
        Value::String(at) => Some(at.parse::<jiff::Timestamp>().ok()?.as_millisecond()),
        at => at.as_i64()?.checked_mul(1000),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::harness::{Harness, fixture};

    /// Each app's own answer, recorded on accounts with a plan, read as its
    /// file says: group or model, minutes, how much is used, and its reset.
    #[test]
    fn every_app_tells_every_limit_of_its_plan() {
        let read = |app: &str, answer: &str| {
            let h = Harness::of(app, &fixture::file(app)).expect(app);
            let says = h.limits.unwrap_or_else(|| panic!("{app} has no [limits]"));
            says.read(&serde_json::from_str(answer).expect("JSON"))
        };
        let at = |t: &str| Some(t.parse::<jiff::Timestamp>().unwrap().as_millisecond());
        let limit = |minutes, percent, resets| Limit {
            minutes: Some(minutes),
            percent: Some(percent),
            resets,
            ..Limit::default()
        };
        const WEEK: u32 = 10_080;
        let (soon, later) = (at("2027-01-02T08:50:00Z"), at("2027-01-08T13:00:00Z"));
        assert_eq!(
            read("claude-code", include_str!("../tests/fixtures/limits/claude-code.json")),
            [
                limit(300, 5, soon),
                limit(WEEK, 2, later),
                Limit { model: Some("Fable".into()), ..limit(WEEK, 0, later) },
            ]
        );
        assert_eq!(
            read("codex", include_str!("../tests/fixtures/limits/codex.json")),
            [limit(WEEK, 3, Some(1_799_373_113_000))]
        );
        let of = |group: &str, l: Limit| Limit { group: Some(group.into()), ..l };
        assert_eq!(
            read("antigravity", include_str!("../tests/fixtures/limits/antigravity.json")),
            [
                of("Gemini Models", limit(300, 2, at("2027-01-02T10:43:58Z"))),
                of("Gemini Models", limit(WEEK, 1, at("2027-01-04T01:03:28Z"))),
                of("Claude and GPT models", limit(300, 0, None)),
                of("Claude and GPT models", limit(WEEK, 0, None)),
            ]
        );
        assert_eq!(
            read("grok", include_str!("../tests/fixtures/limits/grok.json")),
            [Limit {
                plan: Some("Free".into()),
                percent: Some(0),
                resets: at("2027-02-01T09:07:46Z"),
                ..Limit::default()
            }]
        );
    }

    fn says(table: Value) -> Says {
        serde_json::from_value(table).unwrap()
    }

    #[test]
    fn what_is_left_is_never_said_to_be_more_than_it_is() {
        let of_one = says(json!({"each": ["/all"], "left": "/left", "whole": 1}));
        let used = |left: f64| of_one.read(&json!({"all": [{"left": left}]}))[0].percent;
        assert_eq!(
            [used(1.0), used(0.995_396), used(0.969_766), used(0.29), used(0.0)]
                .map(Option::unwrap),
            [0, 1, 4, 71, 100]
        );
        let of_hundred = says(json!({"each": [""], "used": "/used"}));
        let used = |used: f64| of_hundred.read(&json!({"used": used}))[0].percent;
        assert_eq!([used(4.1), used(120.0), used(-3.0)].map(Option::unwrap), [5, 100, 0]);
    }

    #[test]
    fn a_limit_named_with_no_number_is_not_known_and_one_not_named_is_none() {
        let s = says(json!({
            "each": ["/a", "/b"], "span": "/span", "spans": {"weekly": 10_080}, "used": "/used",
            "count": "/count", "resets": "/resets",
        }));
        let week = Limit { minutes: Some(10_080), ..Limit::default() };
        assert_eq!(
            s.read(&json!({"a": {"span": "weekly"}, "b": null})),
            std::slice::from_ref(&week)
        );
        assert_eq!(
            s.read(&json!({"a": {"span": "weekly", "count": 12}})),
            [Limit { count: Some(12), ..week }]
        );
        for none in [
            json!(null),
            json!([]),
            json!("no plan"),
            json!({"a": {"span": "other", "used": "many", "resets": "soon"}, "b": [1, "x", null]}),
        ] {
            assert_eq!(s.read(&none), [], "{none}");
        }
    }

    #[test]
    fn groups_are_read_by_their_id_too_and_the_first_place_that_has_some_counts() {
        let s = says(json!({
            "groups": ["/by_id", "/one"], "group": "/name", "each": ["/first", "/second"],
            "minutes": "/minutes", "used": "/used",
        }));
        let one = json!({"first": {"minutes": 300, "used": 1}, "second": null});
        let named = json!({"name": "Fast", "second": {"minutes": 60, "used": 2}});
        let told = |v: Value| -> Vec<(Option<String>, Option<u32>)> {
            s.read(&v).into_iter().map(|l| (l.group, l.minutes)).collect()
        };
        assert_eq!(told(json!({"by_id": null, "one": one})), [(None, Some(300))]);
        assert_eq!(
            told(json!({"by_id": {"a": named, "b": one}, "one": one})),
            [(None, Some(300)), (Some("Fast".into()), Some(60))]
        );
        assert_eq!(told(json!({})), []);
    }
}
