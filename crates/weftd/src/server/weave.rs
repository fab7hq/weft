//! Weaves: a lead agent in a pane starts work in other agents' panes through
//! `weft`'s verbs. A lead's verb names its pane and that pane's token, as a
//! hook's signal does, and counts only from the pane Weft started as that
//! weave's lead.

use weft_proto::WeaveVerb;

use super::{Answer, Session};

/// A weave whose lead is running in this project.
pub(super) struct Running {
    /// The lead's pane.
    pub lead: u32,
}

impl Session {
    /// One of `weft`'s weave verbs.
    pub(super) fn weave(
        &mut self,
        pane: Option<u32>,
        token: Option<String>,
        verb: WeaveVerb,
    ) -> Answer {
        let Some((at, weave)) = self.lead_of(pane, token.as_deref()) else {
            return not_a_lead();
        };
        let _ = (at, weave, verb);
        not_a_lead()
    }

    /// The project and the weave whose lead is this pane, with this pane's
    /// token.
    fn lead_of(&self, pane: Option<u32>, token: Option<&str>) -> Option<(usize, usize)> {
        let (pane, token) = (pane?, token.filter(|t| !t.is_empty())?);
        self.projects.iter().enumerate().filter(|(_, p)| !p.closed).find_map(|(at, p)| {
            p.panes.iter().find(|s| s.map.pane == pane && s.token == token)?;
            let weave = p.weaves.iter().position(|w| w.lead == pane)?;
            Some((at, weave))
        })
    }
}

fn not_a_lead() -> Answer {
    Answer::No("not_a_lead", "only a weave's lead, in the pane Weft started it in, may".into())
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use weft_proto::{Call, Line, Lines, PROTOCOL, WeaveVerb};

    use super::super::Session;

    /// A daemon of its own, with one project open in it.
    struct Daemon {
        dir: tempfile::TempDir,
        writer: UnixStream,
        reader: Lines<UnixStream>,
        next: u64,
    }

    impl Daemon {
        fn start() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let weft_dir = dir.path().join("weft");
            let root = dir.path().join("proj");
            std::fs::create_dir_all(&weft_dir).unwrap();
            std::fs::create_dir_all(&root).unwrap();
            let (sock, cfg) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
            std::fs::write(&cfg, "").unwrap();
            let world = crate::outside::Fixed::new()
                .with_release(Err("no release in this world".into()))
                .shared();
            let harnesses = weft_core::harness::fixture::harnesses();
            let (sock_srv, cfg_srv) = (sock.clone(), cfg.clone());
            std::thread::spawn(move || {
                let _ = Session::serve_in(&sock_srv, &cfg_srv, Some(harnesses), world);
            });
            let deadline = Instant::now() + Duration::from_secs(5);
            while !weft_proto::is_live(&sock) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            let stream = UnixStream::connect(&sock).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut d = Daemon {
                dir,
                reader: Lines::new(stream.try_clone().unwrap()),
                writer: stream,
                next: 1,
            };
            d.call(Call::Hello { client: "test".into(), protocol: PROTOCOL }).unwrap();
            let path = root.canonicalize().unwrap().display().to_string();
            d.call(Call::Open { path, rows: 24, cols: 80, raw: false }).unwrap();
            d
        }

        /// A call's answer, or its refusal's code.
        fn call(&mut self, call: Call) -> Result<serde_json::Value, String> {
            let id = self.next;
            self.next += 1;
            weft_proto::send(&mut self.writer, &Line::Call { id, call }.encode()).unwrap();
            loop {
                match self.reader.next() {
                    Ok(Some(Line::Result { id: got, result })) if got == id => return Ok(result),
                    Ok(Some(Line::Error { id: got, code, .. })) if got == id => return Err(code),
                    Ok(Some(_)) => {}
                    other => panic!("no answer to call {id}: {other:?}"),
                }
            }
        }

        /// A pane running a script that keeps its token, and the token.
        fn pane(&mut self) -> (u32, String) {
            let token_file = self.dir.path().join("token");
            let script = self.dir.path().join("agent.sh");
            let body = format!(
                "#!/bin/sh\nprintf '%s' \"$WEFT_PANE_TOKEN\" > '{}'\nexec /bin/cat\n",
                token_file.display()
            );
            std::fs::write(&script, body).unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            let spec = script.display().to_string();
            let started =
                self.call(Call::StartAgent { harness: "claude-code".into(), spec, session: None });
            let pane = started.unwrap()["pane"].as_u64().unwrap() as u32;
            (pane, read_when_written(&token_file))
        }
    }

    impl Drop for Daemon {
        fn drop(&mut self) {
            let _ = weft_proto::send(
                &mut self.writer,
                &Line::Call { id: 0, call: Call::Shutdown }.encode(),
            );
        }
    }

    fn read_when_written(file: &PathBuf) -> String {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Ok(text) = std::fs::read_to_string(file).map(|t| t.trim().to_string())
                && !text.is_empty()
            {
                return text;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{} was never written", file.display());
    }

    fn ask(pane: Option<u32>, token: Option<String>) -> Call {
        let verb = WeaveVerb::Ask { agent: "helper".into(), from: None, text: "reply OK".into() };
        Call::Weave { pane, token, verb }
    }

    #[test]
    fn a_verb_with_no_pane_or_a_wrong_token_is_refused() {
        let mut d = Daemon::start();
        let (pane, token) = d.pane();
        assert_eq!(d.call(ask(None, None)), Err("not_a_lead".into()), "a plain shell");
        let wrong = Some(format!("{token}x"));
        assert_eq!(d.call(ask(Some(pane), wrong)), Err("not_a_lead".into()), "a wrong token");
        assert_eq!(d.call(ask(Some(pane), None)), Err("not_a_lead".into()), "no token");
    }

    #[test]
    fn ask_from_a_pane_that_leads_no_weave_is_refused() {
        let mut d = Daemon::start();
        let (pane, token) = d.pane();
        assert_eq!(d.call(ask(Some(pane), Some(token))), Err("not_a_lead".into()));
    }
}
