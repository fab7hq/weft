//! A harness file's `[headless]`: how the harness runs a session with no
//! terminal, and the protocol it then speaks on its standard input and output.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Headless {
    pub speaks: Speaks,
    /// The words after the program.
    pub command: Vec<String>,
    /// The words before a recorded session's id, for a harness that goes on
    /// with one by its command line. Without them the protocol asks for it.
    #[serde(default)]
    pub resume: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Speaks {
    /// Claude Code's `stream-json`.
    StreamJson,
    /// Codex's app server.
    AppServer,
    /// The Agent Client Protocol.
    Acp,
}

impl Headless {
    pub fn of(v: &Value) -> Option<Self> {
        serde_json::from_value(v.clone()).ok()
    }

    /// The words after the program for a session, a new one or `resume`.
    pub fn argv(&self, resume: Option<&str>) -> Vec<String> {
        let mut words = self.command.clone();
        if let Some(id) = resume.filter(|_| !self.resume.is_empty()) {
            words.extend(self.resume.iter().cloned());
            words.push(id.into());
        }
        words
    }
}
