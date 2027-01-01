//! The element tree, and which of its buttons wait or are off.

use super::*;

/// What several parts of the window show, worked out once for a draw.
struct Shown {
    projects: Vec<Listed>,
    harnesses: Harnesses,
    /// What this machine is called.
    machine: String,
    /// The page Back leads to, by name.
    back: Option<String>,
}

/// Under everything: a click nothing else takes closes the popovers, and
/// each popover, a pane's layout menu among them, is drawn over it.
fn popover_backdrop() -> Element {
    div()
        .layer("popover backdrop")
        .on_click(crate::action::WindowAct::ClosePopovers)
        .style("position", "absolute")
        .style("inset", "0")
}

impl WeftDesktopApp {
    /// What the tree's TEAMS show as open: a team, or New team in a
    /// project.
    pub(super) fn tree_team(&self) -> crate::tree_view::TeamShown<'_> {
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
    pub(super) fn is_awaited(&self, c: &ProjectClient) -> bool {
        !c.is_connected() && (c.lost.is_some() || !self.store.not_opened.contains_key(&c.root))
    }

    /// The window as it stands: its header, the page or the panes with what
    /// is beside and over them, and the bar at its foot.
    pub(super) fn drawn(&self) -> Element {
        let shown = Shown {
            projects: self.tree_projects(),
            harnesses: self.harnesses(),
            machine: self.machine_name(),
            back: self.back_name(),
        };
        let notices = self.notices_of(&shown.projects);
        // The Seal's questions and its review take the window's body.
        let sealed = match &self.dialogs.bar {
            BottomBarState::SealDisposition { project, eval, .. } => {
                Some(self.sealed(project, eval))
            }
            _ => None,
        };
        let seal = self.seal_page(sealed.as_ref());
        let beside = if seal.is_none() { self.list_beside(&shown) } else { None };
        let page = self.with_not_known(seal.unwrap_or_else(|| self.page_or_panes(&shown)));

        let body = div()
            .layer("body")
            .self_stretch()
            .flex_1()
            .flex_row()
            .items_center()
            .style("position", "relative")
            .children(self.popover_open().then(popover_backdrop))
            .children(beside)
            .child(page)
            .children(self.popover(&notices));
        let working = self.working();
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
            .child(self.header(&shown.machine, &notices))
            .child(body)
            .child(render_bottom_bar(&BottomBarProps {
                machine: &shown.machine,
                state: &self.dialogs.bar,
                clients: &self.store.clients,
                working: working.as_ref(),
                failed: self.acts.failed.as_deref(),
                eval: self.eval_dialog(),
                sealed: sealed.as_ref(),
            }))
            .children(self.tab_menu())
    }

    /// Whether a popover is open: a click nothing else takes closes it, and
    /// a file's page hides under it.
    fn popover_open(&self) -> bool {
        !matches!(self.dialogs.menu, None | Some(Menu::Reader(_) | Menu::Choice(_)))
    }

    /// The window's header.
    fn header(&self, machine: &str, notices: &[crate::notices::Notice]) -> Element {
        render_header(&HeaderProps {
            machine: machine.to_string(),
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
        })
    }

    /// The Seal being made, its questions asked one at a time, over all the
    /// rest.
    fn seal_page(&self, of: Option<&crate::seal_dialog::Sealed>) -> Option<Element> {
        let BottomBarState::SealDisposition {
            project,
            eval,
            selected,
            reason,
            questions: SealQuestions::Asking(asking),
            note,
        } = &self.dialogs.bar
        else {
            return None;
        };
        let words = self.typing.seal_words.text();
        Some(crate::seal_dialog::render(&crate::seal_dialog::SealProps {
            of: of?,
            note: note.as_ref(),
            project,
            eval,
            picked: (selected, reason.as_deref()),
            asking,
            words,
            words_open: self.typing.focus == Focus::SealWords || !words.trim().is_empty(),
        }))
    }

    /// The tree of projects, or one's History in its place, while the window
    /// has room for it.
    fn list_beside(&self, shown: &Shown) -> Option<Element> {
        let settings = matches!(self.places.page(), Some(ActiveSheet::Settings { .. }));
        let list = self.state.settings.sidebar_open || !self.list_hides();
        if !list || shown.projects.is_empty() || settings {
            return None;
        }
        // A sheet over the panes is what is shown, not the tab behind it.
        let front = self.active_tab().filter(|_| self.places.page().is_none());
        Some(match self.history() {
            Some(client) => crate::history::render(&crate::history::HistoryProps {
                client,
                query: self.typing.search.text(),
                searching: self.typing.focus == Focus::Search,
                shown: self.places.page(),
            }),
            None => render_tree(&TreeProps {
                projects: &shown.projects,
                selection: self.selection.as_ref(),
                search_query: self.typing.search.text(),
                searching: self.typing.focus == Focus::Search,
                harnesses: &shown.harnesses,
                turbo: self.turbo(),
                clients: &self.store.clients,
                project_menu: match &self.dialogs.menu {
                    Some(Menu::Project(p)) => Some(p),
                    _ => None,
                },
                team: self.tree_team(),
                front: front.as_ref().map(|t| (t.project.as_path(), t.pane)),
            }),
        })
    }

    /// The page open, or the panes when none is.
    fn page_or_panes(&self, shown: &Shown) -> Element {
        let (making, sub_agents) = (self.making_panes(), self.sub_agents());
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
            covered: self.popover_open() && !matches!(self.dialogs.menu, Some(Menu::Foot(_))),
        };
        if let Some(sheet) = self.places.page() {
            return self.page(sheet, shown, &panes);
        }
        let workspace = render_panes_workspace(&panes);
        match &shown.back {
            Some(name) => crate::gpui::div()
                .flex_1()
                .self_stretch()
                .flex_col()
                .child(crate::sheets::back_line("pane back", name, crate::action::SheetAct::Back))
                .child(workspace),
            None => workspace,
        }
    }

    /// The page open over the panes.
    fn page(&self, sheet: &ActiveSheet, shown: &Shown, panes: &PanesProps) -> Element {
        let not_ready = |h: &str| self.not_ready(h);
        let coach = self.coach_shown().map(|_| words::word("team.coach_name"));
        let eval_head = match sheet {
            ActiveSheet::EvalView { project, eval, .. } => self.eval_head(project, eval),
            _ => None,
        };
        render_sheet(&SheetProps {
            sheet,
            projects: &shown.projects,
            clients: &self.store.clients,
            own_link: self.store.own_link.as_ref(),
            setup: self.setup_view(),
            not_ready: &not_ready,
            harnesses: &shown.harnesses,
            bottom_bar: &self.dialogs.bar,
            remote_pick: self.settings.remote_pick.as_deref(),
            copied: self.files.copied.as_deref(),
            back: shown.back.as_deref(),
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
            machine: &shown.machine,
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
                Some(name) => crate::panes_view::talk_in_front(panes, name),
                None => self.past_talk(),
            },
            files: &self.files,
            file_under: self.past_shown().map_or(crate::files::SHEET, |(_, n, _)| n),
            covered: panes.covered,
        })
    }

    /// The page, under a note of the act nothing is known of, if one is.
    fn with_not_known(&self, page: Element) -> Element {
        let Some(act) = &self.acts.not_known else { return page };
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
        div().flex_1().self_stretch().style("min-width", "0").flex_col().children([note, page])
    }

    /// What the bell or the window's menu opened, over the page.
    fn popover(&self, notices: &[crate::notices::Notice]) -> Vec<Element> {
        match self.dialogs.menu {
            Some(Menu::Notices) => {
                // What is under the list is dim while it is open.
                let dim =
                    div().style("position", "absolute").style("inset", "0").bg(palette::SCRIM);
                vec![dim.layer("notifications dim"), crate::notices::render(notices)]
            }
            Some(Menu::Window) => vec![render_menu_popover(&MenuProps {
                turbo: self.turbo(),
                start_at_login: self.links().any(|c| c.start_at_login),
                remote: self.links().find_map(|c| c.remote.as_ref()),
                heard: self.links().any(|c| c.is_connected()),
                updates: self.updates_available_count(),
            })],
            _ => Vec::new(),
        }
    }

    /// A tab's right-click menu, at the pointer, over everything.
    fn tab_menu(&self) -> Option<Element> {
        let Some(Menu::Tab(m)) = &self.dialogs.menu else { return None };
        let tabs = &self.state.panes.groups.get(m.group)?.tabs;
        let tab = tabs.get(m.tab)?;
        let client = self.client(&tab.project)?;
        Some(crate::panes_view::render_tab_menu(m, tabs.len(), client, tab.pane))
    }

    /// Every act still to be answered, by its link.
    pub(crate) fn owed_acts(&self) -> HashSet<(PathBuf, String)> {
        self.links().flat_map(|c| c.owed_acts().map(|a| (c.root.clone(), a.clone()))).collect()
    }

    /// Whether an act goes on: one of its calls is owed, or a job one of them
    /// began still runs.
    pub(super) fn works(&self, act: &Act) -> bool {
        let on = |root: &PathBuf, id: &str| {
            self.links().filter(|c| c.root == *root).any(|c| c.works(id))
        };
        act.ids.iter().any(|(root, id)| on(root, id))
    }

    /// Acts whose work is over are at rest.
    pub(crate) fn settle_acts(&mut self) {
        let mut acts = std::mem::take(&mut self.acts);
        acts.settle(|a| self.works(a));
        self.acts = acts;
    }

    /// What an action is on, as the window stands.
    pub(crate) fn acts_on(&self, action: &Action) -> On {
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
    pub(super) fn waits(&self, action: &Action) -> Waits {
        match self.acts.of(action, &self.acts_on(action)) {
            Some(a) if a.stands == Stands::Works && self.works(a) => Waits::Since(a.since),
            Some(Act { stands: Stands::Refused(why), .. }) => Waits::Refused(why.clone()),
            _ => Waits::No,
        }
    }

    /// Each button whose act still works waits: unchanged for a moment,
    /// then a bar under its word, and never a second press. A refusal is said
    /// beside it.
    pub(super) fn bind_acting(&self, el: &mut Element, now: std::time::Instant) {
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
