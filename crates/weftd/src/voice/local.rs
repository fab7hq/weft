//! Speech read on this machine, by TinyASR with the packs added here. It
//! reads one language in a recording: the one spoken last, until the first
//! second says which of the added ones it is. That is looked at again as more
//! is said, and when it changes, the recording is read again from its start.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};

use tinyasr::{Event, Models, Options, Session, Word, lid};
use weft_core::voice::{Fault, Heard, Pack};

use super::packs::{Source, file};
use super::{RATE, Reads, Said, Sound, Spoken, quiet};

/// The file that says which language was spoken last.
const LAST: &str = "last";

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
        self.loaded.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The language spoken last, of those that are here now.
    fn last(&self, codes: &[&'static str]) -> Option<String> {
        let last = std::fs::read_to_string(self.dir.join(LAST)).ok()?;
        codes.contains(&last.trim()).then(|| last.trim().into())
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

/// What tells languages apart.
trait Tells {
    /// How much of this sound is speech.
    fn speech(&self, sound: &[f32]) -> usize;
    fn language(&self, sound: &[f32], of: &[&str]) -> Option<String>;
}

impl Tells for lid::Model {
    fn speech(&self, sound: &[f32]) -> usize {
        lid::Model::speech(self, sound).map_or(0, |s| s.len())
    }

    fn language(&self, sound: &[f32], of: &[&str]) -> Option<String> {
        self.detect(sound, of).map(|(language, _)| language)
    }
}

/// Which language is spoken, among the added ones.
struct Ear {
    /// None when only one is here.
    model: Option<Arc<dyn Tells>>,
    codes: Vec<&'static str>,
    /// The one it is taken for: at first the one spoken last.
    heard: Option<String>,
    /// Whether this recording was long enough to tell.
    sure: bool,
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
        // Less than a second of speech says little: all of it, when it is
        // that short, is in the language spoken last.
        if !self.sure && model.speech(sound) < RATE {
            self.next = sound.len() + RATE / 4;
            if !all || self.heard.is_some() {
                return false;
            }
        } else {
            self.sure = true;
        }
        self.next = self.next.max(sound.len() * 3 / 2);
        match model.language(sound, &self.codes) {
            Some(heard) if self.heard.as_ref() != Some(&heard) => {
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
fn next(sound: &mut Spoken<'_>) -> Option<(Vec<f32>, bool)> {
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
        sound: Receiver<Sound>,
        names: &[String],
        told: &dyn Fn(Said),
    ) -> Result<(), Fault> {
        let stopped = || told(Said::Quiet);
        let speech = quiet::ear(&self.dir.join(self.source.speech.name));
        let sound = &mut Spoken::new(sound, speech, &stopped);
        let packs = self.here();
        let mut codes: Vec<&'static str> = packs.iter().flat_map(|p| p.codes()).collect();
        codes.sort_unstable();
        codes.dedup();
        let mut ear = match codes[..] {
            [] => return Err(Fault::NotReady),
            [only] => Ear { model: None, codes, heard: Some(only.into()), sure: false, next: 0 },
            _ => {
                let heard = self.last(&codes);
                Ear { model: Some(self.language()?), codes, heard, sure: false, next: RATE }
            }
        };
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut all: Vec<f32> = Vec::new();
        let mut ended = false;
        let last = std::cell::RefCell::new(Heard::default());
        let tell = |heard: Heard| {
            if *last.borrow() != heard {
                last.replace(heard.clone());
                told(Said::Heard(heard));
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
                if ear.sure && self.last(&ear.codes).as_ref() != Some(&language) {
                    // One not kept costs the next recording its first second.
                    let _ = crate::kept::write(&self.dir.join(LAST), &language);
                }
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

    /// A second of it tells: what is said is in the language its last sample
    /// stands for.
    struct Last;

    impl Tells for Last {
        fn speech(&self, sound: &[f32]) -> usize {
            sound.len()
        }

        fn language(&self, sound: &[f32], of: &[&str]) -> Option<String> {
            of.get(*sound.last()? as usize).map(ToString::to_string)
        }
    }

    #[test]
    fn a_recording_is_in_the_language_spoken_last_until_it_says_another() {
        let ear = |heard: Option<&str>| {
            let (codes, heard) = (vec!["en", "es"], heard.map(String::from));
            Ear { model: Some(Arc::new(Last)), codes, heard, sure: false, next: RATE }
        };
        let (short, long) = (vec![1.0; RATE / 2], vec![1.0; RATE]);
        let mut known = ear(Some("en"));
        assert!(!known.listen(&short, false) && !known.listen(&short, true));
        assert_eq!((known.heard.as_deref(), known.sure), (Some("en"), false));
        assert!(known.listen(&long, false), "a second of it says another");
        assert_eq!((known.heard.as_deref(), known.sure), (Some("es"), true));
        assert!(!known.listen(&long, true), "and keeps to it");

        // None was spoken yet: the first is heard from however little there is.
        let mut first = ear(None);
        assert!(!first.listen(&short, false) && first.heard.is_none());
        assert!(first.listen(&short, true));
        assert_eq!(first.heard.as_deref(), Some("es"));
    }

    #[test]
    fn the_language_spoken_last_counts_while_it_is_here() {
        let dir = tempfile::tempdir().unwrap();
        let local = Local::new(dir.path().into(), Source::default());
        assert_eq!(local.last(&["en", "es"]), None);
        std::fs::write(dir.path().join(LAST), "es\n").unwrap();
        assert_eq!(local.last(&["en", "es"]).as_deref(), Some("es"));
        assert_eq!(local.last(&["en"]), None);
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
