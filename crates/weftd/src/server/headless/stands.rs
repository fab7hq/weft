//! An agent as it stands: what its app's events make of it, and what clients
//! are told.

use super::*;

impl Agent {
    pub(super) fn new(
        pane: u32,
        harness: &Harness,
        folder: PathBuf,
        session: Option<String>,
        inboxes: &Path,
    ) -> Option<Self> {
        let how = harness.headless.clone();
        Some(Agent {
            pane,
            harness: harness.name.clone(),
            account: OWN.into(),
            named: None,
            folder,
            since: now_millis(),
            token: new_token()?,
            runs: Runs::Ended,
            run: 0,
            begun: session.is_some(),
            session,
            turn: Some(false),
            running: Vec::new(),
            done: Vec::new(),
            came: Vec::new(),
            woken: Vec::new(),
            children_said: HashMap::new(),
            children: HashMap::new(),
            list: Vec::new(),
            context: None,
            limits: Vec::new(),
            works: false,
            asks: Vec::new(),
            asked: now_millis() as u64,
            models: Models::default(),
            unsaid: None,
            signed_out: false,
            hooks: 0,
            servers: Vec::new(),
            settled: Vec::new(),
            error: None,
            stopped: None,
            queue: Queue::default(),
            open: None,
            kept: inboxes.join(format!("{}.json", new_token()?)),
            signs_at_once: false,
            picks: Vec::new(),
            turbo: false,
            how,
            allowed: Vec::new(),
            refusing: false,
            files: Default::default(),
            said: String::new(),
            goes_on: false,
            goal_going: None,
            judge: None,
            eval_line: Default::default(),
            doing: None,
        })
    }

    /// Keep it and its messages as they stand, or nothing when it is not open
    /// and has none.
    pub(super) fn keep(&self, project: &Path) -> std::io::Result<()> {
        if self.queue.0.is_empty() && self.open.is_none() {
            return match std::fs::remove_file(&self.kept) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        let kept = Kept {
            project: project.into(),
            harness: self.harness.clone(),
            account: self.account.clone(),
            folder: self.folder.clone(),
            session: self.session.clone().filter(|_| self.begun),
            pane: self.open.as_ref().map(|_| self.pane),
            messages: self.queue.clone(),
        };
        crate::kept::write(&self.kept, &serde_json::to_string(&kept)?)
    }

    /// What its messages came to, now that its process takes none or is gone.
    pub(super) fn stops_taking(&mut self) {
        let now = now_millis();
        self.queue.wait(now);
        self.queue.unsigned(now);
    }

    /// Whether it has a process, or will.
    pub(in crate::server) fn running(&self) -> bool {
        !matches!(self.runs, Runs::Ended | Runs::Untrusted)
    }

    /// Whether it runs, or stands at its harness's question about the folder.
    pub(in crate::server) fn here(&self) -> bool {
        !matches!(self.runs, Runs::Ended | Runs::Handing(Next::Nothing | Next::Closed))
    }

    /// Ask its own process what is left of the person's plan; whether it can
    /// tell.
    pub(in crate::server) fn asks_limits(&self) -> bool {
        matches!(&self.runs, Runs::Headless { process, ready: true } if process.asks_limits())
    }

    /// Whether nothing sent to it still waits to be handed over.
    pub(in crate::server) fn has_all(&self) -> bool {
        self.queue.0.iter().all(|m| m.state != State::Waiting)
    }

    /// Its turn, as a pane's is said: waiting when only its person can help.
    pub(in crate::server) fn now(&self) -> Option<Turn> {
        let stands = matches!(self.runs, Runs::Untrusted) || self.signed_out;
        match self.turn {
            _ if !self.here() => None,
            _ if stands || !self.asks.is_empty() => Some(Turn::Waiting),
            Some(true) => Some(Turn::Working),
            Some(false) => Some(Turn::Ready),
            None => None,
        }
    }

    /// It as the session index lists it.
    pub(super) fn listed(&self) -> Started {
        let session = self.session.clone();
        Started {
            running: self.here(),
            ..Started::new(self.pane, &self.harness, self.since, session)
        }
    }

    /// Whether it runs as this account of `app`.
    pub(in crate::server) fn runs_as(&self, app: &str, account: &str) -> bool {
        self.harness == app && self.account == account
    }

    /// Why it cannot be closed now, by its code, if it works.
    pub(in crate::server) fn busy(&self) -> Option<&'static str> {
        match () {
            _ if !self.here() => None,
            _ if self.turn == Some(true) || !self.asks.is_empty() => Some("turn_runs"),
            _ if !self.running.is_empty() => Some("still_runs"),
            _ => None,
        }
    }

    /// Its harness, its session's id and where it works.
    pub(in crate::server) fn who(&self) -> (String, Option<String>, PathBuf) {
        (self.harness.clone(), self.session.clone(), self.folder.clone())
    }

    /// The past of its session, while it runs with no terminal.
    pub(in crate::server) fn past(&self) -> Option<((String, String), agent::Past)> {
        let Runs::Headless { process, ready: true } = &self.runs else { return None };
        Some(((self.harness.clone(), self.session.clone()?), process.past()))
    }

    /// Whether this token is its own.
    pub(in crate::server) fn is(&self, pane: u32, token: &str) -> bool {
        self.pane == pane && self.token == token
    }

    pub(in crate::server) fn terminal(&self) -> Option<&Pane> {
        match &self.runs {
            Runs::Terminal { process, .. } => Some(&process.pane),
            _ => None,
        }
    }

    /// Whether no turn runs, as far as anything tells. In a terminal nobody
    /// typed into, none can; in one they did, only the person may know.
    pub(super) fn rests(&self) -> bool {
        let untouched = matches!(self.runs, Runs::Terminal { typed: false, .. });
        self.turn == Some(false) || (self.turn.is_none() && untouched)
    }

    /// Whether its harness's own terminal may ask something before it takes
    /// prompts.
    pub(super) fn asks_first(&self) -> bool {
        !self.works || !self.servers.is_empty()
    }

    /// The servers of its folder that the person has yet to answer about.
    pub(super) fn unanswered(&self, h: &Harness) -> Vec<String> {
        let mut names = crate::trust::servers(h, &self.folder);
        names.retain(|n| !self.settled.contains(n));
        names
    }

    /// Its session is this one from now on.
    pub(super) fn holds(&mut self, session: &str) {
        if self.session.as_deref() != Some(session) {
            self.session = Some(session.into());
            self.begun = false;
            self.allowed.clear();
            self.done.clear();
            self.children.clear();
            self.list.clear();
            self.context = None;
        }
    }

    /// What clients are shown of it.
    pub(in crate::server) fn state(&self) -> session::Session {
        let runs = match &self.runs {
            Runs::Untrusted => session::Runs::Untrusted,
            Runs::Headless { ready: true, .. } => session::Runs::Headless,
            Runs::Headless { ready: false, .. } | Runs::Handing(Next::Headless) => {
                session::Runs::Starting
            }
            Runs::Terminal { .. } => session::Runs::Terminal,
            Runs::Handing(Next::Terminal(..)) => session::Runs::Opening,
            Runs::Handing(Next::Nothing | Next::Closed) | Runs::Ended => session::Runs::Ended,
        };
        // One that cannot go before the person or its process does something is
        // not on its way.
        let goes = matches!(self.runs, Runs::Headless { .. } | Runs::Handing(Next::Headless))
            && self.asks.is_empty()
            && !self.signed_out;
        let waits = |m: &Message| m.undelivered() || (m.state == State::Waiting && !goes);
        let (inbox, sending) = self.queue.0.iter().cloned().partition(waits);
        session::Session {
            pane: self.pane,
            harness: self.harness.clone(),
            account: self.named.clone(),
            folder: self.folder.clone(),
            session: self.session.clone(),
            runs,
            turn: self.turn,
            running: self.running.clone(),
            done: self.done.clone(),
            woken: self.woken.clone(),
            list: self.list.clone(),
            context: self.context,
            limits: self.limits.clone(),
            asks: self.asks.iter().map(|(id, ask)| self.asked(*id, ask)).collect(),
            model: self.models.model.clone(),
            models: self.models.models.clone(),
            effort: self.models.effort.clone(),
            efforts: self.models.efforts.clone(),
            signed_out: self.signed_out,
            hooks_to_review: self.hooks,
            servers_to_review: self.servers.len(),
            error: self.error.clone(),
            stopped: self.stopped,
            judge: self.judge.clone(),
            unit: self.eval_line.unit.as_ref().map(|id| format!("session:{id}")),
            eval: self.eval_line.shown(self.turn == Some(true)),
            sending,
            inbox,
            doing: self.doing.as_ref().map(|(d, _)| d.clone()),
        }
    }

    /// What its own events say it does in its turn. A subagent's are its
    /// own: the step that started it says what runs.
    pub(super) fn does(&mut self, event: &Event) {
        use session::Doing;
        let now = now_millis();
        let since = |d: &Option<(Doing, Option<String>)>, same: fn(&Doing) -> Option<i64>| {
            d.as_ref().and_then(|(d, _)| same(d)).unwrap_or(now)
        };
        self.doing = match event {
            Event::Ended(_) | Event::Gone(_) => None,
            Event::Next => Some((Doing::Thinking { since: now }, None)),
            Event::Arrived(_) if self.doing.is_none() => {
                Some((Doing::Thinking { since: now }, None))
            }
            Event::Thinking { child: None, .. } => {
                let since = since(&self.doing, |d| match d {
                    Doing::Thinking { since } => Some(*since),
                    _ => None,
                });
                Some((Doing::Thinking { since }, None))
            }
            Event::Words { child: None, .. } => {
                let since = since(&self.doing, |d| match d {
                    Doing::Writing { since } => Some(*since),
                    _ => None,
                });
                Some((Doing::Writing { since }, None))
            }
            Event::Tool { id, name, input, child: None, since } => {
                let (tool, arg) = called(&self.how, &self.folder, name, input);
                let since = since.map_or(now, |s| s as i64);
                Some((Doing::Tool { tool, arg, since }, Some(id.clone())))
            }
            Event::ToolEnded { id, child: None, .. }
                if self.doing.as_ref().is_some_and(|(_, t)| t.as_ref() == Some(id)) =>
            {
                None
            }
            _ => return,
        };
    }

    /// A subagent's own conversation, as its events tell it.
    pub(super) fn child_told(&mut self, event: &Event) {
        let child = match event {
            Event::Task { child, .. }
            | Event::Words { child: Some(child), .. }
            | Event::Thinking { child: Some(child), .. }
            | Event::Tool { child: Some(child), .. }
            | Event::ToolEnded { child: Some(child), .. } => child,
            Event::Over(id, _) if self.children.contains_key(id) => id,
            _ => return,
        };
        let told = self.children.entry(child.clone()).or_insert_with(Told::new);
        match event {
            Event::Task { text, .. } => told.asked(text),
            Event::Words { text, .. } => told.said(text),
            Event::Thinking { .. } => told.thinks(),
            Event::Tool { id, name, input, .. } => {
                let (tool, arg) = called(&self.how, &self.folder, name, input);
                told.does(id, tool, arg);
            }
            Event::ToolEnded { id, ok, .. } => told.did(id, *ok),
            _ => told.over(),
        }
    }

    /// What a subagent does now, by its own events, and the last it said: its
    /// words since its last step.
    pub(super) fn child_does(&mut self, event: &Event) {
        use session::Doing;
        self.child_told(event);
        let (Event::Thinking { child: Some(id), .. }
        | Event::Words { child: Some(id), .. }
        | Event::Tool { child: Some(id), .. }
        | Event::ToolEnded { child: Some(id), .. }) = event
        else {
            return;
        };
        let Some(known) = self.running.iter_mut().find(|r| r.id == *id) else { return };
        let since = now_millis();
        known.doing = match (event, known.doing.take()) {
            (Event::Thinking { .. }, Some(d @ Doing::Thinking { .. })) => Some(d),
            (Event::Thinking { .. }, _) => Some(Doing::Thinking { since }),
            (Event::Words { text, .. }, was) => {
                self.children_said.entry(id.clone()).or_default().push_str(text);
                match was {
                    Some(d @ Doing::Writing { .. }) => Some(d),
                    _ => Some(Doing::Writing { since }),
                }
            }
            (Event::Tool { name, input, .. }, _) => {
                self.children_said.remove(id);
                let (tool, arg) = called(&self.how, &self.folder, name, input);
                Some(Doing::Tool { tool, arg, since })
            }
            _ => None,
        };
    }

    /// A request, as clients are shown it.
    pub(super) fn asked(&self, id: u64, ask: &Ask) -> session::Ask {
        let plan = match &ask.what {
            What::Permission { tool, input } => self.how.plan(tool, input),
            What::Questions(_) => None,
        };
        let what = match &ask.what {
            _ if let Some((plan, also)) = plan => session::What::Plan { plan, also },
            What::Permission { tool, input } => {
                let command = self.how.request.command(input).map(str::to_string);
                let for_session = command.is_some();
                let request = &self.how.request;
                let of = command.as_ref();
                let folder = of.and_then(|_| request.elsewhere(input, &self.folder));
                let also = of.map(|_| request.also(input)).unwrap_or_default();
                let (tool, input) = (person_calls(&self.how, tool), input.clone());
                session::What::Permission { tool, input, command, folder, also, for_session }
            }
            What::Questions(questions) => session::What::Questions { questions: questions.clone() },
        };
        session::Ask { id, child: ask.child.clone(), what }
    }

    /// What stands for a request when it comes again, for one that would run
    /// a command.
    pub(super) fn same(&self, what: &What) -> Option<(String, Value)> {
        let What::Permission { tool, input } = what else { return None };
        self.how.request.command(input)?;
        Some((tool.clone(), self.how.request.allows(input)))
    }

    /// Whether Weft answers yes for the person: to the same as they allowed
    /// for this session, and in turbo to all but a plan of its own.
    pub(super) fn allows(&self, what: &What, turbo: bool) -> bool {
        let What::Permission { tool, .. } = what else { return false };
        let plan = self.how.plan_ready.as_ref() == Some(tool);
        let before = self.same(what).is_some_and(|same| self.allowed.contains(&same));
        before || (self.turbo && turbo && !plan)
    }

    /// What it runs on until it says so itself: what its app last said a new
    /// session starts on, and what was picked.
    pub(super) fn starts_on(&mut self, offers: &Offers) {
        let (mut model, mut effort) = match self.models.model.as_str() {
            "" => (offers.model.clone(), offers.effort.clone()),
            _ => (self.models.model.clone(), self.models.effort.clone()),
        };
        for pick in &self.picks {
            match pick {
                Pick::Model(id) => (model, effort) = (id.clone(), None),
                Pick::Effort(id) => effort = Some(id.clone()),
            }
        }
        let efforts = offers.efforts(&model).unwrap_or_default().to_vec();
        self.models = Models { model, models: offers.named(), effort, efforts };
    }

    /// What its session said, and what of that streams to clients as it came.
    pub(super) fn heard(&mut self, event: Event) -> Option<Value> {
        self.does(&event);
        self.child_does(&event);
        match event {
            Event::Thinking { child, .. } => self.works_on(&child),
            Event::Ready => {
                if let Runs::Headless { ready, .. } = &mut self.runs {
                    *ready = true;
                }
                (self.signed_out, self.works) = (false, true);
                // No turn of another process is waited for.
                self.refusing = false;
                self.goal_going = None;
                if let Runs::Headless { process, .. } = &self.runs {
                    self.picks.iter().for_each(|p| process.pick(p));
                }
            }
            Event::Session(id) => self.holds(&id),
            Event::Asks(ask) => {
                self.asked += 1;
                self.asks.retain(|(_, earlier)| !ask.repeats(earlier));
                self.asks.push((self.asked, ask));
            }
            // What it says from here answers something else.
            Event::Next => self.goes_on = false,
            Event::Ended(how) => self.turn_ended(how),
            Event::Models(models) => self.models = models,
            Event::SignedOut => self.signed_out = true,
            Event::Goal(going) => self.goal_going = Some(going),
            Event::HooksToReview(n) => self.hooks = n,
            Event::Gone(why) => self.process_gone(why),
            Event::Arrived(id) => {
                self.queue.arrived(&id);
                self.goes_on = false;
                return Some(json!({"arrived": id}));
            }
            Event::NotTaken(id) => self.queue.not_taken(&id, now_millis()),
            Event::Refused(why) => return Some(json!({"refused": why})),
            Event::Words { text, child } => {
                self.works_on(&child);
                if child.is_none() {
                    if !std::mem::replace(&mut self.goes_on, true) {
                        self.said.clear();
                    }
                    self.said += &text;
                }
                return Some(json!({"words": text, "child": child}));
            }
            Event::Tool { id, name, input, child, .. } => {
                self.works_on(&child);
                self.goes_on &= child.is_some();
                return Some(json!({"tool": name, "id": id, "input": input, "child": child}));
            }
            Event::ToolEnded { id, ok, child } => {
                return Some(json!({"tool_ended": id, "ok": ok, "child": child}));
            }
            Event::Began(new) => self.one_began(new),
            Event::Woke(id) => {
                let known = self.running.iter().find(|r| r.id == id)?.clone();
                self.comes(known, None);
            }
            Event::Over(id, how) => self.one_over(id, how),
            Event::Printed(id, line) => {
                if let Some(known) = self.running.iter_mut().find(|r| r.id == id) {
                    known.printed = line;
                }
            }
            Event::Listed(list) => self.list = list,
            Event::Task { .. } => {}
            Event::Context(context) => self.context = context,
            // The account's, not the session's.
            Event::Limits(_) => {}
        }
        None
    }

    fn turn_ended(&mut self, how: agent::End) {
        self.turn = Some(false);
        // A turn it starts by itself names no prompt: its words are its own.
        self.goes_on = false;
        self.refusing = false;
        // A subagent that works on still waits for its answer.
        let works = |id: &String| self.running.iter().any(|r| r.id == *id);
        self.asks.retain(|(_, ask)| ask.child.as_ref().is_some_and(works));
        // One that names each as it takes it may still do so.
        if !self.signs_at_once {
            self.queue.unsigned(now_millis());
        }
        self.error = match how {
            agent::End::Failed(why) => Some(why),
            _ => None,
        };
    }

    fn process_gone(&mut self, why: String) {
        // One that only says so still runs, and is waited for.
        let process = std::mem::replace(&mut self.runs, Runs::Ended);
        std::thread::spawn(move || drop(process));
        // It says so again once it has ended: that is no other news.
        self.run += 1;
        self.stopped = (self.turn == Some(true)).then(now_millis);
        self.turn = Some(false);
        self.asks.clear();
        self.running.clear();
        self.children_said.clear();
        self.stops_taking();
        self.error = Some(why);
    }

    /// Something began to run beside its turn, or is told again.
    fn one_began(&mut self, new: agent::Running) {
        match self.running.iter_mut().find(|r| r.id == new.id) {
            Some(known) => {
                let (doing, printed) = (known.doing.take(), std::mem::take(&mut known.printed));
                *known = agent::Running { since: known.since, doing, printed, ..new };
            }
            None => {
                // Taken up again as its session is, it never ended.
                self.came.retain(|(id, _)| *id != new.id);
                self.done.retain(|d| d.id != new.id);
                self.running.push(new);
            }
        }
    }

    /// Something that ran beside its turn is over.
    fn one_over(&mut self, id: String, how: Option<agent::How>) {
        // Nobody waits for its answer now.
        self.asks.retain(|(_, ask)| ask.child.as_ref() != Some(&id));
        let said = self.children_said.remove(&id).unwrap_or_default();
        let at = self.running.iter().position(|r| r.id == id);
        let Some(was) = at.map(|at| self.running.remove(at)) else { return };
        if was.kind != agent::Kind::Wake && self.turn == Some(false) {
            self.comes(was.clone(), how);
        }
        if was.kind == agent::Kind::Agent {
            let said = weft_core::markdown::first_line(&said);
            let (name, since, at) = (was.name, was.since, now_millis());
            self.done.push(agent::Done { id, name, since, at, how, said });
        }
    }

    /// What an event says to the team it works for, as a hook would.
    pub(super) fn to_team(&self, event: &Event) -> Option<(Sent, Option<String>)> {
        let mut sent = Sent {
            harness: self.harness.clone(),
            session: self.session.clone().unwrap_or_default(),
            goal_going: self.goal_going,
            ..Default::default()
        };
        let mut said = None;
        let state = match event {
            Event::Arrived(id) => {
                let m = self.queue.0.iter().find(|m| m.id == *id)?;
                (sent.forward, sent.prompt) = (Some("prompt".into()), Some(m.text.clone()));
                "working"
            }
            Event::Tool { child: None, .. } if self.turn != Some(true) => "working",
            Event::Words { child: None, .. } if self.turn != Some(true) => "working",
            Event::Thinking { child: None, .. } if self.turn != Some(true) => "working",
            Event::Asks(_) => "waiting",
            Event::Ended(how) => {
                said = Some(self.said.clone());
                if let agent::End::Failed(why) = how {
                    (sent.outcome, said) = (Some("failed".into()), Some(why.clone()));
                }
                "turn_ended"
            }
            _ => return None,
        };
        sent.state = Some(state.into());
        Some((sent, said))
    }

    /// What its receipts are still to say of its session, given what they say
    /// `last`: its own stream tells it, whether or not its harness's hooks
    /// run. None in its own terminal, which tells Weft nothing, and while
    /// nothing was said in the session.
    pub(super) fn unrecorded(&self, last: Option<Turn>) -> Option<Sent> {
        let session = self.session.clone().filter(|_| self.begun && self.judge.is_none())?;
        let (now, process) = match &self.runs {
            // One that ran here: its process is gone, or being ended.
            _ if !self.here() && self.run > 0 => (Turn::Ended, None),
            Runs::Headless { process, ready: true } => {
                let now = match (self.turn == Some(true), last) {
                    _ if !self.asks.is_empty() => Turn::Waiting,
                    (true, _) => Turn::Working,
                    // Taken up again, and nothing said yet.
                    (false, Some(Turn::Ended | Turn::Ready)) => Turn::Ready,
                    (false, _) => Turn::TurnEnded,
                };
                (now, Some(process.leader()))
            }
            _ => return None,
        };
        if last == Some(now) {
            return None;
        }
        let started = process.and_then(|pid| Some((pid, crate::process::life(pid)?.start)));
        Some(Sent {
            harness: self.harness.clone(),
            session,
            state: json!(now).as_str().map(Into::into),
            outcome: (now == Turn::TurnEnded && self.error.is_some()).then(|| "failed".into()),
            asking: Some(now == Turn::Waiting),
            pid: started.as_ref().map(|(pid, _)| *pid),
            pid_start: started.map(|(_, start)| start),
            ..Default::default()
        })
    }

    /// The agent itself works: it goes on by turns nobody prompted.
    pub(super) fn works_on(&mut self, child: &Option<String>) {
        if child.is_none() {
            (self.turn, self.begun) = (Some(true), true);
        }
    }

    pub(super) fn comes(&mut self, what: agent::Running, how: Option<agent::How>) {
        let (at, kind, name) = (now_millis(), what.kind, what.name);
        self.came.push((what.id, Woken { at, kind, name, how }));
    }

    /// What began the turn that runs since `before`, when nobody prompted it.
    /// A goal goes on by itself, whatever else ended.
    pub(super) fn began_by(&mut self, before: Option<bool>) -> Vec<Woken> {
        if self.turn != Some(true) || before == Some(true) {
            return Vec::new();
        }
        let came = std::mem::take(&mut self.came);
        let goal = self.goal_going == Some(true);
        came.into_iter().filter(|_| !goal).map(|(_, woken)| woken).collect()
    }
}

fn person_calls(how: &weft_core::headless::Headless, tool: &str) -> String {
    how.tools.get(tool).cloned().unwrap_or_else(|| tool.to_string())
}

/// What a person calls a tool, and what this call of it is about.
fn called(
    how: &weft_core::headless::Headless,
    folder: &Path,
    name: &str,
    input: &Value,
) -> (String, String) {
    (person_calls(how, name), crate::files::short(&first_line(input, &how.request), folder))
}

/// The first line of what a tool was given: the command it runs, else its
/// first text.
pub(super) fn first_line(input: &Value, request: &weft_core::headless::Request) -> String {
    let text = match input {
        Value::String(s) => Some(s.as_str()),
        _ => request.command(input).or_else(|| input.as_object()?.values().find_map(Value::as_str)),
    };
    text.and_then(|t| t.lines().next()).unwrap_or_default().chars().take(200).collect()
}
