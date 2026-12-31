//! `config.get`, `config.set` and `config.retire`: this machine's settings,
//! read and changed from any client. A change is written to `config.toml` and
//! applied to every open project at once; what Weft would not read is
//! refused, and nothing written. A RingFrame setting is also RingFrame's to
//! read: it is asked first.

use super::*;

/// What a project knows of the machine: its settings, its harnesses and what
/// each answers about itself.
pub(super) struct Known {
    /// Which harness takes which act here.
    pub routing: weft_core::routing::Routing,
    /// Whether clients tell the person when an agent needs them.
    pub notify: bool,
    /// Whether agents started here get their harness's turbo flags.
    pub turbo: bool,
    pub readiness: std::collections::HashMap<String, weft_core::readiness::Readiness>,
    /// The harnesses Weft has a file for, read when the project opened, and
    /// the files it could not read.
    pub harnesses: weft_core::harness::Harnesses,
    pub unread: Vec<String>,
}

impl Session {
    /// This machine's settings: the file's tables as written, what applies,
    /// what Weft did not read, what projects' own tables still say, and what
    /// each agent app offers to run on.
    pub(super) fn config_json(&self) -> serde_json::Value {
        let mut machine = tables(&std::fs::read_to_string(&self.config).unwrap_or_default());
        if let Some(tables) = machine.as_object_mut() {
            tables.remove("projects");
        }
        let read = crate::routing::read_at(&self.config, &self.harness_files());
        let ringframe = read
            .ringframe_override()
            .and_then(|o| serde_json::from_str::<serde_json::Value>(&o).ok());
        let what_stops = self.what_stops(&read, &machine);
        serde_json::json!({
            "machine": machine,
            "effective": {
                "name": weft_core::machine::effective(read.name(), &crate::machine::system_name()),
                "routing": routing_json(&read.routing()),
                "turbo": read.turbo(),
                "notify": read.notify(),
                "ringframe": ringframe,
                "keep_days": read.keep_days(),
                "keep_files_days": read.keep_files_days(),
            },
            "unknown": read.unknown,
            "ignored": read.ignored,
            "leftover": read.leftover,
            "retired": read.retired,
            "what_stops": what_stops,
            "unreadable": read.unreadable,
            "models": self.models.all(&self.accounts.all),
            "steps": self.steps(),
        })
    }

    /// The steps a message can be sent with, as they stand now.
    pub(super) fn steps(&self) -> Vec<weft_core::steps::Set> {
        let harnesses = self.harness_files();
        let read = crate::routing::read_at(&self.config, &harnesses);
        let shipped = self.config.with_file_name("steps").join("steps.toml");
        let shipped = std::fs::read_to_string(shipped).unwrap_or_default();
        weft_core::steps::sets(&harnesses, &weft_core::steps::Rules::read(&shipped), &read)
    }

    /// What changes for each project whose own settings stop, in the words
    /// every client shows.
    fn what_stops(
        &self,
        read: &weft_core::config::Config,
        machine: &serde_json::Value,
    ) -> Vec<serde_json::Value> {
        if read.retired.is_empty() {
            return Vec::new();
        }
        let harnesses = self.harness_files();
        let title = |name: &str| {
            let known = harnesses.iter().find(|h| h.name == name);
            known.map_or(name.to_string(), |h| h.title.clone())
        };
        let reads = machine["eval"]["debate"]["harness"].as_str();
        let reads = reads.or(machine["routing"]["eval"].as_str());
        let rules = crate::ringframe::rules(read.ringframe_override().as_deref());
        let never = rules.ok().map(|r| r["judges"]["deny"].clone());
        let never = never.and_then(|n| serde_json::from_value::<Vec<String>>(n).ok());
        let rows =
            weft_core::config::what_stops(&read.retired, reads, &never.unwrap_or_default(), &title);
        let said = |(name, said)| serde_json::json!({"name": name, "said": said});
        rows.into_iter().map(said).collect()
    }

    /// What Weft and the person's devices call this machine: the name set in
    /// Settings, else the system's own.
    pub(super) fn machine_name(&self) -> String {
        let read = crate::routing::read_at(&self.config, &Default::default());
        weft_core::machine::effective(read.name(), &crate::machine::system_name())
    }

    /// The settings an Eval opened now takes, read from the file as it is.
    /// Refused while the file cannot be read, or while projects' own settings
    /// stopped and the person has not looked at what that changes: either
    /// could send work to another reader, or allow a reader more.
    pub(super) fn settings_for_eval(&self, at: usize) -> Result<weft_core::config::Config, Answer> {
        let read = crate::routing::read_at(&self.config, &self.projects[at].known.harnesses);
        if read.unreadable {
            let why = "config.toml cannot be read: no Eval starts until it is mended";
            return Err(Answer::No("settings_unreadable", why.into()));
        }
        if !read.retired.is_empty() {
            let why = "projects have no settings of their own now: look at Settings first";
            return Err(Answer::No("settings_review", why.into()));
        }
        Ok(read)
    }

    /// The person has seen what stops with projects' own settings: their
    /// tables are taken out, and the file as it was is kept beside it.
    pub(super) fn retire_projects(&mut self) -> Answer {
        let retired = crate::routing::keep_copy(&self.config).and_then(|()| {
            crate::routing::change(&self.config, weft_core::config::without_projects)
        });
        if let Err(why) = retired {
            return Answer::No("config", why);
        }
        self.reread_config();
        Answer::Ok(self.config_json())
    }

    /// `config.set`: a `ringframe` key is asked of RingFrame first, off the
    /// run loop; any other is changed at once.
    pub(super) fn set_config(
        &mut self,
        (client, call_id): (u64, u64),
        scope: &str,
        key: Vec<String>,
        value: Option<serde_json::Value>,
    ) -> Answer {
        if scope != "machine" || key.first().is_some_and(|k| k == "projects") {
            return Answer::No("scope", "settings are this machine's, for every project".into());
        }
        if key.is_empty() {
            return Answer::No("config", "which setting: the key is empty".into());
        }
        // The login service is written with the option, as ☰'s switch does,
        // for the weft running here and the PATH it was started with.
        if key == ["service", "start_at_login"] {
            let Some(on) = value.as_ref().and_then(serde_json::Value::as_bool) else {
                return Answer::No("config", "start_at_login is on or off".into());
            };
            let program = std::env::current_exe().unwrap_or_default();
            let path = std::env::var("PATH").unwrap_or_default();
            return match self.turn_start_at_login(on, &program.to_string_lossy(), &path) {
                Answer::Ok(_) => {
                    self.reread_config();
                    Answer::Ok(self.config_json())
                }
                other => other,
            };
        }
        // The name is kept only while it differs from the system's own:
        // emptied, or set to the system's again, it goes.
        if key == ["name"] {
            let value = match &value {
                None => None,
                Some(serde_json::Value::String(typed)) => {
                    weft_core::machine::to_keep(typed, &crate::machine::system_name())
                        .map(serde_json::Value::String)
                }
                Some(_) => return Answer::No("config", "a machine's name is words".into()),
            };
            return self.change_config(&key, value.as_ref());
        }
        if key[0] != "ringframe" {
            return self.change_config(&key, value.as_ref());
        }
        let known = self.harness_files();
        let candidate = crate::routing::text(&self.config)
            .and_then(|text| checked_edit(&text, &key, value.as_ref(), &known));
        let candidate = match candidate {
            Ok(candidate) => candidate,
            Err(why) => return Answer::No("config", why),
        };
        let layers = weft_core::config::read(&candidate, &known).ringframe_override();
        let Some(layers) = layers else {
            return self.change_config(&key, value.as_ref());
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let wake = match crate::ringframe::reads_overrides(&layers) {
                Ok(()) => Wake::ConfigChecked { client, call_id, key, value },
                Err(e) => {
                    Wake::Answer { client, call_id, answer: Answer::No("config", refusal(e)) }
                }
            };
            let _ = tx.send(wake);
        });
        Answer::Later
    }

    /// One key set, or taken out, with what it leaves outdated, then applied
    /// everywhere. Refused when Weft would not read the result.
    pub(super) fn change_config(
        &mut self,
        key: &[String],
        value: Option<&serde_json::Value>,
    ) -> Answer {
        let known = self.harness_files();
        let changed = crate::routing::change(&self.config, |text| {
            let mut out = checked_edit(text, key, value, &known)?;
            for path in self.outdated(text, &out, key, &known) {
                out = checked_edit(&out, &path, None, &known)?;
            }
            Ok(out)
        });
        if let Err(why) = changed {
            return Answer::No("config", why);
        }
        self.reread_config();
        Answer::Ok(self.config_json())
    }

    /// What a change of the app or the model that reads an Eval leaves in the
    /// settings of another one.
    fn outdated(
        &self,
        was: &str,
        now: &str,
        key: &[String],
        known: &weft_core::harness::Harnesses,
    ) -> Vec<Vec<String>> {
        let (was, now) = (tables(was), tables(now));
        let key: Vec<&str> = key.iter().map(String::as_str).collect();
        let reads = now["eval"]["debate"]["harness"].as_str().or(now["routing"]["eval"].as_str());
        let all = self.models.all(&self.accounts.all);
        let offers = reads.and_then(|h| all.get(h)).filter(|o| !o.models.is_empty());
        let file = reads.and_then(|h| known.find(h)?.eval.as_ref());
        let efforts = file.map(|e| &e.efforts[..]).unwrap_or_default();
        weft_core::eval_stages::outdated(&was, &now, &key, offers, efforts)
    }

    /// `config.toml` read again for every project, and every client told:
    /// the settings, and turbo when that moved.
    fn reread_config(&mut self) {
        self.sent_cleared = None;
        for at in 0..self.projects.len() {
            let p = &mut self.projects[at];
            let config = crate::routing::read_at(&self.config, &p.known.harnesses);
            p.known.routing = config.routing();
            p.known.notify = config.notify();
            // How long ended sessions are kept may have moved: looked at again.
            p.roster.archived = None;
            let turbo = config.turbo();
            let moved = turbo != p.known.turbo;
            p.known.turbo = turbo;
            if moved {
                self.clients.broadcast(at, &Out::Turbo { on: turbo });
            }
        }
        self.clients.broadcast_all(&Out::Config { config: self.config_json() });
        self.voice_moved();
    }
}

fn tables(text: &str) -> serde_json::Value {
    let read = text.parse::<toml::Table>().ok().and_then(|t| serde_json::to_value(t).ok());
    read.unwrap_or_else(|| serde_json::json!({}))
}

/// `text` with the value at `path` set or taken out, refused when Weft would
/// not read something the change brought.
fn checked_edit(
    text: &str,
    path: &[String],
    value: Option<&serde_json::Value>,
    known: &weft_core::harness::Harnesses,
) -> Result<String, String> {
    let path: Vec<&str> = path.iter().map(String::as_str).collect();
    let was = weft_core::config::read(text, known);
    let out = weft_core::config::edit(text, &path, value)?;
    let now = weft_core::config::read(&out, known);
    let unread: Vec<&str> = now
        .unknown
        .iter()
        .chain(&now.ignored)
        .filter(|n| !was.unknown.contains(n) && !was.ignored.contains(n))
        .map(String::as_str)
        .collect();
    if unread.is_empty() {
        Ok(out)
    } else {
        Err(format!("Weft would not read {}: nothing was changed", unread.join(", ")))
    }
}

/// What RingFrame said when it would not read the settings, in its words.
fn refusal(e: crate::ringframe::Error) -> String {
    let crate::ringframe::Error::Refused { message, .. } = e;
    format!("RingFrame would not read it ({message}): nothing was changed")
}
