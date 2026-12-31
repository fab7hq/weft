//! Reading what the person says. Each way is an adapter behind [`Reads`]:
//! sound and names in, words out, partial then whole. Nothing above knows
//! which one reads.

pub mod local;
pub mod packs;
pub mod service;

use std::sync::mpsc::Receiver;

use weft_core::voice::{Fault, Heard};

/// How many samples a second of sound has, everywhere in Weft.
pub const RATE: usize = 16_000;

/// What the person says, as it comes. When it ends with no [`Sound::End`],
/// nobody waits for its words.
pub enum Sound {
    More(Vec<f32>),
    End,
}

pub trait Reads: Send + Sync {
    /// Read one recording in one language until it ends, telling what was
    /// heard so far each time that changes, and all of it last. `names` are
    /// spelled as they are where they are heard.
    fn read(
        &self,
        sound: &Receiver<Sound>,
        names: &[String],
        told: &dyn Fn(Heard),
    ) -> Result<(), Fault>;
}

/// 16-bit samples as the adapters take them. An odd byte at the end is none.
pub fn samples(bytes: &[u8]) -> Vec<f32> {
    let of = |c: &[u8; 2]| f32::from(i16::from_le_bytes(*c)) / 32_768.0;
    bytes.as_chunks().0.iter().map(of).collect()
}

/// The same back, as a WAV file.
pub fn wav(sound: &[f32]) -> Vec<u8> {
    let bytes = (sound.len() * 2) as u32;
    let rate = RATE as u32;
    let mut out = Vec::with_capacity(44 + sound.len() * 2);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes()); // PCM
    out.extend(1u16.to_le_bytes()); // mono
    out.extend(rate.to_le_bytes());
    out.extend((rate * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    for s in sound {
        let s = (s * 32_768.0).round().clamp(-32_768.0, 32_767.0);
        out.extend((s as i16).to_le_bytes());
    }
    out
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
        let ended = reader.read(&rx, names, &|h| told.lock().unwrap().push(h));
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
    fn sound_is_the_same_after_a_file_of_it() {
        let sound = samples(&[0, 0, 0, 64, 0, 192, 9]);
        assert_eq!(sound, [0.0, 0.5, -0.5]);
        let file = wav(&sound);
        assert_eq!(file.len(), 44 + 6);
        let back = samples(&file[44..]);
        assert!(back.iter().zip(&sound).all(|(a, b)| (a - b).abs() < 0.001), "{back:?}");
    }
}
