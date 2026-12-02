//! An Eval held while its work's agent marks data and output: the person
//! picked "Handle with the Eval" on a large change. Weft types what the read
//! check found into the work's own agent, as it types into an agent on its
//! own ([`ReadyWait`]), and opens the Eval once that agent's turn ends. The
//! Eval's one job carries both: its first steps are the marking.

use super::typing::ReadyWait;
use super::*;

/// One Eval held for its work's agent.
pub(super) struct Marking {
    /// The work, by its root Ask.
    pub(super) work: String,
    /// The pane of the agent marking.
    pub(super) pane: u32,
    debate: crate::acts::Debate,
    /// The person's yes, answered once the Eval opens or the marking ends.
    call: (u64, u64),
    job: jobs::Handle,
    prompt: String,
    /// Until its agent may be typed into; none once typed.
    wait: Option<ReadyWait>,
}

/// The steps of an Eval's opening, after any marking.
pub(super) fn open_steps(reader: &str) -> Vec<weft_proto::JobStep> {
    vec![
        jobs::step("step.reading_change", &[], Some("files")),
        jobs::step("step.dividing", &[], None),
        jobs::step("step.preparing_readers", &[], None),
        jobs::step("step.starting_readers", &[("harness", reader)], Some("readers")),
        jobs::step("step.waiting_ready", &[("agent", reader)], Some("readers")),
    ]
}

impl Session {
    /// The person's yes to an Eval with "Handle with the Eval" picked. A
    /// change that is not large has nothing to mark: its Eval opens at once.
    pub(super) fn mark_then_eval(
        &mut self,
        (client, call_id): (u64, u64),
        at: usize,
        debate: crate::acts::Debate,
        reads: Option<Box<crate::reads::EvalReads>>,
    ) -> Answer {
        let large = |r: &crate::reads::EvalReads| {
            r.preview.as_ref().is_some_and(|p| p["large"].as_bool() == Some(true))
        };
        let Some(reads) = reads.filter(|r| large(r)) else {
            return self.evaluate((client, call_id), at, debate);
        };
        if debate.open.is_some() {
            return self.evaluate((client, call_id), at, debate);
        }
        let preview = reads.preview.clone().unwrap_or_default();
        let folder = preview["folder"]
            .as_str()
            .map(|f| (f, preview["folder_files"].as_u64().unwrap_or_default()));
        let files = preview["files"].as_u64().unwrap_or_default();
        let prompt = weft_core::skip::mark_prompt(files, folder, &reads.findings);
        let work = self.root_of(at, &debate.unit.ask_id);
        if !self.projects[at].opening.insert(work.clone()) {
            return Answer::No("opening", "This work's Eval is already opening".into());
        }
        let (pane, wait) = match self.work_agent(at, &debate.unit.ask_id) {
            Some(pane) => (pane, ReadyWait::running()),
            None => match self.start_for(client, at, &debate.unit.harness) {
                Some(pane) => (pane, ReadyWait::started()),
                None => {
                    self.projects[at].opening.remove(&work);
                    let why = format!("Weft could not start {}", debate.unit.harness);
                    return Answer::No("no_pane", why);
                }
            },
        };
        let harness = self.projects[at].slot(pane).map(|s| s.map.harness.clone());
        let agent = self.harness_title(at, harness.as_deref().unwrap_or(&debate.unit.harness));
        let reader = debate.stage.harness_of("read").to_string();
        let mut steps = vec![
            jobs::step("step.asked_agent", &[("agent", &agent)], None),
            jobs::step("step.marking", &[], None),
        ];
        steps.extend(open_steps(&self.harness_title(at, &reader)));
        let on = weft_proto::JobOn {
            work: Some(work.clone()),
            ask: Some(debate.unit.ask_id.clone()),
            pane: Some(pane),
            harness: Some(reader),
            ..Default::default()
        };
        let job = self.jobs.begin("eval_open", on, Some(at), Some((client, call_id)), steps);
        job.now(0);
        let call = (client, call_id);
        let marking = Marking { work, pane, debate, call, job, prompt, wait: Some(wait) };
        self.projects[at].marking.push(marking);
        self.type_marks(at);
        Answer::Later
    }

    /// The pane of the agent that did the work: the one that holds the
    /// session its latest Ask arrived in, if it still runs.
    fn work_agent(&mut self, at: usize, ask: &str) -> Option<u32> {
        let p = &mut self.projects[at];
        let units = p.ledger.units();
        let work = weft_core::work::work(&units, &p.ledger.record());
        let open = work.of_ask(ask).map(|u| u.open.clone()).unwrap_or_else(|| vec![ask.into()]);
        let mut arrived: Vec<_> = units
            .iter()
            .filter(|u| open.contains(&u.ask_id))
            .filter_map(|u| Some((u.asked_at.as_str(), u.arrived.as_ref()?.session.as_str())))
            .collect();
        arrived.sort_by(|a, b| b.0.cmp(a.0));
        arrived.into_iter().find_map(|(_, session)| {
            p.panes
                .iter_mut()
                .filter(|s| s.judge.is_none())
                .find(|s| s.map.session.as_ref().is_some_and(|b| b.session == session))
                .and_then(|s| s.pane.running().then_some(s.map.pane))
        })
    }

    /// Type each held Eval's prompt whose agent may be typed into now; one
    /// whose pane went ends, and its Eval is not opened.
    pub(super) fn type_marks(&mut self, at: usize) {
        for i in (0..self.projects[at].marking.len()).rev() {
            let pane = self.projects[at].marking[i].pane;
            let running = self.projects[at].slot(pane).is_some_and(|s| s.pane.running());
            if !running {
                let why = "the agent marking data and output stopped; the Eval was not opened";
                self.end_marking(at, i, why.into());
                continue;
            }
            if self.projects[at].marking[i].wait.is_none() {
                continue;
            }
            let signs = self.signs(at, pane);
            let p = &mut self.projects[at];
            let slot = p.panes.iter().find(|s| s.map.pane == pane).map(|s| &s.pane);
            let m = &mut p.marking[i];
            if !m.wait.as_mut().is_some_and(|w| w.over(signs, slot)) {
                continue;
            }
            m.wait = None;
            let prompt = m.prompt.clone();
            if let Answer::No(_, why) = self.say(at, pane, prompt) {
                self.end_marking(at, i, why);
                continue;
            }
            self.projects[at].marking[i].job.to("step.marking");
        }
    }

    /// A turn ended in `pane`: the Eval held for its marking opens, with
    /// what its agent wrote.
    pub(super) fn mark_turn_ended(&mut self, at: usize, pane: u32) {
        let p = &mut self.projects[at];
        let Some(i) = p.marking.iter().position(|m| m.pane == pane && m.wait.is_none()) else {
            return;
        };
        let m = p.marking.remove(i);
        // Its opening is the Eval's now: it holds the work while it opens.
        p.opening.remove(&m.work);
        let _ = self.evaluate_with(m.call, at, m.debate, Some(m.job));
    }

    /// The person dropped the Eval held for `work`; its agent's turn goes on.
    pub(super) fn cancel_marking(&mut self, at: usize, work: &str) -> Answer {
        let Some(i) = self.projects[at].marking.iter().position(|m| m.work == work) else {
            return Answer::No("gone", "no Eval of that work is waiting".into());
        };
        let m = self.projects[at].marking.remove(i);
        self.projects[at].opening.remove(&m.work);
        self.end_job(&m.job, Ok(()));
        let (client, call_id) = m.call;
        self.clients.send_to(client, &Answer::nothing().line(call_id));
        Answer::nothing()
    }

    /// A held Eval that cannot open: its job says why, and its yes is
    /// answered with it.
    fn end_marking(&mut self, at: usize, i: usize, why: String) {
        let m = self.projects[at].marking.remove(i);
        self.projects[at].opening.remove(&m.work);
        self.end_job(&m.job, Err(why.clone()));
        let (client, call_id) = m.call;
        self.clients.send_to(client, &Answer::No("not_marked", why).line(call_id));
    }
}
