//! Undo, which a rejected Eval offers: one dialog, then one message to the
//! session whose work it is, where the person can watch it. Weft runs no Git
//! itself.

use weft_core::after_seal::{self, Commit};

use super::*;

impl Session {
    /// The session whose rejected work this Eval read, what that work is
    /// called, and the commits it can go back to.
    fn rejected(&mut self, at: usize, eval: &str) -> Result<(u32, String, Vec<Commit>), Answer> {
        let (e, of) = self.eval_of(at, Some(eval))?;
        let record = self.projects[at].ledger.record();
        let sealed = record.seals.iter().rev().find(|s| s.eval.as_deref() == Some(e.id.as_str()));
        if sealed.is_none_or(|s| s.disposition != "rejected") {
            let why = "this is for work sealed as rejected".to_string();
            return Err(Answer::No("not_offered", why));
        }
        let commits = self.commits_of(at, &e.id)?;
        let session = of.unit.strip_prefix("session:").unwrap_or_default();
        let mut panes = self.projects[at].roster.agents.iter().map(|a| a.pane);
        let pane = panes.find(|p| self.unit_here(at, *p).as_deref() == Some(session));
        let pane = pane.ok_or_else(|| Answer::No("no_pane", "its session is not open".into()))?;
        Ok((pane, self.unit_title(at, &of.unit), commits))
    }

    /// Undo, as its dialog in the client picked: the session puts the code
    /// back as it was at `commit`, one of `commits`, by default where the
    /// work started. Sent at once: the dialog was the confirmation.
    pub(super) fn undo(&mut self, at: usize, eval: &str, commit: Option<&str>) -> Answer {
        let (pane, title, commits) = match self.rejected(at, eval) {
            Ok(found) => found,
            Err(no) => return no,
        };
        let picked = match commit {
            None => commits.iter().find(|c| c.start),
            Some(id) => commits.iter().find(|c| c.id == id || c.short == id),
        };
        let Some(picked) = picked else {
            let why = "that commit is not one this work can go back to";
            return Answer::No("no_commit", why.into());
        };
        self.prompt(at, pane, (after_seal::undo_request(&title, &picked.id), None), false)
    }

    /// The commits Undo offers for the rejected work this Eval read.
    pub(super) fn commits(&mut self, at: usize, eval: &str) -> Answer {
        match self.rejected(at, eval) {
            Ok((.., commits)) => Answer::Ok(serde_json::json!({ "commits": commits })),
            Err(no) => no,
        }
    }

    /// The project's commits from the one the work started on up to now,
    /// newest first. Weft only reads them.
    fn commits_of(&self, at: usize, eval: &str) -> Result<Vec<Commit>, Answer> {
        let root = &self.projects[at].root;
        let base = crate::record::started_on(root, eval);
        let Some(base) = base.filter(|b| after_seal::is_commit_id(b)) else {
            let why = "no commit is known for where this work started".to_string();
            return Err(Answer::No("no_commit", why));
        };
        let format = format!("--format={}", after_seal::LOG_FORMAT);
        let read = |args: &[&str]| crate::export::git(root, args);
        let log = read(&["log", "--first-parent", &format, &format!("{base}..HEAD")])
            .and_then(|later| Ok(later + &read(&["log", "-1", &format, &base])?))
            .map_err(|e| Answer::No("no_commit", e))?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        Ok(after_seal::commits(&log, &base, now, crate::turns::zone()))
    }
}
