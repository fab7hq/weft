//! Which of several agents working in one folder changed a file. Nothing on
//! the disk says who wrote a file, only when it last changed, and that time
//! cannot be set back. So a change is the agent's whose tool ran then.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::steps::Said;

/// One unit of work, as its file keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unit {
    pub id: String,
    /// A team's item; else a session.
    #[serde(default)]
    pub item: bool,
    pub project: PathBuf,
    /// Every session it has had, by its harness and the harness's own id,
    /// oldest first.
    pub sessions: Vec<(String, String)>,
    /// When it began, in milliseconds, as every time here.
    pub began: u64,
    /// Each repository it works in: its commit when the unit began there.
    pub commits: BTreeMap<PathBuf, Option<String>>,
    /// The files that differed from it then: by what name each one's content
    /// is kept, or none when it was not there.
    pub held: BTreeMap<PathBuf, Option<String>>,
    /// Those too large to keep, or changed again before they were.
    #[serde(default)]
    pub not_held: BTreeSet<PathBuf>,
    /// The files its turns changed, and when last.
    pub files: BTreeMap<PathBuf, u64>,
    /// Files that changed while it worked, with nobody to name for them.
    pub doubt: BTreeMap<PathBuf, u64>,
    /// Its finished turns, oldest first.
    pub turns: Vec<Turn>,
    /// What was said of it that no session's transcript holds as such.
    #[serde(default)]
    pub words: Vec<Words>,
    /// The prompts Weft itself wrote to its sessions, by digest: none of
    /// them is the person's.
    #[serde(default)]
    pub told: BTreeSet<String>,
    /// The person's messages that went with a step, oldest first.
    #[serde(default)]
    pub said: Vec<Said>,
    /// What began each turn of it that nobody prompted, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub woken: Vec<crate::session::Woken>,
    /// An item's: each time its team's lead asked for a step of it, with the
    /// unit of the lead's session.
    #[serde(default)]
    pub led: Vec<(String, u64)>,
    /// An item's: when its result was said ready; none while it is worked on.
    #[serde(default)]
    pub ready: Option<u64>,
    /// An item's: the harness that leads it.
    #[serde(default)]
    pub harness: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Words {
    pub at: u64,
    pub by: String,
    pub text: String,
    /// What the work has to satisfy; else only what was said.
    pub asked: bool,
}

/// One finished turn, in a session of its harness's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub session: (String, String),
    pub from: u64,
    pub to: u64,
}

/// One tool call of an agent, or a stretch of its turn when only its end is
/// known. Times are milliseconds since the epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// The unit of work it was done for.
    pub unit: String,
    pub from: u64,
    /// None while it runs.
    pub to: Option<u64>,
    /// The files its input names.
    pub names: Vec<PathBuf>,
    /// A subagent made it: the unit of the turn that the subagent serves.
    pub child_of: Option<String>,
}

/// Whose a change is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whose {
    /// No tool of an agent's ran: a person's, or a program's of theirs.
    Nobodys,
    Of(String),
    /// Tools of several ran, and nothing tells which of them did it.
    OneOf(Vec<String>),
}

/// Whether this call only waits for a subagent, whose own calls are known.
fn waits(c: &Call, calls: &[Call]) -> bool {
    let within = |d: &Call| d.from >= c.from && c.to.is_none_or(|to| d.from <= to);
    c.child_of.is_none() && calls.iter().any(|d| d.child_of.as_ref() == Some(&c.unit) && within(d))
}

/// Whose the change of `path` at `at` is, of the calls there were.
pub fn whose(path: &Path, at: u64, calls: &[Call]) -> Whose {
    let ran = |c: &&Call| c.from <= at && c.to.is_none_or(|to| at <= to) && !waits(c, calls);
    let units = |named: bool| {
        let of = calls.iter().filter(ran).filter(|c| !named || c.names.iter().any(|n| n == path));
        let mut units: Vec<String> = of.map(|c| c.unit.clone()).collect();
        units.sort();
        units.dedup();
        units
    };
    match (units(false), units(true)) {
        (all, _) if all.is_empty() => Whose::Nobodys,
        (mut one, _) | (_, mut one) if one.len() == 1 => Whose::Of(one.remove(0)),
        (all, _) => Whose::OneOf(all),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(unit: &str, from: u64, to: Option<u64>, names: &[&str]) -> Call {
        Call {
            unit: unit.into(),
            from,
            to,
            names: names.iter().map(PathBuf::from).collect(),
            child_of: None,
        }
    }

    fn of(at: u64, calls: &[Call]) -> Whose {
        whose(Path::new("/p/a"), at, calls)
    }

    #[test]
    fn a_change_is_of_the_one_whose_tool_ran_then_and_of_nobody_between_calls() {
        let calls = [call("a", 10, Some(20), &[]), call("b", 30, None, &[])];
        assert_eq!(of(10, &calls), Whose::Of("a".into()));
        assert_eq!(of(20, &calls), Whose::Of("a".into()));
        assert_eq!(of(25, &calls), Whose::Nobodys);
        assert_eq!(of(90, &calls), Whose::Of("b".into()), "a call still running");
    }

    #[test]
    fn of_two_at_once_the_one_that_names_the_file_changed_it_else_nobody_can_tell() {
        let b = call("b", 0, None, &["/p/other"]);
        let both = Whose::OneOf(vec!["a".into(), "b".into()]);
        assert_eq!(of(5, &[call("a", 0, None, &[]), b.clone()]), both);
        assert_eq!(of(5, &[call("a", 0, None, &["/p/a"]), b]), Whose::Of("a".into()));
        let named = |unit| call(unit, 0, None, &["/p/a"]);
        assert_eq!(of(5, &[named("a"), named("b")]), both);
        assert_eq!(of(5, &[named("a"), call("a", 0, None, &[])]), Whose::Of("a".into()));
    }

    #[test]
    fn a_call_that_waits_for_a_subagent_claims_nothing_itself() {
        let child = Call { child_of: Some("a".into()), ..call("a", 10, Some(20), &[]) };
        let calls = [call("a", 0, Some(90), &[]), child, call("b", 40, Some(50), &[])];
        assert_eq!(of(15, &calls), Whose::Of("a".into()));
        assert_eq!(of(45, &calls), Whose::Of("b".into()));
        assert_eq!(of(60, &calls), Whose::Nobodys);
    }
}
