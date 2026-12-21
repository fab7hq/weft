//! What each agent app on this machine offers to run on: its models and
//! their efforts. The apps are asked in the background, one at a time, when
//! the daemon starts and once the person looked at them or changed one, and
//! what each said is kept beside `config.toml` until it says otherwise.

use std::path::{Path, PathBuf};

use weft_core::models::{Models, Offers};

use super::{Out, Session, Wake};

#[derive(Default)]
pub(super) struct Kept {
    pub said: Models,
    asking: bool,
    /// An app changed while they were asked: they are asked again after.
    again: bool,
}

pub(super) enum Did {
    /// The apps were looked at for the person; or one was changed.
    Looked { changed: bool },
    /// One app's answer; None when it could not tell.
    Said(String, Option<Offers>),
    /// All were asked: these are on the machine.
    Asked(Vec<String>),
}

fn file(config: &Path) -> PathBuf {
    config.with_file_name("models.json")
}

impl Kept {
    pub(super) fn read(config: &Path) -> Self {
        let text = std::fs::read_to_string(file(config)).unwrap_or_default();
        Kept { said: serde_json::from_str(&text).unwrap_or_default(), ..Default::default() }
    }
}

impl Session {
    /// Ask every app again. While they are being asked, only a change of one
    /// is worth another round.
    pub(super) fn ask_models(&mut self, changed: bool) {
        // A test's daemon, handed its harnesses, starts none by itself.
        if self.harnesses.is_some() {
            return;
        }
        if self.models.asking {
            self.models.again |= changed;
            return;
        }
        self.models.asking = true;
        let (tx, out, harnesses) = (self.tx.clone(), self.outside.clone(), self.harness_files());
        // Of Weft's own and empty: nothing of the person's is opened.
        let folder = self.socket.with_file_name("models");
        let kept = Self::agents_kept(&self.config);
        std::thread::spawn(move || {
            let _ = std::fs::create_dir_all(&folder);
            let here = harnesses.iter().filter(|h| h.headless.is_some() && out.on_path(&h.program));
            let mut asked = Vec::new();
            for h in here {
                let said = Did::Said(h.name.clone(), out.offers(h, &folder, &kept));
                if tx.send(Wake::Models(said)).is_err() {
                    return;
                }
                asked.push(h.name.clone());
            }
            let _ = tx.send(Wake::Models(Did::Asked(asked)));
        });
    }

    pub(super) fn models_did(&mut self, did: Did) {
        let mut said = self.models.said.clone();
        match did {
            Did::Looked { changed } => return self.ask_models(changed),
            Did::Said(harness, Some(offers)) => _ = said.insert(harness, offers),
            // What it said before stands.
            Did::Said(_, None) => {}
            Did::Asked(here) => {
                said.retain(|harness, _| here.contains(harness));
                self.models.asking = false;
                if std::mem::take(&mut self.models.again) {
                    self.ask_models(false);
                }
            }
        }
        if said == self.models.said {
            return;
        }
        let text = serde_json::to_string_pretty(&said).unwrap_or_default();
        if let Err(e) = crate::state::write_atomic(&file(&self.config), &text) {
            eprintln!("weft: the apps' models are not kept: {e}");
        }
        self.models.said = said;
        self.clients.broadcast_all(&Out::Config { config: self.config_json() });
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
            self.call(Call::Setup { act: "look".into(), harness, path });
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
        for name in ["codex", "grok"] {
            std::fs::write(files.join(format!("{name}.toml")), fixture::text(name)).unwrap();
        }
        let before = json!({"codex": on("old"), "grok": on("grok-1"), "gone": on("x")});
        std::fs::write(file(&config), before.to_string()).unwrap();

        let offers = Arc::new(Mutex::new(Models::from([("codex".into(), on("gpt-1"))])));
        let world = Fixed::new().exists("codex").exists("grok").with_offers(offers.clone());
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

        // Grok Build could not tell: what it said before stands.
        let models = w.models(|m| m.get("gone").is_none());
        assert_eq!(models, json!({"codex": on("gpt-1"), "grok": on("grok-1")}));
        let kept = std::fs::read_to_string(file(&config)).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&kept).unwrap(), models);

        offers.lock().unwrap().insert("codex".into(), on("gpt-2"));
        w.look();
        w.models(|m| m["codex"]["model"] == "gpt-2");
        w.call(Call::Shutdown);
    }
}
