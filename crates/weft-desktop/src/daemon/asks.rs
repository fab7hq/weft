//! What the desktop asks of the daemon.

use super::*;

impl ProjectClient {
    /// Something for the agent in this pane.
    pub fn session_act(&mut self, pane: u32, verb: weft_proto::SessionVerb) -> Result<u64> {
        self.tell(Call::Session { pane, verb }, Then::Refusal)
    }

    /// A dialog staged, in the place of the one with its id, which the
    /// daemon says again once what it shows has moved.
    pub(super) fn stage(&mut self, staged: Staged) {
        match self.waiting.iter_mut().find(|w| w.id == staged.id) {
            Some(w) => *w = staged,
            None => self.waiting.push(staged),
        }
    }

    /// Write the line a finding proposed; once while it is being written.
    pub fn skip_add(&mut self, file: &str, line: &str) -> Result<Option<u64>> {
        let then = Then::SkipAdd { file: file.to_string(), line: line.to_string() };
        if self.owes(&then) {
            return Ok(None);
        }
        self.skip_refused = None;
        let call = Call::SkipAdd { file: file.to_string(), line: line.to_string() };
        self.tell(call, then).map(Some)
    }

    /// Search the earlier sessions for `q` through the daemon, among them
    /// all; nothing to search for drops what was found.
    pub fn search_earlier(&mut self, q: &str) {
        let q = q.trim();
        if q.is_empty() || self.earlier == 0 {
            self.earlier_found = None;
            return;
        }
        if self.earlier_found.as_ref().is_some_and(|f| f.q == q) {
            return;
        }
        let mut found = crate::earlier::Pages::new(q);
        let after = found.restart();
        self.earlier_found = Some(found);
        self.read_sessions(q.to_string(), after);
    }

    /// A page more of the earlier sessions, or of what the search found.
    pub fn more_earlier(&mut self, found: bool) {
        let pages = if found { self.earlier_found.as_mut() } else { Some(&mut self.earlier_rows) };
        if let Some(pages) = pages {
            let (q, after) = (pages.q.clone(), pages.more());
            self.read_sessions(q, after);
        }
    }

    /// The read of earlier sessions that failed, or of what the search
    /// found, sent again.
    pub fn earlier_again(&mut self, found: bool) {
        let pages = if found { self.earlier_found.as_mut() } else { Some(&mut self.earlier_rows) };
        if let Some(pages) = pages {
            let (q, after) = (pages.q.clone(), pages.again());
            self.read_sessions(q, after);
        }
    }

    /// The pages of earlier sessions a search for `q` reads, or every
    /// earlier session's when `q` is empty.
    pub(super) fn earlier_pages(&mut self, q: &str) -> Option<&mut crate::earlier::Pages> {
        if q.is_empty() {
            Some(&mut self.earlier_rows)
        } else {
            self.earlier_found.as_mut().filter(|f| f.q == q)
        }
    }

    /// Read the page of earlier sessions after `after`, when one is to be
    /// read, for the pages a search for `q` reads.
    pub(super) fn read_sessions(&mut self, q: String, after: Option<crate::earlier::After>) {
        let Some(after) = after else { return };
        let call = Call::Read {
            what: "sessions".into(),
            unit: String::new(),
            pane: None,
            before: None,
            after,
            q: (!q.is_empty()).then(|| q.clone()),
        };
        let id = self.tell(call, Then::Sessions { q: q.clone() }).ok();
        if let Some(pages) = self.earlier_pages(&q) {
            pages.sent(id);
        }
    }

    /// Start a new agent (or resume `session`); its pane comes in the answer.
    pub fn spawn(
        &mut self,
        harness: &str,
        account: Option<&str>,
        session: Option<&str>,
    ) -> Result<u64> {
        let (name, session_id) = (harness.to_string(), session.map(str::to_string));
        let account = account.map(str::to_string);
        let call = Call::StartSession { harness: name, session: session_id, folder: None, account };
        let then =
            Then::Started { harness: harness.to_string(), session: session.map(str::to_string) };
        self.tell(call, then)
    }

    pub fn input(&mut self, pane: u32, bytes: &[u8]) -> Result<()> {
        if let Some(p) = self.view_mut(pane) {
            p.scroll_to_bottom();
        }
        self.send(Call::Input { pane, bytes: bytes.to_vec() }).map(|_| ())
    }

    /// A message the person wrote, for the agent in this pane.
    pub fn say(
        &mut self,
        pane: u32,
        text: &str,
        step: Option<Step>,
        files: Vec<PathBuf>,
    ) -> Result<()> {
        if let Some(p) = self.view_mut(pane) {
            p.scroll_to_bottom();
        }
        let text = text.to_string();
        let verb =
            weft_proto::SessionVerb::Prompt { text: text.clone(), step, files: files.clone() };
        self.tell(Call::Session { pane, verb }, Then::Said { pane, text, step, files }).map(|_| ())
    }

    /// Give `pane` the size its place on screen holds, telling the daemon
    /// once per size.
    pub fn resize(&mut self, pane: u32, rows: u16, cols: u16) -> Result<()> {
        if let Some(p) = self.view_mut(pane) {
            p.resize(rows, cols);
        }
        if self.told.get(&pane) == Some(&(rows, cols)) {
            return Ok(());
        }
        self.send(Call::Resize { pane, rows, cols })?;
        self.told.insert(pane, (rows, cols));
        Ok(())
    }

    pub fn close_pane(&mut self, pane: u32) -> Result<()> {
        self.tell(Call::CloseAgent { pane }, Then::Refusal).map(|_| ())
    }

    /// One of the machine's settings set, or taken out; every client is told
    /// the settings that follow.
    pub fn set_config(&mut self, key: &[impl AsRef<str>], value: Option<Value>) -> Result<u64> {
        let key = key.iter().map(|k| k.as_ref().to_string()).collect();
        self.tell(Call::ConfigSet { scope: "machine".into(), key, value }, Then::Refusal)
    }

    /// The machine's turbo, as `config.toml` says: off until it is turned on.
    pub fn machine_turbo(&self) -> bool {
        self.config.as_ref().and_then(|c| c["machine"]["turbo"].as_bool()).unwrap_or(false)
    }

    /// Notifications opened or cleared here, gone on every device.
    pub fn put_away(&mut self, notices: Vec<(String, i64)>) -> Result<u64> {
        self.tell(Call::PutAway { notices }, Then::Refusal)
    }

    pub fn set_start_at_login(&mut self, on: bool, program: &str, path: &str) -> Result<u64> {
        let call = Call::StartAtLogin { on, program: program.to_string(), path: path.to_string() };
        self.tell(call, Then::Refusal)
    }

    pub fn act(
        &mut self,
        act: &str,
        unit: Option<&str>,
        text: Option<&str>,
        eval: Option<&str>,
    ) -> Result<u64> {
        let call = Call::Act {
            act: act.to_string(),
            unit: unit.map(str::to_string),
            text: text.map(str::to_string),
            eval: eval.map(str::to_string),
            draft: None,
        };
        self.tell(call, Then::Refusal)
    }

    /// One of a team's verbs, from the person: never a lead's.
    pub fn weave(&mut self, verb: weft_proto::WeaveVerb, name: &str) -> Result<u64> {
        use weft_proto::WeaveVerb as V;
        let (said, pane) = match &verb {
            V::Start { .. } => ("start", None),
            V::Stop { .. } => ("stop", None),
            V::StopTest { .. } => ("stop_test", None),
            V::Make { .. } => ("make", None),
            V::Test { .. } => ("test", None),
            V::Apply { pane, .. } => ("apply", Some(*pane)),
            V::Delete { .. } => ("delete", None),
            V::Run { .. } => ("run", None),
            _ => ("other", None),
        };
        let then = Then::Weave { name: name.to_string(), verb: said, pane };
        self.tell(Call::Weave { pane: None, token: None, verb }, then)
    }

    /// Seal the work an Eval judged, as decided in the Seal's dialog, with
    /// the person's answers to the Eval's questions, when it asked any, and
    /// a Git note when they ticked it.
    pub fn seal(
        &mut self,
        eval: &str,
        disposition: &str,
        reason: Option<&str>,
        answers: Option<Vec<weft_core::ask::SealAnswer>>,
        git_note: bool,
    ) -> Result<u64> {
        let call = Call::Act {
            act: "seal".into(),
            unit: None,
            text: Some(disposition.to_string()),
            eval: Some(eval.to_string()),
            draft: Some(weft_core::ask::Draft {
                reason: reason.map(str::to_string),
                answers,
                git_note,
            }),
        };
        self.tell(call, Then::Refusal)
    }

    /// Read `what` of `unit` (or of `pane`), once: asked again only after the
    /// last one is answered.
    pub fn read(&mut self, what: &str, unit: &str, pane: Option<u32>, then: Then) -> Result<()> {
        if self.owes(&then) {
            return Ok(());
        }
        // What was read before may no longer hold: nothing is shown until it is read again.
        self.read.remove(&then);
        self.refused.remove(&then);
        let call = Call::Read {
            what: what.to_string(),
            unit: unit.to_string(),
            pane,
            before: None,
            after: None,
            q: None,
        };
        self.tell(call, then).map(|_| ())
    }

    /// Read a pane's conversation, or a `session`'s that no pane holds: its
    /// newest page, the page before `before`, or what was added after
    /// `after`; once, until answered.
    pub fn conversation(
        &mut self,
        pane: u32,
        whose: Option<crate::store::Apart>,
        before: Option<String>,
        after: Option<String>,
    ) -> Result<()> {
        let then =
            if before.is_some() { Then::Older { pane } } else { Then::Conversation { pane } };
        if self.owes(&then) {
            return Ok(());
        }
        use crate::store::Apart;
        let (what, pane, unit) = match whose {
            None => ("conversation", Some(pane), String::new()),
            Some(Apart::Past(key)) => ("conversation", None, key),
            Some(Apart::Child { pane, id }) => ("child", Some(pane), id),
        };
        let call = Call::Read { what: what.to_string(), pane, unit, before, after, q: None };
        self.tell(call, then).map(|_| ())
    }

    /// Read `what` of `unit` again, keeping what was read before until the
    /// answer comes: for what moves while it is shown.
    pub fn reread(&mut self, what: &str, unit: &str, then: Then) -> Result<()> {
        if self.owes(&then) {
            return Ok(());
        }
        let call = Call::Read {
            what: what.to_string(),
            unit: unit.to_string(),
            pane: None,
            before: None,
            after: None,
            q: None,
        };
        self.tell(call, then).map(|_| ())
    }

    pub fn resolve(&mut self, pending: &str, yes: bool, then: Then) -> Result<u64> {
        let call = Call::Resolve { pending: pending.to_string(), yes };
        self.tell(call, then)
    }

    pub fn setup(&mut self, act: &str, harness: &str, account: &str, path: &str) -> Result<()> {
        let call = Call::Setup {
            act: act.to_string(),
            harness: harness.to_string(),
            path: path.to_string(),
            account: account.to_string(),
            light: false,
        };
        // An account's name or its leaving is no update.
        let then = match act {
            "account_rename" | "account_remove" => Then::Refusal,
            _ => Then::Setup { act: act.to_string(), target: harness.to_string() },
        };
        self.tell(call, then).map(|_| ())
    }

    /// Open `harness`'s own login: what it prints, and what the person types,
    /// go through a pane of its own, on the light sheet when `light`.
    pub fn sign_in(&mut self, harness: &str, whose: Whose, light: bool) -> Result<()> {
        let (act, account, path) = match &whose {
            Whose::Account(id) => ("sign_in", id.clone(), String::new()),
            Whose::New(name) => ("account_add", String::new(), name.clone()),
        };
        let (act, harness_name) = (act.to_string(), harness.to_string());
        let call = Call::Setup { act, harness: harness_name, path, account, light };
        self.told.remove(&SIGN_IN);
        self.tell(call, Then::SignIn)?;
        self.sign_in = Some(PaneView::new(SIGN_IN, harness.to_string()));
        self.signs_in = whose;
        Ok(())
    }

    pub fn end_sign_in(&mut self) -> Result<()> {
        let act = "sign_in_close".to_string();
        let call = Call::Setup {
            act,
            harness: String::new(),
            path: String::new(),
            account: String::new(),
            light: false,
        };
        self.sign_in = None;
        self.tell(call, Then::Refusal).map(|_| ())
    }

    /// A login is over: the one that shows, unless a newer one took its place.
    pub fn signed_in(&mut self) {
        if !self.owes_any(|then| *then == Then::SignIn) {
            self.sign_in = None;
        }
    }

    pub fn remote_act(&mut self, act: Value) -> Result<()> {
        self.tell(Call::Remote { act }, Then::Refusal).map(|_| ())
    }

    /// The folder the person picked, made ready if it has no Git.
    pub fn prepare(&mut self) -> Result<()> {
        self.tell(Call::Prepare, Then::Refusal).map(|_| ())
    }

    /// Close the project everywhere. A daemon from before it could, until it
    /// updates, answers nothing: it is not asked.
    pub fn close_project(&mut self) -> Result<()> {
        if self.version.is_none() {
            let about = [("project", self.name.as_str())];
            return Err(anyhow!(weft_core::words::fill("why.close_older", &about)));
        }
        self.tell(Call::CloseProject, Then::Refusal).map(|_| ())
    }

    /// Stop all that runs in the project: its teams and Evals too, or they
    /// would start agents again. A daemon from before it could, until it
    /// updates, knows only how to close each agent.
    pub fn stop_agents(&mut self) {
        let _ = self.tell(Call::StopProject, Then::Refusal);
        let ids: Vec<u32> = self.panes.iter().map(|p| p.id).collect();
        for pane in ids.into_iter().rev() {
            let _ = self.close_pane(pane);
        }
    }

    /// Leave the daemon, without stopping anything, once every call queued
    /// has been written.
    pub fn detach(&mut self) {
        let _ = self.send(Call::Detach);
        if let Some(link) = self.link.take() {
            link.close();
        }
        self.owed.clear();
    }
}
