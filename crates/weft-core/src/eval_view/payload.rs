//! What a device is sent of an Eval.

use super::*;

/// The whole view as a device draws it: the list, each item's detail, and
/// the lines of each change an item points at, with the ones a reading
/// quoted lit. `hunks` holds the text of each change read.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Payload {
    pub eval_id: String,
    pub title: String,
    pub closed: bool,
    pub headline: String,
    pub waiting: bool,
    pub items: Vec<Item>,
    pub lines: BTreeMap<String, Lines>,
    /// While it runs.
    pub progress: Option<Progress>,
    /// It ended with nothing read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<Failed>,
}

/// One change's file and its lines.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Lines {
    pub path: String,
    pub lines: Vec<Line>,
}

/// One line of a change, with its number on the side it is on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    pub n: Option<u32>,
    pub text: String,
    /// A reading quoted it.
    pub lit: bool,
}

pub fn payload(view: &EvalView, hunks: &BTreeMap<String, String>) -> Payload {
    let lines = view
        .windows
        .iter()
        .filter_map(|w| {
            let lines = numbered(hunks.get(&w.id)?, &w.quotes);
            Some((w.id.clone(), Lines { path: w.path.clone(), lines }))
        })
        .collect();
    Payload {
        eval_id: view.eval_id.clone(),
        title: view.title.clone(),
        closed: view.closed,
        headline: match view.closed && view.failed.is_none() {
            true => view.headline(),
            false => String::new(),
        },
        waiting: view.waiting,
        items: view.items.clone(),
        lines,
        progress: view.running().cloned(),
        failed: view.failed.clone(),
    }
}

/// A change's lines without the window's own `---` and `@@` headings, each
/// numbered from its hunk: a removed line on the old side, the rest on the new.
pub fn numbered(text: &str, quotes: &[String]) -> Vec<Line> {
    let (mut old, mut new) = (0u32, 0u32);
    let at = |h: &str, side: char| {
        h.split_whitespace()
            .find_map(|p| p.strip_prefix(side))
            .and_then(|p| p.split(',').next()?.parse().ok())
    };
    let mut out = Vec::new();
    for (line, lit) in hunk_lines(text, quotes) {
        if line.starts_with("--- ") {
            continue;
        }
        if line.starts_with("@@ ") {
            (old, new) = (at(&line, '-').unwrap_or(old), at(&line, '+').unwrap_or(new));
            continue;
        }
        let n = match line.chars().next() {
            Some('-') => (old += 1, old - 1).1,
            Some('+') => (new += 1, new - 1).1,
            Some(' ') => (old += 1, new += 1, new - 1).2,
            _ => {
                out.push(Line { n: None, text: line, lit });
                continue;
            }
        };
        out.push(Line { n: Some(n), text: line, lit });
    }
    out
}

/// A change's hunk, each line with whether a reading's quote is on it.
pub fn hunk_lines(text: &str, quotes: &[String]) -> Vec<(String, bool)> {
    let squash = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    let quotes: Vec<String> = quotes.iter().map(|q| squash(q)).filter(|q| !q.is_empty()).collect();
    text.lines()
        .map(|l| {
            let body = squash(l.get(1..).unwrap_or_default());
            let lit = !body.is_empty()
                && quotes.iter().any(|q| q.contains(&body) || body.contains(q.as_str()));
            (l.to_string(), lit)
        })
        .collect()
}
