//! An app's own login, in a terminal in the window that asked for it.

use weft_proto::{Event as Out, Line, SIGN_IN};

use super::{Answer, Session, Viewer, Wake};
use crate::agent;
use crate::pane::Pane;

/// The apps' own logins, one at a time.
#[derive(Default)]
pub(super) struct SignIns {
    /// The one that runs.
    pub now: Option<SignIn>,
    /// How many have run.
    pub ran: u64,
}

/// The one login that runs, and the call answered at its end.
pub(super) struct SignIn {
    harness: String,
    pane: Pane,
    run: u64,
    client: u64,
    call_id: u64,
}

pub(super) enum Did {
    Printed(u64, Vec<u8>),
    Left,
}

impl Session {
    /// Open it, on the light sheet when `light`; the call is answered once
    /// the login is over.
    pub(super) fn sign_in(
        &mut self,
        client: u64,
        call_id: u64,
        harness: &str,
        light: bool,
    ) -> Answer {
        if self.clients.named(client, "weft-remote") {
            return Answer::No("not_here", "sign in on the machine itself".into());
        }
        let harnesses = match self.project_of(client) {
            Some(at) => self.projects[at].known.harnesses.clone(),
            None => self.harness_files(),
        };
        let Some(h) = harnesses.find(harness) else {
            return Answer::No(
                "unknown_harness",
                format!("Weft has no harness file for {harness}"),
            );
        };
        let size = self.clients.sizes.get(&client).copied().unwrap_or((24, 80));
        let (pane, printed) = match agent::sign_in(h, size, light) {
            Ok(opened) => opened,
            Err(e) => return Answer::No("sign_in", e.to_string()),
        };
        self.end_sign_in();
        self.sign_ins.ran += 1;
        let (run, tx) = (self.sign_ins.ran, self.tx.clone());
        std::thread::spawn(move || {
            let tell = |did| tx.send(Wake::SignIn { run, did }).is_ok();
            if printed.into_iter().all(|(seq, bytes)| tell(Did::Printed(seq, bytes))) {
                tell(Did::Left);
            }
        });
        self.sign_ins.now = Some(SignIn { harness: harness.into(), pane, run, client, call_id });
        Answer::Later
    }

    pub(super) fn sign_in_did(&mut self, run: u64, did: Did) {
        let Some(s) = self.sign_ins.now.as_ref().filter(|s| s.run == run) else { return };
        match did {
            Did::Printed(seq, bytes) => {
                let said = Out::Output { pane: SIGN_IN, seq, bytes };
                self.clients.send_to(s.client, &Line::Event(said));
            }
            Did::Left => self.end_sign_in(),
        }
    }

    /// Its terminal goes, and the app is asked again whether it is signed in.
    pub(super) fn end_sign_in(&mut self) {
        let Some(mut s) = self.sign_ins.now.take() else { return };
        std::thread::spawn(move || s.pane.stop());
        let _ = self.tx.send(Wake::Answer {
            client: s.client,
            call_id: s.call_id,
            answer: Answer::nothing(),
        });
        let to = self.project_of(s.client).map_or(Viewer::Client(s.client), Viewer::Project);
        self.setup(to, ("look", "", ""), None);
        self.signed_in_again(&s.harness);
        self.ask_models(true);
    }

    /// The person left: the login has nobody to go through it.
    pub(super) fn sign_in_left(&mut self, client: u64) {
        if self.sign_ins.now.as_ref().is_some_and(|s| s.client == client) {
            self.end_sign_in();
        }
    }

    pub(super) fn type_in_sign_in(&mut self, client: u64, bytes: &[u8]) {
        if let Some(s) = self.sign_ins.now.as_mut().filter(|s| s.client == client) {
            let _ = s.pane.send(bytes);
        }
    }

    pub(super) fn resize_sign_in(&mut self, client: u64, (rows, cols): (u16, u16)) {
        if let Some(s) = self.sign_ins.now.as_mut().filter(|s| s.client == client) {
            let _ = s.pane.resize(rows, cols);
        }
    }
}
