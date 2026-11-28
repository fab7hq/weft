//! The message field's `@`: a word that starts with it, at the caret, lists
//! the project's files that match what follows, as the daemon listed them,
//! and the one picked takes the word's place as `@path`, as every harness's
//! own input reads it.

use std::ops::Range;

/// How many files the list shows.
pub const SHOWN: usize = 8;

/// The `@` word the caret is at the end of: its range, `@` included, and
/// what follows the `@`. A word starts after whitespace or at the start.
pub fn mention_at(text: &str, caret: usize) -> Option<(Range<usize>, &str)> {
    let before = text.get(..caret)?;
    let start = before
        .rfind(char::is_whitespace)
        .map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
    let word = &before[start..];
    let query = word.strip_prefix('@')?;
    Some((start..caret, query))
}

/// The files that match `query`, best first: a name that starts with it,
/// a name that holds it, a path that holds it, a path that holds its
/// letters in order; shallower and shorter first within each. Case is not
/// minded. An empty query lists the shallowest files.
pub fn matches<'a>(
    files: impl IntoIterator<Item = &'a str>,
    query: &str,
    limit: usize,
) -> Vec<&'a str> {
    let q = query.to_lowercase();
    let mut ranked: Vec<(u8, usize, usize, &str)> = files
        .into_iter()
        .filter_map(|f| {
            let path = f.to_lowercase();
            let name = path.rsplit('/').next().unwrap_or(&path);
            let tier = if q.is_empty() || name.starts_with(&q) {
                0
            } else if name.contains(&q) {
                1
            } else if path.contains(&q) {
                2
            } else if in_order(&path, &q) {
                3
            } else {
                return None;
            };
            Some((tier, f.matches('/').count(), f.len(), f))
        })
        .collect();
    ranked.sort();
    ranked.into_iter().take(limit).map(|(.., f)| f).collect()
}

/// Whether `text` holds `letters` in order.
fn in_order(text: &str, letters: &str) -> bool {
    let mut rest = text.chars();
    letters.chars().all(|l| rest.any(|c| c == l))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_that_starts_with_at_is_a_mention() {
        assert_eq!(mention_at("@", 1), Some((0..1, "")));
        assert_eq!(mention_at("look at @src/ma", 15), Some((8..15, "src/ma")));
        assert_eq!(mention_at("line\n@é", 8), Some((5..8, "é")));
        assert_eq!(mention_at("mail me@home", 12), None, "not at a word's start");
        assert_eq!(mention_at("@a b", 4), None, "the caret is past it");
        assert_eq!(mention_at("@abc", 2), Some((0..2, "a")), "only up to the caret");
    }

    #[test]
    fn names_come_before_paths_and_shallow_before_deep() {
        let files = [
            "src/main.rs",
            "crates/x/src/main.rs",
            "src/domain.rs",
            "docs/MAIN-notes.md",
            "m/a/i/n",
        ];
        assert_eq!(
            matches(files, "main", 10),
            [
                "src/main.rs",
                "docs/MAIN-notes.md",
                "crates/x/src/main.rs",
                "src/domain.rs",
                "m/a/i/n"
            ]
        );
        assert_eq!(matches(files, "src/", 2), ["src/main.rs", "src/domain.rs"]);
        assert_eq!(matches(files, "", 2), ["src/main.rs", "src/domain.rs"]);
        assert!(matches(files, "zzz", 10).is_empty());
    }
}
