//! What the sheets over the page do.

use super::*;

impl WeftDesktopApp {
    /// What a button of a sheet does.
    pub(in crate::app) fn sheet_act(&mut self, a: SheetAct) {
        match a {
            SheetAct::Back => self.go_back(),
            SheetAct::OpenAgent(open) => self.open_over_page(*open),
            SheetAct::SettingsTab(tab) => self.show_settings_tab(tab),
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
                self.edit_setting(key);
            }
            SheetAct::HowHard(how) => self.set_how_hard(&how),
            SheetAct::OpenChoice(key) => self.toggle(Menu::Choice(key.join("."))),
            SheetAct::StepShown(step) => {
                self.commit_setting();
                self.settings.step = step;
            }
            SheetAct::StepApp(app) => {
                self.commit_setting();
                self.settings.step_app = Some(app);
            }
            SheetAct::Choose { key, value } => {
                // A number of days picked: Custom's field goes.
                self.settings.keep_custom.take_if(|custom| *custom == key);
                self.set_setting(&key, value);
            }
            SheetAct::VoiceAdd(id) => {
                self.drop_setting();
                self.voice_act(VoiceAct::Add(id));
            }
            SheetAct::VoiceRemove(id) => self.voice_act(VoiceAct::Remove(id)),
            SheetAct::VoiceTest => self.test_voice(),
            SheetAct::VoiceNoKey => self.voice_act(VoiceAct::Key(None)),
            SheetAct::EditSetting(key) => self.edit_setting(key),
            SheetAct::CommitSetting => self.commit_setting(),
            SheetAct::DropSetting => self.drop_setting(),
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
            SheetAct::EvalOpen(key) => self.open_in_eval(key),
            SheetAct::Quote { project, words } => self.quote(&project, &words),
            SheetAct::WatchJudge { project, pane } => {
                // Over the Eval's page, which it goes back to.
                self.places.push_agent(project.clone(), pane);
                self.bring_to_front(project, pane);
            }
            SheetAct::StopEval { project, eval } => self.stop_eval(&project, &eval),
            SheetAct::Resume { project, harness, session } => {
                self.resume(&project, &harness, &session)
            }
            SheetAct::SetupAll => {
                // One update at a time: the others rest until it ends.
                if self.updating().is_none() {
                    self.forget_machine_failed(|j| j.kind != "remote");
                    self.setup_machine("all", "", "");
                }
            }
            SheetAct::PickStart { app, account: of } => self.pick_start(app, of),
            SheetAct::SignIn { app, account } => self.sign_in(&app, Whose::Account(account)),
            SheetAct::RemoveAccount { app, account } => self.remove_account(app, account),
            SheetAct::EndSignIn => self.end_sign_in(),
            SheetAct::SetupRun { target, account } => self.run_setup(&target, &account),
            SheetAct::TryAgain { project, then } => self.try_again(&project, then),
            SheetAct::SkipAdd { project, file, line } => {
                if let Some(c) = self.client_mut(&project) {
                    let _ = c.skip_add(&file, &line);
                }
            }
            // The window asks the system for the program, then calls `locate`.
            SheetAct::Locate(_) => {}
            // The window opens it in the browser.
            SheetAct::OpenGuide(_) => {}
            SheetAct::RemoteOn
            | SheetAct::RemoteOff
            | SheetAct::RemotePick(_)
            | SheetAct::RemoteUse
            | SheetAct::RemoteLook
            | SheetAct::RemoteSignIn
            | SheetAct::RemoteCancel
            | SheetAct::RemoteChangeTunnel
            | SheetAct::AskRemoveDevice { .. }
            | SheetAct::RemoveDevice(_) => self.remote_sheet_act(a),
        }
    }

    /// What `open` opens goes over the page it was opened from: an agent, or an
    /// ended session's own page.
    fn open_over_page(&mut self, open: Action) {
        let under = self.places.clone();
        self.act(open);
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

    /// Another tab of Settings, with what it asks of the machine.
    fn show_settings_tab(&mut self, tab: crate::action::SettingsTab) {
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

    /// How hard an Eval's readers think, set for each of them.
    fn set_how_hard(&mut self, how: &str) {
        let effort = match how {
            "quick" => Some(serde_json::json!("low")),
            "thorough" => Some(serde_json::json!("high")),
            _ => Some(serde_json::json!(weft_core::eval_stages::BALANCED)),
        };
        for role in weft_core::eval_stages::DEBATE_ROLES {
            let key = ["eval", "debate", role, "effort"].map(String::from);
            self.set_setting(&key, effort.clone());
        }
    }

    /// The speech service tried, as it is typed.
    fn test_voice(&mut self) {
        if self.settings.editing.as_ref().is_some_and(|k| k[0] == "voice") {
            self.commit_setting();
        }
        self.voice_act(VoiceAct::Test);
    }

    /// A setting's field, open with what is set now.
    fn edit_setting(&mut self, key: Vec<String>) {
        let now = self.field_now(&key);
        self.settings.field.set_text(&now);
        self.settings.editing = Some(key);
        self.typing.focus = Focus::Setting;
    }

    /// What was typed for a setting is kept, and its field closes.
    fn commit_setting(&mut self) {
        let Some(key) = self.settings.editing.take() else {
            self.typing.focus = self.rest();
            return;
        };
        let text = self.settings.field.text().trim().to_string();
        if key[0] == "voice" {
            return self.voice_typed(key, text);
        }
        self.typing.focus = self.rest();
        if let ["accounts", app, of] = key.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            return self.account_named(app, of, &text);
        }
        // A number of days is a number, or nothing: the default.
        if crate::sheets::days_of(&key).is_some() {
            if let Ok(days) = text.parse::<u64>() {
                self.set_setting(&key, Some(serde_json::json!(days)));
            } else if text.is_empty() {
                self.set_setting(&key, None);
            }
            return;
        }
        if key[0] == "steps" && text == self.field_now(&key) {
            return;
        }
        // With no command, a step sends its rules alone.
        let command = key[0] == "steps" && key[2] == "commands";
        let value = (command || !text.is_empty()).then(|| serde_json::json!(text));
        self.set_setting(&key, value);
    }

    /// A stage of the Eval shown opens, or its item's lines or reads.
    fn open_in_eval(&mut self, key: String) {
        let Some(ActiveSheet::EvalView { project, eval, at }) = self.places.page_mut() else {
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

    /// A running Eval asked to stop.
    fn stop_eval(&mut self, project: &Path, eval: &str) {
        let about = String::new();
        let working = Working { doing: Doing::Preparing, about, work: None };
        if let Some(c) = self.client_mut(project) {
            match c.act("stop", None, None, Some(eval)) {
                Ok(id) => c.owed_for(id, Then::Working(working)),
                Err(e) => self.fail(e.to_string()),
            }
        }
    }

    /// An account taken off its app, once the person says yes.
    fn remove_account(&mut self, app: String, account: String) {
        let row = self.setup_view().and_then(|v| v.row(&app)?.account(&account));
        let Some(name) = row.map(|a| a.name.clone()) else { return };
        let yes = SheetAct::RemoveAccount { app: app.clone(), account: account.clone() };
        if !self.asks_first("remove_account", &[("account", &name)], yes) {
            self.setup_machine("account_remove", &app, &account);
        }
    }

    /// One app's setup step, unless an update runs.
    fn run_setup(&mut self, target: &str, account: &str) {
        if self.updating().is_none() {
            self.forget_machine_failed(|j| {
                j.kind != "remote" && j.on.harness.as_deref() == Some(target)
            });
            self.setup_machine("run", target, account);
        }
    }

    /// An ended session goes on, in its agent's place.
    fn resume(&mut self, project: &Path, harness: &str, session: &str) {
        if self.start_agent_in_project(project, harness, None, Some(session)) {
            self.places.close();
            self.history_of = None;
        }
    }

    /// The app, and its account, a new agent is to start with.
    fn pick_start(&mut self, app: String, of: Option<String>) {
        self.drop_setting();
        if let Some(ActiveSheet::Start { harness, account, .. }) = self.places.page_mut() {
            (*harness, *account) = (Some(app), of);
        }
    }

    /// What was typed for a setting is let go.
    fn drop_setting(&mut self) {
        if self.settings.editing.take().is_some() {
            self.typing.focus = self.rest();
        }
    }

    /// What a dialog's yes waits for: an Eval opening, an Eval stopping, or
    /// a send, with what it is about.
    pub(super) fn resolving(&self, project: &Path, staged: &crate::daemon::Staged) -> Working {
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
    pub(super) fn try_again(&mut self, project: &Path, then: Then) {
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

    /// An app's own login, in a terminal under Settings.
    pub(in crate::app) fn sign_in(&mut self, harness: &str, whose: Whose) {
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
    pub(super) fn account_named(&mut self, app: &str, of: &str, name: &str) {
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

    pub(super) fn end_sign_in(&mut self) {
        let links = self.store.clients.iter_mut().chain(&mut self.store.own_link);
        for c in links.filter(|c| c.sign_in.is_some()) {
            let _ = c.end_sign_in();
        }
    }

    /// A setup act, asked once of the machine; said when it cannot be.
    pub(super) fn setup_machine(&mut self, act: &str, harness: &str, account: &str) {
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
}
