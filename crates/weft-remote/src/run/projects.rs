//! The open projects: what the daemon says of them, and the devices are told.

use super::*;

impl Remote {
    /// Open every project `projects.json` lists that is not open yet.
    pub(super) fn open_projects(&mut self) {
        let open: Vec<PathBuf> =
            self.projects.iter().flatten().map(|o| o.client.path.clone()).collect();
        for path in daemon::projects(&self.settings.weft.join("projects.json")) {
            if open.contains(&path) {
                continue;
            }
            let at = self.projects.len();
            if let Ok(client) =
                daemon::Project::open(&self.settings.socket, &path, at, self.tx.clone())
            {
                let mut agents = agents::Project::opened(&path, &client.opened);
                agents.name = self.own_name(&path, agents.name);
                if let Some(v) = client.opened["update"].as_str() {
                    self.update = Some(v.to_string());
                }
                let listed: Vec<Value> =
                    client.opened["pendings"].as_array().cloned().unwrap_or_default();
                let jobs = crate::jobs::Jobs::of(&client.opened["jobs"], Instant::now());
                let open = Open { client, agents, jobs };
                if !open.jobs.all().is_empty() {
                    self.to_devices(&open.jobs_message());
                }
                self.to_devices(&open.weaves_message());
                self.projects.push(Some(open));
                self.look_for_starts(at);
                for p in listed.iter().filter_map(weft_proto::pending_of) {
                    self.pending_added(at, p);
                }
                self.tell_agents();
            }
        }
    }

    /// A project's name, which devices name it by: its folder's, and with the
    /// folder that is in where another open project has that name.
    pub(super) fn own_name(&self, path: &Path, name: String) -> String {
        let taken = |name: &str| self.projects.iter().flatten().any(|o| o.agents.name == name);
        if !taken(&name) {
            return name;
        }
        let above = path.parent().and_then(Path::file_name).unwrap_or_default();
        let longer = format!("{name} ({})", above.to_string_lossy());
        if taken(&longer) { path.display().to_string() } else { longer }
    }

    /// How the agent apps stand now. What one says of itself can come long
    /// after a device read Settings: each is told what moved.
    fn apps_stand(&mut self, view: Value) {
        let before = self.supported();
        self.control_setup = view;
        let apps = self.supported();
        if apps != before {
            self.to_devices(&json!({"type": "apps", "apps": apps}));
        }
    }

    /// Whether to go on.
    pub(super) fn daemon(&mut self, heard: Heard) -> bool {
        match heard {
            Heard::Gone(CONTROL) => return false,
            Heard::Gone(at) => {
                if let Some(slot) = self.projects.get_mut(at) {
                    // Nothing goes on in a project that has gone.
                    if let Some(open) = slot.take()
                        && !open.jobs.all().is_empty()
                    {
                        let gone = json!({"type": "jobs", "project": open.agents.name, "jobs": []});
                        self.to_devices(&gone);
                    }
                }
                let lost: Vec<_> = self.calls.keys().filter(|(p, _)| *p == at).copied().collect();
                for key in lost {
                    let asked = self.calls.remove(&key).expect("a call");
                    self.error(asked.conn, &asked.req, "gone", "the project closed");
                }
                for (_, read) in self.gathering.extract_if(|_, r| r.at == at).collect::<Vec<_>>() {
                    self.error(read.conn, &read.req, "gone", "the project closed");
                }
                self.pendings.retain(|_, (p, _)| *p != at);
                self.tell_agents();
            }
            Heard::Event(CONTROL, Event::RemoteAct { act }) => return self.act(&act),
            Heard::Event(CONTROL, Event::Setup { view }) => self.apps_stand(view),
            // Every link is told of the machine's settings; its own tells
            // the devices, once.
            Heard::Event(CONTROL, Event::Config { config }) => {
                self.to_devices(&json!({"type": "settings", "settings": config}));
            }
            Heard::Event(_, Event::Config { .. }) => {}
            Heard::Event(CONTROL, Event::Notices { away }) => {
                self.away_notices = json!(away);
                self.to_devices(&json!({"type": "notices", "away": self.away_notices}));
            }
            Heard::Event(_, Event::Notices { .. }) => {}
            Heard::Event(CONTROL, Event::Voice { view }) => {
                self.voice = json!(view);
                self.to_devices(&json!({"type": "voice", "voice": self.voice}));
            }
            Heard::Event(_, Event::Voice { .. }) => {}
            Heard::Event(_, Event::Heard { listening, text, open, closed, done, fault }) => {
                self.heard(listening, (text, open), (closed, done), fault);
            }
            Heard::Event(_, Event::Update { version }) => {
                if version != self.update {
                    self.update = version;
                    let update = self.update_json();
                    self.to_devices(&json!({"type": "update", "update": update}));
                }
            }
            Heard::Event(_, Event::Presence { .. }) => self.last_presence = Some(Instant::now()),
            Heard::Event(CONTROL, _) => {}
            Heard::Answer(at, id, answer) => self.answered(at, id, answer),
            Heard::Event(at, Event::Session { state }) => {
                let open = self.projects.get_mut(at).and_then(Option::as_mut);
                if let Some(told) = open.and_then(|o| o.agents.session_heard(&state)) {
                    self.to_devices(&told);
                    self.tell_agents();
                }
            }
            Heard::Event(at, pending @ Event::Pending { .. }) => self.pending_added(at, pending),
            Heard::Event(at, Event::Progress { job }) => self.progress(at, job),
            Heard::Event(at, Event::Weave { state }) => {
                if let Some(open) = self.projects.get_mut(at).and_then(Option::as_mut) {
                    let name = state["weave"].as_str().unwrap_or_default().to_string();
                    let gone = state.clone();
                    open.agents.heard(&Event::Weave { state });
                    let view = open.agents.weave(&name).unwrap_or(gone);
                    let told = open.weave_message(&view);
                    self.to_devices(&told);
                }
            }
            Heard::Event(_, Event::Resolved { id, yes }) => {
                if self.pendings.remove(&id).is_some() {
                    self.to_devices(&json!({"type": "resolved", "id": id, "yes": yes}));
                }
            }
            Heard::Event(at, event) => {
                if matches!(event, Event::Readiness { .. }) {
                    self.look_for_starts(at);
                }
                let Some(open) = self.projects.get_mut(at).and_then(Option::as_mut) else {
                    return true;
                };
                // What the record says of a session, or of a team's work, is
                // told with it.
                let now = |open: &Open| {
                    let teams = open.agents.weaves();
                    let teams = teams.iter().map(|w| open.weave_message(w));
                    open.agents.sessions_now().into_iter().chain(teams).collect::<Vec<_>>()
                };
                let before = now(open);
                let changed = open.agents.heard(&event);
                let mut told = now(open);
                told.retain(|s| !before.contains(s));
                for session in &told {
                    self.to_devices(session);
                }
                if changed {
                    self.tell_agents();
                }
            }
        }
        true
    }

    pub(super) fn agents_message(&self) -> Value {
        let open: Vec<&agents::Project> =
            self.projects.iter().flatten().map(|o| &o.agents).collect();
        let rows: Vec<Value> = open.iter().flat_map(|p| p.rows()).collect();
        json!({"type": "agents", "agents": rows})
    }

    /// Ask the daemon what this project can start: once it opens, and when a
    /// harness's readiness changes.
    pub(super) fn look_for_starts(&mut self, at: usize) {
        if let Some(id) = self.call(at, Call::Available) {
            self.calls
                .insert((at, id), Asked { conn: 0, req: Value::Null, carries: Carries::Starts });
        }
    }

    /// What the person can start, across every open project.
    pub(super) fn harnesses(&self) -> Vec<Value> {
        self.projects.iter().flatten().flat_map(|o| o.agents.harnesses()).collect()
    }

    /// Every open project's rows of the tree (remote.md §6).
    pub(super) fn tree(&self) -> Value {
        self.projects.iter().flatten().map(|o| o.agents.tree()).collect()
    }

    pub(super) fn tell_agents(&mut self) {
        let message = self.agents_message();
        self.to_devices(&message);
        let tree = self.tree();
        if tree != self.told_tree {
            self.to_devices(&json!({"type": "tree", "tree": tree}));
            self.told_tree = tree;
        }
        let turns: Vec<(String, &str)> =
            self.projects.iter().flatten().flat_map(|o| o.agents.turns()).collect();
        self.rules.turns(&turns);
        self.push_due();
    }
}
