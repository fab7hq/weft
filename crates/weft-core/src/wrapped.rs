//! What a harness does to text it hands back, undone. A long paste, for
//! one, comes back inside tags of the harness's own. Each harness file lists
//! its steps; [`Chain`] builds a [`Form`] for each ([`Step::form`], the one
//! place a kind of step becomes code) and applies them in order, so every
//! reader gets the words as typed, whichever harness sent them.

use serde::{Deserialize, Serialize};

/// One way a harness changes text, undone.
pub trait Form {
    fn plain(&self, text: String) -> String;
}

/// One step of a harness's chain, as its file writes it. A new kind of
/// step is a new variant here and its [`Form`]; no reader changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Step {
    /// A tag's name, such as `pasted_content`: its open and close tags go,
    /// what they wrap stays in its place.
    Tag(String),
}

impl Step {
    /// The factory: the [`Form`] that undoes this step.
    pub fn form(&self) -> Box<dyn Form> {
        match self {
            Step::Tag(name) => Box::new(Tag(name.clone())),
        }
    }
}

/// A harness's steps, in the order its file lists them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Chain(pub Vec<Step>);

impl Chain {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Form for Chain {
    /// Each step's form in turn, the first on the text as received.
    fn plain(&self, text: String) -> String {
        self.0.iter().map(Step::form).fold(text, |t, form| form.plain(t))
    }
}

/// [`Step::Tag`]'s form.
struct Tag(String);

impl Form for Tag {
    fn plain(&self, text: String) -> String {
        unwrapped(&text, &self.0)
    }
}

/// The text without `tag`'s open and close tags, attributes and all, and
/// without the line break just inside each; trimmed when a tag was removed.
fn unwrapped(text: &str, tag: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut found = false;
    while let Some(at) = rest.find('<') {
        let after = &rest[at + 1..];
        let closing = after.starts_with('/');
        let name = after.strip_prefix('/').unwrap_or(after);
        let is_tag = name.strip_prefix(tag).is_some_and(|r| {
            r.starts_with(|c: char| c == '>' || c.is_whitespace()) && r.contains('>')
        });
        if !is_tag {
            out.push_str(&rest[..=at]);
            rest = after;
            continue;
        }
        found = true;
        let before = &rest[..at];
        out.push_str(if closing { before.strip_suffix('\n').unwrap_or(before) } else { before });
        let end = at + 1 + after.find('>').expect("checked") + 1;
        rest = &rest[end..];
        if !closing {
            rest = rest.strip_prefix('\n').unwrap_or(rest);
        }
    }
    out.push_str(rest);
    if found { out.trim().to_string() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain(file: &str) -> Chain {
        let table: toml::Value = toml::from_str(file).unwrap();
        table["unwrap"].clone().try_into().unwrap()
    }

    #[test]
    fn a_tag_goes_and_what_it_wraps_stays() {
        let tags = chain(r#"unwrap = ["pasted_content"]"#);
        let pasted = "\n\n<pasted_content id=\"d7df\">\none\ntwo\n</pasted_content id=\"d7df\">\n";
        assert_eq!(tags.plain(pasted.into()), "one\ntwo");
        let not_one = "a <pasted_contents> tag is not one";
        assert_eq!(tags.plain(not_one.into()), not_one);
        assert_eq!(Chain::default().plain(pasted.into()), pasted, "a harness that lists none");
    }

    /// Steps apply in the file's order, the first to the text as received:
    /// here the outer wrapper first, then the one it held.
    #[test]
    fn a_chain_undoes_its_steps_in_order() {
        let both = chain(r#"unwrap = ["outer", "pasted_content"]"#);
        let text =
            "<outer>\n<pasted_content id=\"a\">\nwords\n</pasted_content id=\"a\">\n</outer>";
        assert_eq!(both.plain(text.into()), "words");
        assert_eq!(both.0, [Step::Tag("outer".into()), Step::Tag("pasted_content".into())]);
    }

    /// Each harness reads its own chain from its own file.
    #[test]
    fn each_harness_has_its_own_chain() {
        let claude = crate::harness::fixture::file("claude-code");
        let codex = crate::harness::fixture::file("codex");
        let of = |file: &serde_json::Value| -> Chain {
            serde_json::from_value(file["signal"]["unwrap"].clone()).unwrap_or_default()
        };
        let pasted = "\n\n<pasted_content id=\"a\">\nwords\n</pasted_content id=\"a\">\n";
        assert_eq!(of(&claude).plain(pasted.into()), "words");
        assert_eq!(of(&codex).plain(pasted.into()), pasted, "Codex lists none");
    }
}
