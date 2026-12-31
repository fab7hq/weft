//! What a device reads: a record, a file, an Eval made of several parts, and
//! the conversation it follows.

use super::*;

/// The subagent a device means, when it means one's conversation.
pub(super) fn child_of(m: &Value) -> Result<Option<String>, Refusal> {
    match &m["child"] {
        Value::Null => Ok(None),
        Value::String(id) => Ok(Some(id.clone())),
        _ => Err(("bad_request", "child is a subagent's id".into())),
    }
}

/// The read of one thing by its name, whole.
fn whole(what: &str, unit: &str) -> Call {
    Call::Read {
        what: what.into(),
        unit: unit.into(),
        pane: None,
        before: None,
        after: None,
        q: None,
    }
}

impl Remote {
    /// A device's read, by what it asks for.
    pub(super) fn read(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        if req.is_null() {
            return Err(("bad_request", "a read is answered by its req".into()));
        }
        match m["what"].as_str() {
            Some("conversation") => self.read_conversation(conn, m, req),
            Some("sessions") => self.read_sessions(conn, m, req),
            Some("file") => self.read_file(conn, m, req),
            Some("files") => self.read_files(conn, m, req),
            Some("work") => self.read_work(conn, m, req),
            Some("seal") => self.read_seal(conn, m, req),
            Some("receipt") => self.read_receipt(conn, m, req),
            Some("detail") => self.read_detail(conn, m, req),
            Some("review") => self.read_listed("review", conn, m, req),
            Some("commits") => self.read_listed("commits", conn, m, req),
            Some("questions") => self.read_listed("questions", conn, m, req),
            Some("past") => self.read_listed("past", conn, m, req),
            Some("eval_view") => {
                let at = self.project_named(m)?;
                let id = m["eval"].as_str().ok_or(("bad_request", "no eval".to_string()))?;
                let reads = vec![(Part::View, "eval", id.to_string())];
                self.gather(conn, req, at, Gather::EvalView, reads)
            }
            _ => Err((
                "not_allowed",
                "a device reads conversation, review, detail, work, seal, receipt, sessions, \
                 past, commits, questions, file, files or eval_view"
                    .into(),
            )),
        }
    }

    /// A conversation: a running agent's or its subagent's, or that of an
    /// ended session of a project, by its harness and id.
    fn read_conversation(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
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
        self.ask(at, call, conn, req, Carries::Conversation(named, child))
    }

    /// The earlier sessions, which are weftd's to page and search.
    fn read_sessions(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        let at = self.project_named(m)?;
        let call = Call::Read {
            what: "sessions".into(),
            unit: String::new(),
            pane: None,
            before: None,
            after: m["after"].as_str().map(str::to_string),
            q: m["q"].as_str().map(str::to_string),
        };
        self.ask(at, call, conn, req, Carries::Sessions)
    }

    /// A file an agent's conversation pointed at, or an ended session's of a
    /// project, or one of the project's teams': weftd locates only those, and
    /// the answer carries a private link to it.
    fn read_file(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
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
        self.ask(at, call, conn, req, Carries::File)
    }

    /// The names of the project's files, for the message field's `@`.
    fn read_files(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        let (at, _) = self.agent(m)?;
        let sought = m["q"].as_str().unwrap_or_default().to_string();
        self.ask(at, whole("files", ""), conn, req, Carries::Files(sought))
    }

    /// A piece of work of a project, answered at once from what this process
    /// holds: no read reaches weftd for a page.
    fn read_work(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        let at = self.project_named(m)?;
        let agents = &self.projects[at].as_ref().expect("an open project").agents;
        let id = m["unit"].as_str().ok_or(("bad_request", "no unit".to_string()))?;
        let work = agents.work(id, now_millis())?;
        self.send(conn, json!({"type": "ok", "req": req, "work": work}));
        Ok(true)
    }

    /// A Seal's facts, at once too; whether its receipt holds is its own read.
    fn read_seal(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        let at = self.project_named(m)?;
        let agents = &self.projects[at].as_ref().expect("an open project").agents;
        let id = m["seal"].as_str().ok_or(("bad_request", "no seal".to_string()))?;
        let seal = agents.seal(id, None, m["after"].as_str())?;
        self.send(conn, json!({"type": "ok", "req": req, "seal": seal}));
        Ok(true)
    }

    /// Whether a Seal's receipt still holds: RingFrame checks it against the
    /// work as it is now, which takes a while.
    fn read_receipt(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        let at = self.project_named(m)?;
        let id = m["seal"].as_str().ok_or(("bad_request", "no seal".to_string()))?;
        let agents = &self.projects[at].as_ref().expect("an open project").agents;
        agents.seal(id, None, None)?;
        self.ask(at, whole("seal", id), conn, req, Carries::Receipt(id.into()))
    }

    /// What an Eval of a session would read, by its agent, or of a team's
    /// item by its name; the commits Undo offers for rejected work, or the
    /// questions an Eval left for its Seal, by the Eval; or what History lists
    /// beside the sessions.
    fn read_listed(
        &mut self,
        what: &'static str,
        conn: u64,
        m: &Value,
        req: &Value,
    ) -> Result<bool, Refusal> {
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
        self.ask(at, call, conn, req, Carries::Read(what))
    }

    /// An Ask on the board: the person's words, and the prompt made of them
    /// once there is one.
    fn read_detail(&mut self, conn: u64, m: &Value, req: &Value) -> Result<bool, Refusal> {
        let id = m["unit"].as_str().ok_or(("bad_request", "no unit".to_string()))?;
        let found = self.projects.iter().enumerate().find_map(|(at, o)| {
            o.as_ref().and_then(|o| o.agents.unit(id)).map(|u| (at, u.clone()))
        });
        let (at, unit) = found.ok_or(("no_unit", format!("{id} is not on the board")))?;
        let mut reads = vec![(Part::Source, "source", unit.ask_id.clone())];
        if !unit.requested_only {
            reads.push((Part::Prompt, "wording", unit.ask_id.clone()));
        }
        self.gather(conn, req, at, Gather::Work(Box::new(unit)), reads)
    }

    /// Start an answer made of several parts, and ask the daemon for each.
    fn gather(
        &mut self,
        conn: u64,
        req: &Value,
        at: usize,
        of: Gather,
        reads: Vec<(Part, &str, String)>,
    ) -> Result<bool, Refusal> {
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
    pub(super) fn read_part(&mut self, g: u64, part: Part, what: &str, unit: String) {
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
    pub(super) fn gathered(&mut self, g: u64, part: Part, answer: Option<Value>) {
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

    /// `follow {agent, after, also}`: this device shows these agents'
    /// Conversations, each from its cursor, at most `PANES`; one it already
    /// follows keeps the cursor it was read to. `follow null` stops them all.
    pub(super) fn follow(&mut self, conn: u64, m: &Value) -> Result<bool, Refusal> {
        let also = match &m["also"] {
            Value::Array(list) => list.iter().collect(),
            Value::Null => Vec::new(),
            one => vec![one],
        };
        let was =
            self.conns.get_mut(&conn).map(|c| std::mem::take(&mut c.following)).unwrap_or_default();
        let mut next: Vec<crate::run::Following> = Vec::new();
        for f in std::iter::once(m).chain(also).filter(|f| !f["agent"].is_null()).take(PANES) {
            let (at, pane) = self.agent(f)?;
            let whose = Whose { at, pane, child: child_of(f)? };
            if next.iter().any(|n| n.whose == whose) {
                continue;
            }
            let after = f["after"].as_str().ok_or(("bad_request", "no after".to_string()))?;
            next.push(match was.iter().find(|w| w.whose == whose) {
                Some(w) => {
                    crate::run::Following { whose, after: w.after.clone(), reading: w.reading }
                }
                None => crate::run::Following { whose, after: after.into(), reading: false },
            });
        }
        if let Some(c) = self.conns.get_mut(&conn) {
            c.following = next;
        }
        Ok(false)
    }

    /// The device's follow of this conversation, if it still has one.
    pub(super) fn following(
        &mut self,
        conn: u64,
        whose: &Whose,
    ) -> Option<&mut crate::run::Following> {
        let c = self.conns.get_mut(&conn)?;
        c.following.iter_mut().find(|f| f.whose == *whose)
    }

    /// Once a second: what each followed agent's file added, one read at a
    /// time for each. Nothing is read while no device follows one.
    pub(in crate::run) fn read_followed(&mut self) {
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
    pub(super) fn followed(&mut self, conn: u64, whose: &Whose, answer: Option<Value>) {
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
