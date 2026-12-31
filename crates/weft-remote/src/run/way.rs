//! The way in: signing in, the tunnel, and its address.

use super::*;

/// Where the pids of the two tunnels that may run are kept.
pub(super) const KEPT: [&str; 2] = ["tunnel.pid", "tunnel-2.pid"];

/// Where the tunnel stands: ready to start, with no adapter chosen, or with
/// the chosen adapter's program missing (remote.md §7, §7a).
pub(super) enum Ready {
    Start(Tool, PathBuf),
    Choose(Vec<Tool>),
    Missing(Tool),
}

/// The chosen tunnel, if its program is where `[remote] program` says or on
/// `PATH`.
pub(super) fn chosen_tunnel(weft: &std::path::Path) -> Ready {
    let config = std::fs::read_to_string(weft.join("config.toml")).unwrap_or_default();
    let config = weft_core::config::read(&config, &Default::default());
    let chosen = config.remote().tunnel.as_deref().and_then(|id| Tool::tunnel(weft, id));
    let Some(tool) = chosen else { return Ready::Choose(Tool::tunnels(weft)) };
    match tunnel::find(config.remote().program.as_deref(), &tool.program) {
        Some(program) => Ready::Start(tool, program),
        None => Ready::Missing(tool),
    }
}

/// The tunnel adapters to choose from, as the Remote view lists them.
pub(super) fn tunnel_list(tools: &[Tool]) -> Vec<Value> {
    tools
        .iter()
        .map(|t| json!({"id": t.id, "title": t.title, "note": t.note, "guide": t.guide}))
        .collect()
}

impl Remote {
    pub(super) fn sign_in(&mut self) {
        self.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        self.cancel = Arc::default();
        self.sign_ins += 1;
        let number = self.sign_ins;
        self.view.failed = None;
        let (cancel, tx) = (self.cancel.clone(), self.tx.clone());
        let account = self.settings.account.clone();
        // Named as Settings names it now; the daemon said the system's own
        // name when this connected.
        let system = self.control.opened["system_name"].as_str();
        let name = store::machine_name(&self.settings.weft, system);
        std::thread::spawn(move || {
            account.sign_in(&name, &cancel, |step| {
                let _ = tx.send(Wake::SignIn(number, step));
            });
        });
    }

    pub(super) fn signed_in(&mut self, step: SignIn) {
        match step {
            SignIn::Code { code, url } => self.view.signing_in = Some((code, url)),
            SignIn::Joined(machine) => {
                self.view.signing_in = None;
                self.view.login = Some(machine.login.clone());
                let _ = machine.save(&self.dir);
                self.machine = Some(machine);
                self.report();
            }
            SignIn::Failed(why) => {
                self.view.signing_in = None;
                self.view.failed = (why != "cancelled").then_some(why);
            }
        }
    }

    /// Where the tunnel stands, again: start it if it can be, else say what
    /// is missing; sign in once it is up and this machine has not joined.
    pub(super) fn look(&mut self) {
        self.view.choose = None;
        self.view.chosen = None;
        self.view.missing = None;
        self.view.tunnel_why = None;
        self.view.can_change_tunnel = Tool::tunnels(&self.settings.weft).len() > 1;
        match chosen_tunnel(&self.settings.weft) {
            Ready::Start(tool, program) => {
                self.view.note = tool.note.clone();
                self.view.tunnel_title = Some(tool.title.clone());
                self.recovery.may_open_second = tool.new_address;
                // A tunnel a killed weft remote left running is stopped first.
                for kept in KEPT {
                    tunnel::stop_left(&self.dir.join(kept), &program);
                }
                self.tunnel = Some(self.start_tunnel(&tool, program, KEPT[0]));
                self.adapter = Some(tool);
                if self.machine.is_none() && self.view.signing_in.is_none() {
                    self.sign_in();
                }
            }
            Ready::Choose(tools) => self.view.choose = Some(tunnel_list(&tools)),
            Ready::Missing(tool) => {
                self.view.missing = Some(json!({"id": tool.id, "title": tool.title,
                                                "program": tool.program, "guide": tool.guide}));
                self.adapter = Some(tool);
            }
        }
    }

    /// Start this adapter's tunnel to here; its events go to the loop.
    pub(super) fn start_tunnel(
        &mut self,
        tool: &Tool,
        program: PathBuf,
        kept: &'static str,
    ) -> Running {
        self.tunnels += 1;
        let (number, tx) = (self.tunnels, self.tx.clone());
        let tunnel = Tunnel::new(program, tool.run.clone(), tool.address.clone())
            .keeping_pid(self.dir.join(kept));
        let events = tunnel.start(self.port);
        std::thread::spawn(move || {
            while let Ok(e) = events.recv() {
                if tx.send(Wake::Tunnel(number, e)).is_err() {
                    return;
                }
            }
        });
        Running { number, tunnel, kept }
    }

    /// The second tunnel is not shown until it takes the first's place.
    pub(super) fn second(&mut self, event: TunnelEvent) {
        let address = match event {
            TunnelEvent::Address(address) => Some(address),
            TunnelEvent::Ended(_) => None,
            TunnelEvent::Said(_) => return,
        };
        self.recovery.second_is(Instant::now(), address);
        self.recover();
    }

    pub(super) fn tunnel(&mut self, event: TunnelEvent) {
        match event {
            TunnelEvent::Address(address) => {
                self.view.tunnel_why = None;
                self.view.answers &= self.view.address.as_ref() == Some(&address);
                self.view.address = Some(address);
                self.view.up = true;
                // A new name is looked at once it is known everywhere.
                self.recovery.health.new_name(Instant::now());
                self.report();
            }
            TunnelEvent::Ended(why) => {
                self.view.up = false;
                self.view.tunnel_why.get_or_insert(why);
            }
            TunnelEvent::Said(line) if !self.view.up => self.view.tunnel_why = Some(line),
            TunnelEvent::Said(_) => {}
        }
    }

    /// Tell the service the address when it does not have it, off the loop;
    /// one that did not arrive is tried again.
    pub(super) fn report(&mut self) {
        let address = self.view.address.clone().filter(|_| self.view.up);
        let joined = self.machine.is_some();
        let act = self.recovery.report(Instant::now(), address.as_deref(), joined);
        self.perform(act.into_iter().collect());
    }

    /// Ask the recovery rules what is due now, and do it.
    pub(super) fn recover(&mut self) {
        let address = self.view.address.clone().filter(|_| self.view.up);
        let acts = self.recovery.tick(
            Instant::now(),
            SystemTime::now(),
            address.as_deref(),
            self.tunnel.is_some(),
            self.machine.is_some(),
        );
        self.perform(acts);
        let health = &self.recovery.health;
        if self.view.up && health.published(Instant::now()) {
            self.view.late = None;
        } else if self.view.up && self.view.late.is_none() && health.late(Instant::now()) {
            self.view.late = Some(crate::agents::now());
        }
    }

    /// Do what the recovery rules say.
    pub(super) fn perform(&mut self, acts: Vec<Act>) {
        for act in acts {
            let (account, tx, names) =
                (self.settings.account.clone(), self.tx.clone(), self.settings.names);
            match act {
                Act::LookAtTunnel(address) => {
                    std::thread::spawn(move || {
                        let seen = account.probe(&address);
                        let _ = tx.send(Wake::Probed(address, seen));
                    });
                }
                Act::LookUpName(address) => {
                    std::thread::spawn(move || {
                        let lookup = names(&address);
                        let _ = tx.send(Wake::Named(address, lookup));
                    });
                }
                Act::LookAtNetwork => {
                    std::thread::spawn(move || {
                        let _ = tx.send(Wake::Network(account.online()));
                    });
                }
                Act::Report(address) => {
                    let Some(machine) = self.machine.clone() else { continue };
                    std::thread::spawn(move || {
                        let said = account.report(&machine, &address);
                        let _ = tx.send(Wake::Reported(address, said));
                    });
                }
                Act::PokeTunnel => {
                    for t in self.tunnel.iter().chain(&self.second) {
                        t.tunnel.back();
                    }
                }
                Act::Recycle => {
                    self.view.up = false;
                    if let Some(t) = &self.tunnel {
                        t.tunnel.recycle();
                    }
                }
                Act::RecycleSecond => {
                    if let Some(t) = &self.second {
                        t.tunnel.recycle();
                    }
                }
                Act::CloseSecond => self.second = None,
                Act::OpenSecond => {
                    let first = self.tunnel.as_ref().map(|t| t.kept);
                    let kept = KEPT.into_iter().find(|k| Some(*k) != first).expect("two");
                    if let Ready::Start(tool, program) = chosen_tunnel(&self.settings.weft) {
                        self.second = Some(self.start_tunnel(&tool, program, kept));
                    }
                }
                Act::TakeSecond(address) => {
                    self.tunnel = self.second.take();
                    self.view.address = Some(address);
                    (self.view.up, self.view.answers) = (true, false);
                    self.view.tunnel_why = None;
                    self.report();
                }
            }
        }
    }

    pub(super) fn reported(&mut self, address: &str, said: Result<Report, String>) {
        match said {
            Ok(Report::Taken) => self.recovery.reported.taken(address, Instant::now()),
            Ok(Report::NotOnAnAccount) => self.left(),
            Err(_) => self.recovery.reported.failed(Instant::now()),
        }
    }

    pub(super) fn probed(&mut self, address: &str, probe: Probe) {
        let now = Instant::now();
        if self.view.address.as_deref() != Some(address) {
            return self.recovery.health.lost(now);
        }
        let answers = matches!(probe, Probe::Up);
        if self.view.answers != answers {
            self.view.answers = answers;
            self.publish();
        }
        let acts = self.recovery.seen(now, probe);
        self.perform(acts);
    }

    /// Removed from the account on the web (D1.6): forget its place there and
    /// join again as a machine that never had, so W → R shows the code.
    pub(super) fn left(&mut self) {
        self.machine = None;
        let _ = std::fs::remove_file(self.dir.join("machine.toml"));
        self.view.login = None;
        self.recovery.reported = Default::default();
        if self.tunnel.is_some() && self.view.signing_in.is_none() {
            self.sign_in();
        }
    }
}
