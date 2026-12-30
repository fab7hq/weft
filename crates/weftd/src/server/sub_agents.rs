//! What each subagent of a session was asked, did and said, as its harness
//! told it while it worked: a conversation of its own, read as the others are
//! and kept in memory for as long as its session runs.

use std::collections::VecDeque;

use weft_core::conversation::{Cursor, Item, Kind};

use crate::conversation::{Answer, PAGE};
use crate::turns::now_millis;

/// The most a subagent's conversation holds: what came first goes first.
const MOST: usize = 1000;

pub(super) struct Told {
    /// Told apart from another of the same id, as a file is by its number.
    of: u64,
    /// Each with the change that it last changed at.
    items: VecDeque<(u64, Item)>,
    /// How many went from its start.
    gone: u64,
    changes: u64,
    /// What it says next goes on from what it said last.
    goes_on: bool,
}

impl Told {
    pub(super) fn new() -> Self {
        let of = now_millis() as u64;
        Told { of, items: VecDeque::new(), gone: 0, changes: 0, goes_on: false }
    }

    fn add(&mut self, kind: Kind, text: Option<String>) -> &mut Item {
        self.changes += 1;
        let id = format!("{}.0", self.gone + self.items.len() as u64);
        let item = Item {
            id,
            kind,
            at: Some(now_millis()),
            text,
            sent: None,
            tool: None,
            arg: None,
            call: None,
            command: None,
            failed: None,
            files: Vec::new(),
            refs: Vec::new(),
            mentions: Vec::new(),
        };
        self.items.push_back((self.changes, item));
        if self.items.len() > MOST {
            self.items.pop_front();
            self.gone += 1;
        }
        &mut self.items.back_mut().expect("one was added").1
    }

    /// Words of `kind`, which go on from the last when those are too.
    fn says(&mut self, kind: Kind, words: &str) {
        let goes_on = std::mem::replace(&mut self.goes_on, true);
        match self.items.back_mut().filter(|(_, last)| goes_on && last.kind == kind) {
            Some((change, last)) => {
                self.changes += 1;
                *change = self.changes;
                last.text.get_or_insert_default().push_str(words);
            }
            None => {
                self.add(kind, Some(words.into()));
            }
        }
    }

    pub(super) fn asked(&mut self, words: &str) {
        self.says(Kind::Person, words);
    }

    pub(super) fn said(&mut self, words: &str) {
        self.says(Kind::Agent, words);
    }

    pub(super) fn thinks(&mut self) {
        self.goes_on = false;
    }

    pub(super) fn does(&mut self, call: &str, tool: String, arg: String) {
        self.goes_on = false;
        let step = self.add(Kind::Step, None);
        (step.call, step.tool, step.arg) = (Some(call.into()), Some(tool), Some(arg));
    }

    pub(super) fn did(&mut self, call: &str, ok: bool) {
        self.settle(|i| i.call.as_deref() == Some(call), |i| i.failed = Some(!ok));
    }

    /// It is over: how a step that still ran ended is not known.
    pub(super) fn over(&mut self) {
        self.goes_on = false;
        self.settle(|i| i.kind == Kind::Step && i.failed.is_none(), |i| i.call = None);
    }

    fn settle(&mut self, which: impl Fn(&Item) -> bool, to: impl Fn(&mut Item)) {
        for (change, item) in self.items.iter_mut().filter(|(_, i)| which(i)) {
            self.changes += 1;
            *change = self.changes;
            to(item);
        }
    }

    /// Its newest page, or the one before an item.
    pub(super) fn page(&self, before: Option<Cursor>) -> Answer {
        if before.is_some_and(|b| b.file != self.of) {
            return Answer::Reset;
        }
        let end = before.map_or(self.items.len(), |b| b.at.saturating_sub(self.gone) as usize);
        let end = end.min(self.items.len());
        let first = end.saturating_sub(PAGE);
        let items = self.items.range(first..end).map(|(_, i)| shown(i)).collect();
        let cursor = |at| Cursor { file: self.of, at };
        let before = (first > 0).then(|| cursor(self.gone + first as u64));
        Answer::Page { items, before, after: cursor(self.changes) }
    }

    /// What was added or changed after a change.
    pub(super) fn after(&self, after: Cursor) -> Answer {
        if after.file != self.of || after.at > self.changes {
            return Answer::Reset;
        }
        let items = self.items.iter().filter(|(change, _)| *change > after.at);
        let items: Vec<_> = items.map(|(_, i)| shown(i)).collect();
        match items.is_empty() {
            true => Answer::Same,
            false => Answer::Grown { items, after: Cursor { file: self.of, at: self.changes } },
        }
    }
}

/// As it goes to a device: with the files that its words name.
fn shown(item: &Item) -> Item {
    let said = item.text.as_deref().filter(|_| item.kind == Kind::Agent);
    let mentions = said.map(weft_core::files::named_in).unwrap_or_default();
    Item { mentions, ..item.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(answer: Answer) -> (Vec<Item>, Option<Cursor>, Option<Cursor>) {
        match answer {
            Answer::Page { items, before, after } => (items, before, Some(after)),
            Answer::Grown { items, after } => (items, None, Some(after)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_change_to_what_was_read_comes_again_with_the_same_id() {
        let mut told = Told::new();
        told.asked("Find the callers");
        told.said("Look");
        let (items, before, after) = read(told.page(None));
        assert_eq!((items.len(), before), (2, None));
        assert_eq!(told.after(after.unwrap()), Answer::Same);

        told.said("ing");
        told.does("c1", "Read".into(), "src/api.rs".into());
        let (grown, _, after) = read(told.after(after.unwrap()));
        assert_eq!(grown[0].id, items[1].id);
        assert_eq!(grown[0].text.as_deref(), Some("Looking"));
        assert_eq!((grown[1].kind, grown[1].failed), (Kind::Step, None));

        told.did("c1", false);
        let (grown, _, after) = read(told.after(after.unwrap()));
        assert_eq!((grown.len(), grown[0].failed), (1, Some(true)));

        // Two things said with a thought between are two; a step that ran as
        // it ended has no end.
        told.said("One");
        told.thinks();
        told.said("Two");
        told.does("c2", "Read".into(), "b".into());
        told.over();
        let (grown, ..) = read(told.after(after.unwrap()));
        let said: Vec<_> = grown.iter().map(|i| i.text.as_deref()).collect();
        assert_eq!(said, [Some("One"), Some("Two"), None]);
        assert_eq!((grown[2].call.as_ref(), grown[2].failed), (None, None));
    }

    #[test]
    fn pages_hold_every_item_once_and_a_long_one_loses_its_start() {
        let mut told = Told::new();
        let all = MOST + PAGE;
        for n in 0..all {
            told.does(&n.to_string(), "Read".into(), n.to_string());
        }
        let (mut seen, mut before) = (Vec::new(), None);
        loop {
            let (items, earlier, _) = read(told.page(before));
            seen.splice(0..0, items.into_iter().map(|i| i.arg.unwrap()));
            before = earlier;
            if before.is_none() {
                break;
            }
        }
        assert_eq!(seen, (PAGE..all).map(|n| n.to_string()).collect::<Vec<_>>());
        let of_another = Cursor { file: 1, at: 0 };
        assert_eq!(told.after(of_another), Answer::Reset);
    }
}
