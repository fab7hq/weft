//! `config.get` and `config.set`: Weft's settings read and changed from any
//! client. A change is written to `config.toml` and applied to every open
//! project at once; what Weft would not read is refused, and nothing written.
//! A RingFrame setting is also RingFrame's to read: it is asked first.

use super::*;

/// Keys only the machine has: a project's would be ignored. Turbo is every
/// project's only (weft-after-desktop ADR-0003 D4), and the name and how long
/// ended sessions are kept are the machine's own.
const MACHINE_ONLY: [&str; 7] =
    ["notify", "service", "remote", "harnesses", "turbo", "name", "sessions"];

impl Session {
    /// A project's settings, or with none open the machine's: the file's
    /// machine tables and the project's as written, what applies there, and
    /// what Weft did not read.
    pub(super) fn config_json(&self, at: Option<usize>) -> serde_json::Value {
        let text = std::fs::read_to_string(&self.config).unwrap_or_default();
        let p = at.map(|at| &self.projects[at]);
        let mut machine = text
            .parse::<toml::Table>()
            .ok()
            .and_then(|t| serde_json::to_value(t).ok())
            .unwrap_or_else(|| serde_json::json!({}));
        let project =
            p.and_then(|p| machine["projects"].get(p.root.to_string_lossy().as_ref()).cloned());
        if let Some(tables) = machine.as_object_mut() {
            tables.remove("projects");
        }
        let read = crate::routing::read_at(&self.config, &self.harnesses_at(at));
        let ringframe = match p {
            Some(p) => p.ringframe.clone(),
            None => read.machine_ringframe_override(),
        };
        let ringframe =
            ringframe.as_deref().and_then(|o| serde_json::from_str::<serde_json::Value>(o).ok());
        let routing = match p {
            Some(p) => routing_json(&p.routing),
            None => routing_json(&read.machine_routing()),
        };
        serde_json::json!({
            "machine": machine,
            "project": project,
            "effective": {
                "name": weft_core::machine::effective(read.name(), &crate::machine::system_name()),
                "routing": routing,
                "turbo": p.map_or_else(|| read.turbo(), |p| p.turbo),
                "notify": p.map_or_else(|| read.notify(), |p| p.notify),
                "ringframe": ringframe,
                "export": p.map(|p| read.export(&p.root)),
                "keep_days": read.keep_days(),
            },
            "unknown": read.unknown,
            "ignored": read.ignored,
            "leftover": read.leftover,
        })
    }

    /// The harness files a project read when it opened, or with none the
    /// machine's as they are now.
    pub(super) fn harnesses_at(&self, at: Option<usize>) -> weft_core::harness::Harnesses {
        match at {
            Some(at) => self.projects[at].harnesses.clone(),
            None => self.harness_files(),
        }
    }

    /// What Weft and the person's devices call this machine: the name set in
    /// Settings, else the system's own.
    pub(super) fn machine_name(&self) -> String {
        let read = crate::routing::read_at(&self.config, &Default::default());
        weft_core::machine::effective(read.name(), &crate::machine::system_name())
    }

    /// `config.set`: a `ringframe` key is asked of RingFrame first, off the
    /// run loop; any other is changed at once.
    pub(super) fn set_config(
        &mut self,
        client: u64,
        call_id: u64,
        at: Option<usize>,
        scope: String,
        key: Vec<String>,
        value: Option<serde_json::Value>,
    ) -> Answer {
        // The login service is written with the option, as ☰'s switch does,
        // for the weft running here and the PATH it was started with.
        if scope == "machine" && key == ["service", "start_at_login"] {
            let Some(on) = value.as_ref().and_then(serde_json::Value::as_bool) else {
                return Answer::No("config", "start_at_login is on or off".into());
            };
            let program = std::env::current_exe().unwrap_or_default();
            let path = std::env::var("PATH").unwrap_or_default();
            return match self.turn_start_at_login(on, &program.to_string_lossy(), &path) {
                Answer::Ok(_) => {
                    self.reread_config();
                    Answer::Ok(self.config_json(at))
                }
                other => other,
            };
        }
        // The name is kept only while it differs from the system's own:
        // emptied, or set to the system's again, it goes.
        if scope == "machine" && key == ["name"] {
            let value = match &value {
                None => None,
                Some(serde_json::Value::String(typed)) => {
                    weft_core::machine::to_keep(typed, &crate::machine::system_name())
                        .map(serde_json::Value::String)
                }
                Some(_) => return Answer::No("config", "a machine's name is words".into()),
            };
            return self.change_config(at, &scope, &key, value.as_ref());
        }
        if key.first().map(String::as_str) != Some("ringframe") {
            return self.change_config(at, &scope, &key, value.as_ref());
        }
        let path = match self.path_of(at, &scope, &key) {
            Ok(path) => path,
            Err(no) => return no,
        };
        let text = std::fs::read_to_string(&self.config).unwrap_or_default();
        let known = self.harnesses_at(at);
        let candidate = match checked_edit(&text, &path, value.as_ref(), &known) {
            Ok(candidate) => candidate,
            Err(why) => return Answer::No("config", why),
        };
        let read = weft_core::config::read(&candidate, &known);
        let layers = match at {
            Some(at) => read.ringframe_override(&self.projects[at].root),
            None => read.machine_ringframe_override(),
        };
        let Some(layers) = layers else {
            return self.change_config(at, &scope, &key, value.as_ref());
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let wake = match crate::ringframe::reads_overrides(&layers) {
                Ok(()) => Wake::ConfigChecked { client, call_id, project: at, scope, key, value },
                Err(e) => {
                    Wake::Answer { client, call_id, answer: Answer::No("config", refusal(e)) }
                }
            };
            let _ = tx.send(wake);
        });
        Answer::Later
    }

    /// One key set, or taken out, in `scope` (`machine` or `project`), then
    /// applied everywhere. Refused when Weft would not read the result.
    pub(super) fn change_config(
        &mut self,
        at: Option<usize>,
        scope: &str,
        key: &[String],
        value: Option<&serde_json::Value>,
    ) -> Answer {
        let path = match self.path_of(at, scope, key) {
            Ok(path) => path,
            Err(no) => return no,
        };
        let known = self.harnesses_at(at);
        let changed =
            crate::routing::change(&self.config, |text| checked_edit(text, &path, value, &known));
        if let Err(why) = changed {
            return Answer::No("config", why);
        }
        self.reread_config();
        Answer::Ok(self.config_json(at))
    }

    /// Where `key` lives in `config.toml` for `scope`.
    fn path_of(
        &self,
        at: Option<usize>,
        scope: &str,
        key: &[String],
    ) -> Result<Vec<String>, Answer> {
        let Some(first) = key.first() else {
            return Err(Answer::No("config", "which setting: the key is empty".into()));
        };
        let mut path = match scope {
            "machine" => Vec::new(),
            "project" if MACHINE_ONLY.contains(&first.as_str()) => {
                return Err(Answer::No(
                    "config",
                    format!("{first} is this machine's: set it for every project"),
                ));
            }
            "project" => match at {
                Some(at) => vec![
                    "projects".to_string(),
                    self.projects[at].root.to_string_lossy().into_owned(),
                ],
                None => return Err(Answer::no_project()),
            },
            other => {
                return Err(Answer::No(
                    "config",
                    format!("{other}: the scope is machine or project"),
                ));
            }
        };
        path.extend(key.iter().cloned());
        Ok(path)
    }

    /// `config.toml` read again for every project, and each project's clients
    /// told: its settings, and its turbo when that moved.
    fn reread_config(&mut self) {
        for at in 0..self.projects.len() {
            let p = &mut self.projects[at];
            let config = crate::routing::read_at(&self.config, &p.harnesses);
            p.routing = config.routing(&p.root);
            p.ringframe = config.ringframe_override(&p.root);
            p.notify = config.notify();
            // How long ended sessions are kept may have moved: looked at again.
            p.archived = None;
            let turbo = config.turbo();
            let moved = turbo != p.turbo;
            p.turbo = turbo;
            if moved {
                self.clients.broadcast(at, &Out::Turbo { on: turbo });
            }
            let body = self.config_json(Some(at));
            self.clients.broadcast(at, &Out::Config { config: body });
        }
        // A window with no project open holds the machine's settings.
        let body = self.config_json(None);
        let unwatched: Vec<u64> = self
            .clients
            .sinks
            .keys()
            .filter(|c| !self.clients.watching.contains_key(c))
            .copied()
            .collect();
        for c in unwatched {
            self.clients.send_to(c, &Line::Event(Out::Config { config: body.clone() }));
        }
    }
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
