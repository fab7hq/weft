//! Voice: the languages here, and what the person says, read as they say it
//! and told to the client they speak to alone.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};

use weft_core::voice::{Fault, Heard, LONGEST_SECS, Row, State, View};
use weft_proto::{Line, VoiceAct};

use super::{Answer, Out, Session, Wake};
use crate::outside::Outside;
use crate::voice::packs::{self, Source};
use crate::voice::{RATE, Reads, Said, Sound, samples};

/// How many recordings one client may have at once: `weft remote` is one
/// client for every phone and tab.
const AT_ONCE: usize = 8;

/// How many of a project's files are listened for by name: the newest.
const NAMES: usize = 200;

pub(super) struct Voice {
    dir: PathBuf,
    source: Source,
    reader: Arc<dyn Reads>,
    /// What each pack on its way came to, and what stops it.
    coming: BTreeMap<String, (u64, Arc<AtomicBool>)>,
    failed: BTreeSet<String>,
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
    /// What was read of it so far.
    heard: Heard,
}

pub(super) enum Did {
    /// So much of a pack came.
    Got(String, u64),
    /// A pack came, or did not.
    Came(String, Result<(), String>),
    /// Nothing was said for a while: the recording ended by itself.
    Quiet(u64),
    Heard {
        listening: u64,
        heard: Heard,
        ended: Option<Result<(), Fault>>,
    },
}

impl Voice {
    pub(super) fn new(config: &Path, outside: &dyn Outside) -> Self {
        let (dir, source) = (config.with_file_name("voice"), outside.voices());
        packs::clear_parts(&dir);
        Voice {
            reader: outside.reads(&dir),
            dir,
            source,
            coming: BTreeMap::new(),
            failed: BTreeSet::new(),
            listening: HashMap::new(),
            count: 0,
        }
    }

    /// Whether a language is on its way.
    pub(super) fn downloads(&self) -> bool {
        !self.coming.is_empty()
    }

    /// Whether what reads speech runs, for a recording or just after one.
    pub(super) fn reads(&self) -> bool {
        self.reader.runs()
    }

    /// Let go of what reading held, once it was not used for a while.
    pub(super) fn rest(&self) {
        self.reader.rest();
    }

    fn view(&self) -> View {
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
        View { ready: packs.iter().any(|p| p.state == State::Here), packs }
    }
}

impl Session {
    pub(super) fn voice_view(&self) -> View {
        self.voice.view()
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
                if self.voice.source.first == Some(&*id) && private(&self.voice.dir).is_ok() {
                    packs::give(&self.voice.dir);
                }
                if let Some((_, stop)) = self.voice.coming.remove(&id) {
                    stop.store(true, Ordering::Relaxed);
                }
                // Only one there is: the id is part of a file's name.
                if self.voice.source.packs.iter().any(|p| p.id == id) {
                    let _ = std::fs::remove_file(packs::file(&self.voice.dir, &id));
                }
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
                        self.voice_did(Did::Quiet(listening));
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

    /// The first language comes by itself, until it came once or the person
    /// took it out: asked each time a project is opened, for one that did not
    /// come.
    pub(super) fn first_language(&mut self) {
        let Some(id) = self.voice.source.first.filter(|_| !self.assume_ready) else { return };
        if packs::is_given(&self.voice.dir) {
            return;
        }
        if packs::file(&self.voice.dir, id).is_file() {
            return packs::give(&self.voice.dir);
        }
        let _ = self.pack_added(id);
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
        if !self.voice.view().ready {
            return Answer::No("not_ready", "no language is here".into());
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
        let new = Listening { client, sound: Some(sound), long: 0, heard: Heard::default() };
        self.voice.listening.insert(listening, new);

        let mut names = vec!["Weft".to_string(), "RingFrame".to_string()];
        names.extend(self.harness_files().iter().map(|h| h.title.clone()));
        let root = self.project_of(client).map(|at| self.projects[at].root.clone());
        let (tx, reader) = (self.tx.clone(), self.voice.reader.clone());
        std::thread::spawn(move || {
            names.extend(root.iter().flat_map(|root| files_called(root)));
            let last = RefCell::new(Heard::default());
            let tell = |ended| {
                let heard = last.borrow().clone();
                let _ = tx.send(Wake::Voice(Did::Heard { listening, heard, ended }));
            };
            let told = |said| match said {
                Said::Heard(heard) => {
                    last.replace(heard);
                    tell(None);
                }
                Said::Quiet => {
                    let _ = tx.send(Wake::Voice(Did::Quiet(listening)));
                }
            };
            // A fault in the arithmetic ends this recording, never the daemon.
            let read = || reader.read(heard, &names, &told);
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
                } else if self.voice.source.first == Some(&*id) {
                    packs::give(&self.voice.dir);
                }
                self.voice_moved();
            }
            Did::Quiet(listening) => {
                let Some(l) = self.voice.listening.get_mut(&listening) else { return };
                l.sound = None;
                self.heard_so_far(listening, None);
            }
            Did::Heard { listening, heard, ended } => {
                let Some(l) = self.voice.listening.get_mut(&listening) else { return };
                l.heard = heard;
                self.heard_so_far(listening, ended);
                if ended.is_some() {
                    self.voice.listening.remove(&listening);
                }
            }
        }
    }

    /// What was read of a recording, to the client it is of.
    fn heard_so_far(&mut self, listening: u64, ended: Option<Result<(), Fault>>) {
        let Some(l) = self.voice.listening.get(&listening) else { return };
        let said = Out::Heard {
            listening,
            text: l.heard.text.clone(),
            open: l.heard.open.clone(),
            closed: l.sound.is_none(),
            done: ended.is_some(),
            fault: ended.and_then(Result::err).map(|f| f.code().into()),
        };
        self.clients.send_to(l.client, &Line::Event(said));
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

    use serde_json::Value;
    use sha2::{Digest as _, Sha256};
    use weft_core::voice::{File, Pack};
    use weft_proto::{Call, Event, Lines, PROTOCOL};

    use super::*;
    use crate::outside::Fixed;
    use crate::voice::Spoken;

    /// Tells how much it was given, then the names it was given. The first
    /// sample of a part says whether it is speech.
    struct Counts;

    impl Reads for Counts {
        fn read(
            &self,
            sound: Receiver<Sound>,
            names: &[String],
            told: &dyn Fn(Said),
        ) -> Result<(), Fault> {
            let stopped = || told(Said::Quiet);
            let mut sound = Spoken::new(sound, Some(Box::new(|part| part[0])), &stopped);
            let told = |heard| told(Said::Heard(heard));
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
        /// Whether all was read as it first said that it takes no more sound.
        closed: Option<bool>,
    }

    impl Bench {
        fn new() -> Self {
            Bench::with(None)
        }

        /// One whose `first` language comes by itself.
        fn with(first: Option<&'static str>) -> Self {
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
                first,
            };
            let slow = Arc::new(Mutex::new(()));
            let world = Fixed::new().with_voice(source, slow.clone(), Arc::new(Counts)).shared();
            Bench::served(dir, slow, world)
        }

        fn served(
            dir: tempfile::TempDir,
            slow: Arc<Mutex<()>>,
            world: crate::outside::Shared,
        ) -> Self {
            let (sock, config) = (dir.path().join("s"), dir.path().join("weft/config.toml"));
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
            let mut c = Client { writer, lines, calls: 0, view: None, heard: vec![], closed: None };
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
                    Line::Event(Event::Heard { text, open, closed, done, fault, .. }) => {
                        if closed {
                            self.closed.get_or_insert(done);
                        }
                        self.heard.push((text, open, done, fault));
                    }
                    _ => {}
                }
            }
        }

        fn voice(&mut self, act: VoiceAct) -> Result<Value, String> {
            self.call(Call::Voice(act))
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
    fn the_first_language_comes_by_itself_until_the_person_takes_it_out() {
        let bench = Bench::with(Some("vi"));
        let from = bench.dir.path().join("from/vi.tzf.gz");
        let away = from.with_extension("away");
        std::fs::rename(&from, &away).unwrap();
        let mut c = bench.client();
        c.until("it did not come", |c| c.state("vi") == Some(State::Failed));
        assert!(c.view.as_ref().unwrap().has_mic() && !c.view.as_ref().unwrap().ready);

        // The next window asks for it again.
        std::fs::rename(&away, &from).unwrap();
        let held = bench.slow.lock().unwrap();
        let mut c = bench.client();
        c.until("it is on its way", |c| c.view.as_ref().is_some_and(View::waits));
        drop(held);
        c.until("it is here", |c| c.state("vi") == Some(State::Here));

        c.voice(VoiceAct::Remove("vi".into())).unwrap();
        let mut c = bench.client();
        let look: View = serde_json::from_value(c.voice(VoiceAct::Look).unwrap()).unwrap();
        assert!(!look.has_mic() && look.added().next().is_none(), "{look:?}");
    }

    #[test]
    fn a_recording_ends_by_itself_once_nothing_is_said() {
        let bench = Bench::new();
        let mut c = bench.client();
        c.voice(VoiceAct::Add("vi".into())).unwrap();
        c.until("it is here", |c| c.state("vi") == Some(State::Here));
        let listening = c.listen();
        let speech = [0, 96].repeat(RATE);
        c.voice(VoiceAct::Sound { listening, sound: speech }).unwrap();
        c.voice(VoiceAct::Sound { listening, sound: vec![0; 5 * RATE] }).unwrap();
        c.until("it is heard", |c| c.heard.iter().any(|h| h.1 == "56000"));
        assert!(c.heard.iter().all(|h| !h.2), "a short pause ends nothing");
        c.voice(VoiceAct::Sound { listening, sound: vec![0; 2 * RATE] }).unwrap();
        c.until("all of it is heard", |c| c.heard.iter().any(|h| h.2));
        assert!(c.heard.last().unwrap().0.starts_with("72000: "), "{:?}", c.heard);
        assert_eq!(c.closed, Some(false), "it is told that it ended before its last words");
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
    /// The real thing: a new home, its first language downloaded, and each
    /// recording in the folder `WEFT_SOUNDS` heard until it ends by itself.
    #[test]
    #[ignore = "downloads a language"]
    fn a_new_home_hears_real_recordings() {
        let dir = tempfile::Builder::new().prefix("vo").tempdir_in("/tmp").unwrap();
        std::fs::create_dir_all(dir.path().join("proj")).unwrap();
        std::fs::create_dir_all(dir.path().join("weft")).unwrap();
        let bench = Bench::served(dir, Arc::default(), crate::outside::machine_in_a_test(None));
        let mut c = bench.client();
        let since = Instant::now();
        while !c.view.as_ref().is_some_and(|v| v.ready) {
            assert!(since.elapsed() < Duration::from_secs(300), "{:?}", c.view);
            c.call(Call::Available).unwrap();
            std::thread::sleep(Duration::from_millis(100));
        }
        println!("the language came in {:?}", since.elapsed());
        let sounds = std::fs::read_dir(std::env::var_os("WEFT_SOUNDS").unwrap()).unwrap();
        let mut sounds: Vec<_> = sounds.flatten().map(|e| e.path()).collect();
        sounds.sort();
        for sound in sounds {
            let file = std::fs::read(&sound).unwrap();
            let data = file.windows(4).position(|w| w == b"data").unwrap() + 8;
            let listening = c.listen();
            let mut ended = None;
            for (i, part) in file[data..].chunks(RATE / 5).enumerate() {
                c.voice(VoiceAct::Sound { listening, sound: part.to_vec() }).unwrap();
                // Four times as fast as it is said.
                std::thread::sleep(Duration::from_millis(25));
                c.call(Call::Available).unwrap();
                if c.heard.iter().any(|h| h.2) {
                    ended = Some(i as f32 / 10.0);
                    break;
                }
            }
            let name = sound.file_name().unwrap().display().to_string();
            println!("{name}: ended at {ended:?} s: {:?}", c.heard.last());
        }
    }
}
