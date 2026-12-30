//! What the machine says, one copy of it for every page. Opening a project
//! gives the whole picture, events change it, and a new connection replaces it.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::daemon::ProjectClient;
use weft_core::conversation::Item;

#[derive(Default)]
pub struct Store {
    /// What the machine is called until the daemon says.
    pub machine: String,
    /// What each project's daemon says, one copy.
    pub clients: Vec<ProjectClient>,
    /// Weft's own link to the daemon, made while no project is listed:
    /// what is installed is the machine's, and Updates shows it.
    pub own_link: Option<ProjectClient>,
    /// The link was made once: a daemon that went is not started again.
    pub own_link_made: bool,
    /// Each agent's conversation, as far as it is read.
    pub conversations: HashMap<(PathBuf, u32), Vec<Item>>,
    /// Where each conversation held ends: the page before its first item,
    /// when there is one, and what the file adds after its last.
    pub conversation_cursors: HashMap<(PathBuf, u32), (Option<String>, String)>,
    /// When the shown conversations were last read for what their files added.
    pub followed_at: Option<std::time::Instant>,
    /// The ended sessions read, each as its project and its row's key.
    pub past_read: Vec<(PathBuf, String)>,
    /// Why each project last failed to open, as told, and since when.
    pub not_opened: HashMap<PathBuf, (String, i64)>,
    /// Folders the person just picked: once connected, made ready if they
    /// have no Git.
    pub to_prepare: std::collections::HashSet<PathBuf>,
    /// Since when each harness's setup step has been running.
    pub running_since: HashMap<String, std::time::Instant>,
    /// An act for `weft remote` asked, and how many times it had said where
    /// it is then: until it says again, the sheet says it is asked.
    pub remote_asked: Option<u64>,
    /// The agents waiting for the person, as last seen, so each is told once.
    pub waiting: HashSet<(PathBuf, u32)>,
}
