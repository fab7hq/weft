//! What was asked, and what is done with its answer.

use super::*;

/// The jobs whose failure the bar says when no wait of this window shows
/// it: a work's, and a folder's preparing. Updates, Remote and a Seal's
/// receipt say theirs in place.
pub(super) const SAID_IN_THE_BAR: [&str; 7] =
    ["eval_open", "readers", "seal", "send", "ask", "undo", "prepare"];

/// What a call's answer is for, kept until the answer comes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Then {
    /// What an Eval of `unit` would read, for its dialog.
    Review {
        unit: String,
    },
    /// An agent of `harness` started: show its pane; it resumes `session`
    /// when it names one.
    Started {
        harness: String,
        session: Option<String>,
    },
    /// An app's own login, until it is over.
    SignIn,
    /// A pane's conversation, read again.
    Conversation {
        pane: u32,
    },
    /// The page before a pane's conversation's first item.
    Older {
        pane: u32,
    },
    /// An Eval's record, when the board's records do not hold it.
    Judges {
        eval: String,
    },
    /// An Eval's view: its parts, steps and changes.
    EvalView {
        eval: String,
    },
    /// One change of an Eval, as lines.
    Window {
        eval: String,
        window: String,
    },
    /// A Seal's receipt, checked by RingFrame.
    Seal {
        seal: String,
    },
    /// What the person typed for an Ask, and the prompt composed from it.
    Source {
        unit: String,
    },
    Wording {
        unit: String,
    },
    /// The Evals with what was decided on them, and the work from before 0.9.
    Past,
    /// Nothing but a refusal, which the person is shown.
    Refusal,
    /// A Seal of an Eval, on what the bar says meanwhile: refused, or
    /// recorded with or without its Git note.
    Sealed {
        eval: String,
        about: String,
    },
    /// A message for the agent in this pane: refused, its words go back to
    /// its field.
    Said {
        pane: u32,
        text: String,
        step: Option<Step>,
        files: Vec<PathBuf>,
    },
    /// A recording begun: its number, which its sound goes with.
    Listening,
    /// The answer to what the agent in this pane asks: refused, it asks still.
    Answered {
        pane: u32,
    },
    /// A message its agent does not have, back to its pane's field.
    Draft {
        pane: u32,
    },
    /// A line a finding proposed, written into its file.
    SkipAdd {
        file: String,
        line: String,
    },
    /// The project's files, for the message field's `@`.
    Files,
    /// What judges must not do, as RingFrame says it.
    Rules,
    /// The commits Undo offers for rejected work.
    Commits {
        eval: String,
    },
    /// The questions an Eval left for its Seal.
    Questions {
        eval: String,
    },
    /// A page of the earlier sessions: every one, or what a search for `q`
    /// finds.
    Sessions {
        q: String,
    },
    /// A step of Updates (`look`, `run`, `all`, `locate`) for `target`: the
    /// daemon answers once it has ended.
    Setup {
        act: String,
        target: String,
    },
    /// A yes that waits on the machine: said in the bar, and on its work's
    /// row, until its answer comes; a refusal is said where it was.
    Working(Working),
    /// A team's verb (`start`, `stop`, `make`, `test`, `apply`, `delete`),
    /// for the team `name` (none yet for a new team's `make`), and the
    /// making pane `apply` names.
    Weave {
        name: String,
        verb: &'static str,
        pane: Option<u32>,
    },
}

impl Then {
    /// What Settings asks RingFrame: asked again
    /// each time they open, so a refusal of them is forgotten then.
    pub fn is_settings(&self) -> bool {
        matches!(self, Then::Rules)
    }

    /// A read whose answer is kept in [`ProjectClient::read`], or its
    /// refusal in [`ProjectClient::refused`].
    pub(super) fn is_kept(&self) -> bool {
        self.is_settings()
            || matches!(
                self,
                Then::Judges { .. }
                    | Then::EvalView { .. }
                    | Then::Window { .. }
                    | Then::Seal { .. }
                    | Then::Source { .. }
                    | Then::Wording { .. }
                    | Then::Files
                    | Then::Past
            )
    }
}

/// What a yes waits on the machine for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Doing {
    /// A dialog being made ready: an Eval's, a stop's, a send's.
    Preparing,
    /// RingFrame opening an Eval, then its readers starting.
    Opening,
    Sending,
    Stopping,
    Undoing,
}

impl Doing {
    /// What the bar says while it works.
    pub fn said(self) -> &'static str {
        weft_core::words::word(match self {
            Doing::Preparing => "wait.preparing",
            Doing::Opening => "wait.opening_eval",
            Doing::Sending => "wait.sending",
            Doing::Stopping => "wait.stopping_eval",
            Doing::Undoing => "wait.undoing",
        })
    }

    /// The kind of job the machine runs for it, when it runs one.
    pub fn job(self) -> Option<&'static str> {
        match self {
            Doing::Opening => Some("eval_open"),
            Doing::Sending => Some("send"),
            Doing::Undoing => Some("undo"),
            Doing::Preparing | Doing::Stopping => None,
        }
    }
}

/// A yes waiting on the machine: what it does, what about, and the work it
/// is for, by its root Ask.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Working {
    pub doing: Doing,
    pub about: String,
    pub work: Option<String>,
}

/// An answer the daemon gave, with what it was for.
#[derive(Debug, Clone, PartialEq)]
pub struct Answered {
    pub then: Then,
    /// The id of the act it answers, when it was one.
    pub act: Option<String>,
    pub answer: std::result::Result<Value, String>,
    /// A refusal's code, which a program branches on; empty for an answer.
    pub code: String,
}

/// A call still unanswered: what it is for, since when, and its act's id when
/// it changes something.
pub(super) struct Owed {
    pub(super) then: Then,
    pub(super) since: Instant,
    pub(super) act: Option<String>,
}

/// Whose login runs: an account's, by its id and with none the app's own, or
/// that of a new one of this name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whose {
    Account(String),
    New(String),
}

impl Default for Whose {
    fn default() -> Self {
        Whose::Account(String::new())
    }
}
