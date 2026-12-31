//! What the coach found and changed.

use super::*;

/// The team's coach and what its screen shows beside its pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coach {
    pub name: String,
    pub app: String,
    /// Its pane while a round runs.
    pub pane: Option<u32>,
    /// Where it stands: proposing while a change waits, coaching while a
    /// round runs.
    pub state: Option<String>,
    /// WHAT WENT WRONG's head: since its last round, when it had one.
    pub since: String,
    /// The day of that round.
    pub since_day: Option<String>,
    /// What went wrong, grouped, the largest first; then Weft's own
    /// defects, with no count.
    pub wrong: Vec<Wrong>,
    /// The change it proposed, waiting for Save or Drop.
    pub proposed: Option<Proposed>,
    /// Every change it made, newest first.
    pub changes: Vec<Change>,
}

/// One group of what went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wrong {
    pub title: String,
    pub about: String,
    pub count: Option<usize>,
    /// What kind it is, which names its screen; none for Weft's own defects.
    pub kind: Option<String>,
    /// Each time it happened, newest first.
    pub cases: Vec<Case>,
}

/// One time something went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    /// Whom, and when.
    pub said: Said,
    /// The work it was on.
    pub item: Option<String>,
    pub title: String,
}

/// A change the coach proposed: its card, its line, what it changes, and
/// whether a test round of the team runs with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposed {
    pub id: String,
    pub line: String,
    pub edits: Vec<Edit>,
    /// When it proposed it.
    pub when: String,
    pub testing: bool,
}

/// A change the coach made: its commit, its line, and what it did since.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub commit: String,
    pub line: String,
    pub about: String,
    pub edits: Vec<Edit>,
    /// When it was made.
    pub when: String,
    /// Undone: drawn faint, with no Undo.
    pub undone: bool,
}

/// What the coach is at: proposing while its change waits for the person,
/// coaching while its round runs.
pub(super) fn coach_state(view: &TeamView) -> Option<&'static str> {
    let offers = view.cards.iter().any(|c| c.kind == CardKind::Proposal && !c.read);
    let round = view.coach.as_ref().is_some_and(|c| c.round);
    match (offers, round) {
        (true, _) => Some(word("team.proposing")),
        (_, true) => Some(word("team.coaching")),
        _ => None,
    }
}

/// The team's coach, and what its screen shows: what went wrong since its
/// last round, the change it proposed, every change it made.
pub(super) fn coach_of(
    view: &TeamView,
    title: &dyn Fn(&str) -> String,
    now: i64,
    zone: i64,
) -> Option<Coach> {
    let row = view.rows.rows.iter().find(|r| r.kind == RowKind::Coach)?;
    let none = team::Coach::default();
    let c = view.coach.as_ref().unwrap_or(&none);
    let offered = view.cards.iter().filter(|card| card.kind == CardKind::Proposal && !card.read);
    let proposed = offered.max_by_key(|card| card.at.unwrap_or(0)).map(|card| Proposed {
        id: card.id.clone(),
        line: card.line.clone().unwrap_or_default(),
        edits: card.edits.clone(),
        when: said_at(card.at.unwrap_or(0), now, zone),
        testing: card.testing,
    });
    let state = coach_state(view).map(str::to_string);
    let since_day = c.at.map(|at| day(at, now, zone));
    let since = match &since_day {
        Some(day) => fill("team.went_wrong_since", &[("when", &day.to_uppercase())]),
        None => word("team.went_wrong").to_string(),
    };
    let mut wrong: Vec<Wrong> = view
        .went_wrong
        .iter()
        .map(|g| {
            let cases: Vec<Case> = g
                .cases
                .iter()
                .rev()
                .map(|c| {
                    let on = c.item.as_deref().map(title).unwrap_or_default();
                    Case {
                        said: Said {
                            by: c.agent.clone().unwrap_or_default(),
                            when: said_at(c.at.unwrap_or(0), now, zone),
                            text: first_line(c.text.as_deref()).unwrap_or_else(|| on.clone()),
                        },
                        item: c.item.clone(),
                        title: on,
                    }
                })
                .collect();
            let newest = g.cases.last().and_then(|c| c.by.as_deref().or(c.agent.as_deref()));
            Wrong {
                title: fill(
                    &format!("team.kind_{}", g.kind),
                    &[("agent", newest.unwrap_or_default())],
                ),
                about: cases.first().map(|c| c.said.text.clone()).unwrap_or_default(),
                count: Some(cases.len()),
                kind: Some(g.kind.clone()),
                cases,
            }
        })
        .collect();
    wrong.extend(c.issues.iter().map(|i| Wrong {
        title: fill("team.weft_issue", &[("text", &i.text)]),
        about: String::new(),
        count: None,
        kind: None,
        cases: Vec::new(),
    }));
    let changes = c.changes.iter().rev().map(|ch| {
        let when = day(ch.at.unwrap_or(0), now, zone);
        let largest = ch.before.iter().max_by(|(ka, a), (kb, b)| a.cmp(b).then_with(|| kb.cmp(ka)));
        let about = match largest {
            _ if ch.undone => {
                let undone = day(ch.undone_at.unwrap_or(0), now, zone);
                fill("team.change_undone", &[("when", &when), ("undone", &undone)])
            }
            Some((kind, n)) => fill(
                "team.change_since",
                &[
                    ("when", &when),
                    ("kind", word(&format!("team.count_{kind}"))),
                    ("before", &n.to_string()),
                    ("after", &ch.after.get(kind).unwrap_or(&0).to_string()),
                ],
            ),
            None => when,
        };
        Change {
            commit: ch.commit.clone(),
            line: ch.line.clone(),
            about,
            edits: ch.edits.clone(),
            when: said_at(ch.at.unwrap_or(0), now, zone),
            undone: ch.undone,
        }
    });
    Some(Coach {
        name: row.agent.clone(),
        app: with_effort(view, &row.agent, row.app.clone().unwrap_or_default()),
        pane: c.pane.or(row.pane),
        state,
        since,
        since_day,
        wrong,
        proposed,
        changes: changes.collect(),
    })
}
