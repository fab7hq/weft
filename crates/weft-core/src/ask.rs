//! What the person gave a Seal, beside its decision.

use serde::{Deserialize, Serialize};

/// A Seal's reason and answers. A part left out was not given.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The answers to its Eval's questions, as the person gave them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answers: Option<Vec<SealAnswer>>,
}

/// One answer to one of an Eval's questions: `wanted`, `not_wanted`,
/// `now`, `later`, `drop`, `words` (with the words) or `not_sure`, and how
/// long the person spent on it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealAnswer {
    pub question: String,
    pub answer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
}
