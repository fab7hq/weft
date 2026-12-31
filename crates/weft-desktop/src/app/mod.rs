//! The desktop's state: the open projects as the daemon last said them,
//! what the person has open and selected, durable `~/.fab7/weft/state.json`,
//! and the element tree drawn from it.

mod acts;
mod eval;
mod keyboard;
mod notices;
#[cfg(test)]
pub(crate) mod seal_tests;
pub(crate) mod session;
pub(crate) mod speech;
#[cfg(test)]
mod speech_tests;
mod team;
#[cfg(test)]
pub(crate) mod tests;
// Named `tests.rs`, as every test file is, so it is read as tests.
#[cfg(test)]
mod accounts_tests;
#[cfg(test)]
mod cases_tests;
#[cfg(test)]
#[path = "files/tests.rs"]
mod files_tests;
#[cfg(test)]
mod history_tests;
#[cfg(test)]
mod keyboard_tests;
#[cfg(test)]
#[path = "progress/tests.rs"]
mod progress_tests;
#[cfg(test)]
pub(crate) mod session_tests;
#[cfg(test)]
#[path = "skip/tests.rs"]
mod skip_tests;
#[cfg(test)]
#[path = "waiting/tests.rs"]
mod waiting_tests;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use weft_core::conversation::Item;
use weft_core::export::NoteOn;
use weft_core::harness::Harnesses;
use weft_core::state::{SavedPaneTab, SavedTabGroup, WeftState, WindowBounds};
use weft_core::steps::Rule;
use weft_core::tree::{self, Facts};
use weft_core::words;

use crate::action::{Action, BarAct, Focus, Menu, PaneAct, TeamAct};
use crate::acts::{Act, On, Stands};
use crate::bottom_bar::{BottomBarProps, render_bottom_bar};
use crate::daemon::{Answered, Doing, PaneView, ProjectClient, Then};
use crate::dialogs::Dialogs;
pub use crate::dialogs::{BottomBarState, SealAsking, SealQuestions};
use crate::gpui::{Element, div, palette};
use crate::header::{HeaderProps, render_header};
use crate::panes_view::{DropTarget, PanesProps, drag_tab, render_panes_workspace};
pub use crate::places::ActiveSheet;
use crate::places::Places;
use crate::sheets::{MenuProps, SheetProps, render_menu_popover, render_sheet};
use crate::store::Apart;
use crate::text_field::{Shape, TextField};
use crate::tree_view::{Listed, TreeProps, TreeSelection, render_tree};
pub use crate::typing::FilePick;
use crate::typing::{SettingsUi, Typing};
use crate::waiting::Waits;

/// Load `WeftState` from `<home>/.fab7/weft/state.json` (falling back to
/// `<home>/.fab7/weft/projects.json` when `state.json` is absent).
pub fn load_state_from_home(home: &Path) -> WeftState {
    let weft_dir = home.join(".fab7").join("weft");
    let state_json = std::fs::read_to_string(weft_dir.join("state.json")).unwrap_or_default();
    let projects_json = std::fs::read_to_string(weft_dir.join("projects.json")).ok();
    weft_core::state::read_with_projects(&state_json, projects_json.as_deref())
}

/// Atomically persist `state` to `<home>/.fab7/weft/state.json`. The list of
/// what is open, `projects.json` beside it, is the daemon's to write: a
/// project is open while anyone or anything uses it, not only this window.
pub fn save_state_to_home(home: &Path, state: &WeftState) -> Result<()> {
    let weft_dir = home.join(".fab7").join("weft");
    std::fs::create_dir_all(&weft_dir)?;
    let state_path = weft_dir.join("state.json");
    let tmp_state = weft_dir.join("state.json.tmp");
    std::fs::write(&tmp_state, weft_core::state::write(state))?;
    std::fs::rename(&tmp_state, &state_path)?;
    Ok(())
}

/// Take a project off `projects.json` with no daemon to do it, so that the
/// next one does not open it again.
fn unlist(home: &Path, root: &Path) -> Result<()> {
    let path = home.join(".fab7/weft/projects.json");
    let Ok(text) = std::fs::read_to_string(&path) else { return Ok(()) };
    let mut open = weft_core::projects::read(&text);
    let before = open.len();
    open.retain(|p| weft_core::state::normalize_project_path(&p.path) != root);
    if open.len() == before {
        return Ok(());
    }
    let part = path.with_extension("json.tmp");
    std::fs::write(&part, weft_core::projects::write(&open))?;
    std::fs::rename(&part, &path)?;
    Ok(())
}

/// Something to tell the person through the system, while Weft is not where
/// they look: `tag` names the agent it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub tag: String,
    pub title: String,
}

/// The jobs of the machine, not of a project: Updates' and Remote's.
const MACHINE_JOBS: [&str; 2] = ["update", "remote"];
/// How often a shown conversation reads what its file added.
pub(crate) const FOLLOW_EVERY: std::time::Duration = std::time::Duration::from_secs(1);

/// The desktop app: what the machine says, where the person is, what they
/// asked and what is open over the page.
pub struct WeftDesktopApp {
    pub home: PathBuf,
    /// The window is drawn on the light sheet: so is a terminal it opens.
    pub light: bool,
    /// What the machine says, one copy of it.
    pub store: crate::store::Store,
    pub state: WeftState,
    pub selection: Option<TreeSelection>,
    /// Where the keyboard is, and what is being typed.
    pub typing: Typing,
    /// What Settings holds that is not saved yet.
    pub settings: SettingsUi,
    /// The one menu and the one dialog open.
    pub dialogs: Dialogs,
    /// Where the last right click was, in the window.
    pub pointer: (f32, f32),
    /// The project whose History stands in the tree's place.
    pub history_of: Option<PathBuf>,
    /// What each button asked the machine to do, and what came of it.
    pub acts: crate::acts::Acts,
    pub unfolded_steps: HashSet<(PathBuf, u32, usize)>,
    /// What the window holds of each agent that runs with no terminal.
    pub(crate) talks: HashMap<(PathBuf, u32), session::Talk>,
    /// The message being spoken.
    pub(crate) speech: speech::Speech,
    /// The files added to messages that the window has yet to make ready.
    pub to_make_ready: Vec<(u64, crate::added::Given)>,
    last_added: u64,
    /// Where the person is: the page shown, and what Back leads to.
    pub places: Places,
    /// The team whose agent was in front last.
    front_team: Option<(PathBuf, String)>,
    pub quit_requested: bool,
    /// The state changed since it was last written: the window writes it
    /// off the shared lock.
    unsaved: bool,
    /// The files open in the viewer, and what the windows are to do for them.
    pub files: crate::files::Files,
    /// What is to be told and has not been taken yet.
    notices: Vec<Notice>,
    /// What the team's screens hold besides the daemon's view of the team.
    pub team: crate::team_edit::TeamUi,
}

impl WeftDesktopApp {
    /// The desktop as `<home>/.fab7/weft/state.json` left it, each open
    /// project not connected yet: the window's own thread connects them.
    pub fn new(home: PathBuf, machine: impl Into<String>) -> Self {
        let mut state = load_state_from_home(&home);
        state.panes.groups.retain(|g| !g.tabs.is_empty());
        let mut app = Self {
            home,
            store: crate::store::Store { machine: machine.into(), ..Default::default() },
            state,
            selection: None,
            typing: Default::default(),
            settings: Default::default(),
            light: false,
            dialogs: Default::default(),
            pointer: (0.0, 0.0),
            history_of: None,
            acts: Default::default(),
            unfolded_steps: HashSet::new(),
            talks: HashMap::new(),
            speech: Default::default(),
            to_make_ready: Vec::new(),
            last_added: 0,
            places: Places::default(),
            front_team: None,
            quit_requested: false,
            unsaved: false,
            files: Default::default(),
            notices: Vec::new(),
            team: Default::default(),
        };
        for p in app.state.open_projects.clone() {
            app.add_project(&p);
        }
        app
    }

    /// A project the tree lists, not connected yet.
    fn add_project(&mut self, path: &Path) {
        let p = weft_core::state::normalize_project_path(path);
        if !self.store.clients.iter().any(|c| c.root == p) {
            self.store
                .clients
                .push(ProjectClient::disconnected(p.clone(), ProjectClient::name_of(&p)));
        }
    }

    /// The projects not connected to the daemon: the window's own thread
    /// connects each, never under the shared lock.
    pub fn disconnected(&self) -> Vec<(PathBuf, bool)> {
        self.store
            .clients
            .iter()
            .filter(|c| !c.is_connected())
            .map(|c| (c.root.clone(), c.lost.is_some()))
            .collect()
    }

    /// The daemon went and none came back: the person stopped it, or it
    /// ended. Say so, and go, as its agents went.
    pub fn session_ended(&mut self) {
        self.notices.push(Notice {
            tag: String::new(),
            title: words::word("desktop.notice.ended").to_string(),
        });
        self.quit_requested = true;
    }

    /// What Weft and the person's devices call this machine, as the daemon
    /// last said: the name set in Settings, else the system's own.
    pub fn machine_name(&self) -> String {
        let said = self.links().find_map(|c| c.config.as_ref()?["effective"]["name"].as_str());
        let hello = || self.links().find_map(|c| c.machine_name.as_deref());
        said.or_else(hello).unwrap_or(&self.store.machine).to_string()
    }

    /// The machine's turbo, as the daemon last said.
    pub fn turbo(&self) -> bool {
        self.links().find(|c| c.config.is_some()).is_some_and(|c| c.machine_turbo())
    }

    /// A machine switch that is on until turned off (`notify`), as
    /// the daemon last said.
    pub(crate) fn machine_setting(&self, key: &str) -> bool {
        self.links()
            .find_map(|c| c.config.as_ref())
            .is_none_or(|c| c["machine"][key].as_bool() != Some(false))
    }

    /// One of the machine's settings turned, through the first daemon that
    /// answers: it tells every project.
    pub(crate) fn turn(&mut self, key: &str, on: bool) {
        self.set_setting(&[key.to_string()], Some(serde_json::json!(on)));
    }

    /// A setting of the machine's set, or taken out. A line of what judges must not do (`ringframe.eval.deny.<n | +>`) is written as
    /// the list that holds it.
    pub(crate) fn set_setting(&mut self, key: &[String], value: Option<serde_json::Value>) {
        let (key, value) = self.as_written(key, value);
        if let Some(c) = self.machine_link_mut()
            && let Ok(id) = c.set_config(&key, value)
        {
            c.owed_for(id, Then::Refusal);
        }
    }

    /// A key into a list written as the whole list, as the daemon last said it.
    fn as_written(
        &self,
        key: &[String],
        value: Option<serde_json::Value>,
    ) -> (Vec<String>, Option<serde_json::Value>) {
        use serde_json::Value;
        let k: Vec<&str> = key.iter().map(String::as_str).collect();
        match k[..] {
            ["ringframe", "eval", "deny", which] => {
                let list_key: Vec<String> =
                    ["ringframe", "eval", "deny"].map(String::from).to_vec();
                // Nothing set here yet: the list that applies now, as RingFrame said it.
                let mut list =
                    self.setting_now(&list_key).as_array().cloned().unwrap_or_else(|| {
                        let then = crate::daemon::Then::Rules;
                        self.links()
                            .find_map(|c| c.read.get(&then))
                            .and_then(|r| r["judges"]["deny"].as_array().cloned())
                            .unwrap_or_default()
                    });
                match (which, value) {
                    ("+", Some(v)) => list.push(v),
                    (n, None) => {
                        if let Ok(i) = n.parse::<usize>()
                            && i < list.len()
                        {
                            list.remove(i);
                        }
                    }
                    _ => {}
                }
                // Emptied, the list denies nothing: it stays, as written.
                (list_key, Some(Value::Array(list)))
            }
            // One rule of a step: its text, whether it is on, or none of it.
            ["steps", step, "rules", at] => {
                let set = self.steps().into_iter().find(|s| s.step.id() == step);
                let mut rules = set.map(|s| s.rules).unwrap_or_default();
                let at = at.parse().unwrap_or(rules.len());
                match (value, rules.get_mut(at)) {
                    (Some(Value::Bool(on)), Some(rule)) => rule.on = on,
                    (Some(Value::String(text)), Some(rule)) => rule.text = text,
                    (Some(Value::String(text)), None) => rules.push(Rule { text, on: true }),
                    (None, Some(_)) => _ = rules.remove(at),
                    _ => {}
                }
                let list = ["steps", step, "rules"].map(String::from).to_vec();
                (list, serde_json::to_value(rules).ok())
            }
            _ => (key.to_vec(), value),
        }
    }

    /// The steps as the machine last said them.
    pub(crate) fn steps(&self) -> Vec<weft_core::steps::Set> {
        let config = self.links().find_map(|c| c.config.as_ref());
        config.map(weft_core::steps::of_config).unwrap_or_default()
    }

    /// What a setting's field starts with: the setting as written, or a
    /// RingFrame rule's field as RingFrame merged it (a list with commas).
    pub(crate) fn field_now(&self, key: &[String]) -> String {
        let k: Vec<&str> = key.iter().map(String::as_str).collect();
        let v = match k[..] {
            // The name starts as what the machine is called now.
            ["name"] => serde_json::json!(self.machine_name()),
            // What it looks for starts empty; a key is never shown.
            ["voice", "find" | "key"] => serde_json::Value::Null,
            ["voice", of] => {
                let service = self.links().find_map(|c| Some(&c.voice.as_ref()?.service));
                serde_json::json!(service.map(|s| if of == "address" {
                    &s.address
                } else {
                    &s.model
                }))
            }
            ["accounts", app, id] => {
                let row = self.setup_view().and_then(|v| v.row(app)?.account(id));
                serde_json::json!(row.map(|a| &a.name))
            }
            // The days as they apply now, set or not.
            _ if let Some(of) = crate::sheets::days_of(key) => self
                .links()
                .find_map(|c| c.config.as_ref()?["effective"][of].as_u64())
                .map_or(serde_json::Value::Null, |d| serde_json::json!(d.to_string())),
            ["steps", step, part, of] => {
                let set = self.steps().into_iter().find(|s| s.step.id() == step);
                let said = set.and_then(|s| match part {
                    "rules" => Some(s.rules.get(of.parse::<usize>().ok()?)?.text.clone()),
                    _ => Some(s.commands.get(of)?.command.clone()),
                });
                serde_json::json!(said)
            }
            _ => self.setting_now(key),
        };
        match v {
            serde_json::Value::String(s) => s,
            serde_json::Value::Array(items) => {
                items.iter().filter_map(|i| i.as_str()).collect::<Vec<_>>().join(", ")
            }
            _ => String::new(),
        }
    }

    /// The project whose History stands in the tree's place.
    pub(crate) fn history(&self) -> Option<&ProjectClient> {
        self.client(self.history_of.as_ref()?)
    }

    /// What History lists, read again for what moved.
    pub(super) fn read_past(&mut self) {
        let Some(root) = self.history_of.clone() else { return };
        if let Some(c) = self.client_mut(&root) {
            let _ = c.reread("past", "", Then::Past);
        }
    }

    /// The ended session shown: its project, the number it goes by, and its
    /// harness.
    fn past_shown(&self) -> Option<(&PathBuf, u32, String)> {
        let Some(ActiveSheet::SessionDetail { project, session }) = self.places.page() else {
            return None;
        };
        // One in no list, a team's step's, is named `harness/id`.
        let (key, harness) = match self.client(project)?.session(session) {
            Some(row) => (row.key(), row.harness.clone()),
            None => (session.clone(), session.split_once('/')?.0.to_string()),
        };
        Some((project, self.number_of(project, &Apart::Past(key))?, harness))
    }

    /// What was said in it.
    fn past_talk(&self) -> Option<crate::gpui::Element> {
        let (project, pane, harness) = self.past_shown()?;
        let c = self.client(project)?;
        let items = self.store.conversations.get(&(project.clone(), pane));
        let (files, unfolded) = (&self.files, &self.unfolded_steps);
        Some(crate::panes_view::past_talk(c, pane, items, &harness, files, unfolded))
    }

    /// The number a conversation that is no pane's own goes by, where a
    /// pane's would be: counted down, so that no pane has it.
    fn number_of(&self, root: &Path, whose: &Apart) -> Option<u32> {
        let at = self.store.apart.iter().position(|(r, a)| r == root && a == whose)?;
        Some(crate::files::APART - at as u32)
    }

    /// Whose conversation one of those numbers stands for.
    fn apart(&self, pane: u32) -> Option<&Apart> {
        let at = crate::files::APART.checked_sub(pane)? as usize;
        self.store.apart.get(at).map(|(_, whose)| whose)
    }

    /// Read a conversation that is no pane's own, its newest page.
    pub(super) fn read_apart(&mut self, root: &Path, whose: Apart) {
        if self.number_of(root, &whose).is_none() {
            self.store.apart.push((root.to_path_buf(), whose.clone()));
        }
        if let Some(pane) = self.number_of(root, &whose) {
            self.read_conversation(root, pane);
        }
    }

    /// The subagents whose conversations stand in place of their agents',
    /// while the agents still tell of them, each with its number.
    pub(super) fn sub_agents(&self) -> HashMap<(PathBuf, u32), (u32, String)> {
        let shown = self.store.sub_agents.iter().filter_map(|((root, pane), id)| {
            let s = self.client(root)?.agent(*pane)?;
            weft_core::side::child(s, id, 0)?;
            let number = self.number_of(root, &Apart::Child { pane: *pane, id: id.clone() })?;
            Some(((root.clone(), *pane), (number, id.clone())))
        });
        shown.collect()
    }

    /// Whether a subagent's conversation stands in place of the one in front.
    pub(super) fn sub_agent_in_front(&self) -> bool {
        self.active_tab().is_some_and(|t| self.sub_agents().contains_key(&(t.project, t.pane)))
    }

    /// What an open settings page asks of the daemon: what judges must not do,
    /// as RingFrame says it.
    pub(crate) fn want_settings(&mut self) {
        use crate::action::SettingsTab;
        if self.places.page() != Some(&ActiveSheet::Settings { tab: SettingsTab::Eval }) {
            return;
        }
        let Some(c) = self.machine_link_mut() else { return };
        let then = Then::Rules;
        if !c.read.contains_key(&then) && !c.refused.contains_key(&then) {
            let _ = c.read("rules", "machine", None, then);
        }
    }

    /// A setting of the machine's, as the daemon last said it; null when it
    /// says nothing.
    pub(crate) fn setting_now(&self, key: &[String]) -> serde_json::Value {
        let config = self.links().find_map(|c| c.config.as_ref());
        let mut v = config.map_or(&serde_json::Value::Null, |c| &c["machine"]);
        for k in key {
            v = &v[k.as_str()];
        }
        v.clone()
    }

    /// The Seal's words field, while its question shown takes words.
    pub fn seal_words_mut(&mut self) -> Option<&mut TextField> {
        self.seal_asking()
            .and_then(|a| a.answering.shown())
            .is_some_and(|q| q.answers().contains(&"words"))
            .then_some(&mut self.typing.seal_words)
    }

    /// The Seal's questions, while it asks them.
    pub fn seal_asking(&self) -> Option<&SealAsking> {
        match &self.dialogs.bar {
            BottomBarState::SealDisposition { questions: SealQuestions::Asking(a), .. } => Some(a),
            _ => None,
        }
    }

    /// The setting field, while one is being typed.
    pub fn setting_field_mut(&mut self) -> Option<&mut TextField> {
        self.settings.editing.is_some().then_some(&mut self.settings.field)
    }

    /// Put a connected project in place of the one it connects, and open a
    /// tab for each running agent no pane shows yet; a judge shows under its
    /// Eval.
    pub fn integrate_connected_client(&mut self, mut client: ProjectClient) {
        let p = weft_core::state::normalize_project_path(&client.root);
        client.root = p.clone();
        // Closed while it connected: it is not shown again.
        let Some(pos) = self.store.clients.iter().position(|c| c.root == p) else {
            client.detach();
            return;
        };
        self.store.not_opened.remove(&p);
        if self.store.to_prepare.remove(&p)
            && let Err(e) = client.prepare()
        {
            self.fail(e.to_string());
        }
        // What is installed is asked once no link knows it: a daemon already
        // running told it only to the projects open when it last looked.
        if self.setup_link().is_none() {
            let _ = client.setup("look", "", "", "");
        }
        let running: Vec<u32> =
            client.panes.iter().filter(|v| v.running && v.judge.is_none()).map(|v| v.id).collect();
        client.ask_after(&mut self.store.clients[pos]);
        self.store.clients[pos] = client;
        let here = |t: &SavedPaneTab| weft_core::state::normalize_project_path(&t.project) == p;
        // A hidden agent that has stopped is forgotten.
        self.state.panes.hidden.retain(|t| !here(t) || running.contains(&t.pane));
        // An agent already in some pane stays where it is: one agent in two
        // panes would be sized by both. One whose tab was closed stays hidden.
        for pane in running {
            let shown = self
                .state
                .panes
                .groups
                .iter()
                .any(|g| g.tabs.iter().any(|t| here(t) && t.pane == pane));
            let hidden = self.state.panes.hidden.iter().any(|t| here(t) && t.pane == pane);
            if !shown && !hidden {
                self.ensure_tab_in_active_pane(SavedPaneTab { project: p.clone(), pane });
            }
        }
        let _ = self.save_state();
    }

    /// Mark the state to be written to `<home>/.fab7/weft/state.json`.
    pub fn save_state(&mut self) -> Result<()> {
        self.unsaved = true;
        Ok(())
    }

    /// The state to write, and where, when it changed since: the caller
    /// writes it with [`save_state_to_home`], outside any lock.
    pub fn unsaved_state(&mut self) -> Option<(PathBuf, WeftState)> {
        std::mem::take(&mut self.unsaved).then(|| (self.home.clone(), self.state.clone()))
    }

    /// Whether Weft's own link is wanted: no project is listed, and none is
    /// made; and whether making it may start the daemon.
    pub fn wants_own_link(&self) -> Option<bool> {
        (self.store.clients.is_empty()
            && self.store.own_link.as_ref().is_none_or(|m| !m.is_connected()))
        .then_some(!self.store.own_link_made)
    }

    /// Weft's own link is made: what is installed is asked at once.
    pub fn integrate_own_link(&mut self, mut client: ProjectClient) {
        let _ = client.setup("look", "", "", "");
        if let Some(before) = &mut self.store.own_link {
            client.ask_after(before);
        }
        self.store.own_link = Some(client);
        self.store.own_link_made = true;
    }

    /// What is installed, as the daemon last said: through a project, or
    /// through Weft's own link when none is open.
    pub fn setup_view(&self) -> Option<&weft_core::onboarding::View> {
        self.setup_link()?.setup.as_ref()
    }

    /// The link whose setup view is the one shown: a project's, or Weft's own.
    fn setup_link(&self) -> Option<&ProjectClient> {
        self.store
            .clients
            .iter()
            .find(|c| c.setup.is_some())
            .or_else(|| self.store.own_link.as_ref().filter(|c| c.setup.is_some()))
    }

    /// Why a new agent of this harness is not offered, as a words key: what
    /// the setup view says of it, or that it is still being asked while the
    /// view has not come.
    pub fn not_ready(&self, harness: &str) -> Option<&'static str> {
        match self.setup_link() {
            Some(c) => c.not_ready(harness),
            None => Some("settings.apps.checking"),
        }
    }

    /// The one link a setup act goes through: what an app has is the
    /// machine's, and the daemon tells every project what it did. The link
    /// whose view is shown, else the first project connected, else Weft's own.
    pub(crate) fn setup_link_mut(&mut self) -> Option<&mut ProjectClient> {
        let shown = self.store.clients.iter().position(|c| c.is_connected() && c.setup.is_some());
        let first = self.store.clients.iter().position(ProjectClient::is_connected);
        match shown.or(first) {
            Some(i) => self.store.clients.get_mut(i),
            None => self.store.own_link.as_mut(),
        }
    }

    /// Take what every project's daemon link brought since; what the window
    /// redraws for it: all of it, or only the terminals that had output.
    pub fn pump(&mut self) -> crate::daemon::Redraw {
        // History's search reaches every earlier session through the daemon.
        for c in &mut self.store.clients {
            let here = self.history_of.as_ref() == Some(&c.root);
            c.search_earlier(if here { self.typing.search.text() } else { "" });
        }
        let (mut changed, mut moved) = (false, false);
        if let Some(m) = &mut self.store.own_link {
            changed |= m.pump().changed;
        }
        let mut answers = Vec::new();
        let mut terminals = Vec::new();
        for c in &mut self.store.clients {
            let p = c.pump();
            changed |= p.changed;
            moved |= p.moved;
            terminals.extend(p.output.into_iter().map(|pane| (c.root.clone(), pane)));
            answers.extend(p.answered.into_iter().map(|a| (c.root.clone(), a)));
        }
        for (root, a) in answers {
            self.take_answer(&root, a);
        }
        changed |= self.hear();
        // Closed, by this window or by another device.
        let closed: Vec<PathBuf> =
            self.store.clients.iter().filter(|c| c.closed).map(|c| c.root.clone()).collect();
        for root in closed {
            self.forget_project(&root);
            changed = true;
        }
        // A job of a work that failed, which no wait here shows: said there too.
        let failed: Vec<String> = self
            .store
            .clients
            .iter_mut()
            .chain(self.store.own_link.iter_mut())
            .flat_map(|c| std::mem::take(&mut c.jobs_failed))
            .collect();
        for why in failed {
            self.fail(why);
            changed = true;
        }
        // An agent's turn or record moved: what it said may have too, and
        // an Eval still being judged.
        if moved {
            self.notice_waiting();
            self.refresh_active_conversations();
            self.refresh_eval_view();
            self.read_past();
        }
        if changed {
            self.want_settings();
            self.offer_allow();
            self.offer_updates();
            self.drop_gone_tabs();
            self.settle_places();
            self.settle();
            self.note_running();
            self.coach_in_front();
            let remotes: u64 = self.store.clients.iter().map(|c| c.remotes).sum();
            if self.store.remote_asked.is_some_and(|was| was != remotes) {
                self.store.remote_asked = None;
            }
        }
        let now = std::time::Instant::now();
        self.settle_acts();
        self.follow_conversations(now);
        let ticked = self.tick(now);
        crate::daemon::Redraw { window: changed || ticked, terminals }
    }

    /// While something works, the window is drawn again each second, so
    /// the time it shows moves. Whether it is due now.
    fn tick(&mut self, now: std::time::Instant) -> bool {
        // A button that waits is drawn again once its bar is due, and once
        // the answer came.
        let busy = self.acts.working().any(|a| {
            now.saturating_duration_since(a.since) >= crate::waiting::BUSY_AFTER && self.works(a)
        });
        if std::mem::replace(&mut self.acts.busy_shown, busy) != busy {
            return true;
        }
        // A turn's line counts its seconds.
        let turns =
            self.store.clients.iter().flat_map(|c| &c.panes).any(|p| {
                p.session.as_ref().is_some_and(|s| s.turn == Some(true) && s.doing.is_some())
            });
        // An open side pane counts how long each thing runs.
        let beside = self.state.panes.groups.iter().filter(|g| g.side).any(|g| {
            let tab = g.tabs.get(g.active_tab.min(g.tabs.len().saturating_sub(1)));
            let agent = tab.and_then(|t| self.client(&t.project)?.agent(t.pane));
            agent.is_some_and(|s| !s.running.is_empty())
        });
        let working = turns
            || beside
            || self.working().is_some()
            || self.updating().is_some()
            || self.store.clients.iter().chain(&self.store.own_link).any(ProjectClient::jobs_run)
            || !self.store.running_since.is_empty()
            || self.store.remote_asked.is_some();
        if !working {
            self.acts.ticked_at = None;
            return false;
        }
        if self.acts.ticked_at.is_some_and(|at| now - at < std::time::Duration::from_secs(1)) {
            return false;
        }
        self.acts.ticked_at = Some(now);
        true
    }

    /// What the machine would not do, said in the bar until the person acts.
    /// An act that cannot be undone asks first: false once the person said
    /// yes and it goes on; else its confirmation opens, holding it.
    pub(crate) fn asks_first(
        &mut self,
        act: &str,
        about: &[(&str, &str)],
        yes: impl Into<crate::action::Action>,
    ) -> bool {
        if self.dialogs.confirmed {
            return false;
        }
        let asks = weft_core::asks_first::asks_first(act);
        let (question, what) = (asks.question(about), asks.what(about));
        let (act, yes) = (asks.yes().to_string(), Box::new(yes.into()));
        let (cost, stops) = (asks.cost, None);
        self.dialogs.bar = BottomBarState::Sure { question, what, act, cost, yes, stops };
        true
    }

    /// Closing a project asks first, with what stops.
    pub(crate) fn asks_to_close(&mut self, root: &Path) -> bool {
        let Some(client) = self.client(root) else { return false };
        let listed = self.tree_projects().into_iter().find(|p| p.root == root);
        let what = listed.and_then(|p| crate::closing::stops(client, &p.project));
        let act = if what.is_some() { "close_running_project" } else { "close_project" };
        let name = client.name.clone();
        let yes = crate::action::TreeAct::CloseProject(root.to_path_buf());
        let asked = self.asks_first(act, &[("project", &name)], yes);
        if let BottomBarState::Sure { stops, .. } = &mut self.dialogs.bar
            && asked
        {
            *stops = what;
        }
        asked
    }

    pub(crate) fn fail(&mut self, sentence: impl Into<String>) {
        self.acts.failed = Some(sentence.into());
    }

    /// Whether the bar shows the tree's acts, and so what failed: no dialog
    /// is in front.
    pub(crate) fn bar_is_free(&self) -> bool {
        matches!(self.dialogs.bar, BottomBarState::None)
            && self.store.clients.iter().all(|c| c.waiting.is_empty())
    }

    /// What Updates is doing while the daemon still owes its answer, and
    /// since when: the row it runs on (RingFrame, a harness whose program is
    /// checked), or `all`. Update all is RingFrame's while that is behind.
    pub(crate) fn updating(&self) -> Option<(String, std::time::Instant)> {
        // The machine says which update runs, wherever it was asked.
        let job = self.machine_job(|j| j.kind == "update");
        if let Some((p, target)) = job.and_then(|p| Some((p, p.job.on.harness.clone()?))) {
            return Some((target, p.since));
        }
        let (act, target, since) =
            self.store.clients.iter().chain(&self.store.own_link).flat_map(|c| c.owed()).find_map(
                |(then, since)| match then {
                    Then::Setup { act, target } if act != "look" => {
                        Some((act.clone(), target.clone(), since))
                    }
                    _ => None,
                },
            )?;
        if act != "all" {
            return Some((target, since));
        }
        let behind = self.setup_view().is_some_and(|v| v.configuration_behind);
        let first = if behind { "ringframe" } else { "all" };
        Some((first.to_string(), since))
    }

    /// A job of the machine's that runs, as any link was told it.
    pub(crate) fn machine_job(
        &self,
        pick: impl Fn(&weft_proto::Job) -> bool,
    ) -> Option<&crate::waiting::Progress> {
        self.store.clients.iter().chain(&self.store.own_link).find_map(|c| c.job(&pick))
    }

    /// The machine's jobs, running or failed, each once: Updates' and
    /// Remote's.
    pub(crate) fn machine_jobs(&self) -> Vec<&crate::waiting::Progress> {
        let mut seen = HashSet::new();
        self.store
            .clients
            .iter()
            .chain(&self.store.own_link)
            .flat_map(|c| &c.jobs)
            .filter(|p| MACHINE_JOBS.contains(&p.job.kind.as_str()))
            .filter(|p| seen.insert(p.job.id.clone()))
            .collect()
    }

    /// The person acted again on what failed of the machine's: its failure goes.
    pub(crate) fn forget_machine_failed(&mut self, pick: impl Fn(&weft_proto::Job) -> bool) {
        for c in self.store.clients.iter_mut().chain(self.store.own_link.iter_mut()) {
            c.forget_failed(&pick);
        }
    }

    /// Since when each harness's step has been running, as the daemon says.
    fn note_running(&mut self) {
        let running: Vec<String> = self
            .setup_view()
            .map(|v| {
                v.rows
                    .iter()
                    .filter(|r| matches!(r.state, weft_core::onboarding::State::Running(_)))
                    .map(|r| r.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let now = std::time::Instant::now();
        self.store.running_since.retain(|name, _| running.contains(name));
        for name in running {
            self.store.running_since.entry(name).or_insert(now);
        }
    }

    /// A work's title, by any of its Asks.
    pub(crate) fn work_title(&self, root: &Path, unit: &str) -> String {
        self.client(root)
            .and_then(|c| {
                let w = c.work.of_ask(unit)?;
                c.units.iter().find(|u| u.ask_id == w.root).map(|u| u.title.clone())
            })
            .unwrap_or_default()
    }

    /// What the bar says while the machine works on a yes: the newest of
    /// what is still to come.
    pub fn working(&self) -> Option<crate::waiting::Working> {
        use crate::waiting::Working;
        let mut all = Vec::new();
        for c in &self.store.clients {
            let mut shown = HashSet::new();
            for (id, then, since) in c.owed_calls() {
                // An Eval that opens is said on its session's own line.
                if matches!(then, Then::Working(w) if w.doing == Doing::Opening) {
                    continue;
                }
                let (said, about) = match then {
                    Then::Working(w) => (w.doing.said().to_string(), w.about.clone()),
                    Then::Started { harness, session: None } => {
                        (words::fill("wait.starting", &[("harness", harness)]), String::new())
                    }
                    Then::Started { harness, session: Some(_) } => {
                        (words::word("wait.resuming").to_string(), harness.clone())
                    }
                    Then::Sealed { about, .. } => {
                        (words::word("wait.sealing").to_string(), about.clone())
                    }
                    Then::Commits { .. } => {
                        (words::word("wait.preparing").to_string(), String::new())
                    }
                    _ => continue,
                };
                // Its job: the one its call began, else the one on its work.
                let progress = c
                    .job_of_call(id)
                    .or_else(|| {
                        let Then::Working(w) = then else { return None };
                        let (kind, root) = (w.doing.job()?, w.work.as_deref()?);
                        c.job(|j| j.kind == kind && j.on.work.as_deref() == Some(root))
                    })
                    .cloned();
                if let Some(p) = &progress {
                    shown.insert(p.job.id.clone());
                }
                all.push(Working { said, about, since, progress });
            }
            // A folder with no Git being made ready, however it was opened.
            if let Some(p) = c.preparing() {
                all.push(Working {
                    said: words::fill("prepare.title", &[("project", &c.name)]),
                    about: words::word("prepare.for").to_string(),
                    since: p.since,
                    progress: Some(p.clone()),
                });
            }
        }
        all.into_iter().max_by_key(|w| w.since)
    }

    /// Once a second, read what each shown conversation's file added, one
    /// read at a time for each: a message reaches the file after the agent
    /// moves, so a read on the move alone can miss it.
    pub fn follow_conversations(&mut self, now: std::time::Instant) {
        if self.store.followed_at.is_some_and(|at| now - at < FOLLOW_EVERY) {
            return;
        }
        self.store.followed_at = Some(now);
        for (root, pane) in self.shown_conversations() {
            let then = Then::Conversation { pane };
            let owed = self.client(&root).is_none_or(|c| c.owes(&then));
            // One never read is read as it is shown, and its file may come
            // later. A first read refused is asked again by the person.
            let refused = self.client(&root).is_some_and(|c| c.refused.contains_key(&then));
            if !owed && (self.store.conversations.contains_key(&(root.clone(), pane)) || !refused) {
                self.read_conversation(&root, pane);
            }
        }
    }

    /// A tab of a pane its project's daemon does not have, once it has said
    /// which it has, goes: a tab is an agent of its project.
    pub(crate) fn drop_gone_tabs(&mut self) {
        let gone = |t: &SavedPaneTab| {
            self.store
                .clients
                .iter()
                .any(|c| c.root == t.project && c.opened && c.view(t.pane).is_none())
        };
        let panes = &mut self.state.panes;
        let before: usize = panes.groups.iter().map(|g| g.tabs.len()).sum();
        crate::panes_view::keep_tabs(panes, |t| !gone(t));
        if panes.groups.iter().map(|g| g.tabs.len()).sum::<usize>() != before {
            let _ = self.save_state();
        }
        self.drop_gone_panes();
    }

    /// What is kept for an agent, its conversation and draft,
    /// goes with it: once its project's daemon has said it has no such pane,
    /// or the project is closed. So does where a send no longer staged goes.
    pub(crate) fn drop_gone_panes(&mut self) {
        let (clients, apart) = (&self.store.clients, &self.store.apart);
        let here = |(root, pane): &(PathBuf, u32)| {
            let of = crate::files::APART.checked_sub(*pane).and_then(|n| apart.get(n as usize));
            let held = |c: &ProjectClient| match of {
                // An ended session read in History has no pane: it stays while its project does.
                Some((_, Apart::Past(_))) => true,
                Some((_, Apart::Child { pane, id })) => {
                    let s = c.agent(*pane);
                    s.is_some_and(|s| weft_core::side::child(s, id, 0).is_some())
                }
                None => c.view(*pane).is_some(),
            };
            clients.iter().any(|c| &c.root == root && (!c.opened || held(c)))
        };
        self.store.sub_agents.retain(|k, _| here(k));
        self.store.conversations.retain(|k, _| here(k));
        self.store.conversation_cursors.retain(|k, _| here(k));
        self.typing.messages.retain(|k, _| here(k));
        self.talks.retain(|k, _| here(k));
    }

    /// No agent app is set up and one could be: Settings › Agent apps opens
    /// by itself, once, when nothing else is open.
    fn offer_updates(&mut self) {
        let wants = self.setup_view().is_some_and(|v| v.wants_setting_up());
        if wants && !self.dialogs.updates_offered && self.places.page().is_none() {
            self.dialogs.updates_offered = true;
            self.places.open(ActiveSheet::Settings { tab: crate::action::SettingsTab::Apps });
        }
    }

    /// `weft remote`'s view, from whichever project heard it.
    pub fn remote_view(&self) -> Option<&serde_json::Value> {
        self.links().find_map(|c| c.remote.as_ref())
    }

    /// A device asking to be allowed opens the bar by itself, over whatever
    /// it showed; when the request goes (answered here or elsewhere, or
    /// expired), the bar goes with it and what was there comes back.
    fn offer_allow(&mut self) {
        let asking = self.remote_view().map(|v| v["asking"].clone()).filter(|a| a.is_object());
        let wanted = asking.as_ref().and_then(|a| a["device"].as_str()).map(str::to_string);
        if wanted.is_none() {
            self.dialogs.allow_answered = None;
        }
        let wanted = wanted.filter(|d| self.dialogs.allow_answered.as_ref() != Some(d));
        let shown = match &self.dialogs.bar {
            BottomBarState::AllowDevice { device_id, .. } => Some(device_id.clone()),
            _ => None,
        };
        if shown == wanted {
            return;
        }
        let before = match shown {
            Some(_) => self.dialogs.before_allow.take(),
            None => Some(std::mem::replace(&mut self.dialogs.bar, BottomBarState::None)),
        };
        match (asking, wanted) {
            (Some(a), Some(device)) => {
                self.dialogs.before_allow = before;
                self.dialogs.bar = BottomBarState::AllowDevice {
                    device_id: device,
                    device_name: a["name"].as_str().unwrap_or_default().to_string(),
                    login: a["login"].as_str().map(str::to_string),
                };
            }
            _ => self.dialogs.bar = before.unwrap_or(BottomBarState::None),
        }
    }

    /// An act for `weft remote`, through the daemon: one machine, one daemon,
    /// so through one project's link.
    pub fn remote_act(&mut self, act: serde_json::Value) {
        let was = self.links().map(|c| c.remotes).sum();
        if let Some(c) = self.machine_link_mut()
            && c.remote_act(act).is_ok()
        {
            self.store.remote_asked = Some(was);
        }
    }

    /// What an answer was for, done now it has come. One that says nothing is
    /// known of an act is said over the page, by the act's name.
    fn take_answer(&mut self, root: &Path, a: Answered) {
        let lost = (a.answer.is_err() && a.code == "unknown_act_id")
            .then(|| self.acts.sent_as(a.act.as_deref()?).cloned())
            .flatten();
        self.answered(root, a);
        if let Some(act) = lost {
            self.acts.end(&act);
            self.acts.failed = None;
            self.acts.not_known = Some(act);
        }
    }

    fn answered(&mut self, root: &Path, a: Answered) {
        // A refusal is said in a few words, by its code.
        let said = words::refused(&a.code);
        // What opens by its answer opens only where it was asked: the person
        // who went elsewhere stays there.
        let from = a.act.as_deref().and_then(|id| self.acts.sent_as(id)).map(|a| a.from.clone());
        let here = from.is_none_or(|from| from == self.here());
        // No Eval starts until the person has seen what stops with projects'
        // own settings: Settings says it.
        if a.code == "settings_review" {
            if let Then::Working(w) = &a.then {
                self.eval_opened(root, w.work.as_deref(), None);
            }
            if here {
                self.places.push(ActiveSheet::Settings { tab: crate::action::SettingsTab::Eval });
                self.want_settings();
            } else {
                self.fail(said);
            }
            return;
        }
        match (a.then, a.answer) {
            (Then::Started { .. }, Ok(v)) => {
                if let Some(pane) = v["pane"].as_u64() {
                    let tab = SavedPaneTab { project: root.to_path_buf(), pane: pane as u32 };
                    match here {
                        true => self.ensure_tab_in_active_pane(tab),
                        false => self.add_tab_behind(tab),
                    }
                    let _ = self.save_state();
                }
            }
            (Then::Listening, answer) => {
                let given = answer.map(|v| v["listening"].as_u64().unwrap_or_default());
                self.listens(given.map_err(|_| a.code));
            }
            (Then::SignIn, answer) => {
                if let Some(c) = self.link_mut(root) {
                    c.signed_in();
                }
                if answer.is_err() {
                    self.fail(said);
                }
            }
            (Then::Weave { name, verb, pane }, answer) => {
                let act = a.act.as_deref();
                self.weave_answered(root, &name, verb, pane, answer, (&a.code, act, here))
            }
            // Undo opens on what it read: where the work started is picked.
            (Then::Commits { eval }, Ok(v)) => {
                let commits: Vec<weft_core::after_seal::Commit> =
                    serde_json::from_value(v["commits"].clone()).unwrap_or_default();
                let picked = commits.iter().position(|c| c.start).unwrap_or(commits.len());
                if picked < commits.len() {
                    let project = root.to_path_buf();
                    self.dialogs.bar = BottomBarState::Undo { project, eval, commits, picked };
                } else {
                    self.fail(words::word("wait.no_start"));
                }
            }
            (Then::Commits { .. }, Err(_)) => self.fail(said),
            // The Seal asks what its Eval left, one at a time; with none, or
            // none that could be read, it goes as it always has.
            (Then::Questions { eval }, answer) => {
                if let BottomBarState::SealDisposition { project, eval: e, questions, note, .. } =
                    &mut self.dialogs.bar
                    && project == root
                    && *e == eval
                    && *questions == SealQuestions::Reading
                {
                    let asked: Vec<weft_core::seal_questions::Question> = match answer {
                        Ok(v) => {
                            *note = NoteOn::read(&v["git"]).map(|on| (on, false));
                            serde_json::from_value(v["questions"].clone()).unwrap_or_default()
                        }
                        Err(_) => {
                            *questions = SealQuestions::Unread(said.into());
                            return;
                        }
                    };
                    *questions = if asked.is_empty() {
                        SealQuestions::Unasked
                    } else {
                        SealQuestions::Asking(Box::new(SealAsking {
                            answering: weft_core::seal_questions::Answering::new(asked),
                            shown: std::time::Instant::now(),
                        }))
                    };
                    self.show_seal_question();
                }
            }
            (Then::Conversation { pane }, Ok(v)) => {
                self.take_conversation(root, pane, false, &v["conversation"]);
                self.landed(root, pane);
            }
            (Then::Older { pane }, Ok(v)) => {
                self.take_conversation(root, pane, true, &v["conversation"]);
            }
            // A line written: what the open dialog would read, read again.
            (Then::SkipAdd { .. }, Ok(_)) => {
                if let BottomBarState::EvalAsk(ask) = &self.dialogs.bar
                    && ask.project == root
                {
                    let unit = ask.unit.clone();
                    self.read_for_eval(root, &unit);
                }
            }
            (Then::Review { unit }, answer) => self.read_for_eval_answered(root, &unit, answer),
            (Then::Working(w), answer) if w.doing == Doing::Opening => {
                let eval = answer.as_ref().ok().and_then(|v| v["eval"].as_str());
                self.eval_opened(root, w.work.as_deref(), eval);
                if answer.is_err() {
                    self.fail(said);
                }
            }
            (Then::Working(_), Err(_)) => self.fail(said),
            (Then::Said { pane, text, step, files }, Err(_)) => {
                self.back_in_field(root, pane, &text, step, files);
                self.fail(said);
            }
            (Then::Answered { pane }, Err(_)) => {
                self.answer_again(root, pane);
                self.fail(said);
            }
            (Then::Draft { pane }, Ok(v)) => {
                let step = v["step"].as_str().and_then(weft_core::steps::Step::of);
                let files = serde_json::from_value(v["files"].clone()).unwrap_or_default();
                let text = v["text"].as_str().unwrap_or_default();
                self.back_in_field(root, pane, text, step, files);
            }
            (Then::Draft { .. }, Err(_)) => self.fail(said),
            // The Seal stands whether or not its Git note was added.
            (Then::Sealed { eval, .. }, Ok(v)) => {
                self.acts.note_failed =
                    weft_core::export::note_failed(&v["note"]).map(|n| (eval, n));
            }
            // A refusal of an act, said in the bar until the person acts. A
            // read refused is said where it would be shown.
            (
                Then::Started { .. } | Then::Refusal | Then::Setup { .. } | Then::Sealed { .. },
                Err(_),
            ) => self.fail(said),
            _ => {}
        }
    }

    /// Read again the conversation of each pane showing one.
    pub fn refresh_active_conversations(&mut self) {
        for (proj, pane) in self.shown_conversations() {
            self.read_conversation(&proj, pane);
        }
    }

    /// The conversations shown: each pane's agent in front, and the subagent
    /// opened in its place.
    fn shown_conversations(&self) -> Vec<(PathBuf, u32)> {
        let groups = &self.state.panes.groups;
        let front = |g: &SavedTabGroup| {
            g.tabs.get(g.active_tab.min(g.tabs.len().saturating_sub(1))).cloned()
        };
        let subs = self.sub_agents();
        groups
            .iter()
            .filter_map(front)
            .filter(|t| self.client(&t.project).is_some_and(|c| c.agent(t.pane).is_some()))
            .map(|t| (t.project, t.pane))
            .flat_map(|key| {
                let sub = subs.get(&key).map(|(number, _)| (key.0.clone(), *number));
                std::iter::once(key).chain(sub)
            })
            .collect()
    }

    /// Read a pane's conversation: what was added since it was last read,
    /// or its newest page.
    pub(crate) fn read_conversation(&mut self, root: &Path, pane: u32) {
        let after =
            self.store.conversation_cursors.get(&(root.to_path_buf(), pane)).map(|c| c.1.clone());
        let whose = self.apart(pane).cloned();
        if let Some(client) = self.client_mut(root) {
            let _ = client.conversation(pane, whose, None, after);
        }
    }

    /// Read the page before a pane's conversation's first item, if there is one.
    pub(crate) fn read_older(&mut self, root: &Path, pane: u32) {
        let key = (root.to_path_buf(), pane);
        let Some(before) = self.store.conversation_cursors.get(&key).and_then(|c| c.0.clone())
        else {
            return;
        };
        let whose = self.apart(pane).cloned();
        if let Some(client) = self.client_mut(root) {
            let _ = client.conversation(pane, whose, Some(before), None);
        }
    }

    /// A conversation read: the newest page, an older page, or what the file
    /// added. A file replaced is read again from its newest page.
    fn take_conversation(&mut self, root: &Path, pane: u32, older: bool, c: &serde_json::Value) {
        let key = (root.to_path_buf(), pane);
        if c["reset"] == true {
            self.store.conversation_cursors.remove(&key);
            return self.read_conversation(root, pane);
        }
        let items: Vec<Item> = serde_json::from_value(c["items"].clone()).unwrap_or_default();
        let cursor = |k: &str| c[k].as_str().map(str::to_string);
        let held = self.store.conversations.entry(key.clone()).or_default();
        match self.store.conversation_cursors.get_mut(&key) {
            Some((before, _)) if older => {
                held.splice(0..0, items);
                *before = cursor("before");
            }
            Some((_, after)) => {
                // One that changed since it was read comes again.
                for item in items {
                    match held.iter_mut().rev().find(|h| h.id == item.id) {
                        Some(was) => *was = item,
                        None => held.push(item),
                    }
                }
                if let Some(next) = cursor("after") {
                    *after = next;
                }
            }
            None if !older => {
                *held = items;
                if let Some(after) = cursor("after") {
                    self.store.conversation_cursors.insert(key, (cursor("before"), after));
                }
            }
            None => {}
        }
    }

    /// Tell, once, of each agent that started waiting for the person and is
    /// not the one in front, in a project that tells.
    fn notice_waiting(&mut self) {
        let front = self.active_tab().map(|t| (t.project, t.pane));
        let mut now = HashSet::new();
        for c in &self.store.clients {
            let asking = |p: &&PaneView| p.judge.is_none() && weft_core::turns::is_asking(p.turn);
            for p in c.panes.iter().filter(asking) {
                let key = (c.root.clone(), p.id);
                if !self.store.waiting.contains(&key) && front.as_ref() != Some(&key) && c.notify {
                    self.notices.push(Notice {
                        tag: format!("{}#{}", c.root.display(), p.id),
                        title: words::fill(
                            "desktop.notice.waiting",
                            &[("harness", &p.harness), ("project", &c.name)],
                        ),
                    });
                }
                now.insert(key);
            }
        }
        self.store.waiting = now;
    }

    /// A project would not open: tell why, once while the reason stays the
    /// same.
    pub fn not_opened(&mut self, root: &Path, why: &str) {
        if self.store.not_opened.get(root).is_some_and(|(told, _)| told == why) {
            return;
        }
        self.store.not_opened.insert(root.to_path_buf(), (why.to_string(), Self::now()));
        let project = ProjectClient::name_of(root);
        self.notices.push(Notice {
            tag: root.display().to_string(),
            title: words::fill("desktop.notice.not_opened", &[("project", &project), ("why", why)]),
        });
    }

    /// What is to be told, taken once.
    pub fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }

    /// The person opened a notice: its agent in front.
    pub fn open_notice(&mut self, tag: &str) {
        let Some((root, pane)) = tag.rsplit_once('#') else { return };
        let Ok(pane) = pane.parse::<u32>() else { return };
        self.bring_to_front(PathBuf::from(root), pane);
    }

    /// `pane` of `root` in front: its tab where it is, else a new one.
    fn bring_to_front(&mut self, root: PathBuf, pane: u32) {
        let shown = self.state.panes.groups.iter().enumerate().find_map(|(g, group)| {
            group.tabs.iter().position(|t| t.project == root && t.pane == pane).map(|t| (g, t))
        });
        match shown {
            Some((g, t)) => {
                self.state.panes.groups[g].active_tab = t;
                self.state.panes.focused_group = g;
            }
            None => self.ensure_tab_in_active_pane(SavedPaneTab { project: root, pane }),
        }
        self.select_front();
        let _ = self.save_state();
    }

    /// Read the open Eval view again while it is being judged.
    fn refresh_eval_view(&mut self) {
        let Some(ActiveSheet::EvalView { project, eval, .. }) = self.places.page().cloned() else {
            return;
        };
        let then = Then::EvalView { eval: eval.clone() };
        if let Some(c) = self.client_mut(&project) {
            let closed = c.read.get(&then).and_then(|v| v["closed"].as_bool()).unwrap_or(false);
            if !closed {
                let _ = c.reread("eval", &eval, then);
            }
        }
    }

    /// Every daemon link, Weft's own last: what the machine's settings are
    /// read from, with or without a project open.
    pub(crate) fn links(&self) -> impl Iterator<Item = &ProjectClient> {
        self.store.clients.iter().chain(&self.store.own_link)
    }

    /// The link a machine's setting or read goes through: a connected
    /// project's, else Weft's own, which needs no project.
    pub(crate) fn machine_link_mut(&mut self) -> Option<&mut ProjectClient> {
        if self.store.clients.iter().any(ProjectClient::is_connected) {
            return self.store.clients.iter_mut().find(|c| c.is_connected());
        }
        self.store.own_link.as_mut().filter(|c| c.is_connected())
    }

    pub fn client(&self, root: &Path) -> Option<&ProjectClient> {
        self.store.clients.iter().find(|c| c.root == root)
    }

    pub fn client_mut(&mut self, root: &Path) -> Option<&mut ProjectClient> {
        self.store.clients.iter_mut().find(|c| c.root == root)
    }

    /// The harness files, as the daemon gave them.
    pub fn harnesses(&self) -> Harnesses {
        self.links()
            .find(|c| !c.harnesses.0.is_empty())
            .map(|c| c.harnesses.clone())
            .unwrap_or_default()
    }

    /// Every open project's rows, in the tree's order.
    pub fn tree_projects(&self) -> Vec<Listed> {
        let mut out = Vec::with_capacity(self.store.clients.len());
        for client in &self.store.clients {
            let pane_infos = client.pane_infos();
            let pane_turns = client.pane_turns();
            let facts = Facts {
                name: &client.name,
                panes: &pane_infos,
                agents: &pane_turns,
                sessions: &client.sessions,
                earlier: client.earlier,
                setup: client.needs,
            };
            let root = &client.root;
            let folded = self.state.folded_projects.contains(root);
            out.push(Listed {
                root: root.clone(),
                project: tree::project(&facts, folded),
                routes: client
                    .routing
                    .each()
                    .into_iter()
                    .map(|(a, h)| (a, h.to_string()))
                    .collect(),
            });
        }
        out
    }

    /// How many things the setup view says are behind, or one when only
    /// the daemon's update note says so.
    pub fn updates_available_count(&self) -> usize {
        match self.setup_view() {
            Some(view) => crate::sheets::behind(view),
            None => usize::from(self.links().any(|c| c.update.is_some())),
        }
    }

    /// Set window bounds and persist to `state.json`.
    pub fn set_window_bounds(&mut self, x: f32, y: f32, width: f32, height: f32) {
        self.state.settings.window_bounds = Some(WindowBounds { x, y, width, height });
        let _ = self.save_state();
    }

    /// Whether an agent has the window beside the list: no page is open over it.
    fn agent_in_front(&self) -> bool {
        self.places.page().is_none() && self.active_tab().is_some()
    }

    /// Whether the list may hide: beside an agent or a page. With neither,
    /// it is the page; Settings has the window to itself.
    fn list_hides(&self) -> bool {
        match self.places.page() {
            Some(ActiveSheet::Settings { .. }) => false,
            Some(_) => true,
            None => self.agent_in_front(),
        }
    }

    /// How wide the panes are together: the window's width, less the list
    /// beside them.
    fn panes_width(&self) -> f32 {
        let window = self.state.settings.window_bounds.map_or(1280.0, |b| b.width);
        let list = if self.state.settings.sidebar_open { 340.0 } else { 0.0 };
        window - list
    }

    /// The message field of the agent in front.
    pub fn message_field(&mut self) -> &mut TextField {
        let (project, pane) =
            self.active_tab().map_or_else(Default::default, |t| (t.project, t.pane));
        self.field_of(&project, pane)
    }

    /// The message field of one agent.
    fn field_of(&mut self, project: &Path, pane: u32) -> &mut TextField {
        let key = (project.to_path_buf(), pane);
        self.typing.messages.entry(key).or_insert_with(|| TextField::new(Shape::Area))
    }

    /// The message field changed: an `@` word that starts asks the daemon
    /// for the project's files again, and lists them from the first.
    pub fn message_changed(&mut self) {
        let Some(tab) = self.active_tab() else { return };
        if self.dialogs.menu == Some(Menu::Foot(crate::action::FootMenu::Ring)) {
            self.dialogs.menu = None;
        }
        let field = self.message_field();
        let at =
            weft_core::file_pick::mention_at(field.text(), field.cursor()).map(|(r, _)| r.start);
        if at != self.typing.file_pick.at {
            self.typing.file_pick = FilePick { at, ..FilePick::default() };
            if at.is_some()
                && let Some(c) = self.client_mut(&tab.project)
            {
                let _ = c.read("files", "", None, Then::Files);
            }
        }
    }

    /// The files the message field's `@` word lists, and the one picked:
    /// none while another field has the keyboard, or once Escape closed it.
    pub fn file_matches(&self) -> Option<(Vec<&str>, usize)> {
        if self.typing.focus != Focus::Message {
            return None;
        }
        let tab = self.active_tab()?;
        let field = self.typing.messages.get(&(tab.project.clone(), tab.pane))?;
        let (range, query) = weft_core::file_pick::mention_at(field.text(), field.cursor())?;
        if self.typing.file_pick.closed == Some(range.start) {
            return None;
        }
        let files = self.client(&tab.project)?.read.get(&Then::Files)?["files"].as_array()?;
        let files = files.iter().filter_map(serde_json::Value::as_str);
        let found = weft_core::file_pick::matches(files, query, weft_core::file_pick::SHOWN);
        let chosen = self.typing.file_pick.chosen.min(found.len().saturating_sub(1));
        (!found.is_empty()).then_some((found, chosen))
    }

    /// The `@` word at the caret, as `@path ` of the file picked.
    fn pick_file(&mut self, path: &str) {
        let field = self.message_field();
        let Some((range, _)) = weft_core::file_pick::mention_at(field.text(), field.cursor())
        else {
            return;
        };
        field.replace(Some(range), &format!("@{path} "), false);
        self.message_changed();
    }

    /// What the agent in front's message field holds.
    fn message_text(&self) -> &str {
        self.active_tab()
            .and_then(|t| self.typing.messages.get(&(t.project, t.pane)))
            .map_or("", TextField::text)
    }

    /// The tab in front of the focused pane group.
    pub(super) fn active_tab(&self) -> Option<SavedPaneTab> {
        let panes = &self.state.panes;
        let group =
            panes.groups.get(panes.focused_group.min(panes.groups.len().saturating_sub(1)))?;
        group.tabs.get(group.active_tab.min(group.tabs.len().saturating_sub(1))).cloned()
    }

    /// One pane's terminal, by the project it is in.
    pub fn pane_view(&self, project: &Path, pane: u32) -> Option<&PaneView> {
        self.links().find(|c| c.root == project)?.view(pane)
    }

    pub fn pane_view_mut(&mut self, project: &Path, pane: u32) -> Option<&mut PaneView> {
        self.link_mut(project)?.view_mut(pane)
    }

    fn link_mut(&mut self, project: &Path) -> Option<&mut ProjectClient> {
        self.store.clients.iter_mut().chain(&mut self.store.own_link).find(|c| c.root == project)
    }

    /// The app's own login that runs, and the link it runs through.
    pub(crate) fn signing_in(&self) -> Option<(&Path, &PaneView)> {
        self.links().find_map(|c| Some((c.root.as_path(), c.sign_in.as_ref()?)))
    }

    /// The terminal that takes the keyboard: a login that shows, else the tab
    /// in front, and none while a page covers it.
    fn terminal_in_front(&self) -> Option<(PathBuf, u32)> {
        if let Some((root, pane)) = self.signing_in() {
            return Some((root.to_path_buf(), pane.id));
        }
        self.active_tab().filter(|_| self.front_shows()).map(|t| (t.project, t.pane))
    }

    /// The terminal of the tab in front of the focused pane group.
    pub fn active_pane_view_mut(&mut self) -> Option<&mut PaneView> {
        let (project, pane) = self.terminal_in_front()?;
        self.pane_view_mut(&project, pane)
    }

    /// Give one pane the size its place on screen holds.
    pub fn resize_pane(&mut self, project: &Path, pane: u32, rows: u16, cols: u16) {
        if let Some(client) = self.link_mut(project) {
            let _ = client.resize(pane, rows, cols);
        }
    }

    /// Drag a tab and persist the resulting split layout.
    pub fn drag_pane_tab(&mut self, from_group: usize, from_tab: usize, target: DropTarget) {
        if let Err(why_key) = drag_tab(&mut self.state.panes, from_group, from_tab, target) {
            self.fail(words::word(why_key));
        } else {
            let _ = self.save_state();
        }
    }

    pub fn send_active_pane_input(&mut self, bytes: &[u8]) {
        let Some((project, pane)) = self.terminal_in_front() else { return };
        self.send_pane_input(&project, pane, bytes);
    }

    pub fn send_pane_input(&mut self, project: &Path, pane: u32, bytes: &[u8]) {
        if let Some(client) = self.link_mut(project) {
            let _ = client.input(pane, bytes);
        }
    }

    /// A tab of its own, not in front.
    fn add_tab_behind(&mut self, tab: SavedPaneTab) {
        let panes = &mut self.state.panes;
        let same = |t: &SavedPaneTab| t.project == tab.project && t.pane == tab.pane;
        if panes.groups.iter().any(|g| g.tabs.iter().any(same)) {
            return;
        }
        match panes.groups.get_mut(panes.focused_group) {
            Some(g) => g.tabs.push(tab),
            None => self.ensure_tab_in_active_pane(tab),
        }
    }

    pub fn ensure_tab_in_active_pane(&mut self, tab: SavedPaneTab) {
        self.state.panes.hidden.retain(|h| h.project != tab.project || h.pane != tab.pane);
        if self.state.panes.groups.is_empty() {
            self.state.panes.groups.push(SavedTabGroup { tabs: vec![tab], ..Default::default() });
            self.state.panes.focused_group = 0;
            return;
        }
        let idx = self.state.panes.focused_group.min(self.state.panes.groups.len() - 1);
        let group = &mut self.state.panes.groups[idx];
        if let Some(pos) =
            group.tabs.iter().position(|t| t.project == tab.project && t.pane == tab.pane)
        {
            group.active_tab = pos;
        } else {
            group.tabs.push(tab);
            group.active_tab = group.tabs.len() - 1;
        }
    }

    /// What the tree's TEAMS show as open: a team, or New team in a
    /// project.
    fn tree_team(&self) -> crate::tree_view::TeamShown<'_> {
        let page = self.places.page();
        if let Some((project, weave)) = page.and_then(ActiveSheet::team) {
            return crate::tree_view::TeamShown { project: Some(project), weave: Some(weave) };
        }
        match page {
            Some(ActiveSheet::MakeTeam { project, change }) => {
                crate::tree_view::TeamShown { project: Some(project), weave: change.as_deref() }
            }
            _ => Default::default(),
        }
    }

    /// Render the complete `weft-desktop` GPUI element tree.
    pub fn render(&self) -> Element {
        let mut window = self.drawn();
        self.bind_acting(&mut window, std::time::Instant::now());
        if let Some(act) =
            self.typing.marked.as_ref().filter(|_| self.typing.focus == Focus::Button)
        {
            keyboard::mark(&mut window, act);
        }
        window
    }

    /// Not connected yet, or lost and tried again.
    fn is_awaited(&self, c: &ProjectClient) -> bool {
        !c.is_connected() && (c.lost.is_some() || !self.store.not_opened.contains_key(&c.root))
    }

    fn drawn(&self) -> Element {
        let projects = self.tree_projects();
        let harnesses = self.harnesses();
        let notices = self.notices_of(&projects);
        let updates_available = self.updates_available_count();

        let machine = self.machine_name();
        let header = render_header(&HeaderProps {
            machine: machine.clone(),
            sidebar_open: self.state.settings.sidebar_open,
            notices: notices.len(),
            asks: notices.iter().any(|n| n.state == weft_core::notice::State::Asks),
            notices_open: self.dialogs.menu == Some(Menu::Notices),
            // One that could not be opened is in the bell, with why.
            link: self.store.clients.iter().find(|c| self.is_awaited(c)).map(|c| {
                let key = match c.lost {
                    Some(_) => "web.link.reconnecting",
                    None => "web.link.connecting",
                };
                words::word(key)
            }),
            menu_open: self.dialogs.menu == Some(Menu::Window),
            agent: self.list_hides(),
            settings: matches!(self.places.page(), Some(ActiveSheet::Settings { .. })),
        });

        let mut body = div()
            .layer("body")
            .self_stretch()
            .flex_1()
            .flex_row()
            .items_center()
            .style("position", "relative");
        // Under everything: a click nothing else takes closes the popovers, and
        // each popover, a pane's layout menu among them, is drawn over it.
        let popover = !matches!(self.dialogs.menu, None | Some(Menu::Reader(_) | Menu::Choice(_)));
        if popover {
            body = body.child(
                div()
                    .layer("popover backdrop")
                    .on_click(crate::action::WindowAct::ClosePopovers)
                    .style("position", "absolute")
                    .style("inset", "0"),
            );
        }

        // The Seal's questions and its review take the window's body.
        let sealed = match &self.dialogs.bar {
            BottomBarState::SealDisposition { project, eval, .. } => {
                Some(self.sealed(project, eval))
            }
            _ => None,
        };
        let seal = match &self.dialogs.bar {
            BottomBarState::SealDisposition {
                project,
                eval,
                selected,
                reason,
                questions: SealQuestions::Asking(asking),
                note,
            } => Some(crate::seal_dialog::render(&crate::seal_dialog::SealProps {
                of: &sealed.clone().unwrap_or_default(),
                note: note.as_ref(),
                project,
                eval,
                picked: (selected, reason.as_deref()),
                asking,
                words: self.typing.seal_words.text(),
                words_open: self.typing.focus == Focus::SealWords
                    || !self.typing.seal_words.text().trim().is_empty(),
            })),
            _ => None,
        };

        let settings = matches!(self.places.page(), Some(ActiveSheet::Settings { .. }));
        let list = self.state.settings.sidebar_open || !self.list_hides();
        if list && !projects.is_empty() && seal.is_none() && !settings {
            // A sheet over the panes is what is shown, not the tab behind it.
            let front = self.active_tab().filter(|_| self.places.page().is_none());
            body = body.child(match self.history() {
                Some(client) => crate::history::render(&crate::history::HistoryProps {
                    client,
                    query: self.typing.search.text(),
                    searching: self.typing.focus == Focus::Search,
                    shown: self.places.page(),
                }),
                None => render_tree(&TreeProps {
                    projects: &projects,
                    selection: self.selection.as_ref(),
                    search_query: self.typing.search.text(),
                    searching: self.typing.focus == Focus::Search,
                    harnesses: &harnesses,
                    turbo: self.turbo(),
                    clients: &self.store.clients,
                    project_menu: match &self.dialogs.menu {
                        Some(Menu::Project(p)) => Some(p),
                        _ => None,
                    },
                    team: self.tree_team(),
                    front: front.as_ref().map(|t| (t.project.as_path(), t.pane)),
                }),
            });
        }

        let not_ready = |h: &str| self.not_ready(h);
        let making = self.making_panes();
        let sub_agents = self.sub_agents();
        let panes = PanesProps {
            panes: &self.state.panes,
            clients: &self.store.clients,
            layout_menu_pane: match self.dialogs.menu {
                Some(Menu::Layout(g)) => Some(g),
                _ => None,
            },
            terminal_waits: match self.dialogs.menu {
                Some(Menu::TerminalWaits(g)) => Some(g),
                _ => None,
            },
            conversations: &self.store.conversations,
            unfolded_steps: &self.unfolded_steps,
            talks: &self.talks,
            sub_agents: &sub_agents,
            focus: self.typing.focus,
            foot: self.places.page().is_none().then(|| self.foot()).flatten(),
            files: &self.files,
            making: &making,
            width: self.panes_width(),
            covered: popover && !matches!(self.dialogs.menu, Some(Menu::Foot(_))),
        };
        let coach = self.coach_shown().map(|_| words::word("team.coach_name"));
        let eval_head = match self.places.page() {
            Some(ActiveSheet::EvalView { project, eval, .. }) => self.eval_head(project, eval),
            _ => None,
        };
        let back = self.back_name();
        let sheet = self.places.page().map(|sheet| {
            render_sheet(&SheetProps {
                sheet,
                projects: &projects,
                clients: &self.store.clients,
                own_link: self.store.own_link.as_ref(),
                setup: self.setup_view(),
                not_ready: &not_ready,
                harnesses: &harnesses,
                bottom_bar: &self.dialogs.bar,
                remote_pick: self.settings.remote_pick.as_deref(),
                back: back.as_deref(),
                choice: match &self.dialogs.menu {
                    Some(Menu::Choice(key)) => Some(key),
                    _ => None,
                },
                setting_editing: self.settings.editing.as_ref(),
                setting_text: self.settings.field.text(),
                step: self.settings.step,
                step_app: self.settings.step_app.as_deref(),
                keep_custom: self.settings.keep_custom.as_ref(),
                each_reader: self.settings.each_reader,
                machine: &machine,
                appearance: self.state.settings.appearance,
                updating: self.updating(),
                running_since: &self.store.running_since,
                remote_asked: self.store.remote_asked.is_some(),
                machine_jobs: self.machine_jobs(),
                signing_in: self.signing_in(),
                signs_in: self.links().find(|c| c.sign_in.is_some()).map(|c| &c.signs_in),
                team: &self.team,
                eval_head: eval_head.as_ref(),
                note_failed: self.acts.note_failed.as_ref(),
                foot: self.front_shows().then(|| self.foot()).flatten(),
                talk: match coach {
                    Some(name) => crate::panes_view::talk_in_front(&panes, name),
                    None => self.past_talk(),
                },
                files: &self.files,
                file_under: self.past_shown().map_or(crate::files::SHEET, |(_, n, _)| n),
                covered: panes.covered,
            })
        });
        let main = match (seal, sheet) {
            (Some(seal), _) => seal,
            (None, Some(sheet)) => sheet,
            (None, None) => {
                let workspace = render_panes_workspace(&panes);
                match &back {
                    Some(name) => crate::gpui::div()
                        .flex_1()
                        .self_stretch()
                        .flex_col()
                        .child(crate::sheets::back_line(
                            "pane back",
                            name,
                            crate::action::SheetAct::Back,
                        ))
                        .child(workspace),
                    None => workspace,
                }
            }
        };
        body = body.child(match &self.acts.not_known {
            Some(act) => {
                let note = crate::ui::note_over(
                    "not known",
                    crate::gpui::span("?"),
                    &match &act.name {
                        Some(name) => words::fill("act.not_known", &[("act", name)]),
                        None => words::refused("unknown_act_id").to_string(),
                    },
                    words::word("act.not_known_what"),
                    crate::action::SheetAct::NotKnownSeen,
                );
                div()
                    .flex_1()
                    .self_stretch()
                    .style("min-width", "0")
                    .flex_col()
                    .children([note, main])
            }
            None => main,
        });

        if self.dialogs.menu == Some(Menu::Notices) {
            // What is under the list is dim while it is open.
            let dim = div().style("position", "absolute").style("inset", "0").bg(palette::SCRIM);
            body = body.child(dim.layer("notifications dim"));
            body = body.child(crate::notices::render(&notices));
        }
        if self.dialogs.menu == Some(Menu::Window) {
            body = body.child(render_menu_popover(&MenuProps {
                turbo: self.turbo(),
                start_at_login: self.links().any(|c| c.start_at_login),
                remote: self.links().find_map(|c| c.remote.as_ref()),
                heard: self.links().any(|c| c.is_connected()),
                updates: updates_available,
            }));
        }

        let working = self.working();
        // A tab's right-click menu, at the pointer, over everything.
        let tab_menu = self.dialogs.menu.as_ref().and_then(|m| {
            let Menu::Tab(m) = m else { return None };
            let tabs = &self.state.panes.groups.get(m.group)?.tabs;
            let tab = tabs.get(m.tab)?;
            let client = self.client(&tab.project)?;
            Some(crate::panes_view::render_tab_menu(m, tabs.len(), client, tab.pane))
        });
        div()
            .layer("window")
            .style("width", "100%")
            .style("height", "100%")
            .style("position", "relative")
            .style("overflow", "hidden")
            .style("font-family", "Sora")
            .color(palette::TEXT)
            .flex_col()
            .items_start()
            .bg(palette::CANVAS)
            .child(header)
            .child(body)
            .child(render_bottom_bar(&BottomBarProps {
                machine: &machine,
                state: &self.dialogs.bar,
                clients: &self.store.clients,
                working: working.as_ref(),
                failed: self.acts.failed.as_deref(),
                eval: self.eval_dialog(),
                sealed: sealed.as_ref(),
            }))
            .children(tab_menu)
    }
}

impl WeftDesktopApp {
    /// Every act still to be answered, by its link.
    pub(super) fn owed_acts(&self) -> HashSet<(PathBuf, String)> {
        self.links().flat_map(|c| c.owed_acts().map(|a| (c.root.clone(), a.clone()))).collect()
    }

    /// Whether an act goes on: one of its calls is owed, or a job one of them
    /// began still runs.
    fn works(&self, act: &Act) -> bool {
        let on = |root: &PathBuf, id: &str| {
            self.links().filter(|c| c.root == *root).any(|c| c.works(id))
        };
        act.ids.iter().any(|(root, id)| on(root, id))
    }

    /// Acts whose work is over are at rest.
    pub(super) fn settle_acts(&mut self) {
        let mut acts = std::mem::take(&mut self.acts);
        acts.settle(|a| self.works(a));
        self.acts = acts;
    }

    /// What an action is on, as the window stands.
    pub(super) fn acts_on(&self, action: &Action) -> On {
        let agent = || self.front().map(|(project, pane)| On::Agent(project, pane));
        match action {
            Action::Team(TeamAct::Save { .. } | TeamAct::Test { .. }) => None,
            Action::Team(_) => self.team_open().map(|(project, name)| On::Team(project, name)),
            Action::Pane(PaneAct::SendMessage) => agent(),
            Action::Pane(PaneAct::Session {
                project,
                pane,
                act: crate::action::SessionAct::Proceed,
            }) => self
                .talks
                .get(&(project.clone(), *pane))
                .and_then(|t| t.answering.as_ref())
                .map(|a| On::Asked(project.clone(), *pane, a.need)),
            Action::Sheet(crate::action::SheetAct::RemoteUse) => {
                self.tunnel_picked().map(On::Tunnel)
            }
            Action::Bar(BarAct::EvalProceed | BarAct::Undo) => match &self.dialogs.bar {
                BottomBarState::EvalAsk(a) => Some(On::Work(a.project.clone(), a.unit.clone())),
                BottomBarState::Undo { project, eval, .. } => {
                    Some(On::Work(project.clone(), eval.clone()))
                }
                _ => None,
            },
            _ => None,
        }
        .unwrap_or(On::Named)
    }

    /// How a button's act stands: working, or what was said of its end.
    fn waits(&self, action: &Action) -> Waits {
        match self.acts.of(action, &self.acts_on(action)) {
            Some(a) if a.stands == Stands::Works && self.works(a) => Waits::Since(a.since),
            Some(Act { stands: Stands::Refused(why), .. }) => Waits::Refused(why.clone()),
            _ => Waits::No,
        }
    }

    /// Each button whose act still works waits: unchanged for a moment,
    /// then a bar under its word, and never a second press. A refusal is said
    /// beside it.
    fn bind_acting(&self, el: &mut Element, now: std::time::Instant) {
        let waits = el.action.as_ref().map_or(Waits::No, |act| self.waits(act));
        if waits != Waits::No {
            let colour = el
                .styles
                .iter()
                .rev()
                .find(|(k, _)| k == "color")
                .map_or(crate::gpui::palette::BLUE_BORDER.to_string(), |(_, v)| v.clone());
            *el = crate::waiting::waiting_button(
                std::mem::replace(el, crate::gpui::div()),
                &waits,
                &colour,
                now,
            );
            return;
        }
        for child in &mut el.children {
            self.bind_acting(child, now);
        }
    }
}
