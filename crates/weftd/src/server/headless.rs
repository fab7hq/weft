//! The agents that run with no terminal. Each is one session of its harness,
//! held by one process at a time: the harness speaking its protocol to Weft,
//! or the harness's own terminal, for the person. Weft starts nothing in a
//! folder the harness would first ask about.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use weft_core::accounts::OWN;
use weft_core::headless::Headless;
use weft_core::models::Offers;
use weft_core::queue::{Kept, Message, Queue, Says, State, named, words_with};
use weft_core::session::{self, Woken};
use weft_core::signal::Sent;
use weft_core::steps::{Said, Step};
use weft_core::turns::{Started, Turn};
use weft_core::weave::state::StepState;
use weft_proto::SessionVerb;

use super::agents::new_token;
use super::sub_agents::Told;
use super::{Answer, Out, Project, Session, Wake};
use crate::agent::{self, Ask, Event, Models, Pick, Picture, Start, Terminal, What};
use crate::harness::Harness;
use crate::pane::Pane;
use crate::turns::now_millis;

mod inbox;
mod life;
mod stands;
#[cfg(test)]
mod tests;

/// What an agent starts on, and what for: `judge` is the Eval it reads.
#[derive(Default)]
pub(super) struct On {
    pub picks: Vec<Pick>,
    pub judge: Option<String>,
    /// The account it runs as; none is the one used last in the project.
    pub account: Option<String>,
}

pub(super) struct Agent {
    pub pane: u32,
    pub harness: String,
    /// The account it runs as, by its id, and as clients show it.
    pub account: String,
    pub named: Option<weft_core::accounts::Named>,
    folder: PathBuf,
    /// When it was started here.
    since: i64,
    /// `$WEFT_PANE_TOKEN`: a hook naming this agent counts only with it.
    token: String,
    runs: Runs,
    /// Counts its processes: what an earlier one still says is passed over.
    run: u64,
    /// The harness's id of its session, and whether that holds anything yet:
    /// an empty one cannot be gone on with.
    pub session: Option<String>,
    begun: bool,
    /// Whether a turn runs; none when nothing tells.
    turn: Option<bool>,
    /// What runs in its process beside its turn, oldest first.
    running: Vec<agent::Running>,
    done: Vec<agent::Done>,
    /// What came or ended with its turn over, by its id: what a turn that
    /// nobody prompts begins with.
    came: Vec<(String, Woken)>,
    pub woken: Vec<Woken>,
    /// What each subagent that works said since its last step.
    children_said: HashMap<String, String>,
    /// What each subagent was asked, did and said, by its id.
    pub children: HashMap<String, Told>,
    list: Vec<agent::Listed>,
    context: Option<agent::Context>,
    pub limits: Vec<weft_core::limits::Limit>,
    /// The harness has worked in this folder, whatever its record says.
    works: bool,
    asks: Vec<(u64, Ask)>,
    /// The number of the last one asked. It starts at the time, so that an
    /// answer to one from before weftd began again is never another's.
    asked: u64,
    models: Models,
    /// Until its process says what it runs on, whether that is what a new
    /// session starts on: none was picked, and no other gone on with.
    unsaid: Option<bool>,
    signed_out: bool,
    hooks: usize,
    /// The servers of its folder it was started without, as the person has not
    /// answered about them.
    servers: Vec<String>,
    /// Those with no answer in its harness's record that it took prompts with
    /// in its own terminal: it had nothing to ask about them.
    settled: Vec<String>,
    error: Option<String>,
    /// When its process ended with its turn unfinished.
    stopped: Option<i64>,
    /// Its messages that did not arrive yet, and the file they are kept in.
    queue: Queue,
    kept: PathBuf,
    /// The session it is kept open by there, whatever its messages.
    open: Option<String>,
    /// Whether its harness names a message as it takes it.
    signs_at_once: bool,
    /// What it runs on once it runs: as its team's file says, or as the
    /// person picked while it started.
    picks: Vec<Pick>,
    /// It was started with Weft saying yes to what it asks to do, as the
    /// person set it: for as long as that is still set.
    turbo: bool,
    /// How its harness runs a session with no terminal.
    how: Headless,
    /// What the person allowed until this session ends: each request, with
    /// all that a yes to it allows.
    allowed: Vec<(String, Value)>,
    /// The person said no and the turn that ends with it has not ended: what
    /// is sent now would be lost.
    refusing: bool,
    /// The files its conversation pointed at: the only ones its devices may read.
    pub files: std::collections::HashSet<PathBuf>,
    /// What it said last, and whether what it says next goes on from it.
    said: String,
    goes_on: bool,
    /// What its harness's hook last said of its goal.
    goal_going: Option<bool>,
    /// The Eval it reads, for a session Weft started to read one.
    pub judge: Option<String>,
    pub eval_line: super::eval_line::EvalLineOf,
    /// What its turn does now, and the id of the tool that runs.
    doing: Option<(session::Doing, Option<String>)>,
}

/// Who works where a team sees it: in a terminal, or with none.
pub(super) struct Seat {
    pub harness: String,
    pub session: Option<String>,
    pub running: bool,
    /// Whether something it started still runs with its turn over: it ends
    /// with the session.
    pub left: bool,
}

impl Project {
    /// What holds a session here, and whether it reads an Eval.
    pub(super) fn held(&self) -> impl Iterator<Item = (Started, bool)> {
        self.roster.agents.iter().map(|a| (a.listed(), a.judge.is_some()))
    }

    pub(super) fn seat(&self, pane: u32) -> Option<Seat> {
        let a = self.roster.agents.iter().find(|a| a.pane == pane)?;
        let session = a.session.clone().filter(|_| a.begun);
        let left = !a.running.is_empty();
        Some(Seat { harness: a.harness.clone(), session, running: a.here(), left })
    }

    /// Whether what runs in this pane reads an Eval: it is no agent of the
    /// person's, and what it does is no one's work.
    pub(super) fn judges(&self, pane: u32) -> bool {
        self.roster.agents.iter().any(|a| a.pane == pane && a.judge.is_some())
    }

    /// Whether this pane's token is this one.
    pub(super) fn vouches(&self, pane: u32, token: &str) -> bool {
        !token.is_empty() && self.roster.agents.iter().any(|a| a.is(pane, token))
    }
}

enum Runs {
    /// Not started: its harness would ask for trust in the folder first.
    Untrusted,
    /// With no terminal, and whether it takes prompts yet.
    Headless {
        process: agent::Session,
        ready: bool,
    },
    /// In its harness's own terminal. The person typed there or not.
    Terminal {
        process: Terminal,
        typed: bool,
    },
    /// Its process is being ended, and what comes next.
    Handing(Next),
    Ended,
}

#[derive(Clone, Copy)]
enum Next {
    Headless,
    /// Its size, in rows and columns, and whether it is drawn on the light sheet.
    Terminal((u16, u16), bool),
    Nothing,
    /// Gone from the project, but for messages it does not have.
    Closed,
}

/// What became of an agent's process, told by its own thread.
pub(super) enum Did {
    Said(Box<Event>),
    Printed(u64, Vec<u8>),
    /// The terminal's program ended.
    Left,
    /// The process is gone with all it started: its session is free.
    Free,
}

fn no(code: &'static str, why: &str) -> Answer {
    Answer::No(code, why.into())
}

/// A prompt's id, in the form harnesses take: a UUID.
pub(super) fn new_id() -> Option<String> {
    let t = new_token()?;
    Some(format!("{}-{}-4{}-8{}-{}", &t[..8], &t[8..12], &t[13..16], &t[17..20], &t[20..]))
}

impl Session {
    /// Where the processes of its agents are kept, for the weftd after one
    /// that crashed.
    pub(super) fn agents_kept(config: &Path) -> PathBuf {
        config.with_file_name("agents")
    }

    fn agent(&mut self, at: usize, pane: u32) -> Option<&mut Agent> {
        self.projects.get_mut(at)?.roster.agents.iter_mut().find(|a| a.pane == pane)
    }

    pub(super) fn tell_agent(&mut self, at: usize, pane: u32) {
        if let Some(state) = self.agent(at, pane).map(|a| json!(a.state())) {
            self.clients.broadcast(at, &Out::Session { state });
        }
        self.keep_open(at, pane);
        self.record_agent(at, pane);
        self.account_has(at, pane);
        // The list moves only with what it is made from.
        self.tell_agents(at);
    }

    /// What is kept of the turns its session began by itself.
    pub(super) fn tell_woken(&mut self, at: usize, pane: u32) {
        let Some(a) = self.projects[at].roster.agents.iter_mut().find(|a| a.pane == pane) else {
            return;
        };
        let woken = self.own.woken(&a.harness, a.session.as_deref());
        if a.woken != woken {
            a.woken = woken;
            self.tell_agent(at, pane);
        }
    }

    /// Write how an agent's session stands in Weft's receipts, by which it is
    /// listed once no agent holds it.
    fn record_agent(&mut self, at: usize, pane: u32) {
        let p = &self.projects[at];
        let Some(a) = p.roster.agents.iter().find(|a| a.pane == pane) else { return };
        let said = a.session.as_ref().and_then(|id| p.roster.turns.session(&a.harness, id));
        if let Some(sent) = a.unrecorded(said.map(|s| s.latest)) {
            let root = p.root.clone();
            self.write_receipt(&root, &sent);
        }
    }

    /// The first time its process says what it runs on, its app's list is
    /// brought up to date with it.
    fn models_said(&mut self, at: usize, pane: u32, on: &Models) {
        let Some(a) = self.agent(at, pane) else { return };
        let Some(new) = a.unsaid.take() else { return };
        let listed = match &a.runs {
            Runs::Headless { process, .. } => process.able(),
            _ => None,
        };
        let (harness, account) = (a.harness.clone(), a.account.clone());
        self.models_heard((&harness, &account), listed, new.then_some(on));
    }

    pub(super) fn agent_did(&mut self, at: usize, pane: u32, run: u64, did: Did) {
        if self.agent(at, pane).is_none_or(|a| a.run != run) {
            return;
        }
        match did {
            Did::Said(event) => self.agent_said(at, pane, *event),
            Did::Printed(seq, bytes) => self.clients.broadcast_output(at, pane, seq, bytes),
            Did::Left => self.hand_over(at, pane, Next::Headless),
            Did::Free => self.agent_freed(at, pane),
        }
    }

    /// One thing an agent's app said: kept, told, and passed to the Eval or
    /// the team it works for.
    fn agent_said(&mut self, at: usize, pane: u32, event: Event) {
        let turbo = self.projects[at].known.turbo;
        self.own_did(at, pane, &event);
        match &event {
            Event::Models(on) => self.models_said(at, pane, on),
            Event::Limits(answer) => return self.agents_limits(at, pane, answer),
            Event::SignedOut => self.forget_limits(at, pane),
            _ => {}
        }
        let Some(a) = self.agent(at, pane) else { return };
        let (before, queue) = (a.state(), a.queue.clone());
        let session = a.session.clone();
        let asked = !a.asks.is_empty();
        let ready = event == Event::Ready;
        if let Event::Asks(ask) = &event
            && a.allows(&ask.what, turbo)
            && let Runs::Headless { process, .. } = &a.runs
        {
            process.answer(ask, &agent::Answer::Allow);
            return self.own_answered(at, pane);
        }
        let told = a.to_team(&event);
        let arrived = match &event {
            Event::Arrived(id) => Some(id.clone()),
            _ => None,
        };
        let works = matches!(
            event,
            Event::Words { .. }
                | Event::Thinking { .. }
                | Event::Tool { .. }
                | Event::ToolEnded { .. }
        );
        let stopped = event == Event::Ended(agent::End::Cancelled);
        let gone = matches!(event, Event::Gone(_));
        let ended = matches!(event, Event::Ended(_));
        let judge = a.judge.is_some();
        let said = a.heard(event);
        let by = a.began_by(before.turn);
        let other = a.session != session;
        let (changed, moved) = (a.state() != before, a.queue != queue);
        // A subagent ended with its question: nothing holds what waits.
        let freed = asked && a.asks.is_empty();
        if let Some(said) = said {
            self.clients.broadcast(at, &Out::Said { pane, said });
        }
        if !by.is_empty() {
            self.own_went_on(at, pane, by);
        }
        if other {
            self.tell_woken(at, pane);
        }
        if moved {
            let _ = self.keep_and_tell(at, pane);
        } else if changed {
            self.tell_agent(at, pane);
        }
        if ready || ended {
            self.ask_agents_limits(at, pane);
        }
        // What came while a no ended the turn goes now.
        if ready || ended || freed {
            self.hand_messages(at, pane);
        }
        let news = News { told, arrived, moved, works, stopped, gone };
        match judge {
            true => self.judge_heard(at, pane, ended, news.gone),
            false => self.team_heard(at, pane, news),
        }
    }

    /// An Eval's reader said something.
    fn judge_heard(&mut self, at: usize, pane: u32, ended: bool, gone: bool) {
        if let Some(id) = self.agent(at, pane).and_then(|a| a.session.clone()) {
            self.judge_session(at, pane, &id);
        }
        if ended {
            self.judge_turn_ended(at, pane);
        }
        if gone {
            self.judge_exited(at, pane);
        }
    }

    /// An agent said something, for the team it may be in.
    fn team_heard(&mut self, at: usize, pane: u32, news: News) {
        if self.projects[at].teams.on.is_empty() {
            return;
        }
        let News { told, arrived, moved, works, stopped, gone } = news;
        if let Some(id) = arrived {
            self.weave_step_received(at, &id, Ok(true));
        }
        if moved {
            self.team_holds(at, pane);
        }
        if works {
            self.pane_child_heard(at, pane);
        }
        if stopped {
            self.team_step_stopped(at, pane, "the person stopped its turn");
        }
        if let Some((sent, said)) = told {
            self.weave_heard(at, pane, &sent, said.as_deref());
        }
        if gone {
            self.weave_pane_exited(at, pane);
        }
    }

    /// Its process ended as Weft ended it: what was to come next comes.
    fn agent_freed(&mut self, at: usize, pane: u32) {
        self.own_gone(at, pane);
        let Some(a) = self.agent(at, pane) else { return };
        match a.runs {
            Runs::Handing(Next::Headless) => self.go(at, pane),
            Runs::Handing(Next::Terminal(size, light)) => self.open_terminal(at, pane, size, light),
            Runs::Handing(Next::Closed) => self.agent_closed(at, pane),
            _ => {
                a.runs = Runs::Ended;
                self.tell_agent(at, pane);
                self.judge_exited(at, pane);
                self.weave_pane_ended(at, pane);
            }
        }
    }

    /// A hook of an agent's, naming it by its token: in its own terminal
    /// nothing else tells its turns, nor that it went on to another session.
    pub(super) fn agent_signalled(&mut self, at: usize, pane: u32, sent: &weft_core::signal::Sent) {
        let Some(a) = self.agent(at, pane) else { return };
        let own = sent.harness == a.harness && sent.child.is_none();
        if own {
            a.goal_going = sent.goal_going.or(a.goal_going);
        }
        if let Runs::Headless { process, .. } = &a.runs {
            // It may have ended a turn that its protocol tells no end of.
            let over = own && sent.state.as_deref() == Some("turn_ended");
            let run = a.run;
            let mut told = Vec::new();
            if sent.harness == a.harness {
                told.extend(process.hooked(sent));
            }
            if over {
                told.extend(process.rests());
            }
            for event in told {
                self.agent_did(at, pane, run, Did::Said(Box::new(event)));
            }
            return;
        }
        if !matches!(a.runs, Runs::Terminal { .. }) {
            return;
        }
        if !own {
            return self.own_signalled(at, pane, sent);
        }
        a.holds(&sent.session);
        self.own_signalled(at, pane, sent);
        let Some(a) = self.agent(at, pane) else { return };
        let asked = a.asks_first();
        a.works = true;
        match sent.state.as_deref() {
            Some("working" | "waiting") => {
                (a.turn, a.begun) = (Some(true), true);
                if let Runs::Terminal { process, .. } = &a.runs {
                    process.works();
                }
            }
            Some("turn_ended" | "ready") => a.turn = Some(false),
            _ => {}
        }
        // It takes prompts: what it had to ask is answered, or it had nothing.
        if asked && a.turn == Some(false) {
            let account = a.account.clone();
            if let Some(h) = self.app_as(at, &sent.harness, &account)
                && let Some(a) = self.agent(at, pane)
            {
                a.settled.extend(a.unanswered(&h));
            }
            return self.hand_over(at, pane, Next::Headless);
        }
        self.tell_agent(at, pane);
    }

    pub(super) fn session_verb(
        &mut self,
        client: u64,
        at: usize,
        pane: u32,
        verb: SessionVerb,
    ) -> Answer {
        let away = self.clients.named(client, "weft-remote");
        let Some(a) = self.agent(at, pane) else {
            return Answer::no_pane(pane);
        };
        match verb {
            SessionVerb::Resume => {
                if let Some(no) = self.runs_elsewhere(at, pane) {
                    return no;
                }
                self.resume(at, pane)
            }
            SessionVerb::End if a.running() => {
                self.hand_over(at, pane, Next::Nothing);
                self.team_step_stopped(at, pane, "the person ended its session");
            }
            SessionVerb::End if matches!(a.runs, Runs::Untrusted) => {
                a.runs = Runs::Ended;
                self.tell_agent(at, pane);
            }
            SessionVerb::End => {}
            SessionVerb::Terminal { .. } if away => {
                return no("at_the_machine", "the app's terminal opens at the machine only");
            }
            SessionVerb::Terminal { rows, cols, light } => {
                return self.show_terminal(at, pane, (rows, cols), light);
            }
            SessionVerb::Back => return self.leave_terminal(at, pane),
            SessionVerb::Prompt { text, step, files } => {
                return self.person_says(at, pane, (text, step), files);
            }
            SessionVerb::Inbox { id, act } => return self.act_on_message(at, pane, &id, &act),
            SessionVerb::Answer { ask, allow, for_session, picked } => {
                return self.answer_ask(at, pane, ask, (allow, for_session), picked);
            }
            SessionVerb::Cancel => return self.cancel_turn(at, pane),
            SessionVerb::Stop { id } => return self.stop_one(at, pane, &id),
            SessionVerb::Pick { model, effort } => return self.pick(at, pane, model, effort),
            SessionVerb::Limits => self.look_at_limits(at, pane),
        }
        Answer::nothing()
    }

    /// Open the app's own terminal on the session, once the headless process
    /// ended.
    fn show_terminal(&mut self, at: usize, pane: u32, size: (u16, u16), light: bool) -> Answer {
        let Some(a) = self.agent(at, pane) else { return Answer::no_pane(pane) };
        match &a.runs {
            Runs::Headless { .. } if !a.rests() => return turn_runs(),
            // It would end with the process.
            Runs::Headless { .. } if !a.running.is_empty() => {
                return still_runs();
            }
            Runs::Headless { .. } => self.hand_over(at, pane, Next::Terminal(size, light)),
            Runs::Untrusted | Runs::Ended => self.open_terminal(at, pane, size, light),
            Runs::Terminal { .. } => {}
            _ => return no("not_running", "the agent does not run"),
        }
        Answer::nothing()
    }

    /// Go back from the app's terminal to the conversation.
    fn leave_terminal(&mut self, at: usize, pane: u32) -> Answer {
        let Some(a) = self.agent(at, pane) else { return Answer::no_pane(pane) };
        match &a.runs {
            Runs::Terminal { .. } if a.turn == Some(true) => return turn_runs(),
            Runs::Terminal { .. } if !a.running.is_empty() => return still_runs(),
            Runs::Terminal { .. } => self.hand_over(at, pane, Next::Headless),
            _ => {}
        }
        Answer::nothing()
    }

    /// Send the person's message, in the step they chose, with its files.
    fn person_says(
        &mut self,
        at: usize,
        pane: u32,
        (text, step): (String, Option<Step>),
        files: Vec<PathBuf>,
    ) -> Answer {
        let Some(a) = self.agent(at, pane) else { return Answer::no_pane(pane) };
        if !files.iter().all(|f| f.is_absolute() && f.is_file()) {
            return no("no_file", "a file added to it is not there");
        }
        let text = if text.trim().is_empty() { named(&files) } else { text };
        let harness = a.harness.clone();
        let set = step.and_then(|s| self.steps().into_iter().find(|set| set.step == s));
        let words = words_with(&text, &files, true);
        if let Some((has, most)) = set.as_ref().and_then(|s| s.too_long(&harness, &words)) {
            let command = &set.as_ref().expect("a step").commands[&harness].command;
            return Answer::No(
                "too_long",
                format!("{command} takes {most} characters, and this is {has} with its rules"),
            );
        }
        self.weave_typed_in(at, pane);
        let sent = set.map(|s| s.sent(&harness));
        self.prompt(at, pane, Says { text, sent, files }, false)
    }

    /// Answer what the agent asks: allow it, for this session too, or not.
    fn answer_ask(
        &mut self,
        at: usize,
        pane: u32,
        ask: u64,
        (allow, for_session): (bool, bool),
        picked: Vec<Vec<String>>,
    ) -> Answer {
        let Some(a) = self.agent(at, pane) else { return Answer::no_pane(pane) };
        let Runs::Headless { process, .. } = &a.runs else { return no_process() };
        let Some(found) = a.asks.iter().position(|(id, _)| *id == ask) else {
            return no("no_ask", "that request is answered already");
        };
        let (_, ask) = &a.asks[found];
        let answer = match &ask.what {
            What::Questions(_) if allow => agent::Answer::Picked(picked),
            _ if allow => agent::Answer::Allow,
            _ => agent::Answer::Deny,
        };
        process.answer(ask, &answer);
        // A no to a subagent ends no turn of the agent's own.
        a.refusing = answer == agent::Answer::Deny
            && a.how.no_ends_turn
            && ask.child.is_none()
            && a.turn != Some(false);
        let (_, ask) = a.asks.remove(found);
        if allow && for_session {
            a.allowed.extend(a.same(&ask.what));
        }
        self.own_answered(at, pane);
        self.hand_messages(at, pane);

        Answer::nothing()
    }

    /// Stop the turn, its subagents and the commands it left running.
    fn cancel_turn(&mut self, at: usize, pane: u32) -> Answer {
        let Some(a) = self.agent(at, pane) else { return Answer::no_pane(pane) };
        let Runs::Headless { process, .. } = &a.runs else { return no_process() };
        let turn = a.turn != Some(false);
        let delegates = a.running.iter().any(|r| r.kind == agent::Kind::Agent);
        // It ended as the person pressed.
        if !turn && !delegates && a.asks.is_empty() {
            return no("not_running", "that is over already");
        }
        if turn {
            process.cancel();
        }
        // Its subagents, and the commands it left running, go on past
        // its turn.
        a.running.iter().filter(|r| r.stops).for_each(|r| process.stop(&r.id));

        Answer::nothing()
    }

    /// Stop one thing the agent runs.
    fn stop_one(&mut self, at: usize, pane: u32, id: &str) -> Answer {
        let Some(a) = self.agent(at, pane) else { return Answer::no_pane(pane) };
        let known = a.running.iter().any(|r| r.id == *id && r.stops);
        match &a.runs {
            // It ended as the person pressed.
            Runs::Headless { .. } | Runs::Terminal { .. } if !known => {
                return no("not_running", "that is over already");
            }
            Runs::Headless { process, .. } => process.stop(id),
            Runs::Terminal { process, .. } => process.stop(id),
            _ => return no_process(),
        }

        Answer::nothing()
    }

    /// Change the model or the effort: now, or as it starts.
    fn pick(
        &mut self,
        at: usize,
        pane: u32,
        model: Option<String>,
        effort: Option<String>,
    ) -> Answer {
        let Some(a) = self.agent(at, pane) else { return Answer::no_pane(pane) };
        let picks = [model.map(Pick::Model), effort.map(Pick::Effort)];
        let Runs::Headless { process, ready } = &a.runs else { return no_process() };
        if *ready {
            a.picks.clear();
            picks.into_iter().flatten().for_each(|p| process.pick(&p));
            return Answer::nothing();
        }
        // Until it runs, the last pick of each is kept: an effort is
        // its model's.
        for pick in picks.into_iter().flatten() {
            let effort = matches!(pick, Pick::Effort(_));
            a.picks.retain(|p| effort && matches!(p, Pick::Model(_)));
            a.picks.push(pick);
        }
        let (harness, account) = (a.harness.clone(), a.account.clone());
        if let Some(offers) = self.models.of(&harness, &account).cloned()
            && let Some(a) = self.agent(at, pane)
        {
            a.starts_on(&offers);
        }
        self.tell_agent(at, pane);

        Answer::nothing()
    }
}

fn turn_runs() -> Answer {
    no("turn_runs", "a turn runs, or may: it has to end first")
}

fn still_runs() -> Answer {
    no("still_runs", "something runs in it still: it has to end first")
}

fn no_process() -> Answer {
    no("not_running", "the agent takes nothing now")
}

/// What an agent's app said, as its team hears it.
struct News {
    /// The step it is about and its words.
    told: Option<(weft_core::signal::Sent, Option<String>)>,
    /// The message its app took.
    arrived: Option<String>,
    /// Its inbox changed.
    moved: bool,
    works: bool,
    stopped: bool,
    gone: bool,
}
