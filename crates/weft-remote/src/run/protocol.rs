//! The remote protocol, from a device that said hello (remote.md
//! §4, §6, §9). Each message becomes only the call §4 allows, or is refused
//! here; a message with a `req` always gets `ok` or `error`.

use serde_json::{Value, json};
use weft_core::steps::Step;
use weft_proto::{Call, Event, SessionVerb, VoiceAct};

use super::{Asked, Carries, Gather, Gathering, PANES, Part, Remote, Whose};
use crate::agents;
use crate::daemon::CONTROL;

/// Why a request was refused, for the app.
use crate::agents::Refusal;

/// Now, in milliseconds since the epoch.
fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl Remote {
    pub(super) fn request(&mut self, conn: u64, m: &Value) {
        let req = m["req"].clone();
        self.act_id = m["act_id"].as_str().map(str::to_string);
        let outcome = match m["type"].as_str() {
            Some("became") => self.became(conn, m, &req),
            Some("text") => self.text(conn, m, &req),
            Some("place") => return self.place(conn, m, &req),
            Some("session") => self.session(conn, m, &req),
            Some("eval") => self.eval(conn, m, &req),
            Some("act") => self.act_on(conn, m, &req),
            Some("start") => self.start_agent(conn, m, &req),
            Some("resolve") => self.resolve(conn, m, &req),
            Some("read") => self.read(conn, m, &req),
            Some("settings") => self.settings(conn, m, &req),
            Some("set") => self.set(conn, m, &req),
            Some("retire") => self.ask(CONTROL, Call::ConfigRetire, conn, &req, Carries::Settings),
            Some("voice") => self.voice(conn, m, &req),
            Some("skip_add") => match (m["file"].as_str(), m["line"].as_str()) {
                (Some(file), Some(line)) => {
                    let call = Call::SkipAdd { file: file.into(), line: line.into() };
                    let at = self.project_named(m);
                    at.and_then(|at| self.ask(at, call, conn, &req, Carries::Answer))
                }
                _ => Err(("bad_request", "skip_add names a file and a line".into())),
            },
            Some("weave") => self.weave(conn, m, &req),
            Some("seen") => self.seen(conn, m),
            Some("follow") => self.follow(conn, m),
            Some("push") => self.push_subscription(conn, m),
            Some("ping") => {
                self.send(conn, json!({"type": "pong", "t": m["t"]}));
                Ok(false)
            }
            _ => Err(("bad_request", "the remote protocol has no such message".into())),
        };
        match outcome {
            // A call went to the daemon; its answer answers the request.
            Ok(true) => {}
            Ok(false) if !req.is_null() => self.send(conn, json!({"type": "ok", "req": req})),
            Ok(false) => {}
            Err((code, message)) if !req.is_null() => self.error(conn, &req, code, &message),
            // Nothing to answer, and not allowed: the connection ends.
            Err(_) => self.close(conn),
        }
    }

    pub(super) fn error(&self, conn: u64, req: &Value, code: &str, message: &str) {
        self.send(conn, json!({"type": "error", "req": req, "code": code, "message": message}));
    }

    /// Make a call on a project's client; its call id, or nothing if the
    /// project is gone or the call is not allowed.
    pub(super) fn call(&mut self, at: usize, call: Call) -> Option<u64> {
        // The machine's own link: Settings with no project open.
        if at == CONTROL {
            return self.control.call(call).ok();
        }
        let open = self.projects.get_mut(at)?.as_mut()?;
        open.client.call(call).ok()
    }

    /// A call whose answer answers `req`. Whether it went.
    fn ask(
        &mut self,
        at: usize,
        call: Call,
        conn: u64,
        req: &Value,
        carries: Carries,
    ) -> Result<bool, Refusal> {
        // An act keeps its device's own id, so it is done once and can be
        // asked after.
        let call = match self.act_id.take().filter(|_| call.changes()) {
            Some(act) => Call::Once { act, call: Box::new(call) },
            None => call,
        };
        let id = self.call(at, call).ok_or(("gone", "the project is not open".to_string()))?;
        if req.is_null() {
            return Ok(true);
        }
        self.calls.insert((at, id), Asked { conn, req: req.clone(), carries });
        Ok(true)
    }

    pub(super) fn answered(&mut self, at: usize, id: u64, answer: Result<Value, (String, String)>) {
        let Some(asked) = self.calls.remove(&(at, id)) else { return };
        if !asked.req.is_null() {
            let kept = (asked.conn, asked.req.clone(), std::time::Instant::now());
            self.answered.insert((at, id), kept);
        }
        if let Carries::Follow(conn, whose) = asked.carries {
            return self.followed(conn, &whose, answer.ok());
        }
        if let Carries::Part(g, part) = asked.carries {
            return self.gathered(g, part, answer.ok());
        }
        if asked.carries == Carries::Starts {
            let changed = match (&answer, self.projects.get_mut(at).and_then(Option::as_mut)) {
                (Ok(v), Some(o)) => o.agents.available(v),
                _ => false,
            };
            if changed {
                let harnesses = self.harnesses();
                self.to_devices(&json!({"type": "harnesses", "harnesses": harnesses}));
            }
            return;
        }
        match answer {
            Ok(v) => {
                let mut ok = json!({"type": "ok", "req": asked.req});
                match asked.carries {
                    Carries::Nothing => {}
                    Carries::Acted => {
                        ok["pending"] = v["pending"].clone();
                        ok["note"] = v["note"].clone();
                    }
                    Carries::Agent => {
                        let pane = v["pane"].as_u64().unwrap_or_default() as u32;
                        ok["agent"] = self.agent_id(at, pane).into();
                    }
                    Carries::Conversation(agent, child) => {
                        let whose = crate::conversation::whose(&agent, child.as_deref());
                        let (page, rest) = crate::conversation::page(&v["conversation"], &whose);
                        ok["conversation"] = page;
                        self.send(asked.conn, ok);
                        for m in rest {
                            self.send(asked.conn, m);
                        }
                        return;
                    }
                    Carries::Settings => ok["settings"] = v,
                    Carries::Answer => ok["answer"] = v,
                    Carries::Listening => {
                        let listening = v["listening"].as_u64().unwrap_or_default();
                        // It left before it was told.
                        if !self.conns.contains_key(&asked.conn) {
                            self.call(at, Call::Voice(VoiceAct::Drop { listening }));
                            return;
                        }
                        self.listening.insert(listening, (asked.conn, at));
                        ok["answer"] = v;
                    }
                    Carries::Sessions => {
                        let Some(open) = self.projects.get_mut(at).and_then(Option::as_mut) else {
                            return;
                        };
                        ok["sessions"] = open.agents.sessions(&v);
                    }
                    Carries::Read(what) => ok[what] = v,
                    Carries::Files(sought) => {
                        let names = v["files"].as_array().into_iter().flatten();
                        ok["files"] = weft_core::file_pick::matches(
                            names.filter_map(Value::as_str),
                            &sought,
                            weft_core::file_pick::SHOWN,
                        )
                        .into();
                    }
                    Carries::File => {
                        let f = &v["file"];
                        let device = self.conns.get(&asked.conn).and_then(|c| c.device.clone());
                        let (Some(abs), Some(device)) = (f["abs"].as_str(), device) else {
                            return self.error(asked.conn, &asked.req, "no_file", "not located");
                        };
                        let url = self.links.make(std::path::Path::new(abs), &device);
                        ok["file"] = json!({"path": f["path"], "kind": f["kind"], "size": f["size"],
                            "modified": f["modified"], "url": url});
                    }
                    Carries::Receipt(id) => {
                        let Some(open) = self.projects.get(at).and_then(Option::as_ref) else {
                            return;
                        };
                        match open.agents.receipt(&id, &v) {
                            Ok(r) => ok["receipt"] = r,
                            Err((code, message)) => {
                                return self.error(asked.conn, &asked.req, code, &message);
                            }
                        }
                    }
                    Carries::Starts | Carries::Part(..) | Carries::Follow(..) => {}
                }
                self.send(asked.conn, ok);
            }
            Err((code, message)) => self.error(asked.conn, &asked.req, &code, &message),
        }
    }

    /// What became of an act the connection dropped under: the device's own
    /// message again, its type in `of`. Nothing in it is done; it is answered
    /// as the act is.
    fn became(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        let act = self.act_id.take().ok_or(("bad_request", "no act named".to_string()))?;
        let act_named = m["act"].as_str().unwrap_or_default();
        let (at, carries) = match m["of"].as_str() {
            // The agent it started is named by its project; whether one was
            // is not known while that project is not open.
            Some("start") => {
                let at = self.project_named(m).map_err(|(_, why)| ("unknown_act_id", why))?;
                (at, Carries::Agent)
            }
            Some("act") if act_named.starts_with("weave.") => (CONTROL, Carries::Answer),
            Some("act") if !matches!(act_named, "dismiss" | "close") => (CONTROL, Carries::Acted),
            Some("session" | "eval" | "skip_add" | "weave" | "voice") => (CONTROL, Carries::Answer),
            Some("set" | "retire") => (CONTROL, Carries::Settings),
            _ => (CONTROL, Carries::Nothing),
        };
        self.ask(at, Call::Became { act }, conn, req, carries)
    }

    /// Voice: what reads speech, set as the desktop sets it, and what the
    /// person says to the agent named, heard for this device alone.
    fn voice(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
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
    pub(super) fn heard(
        &mut self,
        listening: u64,
        text: String,
        open: String,
        done: bool,
        fault: Option<String>,
    ) {
        let Some((conn, _)) = self.listening.get(&listening).copied() else { return };
        if done {
            self.listening.remove(&listening);
        }
        self.send(
            conn,
            json!({"type": "heard", "listening": listening, "text": text, "open": open,
                   "done": done, "fault": fault}),
        );
    }

    /// Nobody hears what this device said any more.
    pub(super) fn unheard(&mut self, conn: u64) {
        let of: Vec<_> = self.listening.extract_if(|_, (of, _)| *of == conn).collect();
        for (listening, (_, at)) in of {
            self.call(at, Call::Voice(VoiceAct::Drop { listening }));
        }
    }

    /// The agent a message names, as a project and a pane.
    fn agent(&self, m: &Value) -> Result<(usize, u32), Refusal> {
        let id = m["agent"].as_str().ok_or(("bad_request", "no agent".to_string()))?;
        self.find(id).ok_or(("no_agent", format!("there is no agent {id} here")))
    }

    pub(super) fn find(&self, id: &str) -> Option<(usize, u32)> {
        let (key, pane) = id.rsplit_once('-')?;
        let pane: u32 = pane.parse().ok()?;
        self.projects.iter().enumerate().find_map(|(at, o)| {
            let o = o.as_ref()?;
            (o.agents.key == key && o.agents.has(pane)).then_some((at, pane))
        })
    }

    pub(super) fn agent_id(&self, at: usize, pane: u32) -> String {
        let key = self.projects[at].as_ref().map(|o| o.agents.key.clone()).unwrap_or_default();
        agents::agent_id(&key, pane)
    }

    // --- an agent ------------------------------------------------------------

    /// A message: put to an agent as its prompt.
    fn text(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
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
    fn files(&self) -> std::path::PathBuf {
        self.settings.weft.join("files")
    }

    /// Only a file that a device sent goes with a device's message: any other
    /// one of the machine its agent reads itself, as the person allows it.
    fn placed(&self, files: &[std::path::PathBuf]) -> Result<(), Refusal> {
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
    fn place(&mut self, conn: u64, m: &Value, req: &Value) {
        let made = (|| {
            self.agent(m)?;
            let size = m["size"].as_u64().ok_or(("bad_request", "no size".to_string()))?;
            if size > weft_core::files::ADDED_MOST {
                return Err(("too_big", "a file may have 50 MB".into()));
            }
            let device = self.conns.get(&conn).and_then(|c| c.device.clone());
            let device = device.ok_or(("gone", "the device is not known".to_string()))?;
            let name = weft_core::files::plain_name(m["name"].as_str().unwrap_or_default());
            let file = self.files().join(crate::links::random()).join(name);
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
    fn session(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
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
    fn eval(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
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

    // --- acts and pendings ---------------------------------------------------

    /// A project's reopening dismissed, a project closed, an answer to a
    /// weave's card, or an act on an Eval.
    fn act_on(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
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
    fn weave(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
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

    // --- what takes a while ------------------------------------------------

    /// A job moved in a project: relayed to every device, with its request
    /// to the device whose request began it.
    pub(super) fn progress(&mut self, at: usize, job: weft_proto::Job) {
        let Some(open) = self.projects.get_mut(at).and_then(Option::as_mut) else { return };
        // The machine's jobs (Updates, Remote) are the desktop's to show.
        if matches!(job.kind.as_str(), "update" | "remote") {
            return;
        }
        // The device whose call began it, while the call waits or since it
        // was answered.
        let asker = job.call.and_then(|call| {
            match (self.calls.get(&(at, call)), self.answered.get(&(at, call))) {
                (Some(asked), _) if !asked.req.is_null() => Some((asked.conn, asked.req.clone())),
                (_, Some((conn, req, _))) => Some((*conn, req.clone())),
                _ => None,
            }
        });
        let relay = open.jobs.heard(job, asker, std::time::Instant::now());
        let project = open.agents.name.clone();
        if let Some(relay) = relay {
            self.relay(&project, relay);
        }
    }

    /// The counts held back that are due now, in every project.
    pub(super) fn jobs_due(&mut self) {
        let now = std::time::Instant::now();
        // A send waits for its agent's receipt up to ten minutes.
        const ANSWERED_KEPT: std::time::Duration = std::time::Duration::from_secs(15 * 60);
        self.answered.retain(|_, (_, _, at)| now.saturating_duration_since(*at) < ANSWERED_KEPT);
        let mut due = Vec::new();
        for open in self.projects.iter_mut().flatten() {
            let project = open.agents.name.clone();
            due.extend(open.jobs.due(now).into_iter().map(|r| (project.clone(), r)));
        }
        for (project, relay) in due {
            self.relay(&project, relay);
        }
    }

    fn relay(&self, project: &str, relay: crate::jobs::Relay) {
        let message = json!({"type": "progress", "project": project, "job": relay.job});
        let asker = relay.asker.as_ref().map(|(conn, _)| *conn);
        for (id, c) in self.conns.iter().filter(|(_, c)| c.device.is_some()) {
            let mut message = message.clone();
            if let Some((_, req)) = relay.asker.as_ref().filter(|_| asker == Some(*id)) {
                message["req"] = req.clone();
            }
            c.outbox.send(message.to_string());
        }
    }

    /// The machine's settings, over its own link: no project need be open.
    /// With `what`, what else Settings shows: the `rules` an Eval's readers
    /// keep, as RingFrame says them, or the `harnesses` Weft supports.
    fn settings(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        let call = match m["what"].as_str() {
            None => Call::ConfigGet,
            // What the remote holds itself: no call to make.
            Some("harnesses") => {
                let files = serde_json::from_value(self.control.opened["harnesses"].clone())
                    .unwrap_or_default();
                let open: Vec<_> = self.projects.iter().flatten().map(|o| &o.agents).collect();
                let supported = agents::supported(&files, &self.control_setup, &open);
                self.send(conn, json!({"type": "ok", "req": req, "settings": supported}));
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
    fn set(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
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

    /// The project a message names by `project`.
    fn project_named(&self, m: &Value) -> Result<usize, Refusal> {
        let project = m["project"].as_str().ok_or(("bad_request", "no project".to_string()))?;
        let at =
            self.projects.iter().position(|o| o.as_ref().is_some_and(|o| o.agents.name == project));
        at.ok_or(("no_project", format!("{project} is not open here")))
    }

    /// Start a fresh agent of a harness the project offers, or resume a
    /// session by its id (remote.md §6). Never "the latest".
    fn start_agent(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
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
    fn resolve(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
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

    fn read(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        let what = m["what"].as_str();
        if what == Some("conversation") {
            if req.is_null() {
                return Err(("bad_request", "a read is answered by its req".into()));
            }
            // A running agent's, or that of an ended session of a project, by
            // its harness and id.
            let (at, pane, unit, named) = match m["session"].as_str() {
                Some(key) => (self.project_named(m)?, None, key.to_string(), key.to_string()),
                None => {
                    let (at, pane) = self.agent(m)?;
                    (at, Some(pane), String::new(), self.agent_id(at, pane))
                }
            };
            let before = match &m["before"] {
                Value::Null => None,
                Value::String(b) => Some(b.clone()),
                _ => return Err(("bad_request", "before is a cursor".into())),
            };
            let child = child_of(m)?;
            if child.is_some() && pane.is_none() {
                return Err(("bad_request", "an ended session has no subagents".into()));
            }
            let what = if child.is_some() { "child" } else { "conversation" };
            let call = Call::Read {
                what: what.into(),
                unit: child.clone().unwrap_or(unit),
                pane,
                before,
                after: None,
                q: None,
            };
            return self.ask(at, call, conn, req, Carries::Conversation(named, child));
        }
        if req.is_null() {
            return Err(("bad_request", "a read is answered by its req".into()));
        }
        let after = m["after"].as_str();
        // The earlier sessions are weftd's to page and search.
        if what == Some("sessions") {
            let at = self.project_named(m)?;
            let call = Call::Read {
                what: "sessions".into(),
                unit: String::new(),
                pane: None,
                before: None,
                after: after.map(str::to_string),
                q: m["q"].as_str().map(str::to_string),
            };
            return self.ask(at, call, conn, req, Carries::Sessions);
        }
        // A file an agent's conversation pointed at, or an ended session's
        // of a project, or one of the project's teams': weftd locates only
        // those, and the answer carries a private link to it.
        if what == Some("file") {
            let (at, pane) = match m["project"].is_null() {
                true => self.agent(m).map(|(at, pane)| (at, Some(pane)))?,
                false => (self.project_named(m)?, None),
            };
            let path = m["path"].as_str().ok_or(("bad_request", "no path".to_string()))?;
            let call = Call::Read {
                what: "file".into(),
                unit: path.into(),
                pane,
                before: None,
                after: None,
                q: m["session"].as_str().map(str::to_string),
            };
            return self.ask(at, call, conn, req, Carries::File);
        }
        // The names of the project's files, for the message field's `@`.
        if what == Some("files") {
            let (at, _) = self.agent(m)?;
            let call = Call::Read {
                what: "files".into(),
                unit: String::new(),
                pane: None,
                before: None,
                after: None,
                q: None,
            };
            let sought = m["q"].as_str().unwrap_or_default().to_string();
            return self.ask(at, call, conn, req, Carries::Files(sought));
        }
        // What the device reads of a project it names, answered at once from
        // what this process holds: no read reaches weftd for a page. A Seal's
        // facts come at once; whether its receipt holds is its own read.
        let local = match what {
            Some("work" | "seal") => {
                let at = self.project_named(m)?;
                let agents = &self.projects[at].as_ref().expect("an open project").agents;
                let id = |k: &str| m[k].as_str().ok_or(("bad_request", format!("no {k}")));
                Some(match what {
                    Some("work") => json!({"work": agents.work(id("unit")?, now_millis())?}),
                    _ => json!({"seal": agents.seal(id("seal")?, None, after)?}),
                })
            }
            _ => None,
        };
        if let Some(mut ok) = local {
            ok["type"] = "ok".into();
            ok["req"] = req.clone();
            self.send(conn, ok);
            return Ok(true);
        }
        let (at, of, reads): (usize, Gather, Vec<(Part, &str, String)>) = match what {
            Some("detail") => {
                let id = m["unit"].as_str().ok_or(("bad_request", "no unit".to_string()))?;
                let found = self.projects.iter().enumerate().find_map(|(at, o)| {
                    o.as_ref().and_then(|o| o.agents.unit(id)).map(|u| (at, u.clone()))
                });
                let (at, unit) = found.ok_or(("no_unit", format!("{id} is not on the board")))?;
                let mut reads = vec![(Part::Source, "source", unit.ask_id.clone())];
                if !unit.requested_only {
                    reads.push((Part::Prompt, "wording", unit.ask_id.clone()));
                }
                (at, Gather::Work(Box::new(unit)), reads)
            }
            // Whether a Seal's receipt still holds: RingFrame checks it
            // against the work as it is now, which takes a while.
            Some("receipt") => {
                let at = self.project_named(m)?;
                let id = m["seal"].as_str().ok_or(("bad_request", "no seal".to_string()))?;
                let agents = &self.projects[at].as_ref().expect("an open project").agents;
                agents.seal(id, None, None)?;
                let call = Call::Read {
                    what: "seal".into(),
                    unit: id.into(),
                    pane: None,
                    before: None,
                    after: None,
                    q: None,
                };
                return self.ask(at, call, conn, req, Carries::Receipt(id.into()));
            }
            // What an Eval of a session would read, by its agent, or of a
            // team's item by its name; the commits Undo offers for rejected
            // work, or the questions an Eval left for its Seal, by the Eval;
            // or what History lists beside the sessions.
            Some(what @ ("review" | "commits" | "questions" | "past")) => {
                let carries = match what {
                    "review" => "review",
                    "commits" => "commits",
                    "questions" => "questions",
                    _ => "past",
                };
                let (at, pane) = match (what, m["unit"].is_null()) {
                    ("review", true) => self.agent(m).map(|(at, pane)| (at, Some(pane)))?,
                    _ => (self.project_named(m)?, None),
                };
                let unit = m["unit"].as_str().unwrap_or_default();
                if unit.is_empty() && matches!(what, "commits" | "questions") {
                    return Err(("bad_request", "no unit".into()));
                }
                let call = Call::Read {
                    what: what.into(),
                    unit: unit.into(),
                    pane,
                    before: None,
                    after: None,
                    q: None,
                };
                return self.ask(at, call, conn, req, Carries::Read(carries));
            }
            Some("eval_view") => {
                let at = self.project_named(m)?;
                let id = m["eval"].as_str().ok_or(("bad_request", "no eval".to_string()))?;
                (at, Gather::EvalView, vec![(Part::View, "eval", id.to_string())])
            }
            _ => {
                return Err((
                    "not_allowed",
                    "a device reads conversation, review, detail, work, seal, receipt, sessions, \
                     past, commits, questions, file, files or eval_view"
                        .into(),
                ));
            }
        };
        let g = self.next_gathering;
        self.next_gathering += 1;
        self.gathering.insert(
            g,
            Gathering {
                conn,
                req: req.clone(),
                at,
                of,
                left: 0,
                source: None,
                prompt: None,
                view: None,
                hunks: Default::default(),
            },
        );
        for (part, what, id) in reads {
            self.read_part(g, part, what, id);
        }
        Ok(true)
    }

    /// Ask the daemon for one part of a gathering.
    fn read_part(&mut self, g: u64, part: Part, what: &str, unit: String) {
        let Some(at) = self.gathering.get(&g).map(|r| r.at) else { return };
        let call =
            Call::Read { what: what.into(), unit, pane: None, before: None, after: None, q: None };
        if let Some(id) = self.call(at, call) {
            self.calls.insert(
                (at, id),
                Asked { conn: 0, req: Value::Null, carries: Carries::Part(g, part) },
            );
            if let Some(r) = self.gathering.get_mut(&g) {
                r.left += 1;
            }
        }
    }

    /// A part is in; once all are, the device is answered.
    fn gathered(&mut self, g: u64, part: Part, answer: Option<Value>) {
        let Some(r) = self.gathering.get_mut(&g) else { return };
        r.left = r.left.saturating_sub(1);
        let text =
            |v: &Option<Value>| v.as_ref().and_then(|v| v["text"].as_str()).map(str::to_string);
        match part {
            Part::Source => r.source = text(&answer),
            Part::Prompt => r.prompt = text(&answer),
            Part::Hunk(i) => {
                let window = r.view.as_ref().and_then(|v| v.windows.get(i)).map(|w| w.id.clone());
                if let (Some(w), Some(t)) = (window, text(&answer)) {
                    r.hunks.insert(w, t);
                }
            }
            Part::View => {
                let Some(view) = answer
                    .and_then(|v| serde_json::from_value::<weft_core::eval_view::EvalView>(v).ok())
                else {
                    let r = self.gathering.remove(&g).expect("a gathering");
                    return self.error(r.conn, &r.req, "no_record", "that Eval is not on disk");
                };
                let windows: Vec<String> =
                    view.windows.iter().map(|w| format!("{}/{}", view.eval_id, w.id)).collect();
                r.view = Some(view);
                for (i, w) in windows.into_iter().enumerate() {
                    self.read_part(g, Part::Hunk(i), "window", w);
                }
            }
        }
        if self.gathering.get(&g).is_some_and(|r| r.left > 0) {
            return;
        }
        let Some(r) = self.gathering.remove(&g) else { return };
        let mut ok = json!({"type": "ok", "req": r.req});
        let Some(open) = self.projects.get(r.at).and_then(Option::as_ref) else { return };
        match (&r.of, &r.view) {
            (Gather::EvalView, Some(view)) => {
                ok["eval_view"] =
                    serde_json::to_value(weft_core::eval_view::payload(view, &r.hunks))
                        .unwrap_or_default();
                if let Some((head, agent)) =
                    open.agents.eval_head(&view.eval_id, &view.agent, now_millis())
                {
                    ok["head"] = serde_json::to_value(head).unwrap_or_default();
                    ok["agent"] = agent.into();
                }
            }
            (Gather::Work(unit), _) => {
                ok["detail"] = open.agents.detail(unit, r.source.as_deref(), r.prompt.as_deref())
            }
            (Gather::EvalView, None) => {
                return self.error(r.conn, &r.req, "no_record", "that Eval is not on disk");
            }
        }
        self.send(r.conn, ok);
    }

    /// A pending, as devices are sent it: `text` is exactly what will be
    /// typed.
    pub(super) fn pending_added(&mut self, at: usize, event: Event) {
        let Event::Pending { id, pane, what, why, payload, go } = event else { return };
        // `go`: its yes button's words key, and whether it stops something.
        let go = go.map(|g| json!({"word": g.word, "warn": g.warn}));
        let text = String::from_utf8_lossy(&payload);
        let message = json!({"type": "pending", "id": id, "agent": self.agent_id(at, pane),
                             "what": what, "why": why, "text": text, "go": go});
        self.to_devices(&message);
        self.pendings.insert(id, (at, message));
    }

    // --- what the device shows, and its pushes --------------------------------

    fn seen(&mut self, conn: u64, m: &Value) -> Result<bool, Refusal> {
        let foreground =
            m["foreground"].as_bool().ok_or(("bad_request", "foreground or not".to_string()))?;
        let agent = m["agent"].as_str().map(str::to_string);
        if foreground && let Some(agent) = &agent {
            self.rules.seen(agent);
        }
        if let Some(c) = self.conns.get_mut(&conn) {
            c.seen = Some((foreground, agent));
        }
        Ok(false)
    }

    fn push_subscription(&mut self, conn: u64, m: &Value) -> Result<bool, Refusal> {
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

// --- following a conversation ----------------------------------------------

impl Remote {
    /// `follow {agent, after, also}`: this device shows these agents'
    /// Conversations, each from its cursor, at most `PANES`; one it already
    /// follows keeps the cursor it was read to. `follow null` stops them all.
    fn follow(&mut self, conn: u64, m: &Value) -> Result<bool, Refusal> {
        let also = match &m["also"] {
            Value::Array(list) => list.iter().collect(),
            Value::Null => Vec::new(),
            one => vec![one],
        };
        let was =
            self.conns.get_mut(&conn).map(|c| std::mem::take(&mut c.following)).unwrap_or_default();
        let mut next: Vec<super::Following> = Vec::new();
        for f in std::iter::once(m).chain(also).filter(|f| !f["agent"].is_null()).take(PANES) {
            let (at, pane) = self.agent(f)?;
            let whose = Whose { at, pane, child: child_of(f)? };
            if next.iter().any(|n| n.whose == whose) {
                continue;
            }
            let after = f["after"].as_str().ok_or(("bad_request", "no after".to_string()))?;
            next.push(match was.iter().find(|w| w.whose == whose) {
                Some(w) => super::Following { whose, after: w.after.clone(), reading: w.reading },
                None => super::Following { whose, after: after.into(), reading: false },
            });
        }
        if let Some(c) = self.conns.get_mut(&conn) {
            c.following = next;
        }
        Ok(false)
    }

    /// The device's follow of this conversation, if it still has one.
    fn following(&mut self, conn: u64, whose: &Whose) -> Option<&mut super::Following> {
        let c = self.conns.get_mut(&conn)?;
        c.following.iter_mut().find(|f| f.whose == *whose)
    }

    /// Once a second: what each followed agent's file added, one read at a
    /// time for each. Nothing is read while no device follows one.
    pub(super) fn read_followed(&mut self) {
        let due: Vec<(u64, Whose, String)> = self
            .conns
            .iter_mut()
            .flat_map(|(id, c)| {
                c.following.iter_mut().filter(|f| !f.reading).map(move |f| {
                    f.reading = true;
                    (*id, f.whose.clone(), f.after.clone())
                })
            })
            .collect();
        for (conn, whose, after) in due {
            let at = whose.at;
            let what = if whose.child.is_some() { "child" } else { "conversation" };
            let call = Call::Read {
                what: what.into(),
                unit: whose.child.clone().unwrap_or_default(),
                pane: Some(whose.pane),
                before: None,
                after: Some(after),
                q: None,
            };
            match self.call(at, call) {
                Some(id) => {
                    let carries = Carries::Follow(conn, whose);
                    let asked = Asked { conn, req: Value::Null, carries };
                    self.calls.insert((at, id), asked);
                }
                None => {
                    if let Some(f) = self.following(conn, &whose) {
                        f.reading = false;
                    }
                }
            }
        }
    }

    /// What a followed agent's file grew by: sent to the device that follows
    /// it, or `reset` when it must read the newest page again (the file
    /// changed, or the device fell behind), or `readable: false`.
    fn followed(&mut self, conn: u64, whose: &Whose, answer: Option<Value>) {
        // A read for an agent the device no longer follows is dropped.
        let Some(f) = self.following(conn, whose) else { return };
        f.reading = false;
        let queued = self.conns.get(&conn).map_or(0, |c| c.outbox.queued());
        let read = answer.map(|v| v["conversation"].clone()).unwrap_or(Value::Null);
        let agent = self.agent_id(whose.at, whose.pane);
        let named = crate::conversation::whose(&agent, whose.child.as_deref());
        let says = |key: &str, is: bool| {
            let mut m = named.clone();
            m[key] = is.into();
            m
        };
        // Only this agent's follow ends; the device's other panes keep theirs.
        let stop = |s: &mut Self| {
            if let Some(c) = s.conns.get_mut(&conn) {
                c.following.retain(|f| f.whose != *whose);
            }
        };
        let told = |s: &mut Self, m: Value| {
            stop(s);
            s.send(conn, m);
        };
        if read["reset"] == true {
            return told(self, says("reset", true));
        }
        if read["readable"] != true {
            return told(self, says("readable", false));
        }
        let (Some(items), Some(after)) = (read["items"].as_array(), read["after"].as_str()) else {
            return;
        };
        if items.is_empty() {
            return;
        }
        let messages = crate::conversation::grown(items, after, &named);
        // A device this far behind starts over from the newest page rather
        // than be sent more than its queue holds.
        if queued + messages.len() > crate::socket::QUEUE {
            return told(self, says("reset", true));
        }
        if let Some(f) = self.following(conn, whose) {
            f.after = after.to_string();
        }
        for m in messages {
            self.send(conn, m);
        }
    }
}

/// The subagent a device means, when it means one's conversation.
fn child_of(m: &Value) -> Result<Option<String>, Refusal> {
    match &m["child"] {
        Value::Null => Ok(None),
        Value::String(id) => Ok(Some(id.clone())),
        _ => Err(("bad_request", "child is a subagent's id".into())),
    }
}
