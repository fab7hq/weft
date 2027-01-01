//! When the person has stopped: a few seconds with no speech end a recording
//! by themselves. They are counted in sound, not on a clock, so sound that
//! comes late ends nothing.

use std::path::Path;

use tinyasr::{Vad, VadState};

use super::RATE;

/// How likely a [`PART`] of sound, the next one, is speech: 0 to 1.
pub type Ear = Box<dyn FnMut(&[f32]) -> f32 + Send>;

/// How many samples are listened to at once.
const PART: usize = 512;
/// How likely it is speech where speech begins, and while it goes on.
const BEGINS: f32 = 0.5;
const GOES_ON: f32 = 0.35;
/// Anything shorter is a click or a cough.
const SPEECH: usize = RATE / 4;
/// How long nothing is said until it ends: after words, and before any.
const AFTER: usize = 3 * RATE;
const BEFORE: usize = 8 * RATE;

/// What tells speech from silence, from its file; none when it is not there.
pub fn ear(file: &Path) -> Option<Ear> {
    let vad = Vad::from_onnx(&std::fs::read(file).ok()?).ok()?;
    let mut state = VadState::new();
    Some(Box::new(move |part| vad.chunk(&mut state, part)))
}

pub struct Quiet {
    ear: Ear,
    /// What came since the last whole part.
    held: Vec<f32>,
    /// How long the speech that goes on is.
    speech: usize,
    /// How long nothing was said.
    quiet: usize,
    /// Whether anything was.
    said: bool,
}

impl Quiet {
    pub fn new(ear: Ear) -> Self {
        Quiet { ear, held: Vec::new(), speech: 0, quiet: 0, said: false }
    }

    /// Listen to what came. Whether the person has stopped.
    pub fn is_over(&mut self, more: &[f32]) -> bool {
        self.held.extend(more);
        let whole = self.held.len() / PART * PART;
        for part in self.held.drain(..whole).collect::<Vec<_>>().chunks(PART) {
            let sure = if self.speech > 0 { GOES_ON } else { BEGINS };
            self.speech = if (self.ear)(part) > sure { self.speech + PART } else { 0 };
            if self.speech >= SPEECH {
                (self.said, self.quiet) = (true, 0);
            } else {
                self.quiet += PART;
            }
            if self.quiet >= if self.said { AFTER } else { BEFORE } {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// After how many seconds a recording ends by itself: seconds of speech
    /// and of silence in turn, speech first.
    fn ends(parts: &[f32]) -> Option<f32> {
        let mut quiet = Quiet::new(Box::new(|part| part[0]));
        let mut heard = 0;
        for (i, secs) in parts.iter().enumerate() {
            let sound = vec![if i % 2 == 0 { 1.0 } else { 0.0 }; (secs * RATE as f32) as usize];
            for more in sound.chunks(RATE / 10) {
                heard += more.len();
                if quiet.is_over(more) {
                    return Some(heard as f32 / RATE as f32);
                }
            }
        }
        None
    }

    #[test]
    fn a_few_seconds_with_no_speech_end_it() {
        let near = |parts: &[f32], at: f32| {
            let ended = ends(parts).expect("it ends");
            assert!((ended - at).abs() < 0.3, "{parts:?} ended at {ended}");
        };
        near(&[2.0, 9.0], 5.0);
        // A pause to think does not; the next words count again.
        near(&[1.0, 2.5, 1.0, 9.0], 7.5);
        // Before any word they have longer.
        near(&[0.0, 20.0], 8.0);
        // A click is no word.
        near(&[1.0, 2.0, 0.1, 9.0], 4.0);
        assert_eq!(ends(&[60.0, 2.0]), None, "it goes on while they speak");
    }
}
