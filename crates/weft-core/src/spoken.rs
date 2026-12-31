//! Which of an agent's words are its replies and which its thinking, as its
//! harness's own messages tell them apart. Some harnesses' transcripts put
//! both in one text with nothing between them to tell; what the messages said
//! is taken out of such a text here. Pure: the caller hears the messages.

use std::collections::BTreeSet;

use crate::conversation::{Item, Kind};

/// What was heard of a session, each text without its spaces: a transcript
/// joins and trims them its own way.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spoken {
    replies: BTreeSet<String>,
    thoughts: BTreeSet<String>,
    /// What still comes: whether it is thinking, and how far it came.
    comes: Option<(bool, String)>,
}

impl Spoken {
    pub fn said(&mut self, text: &str) {
        self.hears(false, text);
    }

    pub fn thought(&mut self, text: &str) {
        self.hears(true, text);
    }

    /// What came is whole: a step or the turn's end came after it.
    pub fn whole(&mut self) {
        let Some((thinks, text)) = self.comes.take().filter(|(_, t)| !t.is_empty()) else { return };
        if thinks { &mut self.thoughts } else { &mut self.replies }.insert(text);
    }

    /// With what was heard of it elsewhere.
    pub fn with(&mut self, mut other: Spoken) {
        other.whole();
        self.replies.append(&mut other.replies);
        self.thoughts.append(&mut other.thoughts);
    }

    fn hears(&mut self, thinks: bool, text: &str) {
        if self.comes.as_ref().is_some_and(|(was, _)| *was != thinks) {
            self.whole();
        }
        let (_, all) = self.comes.get_or_insert_with(|| (thinks, String::new()));
        all.extend(text.chars().filter(|c| !c.is_whitespace()));
    }

    /// Takes the thinking out of the agent's words, and says whether each of
    /// them is known. What is not known stays as it is.
    pub fn tells(&self, items: &mut Vec<Item>) -> bool {
        let mut known = true;
        items.retain_mut(|item| {
            let (Kind::Agent, Some(text)) = (item.kind, &mut item.text) else { return true };
            match self.reply(text) {
                Some(reply) => *text = reply.to_string(),
                None => known = false,
            }
            !text.is_empty()
        });
        known
    }

    /// The reply in a text; none when nothing heard says what it is.
    fn reply<'a>(&self, text: &'a str) -> Option<&'a str> {
        let mut all: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let mut rest = text;
        // A text that was said is a reply, though it was thought as well.
        while !all.is_empty() && !self.replies.contains(&all) {
            // The longest, as one thought may end with the words of another.
            let ends = self.thoughts.iter().filter(|t| all.ends_with(t.as_str()));
            let thought = ends.max_by_key(|t| t.len());
            let Some(before) = thought.and_then(|t| before(rest, t.chars().count())) else {
                return (rest.len() < text.len()).then_some(rest);
            };
            all.truncate(all.len() - thought.expect("one ends it").len());
            rest = before;
        }
        Some(rest)
    }
}

/// `text` without its last `n` characters that are no spaces, where a space or
/// nothing is before them.
fn before(text: &str, n: usize) -> Option<&str> {
    let (at, _) = text.char_indices().rev().filter(|(_, c)| !c.is_whitespace()).nth(n - 1)?;
    let (rest, end) = (text[..at].trim_end(), at);
    (rest.is_empty() || rest.len() < end).then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::Conversation;
    use serde_json::json;

    fn items(texts: &[&str]) -> Vec<Item> {
        let c = Conversation::of(&crate::harness::fixture::record()).unwrap();
        let line = |t: &&str| json!({"at": "2026-01-01T00:00:00Z", "by": "agent", "text": t});
        c.read_entries(&texts.iter().map(line).collect::<Vec<_>>())
    }

    fn told(heard: &Spoken, texts: &[&str]) -> (Vec<String>, bool) {
        let mut all = items(texts);
        let known = heard.tells(&mut all);
        (all.into_iter().filter_map(|i| i.text).collect(), known)
    }

    #[test]
    fn thinking_leaves_the_replies_it_was_written_with() {
        let mut heard = Spoken::default();
        heard.thought("First the ");
        heard.thought("forecast.\n");
        heard.whole();
        heard.thought("It rains.\n\n");
        heard.thought("So no water.");
        heard.said("No water ");
        heard.said("today. ");
        heard.whole();
        let texts = ["First the forecast.", "No water today.\n\nIt rains.\nSo no water."];
        assert_eq!(told(&heard, &texts), (vec!["No water today.".into()], true));
    }

    #[test]
    fn a_reply_stays_whole_and_what_was_not_heard_is_not_known() {
        let mut heard = Spoken::default();
        heard.thought("Done.");
        heard.said("Done.");
        heard.thought("water.");
        heard.whole();
        // Said as well as thought, it is a reply; the end of a word is no thought.
        for (text, known) in [("Done.", true), ("Add underwater.", false), ("Else.", false)] {
            assert_eq!(told(&heard, &[text]), (vec![text.to_string()], known), "{text}");
        }
        // The longer of two thoughts that end alike.
        heard.thought("Much water.");
        heard.whole();
        assert_eq!(told(&heard, &["Yes.\n\nMuch water."]), (vec!["Yes.".into()], true));
    }
}
