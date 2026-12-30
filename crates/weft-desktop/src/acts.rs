//! What each button asked of Weft, in one table: by the act and what it is
//! on, so an act holds its own button and no other's.

use std::path::PathBuf;
use std::time::Instant;

use crate::action::Action;
use crate::places::Here;
use crate::request::Need;

/// What an act is on, when its action does not say it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum On {
    /// Its action names it, or it is the machine's.
    Named,
    Team(PathBuf, String),
    Agent(PathBuf, u32),
    /// A session or a team's item an Eval is asked of, or an Eval undone.
    Work(PathBuf, String),
    /// One thing an agent asks the person.
    Asked(PathBuf, u32, Need),
    /// The tunnel picked.
    Tunnel(String),
}

/// How an act stands. One at rest is not in the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stands {
    Works,
    /// Weft refused it, or could not do it: why.
    Refused(String),
}

#[derive(Debug, Clone)]
pub struct Act {
    pub action: Action,
    pub on: On,
    /// What its button says; none when no button asked it.
    pub name: Option<String>,
    /// Its ids, as Weft was sent them, and each one's link.
    pub ids: Vec<(PathBuf, String)>,
    pub since: Instant,
    /// Where the person was: its answer moves them only if they still are.
    pub from: Here,
    pub stands: Stands,
}

#[derive(Debug, Clone, Default)]
pub struct Acts {
    list: Vec<Act>,
    /// The last button clicked, and when: a second click on it at once is
    /// one click.
    pub last_click: Option<(crate::action::Action, std::time::Instant)>,
    /// An act is under way: what it dispatches in turn is part of it.
    pub dispatching: bool,
    /// What the machine would not do, said where it was asked until the
    /// person acts again.
    pub failed: Option<String>,
    /// The act the connection dropped under before Weft answered, which the
    /// Weft there now does not know: kept over every page until the person
    /// puts it away, or presses it again.
    pub not_known: Option<Act>,
    /// The Eval whose Seal is recorded without the Git note asked for, and
    /// what to say of it, until it is put away.
    pub note_failed: Option<(String, (String, String))>,
    /// When the window was last drawn again for the time something has
    /// been working.
    pub ticked_at: Option<std::time::Instant>,
    /// A button that waits for Weft shows that it does.
    pub busy_shown: bool,
}

impl Acts {
    pub fn of(&self, action: &Action, on: &On) -> Option<&Act> {
        self.list.iter().find(|a| a.action == *action && a.on == *on)
    }

    /// Of what was asked last and is not answered yet, the first `what` takes.
    pub fn waits<T>(&self, what: impl Fn(&Action) -> Option<T>) -> Option<T> {
        let works = self.list.iter().rev().filter(|a| a.stands == Stands::Works);
        works.map(|a| &a.action).find_map(what)
    }

    /// An act was sent, in the place of an earlier one the same.
    pub fn began(
        &mut self,
        (action, on): (Action, On),
        name: Option<String>,
        ids: Vec<(PathBuf, String)>,
        from: Here,
    ) {
        let same = |a: &Act| a.action == action && a.on == on;
        self.list.retain(|a| !same(a));
        if self.not_known.as_ref().is_some_and(same) {
            self.not_known = None;
        }
        let since = Instant::now();
        self.list.push(Act { action, on, name, ids, since, from, stands: Stands::Works });
    }

    /// The act Weft was sent with this id.
    pub fn sent_as(&mut self, id: &str) -> Option<&mut Act> {
        self.list.iter_mut().find(|a| a.ids.iter().any(|(_, i)| i == id))
    }

    pub fn working(&self) -> impl Iterator<Item = &Act> {
        self.list.iter().filter(|a| a.stands == Stands::Works)
    }

    /// It is over, and nothing is said beside its button.
    pub fn end(&mut self, act: &Act) {
        self.list.retain(|a| a.ids != act.ids);
    }

    /// Those that work no more are at rest; what one said of its end stays.
    pub fn settle(&mut self, works: impl Fn(&Act) -> bool) {
        self.list.retain(|a| a.stands != Stands::Works || works(a));
    }

    /// The person acts again: what was said of the acts before is read.
    pub fn read(&mut self) {
        self.list.retain(|a| a.stands == Stands::Works);
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
}
