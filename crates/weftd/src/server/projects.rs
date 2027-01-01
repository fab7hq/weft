//! The projects that are open: opened, shown, and closed once nobody needs
//! them.

use super::*;

impl Session {
    /// Ask one harness what it has, off the run loop.
    ///
    /// Asking costs two processes and can take seconds; doing it here would
    /// stop every pane in every project while it ran. The answer comes back as
    /// a `Wake` and is told to whoever is watching.
    pub(super) fn look_at(&mut self, at: usize, name: &str) {
        use weft_core::readiness::Readiness;
        let (tx, name) = (self.tx.clone(), name.to_string());
        let found = self.projects[at].known.harnesses.find(&name).cloned();
        let (out, accounts) = (self.outside.clone(), self.accounts.clone());
        std::thread::spawn(move || {
            let out = out.as_ref();
            let Some(h) = found.as_ref() else {
                let _ = tx.send(Wake::Readiness {
                    project: Some(at),
                    harness: name,
                    state: Readiness::Unknown,
                });
                return;
            };
            // A harness that is starting up can fail to answer once; ask again
            // before settling on "could not tell".
            // It is ready as soon as one of its accounts is.
            let check = || {
                let all = accounts.each(h).into_iter();
                let mut said = all.map(|(_, h)| crate::readiness::check(out, &h));
                let first = said.next().unwrap_or(Readiness::Unknown);
                if first.is_ready() { first } else { said.find(|r| r.is_ready()).unwrap_or(first) }
            };
            let mut state = check();
            for _ in 0..2 {
                if state != Readiness::Unknown {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
                state = check();
            }
            let _ = tx.send(Wake::Readiness { project: Some(at), harness: name, state });
        });
    }

    /// Tell each project's clients when its record has moved, or an agent's
    /// state has.
    pub(super) fn follow_the_record(&mut self) {
        self.clear_sent_when_due();
        for at in 0..self.projects.len() {
            if self.projects[at].closed {
                continue;
            }
            self.recheck(at);
            self.look_at_judges(at);
            self.close_idle_weave_panes(at);
            self.end_tested(at);
            self.wake_weaves(at);
            self.find_stalls(at);
            self.find_asking(at);
            if std::mem::take(&mut self.projects[at].teams.resume) {
                self.resume_weaves(at);
            }
            self.coach_rounds(at);
            self.read_making(at);
            self.tell_weaves(at);
            self.tell_board(at);
            self.eval_lines_follow(at);
            self.archive_when_due(at);
            self.tell_agents(at);
            self.read_first_prompts(at);
        }
    }

    /// Someone acted in this project: it is no longer only reopened, and the
    /// rule every project closes by holds for it again.
    pub(super) fn acted_in(&mut self, at: usize) {
        if self.projects.get_mut(at).and_then(|p| p.reopened.take()).is_some() {
            self.clients.broadcast(at, &Out::Reopened { since: None });
        }
    }

    /// The projects open here, beside `config.toml`, synced atomically to both
    /// `state.json` and `projects.json` (`ADR-0003`).
    pub(super) fn write_projects(&self) {
        if self.reopening {
            return;
        }
        let open: Vec<_> = self
            .projects
            .iter()
            .filter(|p| !p.closed)
            .map(|p| weft_core::projects::Opened { path: p.root.clone(), opened: p.opened })
            .collect();
        let weft_dir = self.config.parent().unwrap_or_else(|| Path::new("."));
        crate::state::sync_open_projects(weft_dir, &open);
    }

    /// Tell the windows what the record says, when it has moved since they
    /// were last told.
    pub(super) fn tell_board(&mut self, at: usize) {
        if self.projects[at].ledger.to_tell() {
            let board = self.board_of(at);
            self.clients.broadcast(at, &board);
        }
    }

    /// The board and the records behind it. Read here so that nothing opens a
    /// file to draw a frame.
    pub(super) fn board_of(&mut self, at: usize) -> Out {
        let units = self.projects[at].ledger.units();
        let root = self.projects[at].root.clone();
        let record = self.projects[at].ledger.record();
        let of_asks = units.iter().filter_map(|u| u.check.as_ref()).map(|c| &c.eval_id);
        let of_units = record.evals.iter().filter(|e| e.of.is_some()).map(|e| &e.id);
        let records = of_asks
            .chain(of_units)
            .filter_map(|id| {
                let read = crate::record::read(&root, id)?;
                Some((id.clone(), serde_json::to_value(read).ok()?))
            })
            .collect::<serde_json::Map<_, _>>();
        let work = weft_core::work::work(&units, &record);
        Out::Units { units: units.to_vec(), records: serde_json::Value::Object(records), work }
    }

    /// The project this client is watching, if it has opened one.
    pub(super) fn project_of(&self, client: u64) -> Option<usize> {
        self.clients.watching.get(&client).copied()
    }

    /// A client's connection ended. A client leaving is not the session
    /// ending: its agents keep running. Only what was its own is forgotten,
    /// and a project it leaves with no window and no agent running closes.
    pub(super) fn left(&mut self, client: u64) {
        self.sign_in_left(client);
        self.voice_left(client);
        let had = self.clients.watching.remove(&client);
        self.clients.opening.remove(&client);
        self.clients.sinks.remove(&client);
        self.clients.sizes.remove(&client);
        self.clients.quiet.remove(&client);
        self.clients.names.remove(&client);
        if let Some(at) = had {
            self.close_if_idle(at);
        }
    }

    /// Close a project no client has open and none of whose agents runs: it
    /// stays listed only while there is someone or something in it. `weft
    /// remote` opens every listed project for the devices, so it does not
    /// count; its connection to a closed project ends, and it lets go of the
    /// project too.
    pub(super) fn close_if_idle(&mut self, at: usize) {
        let windows = self
            .clients
            .watching
            .iter()
            .any(|(c, p)| *p == at && !self.clients.named(*c, "weft-remote"));
        let Some(p) = self.projects.get_mut(at).filter(|p| !p.closed) else { return };
        let held = !p.closing && (windows || p.reopened.is_some());
        if held || p.in_use() {
            return;
        }
        p.closed = true;
        // Off the list before anyone hears of it: `weft remote` opens again
        // what it lists.
        self.write_projects();
        self.clients.broadcast(at, &Out::Closed);
        let others: Vec<u64> =
            self.clients.watching.iter().filter(|(_, p)| **p == at).map(|(c, _)| *c).collect();
        for c in others {
            if let Some(s) = self.clients.sinks.remove(&c) {
                let _ = s.shutdown(std::net::Shutdown::Both);
            }
            self.clients.watching.remove(&c);
        }
        self.board.forget_project(at);
    }

    /// The person closed this project: its Evals, its teams' work and its
    /// agents stop, and it closes once they have ended (`close_if_idle`).
    pub(super) fn close_project(&mut self, at: usize) {
        self.projects[at].closing = true;
        self.stop_project(at);
    }

    /// The project's Evals, its teams' work and its agents stop. A window that
    /// opens it before they have ended has its teams on again.
    pub(super) fn stop_project(&mut self, at: usize) {
        self.projects[at].teams.stopped = true;
        self.close_judges(at);
        self.close_teams(at);
        let panes: Vec<u32> = self.projects[at].roster.agents.iter().map(|a| a.pane).collect();
        for pane in panes {
            self.close_agent(at, pane);
        }
    }

    /// The project at this path, opened if this is the first client to ask.
    pub(super) fn project_at(&mut self, root: PathBuf) -> usize {
        let root = weft_core::state::normalize_project_path(&root);
        match self.projects.iter().position(|p| p.root == root && !p.closed) {
            Some(at) => {
                let teams = &mut self.projects[at].teams;
                teams.resume |= std::mem::take(&mut teams.stopped);
                self.projects[at].root = root;
                at
            }
            None => {
                let ledger = crate::ledger::Ledger::at(&root);
                // Every receipt read once, now: weftd writes the rest.
                let turns =
                    crate::turns::Turns::load(&crate::receipts::project_dir(&self.receipts, &root));
                let (harnesses, unread) = self.harness_files_read();
                let config = crate::routing::read_at(&self.config, &harnesses);
                let judged = judges::sessions(&root);
                let teamed = weave::team_sessions(&root);
                let unseated = judges::benched(&root);
                // Harnesses a test hands over are its fixture of a machine
                // set up for RingFrame; the files' harnesses are asked.
                let ready = |h: &weft_core::harness::Harness| {
                    (h.name.clone(), weft_core::readiness::Readiness::Ready)
                };
                let given = self.harnesses.as_ref().filter(|_| self.assume_ready);
                let readiness = given.map(|h| h.iter().map(ready).collect()).unwrap_or_default();
                self.projects.push(Project {
                    opened: crate::turns::now_millis(),
                    known: config::Known {
                        routing: config.routing(),
                        notify: config.notify(),
                        turbo: config.turbo(),
                        readiness,
                        harnesses,
                        unread,
                    },
                    root,
                    roster: agents::Roster::new(turns),
                    ledger,
                    waiting: Vec::new(),
                    evals: eval::Evals { judged, unseated, ..Default::default() },
                    teams: weave::Teams::of(teamed),
                    setup: Default::default(),
                    closed: false,
                    closing: false,
                    reopened: None,
                });
                let at = self.projects.len() - 1;
                self.write_projects();
                self.read_weaves(at);
                self.read_inboxes(at);
                at
            }
        }
    }

    /// The answer to opening a project: everything a window draws it from.
    pub(super) fn opened(&mut self, at: usize, raw: bool) -> Answer {
        self.first_language();
        self.projects[at].ledger.refresh();
        let Out::Units { units, records, work } = self.board_of(at) else { unreachable!() };
        let weaves = self.weave_views(at);
        let told = &self.projects[at].roster.told;
        let (sessions, earlier) = (&told.shown, told.earlier);
        // Everything comes back in the answer — the board, the agents,
        // and each terminal's screen with its history — rather than as
        // events sent before it. A client that waits for its answer
        // cannot miss what it asked for, and events from here on carry
        // only what changes: output numbered after the screen's.
        let sessions_now: Vec<_> =
            self.projects[at].roster.agents.iter().map(|a| a.state()).collect();
        let project = &self.projects[at];
        let screens: Vec<_> = project
            .roster
            .agents
            .iter()
            .filter_map(|a| Some((a.pane, a.terminal()?)))
            .filter(|_| raw)
            .map(|(id, pane)| {
                let (bytes, seq, (rows, cols)) = pane.screen_at(HISTORY_MAX);
                weft_proto::screen_json(&weft_proto::OpenScreen {
                    pane: id,
                    seq,
                    rows,
                    cols,
                    bytes,
                })
            })
            .collect();
        Answer::Ok(serde_json::json!({
            // An app newer than this Weft asks nothing of it that it does not do.
            "version": env!("CARGO_PKG_VERSION"),
            "units": serde_json::to_value(&units).unwrap_or_default(),
            "records": records,
            "work": work,
            "screens": screens,
            // The agents that run with no terminal, each as its
            // `session.state` event says it.
            "sessions": sessions_now,
            // What is already waiting on a person, so a client that
            // arrives after it was staged can still answer it.
            "remote": self.clients.remote.as_ref().map(|(_, v)| v),
            "notices": self.notices.away,
            "pendings": self.projects[at]
                .waiting
                .iter()
                .map(|w| {
                    weft_proto::pending_json(
                        &w.id,
                        w.pane,
                        &w.what,
                        &w.why,
                        if w.hidden { &[] } else { &w.payload },
                        w.go.as_ref(),
                    )
                })
                .collect::<Vec<_>>(),
            "readiness": readiness_json(&self.projects[at].known.readiness),
            "routing": routing_json(&self.projects[at].known.routing),
            "agents": {"sessions": sessions, "earlier": earlier, "zone": crate::turns::zone()},
            "notify": self.projects[at].known.notify,
            "turbo": self.projects[at].known.turbo,
            "start_at_login": self.start_at_login(),
            "voice": self.voice_view(),
            "reopened": self.projects[at].reopened,
            "update": self.update.as_ref().map(|u| &u.version),
            "harnesses": &self.projects[at].known.harnesses,
            // Harness files that would not read, to be said once.
            "unread": &self.projects[at].known.unread,
            // What it still needs before RingFrame is set up in it.
            "setup": self.projects[at].setup.needs,
            // What takes a while here and on the machine, as `progress` says.
            "jobs": self.board.of(at, std::time::Instant::now()),
            // Every weave here, running or not, as `weave.state` says each.
            "weaves": weaves,
            // The templates `weft weave new --template` can write from.
            "weave_templates": weave_setup::templates(&self.config.with_file_name("weaves")),
        }))
    }
}
