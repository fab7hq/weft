//! The work the daemon says it is on, and what still waits for an answer.

use super::*;

impl ProjectClient {
    /// The acts sent and not answered, by their ids.
    pub fn owed_acts(&self) -> impl Iterator<Item = &String> {
        self.owed.values().filter_map(|o| o.act.as_ref())
    }

    /// Whether an act goes on: its answer is to come, or a job it began runs.
    pub fn works(&self, act: &str) -> bool {
        let is = |o: &Owed| o.act.as_deref() == Some(act);
        self.owed.values().any(is)
            || self.unsettled.iter().any(is)
            || self.sent.get(act).is_some_and(|id| self.job_of_call(*id).is_some())
    }

    /// The answer to call `id`, still to come, is for `then`: a yes that
    /// waits says what it does.
    pub fn owed_for(&mut self, id: u64, then: Then) {
        if let Some(owed) = self.owed.get_mut(&id) {
            owed.then = then;
        }
    }

    /// Whether an answer for `then` is still to come.
    pub fn owes(&self, then: &Then) -> bool {
        self.owed.values().any(|o| o.then == *then)
    }

    /// Whether any answer still to come is for something `kind` picks.
    pub fn owes_any(&self, kind: impl Fn(&Then) -> bool) -> bool {
        self.owed.values().any(|o| kind(&o.then))
    }

    /// Every answer still to come: what it is for, and since when.
    pub fn owed(&self) -> impl Iterator<Item = (&Then, Instant)> {
        self.owed.values().map(|o| (&o.then, o.since))
    }

    /// Every answer still to come, by its call: what it is for, and since
    /// when.
    pub fn owed_calls(&self) -> impl Iterator<Item = (u64, &Then, Instant)> {
        self.owed.iter().map(|(id, o)| (*id, &o.then, o.since))
    }

    /// A job as the daemon says it now: kept by its id, in the place of one
    /// that failed on the same thing. One that ended well goes, its result
    /// shown where it was; one that failed stays, and is said in the bar
    /// when no wait of this window shows it.
    pub(super) fn take_job(&mut self, mut job: Job) {
        let now = Instant::now();
        let at = match self.jobs.iter().position(|p| p.job.id == job.id) {
            Some(i) => {
                let p = &mut self.jobs[i];
                if job.call.is_none() {
                    job.call = p.job.call;
                }
                if p.failed().is_some() {
                    return;
                }
                p.job = job;
                p.got = now;
                i
            }
            None => {
                self.jobs.retain(|p| {
                    p.failed().is_none() || p.job.kind != job.kind || p.job.on != job.on
                });
                self.jobs.push(crate::waiting::Progress::of(job, now));
                self.jobs.len() - 1
            }
        };
        let p = &self.jobs[at];
        if p.job.end.as_ref().is_some_and(|e| e.ok) {
            self.jobs.remove(at);
            return;
        }
        // A refusal of this window's own call says it, where it was asked.
        let asked_here = p.job.call.is_some_and(|id| self.owed.contains_key(&id));
        if !asked_here
            && SAID_IN_THE_BAR.contains(&p.job.kind.as_str())
            && let Some(said) = p.failure()
        {
            self.jobs_failed.push(said);
        }
    }

    /// The job running that the call `id` began.
    pub fn job_of_call(&self, id: u64) -> Option<&crate::waiting::Progress> {
        self.jobs.iter().find(|p| p.running() && p.job.call == Some(id))
    }

    /// The first job running that `pick` picks.
    pub fn job(&self, pick: impl Fn(&Job) -> bool) -> Option<&crate::waiting::Progress> {
        self.jobs.iter().find(|p| p.running() && pick(&p.job))
    }

    /// The job that failed that `pick` picks, still shown.
    pub fn job_failed(&self, pick: impl Fn(&Job) -> bool) -> Option<&crate::waiting::Progress> {
        self.jobs.iter().find(|p| p.failed().is_some() && pick(&p.job))
    }

    /// The person acted again on what failed: its failure goes.
    pub fn forget_failed(&mut self, pick: impl Fn(&Job) -> bool) {
        self.jobs.retain(|p| p.failed().is_none() || !pick(&p.job));
    }

    /// The folder being made ready for RingFrame, while it is.
    pub fn preparing(&self) -> Option<&crate::waiting::Progress> {
        self.job(|j| j.kind == "prepare")
    }

    /// Whether a job runs here.
    pub fn jobs_run(&self) -> bool {
        self.jobs.iter().any(crate::waiting::Progress::running)
    }
}
