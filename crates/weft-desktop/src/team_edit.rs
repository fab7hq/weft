//! What the team's screens hold besides the daemon's view: a staged step's
//! words being changed, the proposal shown, the agent picked to make or
//! change a team, and the panes this window opened to make one.

use std::path::PathBuf;

use crate::text_field::{Shape, TextField};

/// A pane this window opened to make or change a team, until a view names
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub project: PathBuf,
    pub pane: u32,
}

/// What the team's screens hold besides the daemon's view.
pub struct TeamUi {
    /// The staged step whose words are open.
    pub open: Option<String>,
    /// The proposal whose change is shown.
    pub shown: Option<String>,
    /// The open step's words.
    pub row: TextField,
    /// The harness picked to make or change a team with; none, the first.
    pub harness: Option<String>,
    /// The panes opened to make or change a team.
    pub made: Vec<Made>,
    /// The notice the bell opened the team's page at.
    pub notice: Option<String>,
    /// The team's older work is shown too.
    pub earlier: bool,
}

impl Default for TeamUi {
    fn default() -> Self {
        TeamUi {
            open: None,
            shown: None,
            row: TextField::new(Shape::Area),
            harness: None,
            made: Vec::new(),
            notice: None,
            earlier: false,
        }
    }
}

impl TeamUi {
    /// The step's words, `text`, open, the cursor at their end.
    pub fn fill_row(&mut self, text: &str) {
        let mut f = TextField::new(Shape::Area);
        f.paste(text);
        self.row = f;
    }
}
