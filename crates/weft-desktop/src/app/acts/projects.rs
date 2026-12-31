//! A project opened, closed or forgotten, and an agent started in it.

use super::*;

impl WeftDesktopApp {
    pub(super) fn tree_act(&mut self, a: TreeAct) {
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
                if let Err(e) = crate::app::unlist(&self.home, root) {
                    self.fail(e.to_string());
                }
                self.forget_project(root);
            }
        }
    }

    /// A project that is closed goes from this window, with its tabs.
    pub(in crate::app) fn forget_project(&mut self, root: &Path) {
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
    pub(super) fn focus_or_open_agent_session(
        &mut self,
        project: &Path,
        session: &str,
        pane: Option<u32>,
    ) {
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
