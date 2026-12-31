//! Speech read on this machine, by TinyASR with the packs added here. It
//! reads one language in a recording: which of the added ones it is, is heard
//! from the first second, and looked at again as more is said. When that
//! changes, the recording is read again from its start.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tinyasr::{Event, Models, Options, Session, Word, lid};
use weft_core::voice::{Fault, Heard, Pack};

use super::packs::{Source, file};
use super::{RATE, Reads, Sound};

/// How long a pack stays in memory after it was last used.
const KEPT: Duration = Duration::from_secs(3 * 60);

pub struct Local {
    dir: PathBuf,
    source: Source,
    loaded: Mutex<Loaded>,
}

#[derive(Default)]
struct Loaded {
    language: Option<Arc<lid::Model>>,
    /// The pack used last.
    pack: Option<(&'static str, Arc<Models>)>,
    used: Option<Instant>,
}

fn failed(what: impl std::fmt::Display) -> Fault {
    eprintln!("weft: speech is not read here: {what}");
    Fault::Failed
}

impl Local {
    pub fn new(dir: PathBuf, source: Source) -> Self {
        Local { dir, source, loaded: Mutex::default() }
    }

    fn loaded(&self) -> MutexGuard<'_, Loaded> {
        let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        loaded.used = Some(Instant::now());
        loaded
    }

    /// Let go of what was not used for a while.
    pub fn rest(&self) {
        let Ok(mut loaded) = self.loaded.try_lock() else { return };
        let long = |used: Instant| used.elapsed() > KEPT;
        // One that is being read with stays until its recording ends.
        let in_use = loaded.pack.as_ref().is_some_and(|(_, m)| Arc::strong_count(m) > 1);
        if !in_use && loaded.used.is_some_and(long) {
            *loaded = Loaded::default();
        }
    }

    fn here(&self) -> Vec<&Pack> {
        self.source.packs.iter().filter(|p| file(&self.dir, p.id).is_file()).collect()
    }

    fn language(&self) -> Result<Arc<lid::Model>, Fault> {
        let mut loaded = self.loaded();
        if let Some(model) = &loaded.language {
            return Ok(model.clone());
        }
        let read = |name: &str| std::fs::read(self.dir.join(name)).map_err(failed);
        let mut model =
            lid::Model::from_bytes(&read(self.source.language.name)?).map_err(failed)?;
        model.set_vad(&read(self.source.speech.name)?).map_err(failed)?;
        Ok(loaded.language.insert(Arc::new(model)).clone())
    }

    fn pack(&self, pack: &Pack) -> Result<Arc<Models>, Fault> {
        let mut loaded = self.loaded();
        if let Some((id, models)) = &loaded.pack
            && *id == pack.id
        {
            return Ok(models.clone());
        }
        // One at a time: the last one is let go of first.
        loaded.pack = None;
        let speech = self.dir.join(self.source.speech.name);
        let mut models = Models::load_file(file(&self.dir, pack.id), speech).map_err(failed)?;
        models.set_threads(2);
        let models = Arc::new(models);
        loaded.pack = Some((pack.id, models.clone()));
        Ok(models)
    }
}

/// Which language is spoken, among the added ones.
struct Ear {
    model: Option<Arc<lid::Model>>,
    codes: Vec<&'static str>,
    heard: Option<String>,
    /// How much sound there is when it is looked at next.
    next: usize,
}

impl Ear {
    /// Listen again, when it is time or this is `all` of it. Whether it is
    /// another language than before.
    fn listen(&mut self, sound: &[f32], all: bool) -> bool {
        let Some(model) = &self.model else { return false };
        if !all && sound.len() < self.next {
            return false;
        }
        // Less than a second of speech says little.
        let speech = || model.speech(sound).map_or(0, |s| s.len());
        if !all && self.heard.is_none() && speech() < RATE {
            self.next = sound.len() + RATE / 4;
            return false;
        }
        self.next = sound.len() * 3 / 2;
        match model.detect(sound, &self.codes) {
            Some((heard, _)) if self.heard.as_ref() != Some(&heard) => {
                self.heard = Some(heard);
                true
            }
            _ => false,
        }
    }
}

/// The words of a session so far.
#[derive(Default)]
struct Words {
    settled: Vec<Word>,
    open: Vec<Word>,
}

impl Words {
    fn take(&mut self, events: Vec<Event>) {
        for event in events {
            match event {
                Event::Commit(words) => self.settled.extend(words),
                Event::Replace(words) => self.settled = words,
                Event::Partial { open, tail } => self.open = open.into_iter().chain(tail).collect(),
                Event::Eou { .. } => {}
            }
        }
    }

    fn heard(&self) -> Heard {
        let text = |words: &[Word]| {
            let mut out = String::new();
            for w in words {
                if !w.join && !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(&w.text);
            }
            out
        };
        let mut heard = Heard { text: text(&self.settled), open: text(&self.open) };
        // What it puts where the speaker may go on, which nobody said.
        let last = if heard.open.is_empty() { &mut heard.text } else { &mut heard.open };
        if let Some(cut) = last.strip_suffix("...").map(str::len) {
            last.truncate(cut);
        }
        heard
    }
}

/// What came since, all of it; whether it ended; none when it was dropped.
fn next(sound: &Receiver<Sound>) -> Option<(Vec<f32>, bool)> {
    let mut more = match sound.recv().ok()? {
        Sound::More(more) => more,
        Sound::End => return Some((Vec::new(), true)),
    };
    loop {
        match sound.try_recv() {
            Ok(Sound::More(next)) => more.extend(next),
            Ok(Sound::End) => return Some((more, true)),
            Err(TryRecvError::Empty) => return Some((more, false)),
            Err(TryRecvError::Disconnected) => return None,
        }
    }
}

impl Reads for Local {
    fn read(
        &self,
        sound: &Receiver<Sound>,
        names: &[String],
        told: &dyn Fn(Heard),
    ) -> Result<(), Fault> {
        let packs = self.here();
        let mut codes: Vec<&'static str> = packs.iter().flat_map(|p| p.codes()).collect();
        codes.sort_unstable();
        codes.dedup();
        let mut ear = match codes[..] {
            [] => return Err(Fault::NotReady),
            [only] => Ear { model: None, codes, heard: Some(only.into()), next: 0 },
            _ => Ear { model: Some(self.language()?), codes, heard: None, next: RATE },
        };
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut all: Vec<f32> = Vec::new();
        let mut ended = false;
        let last = std::cell::RefCell::new(Heard::default());
        let tell = |heard: Heard| {
            if *last.borrow() != heard {
                last.replace(heard.clone());
                told(heard);
            }
        };
        loop {
            while ear.heard.is_none() && !ended {
                let Some((more, end)) = next(sound) else { return Ok(()) };
                all.extend(more);
                ended = end;
                ear.listen(&all, ended);
            }
            let Some(language) = ear.heard.clone() else { return Ok(()) };
            let of = |p: &&&Pack| {
                p.codes().any(|c| language == c || language.split('-').next() == Some(c))
            };
            let pack = packs.iter().find(of).ok_or_else(|| failed(&language))?;
            let models = self.pack(pack)?;
            let mut session =
                Session::new(&models, &language, Options::default()).map_err(failed)?;
            if !names.is_empty() {
                session.set_context_phrases(&names, 0.0);
            }
            let mut words = Words::default();
            words.take(session.push(&all));
            let another = loop {
                if ended {
                    break false;
                }
                tell(words.heard());
                let Some((more, end)) = next(sound) else { return Ok(()) };
                all.extend_from_slice(&more);
                ended = end;
                if ear.listen(&all, ended) {
                    break true;
                }
                words.take(session.push(&more));
            };
            if !another {
                // The last sentence is lost without a pause after it.
                words.take(session.push(&vec![0.0; RATE]));
                words.take(session.finish());
                words.settled.append(&mut words.open);
                tell(words.heard());
                drop(self.loaded());
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, join: bool) -> Word {
        Word { text: text.into(), start: 0.0, end: 0.0, join }
    }

    #[test]
    fn words_that_settle_leave_the_open_ones() {
        let mut words = Words::default();
        words.take(vec![Event::Partial {
            open: vec![word("Now", false)],
            tail: vec![word("show", false), word("it...", false)],
        }]);
        assert_eq!(words.heard(), Heard { text: String::new(), open: "Now show it".into() });
        words.take(vec![
            Event::Commit(vec![word("Now", false), word("show", false), word(".", true)]),
            Event::Partial { open: vec![], tail: vec![] },
        ]);
        assert_eq!(words.heard(), Heard { text: "Now show.".into(), open: String::new() });
    }

    #[test]
    fn with_no_language_added_nothing_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let local = Local::new(dir.path().into(), Source::default());
        let (told, ended) = crate::voice::tests::read(&local, &[0.0; 100], &[], true);
        assert_eq!((told, ended), (vec![], Err(Fault::NotReady)));
    }

    /// With real packs and a recording, which no test here has: the folder in
    /// `WEFT_VOICE`, `speech.wav` in it saying `WEFT_VOICE_SAYS`.
    #[test]
    #[ignore = "needs packs and a recording"]
    fn it_reads_as_every_adapter_does() {
        let dir = PathBuf::from(std::env::var_os("WEFT_VOICE").unwrap());
        let says = std::env::var("WEFT_VOICE_SAYS").unwrap();
        let file = std::fs::read(dir.join("speech.wav")).unwrap();
        let data = file.windows(4).position(|w| w == b"data").unwrap() + 8;
        let sound = crate::voice::samples(&file[data..]);
        let local = Local::new(dir, Source::default());
        crate::voice::tests::keeps_to_it(&local, &sound, &says);
        let (told, _) = crate::voice::tests::read(&local, &sound, &[], true);
        println!("{told:#?}");
    }
}
