//! What the panes, their tabs and the microphone do.

use super::*;

impl WeftDesktopApp {
    /// What a tab, a pane's own buttons or a message's field does.
    pub(super) fn pane_act(&mut self, a: PaneAct) {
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
                self.laid_out(done)
            }
            PaneAct::SplitDown(g) => {
                let done = split_pane_down(&mut self.state.panes, g);
                self.laid_out(done)
            }
            PaneAct::MoveTabNext(g) => {
                let done = move_tab_to_next_pane(&mut self.state.panes, g);
                self.laid_out(done)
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
            PaneAct::SelectTab { group, tab } => self.select_tab(group, tab),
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
            PaneAct::SendMessage => self.send_message(),
        }
    }

    /// A tab in front of its pane, and its pane with the keyboard.
    fn select_tab(&mut self, group: usize, tab: usize) {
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

    /// The message in the field, with its files, sent to the agent in front.
    fn send_message(&mut self) {
        // Its question is answered first, and what is said is read.
        if self.front_agent().is_some_and(|(_, s)| !s.asks.is_empty()) || self.speaks_here() {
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
                self.spoke = Some((tab.project.clone(), tab.pane));
                if let Some(t) = self.talks.get_mut(&(tab.project, tab.pane)) {
                    t.added.clear();
                }
            }
        }
        self.message_changed();
    }

    /// A side pane that lies over its agent's conversation closes as the agent
    /// asks something, so the request is not under it. Opened again, it stays.
    pub(in crate::app) fn uncover_requests(&mut self) {
        let panes = &self.state.panes;
        let wide = crate::panes_view::pane_width(panes, self.panes_width());
        let asked = |g: &weft_core::state::SavedTabGroup| {
            let tab = g.tabs.get(g.active_tab.min(g.tabs.len().saturating_sub(1)))?;
            let ask = self.client(&tab.project)?.agent(tab.pane)?.asks.first()?;
            crate::panes_view::side_covers(&self.files, tab, wide)
                .then(|| (tab.project.clone(), tab.pane, ask.id))
        };
        let now: Vec<_> = panes.groups.iter().map(asked).collect();
        let was = std::mem::replace(&mut self.covered, now);
        let mut closed = false;
        for (i, (group, now)) in self.state.panes.groups.iter_mut().zip(&self.covered).enumerate() {
            if now.is_some() && was.get(i) != Some(now) {
                closed |= std::mem::take(&mut group.side);
            }
        }
        if closed {
            let _ = self.save_state();
        }
    }

    /// The panes laid out anew are kept, or why they were not is said.
    fn laid_out(&mut self, done: Result<(), &'static str>) {
        match done {
            Ok(()) => {
                let _ = self.save_state();
            }
            Err(key) => self.fail(words::word(key)),
        }
    }

    pub(super) fn voice_act(&mut self, act: VoiceAct) {
        let sent =
            self.machine_link_mut().map(|c| c.tell(weft_proto::Call::Voice(act), Then::Refusal));
        if let Some(Err(e)) = sent {
            self.fail(e.to_string());
        }
    }

    pub(super) fn close_tab(&mut self, group: usize, tab: usize) {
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
    pub(super) fn leave_closed(&mut self, was: Option<(PathBuf, u32)>) {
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
    pub(super) fn team_of_pane(
        &self,
        (project, pane): &(PathBuf, u32),
    ) -> Option<(PathBuf, String)> {
        let views = &self.client(project)?.weaves;
        Some((project.clone(), crate::team::pane_of(views, *pane)?.0))
    }
}
