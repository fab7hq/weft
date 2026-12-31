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

mod does;
mod reads;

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

    // --- acts and pendings ---------------------------------------------------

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

    /// The project a message names by `project`.
    fn project_named(&self, m: &Value) -> Result<usize, Refusal> {
        let project = m["project"].as_str().ok_or(("bad_request", "no project".to_string()))?;
        let at =
            self.projects.iter().position(|o| o.as_ref().is_some_and(|o| o.agents.name == project));
        at.ok_or(("no_project", format!("{project} is not open here")))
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
}

// --- following a conversation ----------------------------------------------

impl Remote {}
