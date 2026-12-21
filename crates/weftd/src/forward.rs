//! weftd hands RingFrame each prompt a harness received: per project, one
//! call at a time in the order the hooks fired, so its record keeps their
//! order. In memory only: a forwarded prompt is in weftd between its signal
//! and its call, and nowhere after. A failed call is logged, without its
//! prompt, and dropped; it is never retried.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};

use weft_core::signal::Sent;

/// One queue per project, each drained by its own thread.
#[derive(Default)]
pub struct Forwarders {
    queues: HashMap<PathBuf, Sender<Sent>>,
}

impl Forwarders {
    /// Queue a signal that holds a prompt.
    pub fn send(&mut self, root: &Path, sent: Sent) {
        if sent.received().is_none() {
            return;
        }
        let tx = self.queues.entry(root.to_path_buf()).or_insert_with(|| {
            let (tx, rx) = channel::<Sent>();
            let root = root.to_path_buf();
            std::thread::spawn(move || {
                for sent in rx {
                    drain(&root, &sent);
                }
            });
            tx
        });
        let _ = tx.send(sent);
    }
}

/// One received prompt; nothing without a record here.
fn drain(root: &Path, sent: &Sent) {
    if !root.join(".fab7").join("rf").is_dir() {
        return;
    }
    let Some(prompt) = sent.received() else { return };
    let observed = crate::ringframe::observe(root, (&sent.harness, &sent.session), prompt);
    if let Err(crate::ringframe::Error::Refused { code, .. }) = observed {
        eprintln!("weft: ringframe did not keep a prompt: refused {code}");
    }
}
