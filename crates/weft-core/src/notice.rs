//! The bell's notifications: each is of one type and in one state. One that
//! asks stays until it is answered; any other goes once it is opened, cleared
//! or no longer true. What was put away is the daemon's to keep, so a
//! notification put away on one device is put away on all.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::words::{fill, word};
use crate::work::{Eval, Record};

/// What a notification is about, in the order the bell lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Agent,
    Team,
    Eval,
    Remote,
    Project,
    Update,
}

impl Kind {
    pub fn title(self) -> &'static str {
        word(match self {
            Kind::Agent => "notice.type.agent",
            Kind::Team => "notice.type.team",
            Kind::Eval => "notice.type.eval",
            Kind::Remote => "notice.type.remote",
            Kind::Project => "notice.type.project",
            Kind::Update => "notice.type.update",
        })
    }
}

/// How a notification stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Asks,
    Waiting,
    Done,
    Failed,
    Available,
}

impl State {
    /// Its sign and word: `■ asks`.
    pub fn said(self) -> &'static str {
        word(match self {
            State::Asks => "notice.state.asks",
            State::Waiting => "notice.state.waiting",
            State::Done => "notice.state.done",
            State::Failed => "notice.state.failed",
            State::Available => "notice.state.available",
        })
    }
}

/// How many put away are kept by id; the oldest are then kept by time alone.
const KEPT: usize = 500;

/// The notifications put away, and when each update was first seen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Away {
    /// Every one from this time or earlier is away, in milliseconds.
    pub before: i64,
    /// Each put away since, by its id, and when it came.
    pub ids: BTreeMap<String, i64>,
    /// When each thing with no time of its own was first seen.
    pub seen: BTreeMap<String, i64>,
}

impl Away {
    /// None put away yet: what came before `now` is not news.
    pub fn from(now: i64) -> Self {
        Away { before: now, ..Default::default() }
    }

    pub fn has(&self, id: &str, at: i64) -> bool {
        at <= self.before || self.ids.contains_key(id)
    }

    /// Put these away; whether any was not yet.
    pub fn put(&mut self, notices: Vec<(String, i64)>) -> bool {
        let was = self.clone();
        self.ids.extend(notices.into_iter().filter(|(id, at)| !was.has(id, *at)));
        while self.ids.len() > KEPT {
            let oldest = self.ids.iter().min_by_key(|(_, at)| **at);
            let Some((id, at)) = oldest.map(|(id, at)| (id.clone(), *at)) else { break };
            self.ids.remove(&id);
            self.before = self.before.max(at);
        }
        *self != was
    }

    /// These are there now, and nothing else with no time of its own;
    /// whether that is new.
    pub fn sees(&mut self, ids: &[String], now: i64) -> bool {
        let was = self.seen.len();
        self.seen.retain(|id, _| ids.contains(id));
        let mut new = self.seen.len() != was;
        for id in ids {
            new |= !self.seen.contains_key(id);
            self.seen.entry(id.clone()).or_insert(now);
        }
        new
    }
}

/// An Eval that ended, while nothing newer took its place and the person
/// decided nothing on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ended {
    pub eval: String,
    /// The unit it read: `session:<id>`, `item:<id>`.
    pub unit: String,
    pub state: State,
    pub title: String,
    /// When it ended, in milliseconds.
    pub at: i64,
}

/// Each unit's newest Eval, once it ended by itself and has no Seal.
pub fn evals(record: &Record) -> Vec<Ended> {
    let newest = |e: &&Eval| {
        let unit = e.of.as_ref().map(|of| of.unit.as_str());
        unit.and_then(|u| record.eval_of(u)).is_some_and(|n| n.id == e.id)
    };
    let sealed = |e: &Eval| record.seals.iter().any(|s| s.eval.as_deref() == Some(e.id.as_str()));
    let ended = record.evals.iter().filter(newest).filter(|e| !sealed(e)).filter_map(|e| {
        let (state, title, at) = match &e.failed_at {
            Some(at) => (State::Failed, word("notice.eval_failed").to_string(), at),
            None => (State::Done, e.found()?, e.completed_at.as_ref()?),
        };
        let at = crate::turns::millis(at)?;
        Some(Ended { eval: e.id.clone(), unit: e.of.as_ref()?.unit.clone(), state, title, at })
    });
    ended.collect()
}

/// A part of Weft that is behind its newest release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Behind {
    pub id: String,
    pub name: &'static str,
    pub title: String,
}

/// What the machine's setup view says is behind, from its line of each:
/// `0.9.1 → 0.9.2`.
pub fn updates(view: &crate::onboarding::View) -> Vec<Behind> {
    let of = |name: &'static str, behind: bool, line: &str| {
        let (have, new) = line.split_once(" → ").filter(|_| behind)?;
        let title = fill("notice.update", &[("new", new), ("have", have)]);
        Some(Behind { id: format!("update {name} {new}"), name, title })
    };
    let weft = of("Weft", view.weft_behind, &view.weft);
    let ringframe = of("RingFrame", view.configuration_behind, &view.configuration);
    weft.into_iter().chain(ringframe).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn what_is_put_away_stays_away_however_many_follow() {
        let mut away = Away::from(1_000);
        assert!(away.has("old", 1_000), "what came before Weft kept them is not news");
        assert!(!away.has("eval a", 2_000));
        assert!(away.put(vec![("eval a".into(), 2_000)]));
        assert!(!away.put(vec![("eval a".into(), 2_000)]), "nothing new to tell");
        for n in 0..KEPT as i64 {
            away.put(vec![(format!("eval {n}"), 3_000 + n)]);
        }
        assert_eq!(away.ids.len(), KEPT);
        assert!(away.has("eval a", 2_000), "kept by its time");
        assert!(!away.has("another", 3_000 + KEPT as i64));
    }

    #[test]
    fn an_update_keeps_the_time_it_was_first_seen() {
        let mut away = Away::from(0);
        let one = ["update RingFrame 0.9.2".to_string()];
        assert!(away.sees(&one, 10));
        assert!(!away.sees(&one, 20));
        assert_eq!(away.seen[&one[0]], 10);
        assert!(away.sees(&[], 30), "installed");
        assert!(away.seen.is_empty());
    }

    #[test]
    fn an_update_says_the_version_there_is_and_the_one_you_have() {
        let line = json!({"latest": "v0.9.2", "revision": "v0.9.1", "behind": true});
        let view = crate::onboarding::View {
            weft: crate::sync::weft("0.9.2", Some("0.9.2"), false).0,
            configuration: crate::sync::configuration(Some(&line)).0,
            configuration_behind: true,
            ..Default::default()
        };
        let all = updates(&view);
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].name, all[0].title.as_str()), ("RingFrame", "0.9.2, you have 0.9.1"));
    }

    fn event(kind: &str, id: &str, minute: u32, data: serde_json::Value) -> serde_json::Value {
        json!({"type": kind, "id": id, "time": format!("2026-12-29T10:{minute:02}:00Z"),
               "data": data})
    }

    fn opened(id: &str, unit: &str, minute: u32) -> serde_json::Value {
        event("eval.opened", id, minute, json!({"basis": {"unit": unit, "revision": "r"}}))
    }

    #[test]
    fn an_eval_is_listed_once_it_ended_until_a_newer_one_or_a_stop() {
        let failed = |id: &str, m| event("eval.failed", id, m, json!({}));
        let of = |events: &[serde_json::Value]| {
            let all = evals(&crate::work::record(events));
            all.into_iter().map(|e| (e.eval, e.state)).collect::<Vec<_>>()
        };
        let mut events = vec![opened("evl_1", "session:a", 1)];
        assert_eq!(of(&events), [], "it reads");
        events.push(failed("evl_1", 2));
        assert_eq!(of(&events), [("evl_1".to_string(), State::Failed)]);
        events.push(opened("evl_2", "session:a", 3));
        assert_eq!(of(&events), [], "a newer one reads");
        events.push(event("eval.voided", "evl_2", 4, json!({})));
        assert_eq!(of(&events), [("evl_1".to_string(), State::Failed)], "the person stopped it");
    }
}
