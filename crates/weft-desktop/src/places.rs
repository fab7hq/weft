//! Where the person is: one stack of places, the one shown on top. With
//! none, the panes have the window. Each names what it shows and holds no
//! copy of it.

use std::mem::discriminant;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Page(ActiveSheet),
    /// An agent's pane, opened from the page under it.
    Agent(PathBuf, u32),
}

/// Right-pane sheet overlay or modal view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveSheet {
    /// Start an agent in a project, the agent app picked, and which of its
    /// accounts: none is the one used last.
    Start {
        project: PathBuf,
        harness: Option<String>,
        account: Option<String>,
    },
    /// Settings, on one of its sections.
    Settings {
        tab: crate::action::SettingsTab,
    },
    /// A unit of work's Details, by its root Ask.
    Unit {
        project: PathBuf,
        unit: String,
    },
    /// An Ask's own Details.
    WorkDetail {
        project: PathBuf,
        unit: String,
    },
    /// An Eval of `unit` opening: its page until it has an id.
    EvalOpening {
        project: PathBuf,
        unit: String,
        title: String,
    },
    /// The Eval view: the item picked, then `lines` or `reads` when one of
    /// them is open.
    EvalView {
        project: PathBuf,
        eval: String,
        at: Vec<String>,
    },
    SealDetail {
        project: PathBuf,
        seal: String,
    },
    SessionDetail {
        project: PathBuf,
        session: String,
    },
    Updates,
    Remote,
    /// A team's screen: what needs the person, the team, its work.
    Team {
        project: PathBuf,
        weave: String,
    },
    /// One piece of a team's work.
    TeamWork {
        project: PathBuf,
        weave: String,
        item: String,
    },
    /// A team's Settings.
    TeamSettings {
        project: PathBuf,
        weave: String,
    },
    /// A team's coach: its pane, what went wrong, its changes.
    Coach {
        project: PathBuf,
        weave: String,
    },
    /// One kind of what went wrong, by its kind.
    CoachWrong {
        project: PathBuf,
        weave: String,
        kind: String,
    },
    /// One of the coach's changes, by its card or its commit.
    CoachChange {
        project: PathBuf,
        weave: String,
        id: String,
    },
    /// One of a team's agents.
    TeamAgent {
        project: PathBuf,
        weave: String,
        agent: String,
    },
    /// The agent that makes a new team, or changes the team `change`
    /// names, picked.
    MakeTeam {
        project: PathBuf,
        change: Option<String>,
    },
}

/// Where the person was when they asked for something: the place on top and
/// the agent in front. What comes later moves them only if they still are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Here {
    pub place: Option<Place>,
    pub front: Option<(PathBuf, u32)>,
}

#[derive(Debug, Clone, Default)]
pub struct Places(Vec<Place>);

impl Places {
    pub fn top(&self) -> Option<&Place> {
        self.0.last()
    }

    /// The page shown; none while panes are.
    pub fn page(&self) -> Option<&ActiveSheet> {
        match self.0.last()? {
            Place::Page(p) => Some(p),
            Place::Agent(..) => None,
        }
    }

    pub fn page_mut(&mut self) -> Option<&mut ActiveSheet> {
        match self.0.last_mut()? {
            Place::Page(p) => Some(p),
            Place::Agent(..) => None,
        }
    }

    /// Start over at this page, with nothing to go back to.
    pub fn open(&mut self, page: ActiveSheet) {
        self.0 = vec![Place::Page(page)];
    }

    /// Over what is shown. A page already in the stack is gone back to, and
    /// one of the same kind as the page shown takes its place.
    pub fn push(&mut self, page: ActiveSheet) {
        let page = Place::Page(page);
        if let Some(at) = self.0.iter().position(|p| *p == page) {
            return self.0.truncate(at + 1);
        }
        if let (Some(Place::Page(shown)), Place::Page(next)) = (self.0.last(), &page)
            && discriminant(shown) == discriminant(next)
        {
            self.0.pop();
        }
        self.0.push(page);
    }

    pub fn push_agent(&mut self, project: PathBuf, pane: u32) {
        self.0.push(Place::Agent(project, pane));
    }

    /// Back to what is under it, past each place that is not there any more.
    pub fn back(&mut self, there: impl Fn(&Place) -> bool) {
        self.0.pop();
        while self.0.last().is_some_and(|p| !there(p)) {
            self.0.pop();
        }
    }

    /// What Back leads to.
    pub fn before(&self, there: impl Fn(&Place) -> bool) -> Option<&Place> {
        self.0.iter().rev().skip(1).find(|p| there(p))
    }

    /// The panes have the window.
    pub fn close(&mut self) {
        self.0.clear();
    }

    pub fn retain(&mut self, keep: impl Fn(&Place) -> bool) {
        self.0.retain(keep);
    }

    /// `next` in the place of `page`, wherever that stands.
    pub fn replace(&mut self, page: &ActiveSheet, next: ActiveSheet) {
        let held = |p: &&mut Place| matches!(p, Place::Page(p) if p == page);
        if let Some(p) = self.0.iter_mut().find(held) {
            *p = Place::Page(next);
        }
    }

    /// The agent shown over its page is this one now.
    pub fn agent_is(&mut self, project: PathBuf, pane: u32) {
        if let Some(Place::Agent(p, n)) = self.0.last_mut() {
            (*p, *n) = (project, pane);
        }
    }

    pub fn pages(&self) -> impl Iterator<Item = &ActiveSheet> {
        self.0.iter().filter_map(|p| match p {
            Place::Page(p) => Some(p),
            Place::Agent(..) => None,
        })
    }

    #[cfg(test)]
    pub fn depth(&self) -> usize {
        self.0.len()
    }
}

impl Place {
    /// The project it is in; none for the machine's own pages.
    pub fn project(&self) -> Option<&Path> {
        match self {
            Place::Agent(project, _) => Some(project),
            Place::Page(p) => p.project(),
        }
    }

    /// The team it is of.
    pub fn team(&self) -> Option<(&Path, &str)> {
        match self {
            Place::Agent(..) => None,
            Place::Page(p) => p.team(),
        }
    }
}

impl ActiveSheet {
    pub fn project(&self) -> Option<&Path> {
        match self {
            ActiveSheet::Settings { .. } | ActiveSheet::Updates | ActiveSheet::Remote => None,
            ActiveSheet::Start { project, .. }
            | ActiveSheet::Unit { project, .. }
            | ActiveSheet::WorkDetail { project, .. }
            | ActiveSheet::EvalView { project, .. }
            | ActiveSheet::EvalOpening { project, .. }
            | ActiveSheet::SealDetail { project, .. }
            | ActiveSheet::SessionDetail { project, .. }
            | ActiveSheet::Team { project, .. }
            | ActiveSheet::TeamWork { project, .. }
            | ActiveSheet::TeamSettings { project, .. }
            | ActiveSheet::Coach { project, .. }
            | ActiveSheet::CoachWrong { project, .. }
            | ActiveSheet::CoachChange { project, .. }
            | ActiveSheet::TeamAgent { project, .. }
            | ActiveSheet::MakeTeam { project, .. } => Some(project),
        }
    }

    /// The team whose page it is, or a page that opens from it.
    pub fn team(&self) -> Option<(&Path, &str)> {
        match self {
            ActiveSheet::Team { project, weave }
            | ActiveSheet::TeamWork { project, weave, .. }
            | ActiveSheet::TeamSettings { project, weave }
            | ActiveSheet::Coach { project, weave }
            | ActiveSheet::CoachWrong { project, weave, .. }
            | ActiveSheet::CoachChange { project, weave, .. }
            | ActiveSheet::TeamAgent { project, weave, .. } => Some((project, weave)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn team() -> ActiveSheet {
        ActiveSheet::Team { project: "/w/weft".into(), weave: "delivery".into() }
    }

    fn work(item: &str) -> ActiveSheet {
        let (project, weave) = ("/w/weft".into(), "delivery".into());
        ActiveSheet::TeamWork { project, weave, item: item.into() }
    }

    fn eval(id: &str) -> ActiveSheet {
        ActiveSheet::EvalView { project: "/w/weft".into(), eval: id.into(), at: Vec::new() }
    }

    #[test]
    fn each_place_goes_back_to_the_one_it_was_opened_over() {
        let mut p = Places::default();
        p.open(team());
        p.push(work("ask_1"));
        p.push_agent("/w/weft".into(), 4);
        p.push(eval("evl_1"));
        assert_eq!(p.before(|_| true), Some(&Place::Agent("/w/weft".into(), 4)));
        p.back(|_| true);
        assert_eq!((p.page(), p.depth()), (None, 3), "the agent's pane");
        p.back(|_| true);
        assert_eq!(p.page(), Some(&work("ask_1")));
        p.back(|_| true);
        p.back(|_| true);
        assert_eq!((p.page(), p.depth()), (None, 0));
    }

    #[test]
    fn a_page_of_the_same_kind_takes_its_place_and_one_already_there_is_gone_back_to() {
        let mut p = Places::default();
        p.open(team());
        p.push(eval("evl_1"));
        p.push(eval("evl_2"));
        assert_eq!((p.page(), p.depth()), (Some(&eval("evl_2")), 2));
        p.push(team());
        assert_eq!((p.page(), p.depth()), (Some(&team()), 1));
    }

    #[test]
    fn back_passes_a_place_that_is_gone() {
        let mut p = Places::default();
        p.open(team());
        p.push(work("ask_1"));
        p.push(eval("evl_1"));
        let there = |p: &Place| *p != Place::Page(work("ask_1"));
        assert_eq!(p.before(there), Some(&Place::Page(team())));
        p.back(there);
        assert_eq!(p.page(), Some(&team()));
    }
}
