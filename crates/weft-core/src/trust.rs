//! A harness file's `[trust]`: where the harness records the folders its
//! person trusts, and which folders one yes covers. Weft keeps no trust of its
//! own. It reads that record before it starts an agent with no terminal, since
//! a harness started that way does not ask.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trust {
    /// The record, under the harness's configuration home; its ending says
    /// whether it is TOML or JSON.
    pub file: String,
    /// The same, when the configuration home is the default one and the
    /// record is then somewhere else.
    #[serde(default)]
    pub default_file: Option<String>,
    /// Where the folders are in it (dotted): a table by folder, or a list.
    pub folders: String,
    /// What a folder's entry in the table holds when the answer was yes.
    #[serde(default)]
    pub yes: Map<String, Value>,
    pub covers: Covers,
    /// The harness asks in a repository only.
    #[serde(default)]
    pub repositories_only: bool,
    /// The setting that turns its question off.
    #[serde(default)]
    pub off: Option<Off>,
}

/// What a trusted folder covers beside itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Covers {
    /// Nothing.
    Folder,
    /// Its repository, when it is one's root, and that one's worktrees.
    Repository,
    /// The same, and every folder inside it that is in no other repository.
    Inside,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Off {
    pub file: String,
    pub key: String,
    pub is: Value,
}

/// A folder an agent is to start in, every path with its links resolved.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    pub folder: PathBuf,
    /// The root of the repository it is in.
    pub repository: Option<PathBuf>,
    /// The root of the repository that one is a worktree of.
    pub main: Option<PathBuf>,
}

impl Trust {
    pub fn of(v: &Value) -> Option<Self> {
        serde_json::from_value(v.clone()).ok()
    }

    /// Whether the harness would ask before it works in `place`, by its
    /// `record`. A record that is missing or does not read holds no yes.
    pub fn asks(&self, place: &Place, record: &Value) -> bool {
        if self.repositories_only && place.repository.is_none() {
            return false;
        }
        !self.covering(place).iter().any(|folder| self.holds(record, folder))
    }

    /// Every folder whose yes covers `place`.
    fn covering<'a>(&self, place: &'a Place) -> Vec<&'a Path> {
        let roots = place.repository.iter().chain(&place.main).map(PathBuf::as_path);
        let own = place.folder.as_path();
        match self.covers {
            Covers::Folder => vec![own],
            Covers::Repository => std::iter::once(own).chain(roots).collect(),
            Covers::Inside => {
                let within = |p: &&Path| place.repository.as_ref().is_none_or(|r| p.starts_with(r));
                own.ancestors().take_while(within).chain(roots).collect()
            }
        }
    }

    fn holds(&self, record: &Value, folder: &Path) -> bool {
        let Some(folder) = folder.to_str() else { return false };
        match at(record, &self.folders) {
            Value::Array(list) => list.iter().any(|f| f == folder),
            Value::Object(table) => table
                .get(folder)
                .is_some_and(|entry| self.yes.iter().all(|(k, v)| entry.get(k) == Some(v))),
            _ => false,
        }
    }
}

impl Off {
    /// Whether the settings in `file` turn the question off.
    pub fn says(&self, settings: &Value) -> bool {
        *at(settings, &self.key) == self.is
    }
}

fn at<'a>(v: &'a Value, dotted: &str) -> &'a Value {
    dotted.split('.').fold(v, |v, name| &v[name])
}
