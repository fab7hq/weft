//! A harness file's `[servers]`: the MCP servers a project names, for a
//! harness that asks about each in its own terminal and, with no terminal,
//! starts them without asking. Weft reads what the person answered from the
//! harness's own settings, starts it without those they did not answer yet,
//! and says that they wait.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Servers {
    /// The file that names them, in a folder and in each one over it.
    pub file: String,
    /// What holds them in it, by their names.
    pub named: String,
    /// The settings with the answers, under its configuration home.
    pub settings: Vec<String>,
    /// The same, in the folder, its repository and the one that is a worktree of.
    pub project: Vec<String>,
    /// The setting that lists those the person said yes to.
    pub yes: String,
    /// The same for a no.
    pub no: String,
    /// The setting that is true after a yes to all, also to later ones.
    pub all: String,
    /// The words that start it without `{names}`, a JSON list.
    pub without: Vec<String>,
}

impl Servers {
    /// Those named in `files` that no `settings` answer.
    pub fn unanswered(&self, files: &[Value], settings: &[Value]) -> Vec<String> {
        if settings.iter().any(|s| s[&self.all] == true) {
            return Vec::new();
        }
        let says = |list: &Value, name: &str| {
            list.as_array().is_some_and(|names| names.iter().any(|n| n == name))
        };
        let answered = |name: &&String| {
            settings.iter().any(|s| says(&s[&self.yes], name) || says(&s[&self.no], name))
        };
        let named = files.iter().filter_map(|f| f[&self.named].as_object()).flat_map(|s| s.keys());
        let mut names: Vec<String> = named.filter(|n| !answered(n)).cloned().collect();
        names.sort();
        names.dedup();
        names
    }

    /// The words that start the harness without `names`.
    pub fn without(&self, names: &[String]) -> Vec<String> {
        if names.is_empty() {
            return Vec::new();
        }
        let names = Value::from(names).to_string();
        self.without.iter().map(|w| w.replace("{names}", &names)).collect()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::harness::{Harness, fixture::file};

    #[test]
    fn only_a_server_with_no_answer_waits() {
        let h = Harness::of("claude-code", &file("claude-code")).unwrap();
        let servers = h.servers.unwrap();
        let files = [json!({"mcpServers": {"a": {}, "b": {}}}), json!({"mcpServers": {"c": {}}})];
        let waits = |settings: &[serde_json::Value]| servers.unanswered(&files, settings).join(" ");
        assert_eq!(waits(&[]), "a b c");
        assert_eq!(waits(&[json!(null), json!({"enabledMcpjsonServers": ["a"]})]), "b c");
        assert_eq!(waits(&[json!({"disabledMcpjsonServers": ["a", "c"]})]), "b", "a no counts too");
        assert_eq!(waits(&[json!({"enableAllProjectMcpServers": true})]), "");
        assert!(servers.unanswered(&[json!(null)], &[]).is_empty(), "a file that does not read");
        assert!(servers.without(&[]).is_empty());
        let said = servers.without(&["a".into(), "q\"".into()]);
        assert_eq!(said[0], "--settings");
        let settings: serde_json::Value = serde_json::from_str(&said[1]).unwrap();
        assert_eq!(settings, json!({"disabledMcpjsonServers": ["a", "q\""]}));
    }

    #[test]
    fn a_harness_that_asks_the_same_with_and_without_a_terminal_declares_none() {
        for name in ["codex", "grok", "antigravity"] {
            assert_eq!(Harness::of(name, &file(name)).unwrap().servers, None, "{name}");
        }
    }
}
