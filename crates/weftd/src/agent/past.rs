//! What was said and done in a session, told by its harness once more: by the
//! process that holds the session, or by one started for it when none does.
//! No model is called, and a turn that runs goes on.

use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::session::{Out, send};
use super::{Event, Protocol, Session, Start};
use crate::harness::Harness;
use crate::trust;

/// How long a harness has to start and take the session up.
const STARTS: Duration = Duration::from_secs(60);
/// How long one that runs has to tell it.
const TELLS: Duration = Duration::from_secs(20);

/// A running session's past.
#[derive(Clone)]
pub struct Past {
    protocol: Arc<Mutex<Box<dyn Protocol>>>,
    out: Out,
}

impl Past {
    pub(super) fn new(protocol: Arc<Mutex<Box<dyn Protocol>>>, out: Out) -> Self {
        Past { protocol, out }
    }

    /// Every message of it, oldest first. It waits.
    pub fn read(&self) -> Option<Vec<Value>> {
        let (to, told) = channel();
        let asks = self.protocol.lock().expect("protocol").past(to);
        send(&self.out, asks);
        told.recv_timeout(TELLS).ok()
    }
}

/// The past of a session that no process of Weft's holds. None where another
/// program does, and where its harness would first ask for trust in the
/// folder: it starts there as a session does, without the servers that the
/// person has not answered about.
pub fn past(
    h: &Harness,
    session: &str,
    folder: &Path,
    mark: &str,
    kept: &Path,
) -> Option<Vec<Value>> {
    if trust::asks(h, folder) {
        return None;
    }
    let unanswered = trust::servers(h, folder);
    let start = Start {
        folder: folder.into(),
        resume: Some(session.into()),
        env: Vec::new(),
        words: h.servers.iter().flat_map(|s| s.without(&unanswered)).collect(),
        only_lists: false,
    };
    let (session, events) = Session::start(h, start, mark, kept).ok()?;
    let _waited = crate::process::waits_for(session.leader());
    opened(&events).then(|| session.past().read())?
}

fn opened(events: &Receiver<Event>) -> bool {
    let until = Instant::now() + STARTS;
    loop {
        match events.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(Event::Ready) => return true,
            Err(_) | Ok(Event::Refused(_) | Event::SignedOut | Event::Gone(_)) => return false,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A stand-in that takes a session up and, asked to load it, says two
    /// messages of its past around one of a turn that runs.
    const APP: &str = r#"
says() { echo '{"method":"session/update","params":{"sessionId":"'$1'",'$2'"update":{"sessionUpdate":"agent_message_chunk","content":{"text":"'$3'"}}}}'; }
past='"_meta":{"isReplay":true},'
echo "$@" > started
read -r _; echo '{"id":1,"result":{"agentCapabilities":{"sessionCapabilities":{"resume":{}}}}}'
read -r _
[ -e held ] && echo '{"id":2,"error":{"code":-32600,"message":"open elsewhere"}}' || echo '{"id":2,"result":{}}'
for id in 3 4; do
  read -r _ || exit
  says 5e551011 "$past" one; says 5e551011 "" live; says c41d "$past" child; says 5e551011 "$past" two
  echo '{"id":'$id',"result":{}}'
done
read -r _"#;

    fn app(dir: &Path) -> Harness {
        std::fs::write(dir.join("agent.sh"), APP).unwrap();
        let mut table = weft_core::harness::fixture::file("grok");
        table["program"] = json!("/bin/sh");
        table["args"] = json!([dir.join("agent.sh")]);
        table["headless"]["command"] = json!([]);
        Harness::of("app", &table).unwrap()
    }

    #[test]
    fn a_sessions_past_is_told_by_who_holds_it_or_by_one_started_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let (h, kept) = (app(dir.path()), dir.path().join("agents"));
        let texts = |said: Option<Vec<Value>>| -> Option<Vec<String>> {
            let text =
                |m: &Value| m["params"]["update"]["content"]["text"].as_str().map(Into::into);
            said?.iter().map(text).collect()
        };
        let own = Some(vec!["one".to_string(), "two".to_string()]);
        // SAFETY: nextest runs each test in a process of its own.
        unsafe { std::env::set_var(h.config_env.as_ref().unwrap(), dir.path()) };
        assert_eq!(past(&h, "5e551011", dir.path(), "untrusted", &kept), None);
        assert!(!dir.path().join("started").exists(), "nothing runs in a folder not trusted");
        let folder = dir.path().canonicalize().unwrap();
        let yes = format!("[folders.\"{}\"]\ntrusted = true\n", folder.display());
        std::fs::write(dir.path().join("trusted_folders.toml"), yes).unwrap();
        assert_eq!(texts(past(&h, "5e551011", dir.path(), "closed", &kept)), own);

        let start = Start {
            folder: dir.path().into(),
            resume: Some("5e551011".into()),
            env: Vec::new(),
            words: Vec::new(),
            only_lists: false,
        };
        let (session, events) = Session::start(&h, start, "runs", &kept).unwrap();
        assert!(opened(&events));
        assert_eq!(texts(session.past().read()), own);
        assert_eq!(texts(session.past().read()), own, "and again");
        let live = Event::Words { text: "live".into(), child: None };
        assert_eq!(events.try_iter().collect::<Vec<_>>(), [live.clone(), live]);

        std::fs::write(dir.path().join("held"), "").unwrap();
        assert_eq!(past(&h, "5e551011", dir.path(), "held", &kept), None);
    }
}
