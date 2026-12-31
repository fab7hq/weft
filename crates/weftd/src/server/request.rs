//! What a client asks, and the answer.

use super::*;

/// RingFrame's steps of a receipt check, on its job: checking, the worktree's
/// files read.
pub(super) fn seal_told(job: &jobs::Handle, p: ringframe::api::SealProgress) {
    use ringframe::api::SealStep;
    match p.step {
        SealStep::Checking => job.now(0),
        SealStep::Files => {
            job.now(1);
            job.count(p.done as u64, Some(p.total as u64));
        }
    }
}

/// An update of a row of the Updates view, as a job of the machine's.
pub(super) fn update_job(
    jobs: &jobs::Jobs,
    asked: Option<(u64, u64)>,
    (row, account): (&str, Option<&str>),
    steps: &[weft_proto::JobStep],
) -> jobs::Handle {
    let account = account.map(str::to_string);
    let on = weft_proto::JobOn { harness: Some(row.into()), account, ..Default::default() };
    let job = jobs.begin("update", on, None, asked, steps.to_vec());
    job.now(0);
    job
}

/// What a client is told when RingFrame would not answer.
pub(super) fn ringframe_error(e: crate::ringframe::Error) -> Answer {
    let crate::ringframe::Error::Refused { message, .. } = e;
    Answer::No("refused", message)
}

impl Session {
    /// End a job from the run loop, told before the answer that follows it.
    pub(super) fn end_job(&mut self, job: &jobs::Handle, result: Result<(), String>) {
        let now = std::time::Instant::now();
        if let Some(send) = self.board.apply(&job.id, jobs::Move::End(result), now) {
            self.clients.send_job(send);
        }
    }

    /// An act on recorded work, by name.
    pub(super) fn act(
        &mut self,
        (client, call_id): (u64, u64),
        at: usize,
        act: &str,
        on: On,
    ) -> Answer {
        let On { text, eval, draft } = on;
        match act {
            "stop" => self.stage_stop(at, eval),
            "seal" => self.seal((client, call_id), at, eval, (text, draft)),
            "undo" => self.undo(at, eval.unwrap_or_default(), text),
            "ask" | "follow_up" | "send" | "proceed" | "eval" => Answer::unsupported(),
            _ => Answer::No("unknown_act", format!("there is no act {act}")),
        }
    }

    /// What Eval's readers must not do, for Settings.
    pub(super) fn rules(&mut self, (client, call_id): (u64, u64)) -> Answer {
        let config = crate::routing::read_at(&self.config, &Default::default());
        let layers = config.ringframe_override();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let answer =
                crate::ringframe::rules(layers.as_deref()).map_or_else(ringframe_error, Answer::Ok);
            let _ = tx.send(Wake::Answer { client, call_id, answer });
        });
        Answer::Later
    }

    pub(super) fn read(
        &mut self,
        client: u64,
        call_id: u64,
        at: usize,
        what: &str,
        unit: &str,
    ) -> Answer {
        let root = self.projects[at].root.clone();
        match what {
            // The Ask sheet's: no Ask is made any more.
            "ask" => Answer::unsupported(),
            "wording" => match crate::ringframe::ask_copy(&root, unit) {
                Ok(bytes) => Answer::Ok(serde_json::json!({
                    "text": String::from_utf8_lossy(&bytes)
                })),
                Err(e) => Answer::No("refused", format!("RingFrame would not hand it over: {e:?}")),
            },
            // What the person asked, as RingFrame recorded it: for an Ask whose
            // prompt is not composed yet, it is all there is to show.
            // `unit` is an Eval sealed as rejected: the commits Undo offers.
            "commits" => self.commits(at, unit),
            // What History lists beside the sessions.
            "past" => self.past(at),
            "source" => {
                let safe =
                    !unit.is_empty() && unit.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                let path = root.join(".fab7/rf/asks").join(unit).join("source.txt");
                match std::fs::read(&path) {
                    Ok(bytes) if safe => Answer::Ok(serde_json::json!({
                        "text": String::from_utf8_lossy(&bytes)
                    })),
                    _ => Answer::No("no_record", "what was asked is not on disk".into()),
                }
            }
            "questions" => self.questions((client, call_id), at, unit),
            // `unit` is an eval id here: a record is named by the Eval, not the Ask.
            "judges" => match crate::record::read(&root, unit) {
                Some(r) => Answer::Ok(serde_json::to_value(&r).unwrap_or(serde_json::Value::Null)),
                None => Answer::No("no_record", "that check's record is not on disk".into()),
            },
            // `unit` is an eval id: the Eval view, from RingFrame's files as
            // they are now, so it can be read while the Eval runs.
            "eval" => match crate::record::eval_view(&root, unit) {
                Some(mut v) => {
                    // Called as its agent is, wherever it is named.
                    if let Ok((_, of)) = self.eval_of(at, Some(unit)) {
                        (v.title, v.agent) = self.unit_named(at, &of.unit);
                    }
                    let by = |f: weft_core::eval_view::Failed| {
                        let title = self.harness_title(at, &f.reader);
                        f.by(&title)
                    };
                    v.failed = v.failed.map(by);
                    Answer::Ok(serde_json::to_value(&v).unwrap_or(serde_json::Value::Null))
                }
                None if root.join(".fab7/rf/evals").join(unit).join("record.json").exists() => {
                    Answer::No(
                        "no_view",
                        "this Eval was judged before the Eval view; its Details show its record"
                            .into(),
                    )
                }
                None => Answer::No("no_record", "that Eval is not on disk".into()),
            },
            // `unit` is `<eval id>/<window id>`: one change's hunk.
            "window" => match unit
                .split_once('/')
                .and_then(|(e, w)| crate::record::window_text(&root, e, w))
            {
                Some(text) => Answer::Ok(serde_json::json!({ "text": text })),
                None => Answer::No("no_record", "that change is not on disk".into()),
            },
            // `unit` is a seal id here, for the same reason: a receipt is
            // named by the Seal, not by the Ask it closed.
            // Checking a receipt recomputes its subject: off the run loop.
            "seal" => {
                let (tx, unit) = (self.tx.clone(), unit.to_string());
                let on = weft_proto::JobOn { seal: Some(unit.clone()), ..Default::default() };
                let steps = vec![
                    jobs::step("step.checking_work", &[], None),
                    jobs::step("step.reading_files_now", &[], Some("files")),
                ];
                let job =
                    self.jobs.begin("seal_check", on, Some(at), Some((client, call_id)), steps);
                job.now(0);
                std::thread::spawn(move || {
                    let checked =
                        crate::ringframe::seal_checked(&root, &unit, &|p| seal_told(&job, p));
                    let answer = match checked {
                        Ok(v) => {
                            job.end(Ok(()));
                            Answer::Ok(v)
                        }
                        // RingFrame's own words for why, as the person reads them.
                        Err(crate::ringframe::Error::Refused { message, .. }) => {
                            job.end(Err(message.clone()));
                            Answer::No("refused", message)
                        }
                    };
                    let _ = tx.send(Wake::Answer { client, call_id, answer });
                });
                Answer::Later
            }
            other => Answer::No("unknown_read", format!("there is nothing called {other}")),
        }
    }

    /// Answer a client, or have it answered later. Nothing is opened or sent
    /// for a client of another protocol, or of none it named; any version's
    /// window may end or update this one.
    pub(super) fn request(&mut self, client: u64, call_id: u64, call: Call) -> Answer {
        let any = matches!(call, Call::Hello { .. } | Call::Update { .. } | Call::Shutdown);
        if !any && !self.clients.names.contains_key(&client) {
            let why = format!("say hello first: this daemon speaks protocol {PROTOCOL}");
            return Answer::No("protocol", why);
        }
        if call.changes() && self.project_of(client).is_some_and(|at| self.projects[at].closing) {
            return Answer::closing();
        }
        let by = (client, call_id);
        match call {
            Call::Once { call, .. } => self.request(client, call_id, *call),
            Call::Became { .. } => Answer::No("unknown_act_id", String::new()),
            Call::Hello { client: name, protocol } => self.hello(client, name, protocol),
            Call::Open { path, rows, cols, raw } => self.open(by, path, (rows, cols), raw),
            Call::Input { pane: weft_proto::SIGN_IN, bytes } => {
                self.type_in_sign_in(client, &bytes);
                Answer::nothing()
            }
            Call::Resize { pane: weft_proto::SIGN_IN, rows, cols } => {
                self.resize_sign_in(client, (rows, cols));
                Answer::nothing()
            }
            // RingFrame's rules need no project open.
            Call::Read { what, .. } if what == "rules" => self.rules(by),
            Call::Setup { act, harness, path, account, light } => {
                self.set_up_app(by, (&act, &harness, &account, &path), light)
            }
            Call::Turbo { on } => self.turn_turbo(on),
            Call::ConfigGet => Answer::Ok(self.config_json()),
            Call::ConfigSet { scope, key, value } => self.set_config(by, &scope, key, value),
            Call::ConfigRetire => self.retire_projects(),
            Call::PutAway { notices } => {
                self.put_away(notices);
                Answer::nothing()
            }
            Call::Voice(act) => self.voice(client, act),
            Call::RemoteView { view } => self.remote_says(client, view),
            Call::StartAtLogin { on, program, path } => {
                self.turn_start_at_login(on, &program, &path)
            }
            Call::Remote { act } if matches!(act["act"].as_str(), Some("on" | "off")) => {
                self.turn_remote(act["act"] == "on", by)
            }
            Call::Remote { act } => self.tell_remote(act),
            Call::Weave { pane, token, verb } => self.weave(by, pane, token, verb),
            // A client leaving is not the session ending. That is the point.
            // What it is done with is when its connection ends (`left`).
            Call::Detach => Answer::nothing(),
            Call::Update { version, program } => self.update_to(version, program),
            Call::Shutdown => {
                // The person's stop: the next daemon opens nothing again.
                let weft_dir = self.config.parent().unwrap_or_else(|| Path::new("."));
                crate::state::sync_open_projects(weft_dir, &[]);
                Answer::Done
            }
            call => self.in_project(by, call),
        }
    }

    /// Answer what is asked of the project the client has open.
    fn in_project(&mut self, by: (u64, u64), call: Call) -> Answer {
        let (client, _) = by;
        if matches!(call, Call::Input { .. } | Call::Session { .. }) {
            self.clients.typed(client);
        }
        if let Call::Resize { rows, cols, .. } = call {
            self.clients.sizes.insert(client, (rows, cols));
        }
        let far = self.clients.named(client, "weft-remote");
        let Some(at) = self.project_of(client) else {
            // Typed or drawn as its project closed: nobody is to be told.
            let late =
                matches!(call, Call::Input { .. } | Call::Resize { .. } | Call::CloseAgent { .. });
            return if late { Answer::nothing() } else { Answer::no_project() };
        };
        match call {
            Call::Input { pane, bytes } => {
                if !far {
                    self.type_in_terminal(at, pane, &bytes);
                }
                self.weave_typed_in(at, pane);
            }
            Call::Resize { pane, rows, cols } if !far => {
                self.resize_terminal(at, pane, (rows, cols));
            }
            Call::StartSession { harness, session, folder, account } => {
                return self.session_start(at, &harness, session, folder, account);
            }
            Call::Session { pane, verb } => return self.session_verb(client, at, pane, verb),
            Call::CloseAgent { pane } => self.close_agent(at, pane),
            Call::Stage { pane, bytes, what, why } => {
                return self.put_forward(at, pane, (what, why), bytes);
            }
            Call::EvalOpen { unit, request, harness, model, effort } => {
                let want = eval::Wanted { unit, request: Some(request), harness, model, effort };
                return self.eval_open(by, at, want);
            }
            Call::Act { act, unit, text, eval, draft } => {
                if act.starts_with("weave.") {
                    return self.weave_act(by, at, &act, unit.as_deref(), text.as_deref());
                }
                let on = On { text: text.as_deref(), eval: eval.as_deref(), draft: draft.as_ref() };
                return self.act(by, at, &act, on);
            }
            Call::Read { what, unit, pane, before, after, q } => {
                let of = agents::Reading { call: by, pane, unit, before, after };
                return self.read_in(at, &what, of, q.as_deref());
            }
            Call::Available => return self.available(at),
            Call::SkipAdd { file, line } => {
                return self.add_skip_line(at, &weft_core::skip::Fix { file, line });
            }
            Call::Resolve { pending, yes } => return self.resolve(by, at, pending, yes),
            Call::Dismiss => self.dismiss(at),
            Call::CloseProject => {
                self.close_project(at);
                self.dismiss(at);
            }
            Call::StopProject => self.stop_project(at),
            Call::Prepare => self.prepare(at),
            // The rest is the machine's, and is answered before.
            _ => {}
        }
        Answer::nothing()
    }

    /// What the machine is, for a client that speaks this protocol.
    fn hello(&mut self, client: u64, name: String, protocol: u64) -> Answer {
        if protocol == PROTOCOL {
            self.clients.names.insert(client, name);
            Answer::Ok(serde_json::json!({
                        "protocol": PROTOCOL,
                        "name": self.machine_name(),
                        "system_name": crate::machine::system_name(),
                        // What is the machine's, not a project's: Settings
                        // shows it before any project is open.
                        "harnesses": self.harness_files(),
                        "start_at_login": self.start_at_login(),
                        "voice": self.voice_view(),
                        "remote": self.clients.remote.as_ref().map(|(_, v)| v),
            "notices": self.notices.away,
                        "update": self.update.as_ref().map(|u| &u.version),
                    }))
        } else {
            Answer::No(
                "protocol",
                format!("this daemon speaks protocol {PROTOCOL}, not {protocol}"),
            )
        }
    }

    /// Open a project for a client. This resizes nothing: another window may be
    /// drawing these agents at its own size.
    fn open(
        &mut self,
        (client, call_id): (u64, u64),
        project: String,
        size: (u16, u16),
        raw: bool,
    ) -> Answer {
        // One already open keeps its agents, whatever became of its folder.
        let root = weft_core::state::normalize_project_path(Path::new(&project));
        if !root.is_dir() && !self.projects.iter().any(|p| p.root == root && !p.closed) {
            return Answer::No("no_folder", "its folder is gone".into());
        }
        self.clients.sizes.insert(client, size);
        if raw {
            self.clients.quiet.remove(&client);
        } else {
            self.clients.quiet.insert(client);
        }
        let at = self.project_at(PathBuf::from(project));
        if self.projects[at].closing {
            return Answer::closing();
        }
        self.clients.watching.insert(client, at);
        // A window holds it now; `weft remote` opening it is not one.
        if !self.clients.named(client, "weft-remote") {
            self.acted_in(at);
        }
        // An act routed to a harness with no pane yet still needs its
        // readiness, or it reads as "could not ask" rather than as a
        // missing pane.
        for harness in self.projects[at].known.routing.harnesses() {
            if !self.projects[at].known.readiness.contains_key(&harness) {
                self.look_at(at, &harness);
            }
        }
        // Read now, so a call the window makes before its answer
        // sees the record.
        self.projects[at].ledger.refresh();
        self.resume_judges(at);
        self.clients.opening.insert(client);
        // RingFrame is asked, off the run loop, whether it is set up
        // here; the window is answered with the rest once it has said.
        self.projects[at].setup.asking = true;
        let (tx, root) = (self.tx.clone(), self.projects[at].root.clone());
        std::thread::spawn(move || {
            let setup = prepare::set_up(&root, None);
            let project = at;
            let _ = tx.send(Wake::Opened { client, call_id, project, raw, setup });
        });
        Answer::Later
    }

    /// Put something in front of the person: it goes at their yes.
    fn put_forward(
        &mut self,
        at: usize,
        pane: u32,
        (what, why): (String, String),
        bytes: Vec<u8>,
    ) -> Answer {
        let id = format!("pnd_{}", self.next_pending);
        self.next_pending += 1;
        let message = Out::Pending {
            id: id.clone(),
            pane,
            what: what.clone(),
            why: why.clone(),
            payload: bytes.clone(),
            go: None,
        };
        self.projects[at].waiting.push(Waiting {
            id: id.clone(),
            pane,
            what,
            why,
            payload: bytes,
            stop: None,
            go: None,
            hidden: false,
        });
        self.clients.broadcast(at, &message);
        Answer::Ok(serde_json::json!({"pending": id}))
    }

    /// Read one thing of the project.
    fn read_in(&mut self, at: usize, what: &str, of: agents::Reading, q: Option<&str>) -> Answer {
        let (client, call_id) = of.call;
        match what {
            "conversation" => self.conversation_read(at, of, true),
            "child" => match of.pane {
                Some(pane) => self.child_conversation(at, (pane, &of.unit), of.before, of.after),
                None => Answer::no_project(),
            },
            "review" => self.reviewed(of.call, at, of.pane, &of.unit),
            "file" => self.file_located(at, (of.pane, q), &of.unit),
            "sessions" => self.earlier_sessions(at, of.after.as_deref(), q),
            // The project's files, for the message field's `@`: listed off
            // the run loop.
            "files" => {
                let (root, tx) = (self.projects[at].root.clone(), self.tx.clone());
                std::thread::spawn(move || {
                    let files = crate::files::listed(&root);
                    let answer = Answer::Ok(serde_json::json!({"files": files}));
                    let _ = tx.send(Wake::Answer { client, call_id, answer });
                });
                Answer::Later
            }
            what => self.read(client, call_id, at, what, &of.unit),
        }
    }

    /// Set an app up, or one of the accounts it runs on.
    fn set_up_app(
        &mut self,
        by: (u64, u64),
        (act, harness, account, path): (&str, &str, &str, &str),
        light: bool,
    ) -> Answer {
        match act {
            "sign_in" => self.sign_in(by, harness, sign_in::Whose::Account(account), light),
            "account_add" => self.sign_in(by, harness, sign_in::Whose::New(path), light),
            "account_rename" => self.rename_account(harness, account, path),
            "account_remove" => self.remove_account(harness, account),
            "sign_in_close" => {
                self.sign_in_left(by.0);
                Answer::nothing()
            }
            // What is installed is the machine's: no project is needed.
            _ => {
                let to = self.project_of(by.0).map_or(Viewer::Client(by.0), Viewer::Project);
                self.setup(to, (act, harness, account, path), Some(by))
            }
        }
    }

    /// The apps an agent can start on here.
    fn available(&mut self, at: usize) -> Answer {
        // A harness not asked yet is asked now, off the loop: it is
        // offered once it says it is set up.
        let unasked: Vec<String> = {
            let p = &self.projects[at];
            p.known
                .harnesses
                .iter()
                .filter(|h| {
                    self.outside.on_path(&h.program) && !p.known.readiness.contains_key(&h.name)
                })
                .map(|h| h.name.clone())
                .collect()
        };
        for name in unasked {
            self.look_at(at, &name);
        }
        let p = &self.projects[at];
        let found = starts(self.outside.as_ref(), &p.known.harnesses, &p.known.readiness);
        Answer::Ok(serde_json::json!({"starts": found}))
    }

    fn turn_turbo(&mut self, on: bool) -> Answer {
        // Every project's `turbo` in `config.toml`, the only one;
        // every client is told, a device's tree among them. No
        // project need be open.
        let key = ["turbo".to_string()];
        match self.change_config(&key, Some(&serde_json::json!(on))) {
            Answer::Ok(_) => Answer::Ok(serde_json::json!({"turbo": on})),
            other => other,
        }
    }

    /// `weft remote` says how it stands.
    fn remote_says(&mut self, client: u64, view: serde_json::Value) -> Answer {
        if !self.clients.named(client, "weft-remote") {
            return Answer::No("not_remote", "only weft remote has a view".into());
        }
        self.clients.remote = Some((client, view.clone()));
        self.remote_moved(&view);
        self.clients.broadcast_all(&Out::Remote { view });
        // Turned off before it first spoke: it was told nothing then.
        if !self.remote_wanted() {
            let stop = Out::RemoteAct { act: serde_json::json!({"act": "stop"}) };
            self.clients.send_to(client, &Line::Event(stop));
        }
        Answer::nothing()
    }

    /// Hand an act of the person's to `weft remote`.
    fn tell_remote(&mut self, act: serde_json::Value) -> Answer {
        let to = self.clients.remote.as_ref().map(|(c, _)| *c);
        let Some(to) = to.filter(|c| self.clients.sinks.contains_key(c)) else {
            return Answer::No("remote_off", "weft remote is not running".into());
        };
        self.clients.send_to(to, &Line::Event(Out::RemoteAct { act }));
        Answer::nothing()
    }

    /// The person answered what was put in front of them.
    fn resolve(&mut self, by: (u64, u64), at: usize, pending: String, yes: bool) -> Answer {
        // Taken, not read: whoever answers first answers for everyone,
        // and a second answer finds nothing to answer.
        let Some(i) = self.projects[at].waiting.iter().position(|w| w.id == pending) else {
            return Answer::No("gone", "that was already answered".into());
        };
        let w = self.projects[at].waiting.remove(i);
        self.clients.broadcast(at, &Out::Resolved { id: pending, yes });
        if !yes {
            // Its words go back to the person who declined it.
            if w.stop.is_some() || w.hidden {
                return Answer::nothing();
            }
            let text = String::from_utf8_lossy(&w.payload);
            return Answer::Ok(serde_json::json!({"text": text}));
        }
        if let Some(eval_id) = w.stop {
            return self.stop_eval(by, at, eval_id);
        }
        // Yes is the confirmation: sent at once, whatever the
        // agent's state.
        self.send_waiting(at, w);
        Answer::nothing()
    }

    /// Take a project off the list. It closes once the answer is sent: closing
    /// ends this client's connection to it.
    fn dismiss(&mut self, at: usize) {
        let root = self.projects[at].root.clone();
        let weft_dir = self.config.parent().unwrap_or_else(|| Path::new("."));
        crate::state::remove_open_project(weft_dir, &root);
        self.acted_in(at);
        self.dismissed = Some(at);
    }
}
