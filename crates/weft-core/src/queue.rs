//! What is on its way to one session: each message is handed to its agent once
//! and stays here until the agent's harness says that it arrived. One that
//! gave no sign, or cannot be sent as it is, waits in the session's inbox for
//! the person. One its agent has not had yet waits there too, and goes by
//! itself: once the agent finishes, or runs again.
//! Nothing here is ever sent a second time by itself.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::files::picture_type;
use crate::steps::Stepped;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// In the inbox: it waits until the agent finishes, or runs again.
    Held,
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
    /// The files the person added to it, each by its whole path.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<PathBuf>,
}

/// The words of a message that is its files alone: their names, `[shot.png]`.
pub fn named(files: &[PathBuf]) -> String {
    let name = |f: &PathBuf| f.file_name().map(|n| format!("[{}]", n.to_string_lossy()));
    files.iter().filter_map(name).collect::<Vec<_>>().join(" ")
}

/// The person's words, and under them the path of each file that does not go
/// as a picture. `pictures`: whether the agent takes those with the words.
pub fn words_with(text: &str, files: &[PathBuf], pictures: bool) -> String {
    let by_path = files.iter().map(|f| f.to_string_lossy());
    let by_path: Vec<_> = by_path.filter(|f| !pictures || picture_type(f).is_none()).collect();
    match by_path.is_empty() {
        true => text.into(),
        false => format!("{text}\n\n{}", by_path.join("\n")),
    }
}

/// What a message is made of.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Says {
    pub text: String,
    pub sent: Option<Stepped>,
    pub files: Vec<PathBuf>,
    /// It waits until the agent finishes.
    pub hold: bool,
}

impl From<String> for Says {
    fn from(text: String) -> Self {
        Says { text, ..Says::default() }
    }
}

impl Message {
    pub fn words(&self, pictures: bool) -> String {
        words_with(&self.text, &self.files, pictures)
    }

    /// All that its agent gets as text.
    pub fn whole(&self, pictures: bool) -> String {
        let words = self.words(pictures);
        self.sent.as_ref().map_or_else(|| words.clone(), |s| s.whole(&words))
    }

    /// The person's own words: none when it is its files alone.
    pub fn theirs(&self) -> &str {
        let alone = !self.files.is_empty() && self.text == named(&self.files);
        if alone { "" } else { &self.text }
    }

    pub fn pictures(&self) -> impl Iterator<Item = &PathBuf> {
        self.files.iter().filter(|f| picture_type(&f.to_string_lossy()).is_some())
    }

    pub fn in_inbox(&self) -> bool {
        matches!(self.state, State::Held | State::NotSent | State::Unconfirmed)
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
    pub fn add(&mut self, id: String, says: Says, team: bool, now: i64) {
        let Says { text, sent, files, hold } = says;
        let state = if hold { State::Held } else { State::Waiting };
        self.0.push(Message { id, text, at: now, state, team, sent, files });
    }

    /// The agent finished: the first message held for it goes, and the next
    /// one once it has finished with that.
    pub fn let_go(&mut self, now: i64) -> bool {
        let held = self.0.iter_mut().find(|m| m.state == State::Held);
        held.map(|m| m.becomes(State::Waiting, now)).is_some()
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

    /// The session takes nothing now: what the person sent waits until it runs
    /// again, and a team's is not sent.
    pub fn wait(&mut self, now: i64) {
        for m in self.0.iter_mut().filter(|m| matches!(m.state, State::Held | State::Waiting)) {
            match m.team {
                true => m.becomes(State::NotSent, now),
                // It says since when it waits.
                false => m.state = State::Held,
            }
        }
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
        q.add("a".into(), "one".to_string().into(), false, 0);
        q.add("b".into(), "two".to_string().into(), false, 0);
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
    fn a_file_goes_by_its_path_under_the_words_unless_it_goes_as_a_picture() {
        use crate::steps::Step;
        let sent =
            Stepped { step: Step::Review, command: "/r".into(), rules: vec!["Be brief.".into()] };
        let files = ["/a/shot 1.PNG", "/a/login.log"].map(PathBuf::from).into();
        let mut q = Queue::default();
        q.add(
            "a".into(),
            Says { text: "Why?".into(), sent: Some(sent), files, hold: false },
            false,
            0,
        );
        let m = &q.0[0];
        assert_eq!(m.whole(true), "/r Why?\n\n/a/login.log\n\nBe brief.");
        assert_eq!(m.words(false), "Why?\n\n/a/shot 1.PNG\n/a/login.log");
        assert_eq!(m.pictures().collect::<Vec<_>>(), [&PathBuf::from("/a/shot 1.PNG")]);
    }

    #[test]
    fn what_was_not_handed_over_is_told_from_what_gave_no_sign() {
        let mut q = two();
        q.next(1);
        q.add("t".into(), "a step".to_string().into(), true, 0);
        q.wait(2);
        assert!(q.unsigned(2) && !q.unsigned(3));
        let stand = [("a", State::Unconfirmed), ("b", State::Held), ("t", State::NotSent)];
        assert_eq!(states(&q), stand);
        assert_eq!(q.next(3), None);
        // Only what its agent never had goes by itself, and a team's does not.
        assert!(q.let_go(3) && !q.let_go(3));
        assert_eq!(q.next(3).unwrap().id, "b");
        q.arrived("b");
        q.take("t");
        q.add("b".into(), "two".to_string().into(), false, 3);
        q.wait(3);
        // A late sign still counts; the other is the person's to take out.
        assert!(q.arrived("a"));
        assert_eq!(q.take("b").unwrap().text, "two");
        assert_eq!(q, Queue::default());
    }

    #[test]
    fn a_held_message_goes_once_the_agent_finished_and_one_at_a_time() {
        let mut q = Queue::default();
        for id in ["a", "b", "c"] {
            let says = Says { text: id.into(), hold: true, ..Says::default() };
            q.add(id.into(), says, false, 0);
        }
        assert!(q.next(1).is_none() && q.0.iter().all(Message::in_inbox));
        assert!(q.let_go(1));
        assert_eq!(q.next(1).unwrap().id, "a");
        assert_eq!(q.next(1), None, "the next waits for its own turn's end");
        assert_eq!(q.take("b").unwrap().text, "b");
        // Its session gone, it waits for that to run again.
        q.wait(2);
        assert_eq!(states(&q), [("a", State::Handed), ("c", State::Held)]);
        assert!(q.let_go(3));
    }

    #[test]
    fn only_what_was_handed_over_can_be_overdue() {
        let mut q = two();
        assert!(!q.overdue(SIGN_WITHIN));
        q.next(1);
        assert!(!q.overdue(SIGN_WITHIN) && q.overdue(SIGN_WITHIN + 1));
    }
}
