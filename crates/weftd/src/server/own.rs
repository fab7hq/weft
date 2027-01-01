//! Which unit of work an agent works for now, and what it does there: told to
//! the keeper of the units ([`crate::units`]) as it happens. With no terminal
//! the harness's own messages tell each tool call; in a terminal only its
//! hooks do, as each ends.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use weft_core::conversation::{Conversation, Item};
use weft_core::own::{Unit, Words};
use weft_core::session::Woken;
use weft_core::signal::Sent;
use weft_core::spoken::Spoken;
use weft_core::steps::Said;

use super::agents::Reading;
use super::headless::new_id;
use super::{Answer, Session, Wake};
use crate::agent::{Event, Past};
use crate::harness::{Harness, OnThisMachine};
use crate::review::Transcripts;
use crate::turns::now_millis;
use crate::units::{Units, Watch};

/// Whether its transcript has the agent's thinking among its words, which only
/// its messages tell apart.
fn mixes(h: &Harness) -> bool {
    h.headless.replay.as_ref().is_some_and(|r| r.read.thinking.is_some())
}

/// The unit of each session Weft has seen, and what each agent here is at.
pub(super) struct Own {
    pub watch: Watch,
    /// By harness and its session's id.
    sessions: HashMap<(String, String), String>,
    /// The harness that leads each item of a team's.
    items: HashMap<String, String>,
    /// By project and pane.
    at: HashMap<(usize, u32), Works>,
    /// The messages that went with a step, by the session they went to.
    stepped: HashMap<(String, String), Vec<Said>>,
    /// What began each turn that nobody prompted, by its session.
    woken: HashMap<(String, String), Vec<Woken>>,
    /// What the agents of the sessions that ran or were read here replied and
    /// thought, where their transcripts do not tell those apart.
    spoken: HashMap<(String, String), Spoken>,
    /// Those whose harness did not say more, until they are read anew.
    untold: HashSet<(String, String)>,
}

#[derive(Default)]
struct Works {
    /// Its session's unit.
    session: String,
    /// The unit its running turn is for, and when a hook last told of it.
    turn: Option<(String, u64)>,
    /// What Weft wrote to it, until the turn that it begins.
    told: Vec<String>,
    /// What went with a step, until its session's id is known.
    stepped: Vec<Said>,
}

/// What is said of a team's item, and by whom.
pub(super) struct Says<'a> {
    pub by: &'static str,
    pub text: &'a str,
    /// The item has to satisfy it.
    pub asked: bool,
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
    pub(super) fn new(config: &Path) -> Self {
        let units = Units::new(config.with_file_name("units"));
        let of = |u: &Unit| {
            let id = u.id.clone();
            u.sessions.clone().into_iter().map(move |s| (s, id.clone()))
        };
        // An item's agents are at work for it a while, each in a session.
        let sessions = units.all().filter(|u| !u.item).flat_map(of).collect();
        let led = |u: &Unit| Some((u.id.clone(), u.harness.clone()?));
        let items = units.all().filter(|u| u.item).filter_map(led).collect();
        let mut stepped = HashMap::<_, Vec<Said>>::new();
        for unit in units.all().filter(|u| !u.said.is_empty()) {
            for session in &unit.sessions {
                stepped.entry(session.clone()).or_default().extend(unit.said.iter().cloned());
            }
        }
        let mut woken = HashMap::<_, Vec<Woken>>::new();
        for unit in units.all().filter(|u| !u.woken.is_empty()) {
            for session in &unit.sessions {
                woken.entry(session.clone()).or_default().extend(unit.woken.iter().cloned());
            }
        }
        Own {
            watch: Watch::over(units),
            sessions,
            items,
            at: HashMap::new(),
            stepped,
            woken,
            spoken: HashMap::new(),
            untold: HashSet::new(),
        }
    }

    /// The harness sessions a session of Weft's has had.
    pub(super) fn sessions_of(&self, id: &str) -> impl Iterator<Item = &(String, String)> {
        self.sessions.iter().filter(move |(_, unit)| *unit == id).map(|(session, _)| session)
    }

    /// The messages that went to a session with a step.
    pub(super) fn stepped(&self, session: &(String, String)) -> &[Said] {
        self.stepped.get(session).map(Vec::as_slice).unwrap_or_default()
    }

    /// What began each turn of a session that nobody prompted: the last ones.
    pub(super) fn woken(&self, harness: &str, session: Option<&str>) -> Vec<Woken> {
        const MOST: usize = 100;
        let of = session.and_then(|s| self.woken.get(&(harness.into(), s.into())));
        let all = of.map(Vec::as_slice).unwrap_or_default();
        all[all.len().saturating_sub(MOST)..].to_vec()
    }

    /// The harness of a session, or of an item's lead.
    pub(super) fn harness_of(&self, id: &str) -> Option<String> {
        self.items.get(id).or(self.sessions_of(id).next().map(|(h, _)| h)).cloned()
    }

    /// Whether this unit is a team's item.
    pub(super) fn is_item(&self, id: &str) -> bool {
        self.items.contains_key(id)
    }

    /// Whether a turn for this unit runs.
    pub(super) fn runs(&self, id: &str) -> bool {
        self.at.values().any(|w| w.turn.as_ref().is_some_and(|(unit, _)| unit == id))
    }
}

/// Reads what was said and done in the sessions of a unit of work, off the
/// run loop.
pub(super) struct Reads {
    /// The project whose units it reads, and no other's.
    project: PathBuf,
    harnesses: weft_core::harness::Harnesses,
    accounts: crate::accounts::Kept,
    /// The pasts of the sessions that run here, by harness and session.
    running: Vec<((String, String), Past)>,
    /// Where the processes of its agents are kept.
    agents: PathBuf,
}

impl Reads {
    /// The transcripts of the harnesses whose own files say all of a session,
    /// and nothing asked of any.
    pub(super) fn files(&self) -> Transcripts {
        let of = |h: &Harness| Some((h.name.clone(), (h.conversation.clone()?, h.config_home())));
        let all = self.harnesses.iter().filter(|h| h.headless.replay.is_none());
        let kept = all.filter_map(of).collect();
        Transcripts { kept, homes: self.accounts.homes(), ..Default::default() }
    }

    /// Those, and the past of each session of `unit` that its harness tells
    /// itself. It waits.
    pub(super) fn transcripts(&self, watch: &Watch, unit: &str) -> Transcripts {
        let (id, project) = (unit.to_string(), self.project.clone());
        let sessions = watch.ask(move |units| {
            let ours = units.get(&id).is_some_and(|u| u.project == project);
            if ours { crate::review::sessions(units, &id) } else { Vec::new() }
        });
        let mut out = self.files();
        for (of, folder) in sessions.unwrap_or_default() {
            if let Some(items) = self.told(&of, &folder) {
                out.told.insert(of, items);
            }
        }
        out
    }

    fn told(&self, of: &(String, String), folder: &Path) -> Option<Vec<Item>> {
        self.said(of, folder).map(|(read, said)| read.read_entries(&said))
    }

    /// The messages of a session's past, and how they read. It waits.
    fn said(&self, of: &(String, String), folder: &Path) -> Option<(&Conversation, Vec<Value>)> {
        let (harness, session) = of;
        let h = self.harnesses.find(harness)?;
        let read = &h.headless.replay.as_ref()?.read;
        let running = self.running.iter().find(|(is, _)| is == of);
        let said = match running {
            Some((_, past)) => past.read(),
            None => {
                let mark = format!("past-{session}-{}", std::process::id());
                let h = self.accounts.session(h, session);
                crate::agent::past(&h, session, folder, &mark, &self.agents)
            }
        };
        Some((read, said?))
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
        let (harness, session, folder) = p.roster.agents.iter().find(|a| a.pane == pane)?.who();
        Some(Who { harness, session, folder })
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
            let key = (who.harness.clone(), session.to_string());
            self.session_unit(at, pane, &Who { session: Some(session.into()), ..who });
            let here = self.own.at.entry((at, pane)).or_default();
            let stepped = std::mem::take(&mut here.stepped);
            if !stepped.is_empty() {
                self.own.stepped.entry(key).or_default().extend(stepped);
            }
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
        let here = self.own.at.entry((at, pane)).or_default();
        here.turn = Some((unit.clone(), now));
        let told = std::mem::take(&mut here.told);
        self.own.watch.tell(move |units| {
            if let Some(unit) = begins {
                units.begin(unit, &who.folder, now);
            }
            told.iter().for_each(|text| units.told(&id, text));
            units.turn_began(&id, &who.folder, now);
        });
        Some(unit)
    }

    /// Its process is gone: so are its turn and what a subagent of it did.
    pub(super) fn own_gone(&mut self, at: usize, pane: u32) {
        self.turn_ends(at, pane, true);
    }

    fn turn_ends(&mut self, at: usize, pane: u32, gone: bool) {
        // A subagent goes on after the turn that started it.
        let left = gone.then(|| self.at_work_for(at, pane)).flatten();
        let here = self.own.at.get_mut(&(at, pane));
        if let Some(unit) = here.and_then(|w| w.turn.take()).map(|(unit, _)| unit).or(left) {
            let (now, who) = (now(), self.who(at, pane));
            let session = who.map(|w| (w.harness, w.session.unwrap_or_default()));
            self.own.watch.tell(move |units| {
                units.turn_ended(&unit, session.unwrap_or_default(), gone, now);
            });
            self.count_for_eval(at, pane);
        }
    }

    /// The unit of the session here, once it has done something.
    pub(super) fn unit_here(&self, at: usize, pane: u32) -> Option<String> {
        let who = self.who(at, pane)?;
        let known = who.session.and_then(|s| self.own.sessions.get(&(who.harness, s)));
        let here = || self.own.at.get(&(at, pane)).map(|w| &w.session);
        known.or_else(here).filter(|unit| !unit.is_empty()).cloned()
    }

    /// The unit that what runs here is for: a subagent may go on after the
    /// turn that started it.
    fn at_work_for(&self, at: usize, pane: u32) -> Option<String> {
        let here = self.own.at.get(&(at, pane))?;
        Some(here.turn.as_ref().map_or(&here.session, |(unit, _)| unit).clone())
    }

    /// Weft itself writes to the agent in this pane: no words of the person's.
    pub(super) fn own_told(&mut self, at: usize, pane: u32, text: &str) {
        let here = self.own.at.entry((at, pane)).or_default();
        let text = text.to_string();
        match here.turn.clone() {
            Some((unit, _)) => self.own.watch.tell(move |units| units.told(&unit, &text)),
            None => here.told.push(text),
        }
    }

    /// The person sent an agent with no terminal a message, or it is told one.
    pub(super) fn own_prompted(&mut self, at: usize, pane: u32) {
        self.turn_begins(at, pane);
    }

    /// What was just sent there, where its app's own record does not tell all
    /// of it: it went with a step or with files, or another one with the same
    /// words did.
    pub(super) fn own_stepped(&mut self, at: usize, pane: u32, said: Said) {
        let Some(who) = self.who(at, pane) else { return };
        let here = self.own.at.entry((at, pane)).or_default();
        let kept = match who.session {
            Some(id) => self.own.stepped.entry((who.harness, id)).or_default(),
            None => &mut here.stepped,
        };
        let whole = said.sent.is_none() && said.files.is_empty();
        if whole && !kept.iter().any(|k| k.words == said.words) {
            return;
        }
        kept.push(said.clone());
        if let Some((unit, _)) = here.turn.clone() {
            self.own.watch.tell(move |units| units.stepped(&unit, said));
        }
    }

    /// The agent began a turn that nobody prompted.
    pub(super) fn own_went_on(&mut self, at: usize, pane: u32, by: Vec<Woken>) {
        let Some(who) = self.who(at, pane) else { return };
        let Some(id) = who.session.clone() else { return };
        let Some(unit) = self.session_unit(at, pane, &who) else { return };
        self.own.woken.entry((who.harness, id)).or_default().extend(by.iter().cloned());
        self.own.watch.tell(move |units| units.woken(&unit, by));
        self.tell_woken(at, pane);
    }

    /// What an agent with no terminal does.
    pub(super) fn own_did(&mut self, at: usize, pane: u32, event: &Event) {
        self.own_spoke(at, pane, event);
        if *event == Event::Ready
            && let Some((harness, Some(session), _)) =
                self.projects[at].roster.agents.iter().find(|a| a.pane == pane).map(|a| a.who())
        {
            self.own.untold.remove(&(harness, session));
        }
        let now = now();
        let turn = match event {
            Event::Ended(_) | Event::Gone(_) => {
                return self.turn_ends(at, pane, matches!(event, Event::Gone(_)));
            }
            Event::Session(id) => return self.session_is(at, pane, id),
            Event::Words { child: None, .. }
            | Event::Tool { child: None, .. }
            | Event::Thinking { child: None, .. } => self.turn_begins(at, pane),
            Event::Tool { .. } | Event::ToolEnded { .. } | Event::Asks(_) => {
                self.at_work_for(at, pane)
            }
            _ => return,
        };
        let Some(turn) = turn else { return };
        match event {
            Event::Tool { id, input, child, since, .. } => {
                let Some(who) = self.who(at, pane) else { return };
                let unit = child.as_ref().and_then(|_| self.native_item_at(at, pane));
                let (unit, of) = (unit.unwrap_or(turn.clone()), child.as_ref().map(|_| turn));
                let (id, input, from) = (call(pane, id), input.clone(), since.unwrap_or(now));
                self.own.watch.tell(move |units| {
                    units.call(&unit, &who.folder, &id, &input, of, from);
                });
            }
            Event::ToolEnded { id, .. } => {
                let id = call(pane, id);
                self.own.watch.tell(move |units| units.call_ended(&id, now));
                // A subagent's, after the turn it was started in.
                if self.own.at.get(&(at, pane)).is_some_and(|w| w.turn.is_none()) {
                    self.count_for_eval(at, pane);
                }
            }
            Event::Asks(_) => self.own.watch.tell(move |units| units.asks(&turn)),
            _ => {}
        }
    }

    /// Keeps its words and its thinking apart, where its transcript does not.
    fn own_spoke(&mut self, at: usize, pane: u32, event: &Event) {
        if !matches!(
            event,
            Event::Words { child: None, .. }
                | Event::Thinking { child: None, .. }
                | Event::Tool { child: None, .. }
                | Event::Ended(_)
        ) {
            return;
        }
        let p = &self.projects[at];
        let Some(a) = p.roster.agents.iter().find(|a| a.pane == pane) else { return };
        let (harness, Some(session), _) = a.who() else { return };
        if !p.known.harnesses.find(&harness).is_some_and(mixes) {
            return;
        }
        let spoken = self.own.spoken.entry((harness, session)).or_default();
        match event {
            Event::Words { text, .. } => spoken.said(text),
            Event::Thinking { text, .. } => spoken.thought(text),
            _ => spoken.whole(),
        }
    }

    /// Takes the thinking out of what was read of a session's transcript, and
    /// says whether its harness is to be asked which words those are.
    pub(super) fn plain(&self, h: &Harness, session: &str, items: &mut Vec<Item>) -> bool {
        if !mixes(h) {
            return false;
        }
        let of = (h.name.clone(), session.to_string());
        let known = match self.own.spoken.get(&of) {
            Some(spoken) => spoken.tells(items),
            None => Spoken::default().tells(items),
        };
        !known && !self.own.untold.contains(&of)
    }

    /// Asks a session's harness for its past, off the run loop: it answers
    /// `to` once the session's words and thinking are known apart.
    pub(super) fn ask_spoken(&self, at: usize, of: (String, String), to: Reading) {
        let (reads, tx) = (self.reads(at), self.tx.clone());
        std::thread::spawn(move || {
            let mut spoken = Spoken::default();
            let told = reads.said(&of, &reads.project).map(|(read, said)| {
                read.spoken(&said, &mut spoken);
                spoken
            });
            let _ = tx.send(Wake::Spoken { project: at, of, told, to });
        });
    }

    pub(super) fn spoken_told(&mut self, of: (String, String), told: Option<Spoken>) {
        self.own.untold.insert(of.clone());
        if let Some(told) = told {
            self.own.spoken.entry(of).or_default().with(told);
        }
    }

    /// Read from its newest page again: what its harness did not tell may be
    /// asked for once more.
    pub(super) fn read_anew(&mut self, of: &(String, String)) {
        self.own.untold.remove(of);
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

    /// What reads this project's units of work.
    pub(super) fn reads(&self, at: usize) -> Reads {
        let p = &self.projects[at];
        Reads {
            project: p.root.clone(),
            harnesses: p.known.harnesses.clone(),
            accounts: self.accounts.clone(),
            running: p.roster.agents.iter().filter_map(|a| a.past()).collect(),
            agents: Self::agents_kept(&self.config),
        }
    }

    /// `read review`: what an Eval of the session in this pane, or of `unit`,
    /// would read if it was opened now, and how its last one stands. Off the
    /// run loop.
    pub(super) fn reviewed(
        &mut self,
        (client, call_id): (u64, u64),
        at: usize,
        pane: Option<u32>,
        unit: &str,
    ) -> Answer {
        let named = unit.split_once(':').map(|(_, id)| id.to_string());
        let Some(id) = named.or_else(|| self.unit_here(at, pane?)) else {
            return Answer::Ok(json!({"unit": null, "works": false, "review": null}));
        };
        let works = self.own.runs(&id);
        let agent = self.own.harness_of(&id);
        let (root, reads) = (self.projects[at].root.clone(), self.reads(at));
        let (watch, tx) = (self.own.watch.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let (unit, project) = (id.clone(), root.clone());
            let transcripts = reads.transcripts(&watch, &id);
            let read = watch.ask(move |units| {
                if units.get(&unit).is_none_or(|u| u.project != project) {
                    return Default::default();
                }
                (units.works(&unit), crate::review::of(units, &unit, &transcripts))
            });
            let (child, unit) = read.unwrap_or_default();
            let review = unit.map(|unit| crate::ringframe::review_status(&root, &unit));
            let answer = match review.transpose() {
                Ok(mut review) => {
                    if let Some(review) = &mut review {
                        let skip = crate::ringframe::skippable(&root, review);
                        review["skip"] = json!(skip);
                        // Said before the answer, so a line taken from it is known.
                        let lines = skip.into_iter().filter_map(|f| f.fix).collect();
                        let _ = tx.send(super::Wake::SkipOffered { project: at, lines });
                    }
                    Answer::Ok(json!({
                        "unit": id, "agent": agent, "works": works || child, "review": review,
                    }))
                }
                Err(e) => super::ringframe_error(e),
            };
            let _ = tx.send(super::Wake::Answer { client, call_id, answer });
        });
        Answer::Later
    }

    /// Write a line that skips files into its file. One the last Eval looked
    /// at did not offer is refused, and nothing is written.
    pub(super) fn add_skip_line(&self, at: usize, fix: &weft_core::skip::Fix) -> Answer {
        let p = &self.projects[at];
        if !p.evals.skip_offered.contains(fix) {
            let said = format!("Weft did not propose {} in {}", fix.line, fix.file);
            return Answer::No("not_proposed", said);
        }
        match crate::ringframe::add_skip_line(&p.root, fix) {
            Err(crate::ringframe::Error::Refused { message, .. }) => Answer::No("refused", message),
            Ok(()) => Answer::Ok(json!({})),
        }
    }

    /// A step of a team's item, which begins with its first: what it is for
    /// is the team's `need`, and its agents work from `folder`. `led` is the
    /// lead's pane and when it asked for the step.
    pub(super) fn own_step(
        &mut self,
        at: usize,
        id: &str,
        (folder, harness, need): (PathBuf, String, String),
        (led, says): (Option<(u32, i64)>, Says),
    ) {
        let now = now();
        let id = id.to_string();
        self.own.items.entry(id.clone()).or_insert(harness.clone());
        let words = |by: &str, text: &str, asked: bool| Words {
            at: now,
            by: by.into(),
            text: text.trim().into(),
            asked,
        };
        let need = Some(words("team", &need, true)).filter(|w| !w.text.is_empty());
        let unit = Unit {
            id: id.clone(),
            item: true,
            project: self.projects[at].root.clone(),
            words: need.into_iter().collect(),
            harness: Some(harness),
            ..Default::default()
        };
        let led = led.and_then(|(pane, asked)| {
            let session = &self.own.at.get(&(at, pane))?.session;
            (!session.is_empty()).then(|| (session.clone(), asked as u64))
        });
        let said = words(says.by, says.text, says.asked);
        self.own.watch.tell(move |units| {
            units.begin(unit, &folder, now);
            units.step(&id, led);
            units.said(&id, said);
        });
    }

    /// Words about a team's item that no transcript of its sessions holds.
    pub(super) fn own_said(&mut self, item: &str, says: Says) {
        let (at, by, asked) = (now(), says.by.to_string(), says.asked);
        let (item, text) = (item.to_string(), says.text.trim().to_string());
        self.own.watch.tell(move |units| units.said(&item, Words { at, by, text, asked }));
    }

    /// What woke a team's lead: kept with the lead's session, for the items
    /// that it starts of it.
    pub(super) fn own_woken(&mut self, at: usize, lead: u32, says: Says) {
        let session = self.own.at.get(&(at, lead)).map(|w| w.session.clone());
        if let Some(session) = session.filter(|s| !s.is_empty()) {
            self.own_said(&session, says);
        }
    }

    /// A team's item is ready as it stands, its agents' files included.
    pub(super) fn own_ready(&mut self, item: &str) {
        let (item, now) = (item.to_string(), now());
        self.own.watch.tell(move |units| units.ready(&item, now));
    }
}
