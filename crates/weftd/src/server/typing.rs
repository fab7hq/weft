//! Typing into an agent on the person's yes: at once into the person's own
//! agent, once it has drawn into one Weft starts for it, and proven by what
//! the agent reports it received.

use super::*;

/// How long an agent Weft started must be still before it is typed into.
pub(super) const STARTED_QUIET: std::time::Duration = std::time::Duration::from_secs(1);

/// A fresh agent can take this long to say it is ready (the slowest measured
/// said so after 14.6 s): a prompt still held then says that Weft cannot
/// tell. It stays held.
pub(super) const STARTED_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Whether an agent may be typed into, by the last its harness confirmed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Sign {
    /// It is at its input.
    Ready,
    Working,
    /// It asks its person: keys typed then could answer for them.
    Asking,
    /// Nothing confirmed vouches for its input.
    #[default]
    Unknown,
}

/// When a prompt is typed into an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Typing {
    /// At once: the person's own agent, whose sends are the person's.
    Now,
    /// Into an agent Weft just started, once it is ready and drawn.
    Started,
    /// Into a running agent Weft types into on its own, once it is ready.
    Running,
}

/// A prompt Weft types on its own, held until its agent is confirmed ready:
/// no silence, screen or time stands in for that.
pub(super) struct ReadyWait {
    since: std::time::Instant,
    /// The screen when it last changed, for an agent just started: one that
    /// says it is ready may still be drawing its input. A running agent drew
    /// it long ago.
    screen: Option<(std::time::Instant, String)>,
}

impl ReadyWait {
    pub(super) fn started() -> Self {
        let now = std::time::Instant::now();
        ReadyWait { since: now, screen: Some((now, String::new())) }
    }

    pub(super) fn running() -> Self {
        ReadyWait { since: std::time::Instant::now(), screen: None }
    }

    /// Whether it may be typed into `pane` now.
    pub(super) fn over(&mut self, sign: Sign, pane: &crate::pane::Pane) -> bool {
        sign == Sign::Ready
            && self.screen.as_mut().is_none_or(|screen| {
                pane.gone_quiet(screen, STARTED_QUIET) || screen.0.elapsed() >= STARTED_QUIET
            })
    }

    /// Whether it is time to say that Weft cannot tell.
    pub(super) fn unsure(&self, sign: Sign) -> bool {
        sign == Sign::Unknown && self.since.elapsed() >= STARTED_TIMEOUT
    }
}

/// A send waiting until its agent may be typed into: see [`ReadyWait`].
pub(super) struct Starting {
    w: Waiting,
    wait: ReadyWait,
    /// It was said that Weft cannot tell whether the agent is ready.
    unsure: bool,
}

impl Starting {
    pub(super) fn is(&self, id: &str) -> bool {
        self.w.id == id
    }
}

/// How long after Enter a pane that reports nothing at all, neither the
/// prompt it received nor its turn's end, is waited for before Weft says it
/// cannot tell whether the Ask arrived (amended 2026-10-10).
pub(super) const RECEIPT_CAP: std::time::Duration = std::time::Duration::from_secs(600);

/// How long an agent has to take what Weft typed into it, its hooks saying
/// it went to work, before its opening says it was not taken: its app may
/// show something of its own (a picker, a dialog) that the typing went into.
/// Every harness's hook said so within half a second when measured.
pub(super) const TAKEN_WITHIN: std::time::Duration = std::time::Duration::from_secs(10);

/// A pane Weft opened, from when, and whether Weft has something to type
/// into it once its agent is ready.
pub(super) struct Opened {
    pub(super) since: std::time::Instant,
    pub(super) types: bool,
    /// Weft has typed it.
    pub(super) typed: bool,
}

/// How long a pane's opening is shown at most, unless a prompt waits for it.
pub(super) const OPENING_AT_MOST: std::time::Duration = std::time::Duration::from_secs(60);

/// Where a pane stands, for its opening: how long since it was opened and
/// whether Weft types into it, whether a send waits for it to be ready, how
/// long since Weft typed what its agent has not taken, and whether its agent
/// is ready or took a prompt.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct PaneNow {
    pub(super) opened: Option<(std::time::Duration, bool)>,
    pub(super) starting: bool,
    /// Weft cannot tell whether it is ready for that send.
    pub(super) unsure: bool,
    pub(super) untaken: Option<std::time::Duration>,
    pub(super) ready: bool,
    pub(super) took: bool,
    pub(super) typed: bool,
}

/// What a pane shows while it opens, by its harness's title: started, ready,
/// typed, taken, each a step as a job's; or, opened or not, what Weft typed
/// and its agent never took. None once it has opened.
pub(super) fn opening(pane: u32, title: &str, now: PaneNow) -> Option<weft_proto::Opening> {
    use weft_proto::StepState::{Done, Next, Now};
    let stuck = now.untaken.is_some_and(|u| u >= TAKEN_WITHIN);
    // The words each step's words take: the harness started, the agent after.
    let step = |key: &str, state| {
        let name = match key {
            "step.starting" => Some("harness"),
            "step.typing_prompt" | weft_core::turns::UNKNOWN => None,
            _ => Some("agent"),
        };
        let args = name.map(|n| (n.to_string(), title.to_string())).into_iter().collect();
        weft_proto::JobStep {
            key: key.into(),
            args,
            state,
            ms: None,
            done: None,
            total: None,
            unit: None,
        }
    };
    let ready = if now.unsure { weft_core::turns::UNKNOWN } else { "step.waiting_ready" };
    let keys = ["step.starting", ready, "step.typing_prompt", "step.waiting_received"];
    let ms = |d: std::time::Duration| d.as_millis() as u64;
    let Some((age, types)) = now.opened else {
        let untaken = now.untaken.filter(|_| stuck)?;
        let steps = vec![step(keys[2], Done), step(keys[3], Now)];
        return Some(weft_proto::Opening { pane, steps, age_ms: ms(untaken), stuck });
    };
    let types = types || now.starting || now.untaken.is_some() || now.typed;
    let at = if (now.untaken.is_some() || now.typed) && !now.starting {
        3
    } else if types && !now.starting {
        2
    } else {
        1
    };
    // What Weft types is taken once typed: a pane busy before that is busy starting.
    let opened = if types { now.typed && now.untaken.is_none() && now.took } else { now.ready };
    if !stuck && (opened || (age >= OPENING_AT_MOST && !now.starting)) {
        return None;
    }
    let count = if types { 4 } else { 2 };
    let state = |i: usize| match i.cmp(&at) {
        std::cmp::Ordering::Less => Done,
        std::cmp::Ordering::Equal => Now,
        std::cmp::Ordering::Greater => Next,
    };
    let steps = (0..count).map(|i| step(keys[i], state(i))).collect();
    Some(weft_proto::Opening { pane, steps, age_ms: ms(age), stuck })
}

/// A send of an Ask, typed and submitted, waiting for what its pane reports
/// it received. Only that report, judged by RingFrame, makes it delivered.
pub(super) struct Due {
    pane: u32,
    /// The send's id, and what was typed.
    id: String,
    words: Vec<u8>,
    until: std::time::Instant,
    job: Option<jobs::Handle>,
}

impl Due {
    pub(super) fn is(&self, id: &str) -> bool {
        self.id == id
    }
}

/// One send for a pane's worker to type.
pub(super) struct Job {
    pub(super) typist: crate::pane::Typist,
    pub(super) payload: Vec<u8>,
    pub(super) how: weft_core::inject::Handoff,
    pub(super) project: usize,
    pub(super) pane: u32,
    pub(super) sends: Option<String>,
    /// The send it is, told as it goes.
    pub(super) job: Option<jobs::Handle>,
}

/// A pane's worker: it types each send in turn and says how each went.
/// Typing waits on the agent (a paste landing, a mode entered), seconds at
/// worst, so it never runs on the run loop. It ends with its pane.
fn typer(tx: Sender<Wake>) -> Sender<Job> {
    let (jobs, rx) = channel::<Job>();
    std::thread::spawn(move || {
        for j in rx {
            let typed = j.typist.inject_as(&j.payload, &j.how);
            let (project, pane, sends, job) = (j.project, j.pane, j.sends, j.job);
            let done = Wake::Typed { project, pane, typed, sends, job };
            if tx.send(done).is_err() {
                return;
            }
        }
    });
    jobs
}

impl Slot {
    /// Give this pane's worker a prompt to type; false when it ended.
    pub(super) fn hand(&mut self, job: Job, tx: Sender<Wake>) -> bool {
        self.typed_at = crate::turns::now_millis();
        self.typer.get_or_insert_with(|| typer(tx)).send(job).is_ok()
    }
}

/// Whether the prompt an agent's hook gave holds the words of this send
/// whole, its command aside: an app may report a command's words without
/// it, and wrap a long paste in marks of its own.
pub(super) fn received_whole(sent: &weft_core::signal::Sent, typed: &[u8]) -> bool {
    let typed = String::from_utf8_lossy(typed);
    let command = weft_core::inject::leading_command(typed.as_bytes()).unwrap_or_default();
    let words = typed.trim().strip_prefix(&command).unwrap_or(&typed).trim();
    let said = sent.prompt.iter().chain(sent.also.iter().map(|r| &r.text));
    said.into_iter().any(|p| p.contains(words))
}

impl Session {
    /// Whether something Weft types into this pane waits for its agent to be
    /// ready.
    pub(super) fn typing_into(&self, project: usize, pane: u32) -> bool {
        self.projects[project].starting.iter().any(|s| s.w.pane == pane)
    }

    /// Type a prompt that was said yes to. Into the person's own agent it
    /// goes at once, whatever state the agent reads as: when to send is the
    /// person's, and a harness at work queues what is typed into it. Into an
    /// agent Weft types into on its own, it goes as [`ReadyWait`] lets it.
    pub(super) fn type_it(&mut self, project: usize, w: Waiting, when: Typing) {
        if self.projects[project].agents.iter().any(|a| a.pane == w.pane) {
            return self.send_whole(project, w);
        }
        // A pane Weft opens to type into: its opening goes on until it took it.
        if let Some(opened) = self.projects[project].slot(w.pane).and_then(|s| s.opened.as_mut()) {
            opened.types = true;
        }
        let wait = match when {
            Typing::Now => return self.type_sent(project, w),
            Typing::Started => ReadyWait::started(),
            Typing::Running => ReadyWait::running(),
        };
        if let Some(job) = &w.job {
            job.to("step.waiting_ready");
        }
        self.projects[project].starting.push(Starting { w, wait, unsure: false });
        self.type_what_started(project);
    }

    /// Hand a send of Weft's own to an agent with no terminal: its queue
    /// takes it whatever the agent is at.
    fn send_whole(&mut self, project: usize, w: Waiting) {
        let text = String::from_utf8_lossy(&w.payload).into_owned();
        if let Err(e) = self.send_to(project, w.pane, (w.id.clone(), text), true) {
            let why = format!("not sent, as it cannot be kept: {e}");
            eprintln!("weft: a message to an agent is {why}");
            self.weave_step_received(project, &w.id, Err(why));
        }
    }

    /// What each pane shows while it opens, or of what its agent never took;
    /// a pane whose opening is over is opened.
    pub(super) fn openings(&mut self, at: usize) -> Vec<weft_proto::Opening> {
        let turns = self.states_of(at);
        let p = &mut self.projects[at];
        let starting: Vec<_> = p.starting.iter().map(|s| (s.w.pane, s.unsure)).collect();
        let mut shown = Vec::new();
        for (slot, turn) in p.panes.iter_mut().zip(turns) {
            if !slot.map.running {
                slot.opened = None;
                continue;
            }
            let pane = slot.map.pane;
            let now = PaneNow {
                opened: slot.opened.as_ref().map(|o| (o.since.elapsed(), o.types)),
                starting: starting.iter().any(|(p, _)| *p == pane),
                unsure: starting.contains(&(pane, true)),
                untaken: slot.untaken.map(|t| t.elapsed()),
                ready: crate::turns::may_type(turn).is_ok(),
                took: turn == Some(Turn::Working),
                typed: slot.opened.as_ref().is_some_and(|o| o.typed),
            };
            let title = p.harnesses.find(&slot.map.harness).map_or("", |h| h.title.as_str());
            let title = if title.is_empty() { slot.map.harness.as_str() } else { title };
            match opening(pane, title, now) {
                Some(o) => shown.push(o),
                None => slot.opened = None,
            }
        }
        shown
    }

    /// Type each send [`ReadyWait`] lets through now.
    pub(super) fn type_what_started(&mut self, project: usize) {
        let waiting = std::mem::take(&mut self.projects[project].starting);
        for mut s in waiting {
            let sign = self.sign(project, s.w.pane);
            // One whose process is gone takes nothing: the send says so.
            let slot = self.projects[project].slot(s.w.pane).filter(|slot| slot.map.running);
            if slot.is_none_or(|slot| s.wait.over(sign, &slot.pane)) {
                self.team_waits(project, &s.w.id, false);
                self.type_sent(project, s.w);
                continue;
            }
            if !s.unsure && s.wait.unsure(sign) {
                s.unsure = true;
                if let Some(job) = &s.w.job {
                    job.says(weft_core::turns::UNKNOWN);
                }
                self.team_waits(project, &s.w.id, true);
            }
            self.projects[project].starting.push(s);
        }
    }

    /// Whether this send still waits for its agent to be ready.
    pub(super) fn waits_to_go(&self, project: usize, id: &str) -> bool {
        self.projects[project].starting.iter().any(|s| s.is(id))
    }

    /// Whether this send was typed, and its agent has yet to say so.
    pub(super) fn awaits_receipt(&self, project: usize, id: &str) -> bool {
        self.projects[project].due.iter().any(|d| d.is(id))
    }

    pub(super) fn type_now(&mut self, project: usize, w: Waiting) {
        if self.projects[project].agents.iter().any(|a| a.pane == w.pane) {
            return self.send_whole(project, w);
        }
        self.type_sent(project, w)
    }

    fn type_sent(&mut self, project: usize, w: Waiting) {
        let tx = self.tx.clone();
        let words = w.payload.clone();
        self.own_told(project, w.pane, &String::from_utf8_lossy(&words));
        let refusal = match self.projects[project].slot(w.pane) {
            Some(slot) => {
                if let Some(job) = &w.job {
                    job.to("step.typing_prompt");
                    job.to("step.typing_request");
                }
                let job = Job {
                    typist: slot.pane.typist(),
                    payload: w.payload,
                    how: w.how,
                    project,
                    pane: w.pane,
                    sends: w.sends.clone(),
                    job: w.job.clone(),
                };
                (!slot.hand(job, tx)).then(|| "NoProcess".to_string())
            }
            None => Some("NoProcess".to_string()),
        };
        match (refusal, w.sends) {
            // Typed and submitted is not delivered: what the pane reports it
            // received says whether this was the Ask. A report that comes
            // while the worker is still typing answers it too.
            (None, Some(id)) => {
                let until = std::time::Instant::now() + RECEIPT_CAP;
                let job = w.job;
                let pane = w.pane;
                self.projects[project].due.push(Due { pane, id, words, until, job });
            }
            (None, None) => {}
            (refusal, _) => {
                if let (Some(job), Some(why)) = (&w.job, &refusal) {
                    job.end(Err(why.clone()));
                }
                self.clients
                    .broadcast(project, &Out::Injected { pane: w.pane, refusal, unrecorded: None })
            }
        }
    }

    /// A message the person wrote, typed by the pane's worker as Weft types
    /// a send: pasted, and Enter only once the pane has taken the paste. Written
    /// with its Enter in one go, or Enter a fixed moment after, a harness
    /// still taking the text reads that Enter as a new line, and the message
    /// sits unsent. A message that opens with a command has it typed, so the
    /// harness reads it as one.
    pub(super) fn say(&mut self, project: usize, pane: u32, text: String) -> Answer {
        let how = weft_core::inject::Handoff::of(&text);
        let tx = self.tx.clone();
        let Some(slot) = self.projects[project].slot(pane) else {
            return Answer::No("no_pane", "there is no such pane here".into());
        };
        let job = Job {
            typist: slot.pane.typist(),
            payload: text.into_bytes(),
            how,
            project,
            pane,
            sends: None,
            job: None,
        };
        match slot.hand(job, tx) {
            true => Answer::Ok(serde_json::json!({})),
            false => Answer::No("not_running", format!("agent {pane} is not running")),
        }
    }

    /// A pane's worker finished typing a send. One it could not type waits
    /// for no report.
    pub(super) fn typed(
        &mut self,
        project: usize,
        pane: u32,
        typed: Result<crate::pane::Attempt, weft_core::inject::Refusal>,
        sends: Option<String>,
        job: Option<jobs::Handle>,
    ) {
        let refusal = match typed {
            Err(r) => Some(format!("{r:?}")),
            Ok(_) => None,
        };
        // Typed: a send of an Ask waits for its agent to say it got it;
        // anything else is done.
        if let Some(job) = &job {
            match (&refusal, &sends) {
                (Some(why), _) => job.end(Err(why.clone())),
                (None, Some(_)) => job.to("step.waiting_received"),
                (None, None) => job.end(Ok(())),
            }
        }
        // Refused, nothing will be typed: the refusal is said, not its opening.
        if let Some(slot) = self.projects[project].slot(pane)
            && let Some(opened) = slot.opened.as_mut()
        {
            match refusal {
                None => opened.typed = true,
                Some(_) => slot.opened = None,
            }
        }
        // A judge's line is the judges' own, and no one is told of it.
        if self
            .projects
            .get(project)
            .is_some_and(|p| p.panes.iter().any(|s| s.map.pane == pane && s.judge.is_some()))
        {
            return;
        }
        // Typed into an agent not at work, which its hooks can say it took:
        // it takes it, or its person is asked. At work, it queues it.
        if refusal.is_none()
            && self.cannot_prove(project, pane).is_none()
            && self.pane_state(project, pane) != Some(Turn::Working)
            && let Some(slot) = self.projects[project].slot(pane)
        {
            slot.untaken = Some(std::time::Instant::now());
        }
        if refusal.is_some()
            && let Some(id) = sends
            && let Some(p) = self.projects.get_mut(project)
            && let Some(i) = p.due.iter().position(|d| d.pane == pane && d.id == id)
        {
            p.due.remove(i);
        }
        self.clients.broadcast(project, &Out::Injected { pane, refusal, unrecorded: None });
    }

    /// When this signal is the next prompt a pane received since Weft sent
    /// it one, whether it is that one. Weft presses no key to stop the agent
    /// at another, and never sends again on its own. True when a send waited
    /// for it.
    pub(super) fn answers_a_send(&mut self, at: usize, sent: &weft_core::signal::Sent) -> bool {
        let Some(pane) = sent.pane else { return false };
        if sent.forward.as_deref() != Some("prompt") || sent.prompt.is_none() {
            return false;
        }
        let due = &mut self.projects[at].due;
        let Some(i) = due.iter().position(|d| d.pane == pane) else { return false };
        let Due { id, words, job, .. } = due.remove(i);
        let ours = received_whole(sent, &words);
        if let Some(job) = &job {
            self.end_job(job, if ours { Ok(()) } else { Err("NotTheSend".into()) });
        }
        self.weave_step_received(at, &id, Ok(ours));
        if !ours {
            let refusal = Some("NotTheSend".into());
            self.clients.broadcast(at, &Out::Injected { pane, refusal, unrecorded: None });
        }
        true
    }

    /// A pane whose turn ended with no prompt received since Weft's send:
    /// Weft cannot tell whether the Ask arrived. No retry.
    pub(super) fn received_nothing(&mut self, project: usize, pane: u32) {
        let due = &mut self.projects[project].due;
        if let Some(i) = due.iter().position(|d| d.pane == pane) {
            if let Some(job) = due.remove(i).job {
                job.end(Err("NoReceipt".into()));
            }
            let said = Out::Injected { pane, refusal: Some("NoReceipt".into()), unrecorded: None };
            self.clients.broadcast(project, &said);
        }
    }

    /// Sends whose pane reported nothing at all by the cap: Weft cannot tell
    /// whether the Ask arrived. A stall does not prove nothing was sent, so
    /// no retry.
    pub(super) fn nothing_received(&mut self, project: usize) {
        let now = std::time::Instant::now();
        // A pane that asks its person waits for them: its wait starts again.
        let panes: Vec<u32> = self.projects[project].due.iter().map(|d| d.pane).collect();
        for pane in panes {
            if self.sign(project, pane) == Sign::Asking {
                for d in self.projects[project].due.iter_mut().filter(|d| d.pane == pane) {
                    d.until = now + RECEIPT_CAP;
                }
            }
        }
        let due = std::mem::take(&mut self.projects[project].due);
        let (late, waiting): (Vec<Due>, Vec<Due>) = due.into_iter().partition(|d| now >= d.until);
        self.projects[project].due = waiting;
        for d in late {
            if let Some(job) = &d.job {
                job.end(Err("NoReceipt".into()));
            }
            // A team's step: its lead, or its person, is told.
            let why = format!(
                "no prompt reached Weft from the agent's hooks within {} minutes",
                RECEIPT_CAP.as_secs() / 60
            );
            self.weave_step_received(project, &d.id, Err(why));
            let said =
                Out::Injected { pane: d.pane, refusal: Some("NoReceipt".into()), unrecorded: None };
            self.clients.broadcast(project, &said);
        }
    }

    /// Why Weft cannot prove a send to this pane, when it cannot: its
    /// harness file does not say where the prompt it received is.
    pub(super) fn cannot_prove(&mut self, at: usize, pane: u32) -> Option<String> {
        let name = self.projects[at].slot(pane)?.map.harness.clone();
        self.cannot_prove_in(at, &name)
    }

    /// A harness's title as people read it, or its name when no harness file
    /// has it.
    pub(super) fn harness_title(&self, at: usize, name: &str) -> String {
        self.projects[at].harnesses.find(name).map_or(name, |h| h.title.as_str()).to_string()
    }

    /// The same, for a harness by name, before any agent of it is started.
    pub(super) fn cannot_prove_in(&self, at: usize, name: &str) -> Option<String> {
        let harness = self.projects[at].harnesses.find(name);
        if harness.and_then(|h| h.signal.as_ref()).is_some_and(|s| s.prompt.is_some()) {
            return None;
        }
        let title = harness.map_or(name, |h| h.title.as_str());
        Some(weft_core::words::fill("send.no_prompt", &[("harness", title)]))
    }

    /// Put a built prompt in front of everyone watching, and answer with its id.
    pub(super) fn stage(&mut self, at: usize, pane: u32, built: crate::acts::Built) -> Answer {
        let id = format!("pnd_{}", self.next_pending);
        self.next_pending += 1;
        let (what, why) = (built.asking.what, built.asking.why.join("\n"));
        let shown = if built.hidden { Vec::new() } else { built.payload.clone() };
        let message = Out::Pending {
            id: id.clone(),
            pane,
            what: what.clone(),
            why: why.clone(),
            payload: shown,
            go: built.go.clone(),
        };
        self.projects[at].waiting.push(Waiting {
            id: id.clone(),
            pane,
            what,
            why,
            payload: built.payload,
            how: built.how,
            sends: None,
            stop: built.stop,
            go: built.go,
            hidden: built.hidden,
            job: None,
        });
        self.clients.broadcast(at, &message);
        Answer::Ok(serde_json::json!({"pending": id}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A send arrived when the words the agent's app reports hold it whole:
    /// with its command, without it, or inside a paste's marks.
    #[test]
    fn a_prompt_is_the_send_when_it_holds_its_words_whole() {
        let sent = |prompt: &str| weft_core::signal::Sent {
            prompt: Some(prompt.into()),
            ..Default::default()
        };
        let words = b"/goal Fix it.\n\nHand back: OK\n";
        assert!(received_whole(&sent("/goal Fix it.\n\nHand back: OK"), words));
        assert!(received_whole(&sent("Fix it.\n\nHand back: OK"), words));
        assert!(received_whole(&sent("<pasted>\nFix it.\n\nHand back: OK\n</pasted>"), words));
        assert!(!received_whole(&sent("Fix it."), words), "cut short");
        assert!(!received_whole(&sent("trust"), words));
        assert!(!received_whole(&weft_core::signal::Sent::default(), words));
    }

    /// A prompt held for its agent says that Weft cannot tell only once an
    /// agent has had time to start, and never of one at work or that asks.
    #[test]
    fn a_held_prompt_says_weft_cannot_tell_only_of_an_unknown_agent() {
        let wait = ReadyWait::started();
        assert!(!wait.unsure(Sign::Unknown), "it may still be starting");
        let since = std::time::Instant::now() - STARTED_TIMEOUT;
        let late = ReadyWait { since, screen: None };
        assert!(late.unsure(Sign::Unknown));
        for known in [Sign::Working, Sign::Asking, Sign::Ready] {
            assert!(!late.unsure(known), "{known:?}");
        }
    }

    /// A pane Weft opens to type into goes through four steps: started,
    /// ready, typed, taken; it has opened once its agent took it. One it has
    /// nothing to type into has opened once its agent is ready. What its
    /// agent never took is stuck, opened or not; the rest of a pane already
    /// open shows nothing.
    #[test]
    fn a_pane_opens_through_its_steps_until_its_agent_took_what_weft_typed() {
        use weft_proto::StepState::{Done, Next, Now};
        let s = |n: u64| std::time::Duration::from_secs(n);
        let shown = |now: PaneNow| {
            opening(3, "Codex", now).map(|o| {
                let states: Vec<_> = o.steps.iter().map(|s| s.state).collect();
                (states, o.stuck)
            })
        };
        let typing = |age| PaneNow { opened: Some((s(age), true)), ..Default::default() };
        let ready = PaneNow { starting: true, ..typing(2) };
        assert_eq!(shown(ready), Some((vec![Done, Now, Next, Next], false)), "waiting, ready");
        assert_eq!(shown(typing(4)), Some((vec![Done, Done, Now, Next], false)), "typing");
        let sent = PaneNow { untaken: Some(s(1)), ..typing(5) };
        assert_eq!(shown(sent), Some((vec![Done, Done, Done, Now], false)), "waiting, taken");
        let stuck = PaneNow { untaken: Some(TAKEN_WITHIN), ..typing(15) };
        assert_eq!(shown(stuck), Some((vec![Done, Done, Done, Now], true)), "never taken");
        let typed = PaneNow { typed: true, ..typing(6) };
        assert_eq!(shown(PaneNow { took: true, ..typed }), None, "took it: opened");
        // Working before Weft typed is its own start, not what Weft typed.
        let busy = PaneNow { took: true, ..typing(6) };
        assert_eq!(shown(busy), Some((vec![Done, Done, Now, Next], false)), "not typed yet");
        // A reader's line, typed, has no receipt to wait on: it is taken once it works.
        let read = PaneNow { typed: true, ..typing(6) };
        assert_eq!(shown(read), Some((vec![Done, Done, Done, Now], false)), "typed: taken?");
        assert_eq!(shown(PaneNow { took: true, ..read }), None, "it works: opened");
        assert_eq!(shown(typing(61)), None, "never shown for ever");
        let held = PaneNow { starting: true, unsure: true, ..typing(61) };
        assert_eq!(shown(held), Some((vec![Done, Now, Next, Next], false)), "a prompt waits");
        let words = opening(3, "Codex", held).unwrap().steps;
        assert_eq!((words[1].key.as_str(), words[1].args.len()), ("not_ready.unknown", 0));

        let bare = |age| PaneNow { opened: Some((s(age), false)), ..Default::default() };
        assert_eq!(shown(bare(1)), Some((vec![Done, Now], false)), "nothing to type: ready?");
        assert_eq!(shown(PaneNow { ready: true, ..bare(3) }), None, "ready: opened");

        assert_eq!(shown(PaneNow { untaken: Some(s(2)), ..Default::default() }), None);
        let late = PaneNow { untaken: Some(TAKEN_WITHIN), ..Default::default() };
        assert_eq!(shown(late), Some((vec![Done, Now], true)), "opened long ago, never taken");
        let words = opening(3, "Codex", ready).unwrap().steps;
        assert_eq!(words[0].args.get("harness").map(String::as_str), Some("Codex"));
        assert_eq!(words[1].args.get("agent").map(String::as_str), Some("Codex"));
        assert!(words[2].args.is_empty());
    }
}
