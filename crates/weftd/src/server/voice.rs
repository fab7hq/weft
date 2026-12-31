//! Voice: the languages the person added, the service they set, and what
//! they say, read as they say it and told to the client they speak to alone.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};

use weft_core::voice::{By, Fault, Heard, LONGEST_SECS, Row, Service as Shown, Set, State, View};
use weft_proto::{Line, VoiceAct};

use super::{Answer, Out, Session, Wake};
use crate::voice::local::Local;
use crate::voice::packs::{self, Source};
use crate::voice::service::{self, Service};
use crate::voice::{RATE, Reads, Sound, samples};

/// How many recordings one client may have at once: `weft remote` is one
/// client for every phone and tab.
const AT_ONCE: usize = 8;

/// How many of a project's files are listened for by name: the newest.
const NAMES: usize = 200;

pub(super) struct Voice {
    dir: PathBuf,
    source: Source,
    local: Arc<Local>,
    /// What each pack on its way came to, and what stops it.
    coming: BTreeMap<String, (u64, Arc<AtomicBool>)>,
    failed: BTreeSet<String>,
    /// What the service's last test came to, with these settings.
    test: Option<(Set, String)>,
    listening: HashMap<u64, Listening>,
    count: u64,
}

/// One recording, as it is made.
struct Listening {
    client: u64,
    /// Where its sound goes, until it ends.
    sound: Option<Sender<Sound>>,
    /// How many samples came.
    long: usize,
}

pub(super) enum Did {
    /// So much of a pack came.
    Got(String, u64),
    /// A pack came, or did not.
    Came(String, Result<(), String>),
    Tested(Set, Result<(), Fault>),
    Heard {
        listening: u64,
        heard: Heard,
        ended: Option<Result<(), Fault>>,
    },
}

impl Voice {
    pub(super) fn new(config: &Path, source: Source) -> Self {
        let dir = config.with_file_name("voice");
        packs::clear_parts(&dir);
        Voice {
            local: Arc::new(Local::new(dir.clone(), source.clone())),
            dir,
            source,
            coming: BTreeMap::new(),
            failed: BTreeSet::new(),
            test: None,
            listening: HashMap::new(),
            count: 0,
        }
    }

    /// Whether a language is on its way.
    pub(super) fn downloads(&self) -> bool {
        !self.coming.is_empty()
    }

    /// Let go of what reading held, once it was not used for a while.
    pub(super) fn rest(&self) {
        self.local.rest();
    }

    fn view(&self, set: &Set) -> View {
        let rows = self.source.packs.iter().map(|p| {
            let coming = self.coming.get(p.id);
            let state = match coming {
                Some(_) => State::Coming,
                None if packs::file(&self.dir, p.id).is_file() => State::Here,
                None if self.failed.contains(p.id) => State::Failed,
                None => State::None,
            };
            let got = coming.map_or(0, |(got, _)| *got);
            Row { id: p.id.into(), name: p.name.into(), size: p.size, state, got }
        });
        let packs: Vec<Row> = rows.collect();
        let key = service::has_key(&self.dir, &set.address);
        let ready = match set.by {
            By::Computer => packs.iter().any(|p| p.state == State::Here),
            // One of the person's own may take no key.
            By::Service => key || set.address != Set::default().address,
        };
        let test = self.test.as_ref().filter(|(of, _)| of == set).map(|(_, said)| said.clone());
        let service = Shown {
            address: set.address.clone(),
            host: weft_core::voice::host(&set.address).into(),
            model: set.model.clone(),
            key,
            test,
        };
        View { by: set.by, ready, packs, service }
    }
}

impl Session {
    fn voice_set(&self) -> Set {
        crate::routing::read_at(&self.config, &Default::default()).voice().clone()
    }

    pub(super) fn voice_view(&self) -> View {
        self.voice.view(&self.voice_set())
    }

    /// Voice as it stands, to every client.
    pub(super) fn voice_moved(&mut self) {
        let view = self.voice_view();
        self.clients.broadcast_all(&Out::Voice { view });
    }

    pub(super) fn voice(&mut self, client: u64, act: VoiceAct) -> Answer {
        match act {
            VoiceAct::Look => {}
            VoiceAct::Add(id) => {
                if let Err(no) = self.pack_added(&id) {
                    return no;
                }
            }
            VoiceAct::Remove(id) => {
                self.voice.failed.remove(&id);
                if let Some((_, stop)) = self.voice.coming.remove(&id) {
                    stop.store(true, Ordering::Relaxed);
                }
                // Only one there is: the id is part of a file's name.
                if self.voice.source.packs.iter().any(|p| p.id == id) {
                    let _ = std::fs::remove_file(packs::file(&self.voice.dir, &id));
                }
                self.voice_moved();
            }
            VoiceAct::Key(key) => {
                let set = self.voice_set();
                let key = match key.as_deref().map(service::key) {
                    Some(None) => return Answer::No("key", "that is not a key".into()),
                    Some(key) => key,
                    None => None,
                };
                let kept = private(&self.voice.dir)
                    .and_then(|()| service::keep_key(&self.voice.dir, &set.address, key));
                if let Err(e) = kept {
                    return Answer::No("failed", e.to_string());
                }
                self.voice.test = None;
                self.voice_moved();
            }
            VoiceAct::Test => {
                let set = self.voice_set();
                self.voice.test = Some((set.clone(), "testing".into()));
                let (tx, dir) = (self.tx.clone(), self.voice.dir.clone());
                std::thread::spawn(move || {
                    let said = Service { dir, set: set.clone() }.test();
                    let _ = tx.send(Wake::Voice(Did::Tested(set, said)));
                });
                self.voice_moved();
            }
            VoiceAct::Listen => return self.hear(client),
            VoiceAct::Sound { listening, sound } => {
                if let Some(l) = self.spoken_by(client, listening)
                    && let Some(tx) = &l.sound
                {
                    let more = samples(&sound);
                    l.long += more.len();
                    let _ = tx.send(Sound::More(more));
                    if l.long > LONGEST_SECS * RATE {
                        let _ = tx.send(Sound::End);
                        l.sound = None;
                    }
                }
                return Answer::nothing();
            }
            VoiceAct::Stop { listening } => {
                let sound = self.spoken_by(client, listening).and_then(|l| l.sound.take());
                if let Some(tx) = sound {
                    let _ = tx.send(Sound::End);
                }
                return Answer::nothing();
            }
            VoiceAct::Drop { listening } => {
                if self.spoken_by(client, listening).is_some() {
                    self.voice.listening.remove(&listening);
                }
                return Answer::nothing();
            }
        }
        Answer::Ok(serde_json::to_value(self.voice_view()).unwrap_or_default())
    }

    fn pack_added(&mut self, id: &str) -> Result<(), Answer> {
        let Some(pack) = self.voice.source.packs.iter().find(|p| p.id == id).copied() else {
            return Err(Answer::No("no_language", "there is no such language".into()));
        };
        if self.voice.coming.contains_key(id) || packs::file(&self.voice.dir, id).is_file() {
            return Ok(());
        }
        let dir = self.voice.dir.clone();
        private(&dir).map_err(|e| Answer::No("failed", e.to_string()))?;
        let stop = Arc::new(AtomicBool::new(false));
        self.voice.failed.remove(id);
        self.voice.coming.insert(id.into(), (0, stop.clone()));
        let (tx, out, source) = (self.tx.clone(), self.outside.clone(), self.voice.source.clone());
        std::thread::spawn(move || {
            let got = |n| {
                let _ = tx.send(Wake::Voice(Did::Got(pack.id.into(), n)));
            };
            let came = packs::add(&*out, &source, &dir, &pack, (&got, &stop));
            // One the person stopped is told by the act that stopped it.
            if !stop.load(Ordering::Relaxed) {
                let _ = tx.send(Wake::Voice(Did::Came(pack.id.into(), came)));
            }
        });
        self.voice_moved();
        Ok(())
    }

    fn spoken_by(&mut self, client: u64, listening: u64) -> Option<&mut Listening> {
        self.voice.listening.get_mut(&listening).filter(|l| l.client == client)
    }

    /// The person speaks to this client. Past the most it may have at once,
    /// its oldest recording is let go of.
    fn hear(&mut self, client: u64) -> Answer {
        let set = self.voice_set();
        if !self.voice.view(&set).ready {
            return Answer::No("not_ready", "no language and no service is set up".into());
        }
        let of = self.voice.listening.iter().filter(|(_, l)| l.client == client);
        let of: Vec<u64> = of.map(|(id, _)| *id).collect();
        if of.len() >= AT_ONCE
            && let Some(oldest) = of.iter().min()
        {
            self.voice.listening.remove(oldest);
        }
        self.voice.count += 1;
        let listening = self.voice.count;
        let (sound, heard) = channel();
        let new = Listening { client, sound: Some(sound), long: 0 };
        self.voice.listening.insert(listening, new);

        let mut names = vec!["Weft".to_string(), "RingFrame".to_string()];
        names.extend(self.harness_files().iter().map(|h| h.title.clone()));
        // The names of the project's files stay on this machine.
        let root = self.project_of(client).filter(|_| set.by == By::Computer);
        let root = root.map(|at| self.projects[at].root.clone());
        let reader: Arc<dyn Reads> = match (self.outside.reads(), set.by) {
            (Some(reader), _) => reader,
            (None, By::Computer) => self.voice.local.clone(),
            (None, By::Service) => Arc::new(Service { dir: self.voice.dir.clone(), set }),
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            names.extend(root.iter().flat_map(|root| files_called(root)));
            let last = RefCell::new(Heard::default());
            let tell = |ended| {
                let heard = last.borrow().clone();
                let _ = tx.send(Wake::Voice(Did::Heard { listening, heard, ended }));
            };
            let told = |heard| {
                last.replace(heard);
                tell(None);
            };
            // A fault in the arithmetic ends this recording, never the daemon.
            let read = || reader.read(&heard, &names, &told);
            let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(read));
            tell(Some(ended.unwrap_or(Err(Fault::Failed))));
        });
        Answer::Ok(serde_json::json!({"listening": listening}))
    }

    pub(super) fn voice_did(&mut self, did: Did) {
        match did {
            Did::Got(id, got) => {
                let Some(coming) = self.voice.coming.get_mut(&id) else { return };
                coming.0 = got;
                self.voice_moved();
            }
            Did::Came(id, came) => {
                self.voice.coming.remove(&id);
                if let Err(why) = came {
                    eprintln!("weft: the language {id} did not come: {why}");
                    self.voice.failed.insert(id);
                }
                self.voice_moved();
            }
            Did::Tested(set, said) => {
                let said = said.map_or_else(Fault::code, |()| "works");
                self.voice.test = Some((set, said.into()));
                self.voice_moved();
            }
            Did::Heard { listening, heard, ended } => {
                let Some(l) = self.voice.listening.get(&listening) else { return };
                let client = l.client;
                if ended.is_some() {
                    self.voice.listening.remove(&listening);
                }
                let said = Out::Heard {
                    listening,
                    text: heard.text,
                    open: heard.open,
                    done: ended.is_some(),
                    fault: ended.and_then(Result::err).map(|f| f.code().into()),
                };
                self.clients.send_to(client, &Line::Event(said));
            }
        }
    }

    /// A client left: nobody hears what it was told.
    pub(super) fn voice_left(&mut self, client: u64) {
        self.voice.listening.retain(|_, l| l.client != client);
    }
}

/// The folder, only this user's to read.
fn private(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

/// What the project's files are called, those changed last first.
fn files_called(root: &Path) -> Vec<String> {
    let changed = |file: &String| {
        let at = std::fs::metadata(root.join(file)).and_then(|m| m.modified());
        std::cmp::Reverse(at.unwrap_or(std::time::UNIX_EPOCH))
    };
    let mut files = crate::files::listed(root);
    files.truncate(5_000);
    files.sort_by_cached_key(changed);
    weft_core::voice::names(files.iter().map(String::as_str), NAMES)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::os::unix::net::UnixStream;
    use std::sync::Mutex;
    use std::sync::mpsc::Receiver;
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};
    use sha2::{Digest as _, Sha256};
    use weft_core::voice::{File, Pack};
    use weft_proto::{Call, Event, Lines, PROTOCOL};

    use super::*;
    use crate::outside::Fixed;

    /// Tells how much it was given, then the names it was given.
    struct Counts;

    impl Reads for Counts {
        fn read(
            &self,
            sound: &Receiver<Sound>,
            names: &[String],
            told: &dyn Fn(Heard),
        ) -> Result<(), Fault> {
            let mut n = 0;
            loop {
                match sound.recv() {
                    Ok(Sound::More(more)) => {
                        n += more.len();
                        told(Heard { text: String::new(), open: format!("{n}") });
                    }
                    Ok(Sound::End) if n == 0 => panic!("a fault in the arithmetic"),
                    Ok(Sound::End) => break,
                    Err(_) => return Ok(()),
                }
            }
            told(Heard { text: format!("{n}: {}", names.join(" ")), open: String::new() });
            Ok(())
        }
    }

    /// A gzipped file in `dir`, and how it is meant to come.
    fn packed(dir: &Path, name: &'static str, whole: &str) -> File {
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), Default::default());
        gz.write_all(whole.as_bytes()).unwrap();
        let bytes = gz.finish().unwrap();
        std::fs::write(dir.join(format!("{name}.gz")), &bytes).unwrap();
        let sha: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        File { name, size: bytes.len() as u64, sha256: sha.leak() }
    }

    struct Bench {
        dir: tempfile::TempDir,
        slow: Arc<Mutex<()>>,
    }

    struct Client {
        writer: UnixStream,
        lines: Lines<UnixStream>,
        calls: u64,
        view: Option<View>,
        heard: Vec<(String, String, bool, Option<String>)>,
    }

    impl Bench {
        fn new() -> Self {
            let dir = tempfile::Builder::new().prefix("vo").tempdir_in("/tmp").unwrap();
            let at = |name: &str| dir.path().join(name);
            for made in ["proj", "weft", "from"] {
                std::fs::create_dir_all(at(made)).unwrap();
            }
            std::fs::write(at("proj/session_view.rs"), "").unwrap();
            let pack = |id: &'static str, name, file: File| Pack {
                id,
                name,
                size: file.size,
                sha256: file.sha256,
            };
            let from = at("from");
            let vi = pack("vi", "Vietnamese", packed(&from, "vi.tzf", "a pack"));
            let mut en = pack("en-ru", "English, Russian", packed(&from, "en-ru.tzf", "one"));
            en.sha256 = vi.sha256;
            let source = Source {
                from: from.display().to_string(),
                packs: vec![en, vi],
                speech: packed(&from, "speech.onnx", "speech"),
                language: packed(&from, "language.bin", "language"),
            };
            let slow = Arc::new(Mutex::new(()));
            let world = Fixed::new().with_voice(source, slow.clone(), Arc::new(Counts)).shared();
            let (sock, config) = (at("s"), at("weft/config.toml"));
            std::thread::spawn(move || {
                Session::serve_in(&sock, &config, Some(Default::default()), world).unwrap();
            });
            Bench { dir, slow }
        }

        fn client(&self) -> Client {
            let until = Instant::now() + Duration::from_secs(20);
            let writer = loop {
                if let Ok(stream) = UnixStream::connect(self.dir.path().join("s")) {
                    break stream;
                }
                assert!(Instant::now() < until, "no daemon");
                std::thread::sleep(Duration::from_millis(20));
            };
            let lines = Lines::new(writer.try_clone().unwrap());
            let mut c = Client { writer, lines, calls: 0, view: None, heard: vec![] };
            c.call(Call::Hello { client: "weft-desktop".into(), protocol: PROTOCOL }).unwrap();
            let path = self.dir.path().join("proj").display().to_string();
            c.call(Call::Open { path, rows: 24, cols: 80, raw: true }).unwrap();
            c
        }

        fn kept(&self, name: &str) -> Option<String> {
            std::fs::read_to_string(self.dir.path().join("weft/voice").join(name)).ok()
        }
    }

    impl Client {
        fn call(&mut self, call: Call) -> Result<Value, String> {
            self.calls += 1;
            let id = self.calls;
            weft_proto::send(&mut self.writer, &Line::Call { id, call }.encode()).unwrap();
            loop {
                match self.lines.next().unwrap().expect("the daemon runs") {
                    Line::Result { id: of, result } if of == id => return Ok(result),
                    Line::Error { id: of, code, .. } if of == id => return Err(code),
                    Line::Event(Event::Voice { view }) => self.view = Some(view),
                    Line::Event(Event::Heard { text, open, done, fault, .. }) => {
                        self.heard.push((text, open, done, fault));
                    }
                    _ => {}
                }
            }
        }

        fn voice(&mut self, act: VoiceAct) -> Result<Value, String> {
            self.call(Call::Voice(act))
        }

        fn set(&mut self, key: &str, value: &str) -> Result<Value, String> {
            let (scope, key) = ("machine".into(), vec!["voice".into(), key.into()]);
            self.call(Call::ConfigSet { scope, key, value: Some(json!(value)) })
        }

        fn state(&self, id: &str) -> Option<State> {
            let packs = &self.view.as_ref()?.packs;
            packs.iter().find(|p| p.id == id).map(|p| p.state)
        }

        fn until(&mut self, what: &str, good: impl Fn(&Self) -> bool) {
            let until = Instant::now() + Duration::from_secs(20);
            while !good(self) {
                assert!(Instant::now() < until, "{what}: {:?} {:?}", self.view, self.heard);
                self.call(Call::Available).unwrap();
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        fn listen(&mut self) -> u64 {
            self.heard.clear();
            self.voice(VoiceAct::Listen).unwrap()["listening"].as_u64().unwrap()
        }
    }

    #[test]
    fn a_language_is_added_stopped_and_removed_and_every_client_sees_it() {
        let bench = Bench::new();
        let (mut c, mut other) = (bench.client(), bench.client());
        let look: View = serde_json::from_value(c.voice(VoiceAct::Look).unwrap()).unwrap();
        assert!(!look.ready && look.added().next().is_none());
        assert_eq!(c.voice(VoiceAct::Listen), Err("not_ready".into()));
        assert_eq!(c.voice(VoiceAct::Add("../../x".into())), Err("no_language".into()));

        // Half way, then stopped: nothing of it is left.
        let held = bench.slow.lock().unwrap();
        c.voice(VoiceAct::Add("vi".into())).unwrap();
        c.until("it is on its way", |c| c.state("vi") == Some(State::Coming));
        c.voice(VoiceAct::Remove("vi".into())).unwrap();
        c.until("it is stopped", |c| c.state("vi") == Some(State::None));
        drop(held);
        assert_eq!(bench.kept("vi.tzf"), None);

        c.voice(VoiceAct::Add("vi".into())).unwrap();
        other.until("it is here", |c| c.state("vi") == Some(State::Here));
        assert!(other.view.as_ref().unwrap().ready);
        assert_eq!(bench.kept("vi.tzf").as_deref(), Some("a pack"));
        assert_eq!(bench.kept("speech.onnx").as_deref(), Some("speech"));

        // Another file than the one that was meant to come is not taken.
        c.voice(VoiceAct::Add("en-ru".into())).unwrap();
        c.until("it is refused", |c| c.state("en-ru") == Some(State::Failed));
        assert_eq!(bench.kept("en-ru.tzf"), None);

        c.voice(VoiceAct::Remove("vi".into())).unwrap();
        other.until("it is gone", |c| c.state("vi") == Some(State::None));
        assert!(!other.view.as_ref().unwrap().ready && bench.kept("vi.tzf").is_none());
        let left = std::fs::read_dir(bench.dir.path().join("weft/voice")).unwrap().flatten();
        let part = |e: &std::fs::DirEntry| e.file_name().to_string_lossy().ends_with(".part");
        assert_eq!(left.filter(part).count(), 0);
    }

    #[test]
    fn what_is_said_is_heard_by_the_client_it_is_said_to() {
        let bench = Bench::new();
        let (mut c, mut other) = (bench.client(), bench.client());
        c.voice(VoiceAct::Add("vi".into())).unwrap();
        c.until("it is here", |c| c.state("vi") == Some(State::Here));

        let listening = c.listen();
        c.voice(VoiceAct::Sound { listening, sound: vec![0; 200] }).unwrap();
        c.until("it is heard as it comes", |c| c.heard.iter().any(|h| h.1 == "100"));
        // Of another client: neither its sound nor its stop counts.
        other.voice(VoiceAct::Sound { listening, sound: vec![0; 200] }).unwrap();
        other.voice(VoiceAct::Stop { listening }).unwrap();
        c.voice(VoiceAct::Sound { listening, sound: vec![0; 20] }).unwrap();
        c.voice(VoiceAct::Stop { listening }).unwrap();
        c.until("all of it is heard", |c| c.heard.iter().any(|h| h.2));
        let (text, open, _, fault) = c.heard.last().unwrap();
        assert_eq!((text.as_str(), open.as_str()), ("110: Weft RingFrame session_view.rs", ""));
        assert_eq!(fault, &None);
        assert!(other.heard.is_empty());

        // Dropped: nothing more of it is told.
        let listening = c.listen();
        c.voice(VoiceAct::Drop { listening }).unwrap();
        c.voice(VoiceAct::Stop { listening }).unwrap();
        // A reader that breaks ends its recording, and nothing else.
        let listening = c.listen();
        c.voice(VoiceAct::Stop { listening }).unwrap();
        c.until("it ends", |c| c.heard.iter().any(|h| h.2));
        assert_eq!(c.heard, [(String::new(), String::new(), true, Some("failed".into()))]);
    }

    #[test]
    fn a_service_is_set_up_and_its_key_is_never_told() {
        let bench = Bench::new();
        let mut c = bench.client();
        c.set("by", "service").unwrap();
        c.until("it is told", |c| c.view.as_ref().is_some_and(|v| v.by == By::Service));
        assert!(!c.view.as_ref().unwrap().ready, "there is no key yet");
        assert_eq!(c.set("address", "http://example.com/v1"), Err("config".into()));
        assert_eq!(c.voice(VoiceAct::Key(Some("two words".into()))), Err("key".into()));

        let said = c.voice(VoiceAct::Key(Some("sk-secret".into()))).unwrap();
        assert!(said["service"]["key"] == true && said["ready"] == true);
        assert!(!said.to_string().contains("secret"));
        assert!(!c.call(Call::ConfigGet).unwrap().to_string().contains("secret"));

        // At another address there is no key; the one of before still is there.
        c.set("address", "http://127.0.0.1:9/v1").unwrap();
        c.until("it moved", |c| !c.view.as_ref().unwrap().service.key);
        c.voice(VoiceAct::Test).unwrap();
        c.until("it is tested", |c| {
            c.view.as_ref().unwrap().service.test.as_deref() == Some("not_reached")
        });
        c.set("model", "another").unwrap();
        c.until("that said nothing of this model", |c| {
            c.view.as_ref().unwrap().service.test.is_none()
        });
        c.set("address", "https://api.openai.com/v1").unwrap();
        c.until("it is back", |c| c.view.as_ref().unwrap().service.key);
        c.voice(VoiceAct::Key(None)).unwrap();
        c.until("the key is gone", |c| !c.view.as_ref().unwrap().service.key);
    }
}
