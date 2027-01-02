//! The desktop's state: the open projects as the daemon last said them,
//! what the person has open and selected, durable `~/.fab7/weft/state.json`,
//! and the element tree drawn from it.

mod acts;
mod eval;
mod keyboard;
mod notices;

mod draw;
mod field;
mod heard;
mod settings;
mod talks;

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
    let path = weft_dir.join("state.json");
    let state_json = std::fs::read_to_string(&path).unwrap_or_default();
    if !state_json.trim().is_empty() && serde_json::from_str::<WeftState>(&state_json).is_err() {
        // Beside it, so that the next save does not end what it held.
        let _ = std::fs::rename(&path, weft_dir.join("state.json.unreadable"));
    }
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
    // The daemon writes it too: each has a part of its own.
    let tmp_state = weft_dir.join("state.json.window.part");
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
    /// Whose message was just sent: the window takes its conversation to the
    /// end.
    pub(crate) spoke: Option<(PathBuf, u32)>,
    /// The request each pane's side pane lay over when last looked at, so it
    /// closes for each once.
    covered: Vec<Option<(PathBuf, u32, u64)>>,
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
            spoke: None,
            covered: Vec::new(),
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

    /// What Weft and the person's devices call this machine, as the daemon
    /// last said: the name set in Settings, else the system's own.
    pub fn machine_name(&self) -> String {
        let said = self.links().find_map(|c| c.config.as_ref()?["effective"]["name"].as_str());
        let hello = || self.links().find_map(|c| c.machine_name.as_deref());
        said.or_else(hello).unwrap_or(&self.store.machine).to_string()
    }

    /// The project whose History stands in the tree's place.
    pub(crate) fn history(&self) -> Option<&ProjectClient> {
        self.client(self.history_of.as_ref()?)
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

    /// The room over the message field, in a window of any height.
    fn above_field(&self) -> u32 {
        let window = self.state.settings.window_bounds.map_or(800.0, |b| b.height);
        (window - 200.0).max(200.0) as u32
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
}

impl WeftDesktopApp {}
