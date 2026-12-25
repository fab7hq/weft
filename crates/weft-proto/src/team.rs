//! A team as `weftd` tells its clients: what the apps read of it. A part an
//! app does not know, or another Weft wrote another way, reads as not said;
//! it never costs the rest of the team.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use weft_core::weave::state::{
    CardKind, FileState, GivenState, ItemState, MakingKind, Mark, Needs, RowKind, RunState, Stands,
    StepState, Waits,
};

fn said<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(from: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(from)?).unwrap_or_default())
}

macro_rules! parts {
    ($($(#[$of:meta])* $name:ident { $($(#[$doc:meta])* $field:ident: $ty:ty,)+ })+) => {$(
        $(#[$of])*
        #[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
        #[serde(default)]
        pub struct $name {
            $($(#[$doc])* #[serde(deserialize_with = "said")] pub $field: $ty,)+
        }
    )+};
}

parts! {
    TeamView {
        /// Its folder's name.
        weave: String,
        /// Deleted: nothing else is said of it.
        gone: bool,
        running: bool,
        /// Made in a pane and never saved.
        draft: bool,
        /// A test round runs it.
        trial: bool,
        /// A step failed: nothing more is sent until the person's Resume.
        held: bool,
        stopping: bool,
        lead: Option<Lead>,
        /// None while its folder does not read.
        team: Option<Settings>,
        agents: Vec<Agent>,
        items: Items,
        /// Steps that wait for the person's Send.
        staged: Vec<Staged>,
        cards: Vec<Card>,
        wakes: Vec<Wake>,
        coach: Option<Coach>,
        folder: String,
        files: Vec<File>,
        making: Option<Making>,
        rows: Rows,
        /// Its runs, newest first.
        work: Vec<Run>,
        /// The test round that runs beside it, as a team of its own.
        test: Option<Box<TeamView>>,
        /// Since its coach's last round, the largest group first.
        went_wrong: Vec<Wrong>,
    }

    Lead {
        /// When this run of the team started.
        since: Option<i64>,
    }

    /// What `team.md` says.
    Settings {
        does: String,
        on: Vec<Trigger>,
        limits: Limits,
        steps: Vec<Declared>,
        auto_eval: bool,
        auto_coach: bool,
    }

    Trigger {
        every: Option<String>,
        watch: Option<String>,
        at: Option<String>,
        zone: Option<String>,
        days: Vec<String>,
        /// When it comes next, in milliseconds.
        next: Option<i64>,
    }

    Limits {
        silent_after: Option<String>,
    }

    /// A step `team.md` lists.
    Declared {
        agent: String,
        after: Vec<String>,
    }

    Agent {
        name: String,
        /// `lead` or `coach`; none for one that takes steps.
        role: Option<String>,
        execution: Execution,
        body: String,
        state: Stands,
        panes: Vec<u32>,
    }

    Execution {
        /// Its app, by its name in Weft.
        harness: String,
        /// Its app's name, for the person.
        title: String,
        effort: Option<String>,
    }

    Item {
        title: Option<String>,
        state: ItemState,
        steps: Vec<Step>,
        /// Its result, or why it has none.
        said: Option<String>,
        at: Option<i64>,
        ready_at: Option<i64>,
        /// How many files it changed, once counted.
        files: Option<u64>,
        /// It is a test round's.
        trial: bool,
        /// The person stopped it, and may resume it.
        resumes: bool,
        /// When they did.
        stopped_at: Option<i64>,
    }

    Step {
        id: String,
        agent: String,
        pane: Option<u32>,
        state: StepState,
        cause: Option<String>,
        sent_at: Option<i64>,
        reported_at: Option<i64>,
    }

    Staged {
        id: String,
        agent: String,
        item: Option<String>,
        text: String,
        at: Option<i64>,
        read: bool,
        /// The agents before it that gave no report.
        lost: Vec<String>,
        why: Waits,
    }

    Card {
        id: String,
        kind: CardKind,
        at: Option<i64>,
        read: bool,
        item: Option<String>,
        step: Option<String>,
        pane: Option<u32>,
        agent: Option<String>,
        watch: Option<String>,
        why: Option<String>,
        text: Option<String>,
        /// A change offered: its line, what it changes, and whether a test
        /// round of it runs.
        line: Option<String>,
        edits: Vec<Edit>,
        testing: bool,
    }

    /// What a change does to one file: each line, after its sign: `+`, `-`
    /// or a space.
    Edit {
        file: String,
        lines: Vec<(char, String)>,
    }

    Wake {
        item: String,
        at: Option<i64>,
        text: String,
    }

    Coach {
        pane: Option<u32>,
        /// A round of it runs.
        round: bool,
        at: Option<i64>,
        reads_from: Option<i64>,
        changes: Vec<Change>,
        /// Defects of Weft's own it named.
        issues: Vec<Issue>,
    }

    Change {
        commit: String,
        line: String,
        at: Option<i64>,
        undone: bool,
        undone_at: Option<i64>,
        edits: Vec<Edit>,
        /// How often each kind went wrong before it, and since.
        before: BTreeMap<String, u64>,
        after: BTreeMap<String, u64>,
    }

    Issue {
        text: String,
        at: Option<i64>,
    }

    File {
        file: String,
    }

    /// The pane that makes or changes it.
    Making {
        pane: Option<u32>,
        kind: MakingKind,
        files: BTreeMap<String, FileState>,
        folder: String,
        /// Its folder reads.
        ready: bool,
        /// A test round is at work.
        testing: bool,
    }

    /// Its rows and the lines between them, laid out.
    Rows {
        rows: Vec<Row>,
        edges: Vec<Edge>,
        lanes: usize,
        panes: Vec<Pane>,
    }

    Row {
        kind: RowKind,
        agent: String,
        /// What it is called: its agent, or `analyst.2` for one of many.
        name: Option<String>,
        app: Option<String>,
        mark: Option<Mark>,
        pane: Option<u32>,
        lane: Option<usize>,
        for_each: Option<String>,
        /// Whom its findings go back to.
        back: Option<String>,
        after: Vec<String>,
        changed: bool,
        /// Its file is not written yet.
        missing: bool,
        at_work: u64,
        items: Vec<String>,
        queued: Vec<Queued>,
        /// For one of many: what it was asked, when, while it is at work, why
        /// it needs the person, and its run when more than one has some.
        title: Option<String>,
        sent_at: Option<i64>,
        needs: Option<Needs>,
        on: Option<String>,
    }

    Queued {
        item: Option<String>,
        after: Vec<String>,
    }

    /// From one row to another, by their index.
    Edge {
        from: usize,
        to: usize,
        back: bool,
    }

    /// A running pane of one of its agents, by its newest step.
    Pane {
        agent: String,
        name: Option<String>,
        pane: Option<u32>,
        item: String,
        mark: Stands,
    }

    Run {
        item: String,
        state: RunState,
        over: bool,
        at_work: u64,
        /// What is unread on it.
        needs: u64,
        /// Its steps in the order sent, those side by side in one group.
        stage: Vec<Vec<Sent>>,
        next: Option<Next>,
        wake: Option<i64>,
        last: Option<Last>,
        assigned: Vec<Given>,
    }

    Sent {
        agent: String,
        mark: GivenState,
        copies: Option<u64>,
        #[serde(rename = "try")]
        tries: Option<u64>,
    }

    Next {
        agent: String,
        after: Vec<String>,
        why: Option<Waits>,
    }

    /// Who spoke last on a run that is not done.
    Last {
        agent: String,
        said: String,
    }

    /// An agent a run was given to, or will be.
    Given {
        agent: String,
        name: Option<String>,
        app: Option<String>,
        state: GivenState,
        title: Option<String>,
        said: Option<String>,
        /// How many steps of its the run has.
        of: Option<u64>,
        times: Option<u64>,
        failed: Option<u64>,
        #[serde(rename = "try")]
        tries: Option<u64>,
        failed_at: Vec<i64>,
        sent_at: Option<i64>,
        reported_at: Option<i64>,
        cause: Option<String>,
        after: Vec<String>,
        pane: Option<u32>,
        session: Option<Had>,
    }

    /// The session a step had.
    Had {
        harness: String,
        session: String,
    }

    Wrong {
        kind: String,
        /// Oldest first.
        cases: Vec<Case>,
    }

    Case {
        item: Option<String>,
        agent: Option<String>,
        /// Who sent it back.
        by: Option<String>,
        text: Option<String>,
        at: Option<i64>,
    }
}

/// A team's runs by their ids, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Items(pub Vec<(String, Item)>);

impl Items {
    pub fn get(&self, id: &str) -> Option<&Item> {
        self.0.iter().find(|(i, _)| i == id).map(|(_, item)| item)
    }

    pub fn steps(&self) -> impl DoubleEndedIterator<Item = &Step> {
        self.0.iter().flat_map(|(_, i)| &i.steps)
    }
}

impl Serialize for Items {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let mut map = to.serialize_map(Some(self.0.len()))?;
        for (id, item) in &self.0 {
            map.serialize_entry(id, item)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Items {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let Value::Object(all) = Value::deserialize(from)? else { return Ok(Items::default()) };
        let read = |i| serde_json::from_value(i).unwrap_or_default();
        Ok(Items(all.into_iter().map(|(id, i)| (id, read(i))).collect()))
    }
}

impl TeamView {
    pub fn read(view: &Value) -> TeamView {
        serde_json::from_value(view.clone()).unwrap_or_default()
    }

    /// The parts of `view` that did not read as they were said, by where they
    /// are: none, for one this Weft wrote.
    pub fn unlike(&self, view: &Value) -> Vec<String> {
        fn walk(read: &Value, said: &Value, at: &str, out: &mut Vec<String>) {
            match (read, said) {
                (_, Value::Null) => {}
                (Value::Object(read), Value::Object(said)) => {
                    for (key, read) in read {
                        let said = said.get(key).unwrap_or(&Value::Null);
                        walk(read, said, &format!("{at}/{key}"), out);
                    }
                }
                (Value::Array(read), Value::Array(said)) if read.len() == said.len() => {
                    for (i, (read, said)) in read.iter().zip(said).enumerate() {
                        walk(read, said, &format!("{at}/{i}"), out);
                    }
                }
                _ if read == said => {}
                _ => out.push(at.to_string()),
            }
        }
        let mut out = Vec::new();
        walk(&serde_json::to_value(self).unwrap_or_default(), view, "", &mut out);
        out
    }

    pub fn agent(&self, name: &str) -> Option<&Agent> {
        self.agents.iter().find(|a| a.name == name)
    }

    pub fn lead_agent(&self) -> Option<&Agent> {
        self.agents.iter().find(|a| a.role.as_deref() == Some("lead"))
    }

    pub fn coach_agent(&self) -> Option<&Agent> {
        self.agents.iter().find(|a| a.role.as_deref() == Some("coach"))
    }

    /// How many things it puts in front of the person: each step staged for
    /// their Send and each card, but a proposal, which its page offers and
    /// nothing waits on, and an app that asks, which counts as its agent.
    /// What they read no longer counts, and a test round puts nothing there.
    pub fn needs(&self) -> usize {
        if self.trial {
            return 0;
        }
        let elsewhere = |c: &&Card| matches!(c.kind, CardKind::Proposal | CardKind::AsksYou);
        self.staged.iter().filter(|s| !s.read).count()
            + self.cards.iter().filter(|c| !c.read && !elsewhere(c)).count()
    }

    /// Whether the team itself is at work: work open or worked on, or an
    /// agent of it in a turn. Its coach and its test round work beside it.
    pub fn at_work(&self) -> bool {
        let own = |i: &Item| self.trial || !i.trial;
        self.items.0.iter().any(|(_, i)| i.state.open() && own(i))
            || self
                .agents
                .iter()
                .any(|a| a.state == Stands::Working && a.role.as_deref() != Some("coach"))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn samples() -> Vec<(String, Value)> {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/teams");
        let read = |f: std::fs::DirEntry| {
            let name = f.file_name().to_string_lossy().into_owned();
            let sample: Value = serde_json::from_slice(&std::fs::read(f.path()).unwrap()).unwrap();
            (name, sample["view"].clone())
        };
        std::fs::read_dir(dir).unwrap().flatten().map(read).collect()
    }

    #[test]
    fn what_is_read_of_a_team_is_what_was_said() {
        for (name, view) in samples().into_iter().filter(|(name, _)| name != "later.json") {
            let unlike = TeamView::read(&view).unlike(&view);
            // An earlier Weft told two rows that no app draws now.
            let gone = ["/rows/rows/2/kind", "/rows/rows/3/kind"];
            let expected = if name == "earlier.json" { &gone[..] } else { &[] };
            assert_eq!(unlike, expected, "{name}");
        }
    }

    #[test]
    fn a_part_this_app_does_not_know_costs_only_itself() {
        let (_, view) = samples().into_iter().find(|(name, _)| name == "later.json").unwrap();
        let team = TeamView::read(&view);
        let item = team.items.get("i3").unwrap();
        assert_eq!((item.state, item.at), (ItemState::Unknown, None));
        assert_eq!(item.steps[0].state, StepState::Unknown);
        assert_eq!(item.title.as_deref(), Some("Retention job"), "the rest of it reads");
        assert_eq!(team.cards[0].kind, CardKind::Unknown);
        assert_eq!(team.agents[1].state, Stands::Unknown);
        assert!(!team.unlike(&view).is_empty());
        assert_eq!(TeamView::read(&json!("no team")), TeamView::default());
    }

    #[test]
    fn a_team_needs_the_person_for_each_unread_staged_step_and_card_but_a_proposal() {
        let needs = |view: Value| TeamView::read(&view).needs();
        let asks = json!({"staged": [{"id": "w/st-1"}],
                          "cards": [{"id": "w/c-1", "kind": "exited"}, {"id": "w/c-2", "read": true}]});
        assert_eq!(needs(asks.clone()), 2);
        let mut trial = asks;
        trial["trial"] = true.into();
        assert_eq!(needs(trial), 0, "a test round's are the pane's that makes the team");
        assert_eq!(needs(json!({"cards": [{"kind": "proposal"}, {"kind": "asks_you"}]})), 0);
    }
}
