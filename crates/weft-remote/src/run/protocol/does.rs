//! What a device does: a message, a file, an act on an agent, an Eval, a team
//! or a setting.

use super::*;

impl Remote {
    /// Voice: what reads speech, set as the desktop sets it, and what the
    /// person says to the agent named, heard for this device alone.
    pub(super) fn voice(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        let act = VoiceAct::of(m);
        let act = act.ok_or(("bad_request", "no such act, or not whole".to_string()))?;
        match act {
            VoiceAct::Listen => {
                let (at, _) = self.agent(m)?;
                self.unheard(conn);
                self.ask(at, Call::Voice(act), conn, req, Carries::Listening)
            }
            VoiceAct::Sound { listening, .. }
            | VoiceAct::Stop { listening }
            | VoiceAct::Drop { listening } => {
                // One that has ended, or another device's: nothing hears it.
                let whose = self.listening.get(&listening).copied();
                let Some((_, at)) = whose.filter(|(of, _)| *of == conn) else { return Ok(false) };
                if matches!(act, VoiceAct::Drop { .. }) {
                    self.listening.remove(&listening);
                }
                self.ask(at, Call::Voice(act), conn, req, Carries::Nothing)
            }
            _ => self.ask(CONTROL, Call::Voice(act), conn, req, Carries::Answer),
        }
    }

    /// What was heard, to the device it was said to.
    pub(in crate::run) fn heard(
        &mut self,
        listening: u64,
        (text, open): (String, String),
        (closed, done): (bool, bool),
        fault: Option<String>,
    ) {
        let Some((conn, _)) = self.listening.get(&listening).copied() else { return };
        if done {
            self.listening.remove(&listening);
        }
        self.send(
            conn,
            json!({"type": "heard", "listening": listening, "text": text, "open": open,
                   "closed": closed, "done": done, "fault": fault}),
        );
    }

    /// Nobody hears what this device said any more.
    pub(in crate::run) fn unheard(&mut self, conn: u64) {
        let of: Vec<_> = self.listening.extract_if(|_, (of, _)| *of == conn).collect();
        for (listening, (_, at)) in of {
            self.call(at, Call::Voice(VoiceAct::Drop { listening }));
        }
    }

    /// A message: put to an agent as its prompt.
    pub(super) fn text(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        let (at, pane) = self.agent(m)?;
        let step = match m["step"].as_str() {
            Some(id) => {
                Some(Step::of(id).ok_or(("bad_request", format!("there is no step {id}")))?)
            }
            None => None,
        };
        let files = m["files"].as_array().into_iter().flatten().filter_map(Value::as_str);
        let files: Vec<_> = files.map(std::path::PathBuf::from).collect();
        self.placed(&files)?;
        let text = m["text"].as_str().filter(|t| !t.is_empty() || !files.is_empty());
        let text = text.ok_or(("bad_request", "no text".to_string()))?.to_string();
        let call = Call::Session { pane, verb: SessionVerb::Prompt { text, step, files } };
        self.ask(at, call, conn, req, Carries::Nothing)
    }

    /// Where the files devices send are kept.
    pub(super) fn files(&self) -> std::path::PathBuf {
        self.settings.weft.join("files")
    }

    /// Only a file that a device sent goes with a device's message: any other
    /// one of the machine its agent reads itself, as the person allows it.
    pub(super) fn placed(&self, files: &[std::path::PathBuf]) -> Result<(), Refusal> {
        let kept = self.files();
        let whole = |f: &std::path::PathBuf| {
            let plain = f.components().all(|c| c != std::path::Component::ParentDir);
            plain && f.starts_with(&kept) && f.is_file()
        };
        match files.iter().all(whole) {
            true => Ok(()),
            false => Err(("no_file", "a file added to it is not there".into())),
        }
    }

    /// A place for one file that goes with a message: a private link that
    /// takes it, and what the message names it by.
    pub(super) fn place(&mut self, conn: u64, m: &Value, req: &Value) {
        let made = (|| {
            self.agent(m)?;
            let size = m["size"].as_u64().ok_or(("bad_request", "no size".to_string()))?;
            if size > weft_core::files::ADDED_MOST {
                return Err(("too_big", "a file may have 50 MB".into()));
            }
            let device = self.conns.get(&conn).and_then(|c| c.device.clone());
            let device = device.ok_or(("gone", "the device is not known".to_string()))?;
            let name = weft_core::files::plain_name(m["name"].as_str().unwrap_or_default());
            let file = self.files().join(crate::devices::random_token()).join(name);
            Ok((self.links.take(&file, size, &device), file))
        })();
        match made {
            Ok((url, file)) => {
                let place = json!({"url": url, "file": file});
                self.send(conn, json!({"type": "ok", "req": req, "place": place}));
            }
            Err((code, message)) => self.error(conn, req, code, &message),
        }
    }

    /// What the person asks of an agent with no terminal, as the desktop
    /// sends it: an answer, a pick, its inbox, the end of its turn or of it.
    pub(super) fn session(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        let (at, pane) = self.agent(m)?;
        let verb = SessionVerb::of(&m["verb"]);
        let verb = verb.ok_or(("bad_request", "no such verb, or not whole".to_string()))?;
        if let SessionVerb::Prompt { files, .. } = &verb {
            self.placed(files)?;
        }
        let call = Call::Session { pane, verb };
        if !crate::daemon::allowed(&call) {
            return Err(("not_allowed", "its own terminal is for the machine".into()));
        }
        self.ask(at, call, conn, req, Carries::Answer)
    }

    /// An Eval of a session or of a team's item, as its line or its page asks
    /// for one.
    pub(super) fn eval(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        let at = self.project_named(m)?;
        let said = |k: &str| m[k].as_str().map(str::to_string);
        let (Some(unit), Some(request)) = (said("unit"), said("request")) else {
            return Err(("bad_request", "an Eval names its unit and its request".into()));
        };
        // Asked for again: one of it that could not open is said no more,
        // here or on any device.
        if let Some(open) = self.projects.get_mut(at).and_then(Option::as_mut) {
            let before = open.jobs.all().len();
            open.jobs.acted_on(&unit);
            if open.jobs.all().len() != before {
                let told = open.jobs_message();
                self.to_devices(&told);
            }
        }
        let (harness, model, effort) = (said("harness"), said("model"), said("effort"));
        let call = Call::EvalOpen { unit, request, harness, model, effort };
        self.ask(at, call, conn, req, Carries::Answer)
    }

    /// A project's reopening dismissed, a project closed, an answer to a
    /// weave's card, or an act on an Eval.
    pub(super) fn act_on(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        // Notifications opened or cleared: gone on every device.
        if m["act"] == "put_away" {
            let notices = serde_json::from_value(m["notices"].clone())
                .map_err(|_| ("bad_request", "each notice has its id and its time".to_string()))?;
            return self.ask(CONTROL, Call::PutAway { notices }, conn, req, Carries::Nothing);
        }
        // A project reopened after an unclean end, dismissed.
        if m["act"] == "dismiss" {
            let at = self.project_named(m)?;
            return self.ask(at, Call::Dismiss, conn, req, Carries::Nothing);
        }
        if m["act"] == "close" {
            let at = self.project_named(m)?;
            let open = self.projects[at].as_ref().expect("an open project");
            // A weftd from before it could, until it updates, answers nothing.
            if !open.client.opened["version"].is_string() {
                let about = [("project", open.agents.name.as_str())];
                return Err(("older", weft_core::words::fill("why.close_older", &about)));
            }
            return self.ask(at, Call::CloseProject, conn, req, Carries::Nothing);
        }
        // The person's answer to a weave's card, by its id, as the desktop
        // sends it.
        if let Some(act) = m["act"].as_str().filter(|a| a.starts_with("weave.")) {
            if !crate::daemon::WEAVE_ACTS.contains(&act) {
                return Err(("not_allowed", format!("{act} is no answer to a weave's card")));
            }
            let at = self.project_named(m)?;
            let id =
                m["id"].as_str().ok_or(("bad_request", "a card's act names its id".to_string()))?;
            let call = Call::Act {
                act: act.into(),
                unit: Some(id.into()),
                text: m["text"].as_str().map(str::to_string),
                eval: None,
                draft: None,
            };
            return self.ask(at, call, conn, req, Carries::Answer);
        }
        let call = agents::act(m)?;
        let at = self.project_named(m)?;
        self.ask(at, call, conn, req, Carries::Acted)
    }

    /// The person's weave verb, as the desktop sends it, in the project the
    /// message names: start, stop, check, test, new and Save. A lead's verbs
    /// are a lead's, from its pane.
    pub(super) fn weave(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        let at = self.project_named(m)?;
        let kind = m["verb"]["verb"].as_str().unwrap_or_default();
        let open = self.projects[at].as_ref().expect("an open project");
        let mut said = m["verb"].clone();
        if !said.is_object() {
            return Err(("bad_request", "a weave message names its verb".into()));
        }
        said["folder"] = open.client.path.to_string_lossy().into();
        let verb = weft_proto::WeaveVerb::of(&said)
            .ok_or(("bad_request", format!("{kind} is missing what it names")))?;
        if !crate::daemon::persons_verb(&verb) {
            return Err(("not_allowed", format!("{kind} is a lead's verb, never a device's")));
        }
        let call = Call::Weave { pane: None, token: None, verb };
        self.ask(at, call, conn, req, Carries::Answer)
    }

    /// Each agent app Weft supports and how it stands, as Settings lists them.
    pub(in crate::run) fn supported(&self) -> Value {
        let files =
            serde_json::from_value(self.control.opened["harnesses"].clone()).unwrap_or_default();
        let open: Vec<_> = self.projects.iter().flatten().map(|o| &o.agents).collect();
        agents::supported(&files, &self.control_setup, &open)
    }

    /// The machine's settings, over its own link: no project need be open.
    /// With `what`, what else Settings shows: the `rules` an Eval's readers
    /// keep, as RingFrame says them, or the `harnesses` Weft supports.
    pub(super) fn settings(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        let call = match m["what"].as_str() {
            None => Call::ConfigGet,
            // What the remote holds itself: no call to make.
            Some("harnesses") => {
                let apps = self.supported();
                self.send(conn, json!({"type": "ok", "req": req, "settings": apps}));
                return Ok(true);
            }
            Some("rules") => Call::Read {
                what: "rules".into(),
                unit: String::new(),
                pane: None,
                before: None,
                after: None,
                q: None,
            },
            Some(_) => {
                return Err(("bad_request", "settings reads the rules or the harnesses".into()));
            }
        };
        self.ask(CONTROL, call, conn, req, Carries::Settings)
    }

    /// One setting changed, as the desktop changes it;
    /// every device is told what follows.
    pub(super) fn set(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        if m["scope"] != "machine" {
            return Err(("scope", "settings are this machine's, for every project".into()));
        }
        let key = m["key"]
            .as_array()
            .and_then(|k| k.iter().map(|p| p.as_str().map(str::to_string)).collect::<Option<_>>())
            .ok_or(("bad_request", "set names a key, as a list of names".to_string()))?;
        let value = m.get("value").filter(|v| !v.is_null()).cloned();
        let call = Call::ConfigSet { scope: "machine".into(), key, value };
        if !crate::daemon::allowed(&call) {
            return Err(("not_allowed", "which program runs is set on the machine".into()));
        }
        self.ask(CONTROL, call, conn, req, Carries::Settings)
    }

    /// Start a fresh agent of a harness the project offers, or resume a
    /// session by its id (remote.md §6). Never "the latest".
    pub(super) fn start_agent(
        &mut self,
        conn: u64,
        m: &Value,
        req: &Value,
    ) -> Result<bool, Refusal> {
        let Some(harness) = m["harness"].as_str() else {
            return Err(("bad_request", "start names a project and a harness".into()));
        };
        // A resume names a session's id, never "the latest".
        if !(m["resume"].is_null() || m["resume"].is_string()) {
            return Err(("bad_request", "resume names a session's id".into()));
        }
        let at = self.project_named(m)?;
        let agents = &self.projects[at].as_ref().expect("an open project").agents;
        let call = match m["resume"].as_str() {
            Some(id) => match agents.resume(harness, id) {
                Ok(call) => call,
                Err(((code, message), agent)) => {
                    self.send(
                        conn,
                        json!({"type": "error", "req": req, "code": code,
                                           "message": message, "agent": agent}),
                    );
                    return Ok(true);
                }
            },
            None => agents.start(harness, m["account"].as_str())?,
        };
        self.ask(at, call, conn, req, Carries::Agent)
    }

    /// Yes or no, to what waits on the person.
    pub(super) fn resolve(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        let id = m["pending"].as_str().ok_or(("bad_request", "no pending".to_string()))?;
        let yes = m["yes"].as_bool().ok_or(("bad_request", "yes or no".to_string()))?;
        let at = self
            .pendings
            .get(id)
            .map(|(at, _)| *at)
            .ok_or(("gone", "that was already answered".to_string()))?;
        let call = Call::Resolve { pending: id.into(), yes };
        self.ask(at, call, conn, req, Carries::Nothing)
    }

    pub(super) fn push_subscription(&mut self, conn: u64, m: &Value) -> Result<bool, Refusal> {
        let subscription = &m["subscription"];
        let valid = subscription.is_null()
            || (subscription["endpoint"].as_str().is_some_and(|e| {
                // A push service is https; a recording one in a test, loopback.
                e.starts_with("https://") || e.starts_with("http://127.0.0.1:")
            }) && subscription["keys"]["p256dh"].is_string()
                && subscription["keys"]["auth"].is_string());
        if !valid {
            return Err(("bad_request", "a subscription is an https endpoint and its keys".into()));
        }
        let device = self.conns.get(&conn).and_then(|c| c.device.clone()).unwrap_or_default();
        if let Some(d) = self.devices.get_mut(&device) {
            d.push = (!subscription.is_null()).then(|| subscription.clone());
            let _ = self.devices.save();
        }
        Ok(false)
    }
}
