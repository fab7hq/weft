//! Speech read by the service the person set: the whole recording is sent to
//! `{address}/audio/transcriptions` once they stop, and its words come back.
//! Its key stands in a file only this user can read, as the header `curl`
//! sends, so it is never on a command line. A key goes to the computer it was
//! given for, and to no other.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Receiver;

use weft_core::voice::{Fault, Heard, Set, host};

use super::{RATE, Reads, Sound, wav};

pub struct Service {
    pub dir: PathBuf,
    pub set: Set,
}

const KEY: &str = "key";
const KEY_FOR: &str = "key-for";

/// Whether there is a key for this address.
pub fn has_key(dir: &Path, address: &str) -> bool {
    let given_for = std::fs::read_to_string(dir.join(KEY_FOR)).unwrap_or_default();
    dir.join(KEY).is_file() && given_for == host(address)
}

/// Keep `key` for this address, or none at all.
pub fn keep_key(dir: &Path, address: &str, key: Option<&str>) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt as _;
    for old in [KEY, KEY_FOR] {
        match std::fs::remove_file(dir.join(old)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    let Some(key) = key else { return Ok(()) };
    let new = |name: &str, text: String| {
        let open = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(dir.join(name));
        open?.write_all(text.as_bytes())
    };
    new(KEY, format!("Authorization: Bearer {key}\n"))?;
    new(KEY_FOR, host(address).to_string())
}

/// A key as it is typed or pasted; none when it cannot be one.
pub fn key(typed: &str) -> Option<&str> {
    let typed = typed.trim();
    let fits = !typed.is_empty() && typed.len() <= 4096;
    (fits && typed.chars().all(|c| c.is_ascii_graphic())).then_some(typed)
}

impl Service {
    /// Send it, and take its words.
    fn send(&self, sound: &[f32], names: &[String]) -> Result<String, Fault> {
        let mut curl = Command::new("curl");
        curl.args(["-sS", "--proto", "=http,https", "--connect-timeout", "15"]).args([
            "--max-time",
            "180",
            "-w",
            "\n%{http_code}",
        ]);
        if has_key(&self.dir, &self.set.address) {
            curl.arg("-H").arg(format!("@{}", self.dir.join(KEY).display()));
        }
        curl.args(["-F", "file=@-;filename=speech.wav;type=audio/wav"])
            .args(["--form-string", &format!("model={}", self.set.model)])
            .args(["--form-string", "response_format=json"]);
        if !names.is_empty() {
            curl.args(["--form-string", &format!("prompt={}", names.join(", "))]);
        }
        let mut child = curl
            .arg("--")
            .arg(format!("{}/audio/transcriptions", self.set.address))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| Fault::Failed)?;
        let mut stdin = child.stdin.take().expect("piped");
        let _ = stdin.write_all(&wav(sound));
        drop(stdin);
        let out = child.wait_with_output().map_err(|_| Fault::Failed)?;
        let said = String::from_utf8_lossy(&out.stdout);
        let (body, status) = said.rsplit_once('\n').unwrap_or(("", &said));
        match status.trim().parse().unwrap_or(0) {
            200..=299 => {}
            other => return Err(Fault::of_status(other)),
        }
        let body: serde_json::Value = serde_json::from_str(body).map_err(|_| Fault::Failed)?;
        body["text"].as_str().map(|t| t.trim().to_string()).ok_or(Fault::Failed)
    }

    /// Whether it takes the key and the model: a second of quiet is sent.
    pub fn test(&self) -> Result<(), Fault> {
        self.send(&vec![0.0; RATE], &[]).map(|_| ())
    }
}

impl Reads for Service {
    fn read(
        &self,
        sound: &Receiver<Sound>,
        names: &[String],
        told: &dyn Fn(Heard),
    ) -> Result<(), Fault> {
        let mut all = Vec::new();
        loop {
            match sound.recv() {
                Ok(Sound::More(more)) => all.extend(more),
                Ok(Sound::End) => break,
                Err(_) => return Ok(()),
            }
        }
        if all.is_empty() {
            return Ok(());
        }
        told(Heard { text: self.send(&all, names)?, open: String::new() });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader, Read as _};
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::mpsc::channel;

    use super::*;

    /// A service that gives each request the next of these answers, and tells
    /// what it was asked.
    fn stand_in(answers: Vec<(u16, &'static str)>) -> (String, Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/v1", listener.local_addr().unwrap());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for (status, body) in answers {
                let (mut to, _) = listener.accept().unwrap();
                let mut from = BufReader::new(to.try_clone().unwrap());
                let (mut asked, mut line, mut length) = (String::new(), String::new(), 0);
                while from.read_line(&mut line).unwrap() > 2 {
                    let lower = line.to_lowercase();
                    if let Some(n) = lower.strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                    if lower.starts_with("expect:") {
                        to.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").unwrap();
                    }
                    asked += &std::mem::take(&mut line);
                }
                let mut form = vec![0; length];
                from.read_exact(&mut form).unwrap();
                asked += &String::from_utf8_lossy(&form);
                let _ = tx.send(asked);
                let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\n", body.len());
                to.write_all(format!("{head}Connection: close\r\n\r\n{body}").as_bytes()).unwrap();
            }
        });
        (address, rx)
    }

    fn service(dir: &Path, address: &str) -> Service {
        let set = Set { address: address.into(), model: "a-model".into(), ..Set::default() };
        Service { dir: dir.into(), set }
    }

    #[test]
    fn it_reads_as_every_adapter_does() {
        let dir = tempfile::tempdir().unwrap();
        let (address, asked) = stand_in(vec![(200, r#"{"text": " Show it. "}"#)]);
        let sound = vec![0.1; RATE];
        crate::voice::tests::keeps_to_it(&service(dir.path(), &address), &sound, "show it");
        let asked = asked.recv().unwrap();
        assert!(asked.starts_with("POST /v1/audio/transcriptions "), "{asked:.200}");
        assert!(asked.contains("a-model") && asked.contains("RIFF") && asked.contains("Weft"));
        assert!(!asked.to_lowercase().contains("authorization"), "there is no key");
    }

    #[test]
    fn a_key_goes_to_the_service_it_was_given_for_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (address, asked) = stand_in(vec![(200, r#"{"text": ""}"#), (200, r#"{"text": ""}"#)]);
        keep_key(dir.path(), &address, Some("sk-1")).unwrap();
        keep_key(dir.path(), &address, Some("sk-2")).unwrap();
        let mode = std::fs::metadata(dir.path().join(KEY)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "this user's alone");
        assert_eq!(service(dir.path(), &address).test(), Ok(()));
        assert!(asked.recv().unwrap().contains("Authorization: Bearer sk-2\r\n"));

        let elsewhere = address.replace("127.0.0.1", "localhost");
        assert!(has_key(dir.path(), &address) && !has_key(dir.path(), &elsewhere));
        assert_eq!(service(dir.path(), &elsewhere).test(), Ok(()));
        assert!(!asked.recv().unwrap().contains("sk-2"));

        keep_key(dir.path(), &address, None).unwrap();
        assert!(!has_key(dir.path(), &address) && !dir.path().join(KEY).exists());
    }

    #[test]
    fn what_it_refuses_is_told_by_its_code() {
        let dir = tempfile::tempdir().unwrap();
        let said = [401, 404, 429, 500];
        let (address, _asked) = stand_in(said.map(|s| (s, "{}")).to_vec());
        let service = service(dir.path(), &address);
        let faults = said.map(|_| service.test().unwrap_err());
        assert_eq!(faults, [Fault::Key, Fault::NotFound, Fault::Limit, Fault::Failed]);
        // Nobody listens there any more.
        assert_eq!(service.test(), Err(Fault::NotReached));
    }

    #[test]
    fn a_key_is_one_word() {
        assert_eq!(key(" sk-abc_1 \n"), Some("sk-abc_1"));
        assert_eq!((key(""), key("sk 1"), key("sk\nX: y")), (None, None, None));
    }
}
