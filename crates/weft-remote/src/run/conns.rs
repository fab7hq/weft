//! The devices' connections: who each is, and pairing.

use super::*;

impl Remote {
    pub(super) fn socket(&mut self, s: Socket) {
        match s {
            Socket::Opened(id, outbox) => {
                let since = Instant::now();
                let conn = Conn { outbox, since, device: None, seen: None, following: Vec::new() };
                self.conns.insert(id, conn);
            }
            Socket::Closed(id) => {
                self.conns.remove(&id);
                self.unheard(id);
                if self.asking.as_ref().is_some_and(|a| a.conn == id) {
                    self.asking = None;
                }
            }
            Socket::Message(id, text) => self.message(id, &text),
        }
    }

    pub(super) fn send(&self, conn: u64, message: Value) {
        if let Some(c) = self.conns.get(&conn) {
            c.outbox.send(message.to_string());
        }
    }

    /// Say why, then close.
    pub(super) fn refuse(&self, conn: u64, code: &str) {
        if let Some(c) = self.conns.get(&conn) {
            c.outbox.send(json!({"type": "refused", "code": code}).to_string());
            c.outbox.finish();
        }
    }

    pub(super) fn close(&self, conn: u64) {
        if let Some(c) = self.conns.get(&conn) {
            c.outbox.close();
        }
    }

    /// To every device that said hello.
    pub(super) fn to_devices(&self, message: &Value) {
        let text = message.to_string();
        for c in self.conns.values().filter(|c| c.device.is_some()) {
            c.outbox.send(text.clone());
        }
    }

    pub(super) fn message(&mut self, conn: u64, text: &str) {
        let Ok(m) = serde_json::from_str::<Value>(text) else { return self.close(conn) };
        let device = self.conns.get(&conn).and_then(|c| c.device.clone());
        match (m["type"].as_str(), device) {
            (Some("hello"), None) => self.hello(conn, &m),
            (Some("pair"), None) => self.pair(conn, &m),
            // Nothing else before a hello.
            (_, None) => self.close(conn),
            (_, Some(_)) => self.request(conn, &m),
        }
    }

    pub(super) fn hello(&mut self, conn: u64, m: &Value) {
        let (device, token) =
            (m["device"].as_str().unwrap_or(""), m["token"].as_str().unwrap_or(""));
        // A page from another version is told so, rather than forgotten.
        if m["v"] != VERSION {
            return self.refuse_version(conn, &m["v"]);
        }
        if !self.devices.admits(device, token) {
            return self.refuse(conn, "unknown_device");
        }
        if let Some(d) = self.devices.get_mut(device) {
            d.last_seen = agents::now();
        }
        let _ = self.devices.save();
        if let Some(c) = self.conns.get_mut(&conn) {
            c.device = Some(device.to_string());
        }
        let machine = self.machine.as_ref().map(|m| json!({"id": m.id, "name": m.name}));
        let agents = self.agents_message()["agents"].clone();
        let sessions: Vec<Value> =
            self.projects.iter().flatten().flat_map(|o| o.agents.sessions_now()).collect();
        let pendings: Vec<Value> = self.pendings.values().map(|(_, p)| p.clone()).collect();
        self.send(
            conn,
            json!({"type": "welcome", "v": VERSION, "epoch": self.epoch, "machine": machine,
                   "vapid": self.vapid, "agents": agents, "sessions": sessions,
                   "tree": self.tree(),
                   "harnesses": self.harnesses(), "pendings": pendings,
                   "update": self.update_json(), "notices": self.away_notices,
                   "voice": self.voice,
                   "panes": PANES, "message": ["files"]}),
        );
        // Each open project's jobs, so a device that connects while one
        // runs shows it, and one that missed an Eval that could not open
        // shows why.
        let jobs: Vec<Value> = self.projects.iter().flatten().map(Open::jobs_message).collect();
        for message in jobs {
            self.send(conn, message);
        }
        // And its weaves, running or not.
        let weaves: Vec<Value> = self.projects.iter().flatten().map(Open::weaves_message).collect();
        for message in weaves {
            self.send(conn, message);
        }
    }

    /// Refused for its version, saying which side is the newer, so the page
    /// says what to do: reload it, or update Weft here.
    pub(super) fn refuse_version(&self, conn: u64, v: &Value) {
        let newer = if v.as_u64().is_some_and(|v| v > VERSION) { "page" } else { "machine" };
        if let Some(c) = self.conns.get(&conn) {
            c.outbox
                .send(json!({"type": "refused", "code": "version", "newer": newer}).to_string());
            c.outbox.finish();
        }
    }

    pub(super) fn pair(&mut self, conn: u64, m: &Value) {
        if m["v"] != VERSION {
            return self.refuse_version(conn, &m["v"]);
        }
        // Not signed in to Weft's service: only the person here can fix it.
        let Some(machine) = &self.machine else { return self.refuse(conn, "signed_out") };
        let now = agents::now() / 1000;
        let checked = devices::check(
            &self.settings.key,
            m["assertion"].as_str().unwrap_or(""),
            now,
            &machine.id,
            machine.github_id,
        );
        let device = m["device"].as_str().unwrap_or("");
        let name = m["name"].as_str().unwrap_or("").chars().take(64).collect::<String>();
        let Ok(a) =
            checked.and_then(|a| if a.device == device { Ok(a) } else { Err("another device") })
        else {
            // A stranger's request never reaches the person.
            return self.refuse(conn, "not_owner");
        };
        if name.is_empty() || self.asking.is_some() || !self.gate.may_ask(Instant::now()) {
            return self.refuse(conn, "busy");
        }
        self.asking = Some(Asking {
            conn,
            device: a.device,
            name,
            login: a.login,
            since: Instant::now(),
            at: agents::now(),
        });
        self.send(conn, json!({"type": "asking"}));
    }

    pub(super) fn answer_asking(&mut self, device: &str, yes: bool) {
        if self.asking.as_ref().is_none_or(|a| a.device != device) {
            return;
        }
        let a = self.asking.take().expect("asking");
        if !yes {
            return self.refuse(a.conn, "denied");
        }
        let token = self.devices.allow(&a.device, &a.name, &a.login, agents::now());
        let _ = self.devices.save();
        self.send(a.conn, json!({"type": "paired", "token": token}));
    }
}
