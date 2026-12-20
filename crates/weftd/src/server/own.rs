//! Which unit of work an agent works for now, and what it does there: told to
//! the keeper of the units ([`crate::units`]) as it happens. With no terminal
//! the harness's own messages tell each tool call; in a terminal only its
//! hooks do, as each ends.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::json;
use weft_core::own::Unit;
use weft_core::signal::Sent;

use super::headless::new_id;
use super::{Answer, Session};
use crate::agent::Event;
use crate::review::Transcripts;
use crate::turns::now_millis;
use crate::units::{Units, Watch};

/// The unit of each session Weft has seen, and what each agent here is at.
pub(super) struct Own {
    pub watch: Watch,
    /// By harness and its session's id.
    sessions: HashMap<(String, String), String>,
    /// By project and pane.
    at: HashMap<(usize, u32), Works>,
}

#[derive(Default)]
struct Works {
    /// Its session's unit.
    session: String,
    /// The unit its running turn is for, and when a hook last told of it.
    turn: Option<(String, u64)>,
}

/// Who works, and where.
struct Who {
    harness: String,
    session: Option<String>,
    folder: PathBuf,
}

/// A call's id: its harness's is its own only within one session.
fn call(pane: u32, id: &str) -> String {
    format!("{pane}/{id}")
}

fn now() -> u64 {
    now_millis() as u64
}

impl Own {
    pub fn new(config: &Path) -> Self {
        let units = Units::new(config.with_file_name("units"));
        let of = |u: &Unit| {
            let id = u.id.clone();
            u.sessions.clone().into_iter().map(move |s| (s, id.clone()))
        };
        // An item's agents are at work for it a while, each in a session.
        let sessions = units.all().filter(|u| !u.item).flat_map(of).collect();
        Own { watch: Watch::over(units), sessions, at: HashMap::new() }
    }

    /// The harness sessions a session of Weft's has had.
    pub fn sessions_of(&self, id: &str) -> impl Iterator<Item = &(String, String)> {
        self.sessions.iter().filter(move |(_, unit)| *unit == id).map(|(session, _)| session)
    }

    /// The harness a session is of.
    pub fn harness_of(&self, id: &str) -> Option<String> {
        self.sessions_of(id).next().map(|(h, _)| h.clone())
    }

    /// Whether a turn for this unit runs.
    pub fn runs(&self, id: &str) -> bool {
        self.at.values().any(|w| w.turn.as_ref().is_some_and(|(unit, _)| unit == id))
    }
}

impl Session {
    /// Who works in this pane; none for a reader of an Eval, whose session is
    /// no one's work.
    fn who(&self, at: usize, pane: u32) -> Option<Who> {
        let p = &self.projects[at];
        if p.judges(pane) {
            return None;
        }
        if let Some(a) = p.agents.iter().find(|a| a.pane == pane) {
            return Some(a.who()).map(|(harness, session, folder)| Who {
                harness,
                session,
                folder,
            });
        }
        let slot = p.panes.iter().find(|s| s.map.pane == pane)?;
        Some(Who {
            harness: slot.map.harness.clone(),
            session: slot.map.session.as_ref().map(|b| b.session.clone()),
            folder: slot.folder.clone().unwrap_or_else(|| p.root.clone()),
        })
    }

    /// The unit of the session in this pane: the one its harness's session id
    /// is known by, else the one it has had here, whatever its id was.
    fn session_unit(&mut self, at: usize, pane: u32, who: &Who) -> Option<String> {
        let key = who.session.clone().map(|s| (who.harness.clone(), s));
        let here = self.own.at.entry((at, pane)).or_default();
        if let Some(known) = key.as_ref().and_then(|k| self.own.sessions.get(k)) {
            here.session.clone_from(known);
            return Some(known.clone());
        }
        if here.session.is_empty() {
            here.session = new_id()?;
        }
        let unit = here.session.clone();
        if let Some(key) = key {
            self.own.sessions.insert(key.clone(), unit.clone());
            let unit = unit.clone();
            self.own.watch.tell(move |units| units.held(&unit, key));
        }
        Some(unit)
    }

    /// The harness's id of the session here, which a command of its own, such
    /// as `/clear`, may change.
    fn session_is(&mut self, at: usize, pane: u32, session: &str) {
        if self.own.at.contains_key(&(at, pane))
            && let Some(who) = self.who(at, pane)
        {
            self.session_unit(at, pane, &Who { session: Some(session.into()), ..who });
        }
    }

    /// The unit that this pane's turn is for: its team's item while a step of
    /// it is open here, else its session.
    fn turn_begins(&mut self, at: usize, pane: u32) -> Option<String> {
        if let Some((unit, _)) = self.own.at.get(&(at, pane)).and_then(|w| w.turn.as_ref()) {
            return Some(unit.clone());
        }
        let who = self.who(at, pane)?;
        let session = self.session_unit(at, pane, &who)?;
        let project = self.projects[at].root.clone();
        let item = self.item_at(at, pane);
        let unit = item.clone().unwrap_or_else(|| session.clone());
        let begins = item.is_none().then(|| Unit {
            id: session,
            project,
            sessions: who.session.map(|s| (who.harness, s)).into_iter().collect(),
            ..Default::default()
        });
        let (id, now) = (unit.clone(), now());
        self.own.at.entry((at, pane)).or_default().turn = Some((unit.clone(), now));
        self.own.watch.tell(move |units| {
            if let Some(unit) = begins {
                units.begin(unit, &who.folder, now);
            }
            units.turn_began(&id, &who.folder, now);
        });
        Some(unit)
    }

    fn turn_ends(&mut self, at: usize, pane: u32, gone: bool) {
        let here = self.own.at.get_mut(&(at, pane));
        if let Some((unit, _)) = here.and_then(|w| w.turn.take()) {
            let (now, who) = (now(), self.who(at, pane));
            let session = who.map(|w| (w.harness, w.session.unwrap_or_default()));
            self.own.watch.tell(move |units| {
                units.turn_ended(&unit, session.unwrap_or_default(), gone, now);
            });
        }
    }

    /// The unit that what runs here is for: a subagent may go on after the
    /// turn that started it.
    fn at_work_for(&self, at: usize, pane: u32) -> Option<String> {
        let here = self.own.at.get(&(at, pane))?;
        Some(here.turn.as_ref().map_or(&here.session, |(unit, _)| unit).clone())
    }

    /// The person sent an agent with no terminal a message, or it is told one.
    pub(super) fn own_prompted(&mut self, at: usize, pane: u32) {
        self.turn_begins(at, pane);
    }

    /// What an agent with no terminal does.
    pub(super) fn own_did(&mut self, at: usize, pane: u32, event: &Event) {
        let now = now();
        let turn = match event {
            Event::Ended(_) | Event::Gone(_) => {
                return self.turn_ends(at, pane, matches!(event, Event::Gone(_)));
            }
            Event::Session(id) => return self.session_is(at, pane, id),
            Event::Words { child: None, .. } | Event::Tool { child: None, .. } => {
                self.turn_begins(at, pane)
            }
            Event::Tool { .. } | Event::ToolEnded { .. } | Event::Asks(_) => {
                self.at_work_for(at, pane)
            }
            _ => return,
        };
        let Some(turn) = turn else { return };
        match event {
            Event::Tool { id, input, child, .. } => {
                let Some(who) = self.who(at, pane) else { return };
                let unit = child.as_ref().and_then(|_| self.native_item_at(at, pane));
                let (unit, of) = (unit.unwrap_or(turn.clone()), child.as_ref().map(|_| turn));
                let (id, input) = (call(pane, id), input.clone());
                self.own.watch.tell(move |units| {
                    units.call(&unit, &who.folder, &id, &input, of, now);
                });
            }
            Event::ToolEnded { id, .. } => {
                let id = call(pane, id);
                self.own.watch.tell(move |units| units.call_ended(&id, now));
            }
            Event::Asks(_) => self.own.watch.tell(move |units| units.asks(&turn)),
            _ => {}
        }
    }

    /// The person answered what it asked.
    pub(super) fn own_answered(&mut self, at: usize, pane: u32) {
        if let Some(unit) = self.at_work_for(at, pane) {
            let now = now();
            self.own.watch.tell(move |units| units.answered(&unit, now));
        }
    }

    /// A hook of the harness in a terminal: since the one before, one of its
    /// tools may have run.
    pub(super) fn own_signalled(&mut self, at: usize, pane: u32, sent: &Sent) {
        if self.who(at, pane).is_none_or(|w| w.harness != sent.harness) {
            return;
        }
        let own = sent.child.is_none();
        if own {
            self.session_is(at, pane, &sent.session);
        }
        match sent.state.as_deref() {
            Some("turn_ended" | "ended" | "ready") if own => return self.turn_ends(at, pane, true),
            Some("working" | "waiting") if own => {}
            // A hook that says nothing of the turn: only one that runs.
            _ if self.own.at.get(&(at, pane)).is_none_or(|w| w.turn.is_none()) => return,
            _ => {}
        }
        let before = self.own.at.get(&(at, pane)).and_then(|w| w.turn.as_ref()).map(|t| t.1);
        let (Some(turn), Some(who)) = (self.turn_begins(at, pane), self.who(at, pane)) else {
            return;
        };
        let Some(from) = before else { return };
        let now = now();
        if let Some((_, told)) = self.own.at.get_mut(&(at, pane)).and_then(|w| w.turn.as_mut()) {
            *told = now;
        }
        let unit = (!own).then(|| self.native_item_at(at, pane)).flatten().unwrap_or(turn);
        self.own.watch.tell(move |units| units.stretch(&unit, &who.folder, from, now));
    }

    /// Where each harness's transcripts are.
    pub(super) fn transcripts(&self, at: usize) -> Transcripts {
        use crate::harness::OnThisMachine;
        let of = |h: &weft_core::harness::Harness| {
            Some((h.name.clone(), (h.conversation.clone()?, h.config_home())))
        };
        Transcripts(self.projects[at].harnesses.iter().filter_map(of).collect())
    }

    /// `read review`: what an Eval of the session in this pane would read if
    /// it was opened now, and how its last one stands. Off the run loop.
    pub(super) fn reviewed(
        &mut self,
        (client, call_id): (u64, u64),
        at: usize,
        pane: Option<u32>,
    ) -> Answer {
        let Some(here) = pane.and_then(|pane| self.own.at.get(&(at, pane))) else {
            return Answer::Ok(json!({"unit": null, "works": false, "review": null}));
        };
        let (id, works) = (here.session.clone(), here.turn.is_some());
        let (root, transcripts) = (self.projects[at].root.clone(), self.transcripts(at));
        let (watch, tx) = (self.own.watch.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let unit = id.clone();
            let read = watch.ask(move |units| {
                (units.works(&unit), crate::review::session(units, &unit, &transcripts))
            });
            let (child, unit) = read.unwrap_or_default();
            let review = unit.map(|unit| crate::ringframe::review_status(&root, &unit));
            let answer = match review.transpose() {
                Ok(review) => {
                    Answer::Ok(json!({"unit": id, "works": works || child, "review": review}))
                }
                Err(e) => super::ringframe_error(e),
            };
            let _ = tx.send(super::Wake::Answer { client, call_id, answer });
        });
        Answer::Later
    }

    /// An item of a team's begins, its agents working from `folder`.
    pub(super) fn own_item(&mut self, at: usize, id: &str, folder: PathBuf) {
        let id = id.to_string();
        let project = self.projects[at].root.clone();
        let (unit, now) = (Unit { id, item: true, project, ..Default::default() }, now());
        self.own.watch.tell(move |units| units.begin(unit, &folder, now));
    }
}
