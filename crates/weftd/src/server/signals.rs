//! What the daemon hears from the harnesses: which prompts and streams it has
//! already taken in.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct Heard {
    /// The prompts RingFrame keeps, one queue per project.
    pub forwarders: crate::forward::Forwarders,
    /// The file lines already forwarded as a prompt, by harness and session.
    pub forwarded: HashSet<String>,
    /// The harnesses whose own stream is open.
    pub streams: HashSet<String>,
    /// The sessions, by harness, whose turn an open stream has spoken of: a
    /// hook no longer moves it.
    pub streamed: HashSet<(String, String)>,
    /// The project each session not started here was first heard in.
    pub homes: HashMap<(String, String), PathBuf>,
}
