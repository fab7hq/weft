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

    fn tree_act(&mut self, a: TreeAct) {
        match a {
            TreeAct::SelectProject(p) => {
                self.selection = Some(TreeSelection::Project { project: p })
            }
            TreeAct::ToggleProject(p) => {
                match self.state.folded_projects.iter().position(|f| *f == p) {
                    Some(at) => {
                        self.state.folded_projects.remove(at);
                    }
                    None => self.state.folded_projects.push(p),
                }
                let _ = self.save_state();
            }
            TreeAct::CloseProject(p) => {
                if !self.asks_to_close(&p) {
                    self.close_project(&p);
                }
            }
            TreeAct::ToggleProjectMenu(p) => self.toggle(Menu::Project(p)),
            TreeAct::NewAgent(project) => {
                let harnesses = self.harnesses();
                let mut names = harnesses.iter().map(|h| h.name.as_str());
                let harness = names.find(|h| self.not_ready(h).is_none()).map(String::from);
                self.places.open(ActiveSheet::Start { project, harness, account: None });
            }
            TreeAct::StartAgent { project, harness, account } => {
                // One not ready is offered greyed; were it asked for anyway, it says why.
                if let Some(why) = self.not_ready(&harness) {
                    let harnesses = self.harnesses();
                    let title = harnesses.find(&harness).map_or(harness, |h| h.title.clone());
                    let why = words::word(why).to_lowercase();
                    self.fail(words::fill(
                        "desktop.plus.not_ready",
                        &[("harness", &title), ("why", &why)],
                    ));
                } else {
                    self.places.close();
                    self.start_agent_in_project(&project, &harness, account.as_deref(), None);
                }
            }
            TreeAct::SelectAgent { project, session, pane } => {
                self.selection = Some(TreeSelection::Agent {
                    project: project.clone(),
                    session: session.clone(),
                });
                self.focus_or_open_agent_session(&project, &session, pane);
            }
            TreeAct::MoreEarlier(p) => {
                let found = !self.typing.search.text().trim().is_empty();
                if let Some(c) = self.client_mut(&p) {
                    c.more_earlier(found);
                }
            }
            TreeAct::EarlierAgain(p) => {
                let found = !self.typing.search.text().trim().is_empty();
                if let Some(c) = self.client_mut(&p) {
                    c.earlier_again(found);
                }
            }
            TreeAct::SelectWork { project, unit } => {
                self.places.open(ActiveSheet::Unit { project, unit });
            }
            TreeAct::SelectAsk { project, unit } => {
                if let Some(c) = self.client_mut(&project) {
                    let _ = c.read("source", &unit, None, Then::Source { unit: unit.clone() });
                    let _ = c.read("wording", &unit, None, Then::Wording { unit: unit.clone() });
                }
                self.places.push(ActiveSheet::WorkDetail { project, unit });
            }
            // From the list: nothing is under it.
            TreeAct::SelectEval { project, eval } => {
                self.places.close();
                self.show_eval(project, eval, Vec::new());
            }
            TreeAct::History(p) => {
                self.typing.search.set_text("");
                self.history_of = Some(p);
                self.read_past();
            }
            TreeAct::LeaveHistory => {
                self.typing.search.set_text("");
                let Some(root) = self.history_of.take() else { return };
                // What it opened beside itself closes with it.
                if self.places.page().is_some_and(|s| crate::history::opens(s, &root)) {
                    self.places.close();
                }
                self.typing.focus = self.rest();
            }
            TreeAct::SelectSeal { project, seal } => {
                // Whether its receipt still holds is RingFrame's to check, each time it is opened.
                if let Some(c) = self.client_mut(&project) {
                    let _ = c.read("seal", &seal, None, Then::Seal { seal: seal.clone() });
                }
                self.places.push(ActiveSheet::SealDetail { project, seal });
            }
            TreeAct::ClearSearch => {
                self.typing.search.set_text("");
                self.typing.focus = self.rest();
            }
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

    /// A Seal's question is shown: its time counts from now, and one that
    /// takes words has them back in its field. The field is open, and takes
    /// the keyboard, with words in it or with no reading to pick instead.
    pub(super) fn show_seal_question(&mut self) {
        let BottomBarState::SealDisposition { questions: SealQuestions::Asking(a), .. } =
            &mut self.dialogs.bar
        else {
            return;
        };
        a.shown = std::time::Instant::now();
        let at = a.answering.at;
        let given = a.answering.given.get(at).and_then(Option::as_ref);
        // A reading picked stays picked, its field empty.
        let words = a.answering.shown().filter(|q| q.answers().contains(&"words")).map(|q| {
            let w = given
                .filter(|_| !q.is_reading(given))
                .and_then(|g| g.words.clone())
                .unwrap_or_default();
            let open = !w.is_empty() || q.readings().is_empty();
            (w, open)
        });
        if let Some((w, _)) = &words {
            self.typing.seal_words.set_text(w);
        }
        match words {
            Some((_, true)) => self.typing.focus = Focus::SealWords,
            _ if self.typing.focus == Focus::SealWords => self.typing.focus = self.rest(),
            _ => {}
        }
    }

    /// The Seal's questions, while it asks them, and its words field.
    fn seal_asking_mut(&mut self) -> Option<(&mut super::SealAsking, &mut TextField)> {
        match &mut self.dialogs.bar {
            BottomBarState::SealDisposition { questions: SealQuestions::Asking(a), .. } => {
                Some((a, &mut self.typing.seal_words))
            }
            _ => None,
        }
    }

    fn bar_act(&mut self, a: BarAct) {
        match a {
            BarAct::Proceed => {
                let sure = std::mem::replace(&mut self.dialogs.bar, BottomBarState::None);
                if let BottomBarState::Sure { yes, .. } = sure {
                    self.dialogs.confirmed = true;
                    self.dispatch(*yes);
                    self.dialogs.confirmed = false;
                }
            }
            BarAct::Cancel => {
                self.dialogs.bar = BottomBarState::None;
                if self.typing.focus == Focus::SealWords {
                    self.typing.focus = self.rest();
                }
            }
            // Picking an answer sends nothing: only Seal does.
            BarAct::SealAnswer(answer) => {
                // Your own words… opens its field; another answer closes it.
                if answer == "words" {
                    if self.seal_asking_mut().is_some() {
                        self.typing.focus = Focus::SealWords;
                    }
                    return;
                }
                if let Some((a, words)) = self.seal_asking_mut() {
                    let ms = a.shown.elapsed().as_millis() as u64;
                    // Not sure in place of own words clears them.
                    if a.answering.answer(&answer, None, ms) {
                        words.set_text("");
                    }
                }
                if self.typing.focus == Focus::SealWords {
                    self.typing.focus = self.rest();
                }
            }
            BarAct::SealReading(n) => {
                if let Some((a, words)) = self.seal_asking_mut() {
                    let ms = a.shown.elapsed().as_millis() as u64;
                    let reading = a.answering.shown().and_then(|q| q.readings().get(n).cloned());
                    if let Some(r) = reading
                        && a.answering.answer("words", Some(&r), ms)
                    {
                        words.set_text("");
                    }
                }
                if self.typing.focus == Focus::SealWords {
                    self.typing.focus = self.rest();
                }
            }
            BarAct::SealNext => {
                let moved = self.seal_asking_mut().is_some_and(|(a, words)| {
                    let ms = a.shown.elapsed().as_millis() as u64;
                    let at = a.answering.at;
                    let takes_words =
                        a.answering.shown().is_some_and(|q| q.answers().contains(&"words"));
                    if takes_words {
                        let typed = words.text().trim().to_string();
                        if !typed.is_empty() {
                            a.answering.answer("words", Some(&typed), ms);
                        } else if a.answering.given[at].as_ref().is_some_and(|g| {
                            g.answer == "words" && !a.answering.questions[at].is_reading(Some(g))
                        }) {
                            // Words taken back: the question waits for an answer again.
                            a.answering.given[at] = None;
                        }
                    }
                    a.answering.forward()
                });
                if moved {
                    self.show_seal_question();
                }
            }
            BarAct::SealBack => {
                if self.seal_asking_mut().is_some_and(|(a, _)| a.answering.back()) {
                    self.show_seal_question();
                }
            }
            BarAct::SealChange(at) => {
                if let Some((a, _)) = self.seal_asking_mut() {
                    a.answering.change(at);
                    self.show_seal_question();
                }
            }
            BarAct::PickCommit(at) => {
                if let BottomBarState::Undo { commits, picked, .. } = &mut self.dialogs.bar
                    && at < commits.len()
                {
                    *picked = at;
                }
            }
            BarAct::Undo => self.undo(),
            BarAct::SealNote => {
                if let BottomBarState::SealDisposition { note: Some((_, on)), .. } =
                    &mut self.dialogs.bar
                {
                    *on = !*on;
                }
            }
            BarAct::Resolve { project, pending, answer } => {
                let yes = answer != Answer::No;
                let staged = self
                    .client(&project)
                    .and_then(|c| c.waiting.iter().find(|s| s.id == pending))
                    .cloned();
                // A yes waits on the machine, and says what for until it is done.
                let working = staged.as_ref().filter(|_| yes).map(|s| self.resolving(&project, s));
                // Declined, its words are the person's again.
                let words = staged.as_ref().filter(|s| !yes && !s.payload.is_empty());
                let then = words.map_or(Then::Refusal, |s| Then::Draft { pane: s.pane });
                let resolved = self.client_mut(&project).map(|c| {
                    let call = c.resolve(&pending, yes, then);
                    if let (Ok(id), Some(w)) = (&call, working) {
                        c.owed_for(*id, Then::Working(w));
                    }
                    call
                });
                if let Some(Err(e)) = resolved {
                    self.fail(e.to_string());
                }
            }
            BarAct::EvalMenu(menu) => self.toggle(Menu::Reader(menu)),
            BarAct::EvalReader(id) => self.pick_reader(EvalMenu::Readers, id),
            BarAct::EvalModel(id) => self.pick_reader(EvalMenu::Models, id),
            BarAct::EvalEffort(id) => self.pick_reader(EvalMenu::Efforts, id),
            BarAct::EvalProceed => self.open_eval(),
            BarAct::PickDisposition { project, eval, disposition } => {
                if let BottomBarState::SealDisposition {
                    project: p, eval: e, selected, reason, ..
                } = &mut self.dialogs.bar
                    && *p == project
                    && *e == eval
                {
                    (*selected, *reason) = (disposition, None);
                }
            }
            BarAct::PickReason { project, eval, disposition, reason } => {
                if let BottomBarState::SealDisposition {
                    project: p,
                    eval: e,
                    selected,
                    reason: r,
                    ..
                } = &mut self.dialogs.bar
                    && *p == project
                    && *e == eval
                {
                    (*selected, *r) = (disposition, reason);
                }
            }
            BarAct::ConfirmSeal { project, eval, disposition, reason } => {
                // The Seal goes with every answer, or not at all: never while
                // its questions are read or one waits for an answer.
                let answers = match &self.dialogs.bar {
                    BottomBarState::SealDisposition { questions, .. } => match questions {
                        SealQuestions::Reading => return,
                        SealQuestions::Unasked | SealQuestions::Unread(_) => None,
                        SealQuestions::Asking(a) => match a.answering.answers() {
                            Some(answers) => Some(answers),
                            None => return,
                        },
                    },
                    _ => None,
                };
                let asked = |n: &Option<(_, bool)>| n.as_ref().is_some_and(|(_, on)| *on);
                let note = matches!(&self.dialogs.bar,
                    BottomBarState::SealDisposition { note, .. } if asked(note));
                let about = self.sealed(&project, &eval).title;
                let decision = weft_core::tree::decision(&disposition);
                let about =
                    if about.is_empty() { decision } else { format!("{about} · {decision}") };
                if let Some(c) = self.client_mut(&project)
                    && let Ok(id) = c.seal(&eval, &disposition, reason.as_deref(), answers, note)
                {
                    c.owed_for(id, Then::Sealed { eval, about });
                }
                // The Eval's page stays, and says what was decided.
                self.dialogs.bar = BottomBarState::None;
                if self.typing.focus == Focus::SealWords {
                    self.typing.focus = self.rest();
                }
            }
            BarAct::LeaveRunningAndQuit => {
                self.dialogs.bar = BottomBarState::None;
                self.quit_requested = true;
            }
            BarAct::StopAgentsAndQuit => {
                for c in &mut self.store.clients {
                    c.stop_agents();
                }
                self.dialogs.bar = BottomBarState::None;
                self.quit_requested = true;
            }
            BarAct::EndAgent { project, pane } => {
                self.dialogs.bar = BottomBarState::None;
                self.session_act(project, pane, SessionAct::End);
            }
            BarAct::AllowDevice { device, yes } => {
                self.remote_act(serde_json::json!({"act": "allow", "device": device, "yes": yes}));
                self.dialogs.allow_answered = Some(device);
                self.dialogs.bar = self.dialogs.before_allow.take().unwrap_or(BottomBarState::None);
            }
        }
    }

    pub(super) fn sheet_act(&mut self, a: SheetAct) {
        match a {
            SheetAct::Back => self.go_back(),
            // What it opens goes over the page it was opened from: an agent,
            // or an ended session's own page.
            SheetAct::OpenAgent(open) => {
                let under = self.places.clone();
                self.act(*open);
                let opened = self.places.page().cloned();
                match (opened, self.front()) {
                    (Some(page), _) => {
                        self.places = under;
                        self.places.push(page);
                    }
                    (None, Some((project, pane))) => {
                        self.places = under;
                        self.places.push_agent(project, pane);
                    }
                    (None, None) => {}
                }
            }
            SheetAct::SettingsTab(tab) => {
                if let Some(ActiveSheet::Settings { tab: shown }) = self.places.page_mut() {
                    *shown = tab;
                }
                // How each agent app stands, as Updates asks it.
                if tab == crate::action::SettingsTab::Apps
                    && let Some(c) = self.setup_link_mut()
                {
                    let _ = c.setup("look", "", "", "");
                }
                self.want_settings();
            }
            SheetAct::EachReader => {
                self.settings.each_reader = !self.settings.each_reader;
            }
            SheetAct::RetireProjects => {
                if let Some(c) = self.machine_link_mut() {
                    let _ = c.tell(weft_proto::Call::ConfigRetire, Then::Refusal);
                }
            }
            SheetAct::KeepCustom(key) => {
                self.settings.keep_custom = Some(key.clone());
                self.sheet_act(SheetAct::EditSetting(key));
            }
            SheetAct::HowHard(how) => {
                let effort = match how.as_str() {
                    "quick" => Some(serde_json::json!("low")),
                    "thorough" => Some(serde_json::json!("high")),
                    _ => Some(serde_json::json!(weft_core::eval_stages::BALANCED)),
                };
                for role in weft_core::eval_stages::DEBATE_ROLES {
                    let key = ["eval", "debate", role, "effort"].map(String::from);
                    self.set_setting(&key, effort.clone());
                }
            }
            SheetAct::OpenChoice(key) => self.toggle(Menu::Choice(key.join("."))),
            SheetAct::StepShown(step) => {
                self.sheet_act(SheetAct::CommitSetting);
                self.settings.step = step;
            }
            SheetAct::StepApp(app) => {
                self.sheet_act(SheetAct::CommitSetting);
                self.settings.step_app = Some(app);
            }
            SheetAct::Choose { key, value } => {
                // A number of days picked: Custom's field goes.
                self.settings.keep_custom.take_if(|custom| *custom == key);
                self.set_setting(&key, value);
            }
            SheetAct::VoiceAdd(id) => {
                self.sheet_act(SheetAct::DropSetting);
                self.voice_act(VoiceAct::Add(id));
            }
            SheetAct::VoiceRemove(id) => self.voice_act(VoiceAct::Remove(id)),
            SheetAct::VoiceTest => {
                // The service is tried as it is typed.
                if self.settings.editing.as_ref().is_some_and(|k| k[0] == "voice") {
                    self.sheet_act(SheetAct::CommitSetting);
                }
                self.voice_act(VoiceAct::Test);
            }
            SheetAct::VoiceNoKey => self.voice_act(VoiceAct::Key(None)),
            SheetAct::EditSetting(key) => {
                let now = self.field_now(&key);
                self.settings.field.set_text(&now);
                self.settings.editing = Some(key);
                self.typing.focus = Focus::Setting;
            }
            SheetAct::CommitSetting => {
                if let Some(key) = self.settings.editing.take() {
                    let text = self.settings.field.text().trim().to_string();
                    if let ["accounts", app, of] =
                        key.iter().map(String::as_str).collect::<Vec<_>>()[..]
                    {
                        self.typing.focus = self.rest();
                        return self.account_named(app, of, &text);
                    }
                    if key[0] == "voice" {
                        return self.voice_typed(key, text);
                    }
                    // A number of days is a number, or nothing: the default.
                    if crate::sheets::days_of(&key).is_some() {
                        if let Ok(days) = text.parse::<u64>() {
                            self.set_setting(&key, Some(serde_json::json!(days)));
                        } else if text.is_empty() {
                            self.set_setting(&key, None);
                        }
                        self.typing.focus = self.rest();
                        return;
                    }
                    if key[0] == "steps" && text == self.field_now(&key) {
                        self.typing.focus = self.rest();
                        return;
                    }
                    // With no command, a step sends its rules alone.
                    let command = key[0] == "steps" && key[2] == "commands";
                    let value = (command || !text.is_empty()).then(|| serde_json::json!(text));
                    self.set_setting(&key, value);
                }
                self.typing.focus = self.rest();
            }
            SheetAct::DropSetting => {
                if self.settings.editing.take().is_some() {
                    self.typing.focus = self.rest();
                }
            }
            SheetAct::Toggle(setting) => {
                let (key, on) = match setting {
                    crate::action::Setting::Notify => ("notify", self.machine_setting("notify")),
                };
                self.turn(key, !on);
            }
            SheetAct::Undo { project, eval } => self.offer_undo(&project, eval),
            SheetAct::NoteSeen => self.acts.note_failed = None,
            SheetAct::NotKnownSeen => self.acts.not_known = None,
            SheetAct::Seal { project, eval } => self.offer_seal(project, eval),
            SheetAct::EvalView { project, eval } => self.show_eval(project, eval, Vec::new()),
            SheetAct::EvalItem { project, eval, item } => self.show_eval(project, eval, vec![item]),
            SheetAct::EvalOpen(key) => {
                let Some(ActiveSheet::EvalView { project, eval, at }) = self.places.page_mut()
                else {
                    return;
                };
                if !matches!(key.as_str(), "lines" | "reads") {
                    *at = vec![key];
                    return;
                }
                let (project, eval, first) = (project.clone(), eval.clone(), at.first().cloned());
                // An item's lines or reads open on the item picked, or the first.
                let view: Option<weft_core::eval_view::EvalView> = self
                    .client(&project)
                    .and_then(|c| c.read.get(&Then::EvalView { eval: eval.clone() }))
                    .and_then(|v| serde_json::from_value(v.clone()).ok());
                let Some(v) = view else { return };
                let picked = first.as_deref().and_then(|k| v.item(k)).or(v.items.first());
                let Some(item) = picked.cloned() else { return };
                if let Some(ActiveSheet::EvalView { at, .. }) = self.places.page_mut() {
                    *at = vec![item.key.clone(), key.clone()];
                }
                if key == "lines"
                    && let Some(c) = self.client_mut(&project)
                {
                    for w in &item.windows {
                        let then = Then::Window { eval: eval.clone(), window: w.clone() };
                        let _ = c.read("window", &format!("{eval}/{w}"), None, then);
                    }
                }
            }
            SheetAct::Quote { project, words } => self.quote(&project, &words),
            SheetAct::WatchJudge { project, pane } => {
                // Over the Eval's page, which it goes back to.
                self.places.push_agent(project.clone(), pane);
                self.bring_to_front(project, pane);
            }
            SheetAct::StopEval { project, eval } => {
                let about = String::new();
                let working = Working { doing: Doing::Preparing, about, work: None };
                if let Some(c) = self.client_mut(&project) {
                    match c.act("stop", None, None, Some(&eval)) {
                        Ok(id) => c.owed_for(id, Then::Working(working)),
                        Err(e) => self.fail(e.to_string()),
                    }
                }
            }
            SheetAct::Resume { project, harness, session } => {
                if self.start_agent_in_project(&project, &harness, None, Some(&session)) {
                    self.places.close();
                    self.history_of = None;
                }
            }
            SheetAct::SetupAll => {
                // One update at a time: the others rest until it ends.
                if self.updating().is_none() {
                    self.forget_machine_failed(|j| j.kind != "remote");
                    self.setup_machine("all", "", "");
                }
            }
            SheetAct::PickStart { app, account: of } => {
                self.sheet_act(SheetAct::DropSetting);
                if let Some(ActiveSheet::Start { harness, account, .. }) = self.places.page_mut() {
                    (*harness, *account) = (Some(app), of);
                }
            }
            SheetAct::SignIn { app, account } => self.sign_in(&app, Whose::Account(account)),
            SheetAct::RemoveAccount { app, account } => {
                let row = self.setup_view().and_then(|v| v.row(&app)?.account(&account));
                let Some(name) = row.map(|a| a.name.clone()) else { return };
                let yes = SheetAct::RemoveAccount { app: app.clone(), account: account.clone() };
                if !self.asks_first("remove_account", &[("account", &name)], yes) {
                    self.setup_machine("account_remove", &app, &account);
                }
            }
            SheetAct::EndSignIn => self.end_sign_in(),
            SheetAct::SetupRun { target, account } => {
                if self.updating().is_none() {
                    self.forget_machine_failed(|j| {
                        j.kind != "remote" && j.on.harness.as_deref() == Some(target.as_str())
                    });
                    self.setup_machine("run", &target, &account);
                }
            }
            SheetAct::TryAgain { project, then } => self.try_again(&project, then),
            SheetAct::SkipAdd { project, file, line } => {
                if let Some(c) = self.client_mut(&project) {
                    let _ = c.skip_add(&file, &line);
                }
            }
            // The window asks the system for the program, then calls `locate`.
            SheetAct::Locate(_) => {}
            SheetAct::RemoteOn => {
                self.forget_machine_failed(|j| j.kind == "remote");
                self.remote_act(serde_json::json!({"act": "on"}))
            }
            SheetAct::RemoteOff => {
                self.remote_act(serde_json::json!({"act": "off"}));
                self.dialogs.bar = BottomBarState::None;
            }
            SheetAct::RemotePick(tunnel) => self.settings.remote_pick = Some(tunnel),
            SheetAct::RemoteUse => {
                if let Some(tunnel) = self.tunnel_picked() {
                    self.settings.remote_pick = None;
                    self.forget_machine_failed(|j| j.kind == "remote");
                    self.remote_act(serde_json::json!({"act": "choose", "tunnel": tunnel}));
                }
            }
            SheetAct::RemoteLook => self.remote_act(serde_json::json!({"act": "look"})),
            // The window opens it in the browser.
            SheetAct::OpenGuide(_) => {}
            SheetAct::RemoteSignIn => self.remote_act(serde_json::json!({"act": "sign_in"})),
            SheetAct::RemoteCancel => self.remote_act(serde_json::json!({"act": "cancel"})),
            SheetAct::RemoteChangeTunnel => {
                self.settings.remote_pick = None;
                self.remote_act(serde_json::json!({"act": "change_tunnel"}))
            }
            SheetAct::AskRemoveDevice { device, name } => {
                let about = [("device", name.as_str())];
                self.asks_first("remove_device", &about, SheetAct::RemoveDevice(device));
            }
            SheetAct::RemoveDevice(device) => {
                self.remote_act(serde_json::json!({"act": "remove", "device": device}));
                self.dialogs.bar = BottomBarState::None;
            }
        }
    }

    /// What a dialog's yes waits for: an Eval opening, an Eval stopping, or
    /// a send, with what it is about.
    fn resolving(&self, project: &Path, staged: &crate::daemon::Staged) -> Working {
        // A dialog that types nothing names its work on its first line.
        let named = staged
            .why
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .filter(|l| !l.ends_with(['.', '?', '!', ':']))
            .map(str::to_string);
        if staged.go.as_ref().is_some_and(|g| g.word == "dialog.stop_eval.go") {
            return Working {
                doing: Doing::Stopping,
                about: named.unwrap_or_default(),
                work: None,
            };
        }
        let about = self
            .client(project)
            .and_then(|c| c.view(staged.pane))
            .map(|v| v.harness.clone())
            .unwrap_or_default();
        Working { doing: Doing::Sending, about, work: None }
    }

    /// A read that failed, sent again.
    fn try_again(&mut self, project: &Path, then: Then) {
        let (what, unit) = match &then {
            Then::Conversation { pane } => return self.read_conversation(project, *pane),
            Then::Older { pane } => return self.read_older(project, *pane),
            Then::Questions { eval } => {
                if let BottomBarState::SealDisposition { eval: e, questions, .. } =
                    &mut self.dialogs.bar
                    && e == eval
                {
                    *questions = SealQuestions::Reading;
                }
                ("questions", eval.clone())
            }
            Then::Review { unit } => return self.read_for_eval(project, unit),
            Then::Seal { seal } => ("seal", seal.clone()),
            Then::Source { unit } => ("source", unit.clone()),
            Then::Wording { unit } => ("wording", unit.clone()),
            Then::Judges { eval } => ("judges", eval.clone()),
            Then::EvalView { eval } => ("eval", eval.clone()),
            Then::Past => ("past", String::new()),
            Then::Window { eval, window } => ("window", format!("{eval}/{window}")),
            // What Settings asks is asked again as it is shown.
            Then::Rules => {
                for c in self.store.clients.iter_mut().chain(self.store.own_link.iter_mut()) {
                    c.refused.remove(&then);
                }
                return self.want_settings();
            }
            _ => return,
        };
        if let Some(c) = self.client_mut(project) {
            let _ = c.read(what, &unit, None, then);
        }
    }

    /// A setup act, asked once of the machine; said when it cannot be.
    /// An app's own login, in a terminal under Settings.
    pub(super) fn sign_in(&mut self, harness: &str, whose: Whose) {
        self.open_over(ActiveSheet::Settings { tab: crate::action::SettingsTab::Apps });
        self.typing.focus = Focus::Terminal;
        // Its own, or the only one it has.
        let all = self.setup_view().and_then(|v| v.row(harness)?.accounts.as_ref());
        let own = all.and_then(|all| all.iter().find(|a| a.id == OWN).or(all.first()));
        let whose = match own {
            Some(own) if whose == Whose::default() => Whose::Account(own.id.clone()),
            _ => whose,
        };
        let light = self.light;
        let asked = self.setup_link_mut().map(|c| c.sign_in(harness, whose, light));
        if let Some(Err(e)) = asked {
            self.fail(e.to_string());
        }
    }

    /// A name typed for an account: a new one is signed in to, `of` its id is
    /// called that from now on.
    fn account_named(&mut self, app: &str, of: &str, name: &str) {
        if name.is_empty() {
            return;
        }
        if of == NEW_ACCOUNT {
            return self.sign_in(app, Whose::New(name.to_string()));
        }
        let asked = self.setup_link_mut().map(|c| c.setup("account_rename", app, of, name));
        if let Some(Err(e)) = asked {
            self.fail(e.to_string());
        }
    }

    fn end_sign_in(&mut self) {
        let links = self.store.clients.iter_mut().chain(&mut self.store.own_link);
        for c in links.filter(|c| c.sign_in.is_some()) {
            let _ = c.end_sign_in();
        }
    }

    fn setup_machine(&mut self, act: &str, harness: &str, account: &str) {
        let asked = self.setup_link_mut().map(|c| c.setup(act, harness, account, ""));
        if let Some(Err(e)) = asked {
            self.fail(e.to_string());
        }
    }

    /// The program the person found for `harness`, told to the daemon.
    pub fn locate(&mut self, harness: &str, path: &Path) {
        let path = path.to_string_lossy();
        if let Some(c) = self.setup_link_mut() {
            let _ = c.setup("locate", harness, "", &path);
        }
    }

    fn pane_act(&mut self, a: PaneAct) {
        let layout = |app: &mut Self, done: Result<(), &'static str>| match done {
            Ok(()) => {
                let _ = app.save_state();
            }
            Err(key) => app.fail(words::word(key)),
        };
        match a {
            PaneAct::ToggleLayoutMenu(g) => self.toggle(Menu::Layout(g)),
            PaneAct::ToggleTerminalWaits(g) => self.toggle(Menu::TerminalWaits(g)),
            PaneAct::ToggleSide(g) | PaneAct::ShowSide(g) => {
                if let Some(group) = self.state.panes.groups.get_mut(g) {
                    group.side = !group.side || matches!(a, PaneAct::ShowSide(_));
                    let _ = self.save_state();
                }
            }
            PaneAct::SplitRight(g) => {
                let done = split_pane_right(&mut self.state.panes, g);
                layout(self, done)
            }
            PaneAct::SplitDown(g) => {
                let done = split_pane_down(&mut self.state.panes, g);
                layout(self, done)
            }
            PaneAct::MoveTabNext(g) => {
                let done = move_tab_to_next_pane(&mut self.state.panes, g);
                layout(self, done)
            }
            PaneAct::JoinAll => {
                join_all_panes(&mut self.state.panes);
                let _ = self.save_state();
            }
            PaneAct::Focus(g) => {
                if g < self.state.panes.groups.len() {
                    self.state.panes.focused_group = g;
                    let _ = self.save_state();
                    self.select_front();
                }
                self.typing.focus = self.rest();
            }
            PaneAct::SelectTab { group, tab } => {
                if let Some(gr) = self.state.panes.groups.get_mut(group)
                    && tab < gr.tabs.len()
                {
                    gr.active_tab = tab;
                    self.state.panes.focused_group = group;
                    let _ = self.save_state();
                    self.select_front();
                }
                self.typing.focus = self.rest();
            }
            PaneAct::DropTab { group, tab, target } => self.drag_pane_tab(group, tab, target),
            PaneAct::CloseTab { group, tab } => {
                let was = self.front();
                self.close_tab(group, tab);
                self.leave_closed(was);
            }
            PaneAct::AskEnd { project, pane } => {
                self.dialogs.bar = BottomBarState::EndAgent { project, pane };
            }
            PaneAct::TabMenu { group, tab } => {
                let (x, y) = self.pointer;
                self.dialogs.menu =
                    Some(Menu::Tab(crate::panes_view::TabMenu { group, tab, x, y }));
            }
            // Hidden from the last, so each tab keeps its place until it goes.
            PaneAct::CloseOtherTabs { group, tab } => {
                let tabs = self.state.panes.groups.get(group).map_or(0, |g| g.tabs.len());
                for t in (0..tabs).rev().filter(|&t| t != tab) {
                    self.close_tab(group, t);
                }
            }
            PaneAct::CloseTabsRight { group, tab } => {
                let tabs = self.state.panes.groups.get(group).map_or(0, |g| g.tabs.len());
                for t in (tab + 1..tabs).rev() {
                    self.close_tab(group, t);
                }
            }
            PaneAct::Older { project, pane } => self.read_older(&project, pane),
            // The conversation's scroll is the window's; it scrolls that too.
            PaneAct::ToEnd { project, pane } => {
                if let Some(view) = self.pane_view_mut(&project, pane) {
                    view.scroll_to_bottom();
                }
            }
            PaneAct::ToggleSteps { project, pane, block } => {
                let key = (project, pane, block);
                if !self.unfolded_steps.remove(&key) {
                    self.unfolded_steps.insert(key);
                }
            }
            PaneAct::Session { project, pane, act } => self.session_act(project, pane, act),
            PaneAct::PickFile(path) => self.pick_file(&path),
            PaneAct::MoveFilePick(by) => {
                if let Some((found, chosen)) = self.file_matches() {
                    let n = found.len() as i32;
                    self.typing.file_pick.chosen = (chosen as i32 + by).rem_euclid(n) as usize;
                }
            }
            PaneAct::CloseFilePick => self.typing.file_pick.closed = self.typing.file_pick.at,
            // The window opens the system's picker; without one, nothing.
            PaneAct::AttachFile => {}
            PaneAct::SendMessage => {
                // Its question is answered first, and what is said is read.
                if self.front_agent().is_some_and(|(_, s)| !s.asks.is_empty()) || self.speaks_here()
                {
                    return;
                }
                let text = self.message_field().text().to_string();
                let Some(tab) = self.active_tab() else { return };
                let step = self.step_of(&tab.project, tab.pane);
                let added = self.added(&tab.project, tab.pane);
                if text.trim().is_empty() && added.is_empty() {
                    return;
                }
                // It goes once all that was added to it is ready.
                let files = added.iter().map(|a| a.file.clone()).collect::<Option<Vec<_>>>();
                let Some(files) = files else { return };
                let said = |c: &mut ProjectClient| c.say(tab.pane, &text, step, files);
                let sent = self.client_mut(&tab.project).map(said);
                match sent {
                    // Kept in the field until it is sent.
                    Some(Err(e)) => self.fail(e.to_string()),
                    _ => {
                        self.message_field().set_text("");
                        self.set_step(&tab.project, tab.pane, None);
                        if let Some(t) = self.talks.get_mut(&(tab.project, tab.pane)) {
                            t.added.clear();
                        }
                    }
                }
                self.message_changed();
            }
        }
    }

    fn voice_act(&mut self, act: VoiceAct) {
        let sent =
            self.machine_link_mut().map(|c| c.tell(weft_proto::Call::Voice(act), Then::Refusal));
        if let Some(Err(e)) = sent {
            self.fail(e.to_string());
        }
    }

    /// What was typed in Settings › Voice. An address that speech may not be
    /// sent to is not kept.
    fn voice_typed(&mut self, key: Vec<String>, text: String) {
        if key[1] == "find" {
            // A language is added by its row, not by Enter.
            self.settings.editing = Some(key);
            return;
        }
        self.typing.focus = self.rest();
        if key[1] == "key" {
            self.settings.field.set_text("");
            if !text.is_empty() {
                self.voice_act(VoiceAct::Key(Some(text)));
            }
            return;
        }
        let value = match key[1].as_str() {
            _ if text.is_empty() => None,
            "address" => match weft_core::voice::address(&text) {
                Some(address) => Some(address),
                None => return self.fail(words::word("voice.fault.not_found")),
            },
            _ => Some(text),
        };
        self.set_setting(&key, value.map(|v| serde_json::json!(v)));
    }

    fn close_tab(&mut self, group: usize, tab: usize) {
        let panes = &mut self.state.panes;
        let closed = panes.groups.get(group).and_then(|g| g.tabs.get(tab)).cloned();
        let Some(closed) = closed else { return };
        crate::panes_view::keep_tabs(panes, |t| *t != closed);
        panes.hidden.push(closed);
        let _ = self.save_state();
    }

    /// The person closed the tab in front, `was`. A team's gives its place to
    /// another of its team; the last one leads to the page it was opened from,
    /// else to its team. The last tab of all leads to its page.
    fn leave_closed(&mut self, was: Option<(PathBuf, u32)>) {
        let front = self.front();
        let Some(was) = was.filter(|w| Some(w) != front.as_ref()) else { return };
        let team = self.team_of_pane(&was);
        if front.as_ref().is_some_and(|f| team.is_none() || self.team_of_pane(f) == team) {
            return;
        }
        let mut tabs = self.state.panes.groups.iter().flat_map(|g| &g.tabs);
        let mate = |t: &&SavedPaneTab| {
            team.is_some() && self.team_of_pane(&(t.project.clone(), t.pane)) == team
        };
        if let Some(t) = tabs.rfind(mate).cloned() {
            return self.bring_to_front(t.project, t.pane);
        }
        if matches!(self.places.top(), Some(Place::Agent(..))) {
            self.go_back();
            self.refresh_eval_view();
        } else if let Some((project, weave)) = team.filter(|_| self.places.top().is_none()) {
            self.places.open(ActiveSheet::Team { project, weave });
        }
    }

    /// The team whose agent a pane is.
    fn team_of_pane(&self, (project, pane): &(PathBuf, u32)) -> Option<(PathBuf, String)> {
        let views = &self.client(project)?.weaves;
        Some((project.clone(), crate::team::pane_of(views, *pane)?.0))
    }

    /// Open a folder as a project: listed at once, connected by the window's thread.
    /// The folder the person picked: opened, and made ready once connected
    /// if it has no Git; at once when it is connected already.
    pub fn pick_project_path(&mut self, path: PathBuf) {
        let root = weft_core::state::normalize_project_path(&path);
        match self.client_mut(&root).filter(|c| c.is_connected()) {
            Some(client) => {
                if let Err(e) = client.prepare() {
                    self.fail(e.to_string());
                }
            }
            None => _ = self.store.to_prepare.insert(root),
        }
        self.open_project_path(path);
    }

    pub fn open_project_path(&mut self, path: PathBuf) {
        let path = weft_core::state::normalize_project_path(&path);
        if !self
            .state
            .open_projects
            .iter()
            .any(|p| weft_core::state::normalize_project_path(p) == path)
        {
            self.state.open_projects.push(path.clone());
        }
        self.add_project(&path);
        let _ = self.save_state();
    }

    /// Close a project on every device: the daemon stops what runs in it, and
    /// it goes from here once the daemon says it closed. With no daemon it
    /// goes at once.
    pub fn close_project(&mut self, root: &Path) {
        match self.client_mut(root).filter(|c| c.is_connected()).map(|c| c.close_project()) {
            Some(Err(e)) => self.fail(e.to_string()),
            Some(Ok(())) => {}
            None => {
                if let Err(e) = super::unlist(&self.home, root) {
                    self.fail(e.to_string());
                }
                self.forget_project(root);
            }
        }
    }

    /// A project that is closed goes from this window, with its tabs.
    pub(super) fn forget_project(&mut self, root: &Path) {
        if let Some(at) = self.store.clients.iter().position(|c| c.root == root) {
            self.store.clients.remove(at).detach();
        }
        self.store.not_opened.remove(root);
        self.state.open_projects.retain(|p| p != root);
        self.state.folded_projects.retain(|p| p != root);
        let panes = &mut self.state.panes;
        for g in &mut panes.groups {
            g.tabs.retain(|t| t.project != root);
        }
        self.drop_gone_tabs();
        let _ = self.save_state();
    }

    /// Start an agent of `harness` in `project`, or resume `session`; its
    /// tab opens when the daemon answers with its pane. Whether it was asked.
    pub fn start_agent_in_project(
        &mut self,
        project: &Path,
        harness: &str,
        account: Option<&str>,
        session: Option<&str>,
    ) -> bool {
        let Some(client) = self.client(project) else { return false };
        if let Some(sid) = session
            && let Some(row) = client.session(sid)
        {
            if row.state == weft_core::sessions::State::Running
                && let Some(pane) = row.pane
            {
                let tab = SavedPaneTab { project: project.to_path_buf(), pane };
                self.ensure_tab_in_active_pane(tab);
                let _ = self.save_state();
                return true;
            }
            if !row.resumable && row.state != weft_core::sessions::State::Running {
                self.fail(words::word("resume.nothing"));
                return false;
            }
        }
        if client.harnesses.find(harness).is_none() {
            self.fail(words::fill("desktop.no_harness", &[("harness", harness)]));
            return false;
        }
        let asked = self.client_mut(project).map(|c| c.spawn(harness, account, session));
        match asked {
            Some(Ok(_)) => true,
            Some(Err(e)) => {
                self.fail(e.to_string());
                false
            }
            None => false,
        }
    }

    /// An agent in front, with its request shown again; one that has ended,
    /// as it was, to be read and resumed.
    fn focus_or_open_agent_session(&mut self, project: &Path, session: &str, pane: Option<u32>) {
        // A team's step names its session with its app, `harness/id`: one
        // that stands in no list is read as it is.
        let (named, session) = match session.split_once('/') {
            Some((_, id)) => (Some(session), id),
            None => (None, session),
        };
        let client = self.client(project);
        // An agent with no session yet is known by its pane, and one that
        // ended here by the session its pane held.
        let held = client.and_then(|c| {
            let of = |p: &&crate::daemon::PaneView| {
                let s = p.session.as_ref();
                s.is_some_and(|s| s.session.as_deref() == Some(session))
            };
            c.panes.iter().find(of).map(|p| p.id)
        });
        let row = client.and_then(|c| c.session(session));
        let runs = row.filter(|r| r.state == weft_core::sessions::State::Running);
        let pane = match session {
            "" => pane,
            _ => held.or_else(|| runs.and_then(|r| r.pane)),
        };
        let key = row.map(|r| r.key()).or_else(|| named.map(str::to_string));
        let session = if row.is_none() { named.unwrap_or(session) } else { session };
        if let Some(pane) = pane {
            self.places.close();
            self.bring_to_front(project.to_path_buf(), pane);
            self.settle();
        } else if let Some(key) = key {
            self.read_apart(project, crate::store::Apart::Past(key));
            self.places.open(ActiveSheet::SessionDetail {
                project: project.to_path_buf(),
                session: session.to_string(),
            });
        }
    }
}
