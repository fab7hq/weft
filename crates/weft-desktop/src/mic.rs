//! The microphone: what the person says, as 16-bit samples at the rate the
//! daemon reads, from the moment they press until they press again.

use std::f64::consts::PI;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use cpal::traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample};

/// How many samples a second the daemon reads.
const RATE: u32 = 16_000;

/// How often what was said is handed on.
const EVERY: Duration = Duration::from_millis(100);

/// Why there is nothing to hear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum No {
    /// The person's system does not let Weft use it.
    NotAllowed,
    /// There is none, or it went.
    Gone,
}

pub enum Got {
    /// Little-endian 16-bit samples of one channel.
    Sound(Vec<u8>),
    No(No),
}

/// The microphone while it is open. Dropped, it closes, and what it heard
/// before is still there to take.
pub struct Mic {
    pub got: Receiver<Got>,
    open: Option<Sender<()>>,
}

impl Mic {
    /// One that hears what `got` is sent.
    pub fn of(got: Receiver<Got>, open: Sender<()>) -> Self {
        Mic { got, open: Some(open) }
    }

    /// The microphone the person's system has chosen. It opens on a thread of
    /// its own: a wireless one takes a second, and the first time the system
    /// asks the person.
    pub fn open() -> Self {
        let (tx, got) = channel();
        let (open, closed) = channel();
        std::thread::spawn(move || {
            if let Err(no) = hear(&tx, &closed) {
                let _ = tx.send(Got::No(no));
            }
        });
        Mic::of(got, open)
    }

    /// Closes it: what it heard last comes, then `got` ends.
    pub fn close(&mut self) {
        self.open = None;
    }
}

enum Heard {
    /// The samples of one channel, and how many a second.
    Some(Vec<f32>),
    Gone,
}

/// Hears until `closed` ends.
fn hear(tx: &Sender<Got>, closed: &Receiver<()>) -> Result<(), No> {
    if !allowed(closed)? {
        return Ok(());
    }
    let device = cpal::default_host().default_input_device().ok_or(No::Gone)?;
    let config = device.default_input_config().map_err(|e| why(e.kind()))?;
    let (say, said) = channel();
    let stream = match config.sample_format() {
        SampleFormat::I8 => stream::<i8>(&device, config.into(), say),
        SampleFormat::I16 => stream::<i16>(&device, config.into(), say),
        SampleFormat::I32 => stream::<i32>(&device, config.into(), say),
        SampleFormat::U8 => stream::<u8>(&device, config.into(), say),
        SampleFormat::U16 => stream::<u16>(&device, config.into(), say),
        SampleFormat::F32 => stream::<f32>(&device, config.into(), say),
        SampleFormat::F64 => stream::<f64>(&device, config.into(), say),
        _ => return Err(No::Gone),
    };
    let stream = stream.map_err(|e| why(e.kind()))?;
    stream.play().map_err(|e| why(e.kind()))?;
    let mut slower = Slower::from(config.sample_rate());
    let mut hand_on = || {
        let mut sound = Vec::new();
        for heard in said.try_iter() {
            match heard {
                Heard::Some(samples) => slower.take(&samples, &mut sound),
                Heard::Gone => return Err(No::Gone),
            }
        }
        if !sound.is_empty() {
            let _ = tx.send(Got::Sound(sound));
        }
        Ok(())
    };
    while closed.recv_timeout(EVERY) == Err(RecvTimeoutError::Timeout) {
        hand_on()?;
    }
    drop(stream);
    hand_on()
}

fn stream<T: SizedSample>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    say: Sender<Heard>,
) -> Result<cpal::Stream, cpal::Error>
where
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels.max(1));
    let gone = say.clone();
    device.build_input_stream(
        config,
        move |samples: &[T], _: &cpal::InputCallbackInfo| {
            let one = |of: &[T]| of.iter().map(|s| f32::from_sample_(*s)).sum::<f32>();
            let mono = samples.chunks_exact(channels).map(|of| one(of) / channels as f32);
            let _ = say.send(Heard::Some(mono.collect()));
        },
        move |e| {
            if matches!(e.kind(), ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated) {
                let _ = gone.send(Heard::Gone);
            }
        },
        None,
    )
}

fn why(kind: ErrorKind) -> No {
    match kind {
        ErrorKind::PermissionDenied => No::NotAllowed,
        _ => No::Gone,
    }
}

/// Whether Weft may hear: the system asks the person the first time. `false`
/// once they stopped before they answered.
#[cfg(target_os = "macos")]
fn allowed(closed: &Receiver<()>) -> Result<bool, No> {
    use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
    // SAFETY: a constant of the system's, there as long as the framework is.
    let audio = unsafe { AVMediaTypeAudio }.ok_or(No::Gone)?;
    // SAFETY: `audio` is one of the two media types it takes.
    match unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) } {
        AVAuthorizationStatus::Authorized => return Ok(true),
        AVAuthorizationStatus::NotDetermined => {}
        _ => return Err(No::NotAllowed),
    }
    let (tx, answer) = channel();
    let said = block2::RcBlock::new(move |yes: objc2::runtime::Bool| {
        let _ = tx.send(yes.as_bool());
    });
    // SAFETY: as above; the block may be called on any thread, and is only a
    // sender's.
    unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(audio, &said) };
    loop {
        match answer.recv_timeout(EVERY) {
            Ok(true) => return Ok(true),
            Ok(false) | Err(RecvTimeoutError::Disconnected) => return Err(No::NotAllowed),
            Err(RecvTimeoutError::Timeout) => {
                if closed.try_recv() == Err(std::sync::mpsc::TryRecvError::Disconnected) {
                    return Ok(false);
                }
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn allowed(_closed: &Receiver<()>) -> Result<bool, No> {
    Ok(true)
}

/// The microphone's samples at the rate the daemon reads. What is too high
/// for that rate is taken out first, or it would be heard as noise.
struct Slower {
    /// So many samples come for each `out` that go.
    came: usize,
    out: usize,
    /// How each sample around one weighs in it, for each place it can fall.
    weights: Vec<Vec<f32>>,
    /// The samples still to weigh, and where the next one falls in them, in
    /// parts of `out`.
    held: Vec<f32>,
    at: usize,
}

impl Slower {
    fn from(rate: u32) -> Self {
        let rate = rate.max(1);
        let shared = gcd(rate, RATE);
        let (came, out) = ((rate / shared) as usize, (RATE / shared) as usize);
        // How much of the sound stays, and how far each side is looked at.
        let keeps = 0.92 * (f64::from(RATE) / f64::from(rate)).min(1.0);
        let side = (12.0 / keeps).ceil() as usize;
        let weights = (0..out).map(|place| {
            let part = place as f64 / out as f64;
            let one = |i: usize| {
                let x = i as f64 - (side as f64 - 1.0) - part;
                let sinc = match x * keeps * PI {
                    0.0 => 1.0,
                    x => x.sin() / x,
                };
                let edge = 0.5 + 0.5 * (PI * x / side as f64).cos();
                if x.abs() < side as f64 { keeps * sinc * edge } else { 0.0 }
            };
            let all: Vec<f64> = (0..2 * side).map(one).collect();
            let sum: f64 = all.iter().sum();
            all.into_iter().map(|w| (w / sum) as f32).collect()
        });
        let weights = weights.collect();
        // Silence before the first sample, so it is heard whole.
        Slower { came, out, weights, held: vec![0.0; side - 1], at: 0 }
    }

    fn take(&mut self, samples: &[f32], sound: &mut Vec<u8>) {
        self.held.extend_from_slice(samples);
        loop {
            let first = self.at / self.out;
            let weights = &self.weights[self.at % self.out];
            let Some(around) = self.held.get(first..first + weights.len()) else { break };
            let one: f32 = around.iter().zip(weights).map(|(s, w)| s * w).sum();
            let one = (one * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16;
            sound.extend(one.to_le_bytes());
            self.at += self.came;
        }
        let done = (self.at / self.out).min(self.held.len());
        self.held.drain(..done);
        self.at -= done * self.out;
    }
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tone of `hz` as a microphone at `rate` hears it, a second long, in
    /// the pieces it comes in: how strong it is after, and how many samples.
    fn tone(rate: u32, hz: f64) -> (f64, usize) {
        let samples: Vec<f32> = (0..rate)
            .map(|i| (f64::from(i) / f64::from(rate) * hz * 2.0 * PI).sin() as f32 / 2.0)
            .collect();
        let (mut slower, mut sound) = (Slower::from(rate), Vec::new());
        for piece in samples.chunks(441) {
            slower.take(piece, &mut sound);
        }
        let out: Vec<f64> = sound
            .as_chunks()
            .0
            .iter()
            .map(|b| f64::from(i16::from_le_bytes(*b)) / 32_768.0)
            .collect();
        let middle = &out[2_000..14_000];
        let strong = (middle.iter().map(|s| s * s).sum::<f64>() / middle.len() as f64).sqrt();
        (strong * 2.0 * 2f64.sqrt(), out.len())
    }

    #[test]
    fn speech_keeps_its_loudness_and_length_at_the_rate_the_daemon_reads() {
        for rate in [8_000, 16_000, 24_000, 44_100, 48_000, 96_000] {
            let (strong, long) = tone(rate, 1_000.0);
            assert!((strong - 1.0).abs() < 0.02, "{rate}: {strong}");
            assert!((15_900..=16_000).contains(&long), "{rate}: {long}");
        }
    }

    #[test]
    fn what_is_too_high_for_that_rate_does_not_become_noise() {
        for rate in [44_100, 48_000] {
            let (strong, _) = tone(rate, 11_000.0);
            assert!(strong < 0.01, "{rate}: {strong}");
        }
    }
}
