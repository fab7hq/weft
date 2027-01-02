//! What each agent app on this machine offers to run on: its models and
//! their efforts. The apps are asked in the background, all at once, when the
//! daemon starts and once the person looked at them or changed one. What each
//! said is kept beside `config.toml` until it says otherwise, there or as a
//! session of it starts.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use weft_core::accounts::{Accounts, OWN};
use weft_core::models::{Model, Models, Offers, Said};

use super::{Out, Session, Wake};
use crate::agent;
use crate::harness::Harness;
use crate::turns::now_millis;

#[derive(Default)]
pub(super) struct Kept {
    said: BTreeMap<String, Said>,
    /// Those being asked now.
    asking: BTreeSet<String>,
    /// Of those, the ones to ask again after: an app changed meanwhile.
    again: BTreeSet<String>,
}

pub(super) enum Did {
    /// The apps were looked at for the person; or one was changed.
    Looked { changed: bool },
    /// These are on the machine.
    Here { apps: Vec<App>, changed: bool },
    /// One app's answer and its version; no answer when it could not tell.
    Said(Box<App>, Option<Offers>, Option<String>),
}

/// One app as one of its accounts, by the key its answer is kept under.
#[derive(Clone)]
pub(super) struct App {
    pub key: String,
    pub run: Harness,
}

/// The app's own account is kept under its name, as an app without accounts.
pub(super) fn key(app: &str, account: &str) -> String {
    if account == OWN { app.into() } else { format!("{app}/{account}") }
}

fn file(config: &Path) -> PathBuf {
    config.with_file_name("models.json")
}

impl Kept {
    pub(super) fn read(config: &Path) -> Self {
        Kept { said: crate::kept::json(&file(config)).unwrap_or_default(), ..Default::default() }
    }

    pub(super) fn of(&self, harness: &str, account: &str) -> Option<&Offers> {
        self.said.get(&key(harness, account)).map(|s| &s.offers)
    }

    /// What each app offers: its first account's, for what no project says.
    pub(super) fn all(&self, accounts: &Accounts) -> Models {
        let apps: BTreeSet<&str> =
            self.said.keys().map(|k| k.split('/').next().unwrap_or(k)).collect();
        let of = |app: &str| {
            let first = accounts.of(app).into_iter().next()?;
            Some((app.to_string(), self.of(app, &first.id)?.clone()))
        };
        apps.into_iter().filter_map(of).collect()
    }
}

impl Session {
    /// Ask every app again. One being asked is asked again after only when an
    /// app changed.
    pub(super) fn ask_models(&mut self, changed: bool) {
        // A test's daemon, handed its harnesses, starts none by itself.
        if self.harnesses.is_some() {
            return;
        }
        let (tx, out, harnesses) = (self.tx.clone(), self.outside.clone(), self.harness_files());
        let accounts = self.accounts.clone();
        std::thread::spawn(move || {
            let here = |h: &&Harness| out.on_path(&h.program);
            let each = |h: &Harness| {
                let name = h.name.clone();
                let all = accounts.each(h).into_iter();
                all.map(move |(a, run)| App { key: key(&name, &a.id), run })
            };
            let apps = harnesses.iter().filter(here).flat_map(each).collect();
            let _ = tx.send(Wake::Models(Did::Here { apps, changed }));
        });
    }

    /// Each on its own: a slow one holds up no other.
    fn ask_app(&mut self, app: App) {
        self.models.asking.insert(app.key.clone());
        let (tx, out) = (self.tx.clone(), self.outside.clone());
        // Of Weft's own and empty: nothing of the person's is opened.
        let folder = self.socket.with_file_name("models");
        let kept = Self::agents_kept(&self.config);
        std::thread::spawn(move || {
            let _ = std::fs::create_dir_all(&folder);
            let offers = out.offers(&app.run, &folder, &kept);
            let version = offers.as_ref().and_then(|_| crate::onboarding::version(&*out, &app.run));
            let _ = tx.send(Wake::Models(Did::Said(Box::new(app), offers, version)));
        });
    }

    pub(super) fn models_did(&mut self, did: Did) {
        match did {
            Did::Looked { changed } => self.ask_models(changed),
            Did::Here { apps, changed } => {
                let mut said = self.models.said.clone();
                said.retain(|name, _| apps.iter().any(|a| a.key == *name));
                self.keep_models(said);
                self.keep_limits_of(&apps);
                for app in apps {
                    if !self.models.asking.contains(&app.key) {
                        self.ask_app(app);
                    } else if changed {
                        self.models.again.insert(app.key);
                    }
                }
            }
            Did::Said(app, offers, version) => {
                self.models.asking.remove(&app.key);
                // What it said before stands where it cannot tell.
                if let Some(mut offers) = offers {
                    let mut said = self.models.said.clone();
                    if let Some(before) = said.get(&app.key).filter(|_| offers.model.is_empty()) {
                        offers.model.clone_from(&before.offers.model);
                        offers.effort.clone_from(&before.offers.effort);
                    }
                    said.insert(app.key.clone(), Said { version, at: now_millis(), offers });
                    self.keep_models(said);
                }
                if self.models.again.remove(&app.key) {
                    return self.ask_app(*app);
                }
                // After its models: it is started for one thing at a time.
                self.ask_limits(*app, true);
            }
        }
    }

    /// A session of this account that starts lists its models too: `listed`,
    /// each with its efforts, where its protocol does so. `on` is what a new
    /// one began on, for an app that does not say it when asked.
    pub(super) fn models_heard(
        &mut self,
        (harness, account): (&str, &str),
        listed: Option<Vec<Model>>,
        on: Option<&agent::Models>,
    ) {
        let mut said = self.models.said.clone();
        let Some(s) = said.get_mut(&key(harness, account)) else { return };
        if let Some(models) = listed {
            (s.offers.models, s.at) = (models, now_millis());
        }
        if let Some(on) = on.filter(|_| s.offers.model.is_empty()) {
            (s.offers.model, s.offers.effort) = (on.model.clone(), on.effort.clone());
        }
        self.keep_models(said);
    }

    fn keep_models(&mut self, said: BTreeMap<String, Said>) {
        if said == self.models.said {
            return;
        }
        let text = serde_json::to_string_pretty(&said).unwrap_or_default();
        if let Err(e) = crate::kept::write(&file(&self.config), &text) {
            eprintln!("weft: the apps' models are not kept: {e}");
        }
        let before = self.models.all(&self.accounts.all);
        self.models.said = said;
        if self.models.all(&self.accounts.all) != before {
            self.clients.broadcast_all(&Out::Config { config: self.config_json() });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use serde_json::{Value, json};
    use weft_core::harness::fixture;
    use weft_core::models::Model;
    use weft_proto::{Call, Line, Lines, PROTOCOL};

    use super::*;
    use crate::outside::Fixed;

    struct Window {
        lines: Lines<UnixStream>,
        writer: UnixStream,
        calls: u64,
    }

    impl Window {
        fn call(&mut self, call: Call) -> Value {
            self.calls += 1;
            weft_proto::send(&mut self.writer, &Line::Call { id: self.calls, call }.encode())
                .unwrap();
            loop {
                match self.lines.next().unwrap().expect("the daemon runs") {
                    Line::Result { id, result } if id == self.calls => return result,
                    Line::Error { id, message, .. } if id == self.calls => panic!("{message}"),
                    _ => {}
                }
            }
        }

        /// The models, once they are as `good` says.
        fn models(&mut self, good: impl Fn(&Value) -> bool) -> Value {
            for _ in 0..200 {
                let models = self.call(Call::ConfigGet)["models"].clone();
                if good(&models) {
                    return models;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            panic!("never so: {}", self.call(Call::ConfigGet)["models"]);
        }

        fn look(&mut self) {
            let (harness, path) = Default::default();
            self.call(Call::Setup {
                act: "look".into(),
                harness,
                path,
                account: String::new(),
                light: false,
            });
        }
    }

    fn on(model: &str) -> Offers {
        let one = Model { id: model.into(), name: model.to_uppercase(), efforts: Vec::new() };
        Offers { model: model.into(), effort: None, models: vec![one] }
    }

    #[test]
    fn the_apps_models_are_asked_at_start_and_after_a_look_and_kept() {
        let tmp = tempfile::Builder::new().prefix("md").tempdir_in("/tmp").unwrap();
        let config = tmp.path().join("config.toml");
        let files = tmp.path().join("harnesses");
        std::fs::create_dir_all(&files).unwrap();
        for name in ["antigravity", "codex", "grok"] {
            std::fs::write(files.join(format!("{name}.toml")), fixture::text(name)).unwrap();
        }
        let before = json!({"codex": on("old"), "grok": on("grok-1"), "gone": on("x")});
        std::fs::write(file(&config), before.to_string()).unwrap();

        let offers = Arc::new(Mutex::new(Models::from([("codex".into(), on("gpt-1"))])));
        let world = ["agy", "codex", "grok"].iter().fold(Fixed::new(), |w, p| w.exists(p));
        let world = world.silent("antigravity").with_offers(offers.clone());
        let socket = tmp.path().join("weft.sock");
        let (at, cfg) = (socket.clone(), config.clone());
        std::thread::spawn(move || Session::serve_in(&at, &cfg, None, world.shared()));
        while !weft_proto::is_live(&socket) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let writer = UnixStream::connect(&socket).unwrap();
        let lines = Lines::new(writer.try_clone().unwrap());
        let mut w = Window { lines, writer, calls: 0 };
        w.call(Call::Hello { client: "test".into(), protocol: PROTOCOL });

        // Antigravity, asked before them, holds up no other. Grok Build could
        // not tell: what it said before stands.
        let models = w.models(|m| m.get("gone").is_none() && m["codex"]["model"] == "gpt-1");
        assert_eq!(models, json!({"codex": on("gpt-1"), "grok": on("grok-1")}));
        let kept = Kept::read(&config);
        assert_eq!(json!(kept.all(&Accounts::default())), models);
        assert!(kept.said["codex"].at > 0 && kept.said["grok"].at == 0, "when each said it");

        offers.lock().unwrap().insert("codex".into(), on("gpt-2"));
        w.look();
        w.models(|m| m["codex"]["model"] == "gpt-2");
        w.call(Call::Shutdown);
    }
}
