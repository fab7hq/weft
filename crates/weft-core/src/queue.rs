//! What is on its way to one session: each message is handed to its agent once
//! and stays here until the agent's harness says that it arrived. One that
//! could not be handed over, or gave no sign, waits in the session's inbox for
//! the person. Nothing here is ever sent a second time by itself.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::steps::Stepped;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// To be handed over as soon as the session takes prompts.
    Waiting,
    /// Handed over, with no sign yet.
    Handed,
    /// In the inbox: it was never handed over.
    NotSent,
    /// In the inbox: it was handed over and gave no sign.
    Unconfirmed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// A UUID: what its harness names it by.
    pub id: String,
    pub text: String,
    /// When it last changed state, in milliseconds.
    pub at: i64,
    pub state: State,
    /// Weft's own, for a team: gone when the team is stopped.
    #[serde(default)]
    pub team: bool,
    /// The step the person picked for it, and what goes with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<Stepped>,
}

impl Message {
    /// All that its agent gets.
    pub fn whole(&self) -> String {
        self.sent.as_ref().map_or_else(|| self.text.clone(), |s| s.whole(&self.text))
    }

    pub fn in_inbox(&self) -> bool {
        matches!(self.state, State::NotSent | State::Unconfirmed)
    }

    fn becomes(&mut self, state: State, now: i64) {
        (self.state, self.at) = (state, now);
    }
}

/// What is kept on disk of a session while messages of its are here, for the
/// weftd after this one.
#[derive(Debug, Serialize, Deserialize)]
pub struct Kept {
    pub project: PathBuf,
    pub harness: String,
    pub folder: PathBuf,
    pub session: Option<String>,
    pub messages: Queue,
}

/// How long a harness that names a message as it takes it has to do so.
const SIGN_WITHIN: i64 = 30_000;

/// Oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Queue(pub Vec<Message>);

impl Queue {
    pub fn add(&mut self, id: String, text: String, sent: Option<Stepped>, team: bool, now: i64) {
        self.0.push(Message { id, text, at: now, state: State::Waiting, team, sent });
    }

    /// The next message to hand over, which counts as handed over from now on:
    /// to be kept so before it is.
    pub fn next(&mut self, now: i64) -> Option<Message> {
        let m = self.0.iter_mut().find(|m| m.state == State::Waiting)?;
        m.becomes(State::Handed, now);
        Some(m.clone())
    }

    /// Its harness has it, whenever it says so.
    pub fn arrived(&mut self, id: &str) -> bool {
        let before = self.0.len();
        self.0.retain(|m| m.id != id);
        self.0.len() != before
    }

    /// The session takes nothing now.
    pub fn held(&mut self, now: i64) -> bool {
        self.all(State::Waiting, State::NotSent, now)
    }

    /// Nothing more will be said of what was handed over.
    pub fn unsigned(&mut self, now: i64) -> bool {
        self.all(State::Handed, State::Unconfirmed, now)
    }

    /// Whether some message has waited too long for its sign.
    pub fn overdue(&self, now: i64) -> bool {
        self.0.iter().any(|m| m.state == State::Handed && now - m.at >= SIGN_WITHIN)
    }

    fn all(&mut self, from: State, to: State, now: i64) -> bool {
        let mut some = false;
        for m in self.0.iter_mut().filter(|m| m.state == from) {
            m.becomes(to, now);
            some = true;
        }
        some
    }

    /// Take a message out of the inbox: to delete it, to write on it, or to
    /// send it again as a new one.
    pub fn take(&mut self, id: &str) -> Option<Message> {
        let at = self.0.iter().position(|m| m.id == id && m.in_inbox())?;
        Some(self.0.remove(at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two() -> Queue {
        let mut q = Queue::default();
        q.add("a".into(), "one".into(), None, false, 0);
        q.add("b".into(), "two".into(), None, false, 0);
        q
    }

    fn states(q: &Queue) -> Vec<(&str, State)> {
        q.0.iter().map(|m| (m.id.as_str(), m.state)).collect()
    }

    #[test]
    fn each_message_is_handed_over_once_in_order_and_goes_at_its_sign() {
        let mut q = two();
        let handed: Vec<_> = std::iter::from_fn(|| q.next(1)).map(|m| m.text).collect();
        assert_eq!(handed, ["one", "two"]);
        assert!(q.arrived("b") && !q.arrived("b"));
        assert_eq!(states(&q), [("a", State::Handed)]);
        assert!(q.take("a").is_none(), "it is not in the inbox");
    }

    #[test]
    fn what_was_not_handed_over_is_told_from_what_gave_no_sign() {
        let mut q = two();
        q.next(1);
        assert!(q.held(2) && q.unsigned(2));
        assert_eq!(states(&q), [("a", State::Unconfirmed), ("b", State::NotSent)]);
        // Neither is ever handed over again by itself.
        assert_eq!(q.next(3), None);
        assert!(!q.held(3) && !q.unsigned(3));
        // A late sign still counts; the other is the person's to take out.
        assert!(q.arrived("a"));
        assert_eq!(q.take("b").unwrap().text, "two");
        assert_eq!(q, Queue::default());
    }

    #[test]
    fn only_what_was_handed_over_can_be_overdue() {
        let mut q = two();
        assert!(!q.overdue(SIGN_WITHIN));
        q.next(1);
        assert!(!q.overdue(SIGN_WITHIN) && q.overdue(SIGN_WITHIN + 1));
    }
}
