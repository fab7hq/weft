//! A harness's own terminal on a session, for the person alone: nothing is
//! typed into it here, and nothing is read from what it shows.

use std::path::Path;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, OnceLock};

use super::left::{MARK, Seen};
use super::session::{stop, watch};
use super::{Event, Start};
use crate::harness::Harness;
use crate::pane::Pane;

/// What a terminal prints, each chunk with its number.
pub(super) type Printed = Receiver<(u64, Vec<u8>)>;

pub struct Terminal {
    pub pane: Pane,
    seen: Arc<Mutex<Seen>>,
    /// When its first turn began.
    first: Arc<OnceLock<i64>>,
}

impl Terminal {
    /// Open `h`'s terminal of `size` (rows, columns) in `start.folder`, its
    /// processes marked and kept as a [`Session`](super::Session)'s are, on
    /// the light sheet when `light`. What it prints comes out of the
    /// receiver, which closes once it is gone; `tell` hears of what runs in
    /// it beside the harness itself.
    pub fn open(
        h: &Harness,
        start: &Start,
        mark: &str,
        kept: &Path,
        size: (u16, u16),
        light: bool,
        tell: impl Fn(Event) + Send + 'static,
    ) -> anyhow::Result<(Terminal, Printed)> {
        let args = words(h, start.resume.as_deref());
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let unset = h.unset_env.iter().map(|name| (name.as_str(), None));
        let set = start.env.iter().map(|(name, value)| (name.as_str(), Some(value.clone())));
        let account = h.env().map(|(name, value)| (name, Some(value)));
        let marked = [(MARK, Some(mark.to_string()))];
        let env: Vec<_> = unset.chain(set).chain(account).chain(marked).collect();
        let folder = start.folder.to_string_lossy();
        let mut pane = Pane::spawn_args(&h.title, &h.program, &args, &folder, &env, size, light)?;
        let seen = Arc::new(Mutex::new(Seen::new(pane.id().unwrap_or(0), mark, kept)));
        let first = Arc::new(OnceLock::new());
        watch(Arc::downgrade(&seen), Some(first.clone()), tell);
        let printed = pane.stream_output();
        Ok((Terminal { pane, seen, first }, printed))
    }

    /// A turn runs in it: what starts from now on may be a command.
    pub fn works(&self) {
        let _ = self.first.set(crate::turns::now_millis());
    }

    /// Stop one thing that runs in it, by the id it was told with.
    pub fn stop(&self, id: &str) {
        stop(&self.seen, id);
    }

    /// End it and everything it started. Back once they are gone: its session
    /// is free then.
    pub fn end(&mut self) {
        self.seen.lock().expect("seen").look();
        self.pane.stop();
        self.seen.lock().expect("seen").end();
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.end();
    }
}

/// The words after the program, for a new session or `resume`.
fn words(h: &Harness, resume: Option<&str>) -> Vec<String> {
    let alone = h.headless.terminal.iter();
    let mut words: Vec<String> = h.args.iter().chain(alone).cloned().collect();
    if let Some(id) = resume {
        words.extend(h.resume.iter().cloned());
        words.push(id.into());
    }
    words
}

#[cfg(test)]
mod tests {
    use weft_core::harness::fixture::file;

    use super::*;

    #[test]
    fn each_harness_opens_the_session_by_its_id_and_holds_it_alone() {
        let words = |id: &str, session| words(&Harness::of(id, &file(id)).unwrap(), session);
        assert_eq!(words("claude-code", Some("s1")), ["--resume", "s1"]);
        assert_eq!(words("codex", Some("s1")), ["--no-daemon", "resume", "s1"]);
        assert_eq!(words("grok", Some("s1")), ["--resume", "s1"]);
        assert_eq!(words("antigravity", Some("s1")), ["--conversation", "s1"]);
        assert_eq!(words("codex", None), ["--no-daemon"]);
    }
}
