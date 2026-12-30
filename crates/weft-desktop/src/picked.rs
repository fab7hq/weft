//! Text a person picks in a conversation: from which character of which block
//! to which. A place is kept by what holds it, not by where it is drawn, so it
//! stays as the conversation scrolls and as more is said.

use std::ops::Range;

use crate::gpui::Element;

/// A character of a conversation: its block, the element in the block whose
/// words hold it, by the way down to it, and the byte in those words.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub block: usize,
    pub way: Vec<usize>,
    pub at: usize,
}

/// What a press picks at a time: once, twice and three times.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Character,
    Word,
    Paragraph,
}

impl Unit {
    pub fn of(clicks: usize) -> Self {
        match clicks {
            0 | 1 => Self::Character,
            2 => Self::Word,
            _ => Self::Paragraph,
        }
    }

    /// The bytes of `text` it takes at `at`.
    fn around(self, text: &str, at: usize) -> Range<usize> {
        let at = floor(text, at);
        match self {
            Self::Character => at..at,
            Self::Word => {
                let part = |c: char| c.is_alphanumeric() || c == '_';
                let Some(under) = text[at..].chars().next() else { return at..at };
                if !part(under) {
                    return at..at + under.len_utf8();
                }
                let from = text[..at].trim_end_matches(part).len();
                let rest = &text[at..];
                from..at + (rest.len() - rest.trim_start_matches(part).len())
            }
            Self::Paragraph => {
                let from = text[..at].rfind('\n').map_or(0, |i| i + 1);
                from..text[at..].find('\n').map_or(text.len(), |i| at + i)
            }
        }
    }
}

/// The nearest start of a character at or before `at`.
fn floor(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// What is picked: where the press was and where the pointer went, each as
/// wide as what a press takes.
#[derive(Debug, Clone, PartialEq)]
pub struct Picked {
    unit: Unit,
    from: (Place, Place),
    to: (Place, Place),
}

impl Picked {
    /// Picked by a press at `place`.
    pub fn new(unit: Unit, place: &Place, blocks: &[Element]) -> Self {
        let around = around(unit, place, blocks);
        Self { unit, from: around.clone(), to: around }
    }

    /// Picked as far as `place`.
    pub fn reach(&mut self, place: &Place, blocks: &[Element]) {
        self.to = around(self.unit, place, blocks);
    }

    /// Its first place and the one past its last.
    fn ends(&self) -> (&Place, &Place) {
        ((&self.from.0).min(&self.to.0), (&self.from.1).max(&self.to.1))
    }

    pub fn is_empty(&self) -> bool {
        let (from, to) = self.ends();
        from == to
    }

    /// Which bytes it takes of the words `way` holds in `block`.
    pub fn within(&self, block: usize, way: &[usize], text: &str) -> Range<usize> {
        let (from, to) = self.ends();
        let here = (block, way);
        let edge = |p: &Place| match (p.block, p.way.as_slice()).cmp(&here) {
            std::cmp::Ordering::Less => 0,
            std::cmp::Ordering::Equal => floor(text, p.at),
            std::cmp::Ordering::Greater => text.len(),
        };
        edge(from)..edge(to)
    }

    /// The words it takes, each block apart as it is drawn apart.
    pub fn words(&self, blocks: &[Element]) -> String {
        let (from, to) = self.ends();
        let mut out = String::new();
        let mut last: Option<(usize, Vec<usize>)> = None;
        for (ix, block) in blocks.iter().enumerate().take(to.block + 1).skip(from.block) {
            for (way, text) in said(block) {
                let taken = self.within(ix, &way, text);
                if taken.is_empty() {
                    continue;
                }
                if let Some((before, was)) = &last {
                    out.push_str(if *before == ix { apart(block, was, &way) } else { "\n\n" });
                }
                out.push_str(&text[taken]);
                last = Some((ix, way));
            }
        }
        out
    }

    /// The blocks `changed` became the first `new.len()` of `new`, those after
    /// them moved with it: the places it holds go along. `None` when a block
    /// that held one is gone.
    pub fn follow(
        mut self,
        changed: Range<usize>,
        old: &[Element],
        new: &[Element],
    ) -> Option<Self> {
        for place in [&mut self.from.0, &mut self.from.1, &mut self.to.0, &mut self.to.1] {
            if place.block >= changed.end {
                place.block = place.block - changed.end + changed.start + new.len();
            } else if place.block >= changed.start {
                let id = old.get(place.block).and_then(|b| b.id.as_ref());
                let same = id.and_then(|id| new.iter().position(|b| b.id.as_ref() == Some(id)));
                let within = place.block - changed.start;
                let at = same.or((within < new.len()).then_some(within))?;
                place.block = changed.start + at;
            }
        }
        Some(self)
    }
}

/// What `unit` takes at `place`.
fn around(unit: Unit, place: &Place, blocks: &[Element]) -> (Place, Place) {
    let text = blocks.get(place.block).and_then(|b| words_at(b, &place.way)).unwrap_or("");
    let taken = unit.around(text, place.at);
    let at = |at| Place { at, ..place.clone() };
    (at(taken.start), at(taken.end))
}

fn words_at<'a>(block: &'a Element, way: &[usize]) -> Option<&'a str> {
    way.iter().try_fold(block, |el, i| el.children.get(*i))?.text.as_deref()
}

/// Every piece of words in a block, in order, and the way to each.
fn said(block: &Element) -> Vec<(Vec<usize>, &str)> {
    fn gather<'a>(el: &'a Element, way: &mut Vec<usize>, out: &mut Vec<(Vec<usize>, &'a str)>) {
        if let Some(text) = el.text.as_deref().filter(|t| !t.is_empty()) {
            out.push((way.clone(), text));
        }
        for (i, child) in el.children.iter().enumerate() {
            way.push(i);
            gather(child, way, out);
            way.pop();
        }
    }
    let mut out = Vec::new();
    gather(block, &mut Vec::new(), &mut out);
    out
}

/// What stands between two pieces of a block's words: a space between those on
/// one line, a tab between a table's cells, an empty line between an agent's
/// paragraphs, a new line between the rest.
fn apart(block: &Element, before: &[usize], after: &[usize]) -> &'static str {
    let layer = |el: &Element, name: &str| el.layer_name.as_deref() == Some(name);
    let (mut el, mut listed) = (block, false);
    for (a, b) in before.iter().zip(after) {
        listed |= layer(el, "md list");
        if a != b {
            let (Some(first), Some(next)) = (el.children.get(*a), el.children.get(*b)) else {
                return "\n";
            };
            let of_message =
                |el: &Element| el.layer_name.as_deref().is_some_and(|l| l.starts_with("md "));
            return match () {
                () if layer(next, "md cell") => "\t",
                () if el.is_row() => " ",
                () if !listed && of_message(first) && of_message(next) => "\n\n",
                () => "\n",
            };
        }
        let Some(child) = el.children.get(*a) else { return "\n" };
        el = child;
    }
    "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpui::{div, span};
    use crate::markdown_view::message;

    fn place(block: usize, way: &[usize], at: usize) -> Place {
        Place { block, way: way.to_vec(), at }
    }

    /// The place of `needle`'s start in a block.
    fn find(blocks: &[Element], block: usize, needle: &str) -> Place {
        let (way, at) = said(&blocks[block])
            .into_iter()
            .find_map(|(way, text)| Some((way, text.find(needle)?)))
            .unwrap_or_else(|| panic!("{needle} in block {block}"));
        Place { block, way, at }
    }

    fn picked(blocks: &[Element], from: Place, to: Place) -> Picked {
        let mut p = Picked::new(Unit::Character, &from, blocks);
        p.reach(&to, blocks);
        p
    }

    fn talk() -> Vec<Element> {
        vec![
            div().id("1").child(div().text("Refresh the token\nbefore it expires")),
            div().id("2").child(div().flex_row().child(span("claude")).child(span("11:21"))).child(
                message("It tries **once** more.\n\n- one\n- two\n\n```\na = 1\nb = 2\n```\n"),
            ),
            div().id("3").child(div().text("▸ 2 tool steps · Read a.rs")),
        ]
    }

    #[test]
    fn a_pick_over_three_blocks_is_their_words_as_they_stand_apart() {
        let blocks = talk();
        let mut to = find(&blocks, 2, " · Read");
        let mut p = picked(&blocks, find(&blocks, 0, "before"), to.clone());
        let words = "before it expires\n\nclaude 11:21\nIt tries once more.\n\n• one\n• two\n\na = 1\nb = 2\n\n▸ 2 tool steps";
        assert_eq!(p.words(&blocks), words);
        // Dragged the other way, the same.
        p = picked(&blocks, to.clone(), find(&blocks, 0, "before"));
        assert_eq!(p.words(&blocks), words);
        to.at = 0;
        assert!(picked(&blocks, to.clone(), to).is_empty());
    }

    #[test]
    fn a_tables_cells_stand_a_tab_apart() {
        let blocks = vec![message("| file | change |\n| --- | --- |\n| a.rs | new |\n")];
        let mut to = find(&blocks, 0, "new");
        to.at += 3;
        let p = picked(&blocks, find(&blocks, 0, "file"), to);
        assert_eq!(p.words(&blocks), "file\tchange\na.rs\tnew");
    }

    #[test]
    fn two_presses_take_a_word_and_three_a_paragraph() {
        let blocks = talk();
        let at = |needle: &str| {
            let mut p = find(&blocks, 0, needle);
            p.at += 1;
            p
        };
        let taken = |unit, p: &Place| Picked::new(unit, p, &blocks).words(&blocks);
        assert_eq!(taken(Unit::Word, &at("token")), "token");
        assert_eq!(taken(Unit::Paragraph, &at("token")), "Refresh the token");
        assert_eq!(taken(Unit::Character, &at("token")), "");
        // Dragged on, it takes whole words both ways.
        let mut p = Picked::new(Unit::Word, &at("token"), &blocks);
        p.reach(&at("expires"), &blocks);
        assert_eq!(p.words(&blocks), "token\nbefore it expires");
        p.reach(&at("the"), &blocks);
        assert_eq!(p.words(&blocks), "the token");
    }

    #[test]
    fn a_place_inside_a_character_is_its_start() {
        let blocks = vec![div().text("日本語")];
        let p = picked(&blocks, place(0, &[], 1), place(0, &[], 7));
        assert_eq!(p.words(&blocks), "日本");
    }

    /// More is said, a message on its way is taken, an older page is read:
    /// the same words stay picked.
    #[test]
    fn what_is_picked_stays_as_blocks_come_and_change() {
        let blocks = talk();
        let mut to = find(&blocks, 2, "tool");
        to.at += 4;
        let p = picked(&blocks, find(&blocks, 1, "once"), to);
        let words = p.words(&blocks);

        let mut older = vec![div().id("0").text("before all of it")];
        older.extend(blocks.clone());
        let moved = p.clone().follow(0..0, &blocks, &older[..1]).expect("still there");
        assert_eq!(moved.words(&older), words);

        // The steps, the last block, took one more and another name.
        let mut more = blocks.clone();
        more[2] = div().id("4").child(div().text("▸ 3 tool steps · Read a.rs, Read b.rs"));
        more.push(div().id("5").text("and done"));
        let grown = p.clone().follow(2..3, &blocks, &more[2..]).expect("still there");
        assert_eq!(grown.words(&more), words.replace("2 tool", "3 tool"));

        assert_eq!(p.follow(1..3, &blocks, &[]), None, "gone with its blocks");
    }
}
