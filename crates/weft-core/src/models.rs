//! What each agent app on this machine can run on, as the app itself last
//! said: its models, and each one's efforts. The daemon asks in the
//! background and keeps the answers; every client is given them with the
//! machine's settings.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::session::Named;

/// By the harness's name.
pub type Models = BTreeMap<String, Offers>;

/// One app's models, and what a new session of it starts on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Offers {
    pub model: String,
    pub effort: Option<String>,
    pub models: Vec<Model>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    /// None: it has no effort to set.
    pub efforts: Vec<Named>,
}

/// One app's last answer, as the daemon keeps it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Said {
    /// The app's version then, and when it was, in milliseconds.
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub at: i64,
    #[serde(flatten)]
    pub offers: Offers,
}

impl Offers {
    /// One app's, from the settings the daemon gave.
    pub fn of(config: &serde_json::Value, harness: &str) -> Option<Self> {
        serde_json::from_value(config["models"].get(harness)?.clone()).ok()
    }

    /// The effort a reader or a session has on `model`, none set for it:
    /// known only for the model the app starts on.
    pub fn effort_on(&self, model: &str) -> Option<&Named> {
        let effort = self.effort.as_ref().filter(|_| model == self.model)?;
        self.efforts(model)?.iter().find(|e| e.id == *effort)
    }

    pub fn named(&self) -> Vec<Named> {
        self.models.iter().map(|m| Named { id: m.id.clone(), name: m.name.clone() }).collect()
    }

    /// The efforts of a model; None for one the app did not list.
    pub fn efforts(&self, model: &str) -> Option<&[Named]> {
        self.models.iter().find(|m| m.id == model).map(|m| &m.efforts[..])
    }
}
