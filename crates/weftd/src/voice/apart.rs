//! Speech read in a process of its own, `weft hear`, which ends once nothing
//! was said for a while. A pack takes over a hundred megabytes while it is
//! used, and the system takes back all of it only from a process that ended:
//! what a program lets go of, macOS leaves with it. A fault in the reading
//! ends that process, and no agent.
//!
//! The two speak in lines of JSON: [`Ask`] to it, [`Tell`] from it. It ends
//! when its input does, so none outlives the daemon.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use base64ct::{Base64, Encoding as _};
use serde::{Deserialize, Serialize};
use weft_core::voice::{Fault, Heard};

use super::{Reads, Said, Sound, bytes, samples};

/// How long it runs after the last recording. It is there again a tenth of a
/// second after the next press.
const KEPT: Duration = Duration::from_secs(60);

/// What is asked of it, each of one recording.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Ask {
    Begin { id: u64, names: Vec<String> },
    Sound { id: u64, sound: String },
    End { id: u64 },
    Drop { id: u64 },
}

/// What it tells, each of one recording.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Tell {
    Heard { id: u64, text: String, open: String },
    Quiet { id: u64 },
    Ended { id: u64, fault: Option<String> },
}

/// What came of one recording.
enum Came {
    Said(Said),
    Ended(Result<(), Fault>),
}

/// Where the words of each recording it reads go; none once it is gone.
type Hearing = Arc<Mutex<Option<HashMap<u64, Sender<Came>>>>>;

/// The two ends of it, and the process to wait for once it ended.
pub struct Pipes {
    to: Box<dyn Write + Send>,
    from: Box<dyn Read + Send>,
    process: Option<Child>,
}

/// One that runs. Its input closes with the last `asks`, and it ends.
struct Running {
    /// None once it was let go of.
    asks: Option<Sender<Ask>>,
    hearing: Hearing,
    used: Instant,
}

pub struct Apart {
    start: Box<dyn Fn() -> std::io::Result<Pipes> + Send + Sync>,
    running: Mutex<(u64, Option<Running>)>,
}

impl Apart {
    /// `program` is this same Weft; the packs are in `dir`.
    pub fn new(program: PathBuf, dir: PathBuf) -> Self {
        Apart::started_by(move || {
            let mut process = Command::new(&program)
                .arg("hear")
                .arg(&dir)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;
            let (to, from) = (process.stdin.take(), process.stdout.take());
            let (to, from) = to.zip(from).ok_or(std::io::ErrorKind::BrokenPipe)?;
            Ok(Pipes { to: Box::new(to), from: Box::new(from), process: Some(process) })
        })
    }

    fn started_by(start: impl Fn() -> std::io::Result<Pipes> + Send + Sync + 'static) -> Self {
        Apart { start: Box::new(start), running: Mutex::new((0, None)) }
    }

    fn running(&self) -> MutexGuard<'_, (u64, Option<Running>)> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A recording begins, in the one that runs or a new one: its number,
    /// where its sound goes and where its words come from.
    fn begin(&self, names: &[String]) -> std::io::Result<(u64, Sender<Ask>, Receiver<Came>)> {
        let mut now = self.running();
        now.0 += 1;
        let id = now.0;
        let (tx, came) = channel();
        let asks = match now.1.as_mut().and_then(|r| r.takes(id, &tx)) {
            Some(asks) => asks,
            None => {
                let new = now.1.insert(run((self.start)()?));
                new.takes(id, &tx).ok_or(std::io::ErrorKind::BrokenPipe)?
            }
        };
        // When it went meanwhile, no word comes, which is told as a fault.
        let _ = asks.send(Ask::Begin { id, names: names.to_vec() });
        Ok((id, asks, came))
    }
}

impl Running {
    /// Where the sound of this recording goes, when it is still there to
    /// read it.
    fn takes(&mut self, id: u64, words: &Sender<Came>) -> Option<Sender<Ask>> {
        let asks = self.asks.clone()?;
        held(&self.hearing).as_mut()?.insert(id, words.clone());
        self.used = Instant::now();
        Some(asks)
    }

    fn is_idle(&self) -> bool {
        held(&self.hearing).as_ref().is_none_or(HashMap::is_empty)
    }
}

fn held(hearing: &Hearing) -> MutexGuard<'_, Option<HashMap<u64, Sender<Came>>>> {
    hearing.lock().unwrap_or_else(|e| e.into_inner())
}

/// Write to it and listen to it, until it ends.
fn run(pipes: Pipes) -> Running {
    let Pipes { mut to, from, mut process } = pipes;
    let (asks, asked) = channel::<Ask>();
    std::thread::spawn(move || {
        for ask in asked {
            if write(&mut to, &ask).is_err() {
                return;
            }
        }
    });
    let hearing: Hearing = Arc::new(Mutex::new(Some(HashMap::new())));
    let all = hearing.clone();
    std::thread::spawn(move || {
        for tell in lines::<Tell>(BufReader::new(from)) {
            let (id, came) = match tell {
                Tell::Heard { id, text, open } => {
                    (id, Came::Said(Said::Heard(Heard { text, open })))
                }
                Tell::Quiet { id } => (id, Came::Said(Said::Quiet)),
                Tell::Ended { id, fault } => {
                    (id, Came::Ended(fault.map_or(Ok(()), |f| Err(of(&f)))))
                }
            };
            let over = matches!(came, Came::Ended(_));
            let mut all = held(&all);
            let Some(all) = all.as_mut() else { break };
            if let Some(words) = if over { all.remove(&id) } else { all.get(&id).cloned() } {
                let _ = words.send(came);
            }
        }
        // It says no more, so it is over, however it came to that.
        if let Some(process) = process.as_mut() {
            let _ = process.kill();
            let _ = process.wait();
        }
        // Each recording it still read hears that no more words come.
        held(&all).take();
    });
    Running { asks: Some(asks), hearing, used: Instant::now() }
}

impl Reads for Apart {
    fn read(
        &self,
        sound: Receiver<Sound>,
        names: &[String],
        told: &dyn Fn(Said),
    ) -> Result<(), Fault> {
        let (id, asks, came) = self.begin(names).map_err(|e| {
            eprintln!("weft: speech is not read here: {e}");
            Fault::Failed
        })?;
        std::thread::spawn(move || {
            for sound in sound {
                let (ask, last) = match sound {
                    Sound::More(more) => {
                        (Ask::Sound { id, sound: Base64::encode_string(&bytes(&more)) }, false)
                    }
                    Sound::End => (Ask::End { id }, true),
                };
                if asks.send(ask).is_err() || last {
                    return;
                }
            }
            let _ = asks.send(Ask::Drop { id });
        });
        let ended = loop {
            match came.recv() {
                Ok(Came::Said(said)) => told(said),
                Ok(Came::Ended(ended)) => break ended,
                Err(_) => break Err(Fault::Failed),
            }
        };
        if let Some(running) = self.running().1.as_mut() {
            running.used = Instant::now();
        }
        ended
    }

    fn rest(&self) {
        let Ok(mut now) = self.running.try_lock() else { return };
        if let Some(r) = now.1.as_mut().filter(|r| r.is_idle() && r.used.elapsed() > KEPT) {
            r.asks = None;
        }
    }

    fn runs(&self) -> bool {
        self.running().1.as_ref().is_some_and(|r| held(&r.hearing).is_some())
    }
}

fn of(code: &str) -> Fault {
    if code == Fault::NotReady.code() { Fault::NotReady } else { Fault::Failed }
}

fn write(to: &mut impl Write, line: &impl Serialize) -> std::io::Result<()> {
    let mut text = serde_json::to_vec(line)?;
    text.push(b'\n');
    to.write_all(&text)?;
    to.flush()
}

/// Each line that reads, until there are no more.
fn lines<T: for<'a> Deserialize<'a>>(from: impl BufRead) -> impl Iterator<Item = T> {
    from.lines().map_while(Result::ok).filter_map(|line| serde_json::from_str(&line).ok())
}

/// `weft hear <dir>`: read what the daemon sends with the packs in `dir`,
/// until it sends no more.
pub fn hear(dir: &Path) {
    let reader = super::local::Local::new(dir.into(), Default::default());
    serve(Arc::new(reader), std::io::stdin().lock(), std::io::stdout());
}

fn serve(reader: Arc<dyn Reads>, asked: impl BufRead, mut to: impl Write + Send + 'static) {
    let (tell, tells) = channel::<Tell>();
    std::thread::spawn(move || {
        for tell in tells {
            if write(&mut to, &tell).is_err() {
                return;
            }
        }
    });
    let mut listening: HashMap<u64, Sender<Sound>> = HashMap::new();
    for ask in lines::<Ask>(asked) {
        match ask {
            Ask::Begin { id, names } => {
                let (tx, sound) = channel();
                listening.insert(id, tx);
                let (reader, tell) = (reader.clone(), tell.clone());
                std::thread::spawn(move || {
                    let told = |said| {
                        let _ = tell.send(match said {
                            Said::Heard(Heard { text, open }) => Tell::Heard { id, text, open },
                            Said::Quiet => Tell::Quiet { id },
                        });
                    };
                    // A fault in the arithmetic ends this recording alone.
                    let read = || reader.read(sound, &names, &told);
                    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(read));
                    let fault = ended.unwrap_or(Err(Fault::Failed)).err();
                    let fault = fault.map(|f| f.code().to_string());
                    let _ = tell.send(Tell::Ended { id, fault });
                });
            }
            Ask::Sound { id, sound } => {
                if let (Some(to), Ok(sound)) = (listening.get(&id), Base64::decode_vec(&sound)) {
                    let _ = to.send(Sound::More(samples(&sound)));
                }
            }
            Ask::End { id } => {
                if let Some(to) = listening.remove(&id) {
                    let _ = to.send(Sound::End);
                }
            }
            Ask::Drop { id } => {
                listening.remove(&id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Says how many samples came, and is quiet after a part of ten.
    struct Counts;

    impl Reads for Counts {
        fn read(
            &self,
            sound: Receiver<Sound>,
            names: &[String],
            told: &dyn Fn(Said),
        ) -> Result<(), Fault> {
            let mut n = 0;
            let say = |text: String| told(Said::Heard(Heard { text, open: names.join(" ") }));
            loop {
                match sound.recv() {
                    Ok(Sound::More(more)) if more.is_empty() => panic!("a fault"),
                    Ok(Sound::More(more)) => {
                        n += more.len();
                        say(format!("{n} {}", more[0]));
                        if more.len() == 10 {
                            told(Said::Quiet);
                            return Err(Fault::NotReady);
                        }
                    }
                    Ok(Sound::End) => return Ok(()),
                    Err(_) => return Err(Fault::Failed),
                }
            }
        }
    }

    /// One whose far end runs here, how often it was started, and the last
    /// connection to it.
    fn apart() -> (Arc<Apart>, Arc<AtomicUsize>, Arc<Mutex<Option<UnixStream>>>) {
        let (starts, line) = (Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(None)));
        let (count, kept) = (starts.clone(), line.clone());
        let apart = Apart::started_by(move || {
            count.fetch_add(1, Ordering::Relaxed);
            let ((to, asked), (tell, from)) = (UnixStream::pair()?, UnixStream::pair()?);
            *kept.lock().unwrap() = Some(tell.try_clone()?);
            std::thread::spawn(move || {
                let end = tell.try_clone().unwrap();
                serve(Arc::new(Counts), BufReader::new(asked), tell);
                end.shutdown(std::net::Shutdown::Both).unwrap();
            });
            Ok(Pipes { to: Box::new(to), from: Box::new(from), process: None })
        });
        (Arc::new(apart), starts, line)
    }

    fn read(apart: &Apart, sound: Vec<Sound>, name: &str) -> (Vec<String>, Result<(), Fault>) {
        let (tx, rx) = channel();
        sound.into_iter().for_each(|s| tx.send(s).unwrap());
        let told = Mutex::new(Vec::new());
        let ended = apart.read(rx, &[name.into()], &|said| {
            told.lock().unwrap().push(match said {
                Said::Heard(h) => format!("{} {}", h.text, h.open),
                Said::Quiet => "quiet".into(),
            })
        });
        (told.into_inner().unwrap(), ended)
    }

    #[test]
    fn what_is_read_apart_is_told_as_if_it_were_read_here() {
        let (apart, starts, _) = apart();
        let more = |n| Sound::More(vec![-0.5; n]);
        let (told, ended) = read(&apart, vec![more(3), more(4), Sound::End], "Weft");
        assert_eq!((told, ended), (vec!["3 -0.5 Weft".into(), "7 -0.5 Weft".into()], Ok(())));
        let (told, ended) = read(&apart, vec![more(10)], "a");
        assert_eq!(told, ["10 -0.5 a", "quiet"]);
        assert_eq!(ended, Err(Fault::NotReady));
        // A fault in one recording ends no other.
        assert_eq!(read(&apart, vec![more(0)], "a").1, Err(Fault::Failed));
        assert_eq!(read(&apart, vec![more(1), Sound::End], "a").1, Ok(()));
        assert_eq!(starts.load(Ordering::Relaxed), 1, "one reads them all");
    }

    #[test]
    fn two_recordings_at_once_hear_their_own_words() {
        let (apart, _, _) = apart();
        let (one, first) = channel();
        let (said, words) = channel();
        let reads = apart.clone();
        let ended = std::thread::spawn(move || reads.read(first, &[], &|s| said.send(s).unwrap()));
        one.send(Sound::More(vec![0.0; 2])).unwrap();
        assert!(matches!(words.recv().unwrap(), Said::Heard(h) if h.text == "2 0"));
        let (told, _) = read(&apart, vec![Sound::More(vec![0.0; 5]), Sound::End], "b");
        assert_eq!(told, ["5 0 b"]);
        one.send(Sound::End).unwrap();
        assert_eq!(ended.join().unwrap(), Ok(()));
        assert!(words.recv().is_err(), "no word of the other");
    }

    #[test]
    fn it_ends_once_it_was_not_used_for_a_while_and_is_there_again() {
        let (apart, starts, _) = apart();
        let once = || read(&apart, vec![Sound::More(vec![0.0]), Sound::End], "a").1;
        once().unwrap();
        let asks = |a: &Apart| a.running().1.as_ref().unwrap().asks.is_some();
        apart.rest();
        assert!(asks(&apart) && apart.runs(), "it was used a moment ago");
        apart.running().1.as_mut().unwrap().used -= KEPT;
        apart.rest();
        let until = Instant::now() + Duration::from_secs(20);
        while apart.runs() {
            assert!(Instant::now() < until, "it runs on");
            std::thread::yield_now();
        }
        once().unwrap();
        assert_eq!(starts.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn one_that_dies_fails_its_recording_and_the_next_has_a_new_one() {
        let (apart, starts, line) = apart();
        let (_open, sound) = channel();
        let reads = apart.clone();
        let (said, words) = channel();
        _open.send(Sound::More(vec![0.0])).unwrap();
        let ended = std::thread::spawn(move || reads.read(sound, &[], &|s| said.send(s).unwrap()));
        words.recv().unwrap();
        line.lock().unwrap().take().unwrap().shutdown(std::net::Shutdown::Both).unwrap();
        assert_eq!(ended.join().unwrap(), Err(Fault::Failed));
        assert_eq!(read(&apart, vec![Sound::More(vec![0.0]), Sound::End], "a").1, Ok(()));
        assert_eq!(starts.load(Ordering::Relaxed), 2);
    }
}
