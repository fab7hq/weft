//! An Eval of a unit of work, a session's or a team's item's: opened on what
//! it did up to its last finished turn, read by the harness the person picks,
//! stopped, and decided on in a Seal. RingFrame keeps each at one revision.

use ringframe::api;
use weft_core::eval_stages::{self, Stage};
use weft_core::work::{Eval, Of};

use super::*;

/// The Evals of a project under way, and their judges.
#[derive(Default)]
pub(super) struct Evals {
    /// The judges of each Eval opened here.
    pub benches: Vec<super::judges::Bench>,
    /// The units whose Eval RingFrame is opening now: a second Eval of one
    /// is refused until the first has opened or failed.
    pub opening: std::collections::HashSet<String>,
    /// The sessions judges ran here, which are no agent of the person's:
    /// `.fab7/weft/judges.json`.
    pub judged: std::collections::HashSet<String>,
    /// The Evals the last Weft was judging here, with each role's harness:
    /// seated again when a window opens the project.
    pub unseated: Vec<(String, super::judges::Hosts)>,
    /// The lines the last Eval looked at offered for its own files.
    pub skip_offered: Vec<weft_core::skip::Fix>,
}

/// An Eval as it was asked for.
pub(super) struct Wanted {
    /// The unit, as RingFrame names it: `session:<id>` or `item:<id>`.
    pub unit: String,
    /// The person's request, by its own id; none for a team's setting.
    pub request: Option<String>,
    pub harness: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// An Eval on its way: for whom, and the job that tells of it.
pub(super) struct Opening {
    pub call: (u64, u64),
    pub unit: String,
    pub stage: Stage,
    pub job: jobs::Handle,
}

fn no(code: &'static str, why: impl Into<String>) -> Answer {
    Answer::No(code, why.into())
}

impl Session {
    /// Open an Eval, off the run loop: its readers start once it is open.
    pub(super) fn eval_open(&mut self, call: (u64, u64), at: usize, want: Wanted) -> Answer {
        let id = want.unit.split_once(':').map_or("", |(_, id)| id).to_string();
        let kind = if self.own.is_item(&id) { "item" } else { "session" };
        let own = self.own.harness_of(&id).filter(|_| want.unit == format!("{kind}:{id}"));
        let Some(own) = own else {
            return no("no_unit", "an Eval names the session or the item it reads");
        };
        // Asked again as it was: it is answered with the Eval it opened.
        self.projects[at].ledger.refresh();
        let record = self.projects[at].ledger.record();
        let asked = |of: &Of| of.unit == want.unit && of.request == want.request;
        let asked = |e: &&Eval| want.request.is_some() && e.of.as_ref().is_some_and(asked);
        // One already open on it is the Eval: RingFrame opens no second.
        let open = |e: &&Eval| e.open() && e.of.as_ref().is_some_and(|o| o.unit == want.unit);
        if let Some(e) = record.evals.iter().find(asked).or_else(|| record.evals.iter().find(open))
        {
            return Answer::Ok(serde_json::json!({"eval": e.id}));
        }
        let settings = match self.settings_for_eval(at) {
            Ok(settings) => settings,
            Err(held) => return held,
        };
        let routing = settings.routing();
        let stage = eval_stages::resolve(routing.eval_stages.as_ref(), routing.get("eval"), &own);
        let stage = eval_stages::picked(stage, want.harness.as_deref());
        let stage = eval_stages::on(stage, want.model.as_deref(), want.effort.as_deref());
        let stage = eval_stages::balanced(stage, |harness, model| {
            let account = self.reads_as(at, harness, &want.unit);
            let Some(offers) = self.models.of(harness, &account) else { return true };
            let efforts = offers.efforts(model.unwrap_or(&offers.model));
            efforts.is_none_or(|e| e.iter().any(|e| e.id == eval_stages::BALANCED))
        });
        if let Some(why) = self.cannot_read(at, &want.unit, &stage) {
            return why;
        }
        if self.own.runs(&id) {
            return no("works", "its turn still runs: an Eval reads finished work");
        }
        if !self.projects[at].evals.opening.insert(want.unit.clone()) {
            return no("opening", "its Eval is already opening");
        }
        // An earlier one that could not open is said no more.
        self.board.forget_failed_open(at, &want.unit);
        let reader = stage.harness_of("read").to_string();
        let on = weft_proto::JobOn {
            work: Some(want.unit.clone()),
            harness: Some(reader.clone()),
            ..Default::default()
        };
        let title = self.harness_title(at, &reader);
        let steps = vec![
            jobs::step("step.reading_change", &[], Some("files")),
            jobs::step("step.dividing", &[], None),
            jobs::step("step.preparing_readers", &[], None),
            jobs::step("step.starting_readers", &[("harness", &title)], Some("readers")),
            jobs::step("step.waiting_ready", &[("agent", &title)], Some("readers")),
        ];
        let job = self.jobs.begin("eval_open", on, Some(at), Some(call), steps);
        job.to("step.reading_change");
        let opening = Opening { call, unit: want.unit, stage, job };
        let project = &self.projects[at];
        let (root, over, tx) =
            (project.root.clone(), settings.ringframe_override(), self.tx.clone());
        let (watch, reads) = (self.own.watch.clone(), self.reads(at));
        std::thread::spawn(move || {
            // RingFrame runs in this thread: should it panic, the open still
            // ends, so the unit is no longer shown opening anywhere.
            let opened = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let project = root.clone();
                let transcripts = reads.transcripts(&watch, &id);
                let unit = watch.ask(move |units| {
                    if units.get(&id).is_none_or(|u| u.project != project) {
                        return Err(no("no_unit", "that work is not this project's"));
                    }
                    if units.works(&id) {
                        return Err(no("works", "a subagent of it still works"));
                    }
                    crate::review::of(units, &id, &transcripts)
                        .ok_or_else(|| no("nothing", "it has nothing finished to read yet"))
                });
                let unit = unit.unwrap_or_else(|| Err(no("failed", "nothing keeps its work")))?;
                let agents = eval_stages::agents(&opening.stage);
                let request =
                    want.request.as_deref().map_or(api::Request::Automatic, api::Request::Person);
                let told = |p: api::OpenProgress| open_told(&opening.job, p);
                let over = over.as_deref();
                crate::ringframe::review_open(&root, &unit, request, (agents, over), &told)
                    .map_err(ringframe_error)
            }))
            .unwrap_or_else(|_| Err(no("failed", "RingFrame stopped while opening this Eval")));
            let opening = Box::new(opening);
            let _ = tx.send(Wake::EvalOpened { project: at, opening, opened });
        });
        Answer::Later
    }

    /// Why the harnesses of this stage cannot read here, if one cannot.
    fn cannot_read(&self, at: usize, unit: &str, stage: &Stage) -> Option<Answer> {
        let p = &self.projects[at];
        stage.harnesses().into_iter().find_map(|name| {
            let Some(h) = p.known.harnesses.find(name) else {
                return Some(no("no_harness", format!("{name} is not set up here")));
            };
            let reads = self.account_of_unit(name, unit);
            let account = match self.account_for(at, h, None, reads.as_deref()) {
                Ok(account) => account,
                Err(none) => return Some(none),
            };
            let asks = crate::trust::asks(&self.accounts.run(h, &account), &p.root);
            asks.then(|| no("untrusted", format!("this folder is not trusted in {} yet", h.title)))
        })
    }

    /// RingFrame opened it, or would not.
    pub(super) fn eval_opened(
        &mut self,
        at: usize,
        Opening { call: (client, call_id), unit, stage, job }: Opening,
        opened: Result<String, Answer>,
    ) {
        self.projects[at].evals.opening.remove(&unit);
        if self.projects[at].closed || self.projects[at].closing {
            if let Ok(eval) = opened {
                self.cancel_eval(at, eval);
            }
            job.end(Err("the project closed".into()));
            return self.answer((client, call_id), Answer::closing());
        }
        let answer = match opened {
            Ok(eval_id) => {
                job.to("step.starting_readers");
                self.seat_judges(at, &eval_id, &stage, Some(job));
                Answer::Ok(serde_json::json!({"eval": eval_id}))
            }
            Err(no) => {
                let why = if let Answer::No(_, why) = &no { why.clone() } else { String::new() };
                self.end_job(&job, Err(why));
                no
            }
        };
        self.answer((client, call_id), answer);
    }

    /// An Eval a team's setting opens: once for what its item is now.
    pub(super) fn eval_on_its_own(&mut self, at: usize, item: &str) -> bool {
        let want = Wanted {
            unit: format!("item:{item}"),
            request: None,
            harness: None,
            model: None,
            effort: None,
        };
        !matches!(self.eval_open(weave::ON_ITS_OWN, at, want), Answer::No(..))
    }

    /// The Eval of a unit that this id names, as the record has it.
    pub(super) fn eval_of(&mut self, at: usize, id: Option<&str>) -> Result<(Eval, Of), Answer> {
        self.projects[at].ledger.refresh();
        let record = self.projects[at].ledger.record();
        let Some(e) = id.and_then(|id| record.evals.iter().find(|e| e.id == id)) else {
            return Err(no("no_eval", "there is no such Eval"));
        };
        // One of Asks, from before: it is there to be read.
        let of = e.of.clone().ok_or_else(Answer::unsupported)?;
        Ok((e.clone(), of))
    }

    /// Put a running Eval's Stop dialog in front of everyone watching.
    pub(super) fn stage_stop(&mut self, at: usize, eval: Option<&str>) -> Answer {
        let (e, of) = match self.eval_of(at, eval) {
            Ok(found) => found,
            Err(no) => return no,
        };
        if !e.open() {
            return no("not_running", "that Eval is not running");
        }
        let built = crate::acts::stop(&e.id, &self.unit_title(at, &of.unit));
        self.stage(at, NO_PANE, built)
    }

    /// What a unit is called: an item by its first step, a session by its
    /// first prompt, else by the agent it is of.
    pub(super) fn unit_title(&self, at: usize, unit: &str) -> String {
        let id = unit.split_once(':').map_or(unit, |(_, id)| id);
        let p = &self.projects[at];
        let item = p.teams.on.iter().flat_map(|w| &w.work.items).find(|i| i.id == id);
        let titled = item.and_then(|i| i.title().map(str::to_string)).or_else(|| {
            self.own.sessions_of(id).find_map(|(_, s)| p.roster.first_prompts.title(s))
        });
        titled.unwrap_or_else(|| {
            self.own.harness_of(id).map_or_else(|| unit.to_string(), |h| self.harness_title(at, &h))
        })
    }

    /// What a unit is called, and the harness whose work it is.
    pub(super) fn unit_named(&self, at: usize, unit: &str) -> (String, String) {
        let id = unit.split_once(':').map_or(unit, |(_, id)| id);
        (self.unit_title(at, unit), self.own.harness_of(id).unwrap_or_default())
    }

    /// Every Eval with what was decided on it, and the work from before.
    pub(super) fn past(&mut self, at: usize) -> Answer {
        self.projects[at].ledger.refresh();
        let (units, record) = (self.projects[at].ledger.units(), self.projects[at].ledger.record());
        let work = weft_core::work::work(&units, &record);
        let named = |unit: &str| {
            let (title, harness) = self.unit_named(at, unit);
            let id = unit.split_once(':').map_or(unit, |(_, id)| id);
            let team =
                self.projects[at].teams.on.iter().find(|w| w.work.items.iter().any(|i| i.id == id));
            (title, team.map_or(harness, |w| w.team().replace('-', " ")))
        };
        let past = weft_core::past::past(&work, &units, &named);
        Answer::Ok(serde_json::to_value(past).unwrap_or_default())
    }

    /// The person said Stop: the Eval is cancelled, off the run loop, and
    /// then its readers close.
    pub(super) fn stop_eval(
        &mut self,
        (client, call_id): (u64, u64),
        at: usize,
        eval_id: String,
    ) -> Answer {
        let (_, of) = match self.eval_of(at, Some(&eval_id)) {
            Ok(found) => found,
            Err(no) => return no,
        };
        let (root, tx) = (self.projects[at].root.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let why = "stopped in Weft";
            let answer = match crate::ringframe::review_cancel(&root, &eval_id, &of.revision, why) {
                Ok(()) => {
                    let did = vec![judges::Did::Done];
                    let _ = tx.send(Wake::Judged { project: at, eval_id, did, seen: None });
                    Answer::nothing()
                }
                Err(e) => ringframe_error(e),
            };
            let _ = tx.send(Wake::Answer { client, call_id, answer });
        });
        Answer::Later
    }

    /// Cancel an Eval whose project closes: nobody waits for the answer.
    pub(super) fn cancel_eval(&mut self, at: usize, eval_id: String) {
        let Ok((_, of)) = self.eval_of(at, Some(&eval_id)) else { return };
        let root = self.projects[at].root.clone();
        std::thread::spawn(move || {
            let why = "its project closed in Weft";
            if let Err(e) = crate::ringframe::review_cancel(&root, &eval_id, &of.revision, why) {
                eprintln!("weft: could not stop Eval {eval_id}: {e:?}");
            }
        });
    }

    /// The questions an Eval left for its Seal, which Eval it is, and the
    /// commit a Git note of that Seal would go on. `unit` is the Eval, or an
    /// Ask of the work it judged; work with no Eval to seal has none.
    pub(super) fn questions(&mut self, call: (u64, u64), at: usize, unit: &str) -> Answer {
        let (units, record) = (self.projects[at].ledger.units(), self.projects[at].ledger.record());
        let work = weft_core::work::work(&units, &record);
        let Some(eval) = work.eval_to_seal(unit).map(str::to_string) else {
            let git = crate::export::place(None);
            return Answer::Ok(serde_json::json!({"questions": [], "eval": null, "git": git}));
        };
        let (root, tx) = (self.projects[at].root.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let answer = match crate::ringframe::eval_questions(&root, &eval) {
                Ok(questions) => {
                    let work = crate::ringframe::review_commit(&root, &eval).ok().flatten();
                    let git = crate::export::place(work.as_ref());
                    let said =
                        serde_json::json!({"questions": questions, "eval": eval, "git": git});
                    Answer::Ok(said)
                }
                Err(e) => ringframe_error(e),
            };
            let _ = tx.send(Wake::Answer { client: call.0, call_id: call.1, answer });
        });
        Answer::Later
    }

    /// The person's decision on an Eval, at the revision it read: accepted
    /// unless they picked another. RingFrame records it; nothing is sent.
    pub(super) fn seal(
        &mut self,
        (client, call_id): (u64, u64),
        at: usize,
        eval: Option<&str>,
        (disposition, draft): (Option<&str>, Option<&weft_core::ask::Draft>),
    ) -> Answer {
        let disposition = disposition.unwrap_or("accepted").to_string();
        if !matches!(disposition.as_str(), "accepted" | "rejected" | "deferred" | "abandoned") {
            let why = "a Seal is accepted, rejected, deferred or abandoned, not ";
            return no("no_disposition", format!("{why}{disposition}"));
        }
        let (e, of) = match self.eval_of(at, eval) {
            Ok(found) => found,
            Err(no) => return no,
        };
        let reason = draft.and_then(|d| d.reason.clone());
        let answers = draft.and_then(|d| d.answers.clone());
        let git_note = draft.is_some_and(|d| d.git_note);
        let title = self.unit_title(at, &of.unit);
        let (root, tx) = (self.projects[at].root.clone(), self.tx.clone());
        let on = weft_proto::JobOn {
            work: Some(of.unit.clone()),
            eval: Some(e.id.clone()),
            ..Default::default()
        };
        let steps = vec![
            jobs::step("step.writing_decision", &[], None),
            jobs::step("step.noting_git", &[], None),
        ];
        let job = self.jobs.begin("seal", on, Some(at), Some((client, call_id)), steps);
        if !git_note {
            job.skip(1);
        }
        job.now(0);
        std::thread::spawn(move || {
            let decided = (disposition.as_str(), reason.as_deref(), answers.as_deref());
            let sealed = crate::ringframe::review_seal(&root, (&e.id, &of.revision), decided);
            let answer = match sealed {
                Ok(receipt) => {
                    // The Seal stands whether or not its note is written.
                    let note = git_note.then(|| {
                        job.now(1);
                        let work = crate::ringframe::review_commit(&root, &e.id).ok().flatten();
                        crate::export::seal(work.as_ref(), &receipt, &title, e.judged_by.as_deref())
                    });
                    job.end(Ok(()));
                    Answer::Ok(serde_json::json!({"receipt": receipt, "note": note}))
                }
                Err(e) => {
                    let crate::ringframe::Error::Refused { message, .. } = &e;
                    job.end(Err(message.clone()));
                    ringframe_error(e)
                }
            };
            let _ = tx.send(Wake::Answer { client, call_id, answer });
        });
        Answer::Later
    }
}

/// Each of RingFrame's steps in opening an Eval, and the files it read.
fn open_told(job: &jobs::Handle, p: api::OpenProgress) {
    use api::OpenStep;
    match p.step {
        OpenStep::Changes => {
            job.to("step.reading_change");
            if p.total > 0 {
                job.count(p.done as u64, Some(p.total as u64));
            }
        }
        OpenStep::Windows => job.to("step.dividing"),
        OpenStep::Brief => job.to("step.preparing_readers"),
    }
}
