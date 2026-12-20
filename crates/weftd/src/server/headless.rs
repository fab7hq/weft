//! The agents that run with no terminal. Each is one session of its harness,
//! held by one process at a time: the harness speaking its protocol to Weft,
//! or the harness's own terminal, for the person. Weft starts nothing in a
//! folder the harness would first ask about.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use weft_proto::SessionVerb;

use super::agents::new_token;
use super::{Answer, Out, Session, Wake};
use crate::agent::{self, Ask, Event, Models, Pick, Start, Terminal, What};
use crate::harness::Harness;
use crate::pane::Pane;

pub(super) struct Agent {
    pub pane: u32,
    harness: String,
    folder: PathBuf,
    /// `$WEFT_PANE_TOKEN`: a hook naming this agent counts only with it.
    token: String,
    runs: Runs,
    /// Counts its processes: what an earlier one still says is passed over.
    run: u64,
    /// The harness's id of its session, and whether that holds anything yet:
    /// an empty one cannot be gone on with.
    session: Option<String>,
    begun: bool,
    /// Whether a turn runs; none when nothing tells.
    turn: Option<bool>,
    /// The harness has worked in this folder, whatever its record says.
    works: bool,
    asks: Vec<(u64, Ask)>,
    asked: u64,
    models: Models,
    signed_out: bool,
    hooks: usize,
    error: Option<String>,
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
    /// Its size, in rows and columns.
    Terminal((u16, u16)),
    Nothing,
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

impl Agent {
    fn new(pane: u32, harness: &str, folder: PathBuf, session: Option<String>) -> Option<Self> {
        Some(Agent {
            pane,
            harness: harness.into(),
            folder,
            token: new_token()?,
            runs: Runs::Ended,
            run: 0,
            begun: session.is_some(),
            session,
            turn: Some(false),
            works: false,
            asks: Vec::new(),
            asked: 0,
            models: Models::default(),
            signed_out: false,
            hooks: 0,
            error: None,
        })
    }

    /// Whether it has a process, or will.
    pub(super) fn running(&self) -> bool {
        !matches!(self.runs, Runs::Ended | Runs::Untrusted)
    }

    /// Whether this token is its own.
    pub(super) fn is(&self, pane: u32, token: &str) -> bool {
        self.pane == pane && self.token == token
    }

    pub(super) fn terminal(&self) -> Option<&Pane> {
        match &self.runs {
            Runs::Terminal { process, .. } => Some(&process.pane),
            _ => None,
        }
    }

    /// Whether no turn runs, as far as anything tells. In a terminal nobody
    /// typed into, none can.
    fn rests(&self) -> bool {
        let untouched = matches!(self.runs, Runs::Terminal { typed: false, .. });
        self.turn == Some(false) || (self.turn.is_none() && untouched)
    }

    /// Its session is this one from now on.
    fn holds(&mut self, session: &str) {
        if self.session.as_deref() != Some(session) {
            self.session = Some(session.into());
            self.begun = false;
        }
    }

    /// What clients are shown of it.
    pub(super) fn state(&self) -> Value {
        let runs = match &self.runs {
            Runs::Untrusted => "untrusted",
            Runs::Headless { ready: true, .. } => "headless",
            Runs::Headless { ready: false, .. } | Runs::Handing(Next::Headless) => "starting",
            Runs::Terminal { .. } => "terminal",
            Runs::Handing(Next::Terminal(_)) => "opening",
            Runs::Handing(Next::Nothing) | Runs::Ended => "ended",
        };
        json!({
            "pane": self.pane,
            "harness": self.harness,
            "folder": self.folder,
            "session": self.session,
            "runs": runs,
            "turn": self.turn,
            "asks": self.asks.iter().map(|(id, ask)| asked(*id, ask)).collect::<Vec<_>>(),
            "model": self.models.model,
            "models": named(&self.models.models),
            "effort": self.models.effort,
            "efforts": named(&self.models.efforts),
            "signed_out": self.signed_out,
            "hooks_to_review": self.hooks,
            "error": self.error,
        })
    }

    /// What its session said, and what of that streams to clients as it came.
    fn heard(&mut self, event: Event) -> Option<Value> {
        match event {
            Event::Ready => {
                if let Runs::Headless { ready, .. } = &mut self.runs {
                    *ready = true;
                }
                (self.signed_out, self.works) = (false, true);
            }
            Event::Session(id) => self.holds(&id),
            Event::Asks(ask) => {
                self.asked += 1;
                self.asks.push((self.asked, ask));
            }
            Event::Ended(how) => {
                self.turn = Some(false);
                self.asks.clear();
                self.error = match how {
                    agent::End::Failed(why) => Some(why),
                    _ => None,
                };
            }
            Event::Models(models) => self.models = models,
            Event::SignedOut => self.signed_out = true,
            Event::HooksToReview(n) => self.hooks = n,
            Event::Gone(why) => {
                self.runs = Runs::Ended;
                self.turn = Some(false);
                self.asks.clear();
                self.error = Some(why);
            }
            Event::Arrived(id) => return Some(json!({"arrived": id})),
            Event::Refused(why) => return Some(json!({"refused": why})),
            Event::Words { text, child } => {
                self.works_on(&child);
                return Some(json!({"words": text, "child": child}));
            }
            Event::Tool { id, name, input, child } => {
                self.works_on(&child);
                return Some(json!({"tool": name, "id": id, "input": input, "child": child}));
            }
            Event::ToolEnded { id, ok, child } => {
                return Some(json!({"tool_ended": id, "ok": ok, "child": child}));
            }
        }
        None
    }

    /// The agent itself works: a goal goes on by turns nobody prompted.
    fn works_on(&mut self, child: &Option<String>) {
        if child.is_none() {
            (self.turn, self.begun) = (Some(true), true);
        }
    }
}

fn named(all: &[agent::Named]) -> Vec<Value> {
    all.iter().map(|n| json!({"id": n.id, "name": n.name})).collect()
}

fn asked(id: u64, ask: &Ask) -> Value {
    match &ask.what {
        What::Permission { tool, input } => {
            json!({"id": id, "child": ask.child, "tool": tool, "input": input})
        }
        What::Questions(questions) => {
            let one =
                |q: &agent::Question| json!({"text": q.text, "options": q.options, "many": q.many});
            let questions: Vec<Value> = questions.iter().map(one).collect();
            json!({"id": id, "child": ask.child, "questions": questions})
        }
    }
}

fn no(code: &'static str, why: &str) -> Answer {
    Answer::No(code, why.into())
}

/// A prompt's id, in the form harnesses take: a UUID.
fn new_id() -> Option<String> {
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
        self.projects.get_mut(at)?.agents.iter_mut().find(|a| a.pane == pane)
    }

    fn tell_agent(&mut self, at: usize, pane: u32) {
        if let Some(state) = self.agent(at, pane).map(|a| a.state()) {
            self.clients.broadcast(at, &Out::Session { state });
        }
    }

    /// Start an agent on a new session or a recorded one. One Weft already
    /// holds is not started twice: its own agent goes on.
    pub(super) fn session_start(
        &mut self,
        at: usize,
        harness: &str,
        session: Option<String>,
        folder: Option<String>,
    ) -> Answer {
        let project = &mut self.projects[at];
        if project.harnesses.find(harness).is_none_or(|h| h.headless.is_none()) {
            return Answer::No("no_headless", format!("{harness} runs no session by itself"));
        }
        if let Some(id) = &session {
            if !weft_core::sessions::is_id(id) {
                return no("no_session", "that is no session's id");
            }
            let in_a_pane = project.panes.iter_mut().any(|s| {
                let held = s.map.session.as_ref().is_some_and(|b| b.session == *id);
                held && s.map.harness == harness && s.pane.running()
            });
            if in_a_pane {
                return no("in_use", "that session runs in a pane");
            }
            let holds = |a: &&Agent| a.harness == harness && a.session.as_ref() == Some(id);
            if let Some(pane) = project.agents.iter().find(holds).map(|a| a.pane) {
                self.resume(at, pane);
                return Answer::Ok(json!({"pane": pane}));
            }
        }
        let folder = folder.map_or_else(|| project.root.clone(), PathBuf::from);
        if !folder.is_absolute() || !folder.is_dir() {
            return Answer::No("no_folder", format!("there is no folder {}", folder.display()));
        }
        let Some(agent) = Agent::new(project.next_pane, harness, folder, session) else {
            return no("not_started", "the system gave no randomness for the agent's token");
        };
        let pane = agent.pane;
        project.next_pane += 1;
        project.agents.push(agent);
        self.acted_in(at);
        self.go(at, pane);
        Answer::Ok(json!({"pane": pane}))
    }

    /// Start it again when it does not run: one still ending, once it is gone.
    fn resume(&mut self, at: usize, pane: u32) {
        if let Some(a) = self.agent(at, pane)
            && matches!(a.runs, Runs::Handing(Next::Nothing))
        {
            (a.error, a.signed_out) = (None, false);
            a.runs = Runs::Handing(Next::Headless);
            return self.tell_agent(at, pane);
        }
        if let Some(a) = self.agent(at, pane).filter(|a| !a.running()) {
            (a.error, a.signed_out) = (None, false);
            self.go(at, pane);
        }
    }

    /// Run it with no terminal, when its harness trusts the folder.
    fn go(&mut self, at: usize, pane: u32) {
        let Some((h, start, kept)) = self.starting(at, pane) else { return };
        let tx = self.tx.clone();
        let Some(a) = self.agent(at, pane) else { return };
        a.run += 1;
        a.turn = Some(false);
        a.hooks = 0;
        a.runs = if !a.works && crate::trust::asks(&h, &a.folder) {
            Runs::Untrusted
        } else {
            let mark = new_token().unwrap_or_else(|| a.token[..16].into());
            match agent::Session::start(&h, start, &mark, &kept) {
                Ok((process, events)) => {
                    let run = a.run;
                    std::thread::spawn(move || {
                        for event in events {
                            let did = Did::Said(Box::new(event));
                            if tx.send(Wake::Agent { project: at, pane, run, did }).is_err() {
                                return;
                            }
                        }
                    });
                    Runs::Headless { process, ready: false }
                }
                Err(e) => {
                    a.error = Some(e.to_string());
                    Runs::Ended
                }
            }
        };
        self.tell_agent(at, pane);
    }

    /// What either process of it starts with.
    fn starting(&mut self, at: usize, pane: u32) -> Option<(Harness, Start, PathBuf)> {
        let (socket, kept) = (self.socket.clone(), Self::agents_kept(&self.config));
        let a = self.agent(at, pane)?;
        let env = vec![
            ("WEFT_PANE".to_string(), a.pane.to_string()),
            ("WEFT_PANE_TOKEN".to_string(), a.token.clone()),
            ("WEFT_SOCKET".to_string(), socket.to_string_lossy().into_owned()),
        ];
        let resume = a.session.clone().filter(|_| a.begun);
        let start = Start { folder: a.folder.clone(), resume, env };
        let harness = a.harness.clone();
        Some((self.projects[at].harnesses.find(&harness)?.clone(), start, kept))
    }

    /// End its process, then do what comes next: one process holds a session
    /// at a time. Ending waits for the harness, so it is done off the run loop.
    fn hand_over(&mut self, at: usize, pane: u32, next: Next) {
        let tx = self.tx.clone();
        let Some(a) = self.agent(at, pane) else { return };
        let process = std::mem::replace(&mut a.runs, Runs::Handing(next));
        a.run += 1;
        a.asks.clear();
        let run = a.run;
        std::thread::spawn(move || {
            // Dropped, each ends with all it started.
            drop(process);
            let _ = tx.send(Wake::Agent { project: at, pane, run, did: Did::Free });
        });
        self.tell_agent(at, pane);
    }

    fn open_terminal(&mut self, at: usize, pane: u32, size: (u16, u16)) {
        let Some((h, start, kept)) = self.starting(at, pane) else { return };
        let tx = self.tx.clone();
        // Its hooks tell its turns: not while some wait to be reviewed, and
        // in a folder it has not worked in nobody knows yet.
        let told = h.signal.is_some();
        let Some(a) = self.agent(at, pane) else { return };
        let mark = new_token().unwrap_or_else(|| a.token[..16].into());
        match Terminal::open(&h, &start, &mark, &kept, size) {
            Ok((process, printed)) => {
                a.run += 1;
                a.turn = (told && a.works && a.hooks == 0).then_some(false);
                a.runs = Runs::Terminal { process, typed: false };
                let run = a.run;
                std::thread::spawn(move || {
                    let tell = |did| tx.send(Wake::Agent { project: at, pane, run, did }).is_ok();
                    if printed.into_iter().all(|(seq, bytes)| tell(Did::Printed(seq, bytes))) {
                        tell(Did::Left);
                    }
                });
                self.tell_agent(at, pane);
            }
            Err(e) => {
                a.error = Some(e.to_string());
                self.go(at, pane);
            }
        }
    }

    pub(super) fn agent_did(&mut self, at: usize, pane: u32, run: u64, did: Did) {
        let Some(a) = self.agent(at, pane).filter(|a| a.run == run) else { return };
        match did {
            Did::Said(event) => {
                let before = a.state();
                let said = a.heard(*event);
                let changed = a.state() != before;
                if let Some(said) = said {
                    self.clients.broadcast(at, &Out::Said { pane, said });
                }
                if changed {
                    self.tell_agent(at, pane);
                }
            }
            Did::Printed(seq, bytes) => self.clients.broadcast_output(at, pane, seq, bytes),
            Did::Left => self.hand_over(at, pane, Next::Headless),
            Did::Free => match a.runs {
                Runs::Handing(Next::Headless) => self.go(at, pane),
                Runs::Handing(Next::Terminal(size)) => self.open_terminal(at, pane, size),
                _ => {
                    a.runs = Runs::Ended;
                    self.tell_agent(at, pane);
                }
            },
        }
    }

    /// A hook of an agent's, naming it by its token: in its own terminal
    /// nothing else tells its turns, nor that it went on to another session.
    pub(super) fn agent_signalled(&mut self, at: usize, pane: u32, sent: &weft_core::signal::Sent) {
        let Some(a) = self.agent(at, pane) else { return };
        let own = sent.harness == a.harness && sent.child.is_none();
        if !own || !matches!(a.runs, Runs::Terminal { .. }) {
            return;
        }
        a.holds(&sent.session);
        let untrusted = !std::mem::replace(&mut a.works, true);
        match sent.state.as_deref() {
            Some("working" | "waiting") => (a.turn, a.begun) = (Some(true), true),
            Some("turn_ended" | "ready") => a.turn = Some(false),
            _ => {}
        }
        // It asked nothing about the folder after all.
        if untrusted && a.turn == Some(false) {
            return self.hand_over(at, pane, Next::Headless);
        }
        self.tell_agent(at, pane);
    }

    /// Take up each agent whose folder the person said yes to, in the
    /// harness's own terminal.
    pub(super) fn trusted_now(&mut self) {
        let mut trusted = Vec::new();
        for (at, p) in self.projects.iter().enumerate().filter(|(_, p)| !p.closed) {
            let asking = |a: &&Agent| !a.works && matches!(a.runs, Runs::Terminal { .. });
            for a in p.agents.iter().filter(asking) {
                let h = p.harnesses.find(&a.harness);
                if h.is_some_and(|h| !crate::trust::asks(h, &a.folder)) {
                    trusted.push((at, a.pane));
                }
            }
        }
        for (at, pane) in trusted {
            self.hand_over(at, pane, Next::Headless);
        }
    }

    pub(super) fn resize_terminal(&mut self, at: usize, pane: u32, size: (u16, u16)) {
        if let Some(a) = self.agent(at, pane)
            && let Runs::Terminal { process, .. } = &mut a.runs
        {
            let _ = process.pane.resize(size.0, size.1);
        }
    }

    /// The person's typing, into an agent's own terminal.
    pub(super) fn type_in_terminal(&mut self, at: usize, pane: u32, bytes: &[u8]) {
        let Some(a) = self.agent(at, pane) else { return };
        if let Runs::Terminal { process, typed } = &mut a.runs {
            *typed = true;
            let _ = process.pane.send(bytes);
        }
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
            return Answer::No("no_pane", format!("there is no agent {pane} here"));
        };
        match verb {
            SessionVerb::Resume => self.resume(at, pane),
            SessionVerb::End if a.running() => self.hand_over(at, pane, Next::Nothing),
            SessionVerb::End => {}
            SessionVerb::Terminal { .. } if away => {
                return no("at_the_machine", "the app's terminal opens at the machine only");
            }
            SessionVerb::Terminal { rows, cols } => match &a.runs {
                Runs::Headless { .. } if !a.rests() => return turn_runs(),
                Runs::Headless { .. } => self.hand_over(at, pane, Next::Terminal((rows, cols))),
                Runs::Untrusted => self.open_terminal(at, pane, (rows, cols)),
                Runs::Terminal { .. } => {}
                _ => return no("not_running", "the agent does not run"),
            },
            SessionVerb::Back => match &a.runs {
                Runs::Terminal { .. } if a.rests() => self.hand_over(at, pane, Next::Headless),
                Runs::Terminal { .. } => return turn_runs(),
                _ => {}
            },
            SessionVerb::Prompt { text } => return self.prompt(at, pane, &text),
            SessionVerb::Answer { ask, allow, picked } => {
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
                a.asks.remove(found);
                self.tell_agent(at, pane);
            }
            SessionVerb::Cancel => {
                let Runs::Headless { process, .. } = &a.runs else { return no_process() };
                process.cancel();
            }
            SessionVerb::Pick { model, effort } => {
                let Runs::Headless { process, ready: true } = &a.runs else { return no_process() };
                let picks = [model.map(Pick::Model), effort.map(Pick::Effort)];
                picks.into_iter().flatten().for_each(|p| process.pick(&p));
            }
        }
        Answer::nothing()
    }

    fn prompt(&mut self, at: usize, pane: u32, text: &str) -> Answer {
        let Some(a) = self.agent(at, pane) else { return no_process() };
        let Runs::Headless { process, ready: true } = &a.runs else { return no_process() };
        let Some(id) = new_id() else {
            return no("failed", "the system gave no randomness for the message's id");
        };
        process.prompt(&id, text);
        a.turn = Some(true);
        // A command alone may leave nothing in the session.
        a.begun |= !text.starts_with('/');
        self.clients.broadcast(at, &Out::Said { pane, said: json!({"prompt": text, "id": id}) });
        self.tell_agent(at, pane);
        Answer::Ok(json!({"id": id}))
    }
}

fn turn_runs() -> Answer {
    no("turn_runs", "a turn runs, or may: it has to end first")
}

fn no_process() -> Answer {
    no("not_running", "the agent takes nothing now")
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::time::{Duration, Instant};

    use weft_core::harness::{Harnesses, fixture::file};
    use weft_core::signal::Sent;
    use weft_proto::{Call, Line, Lines, PROTOCOL};

    use super::*;

    /// A harness that speaks ACP with `headless` as its first word, and else
    /// is a terminal. Each process writes a line as it starts and one as it
    /// ends, so that two at once would show.
    const APP: &str = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 1
echo "$WEFT_PANE_TOKEN" > token
if [ "$1" != headless ]; then
  echo "terminal $*" >> log
  trap 'echo "terminal ends" >> log; exit' HUP TERM
  stty -echo
  while read -r line; do
    [ "$line" = quit ] && { echo "terminal ends" >> log; exit; }
    echo "typed $line" >> log
  done
fi
echo "headless" >> log
while read -r line; do
  id=$(echo "$line" | sed 's/.*"id":\([0-9]*\).*/\1/')
  case "$line" in
    *'"initialize"'*) echo "{\"id\":$id,\"result\":{\"agentCapabilities\":{}}}" ;;
    *'"session/new"'*) echo "{\"id\":$id,\"result\":{\"sessionId\":\"s1\"}}" ;;
    *'"session/load"'*) echo "loads" >> log; echo "{\"id\":$id,\"result\":{}}" ;;
    *ask*) echo "$id" > prompt
      echo '{"id":"q1","method":"session/request_permission","params":{"sessionId":"s1","toolCall":{"title":"rm","rawInput":{"command":"rm it"}},"options":[{"optionId":"y","kind":"allow_once"},{"optionId":"n","kind":"reject_once"}]}}' ;;
    *'"q1"'*) echo "answered $line" >> log; echo "{\"id\":$(cat prompt),\"result\":{\"stopReason\":\"end_turn\"}}" ;;
    *stay*) ;;
    *'"session/cancel"'*) ;;
    *'"session/prompt"'*)
      echo '{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"text":"hi"}}}}'
      echo "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}" ;;
  esac
done
echo "headless ends" >> log
"#;

    struct Bench {
        dir: tempfile::TempDir,
        root: PathBuf,
        writer: UnixStream,
        lines: Lines<UnixStream>,
        calls: u64,
        /// The last state told of the agent, and what it said.
        state: Value,
        said: Vec<Value>,
    }

    impl Bench {
        /// A daemon with one harness, whose record trusts the project or not.
        fn new(trusted: bool) -> Self {
            let dir = tempfile::Builder::new().prefix("hl").tempdir_in("/tmp").unwrap();
            let root = dir.path().join("proj").canonicalize().unwrap_or_else(|_| {
                std::fs::create_dir_all(dir.path().join("proj")).unwrap();
                dir.path().join("proj").canonicalize().unwrap()
            });
            std::fs::write(dir.path().join("app.sh"), APP).unwrap();
            let mut table = file("grok");
            table["program"] = json!("/bin/sh");
            table["args"] = json!([dir.path().join("app.sh")]);
            table["headless"]["command"] = json!(["headless"]);
            let h = Harness::of("app", &table).unwrap();
            // SAFETY: nextest runs each test in a process of its own.
            unsafe { std::env::set_var(h.config_env.as_ref().unwrap(), dir.path()) };
            let (sock, config) = (dir.path().join("s"), dir.path().join("weft/config.toml"));
            std::fs::create_dir_all(dir.path().join("weft")).unwrap();
            let at = sock.clone();
            std::thread::spawn(move || {
                Session::serve_with(&at, &config, Some(Harnesses(vec![h]))).unwrap();
            });
            let until = Instant::now() + Duration::from_secs(20);
            let writer = loop {
                match UnixStream::connect(&sock) {
                    Ok(s) => break s,
                    Err(_) => assert!(Instant::now() < until, "no daemon"),
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            let lines = Lines::new(writer.try_clone().unwrap());
            let (state, said) = (Value::Null, Vec::new());
            let mut b = Bench { dir, root, writer, lines, calls: 0, state, said };
            if trusted {
                b.trust();
            }
            b.hello("weft-desktop");
            b
        }

        fn hello(&mut self, client: &str) {
            self.call(Call::Hello { client: client.into(), protocol: PROTOCOL }).unwrap();
            let path = self.root.display().to_string();
            self.call(Call::Open { path, rows: 24, cols: 80, raw: true }).unwrap();
        }

        fn trust(&self) {
            let text = format!("[folders.\"{}\"]\ntrusted = true\n", self.root.display());
            std::fs::write(self.dir.path().join("trusted_folders.toml"), text).unwrap();
        }

        fn call(&mut self, call: Call) -> Result<Value, String> {
            use std::io::Write as _;
            self.calls += 1;
            let id = self.calls;
            self.writer.write_all(&Line::Call { id, call }.encode()).unwrap();
            loop {
                match self.next() {
                    Line::Result { id: of, result } if of == id => return Ok(result),
                    Line::Error { id: of, code, .. } if of == id => return Err(code),
                    _ => {}
                }
            }
        }

        fn next(&mut self) -> Line {
            let line = self.lines.next().expect("a line").expect("the daemon");
            match &line {
                Line::Event(Out::Session { state }) => self.state = state.clone(),
                Line::Event(Out::Said { said, .. }) => self.said.push(said.clone()),
                _ => {}
            }
            line
        }

        fn start(&mut self, session: Option<&str>) -> u32 {
            let session = session.map(str::to_string);
            let call = Call::StartSession { harness: "app".into(), session, folder: None };
            self.call(call).unwrap()["pane"].as_u64().unwrap() as u32
        }

        fn verb(&mut self, verb: SessionVerb) -> Result<Value, String> {
            self.call(Call::Session { pane: 0, verb })
        }

        fn say(&mut self, text: &str) {
            self.verb(SessionVerb::Prompt { text: text.into() }).unwrap();
        }

        /// Hear until the agent stands so.
        fn until(&mut self, runs: &str, turn: Option<bool>) {
            let quiet = Some(Duration::from_secs(20));
            self.writer.set_read_timeout(quiet).unwrap();
            while self.state["runs"] != runs || self.state["turn"] != json!(turn) {
                self.next();
            }
        }

        fn terminal(&mut self) {
            self.verb(SessionVerb::Terminal { rows: 24, cols: 80 }).unwrap();
        }

        fn types(&mut self, line: &str) {
            let bytes = format!("{line}\n").into_bytes();
            self.call(Call::Input { pane: 0, bytes }).unwrap();
        }

        /// A hook of the app's, as `weft-signal` sends one.
        fn hook(&mut self, session: &str, state: &str) {
            use std::io::Write as _;
            let token = std::fs::read_to_string(self.dir.path().join("token")).unwrap();
            let sent = Sent {
                harness: "app".into(),
                hook: "h".into(),
                session: session.into(),
                workspace: Some(self.root.display().to_string()),
                state: Some(state.into()),
                pane: Some(0),
                token: Some(token.trim().into()),
                ..Default::default()
            };
            let mut to = UnixStream::connect(self.dir.path().join("s")).unwrap();
            to.write_all(&Line::Event(Out::Signal(Box::new(sent))).encode()).unwrap();
        }

        fn log(&self) -> Vec<String> {
            let text = std::fs::read_to_string(self.dir.path().join("log")).unwrap_or_default();
            text.lines().map(str::to_string).collect()
        }

        fn logs(&self, line: &str) {
            let until = Instant::now() + Duration::from_secs(20);
            while !self.log().iter().any(|l| l == line) {
                assert!(Instant::now() < until, "no {line:?} in {:?}", self.log());
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    #[test]
    fn a_prompt_is_answered_and_a_request_waits_for_the_person() {
        let mut b = Bench::new(true);
        b.start(None);
        b.until("headless", Some(false));
        b.say("hello");
        b.until("headless", Some(true));
        b.until("headless", Some(false));
        assert!(b.said.contains(&json!({"words": "hi", "child": null})), "{:?}", b.said);

        b.say("ask first");
        while b.state["asks"] == json!([]) {
            b.next();
        }
        let ask = b.state["asks"][0]["id"].as_u64().unwrap();
        assert_eq!(b.state["asks"][0]["input"], json!({"command": "rm it"}));
        let yes = SessionVerb::Answer { ask, allow: true, picked: Vec::new() };
        b.verb(yes.clone()).unwrap();
        b.until("headless", Some(false));
        assert_eq!(b.state["asks"], json!([]));
        assert_eq!(b.verb(yes), Err("no_ask".into()), "one answer each");
        let answered = b.log().into_iter().find(|l| l.starts_with("answered")).unwrap();
        assert!(answered.contains("\"y\""), "{answered}");
    }

    #[test]
    fn nothing_runs_in_a_folder_the_app_would_ask_about() {
        let mut b = Bench::new(false);
        b.start(None);
        b.until("untrusted", Some(false));
        assert_eq!(b.log(), [""; 0]);
        // Asked again with no yes, still nothing.
        b.verb(SessionVerb::Resume).unwrap();
        assert_eq!(b.log(), [""; 0]);
        // The person's yes is the app's own record, made in its terminal.
        b.terminal();
        b.until("terminal", None);
        b.logs("terminal ");
        b.trust();
        b.until("headless", Some(false));
        assert_eq!(b.log(), ["terminal ", "terminal ends", "headless"]);
    }

    #[test]
    fn an_app_that_asks_nothing_about_the_folder_goes_on_after_its_terminal() {
        let mut b = Bench::new(false);
        b.start(None);
        b.terminal();
        b.until("terminal", None);
        b.logs("terminal ");
        b.hook("s7", "working");
        b.until("terminal", Some(true));
        b.types("quit");
        b.until("headless", Some(false));
        assert_eq!(b.state["session"], "s7", "the session begun there");
        assert_eq!(b.log(), ["terminal ", "terminal ends", "headless", "loads"]);
    }

    #[test]
    fn the_session_goes_to_the_apps_terminal_and_back_one_process_at_a_time() {
        let mut b = Bench::new(true);
        b.start(None);
        b.until("headless", Some(false));
        b.say("hello");
        b.until("headless", Some(true));
        b.until("headless", Some(false));
        b.terminal();
        b.until("terminal", Some(false));
        assert_eq!(
            b.verb(SessionVerb::Prompt { text: "x".into() }),
            Err("not_running".into()),
            "nothing is sent to it there"
        );
        b.types("a word");
        b.logs("typed a word");
        // Its hooks tell its turns: it is not taken back during one.
        b.hook("s1", "working");
        b.until("terminal", Some(true));
        assert_eq!(b.verb(SessionVerb::Back), Err("turn_runs".into()));
        b.hook("s1", "turn_ended");
        b.until("terminal", Some(false));
        b.verb(SessionVerb::Back).unwrap();
        b.until("headless", Some(false));
        let log: Vec<_> = b.log().into_iter().filter(|l| !l.starts_with("typed")).collect();
        assert_eq!(
            log,
            [
                "headless",
                "headless ends",
                "terminal --resume s1",
                "terminal ends",
                "headless",
                "loads"
            ]
        );
    }

    #[test]
    fn no_terminal_opens_during_a_turn_nor_for_a_device() {
        let mut b = Bench::new(true);
        b.start(None);
        b.until("headless", Some(false));
        b.say("stay");
        b.until("headless", Some(true));
        let open = SessionVerb::Terminal { rows: 24, cols: 80 };
        assert_eq!(b.verb(open.clone()), Err("turn_runs".into()));
        b.hello("weft-remote/1");
        assert_eq!(b.verb(open), Err("at_the_machine".into()));
    }

    #[test]
    fn an_ended_agent_is_resumed_by_its_session_and_never_held_twice() {
        let mut b = Bench::new(true);
        let pane = b.start(Some("s1"));
        b.until("headless", Some(false));
        assert_eq!(b.start(Some("s1")), pane, "the one that holds it");
        b.verb(SessionVerb::End).unwrap();
        b.until("ended", Some(false));
        b.logs("headless ends");
        assert_eq!(b.start(Some("s1")), pane);
        b.until("headless", Some(false));
        assert_eq!(b.log(), ["headless", "loads", "headless ends", "headless", "loads"]);
    }
}
