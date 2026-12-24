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
    /// The connection dropped before Weft answered, and the Weft there now
    /// does not know it.
    NotKnown,
}

#[derive(Debug, Clone)]
pub struct Act {
    pub action: Action,
    pub on: On,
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

    /// An act was sent, in the place of an earlier one the same.
    pub fn began(&mut self, action: Action, on: On, ids: Vec<(PathBuf, String)>, from: Here) {
        self.list.retain(|a| a.action != action || a.on != on);
        self.list.push(Act { action, on, ids, since: Instant::now(), from, stands: Stands::Works });
    }

    /// The act Weft was sent with this id.
    pub fn sent_as(&mut self, id: &str) -> Option<&mut Act> {
        self.list.iter_mut().find(|a| a.ids.iter().any(|(_, i)| i == id))
    }

    pub fn working(&self) -> impl Iterator<Item = &Act> {
        self.list.iter().filter(|a| a.stands == Stands::Works)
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
