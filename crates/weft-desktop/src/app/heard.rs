//! What the daemon says, taken into what is on screen.

use serde_json::Value;

use super::*;

impl WeftDesktopApp {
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
            self.uncover_requests();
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
    pub(super) fn tick(&mut self, now: std::time::Instant) -> bool {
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

    /// Since when each harness's step has been running, as the daemon says.
    pub(super) fn note_running(&mut self) {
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
    pub(super) fn offer_updates(&mut self) {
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
    pub(super) fn offer_allow(&mut self) {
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
    pub(super) fn take_answer(&mut self, root: &Path, a: Answered) {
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

    /// What an answer was for, done now it has come.
    pub(super) fn answered(&mut self, root: &Path, a: Answered) {
        // A refusal is said in a few words, by its code.
        let said = words::refused(&a.code);
        // What opens by its answer opens only where it was asked: the person
        // who went elsewhere stays there.
        let from = a.act.as_deref().and_then(|id| self.acts.sent_as(id)).map(|a| a.from.clone());
        let here = from.is_none_or(|from| from == self.here());
        if a.code == "settings_review" {
            return self.settings_to_see(root, &a.then, here);
        }
        match (a.then, a.answer) {
            (Then::Started { .. }, Ok(v)) => self.agent_started(root, &v, here),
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
            (Then::Commits { eval }, Ok(v)) => self.offer_commits(root, eval, &v),
            (Then::Commits { .. }, Err(_)) => self.fail(said),
            (Then::Questions { eval }, answer) => {
                self.take_questions(root, &eval, answer.map_err(|_| said))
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

    /// No Eval starts until the person has seen what stops with projects'
    /// own settings: Settings says it, or the bar when they are elsewhere
    /// by now.
    fn settings_to_see(&mut self, root: &Path, then: &Then, here: bool) {
        if let Then::Working(w) = then {
            self.eval_opened(root, w.work.as_deref(), None);
        }
        if here {
            self.places.push(ActiveSheet::Settings { tab: crate::action::SettingsTab::Eval });
            self.want_settings();
        } else {
            self.fail(words::refused("settings_review"));
        }
    }

    /// A started agent's tab, in front where it was asked for, else behind.
    fn agent_started(&mut self, root: &Path, v: &Value, here: bool) {
        if let Some(pane) = v["pane"].as_u64() {
            let tab = SavedPaneTab { project: root.to_path_buf(), pane: pane as u32 };
            match here {
                true => self.ensure_tab_in_active_pane(tab),
                false => self.add_tab_behind(tab),
            }
            let _ = self.save_state();
        }
    }

    /// Undo opens on what it read: where the work started is picked.
    fn offer_commits(&mut self, root: &Path, eval: String, v: &Value) {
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

    /// The Seal asks what its Eval left, one at a time; with none, or none
    /// that could be read, it goes as it always has.
    fn take_questions(&mut self, root: &Path, eval: &str, answer: Result<Value, &str>) {
        if let BottomBarState::SealDisposition { project, eval: e, questions, note, .. } =
            &mut self.dialogs.bar
            && project == root
            && e == eval
            && *questions == SealQuestions::Reading
        {
            let asked: Vec<weft_core::seal_questions::Question> = match answer {
                Ok(v) => {
                    *note = NoteOn::read(&v["git"]).map(|on| (on, false));
                    serde_json::from_value(v["questions"].clone()).unwrap_or_default()
                }
                Err(said) => {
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

    /// Tell, once, of each agent that started waiting for the person and is
    /// not the one in front, in a project that tells.
    pub(super) fn notice_waiting(&mut self) {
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
}
