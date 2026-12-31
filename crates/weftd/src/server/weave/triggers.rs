//! What starts work with nobody asking: a clock, or a watch's new output.

use super::*;

/// A trigger's words, as mail for the lead.
pub(in crate::server) fn trigger_mail(from: &str, say: &str) -> Mail {
    Mail {
        id: String::new(),
        kind: MailKind::Trigger,
        from: from.into(),
        item: String::new(),
        step: String::new(),
        text: say.into(),
        state: MailState::Queued,
    }
}

/// How long a watch may take to print what it watches.
pub(super) const WATCH_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Run a watch in the home repo: what it printed, or why it failed (an exit
/// that is not 0, or nothing printed within [`WATCH_WAIT`]).
pub(in crate::server) fn run_watch(root: &Path, watch: &str) -> Result<String, String> {
    let mut command = std::process::Command::new("/bin/sh");
    command.args(["-c", watch]).current_dir(root);
    let out = crate::outside::finished(&mut command, b"", WATCH_WAIT);
    let out = out.map_err(|e| match e.kind() {
        std::io::ErrorKind::TimedOut => {
            format!("{watch} printed nothing within {} s", WATCH_WAIT.as_secs())
        }
        _ => format!("{watch} did not start: {e}"),
    })?;
    match out.status.success() {
        true => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        false => Err(format!("{watch} ended with {}", out.status)),
    }
}

impl Session {
    /// Each weave's triggers that are due: an `every` puts its words in the
    /// lead's mail.
    pub(in crate::server) fn wake_weaves(&mut self, at: usize) {
        let now = crate::turns::now_millis();
        for weave in 0..self.projects[at].teams.on.len() {
            let p = &mut self.projects[at];
            let running = &mut p.teams.on[weave];
            let on = running.work.folder.team.on.clone();
            let before = running.next.clone();
            let here = jiff::tz::TimeZone::system();
            let fired = weft_core::weave::due(&on, &mut running.next, now, &here);
            let (woken, later) = std::mem::take(&mut running.wakes)
                .into_iter()
                .partition::<Vec<Timed>, _>(|w| w.at <= now && !running.work.rests(&w.item));
            running.wakes = later;
            // With no lead, the agent that set the wake is given it as new work.
            let alone = running.work.folder.lead().is_none();
            for w in &woken {
                if alone {
                    // A test round's work comes from Test alone.
                    if !running.trial {
                        let agent = running.work.folder.agents[0].name.clone();
                        let say = format!(
                            "{}\n\nYou set this wake on {item}: `weft weave --item {item}` says \
                             what was done on it.",
                            w.text,
                            item = w.item
                        );
                        running.work.clock_says(&agent, &say, now);
                    }
                    continue;
                }
                let mut mail = trigger_mail(&format!("wake on {}", w.item), &w.text);
                mail.item = w.item.clone();
                post(&p.root, running, mail);
            }
            for i in &fired {
                if let Trigger::Watch { watch, .. } = &on[*i] {
                    let (tx, root, watch) = (self.tx.clone(), p.root.clone(), watch.clone());
                    let (weave, trigger) = (running.name.clone(), *i);
                    std::thread::spawn(move || {
                        let output = run_watch(&root, &watch);
                        let _ = tx.send(Wake::Watched { project: at, weave, trigger, output });
                    });
                }
                let Some(say) = on[*i].say() else { continue };
                // A test round's work comes from Test alone.
                if running.trial {
                    continue;
                }
                let from = match &on[*i] {
                    Trigger::At { at, .. } => format!("at {at}"),
                    Trigger::Every { every, .. } | Trigger::Watch { every, .. } => {
                        format!("every {} min", every.as_secs() / 60)
                    }
                };
                if alone {
                    let agent = running.work.folder.agents[0].name.clone();
                    running.work.clock_says(&agent, say, now);
                    continue;
                }
                begins(&p.root, running, trigger_mail(&from, say), Began::Team);
            }
            if running.next != before || !woken.is_empty() {
                keep(&p.root, running);
            }
            // A hold, the limits and the person's yes hold it as any other step.
            self.start_queued(at, weave);
            self.deliver(at, weave);
        }
    }

    /// A watch ran: the lines that changed since its last output go to the
    /// lead's mail as outside text, or with no lead are the one agent's next
    /// item; a watch that fails goes in front of the
    /// person, once until it runs again.
    pub(in crate::server) fn watch_ran(
        &mut self,
        at: usize,
        weave: &str,
        trigger: usize,
        output: Result<String, String>,
    ) {
        let p = &mut self.projects[at];
        let Some(w) = p.teams.on.iter().position(|r| r.name == weave) else { return };
        let running = &mut p.teams.on[w];
        let Some(Trigger::Watch { watch, .. }) = running.work.folder.team.on.get(trigger).cloned()
        else {
            return;
        };
        let alone = running.work.folder.lead().is_none();
        // A test round's work comes from Test alone: what changed is found
        // again once it is over.
        if alone && running.trial {
            return;
        }
        running.last.resize(running.work.folder.team.on.len(), None);
        running.failing.resize(running.work.folder.team.on.len(), false);
        match output {
            Err(why) => {
                if !running.failing[trigger] {
                    running.failing[trigger] = true;
                    let said = format!("the watch `{watch}` failed: {why}");
                    let card =
                        serde_json::json!({"kind": "watch_failed", "watch": watch, "why": why});
                    tell(&p.root, running, card, String::new(), said);
                }
            }
            Ok(now) => {
                running.failing[trigger] = false;
                let changed = running.last[trigger]
                    .as_deref()
                    .map(|last| weft_core::weave::changed_lines(last, &now))
                    .unwrap_or_default();
                running.last[trigger] = Some(now);
                if !changed.is_empty() && alone {
                    let agent = running.work.folder.agents[0].name.clone();
                    let words = outside_text(&format!("watch {watch}"), &changed.join("\n"));
                    running.work.watch_found(&agent, words, now_ms());
                } else if !changed.is_empty() {
                    let mail = Mail {
                        id: String::new(),
                        kind: MailKind::Watch,
                        from: format!("watch {watch}"),
                        item: String::new(),
                        step: String::new(),
                        text: changed.join("\n"),
                        state: MailState::Queued,
                    };
                    begins(&p.root, running, mail, Began::Team);
                }
            }
        }
        keep(&p.root, running);
        // A hold, the limits and the person's yes hold it as any other step.
        self.start_queued(at, w);
        self.deliver(at, w);
    }
}
