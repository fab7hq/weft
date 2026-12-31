//! A message spoken: the microphone while it is open, what was heard so far,
//! and where its words stand in the message field.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;

use weft_core::session::Runs;
use weft_core::voice::{Heard as Words, fault_word, placed};
use weft_core::words::word;
use weft_proto::{Call, VoiceAct};

use super::WeftDesktopApp;
use crate::action::{FootMenu, Menu};
use crate::daemon::{Heard, Then};
use crate::mic::{Got, Mic, No};
use crate::session_view::Speech as Shown;

pub(crate) struct Speech {
    /// What opens the microphone.
    pub open: Box<dyn FnMut() -> Mic + Send>,
    pub now: Option<Speaking>,
    /// Why nothing was heard, while that is shown.
    pub no: Option<No>,
}

impl Default for Speech {
    fn default() -> Self {
        Speech { open: Box::new(Mic::open), now: None, no: None }
    }
}

/// One recording, until the last of its words are in the field.
pub(crate) struct Speaking {
    project: PathBuf,
    pane: u32,
    /// Its number, once the daemon gave it one.
    listening: Option<u64>,
    /// None once all it heard was taken.
    mic: Option<Mic>,
    /// What it heard before the daemon gave it a number.
    held: Vec<u8>,
    /// Whether anything was heard.
    heard: bool,
    /// The person has stopped, and the last words are still to come.
    ending: bool,
    /// The daemon was told that there is no more.
    told: bool,
    /// The draft as it was, and the part of it that the words replace.
    draft: String,
    at: Range<usize>,
    /// The words that may still change, in the field.
    open: Range<usize>,
}

impl Speaking {
    fn is_in(&self, project: &Path, pane: u32) -> bool {
        self.project == project && self.pane == pane
    }

    fn end(&mut self) {
        self.ending = true;
        if let Some(mic) = &mut self.mic {
            mic.close();
        }
    }
}

impl WeftDesktopApp {
    /// The agent in front takes words typed or spoken now. What it asks is
    /// answered first.
    pub(super) fn takes_words(&self) -> bool {
        self.front_agent().is_some_and(|(_, s)| {
            self.front_shows()
                && !self.sub_agent_in_front()
                && matches!(s.runs, Runs::Starting | Runs::Headless)
                && !s.signed_out
                && s.asks.is_empty()
        })
    }

    /// The message field in front is being spoken into: it takes no keys, and
    /// its message does not go.
    pub(crate) fn speaks_here(&self) -> bool {
        let front = self.front();
        let here = |s: &Speaking| front.is_some_and(|(project, pane)| s.is_in(&project, pane));
        self.speech.now.as_ref().is_some_and(here)
    }

    /// The words in the field in front that may still change.
    pub(crate) fn open_words(&self) -> Option<Range<usize>> {
        let open = self.speech.now.as_ref().filter(|_| self.speaks_here())?.open.clone();
        (!open.is_empty()).then_some(open)
    }

    /// What the message field in front shows of speech; nothing where no
    /// language and no service is set up.
    pub(super) fn speech_shown(&self) -> Option<Shown> {
        if let Some(s) = self.speech.now.as_ref().filter(|_| self.speaks_here()) {
            return Some(if s.ending { Shown::Reading } else { Shown::Listening });
        }
        let (project, _) = self.front()?;
        self.client(&project)?.voice.as_ref().filter(|v| v.ready)?;
        Some(if self.speech.now.is_some() { Shown::Busy } else { Shown::Ready })
    }

    /// The setting being typed is a key: it is not shown.
    pub(crate) fn types_a_key(&self) -> bool {
        self.settings.editing.as_ref().is_some_and(|k| k[..] == ["voice", "key"])
    }

    /// Speak the message in front, or stop.
    pub(super) fn speak(&mut self, project: &Path, pane: u32) {
        if let Some(s) = &mut self.speech.now {
            // One said elsewhere has its last words first.
            if s.is_in(project, pane) {
                s.end();
            }
            return;
        }
        if !self.takes_words() {
            return;
        }
        let Some(c) = self.client_mut(project) else { return };
        if let Err(e) = c.tell(Call::Voice(VoiceAct::Listen), Then::Listening) {
            return self.fail(e.to_string());
        }
        let mic = Some((self.speech.open)());
        let field = self.field_of(project, pane);
        let (draft, at) = (field.text().to_string(), field.selection());
        self.speech.no = None;
        self.speech.now = Some(Speaking {
            project: project.to_path_buf(),
            pane,
            listening: None,
            mic,
            held: Vec::new(),
            heard: false,
            ending: false,
            told: false,
            open: at.end..at.end,
            draft,
            at,
        });
        self.settle();
    }

    /// The daemon gave the recording its number, or would not hear it.
    pub(super) fn listens(&mut self, given: Result<u64, String>) {
        let Some(s) = &mut self.speech.now else { return };
        match given {
            Ok(listening) => s.listening = Some(listening),
            Err(code) => {
                self.speech.now = None;
                self.fail(fault_word(&code));
                self.settle();
            }
        }
    }

    /// Hand on what the microphone heard, and take what was read of it.
    /// Whether anything shown changed.
    pub(super) fn hear(&mut self) -> bool {
        let mut said = Vec::new();
        for c in &mut self.store.clients {
            said.extend(c.heard.drain(..).map(|h| (c.root.clone(), h)));
        }
        let mut changed = self.hand_on();
        for (project, heard) in said {
            changed |= self.heard(&project, heard);
        }
        changed
    }

    fn hand_on(&mut self) -> bool {
        let here = self.speaks_here() && self.takes_words();
        let Some(mut s) = self.speech.now.take() else { return false };
        // Its daemon went: the words it read stay, and no more come.
        if !self.client(&s.project).is_some_and(|c| c.is_connected()) {
            self.settle();
            return true;
        }
        let was = s.ending;
        if !here {
            s.end();
        }
        while let Some(mic) = &s.mic {
            match mic.got.try_recv() {
                Ok(Got::Sound(sound)) => {
                    s.heard = true;
                    s.held.extend(sound);
                }
                Ok(Got::No(no)) => {
                    s.mic = None;
                    if s.heard {
                        // It went: what was said before is still read.
                        s.ending = true;
                        self.fail(word("voice.none"));
                        continue;
                    }
                    self.speech.no = Some(no);
                    if here {
                        self.dialogs.menu = Some(Menu::Foot(FootMenu::NoMic));
                    }
                    if let Some(listening) = s.listening {
                        self.voice_of(&s.project, VoiceAct::Drop { listening });
                    }
                    self.settle();
                    return true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => (s.mic, s.ending) = (None, true),
            }
        }
        if let Some(listening) = s.listening {
            if !s.held.is_empty() {
                let sound = std::mem::take(&mut s.held);
                self.voice_of(&s.project, VoiceAct::Sound { listening, sound });
            }
            if s.mic.is_none() && !s.told {
                s.told = true;
                self.voice_of(&s.project, VoiceAct::Stop { listening });
            }
        }
        let changed = s.ending != was;
        self.speech.now = Some(s);
        changed
    }

    /// Speech on its way: nothing waits for its answer.
    fn voice_of(&mut self, project: &Path, act: VoiceAct) {
        if let Some(c) = self.client_mut(project) {
            let _ = c.send(Call::Voice(act));
        }
    }

    /// The words read so far, in the field they are said into.
    fn heard(&mut self, project: &Path, heard: Heard) -> bool {
        let mine = |s: &Speaking| s.project == project && s.listening == Some(heard.listening);
        let Some(mut s) = self.speech.now.take_if(|s| mine(s)) else { return false };
        let words = heard.words.all();
        let (before, after) = (&s.draft[..s.at.start], &s.draft[s.at.end..]);
        // Nothing said leaves the draft as it was.
        let (text, at) = match words.is_empty() {
            true => (s.draft.clone(), s.at.clone()),
            false => placed(before, &words, after),
        };
        let open = if heard.done { 0 } else { open_part(&heard.words, &words) };
        s.open = at.end - open..at.end;
        let field = self.field_of(project, s.pane);
        field.set_text(&text);
        field.select(if words.is_empty() { at } else { at.end..at.end });
        if !heard.done {
            self.speech.now = Some(s);
            return true;
        }
        if let Some(code) = heard.fault {
            self.fail(fault_word(&code));
        }
        // It stopped by itself, once a recording is as long as they get.
        drop(s);
        self.settle();
        true
    }

    /// Words put back before a draft that is being spoken stay before it.
    pub(super) fn put_before_speech(&mut self, project: &Path, pane: u32, words: &str) {
        if let Some(s) = self.speech.now.as_mut().filter(|s| s.is_in(project, pane)) {
            let more = format!("{words}\n");
            s.at = s.at.start + more.len()..s.at.end + more.len();
            s.draft.insert_str(0, &more);
        }
    }
}

/// How many of the bytes of `all` may still change.
fn open_part(heard: &Words, all: &str) -> usize {
    heard.open.trim().len().min(all.len())
}
