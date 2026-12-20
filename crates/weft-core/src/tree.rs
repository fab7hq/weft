//! The tree both clients draw: a project, then its agents.
//!
//! Built from the session index weftd keeps and nothing else, so the desktop's
//! list and a device's tree are one set of rows. Folding is the client's own;
//! the earlier sessions are a count.

use serde::Serialize;

use crate::board::PaneInfo;
use crate::ledger::Unit;
use crate::sessions::State;
use crate::turns::Turn;
use crate::work::Status;
use crate::workspace::Needs;

/// What one project's rows are built from. Borrowed: the client owns it.
pub struct Facts<'a> {
    pub name: &'a str,
    pub panes: &'a [PaneInfo],
    /// Each pane's agent state, in the order of `panes`.
    pub agents: &'a [Option<Turn>],
    /// The project's sessions weftd carries as they are: the running, those
    /// panes hold, and the newest ended.
    pub sessions: &'a [crate::sessions::Row],
    /// How many earlier sessions it lists a page at a time.
    pub earlier: usize,
    /// What the project still needs before RingFrame is set up in it, if
    /// it is not.
    pub setup: Option<Needs>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Project {
    #[serde(rename = "project")]
    pub name: String,
    /// Agents waiting for the person.
    pub needs: usize,
    /// `None` when RingFrame is set up here, else the checklist's facts.
    pub setup: Option<Needs>,
    #[serde(skip)]
    pub folded: bool,
    pub agents: Agents,
}

/// AGENTS: its header's counts, the rows the tree shows, and how many more.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Agents {
    pub running: usize,
    pub ended: usize,
    pub rows: Vec<Agent>,
    /// The ended sessions past the ones shown: `▸ n earlier sessions`.
    pub earlier: usize,
}

/// One session, read the same whoever runs it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Agent {
    pub session: String,
    pub harness: String,
    pub state: State,
    pub turn: Option<Turn>,
    /// Its turn ended with a reply asking its person: NEEDS YOU.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub asked: bool,
    /// Its latest Ask's title; none reads "no Ask yet".
    pub title: Option<String>,
    /// When it was last used, in milliseconds since the epoch.
    pub at: i64,
    pub asks: usize,
    /// The Weft pane that holds it, while one does.
    #[serde(skip)]
    pub pane: Option<u32>,
}

/// A unit's status as its row says it: asking, eval open, evaluated, sealed ·
/// accepted.
pub fn status_word(s: &Status) -> String {
    use crate::words::{fill, word};
    match s {
        Status::Asking => word("work.asking").into(),
        Status::Asked => word("work.asked").into(),
        Status::Judging => word("work.eval_open").into(),
        Status::Evaluated { .. } => word("work.evaluated").into(),
        Status::Sealed { decision: d } => fill("work.sealed", &[("decision", &decision(d))]),
    }
}

/// An Ask as a list names it, with its state word where the list says one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Ask {
    pub unit: String,
    pub title: String,
    pub harness: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word: Option<Word>,
}

/// Where a work stands, in one word: the furthest act that has happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Word {
    Asking,
    Asked,
    Evaled,
    Sealed,
    Cancelled,
}

impl Word {
    pub fn of(unit: &Unit) -> Self {
        if unit.cancelled {
            Word::Cancelled
        } else if unit.requested_only {
            // Asked, and its prompt still being composed: under way, not done.
            Word::Asking
        } else if unit.sealed.is_some() {
            Word::Sealed
        } else if unit.check.is_some() {
            Word::Evaled
        } else {
            Word::Asked
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Word::Asking => "word.asking",
            Word::Asked => "word.asked",
            Word::Evaled => "word.evaled",
            Word::Sealed => "word.sealed",
            Word::Cancelled => "word.cancelled",
        }
    }

    pub fn say(self) -> &'static str {
        crate::words::word(self.key())
    }
}

/// One project's rows.
pub fn project(f: &Facts, folded: bool) -> Project {
    let running = |r: &&crate::sessions::Row| r.state == State::Running;
    let rows = if folded { &[] } else { f.sessions };
    Project {
        name: f.name.to_string(),
        needs: f
            .sessions
            .iter()
            .filter(running)
            .filter(|s| crate::turns::needs_you(turn_now(f, s), s.asked))
            .count(),
        setup: f.setup,
        folded,
        agents: Agents {
            running: f.sessions.iter().filter(running).count(),
            ended: f.sessions.iter().filter(|s| s.state != State::Running).count() + f.earlier,
            rows: rows.iter().map(|s| agent(f, s)).collect(),
            earlier: f.earlier,
        },
    }
}

/// A session's turn as the daemon reads it now: in a pane, the pane's (its
/// hook's word, or what Weft read from its screen when the hook said
/// nothing); else its hook's last word.
fn turn_now(f: &Facts, s: &crate::sessions::Row) -> Option<Turn> {
    let at = s.pane.and_then(|p| f.panes.iter().position(|i| i.pane == p));
    at.and_then(|i| f.agents.get(i).copied().flatten()).or(s.turn)
}

/// A session's row.
fn agent(f: &Facts, s: &crate::sessions::Row) -> Agent {
    let turn = turn_now(f, s);
    Agent {
        session: s.id.clone(),
        harness: s.harness.clone(),
        state: s.state,
        turn,
        asked: s.asked && turn == Some(Turn::TurnEnded),
        title: s.title.clone(),
        at: s.last,
        asks: s.asks,
        pane: s.pane,
    }
}

/// Whether an agent row holds `q`, ignoring case: its harness, its latest
/// Ask's title, or its session id.
pub fn agent_matches(a: &Agent, q: &str) -> bool {
    let q = q.to_lowercase();
    let has = |text: &str| text.to_lowercase().contains(&q);
    has(&a.harness) || has(&a.session) || a.title.as_deref().is_some_and(has)
}

/// A Seal's decision in the words a person reads (board.md).
pub fn decision(recorded: &str) -> String {
    match recorded {
        "deferred" => "parked".into(),
        "abandoned" => "dropped".into(),
        other => other.into(),
    }
}

/// The dispositions a Seal offers, accepted first: the default.
pub const DISPOSITIONS: [&str; 4] = ["accepted", "deferred", "rejected", "abandoned"];

/// Why a Seal is not a yes, from a fixed list for each disposition. Accepted
/// takes none. Each one's words are `seal.r.<reason>`.
pub fn reasons(disposition: &str) -> &'static [&'static str] {
    match disposition {
        "rejected" => &["wrong_approach", "broke_something", "not_what_i_asked"],
        "deferred" => &["finish_later", "waiting_on_something"],
        "abandoned" => &["not_needed", "superseded"],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::Row;

    fn pane(id: u32, harness: &str) -> PaneInfo {
        PaneInfo {
            pane: id,
            harness: harness.into(),
            spec: harness.into(),
            running: true,
            turbo: false,
            judge: None,
        }
    }

    fn row(id: &str, harness: &str, state: State, turn: Option<Turn>, last: i64) -> Row {
        let mut r = Row::of(harness, id, state, turn, last);
        r.title = Some(format!("{id} title"));
        r
    }

    /// Panes, their states and the index.
    type World = (Vec<PaneInfo>, Vec<Option<Turn>>, Vec<Row>);

    /// Three running, fifteen ended: three of them today, twelve the daemon
    /// counts.
    fn weft() -> World {
        let panes = vec![pane(0, "codex"), pane(1, "claude"), pane(2, "codex")];
        let agents = vec![Some(Turn::Working), Some(Turn::Waiting), Some(Turn::TurnEnded)];
        let mut sessions = vec![
            row("c1", "codex", State::Running, Some(Turn::Working), 1131),
            row("k1", "claude", State::Running, Some(Turn::Waiting), 1129),
            row("c2", "codex", State::Running, Some(Turn::TurnEnded), 1052),
        ];
        sessions[0].pane = Some(0);
        sessions[1].pane = Some(1);
        for i in 0..3 {
            sessions.push(row(&format!("e{i:02}"), "claude", State::Ended, None, 900 - i));
        }
        (panes, agents, sessions)
    }

    fn build(w: &World, folded: bool) -> Project {
        let facts = Facts {
            name: "weft",
            panes: &w.0,
            agents: &w.1,
            sessions: &w.2,
            earlier: 12,
            setup: None,
        };
        project(&facts, folded)
    }

    /// A project counts its agents that wait, the running and the ended; it
    /// shows the running and the newest, and counts the earlier ones.
    #[test]
    fn a_project_counts_its_agents_and_lists_the_running_and_the_newest() {
        let t = build(&weft(), false);
        assert_eq!((t.name.as_str(), t.needs), ("weft", 1));
        let a = &t.agents;
        assert_eq!((a.running, a.ended, a.earlier), (3, 15, 12));
        let ids: Vec<_> = a.rows.iter().map(|r| r.session.as_str()).collect();
        assert_eq!(ids, ["c1", "k1", "c2", "e00", "e01", "e02"]);
        assert_eq!(a.rows[1].turn, Some(Turn::Waiting));
    }

    /// An agent in a pane is shown, and counted, as the daemon reads it now:
    /// its hook's word, or what Weft read from its screen when the hook said
    /// nothing.
    #[test]
    fn an_agent_in_a_pane_is_what_the_daemon_reads_of_it() {
        let mut w = weft();
        // codex's hook said it is working; the daemon read it waiting.
        w.1[0] = Some(Turn::Waiting);
        let t = build(&w, false);
        assert_eq!(t.agents.rows[0].turn, Some(Turn::Waiting));
        assert_eq!(t.needs, 2, "k1 and c1");
    }

    /// A turn that ended with a reply asking its person is NEEDS YOU, and
    /// says so on its row; once its turn moves on, it is not.
    #[test]
    fn a_turn_that_ended_asking_needs_you() {
        let mut w = weft();
        w.2[2].asked = true;
        let t = build(&w, false);
        assert_eq!(t.needs, 2, "k1 and c2");
        let c2 = t.agents.rows.iter().find(|r| r.session == "c2").unwrap();
        assert_eq!((c2.turn, c2.asked), (Some(Turn::TurnEnded), true));
        w.2[2].turn = Some(Turn::Working);
        assert_eq!(build(&w, false).needs, 1, "answered: only k1");
    }

    #[test]
    fn a_folded_project_keeps_its_counts() {
        let t = build(&weft(), true);
        assert!(t.folded && t.agents.rows.is_empty());
        assert_eq!((t.needs, t.agents.running), (1, 3));
    }

    #[test]
    fn the_wire_names_the_fields_as_the_protocol_does() {
        let v = serde_json::to_value(build(&weft(), false)).unwrap();
        assert_eq!((&v["project"], &v["needs"]), (&"weft".into(), &1.into()));
        assert_eq!((&v["agents"]["running"], &v["agents"]["earlier"]), (&3.into(), &12.into()));
        assert_eq!(
            v["agents"]["rows"][1],
            serde_json::json!({"session": "k1", "harness": "claude", "state": "running",
                "turn": "waiting", "title": "k1 title", "at": 1129, "asks": 0})
        );
    }
}
