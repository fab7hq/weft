//! What the bars under a conversation do.

use super::*;

impl WeftDesktopApp {
    /// A Seal's question is shown: its time counts from now, and one that
    /// takes words has them back in its field. The field is open, and takes
    /// the keyboard, with words in it or with no reading to pick instead.
    pub(in crate::app) fn show_seal_question(&mut self) {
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
    pub(super) fn seal_asking_mut(
        &mut self,
    ) -> Option<(&mut crate::app::SealAsking, &mut TextField)> {
        match &mut self.dialogs.bar {
            BottomBarState::SealDisposition { questions: SealQuestions::Asking(a), .. } => {
                Some((a, &mut self.typing.seal_words))
            }
            _ => None,
        }
    }

    /// What a button of the bar does, and of the Eval's and the Seal's dialogs
    /// that take its place.
    pub(super) fn bar_act(&mut self, a: BarAct) {
        match a {
            BarAct::Proceed => self.say_yes(),
            BarAct::Cancel => {
                self.dialogs.bar = BottomBarState::None;
                self.leave_seal_words();
            }
            BarAct::SealAnswer(answer) => self.answer_seal(&answer),
            BarAct::SealReading(n) => self.pick_seal_reading(n),
            BarAct::SealNext => self.next_seal_question(),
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
                self.resolve(&project, &pending, answer)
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
                self.confirm_seal(&project, eval, &disposition, reason.as_deref())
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

    /// The person said yes: what was asked first is done.
    fn say_yes(&mut self) {
        let sure = std::mem::replace(&mut self.dialogs.bar, BottomBarState::None);
        if let BottomBarState::Sure { yes, .. } = sure {
            self.dialogs.confirmed = true;
            self.dispatch(*yes);
            self.dialogs.confirmed = false;
        }
    }

    /// The keyboard leaves the Seal's words field, if it was there.
    fn leave_seal_words(&mut self) {
        if self.typing.focus == Focus::SealWords {
            self.typing.focus = self.rest();
        }
    }

    /// An answer picked to the Seal's question shown. Picking one sends nothing:
    /// only Seal does.
    fn answer_seal(&mut self, answer: &str) {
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
            if a.answering.answer(answer, None, ms) {
                words.set_text("");
            }
        }
        self.leave_seal_words();
    }

    /// One of the readings the question offers, picked as its words.
    fn pick_seal_reading(&mut self, n: usize) {
        if let Some((a, words)) = self.seal_asking_mut() {
            let ms = a.shown.elapsed().as_millis() as u64;
            let reading = a.answering.shown().and_then(|q| q.readings().get(n).cloned());
            if let Some(r) = reading
                && a.answering.answer("words", Some(&r), ms)
            {
                words.set_text("");
            }
        }
        self.leave_seal_words();
    }

    /// The next question, once the one shown has its answer; words typed for it
    /// are taken.
    fn next_seal_question(&mut self) {
        let moved = self.seal_asking_mut().is_some_and(|(a, words)| {
            let ms = a.shown.elapsed().as_millis() as u64;
            let at = a.answering.at;
            let takes_words = a.answering.shown().is_some_and(|q| q.answers().contains(&"words"));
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

    /// A yes or a no to what an agent asked to do.
    fn resolve(&mut self, project: &Path, pending: &str, answer: Answer) {
        let yes = answer != Answer::No;
        let staged =
            self.client(project).and_then(|c| c.waiting.iter().find(|s| s.id == pending)).cloned();
        // A yes waits on the machine, and says what for until it is done.
        let working = staged.as_ref().filter(|_| yes).map(|s| self.resolving(project, s));
        // Declined, its words are the person's again.
        let words = staged.as_ref().filter(|s| !yes && !s.payload.is_empty());
        let then = words.map_or(Then::Refusal, |s| Then::Draft { pane: s.pane });
        let resolved = self.client_mut(project).map(|c| {
            let call = c.resolve(pending, yes, then);
            if let (Ok(id), Some(w)) = (&call, working) {
                c.owed_for(*id, Then::Working(w));
            }
            call
        });
        if let Some(Err(e)) = resolved {
            self.fail(e.to_string());
        }
    }

    /// The Seal goes with every answer, or not at all: never while its
    /// questions are read or one waits for an answer.
    fn confirm_seal(
        &mut self,
        project: &Path,
        eval: String,
        disposition: &str,
        reason: Option<&str>,
    ) {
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
        let about = self.sealed(project, &eval).title;
        let decision = weft_core::tree::decision(disposition);
        let about = if about.is_empty() { decision } else { format!("{about} · {decision}") };
        if let Some(c) = self.client_mut(project)
            && let Ok(id) = c.seal(&eval, disposition, reason, answers, note)
        {
            c.owed_for(id, Then::Sealed { eval, about });
        }
        // The Eval's page stays, and says what was decided.
        self.dialogs.bar = BottomBarState::None;
        self.leave_seal_words();
    }
}
