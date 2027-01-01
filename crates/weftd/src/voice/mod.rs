//! Reading what the person says, on this machine. What reads is an adapter
//! behind [`Reads`]: sound and names in, words out, partial then whole.

pub mod apart;
pub mod local;
pub mod packs;
pub mod quiet;

use std::sync::mpsc::{Receiver, RecvError, TryRecvError};

use weft_core::voice::{Fault, Heard};

/// How many samples a second of sound has, everywhere in Weft.
pub const RATE: usize = 16_000;

/// What the person says, as it comes. When it ends with no [`Sound::End`],
/// nobody waits for its words.
pub enum Sound {
    More(Vec<f32>),
    End,
}

/// What is told of a recording while it is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// All that was heard so far.
    Heard(Heard),
    /// The person has stopped: it takes no more sound, and its last words are
    /// still to come.
    Quiet,
}

/// One recording as it comes to what reads it. It ends when the client says
/// so, or by itself once the person has stopped.
pub struct Spoken<'a> {
    sound: Receiver<Sound>,
    quiet: Option<quiet::Quiet>,
    stopped: &'a dyn Fn(),
    over: bool,
}

impl<'a> Spoken<'a> {
    /// `stopped` hears that it ended by itself; with nothing to tell speech
    /// from silence it never does.
    pub fn new(sound: Receiver<Sound>, ear: Option<quiet::Ear>, stopped: &'a dyn Fn()) -> Self {
        Spoken { sound, quiet: ear.map(quiet::Quiet::new), stopped, over: false }
    }

    pub fn recv(&mut self) -> Result<Sound, RecvError> {
        if self.over { Ok(Sound::End) } else { self.sound.recv().map(|s| self.takes(s)) }
    }

    pub fn try_recv(&mut self) -> Result<Sound, TryRecvError> {
        if self.over { Ok(Sound::End) } else { self.sound.try_recv().map(|s| self.takes(s)) }
    }

    fn takes(&mut self, sound: Sound) -> Sound {
        if let (Sound::More(more), Some(quiet)) = (&sound, &mut self.quiet)
            && quiet.is_over(more)
        {
            self.over = true;
            (self.stopped)();
        }
        sound
    }
}

pub trait Reads: Send + Sync {
    /// Read one recording in one language until it ends, telling what was
    /// heard so far each time that changes, and all of it last. `names` are
    /// spelled as they are where they are heard.
    fn read(
        &self,
        sound: Receiver<Sound>,
        names: &[String],
        told: &dyn Fn(Said),
    ) -> Result<(), Fault>;

    /// Asked now and then: let go of what was not used for a while.
    fn rest(&self) {}

    /// Whether it has a process that runs now.
    fn runs(&self) -> bool {
        false
    }
}

/// 16-bit samples as the adapters take them. An odd byte at the end is none.
pub fn samples(bytes: &[u8]) -> Vec<f32> {
    let of = |c: &[u8; 2]| f32::from(i16::from_le_bytes(*c)) / 32_768.0;
    bytes.as_chunks().0.iter().map(of).collect()
}

/// The same, back as [`samples`] takes them.
pub fn bytes(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|s| ((s * 32_768.0) as i16).to_le_bytes()).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;
    use std::sync::mpsc::channel;

    use super::*;

    /// What an adapter told of one recording, and how it ended.
    pub(crate) fn read(
        reader: &dyn Reads,
        sound: &[f32],
        names: &[String],
        ends: bool,
    ) -> (Vec<Heard>, Result<(), Fault>) {
        let (tx, rx) = channel();
        for part in sound.chunks(RATE / 10) {
            tx.send(Sound::More(part.to_vec())).unwrap();
        }
        if ends {
            tx.send(Sound::End).unwrap();
        }
        drop(tx);
        let told = Mutex::new(Vec::new());
        let ended = reader.read(rx, names, &|said| {
            if let Said::Heard(h) = said {
                told.lock().unwrap().push(h);
            }
        });
        (told.into_inner().unwrap(), ended)
    }

    /// What every adapter keeps to, with `sound` holding `words`.
    pub(crate) fn keeps_to_it(reader: &dyn Reads, sound: &[f32], words: &str) {
        let (told, ended) = read(reader, sound, &["Weft".into()], true);
        assert_eq!(ended, Ok(()));
        let last = told.last().expect("the whole of it is told last");
        assert!(last.text.to_lowercase().contains(words) && last.open.is_empty(), "{last:?}");
        assert!(told.windows(2).all(|w| w[0] != w[1]), "nothing is told twice");

        // Dropped: read no further, and no fault of anyone's.
        assert_eq!(read(reader, sound, &[], false).1, Ok(()));
        // Nothing said: nothing heard.
        let (told, ended) = read(reader, &[], &[], true);
        assert_eq!((told.last().cloned().unwrap_or_default(), ended), (Heard::default(), Ok(())));
    }

    #[test]
    fn an_odd_byte_at_the_end_is_no_sample() {
        let sound = samples(&[0, 0, 0, 64, 0, 192, 9]);
        assert_eq!(sound, [0.0, 0.5, -0.5]);
        let all: Vec<u8> = (i16::MIN..=i16::MAX).flat_map(i16::to_le_bytes).collect();
        assert_eq!(bytes(&samples(&all)), all, "nothing is lost on the way back");
    }
}
