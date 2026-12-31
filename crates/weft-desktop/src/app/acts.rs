//! What each action does, by the part of the window it comes from. Every
//! call to the daemon is queued; its answer is taken by `pump`.

use std::path::{Path, PathBuf};

use weft_core::accounts::OWN;
use weft_core::state::SavedPaneTab;
use weft_core::words;
use weft_proto::VoiceAct;

use super::{ActiveSheet, BottomBarState, SealQuestions, WeftDesktopApp};
use crate::action::{
    Action, Answer, BarAct, Focus, Menu, PaneAct, SessionAct, SheetAct, TreeAct, WindowAct,
};
use crate::acts::Stands;
use crate::daemon::{Doing, ProjectClient, Then, Whose, Working};
use crate::eval_dialog::EvalMenu;
use crate::gpui::Element;
use crate::panes_view::{join_all_panes, move_tab_to_next_pane, split_pane_down, split_pane_right};
use crate::places::{Here, Place};
use crate::sheets::NEW_ACCOUNT;
use crate::text_field::TextField;
use crate::tree_view::TreeSelection;

mod bar;
mod panes;
mod projects;
mod remote;
mod sheet;

/// What the button of `action` says in this window: its words, or an icon's.
fn named(el: &Element, action: &Action) -> Option<String> {
    if el.action.as_ref() == Some(action) {
        let said = el.aria_label.clone().unwrap_or_else(|| el.all_text());
        let said = said.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
        return Some(said).filter(|s| !s.is_empty());
    }
    el.children.iter().find_map(|c| named(c, action))
}

impl WeftDesktopApp {
    /// Do what a click or a key asked.
    pub fn dispatch(&mut self, action: impl Into<Action>) {
        let action = action.into();
        // An act's button waits for what the act asked the machine to do.
        if self.acts.dispatching {
            return self.act(action);
        }
        self.settle_acts();
        // A yes to a question is the act it held.
        let held = match (&action, &self.dialogs.bar) {
            (Action::Bar(BarAct::Proceed), BottomBarState::Sure { yes, .. }) => (**yes).clone(),
            _ => action.clone(),
        };
        let on = self.acts_on(&held);
        // One that works is not done twice, by a key either. A message is its
        // own each time, and of a setting the last one asked stands.
        let each = matches!(
            held,
            Action::Pane(
                PaneAct::SendMessage
                    | PaneAct::Session { act: SessionAct::Model(_) | SessionAct::Effort(_), .. }
            ) | Action::Sheet(
                SheetAct::CommitSetting | SheetAct::Choose { .. } | SheetAct::HowHard(_)
            )
        );
        if !each && matches!(self.acts.of(&held, &on), Some(a) if a.stands == Stands::Works) {
            return;
        }
        self.acts.read();
        // Named as its button does, before the press changes what is shown.
        let name = named(&self.drawn(), &action);
        let before = self.owed_acts();
        self.acts.dispatching = true;
        self.act(action);
        self.acts.dispatching = false;
        let ids: Vec<_> = self.owed_acts().difference(&before).cloned().collect();
        if !ids.is_empty() {
            self.acts.began((held, on), name, ids, self.here());
        }
    }

    /// The tunnel picked, else the one chosen until now, else the first: as
    /// the list draws it.
    pub(super) fn tunnel_picked(&self) -> Option<String> {
        let shown = || {
            let v = self.remote_view()?;
            v["chosen"].as_str().or(v["tunnels"][0]["id"].as_str()).map(str::to_string)
        };
        self.settings.remote_pick.clone().or_else(shown)
    }

    fn act(&mut self, action: Action) {
        // A file's acts touch nothing the main window shows.
        if let Action::File(a) = action {
            return self.file_act(a);
        }
        // What failed is said until the person acts where it is said.
        if self.bar_is_free() {
            self.acts.failed = None;
        }
        // The menu closes on anything but what opens one, or works in it.
        if !matches!(
            action,
            Action::Window(
                WindowAct::ToggleMenu
                    | WindowAct::ToggleTurbo
                    | WindowAct::ToggleStartAtLogin
                    | WindowAct::ToggleNotices
            ) | Action::Tree(TreeAct::ToggleProjectMenu(_))
                | Action::Bar(BarAct::EvalMenu(_))
                | Action::Sheet(SheetAct::OpenChoice(_))
                | Action::Pane(
                    PaneAct::ToggleLayoutMenu(_)
                        | PaneAct::ToggleTerminalWaits(_)
                        | PaneAct::Session {
                            act: SessionAct::Menu(_)
                                | SessionAct::Step(_)
                                | SessionAct::TakeOff(_)
                                | SessionAct::Effort(_)
                                | SessionAct::Message { .. },
                            ..
                        }
                )
        ) {
            self.dialogs.menu = None;
        }
        // The tree follows the agent in front, unless the tree itself was clicked.
        let front = self.front();
        let tree = matches!(action, Action::Tree(_));
        let keyboard = self.keyboard();
        let asks = self.bar_is_free();
        match action {
            Action::Window(a) => self.window_act(a),
            Action::Tree(a) => self.tree_act(a),
            Action::Bar(a) => self.bar_act(a),
            Action::Sheet(a) => self.sheet_act(a),
            Action::Pane(a) => self.pane_act(a),
            Action::Team(a) => self.team_act(a),
            Action::File(_) => {}
        }
        // A dialog that opened has what is under it closed.
        if asks != self.bar_is_free() && !self.bar_is_free() {
            self.dialogs.menu = None;
        }
        // A login goes with the page it is under.
        if !matches!(self.places.page(), Some(ActiveSheet::Settings { .. })) {
            self.end_sign_in();
        }
        if !tree && self.front() != front {
            self.select_front();
        }
        self.keyboard_follows(keyboard);
        self.settle_places();
        self.settle();
    }

    /// The agent in front: the focused pane's tab in front.
    pub(crate) fn front(&self) -> Option<(PathBuf, u32)> {
        self.active_tab().map(|t| (t.project, t.pane))
    }

    /// The tree's selection is the agent in front; a team's agent, which has
    /// no row of its own, leaves no other row selected.
    pub(super) fn select_front(&mut self) {
        let Some((project, pane)) = self.front() else { return };
        let Some(c) = self.client(&project) else { return };
        if crate::team::pane_of(&c.weaves, pane).is_some() {
            self.selection = None;
            return;
        }
        let running =
            |r: &&weft_core::sessions::Row| r.state == weft_core::sessions::State::Running;
        let mut held = c.sessions.iter().filter(|r| r.pane == Some(pane));
        let session = held
            .clone()
            .find(running)
            .or(held.next_back())
            .map(|r| r.id.clone())
            .unwrap_or_default();
        self.selection = Some(TreeSelection::Agent { project, session });
    }

    /// Opens this menu in the place of any other, or closes it.
    pub(super) fn toggle(&mut self, menu: Menu) {
        self.dialogs.menu = (self.dialogs.menu.as_ref() != Some(&menu)).then_some(menu);
        self.dialogs.level = None;
    }

    fn window_act(&mut self, a: WindowAct) {
        match a {
            WindowAct::ToggleSidebar => {
                self.state.settings.sidebar_open = !self.state.settings.sidebar_open;
                let _ = self.save_state();
            }
            WindowAct::ToggleMenu => self.toggle(Menu::Window),
            WindowAct::ClosePopovers => {}
            // The machine's, in config.toml: one daemon tells every project.
            WindowAct::ToggleTurbo => self.turn("turbo", !self.turbo()),
            WindowAct::OpenSettings => {
                self.open_over(ActiveSheet::Settings { tab: crate::action::SettingsTab::General });
                self.store
                    .clients
                    .iter_mut()
                    .chain(self.store.own_link.iter_mut())
                    .for_each(|c| c.refused.retain(|t, _| !t.is_settings()));
                self.settings.keep_custom = None;
            }
            WindowAct::SetAppearance(appearance) => {
                self.state.settings.appearance = appearance;
                let _ = self.save_state();
            }
            WindowAct::ToggleStartAtLogin => {
                // The daemon's own setting is what is turned, whatever was saved here.
                let next = !self.links().any(|c| c.start_at_login);
                self.state.settings.start_at_login = next;
                let path = std::env::var("PATH").unwrap_or_default();
                // The service runs the installed link, so an update that moves
                // it is the one it starts; else the `weft` beside this app.
                let link = std::env::var_os("HOME")
                    .map(|h| PathBuf::from(h).join(".local/bin/weft"))
                    .filter(|l| l.exists());
                let program = link
                    .or_else(|| crate::daemon::find_weft_exe().ok())
                    .map_or_else(|| "weft".to_string(), |p| p.to_string_lossy().into_owned());
                // One machine, one daemon: through any link, a project's or Weft's own.
                if let Some(c) = self.machine_link_mut() {
                    let _ = c.set_start_at_login(next, &program, &path);
                }
                let _ = self.save_state();
            }
            // The window asks the system for the folder, then calls `open_project_path`.
            WindowAct::OpenProject => {}
            // The clipboard is the window's.
            WindowAct::Copy(_) | WindowAct::MicSettings => {}
            WindowAct::OpenUpdates => {
                if let Some(c) = self.setup_link_mut() {
                    let _ = c.setup("look", "", "", "");
                }
                self.open_over(ActiveSheet::Updates);
                self.page_seen();
            }
            WindowAct::ToggleNotices => self.toggle(Menu::Notices),
            WindowAct::OpenNotice(about) => self.open_notice_of(about),
            WindowAct::ClearNotices => self.clear_notices(),
            WindowAct::OpenRemote => {
                self.settings.remote_pick = None;
                self.open_over(ActiveSheet::Remote);
                self.page_seen();
            }
            WindowAct::RequestQuit => {
                if self.store.clients.iter().any(|c| c.panes.iter().any(|p| p.running)) {
                    self.dialogs.bar = BottomBarState::QuitConfirm;
                } else {
                    self.quit_requested = true;
                }
            }
            WindowAct::Focus(f) => self.typing.focus = f,
        }
    }

    /// One of the machine's own pages, over what is shown; it takes the place
    /// of another of them.
    fn open_over(&mut self, page: ActiveSheet) {
        let own = |p: &Place| matches!(p, Place::Page(p) if p.project().is_none());
        self.places.retain(|p| !own(p));
        self.places.push(page);
    }

    /// Whether what a place names is there still.
    fn there(&self, place: &Place) -> bool {
        let Some(root) = place.project() else { return true };
        let Some(c) = self.client(root) else { return false };
        match (place, place.team()) {
            (Place::Agent(_, pane), _) => !c.opened || c.view(*pane).is_some(),
            (_, Some((_, name))) => !c.opened || c.weaves.iter().any(|w| w.weave == name),
            _ => true,
        }
    }

    /// One place back, and what that place has in front.
    fn go_back(&mut self) {
        if let Some(ActiveSheet::EvalView { at, .. }) = self.places.page_mut()
            && at.len() > 1
        {
            return at.truncate(1);
        }
        let mut places = std::mem::take(&mut self.places);
        places.back(|p| self.there(p));
        self.places = places;
        match self.places.top() {
            Some(Place::Agent(project, pane)) => {
                let (project, pane) = (project.clone(), *pane);
                self.bring_to_front(project, pane);
            }
            Some(Place::Page(ActiveSheet::Coach { .. })) => self.coach_in_front(),
            _ => {}
        }
        self.typing.focus = self.rest();
    }

    /// What `‹` names: the place Back leads to.
    pub(super) fn back_name(&self) -> Option<String> {
        match self.places.before(|p| self.there(p))? {
            Place::Page(p) => Some(self.sheet_name(p)),
            Place::Agent(project, pane) => {
                let tab = SavedPaneTab { project: project.clone(), pane: *pane };
                crate::panes_view::tab_name(&self.store.clients, &tab)
            }
        }
    }

    /// An agent opened from a page has its way back while it, or another of
    /// its team, is in front. One that closed goes back to its page by itself;
    /// the last agent of a team, opened from no page, to its team.
    pub(super) fn settle_places(&mut self) {
        let front = self.front();
        let team = front.as_ref().and_then(|f| self.team_of_pane(f));
        let was = std::mem::replace(&mut self.front_team, team);
        if front.is_none() && self.places.top().is_none() {
            let page = was.map(|(project, weave)| ActiveSheet::Team { project, weave });
            if let Some(page) = page.filter(|p| self.there(&Place::Page(p.clone()))) {
                self.places.open(page);
            }
            return;
        }
        if let Some(top @ Place::Agent(..)) = self.places.top()
            && !self.there(top)
        {
            self.go_back();
            return self.refresh_eval_view();
        }
        let Some(Place::Agent(project, pane)) = self.places.top() else { return };
        let was = (project.clone(), *pane);
        let team = |pane: &(PathBuf, u32)| self.team_of_pane(pane);
        match front {
            Some(f) if f == was => {}
            Some(f) if team(&f).is_some_and(|t| team(&was) == Some(t)) => {
                self.places.agent_is(f.0, f.1)
            }
            _ => self.places.close(),
        }
    }

    /// Where the person is now.
    pub(super) fn here(&self) -> Here {
        Here { place: self.places.top().cloned(), front: self.front() }
    }

    /// What a Details sheet is called, as `‹` names it.
    pub(super) fn sheet_name(&self, sheet: &ActiveSheet) -> String {
        let title = |project: &Path, unit: &str| {
            self.client(project)
                .and_then(|c| c.units.iter().find(|u| u.ask_id == unit))
                .map(|u| u.title.clone())
        };
        let record = |project: &Path| self.client(project).map(|c| &c.work.record);
        let named = match sheet {
            ActiveSheet::Unit { project, unit } | ActiveSheet::WorkDetail { project, unit } => {
                title(project, unit)
            }
            ActiveSheet::SealDetail { project, seal } => record(project)
                .and_then(|r| r.seals.iter().find(|s| &s.id == seal))
                .map(|s| words::fill("tree.seal", &[("n", &s.n.to_string())])),
            ActiveSheet::SessionDetail { session, .. } => Some(session.clone()),
            ActiveSheet::TeamWork { project, weave, item } => {
                let team = self.team_model(project, weave);
                team.and_then(|t| t.work.into_iter().find(|w| w.item == *item)).map(|w| w.title)
            }
            ActiveSheet::Team { project, weave } => {
                self.team_model(project, weave).map(|t| t.title)
            }
            _ => None,
        };
        named.unwrap_or_else(|| words::word("web.detail.title").to_string())
    }
}
