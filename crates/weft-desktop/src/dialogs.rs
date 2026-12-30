//! What is open over the page: at most one menu and one dialog.

use std::path::PathBuf;

use weft_core::export::NoteOn;

use crate::action::Menu;

/// What the bar along the window's foot asks.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum BottomBarState {
    #[default]
    None,
    QuitConfirm,
    AllowDevice {
        device_id: String,
        device_name: String,
        login: Option<String>,
    },
    /// Before an act that cannot be undone: its question, what it does,
    /// the act's name, what it costs, and the act, done on the person's word.
    Sure {
        question: String,
        what: String,
        act: String,
        cost: weft_core::asks_first::Cost,
        yes: Box<crate::action::Action>,
        /// What stops with it, listed under `what`.
        stops: Option<crate::closing::Stops>,
    },
    /// Ending an agent, from its tab's menu.
    EndAgent {
        project: PathBuf,
        pane: u32,
    },
    SealDisposition {
        project: PathBuf,
        eval: String,
        selected: String,
        reason: Option<String>,
        questions: SealQuestions,
        /// The commit a Git note of this Seal can go on, and whether one is
        /// asked for.
        note: Option<(NoteOn, bool)>,
    },
    /// An Eval about to start: what it would read, and who would.
    EvalAsk(Box<crate::eval_dialog::EvalAsk>),
    /// Undo's one dialog: the commits from where the work started, newest
    /// first, and the one picked.
    Undo {
        project: PathBuf,
        eval: String,
        commits: Vec<weft_core::after_seal::Commit>,
        picked: usize,
    },
}

/// The questions an Eval left for its Seal, as far as they are known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SealQuestions {
    /// Being read: the Seal waits for them.
    Reading,
    /// None to answer: the decision, the reason, then Seal.
    Unasked,
    /// They could not be read, and why: the Seal goes as with none, and
    /// they can be read again.
    Unread(String),
    /// One at a time, each answered before the next, then the review.
    Asking(Box<SealAsking>),
}

/// Where the person is in the Seal's questions, and since when the one
/// shown has been shown: an answer's time is counted from there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealAsking {
    pub answering: weft_core::seal_questions::Answering,
    pub shown: std::time::Instant,
}

#[derive(Default)]
pub struct Dialogs {
    /// The one menu open.
    pub menu: Option<Menu>,
    /// The level a slider in it is dragged over.
    pub level: Option<usize>,
    /// The one dialog open.
    pub bar: BottomBarState,
    /// The act now done was confirmed by the person.
    pub confirmed: bool,
    /// What each dialog or menu that is open was opened from, and where the
    /// keyboard was.
    pub openers: Vec<(u8, Option<crate::action::Action>)>,
    /// What the bar showed before a device asked to be allowed.
    pub before_allow: Option<BottomBarState>,
    /// The device last answered: the bar does not ask again while
    /// `weft remote` has not yet heard.
    pub allow_answered: Option<String>,
    /// Updates opened by itself once: it does not again.
    pub updates_offered: bool,
}
