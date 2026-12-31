//! The Eval line of each session: what there is to check since its last Eval,
//! counted as an Eval would read it, off the run loop, each time a turn ends
//! or the record moves.

use weft_core::eval_line::{EvalLine, line};

use super::{Session, Wake};

#[derive(Default)]
pub(super) struct EvalLineOf {
    /// The session's unit of work, once it has done something.
    pub unit: Option<String>,
    /// None while it is not known yet.
    line: Option<EvalLine>,
    /// Only the latest count is taken.
    count: u64,
    /// How often the record had moved by then.
    moves: u64,
}

impl EvalLineOf {
    /// The line as it stands while its turn runs, or not.
    pub(super) fn shown(&self, works: bool) -> Option<EvalLine> {
        match &self.line {
            Some(EvalLine::Reading { .. }) => self.line.clone(),
            _ if works => Some(EvalLine::Works),
            line => line.clone(),
        }
    }
}

impl Session {
    /// Count what the session in this pane has for an Eval, and say its line
    /// when that is known.
    pub(super) fn count_for_eval(&mut self, at: usize, pane: u32) {
        let (unit, moves) = (self.unit_here(at, pane), self.projects[at].ledger.moves());
        let agent = self.projects[at].roster.agents.iter_mut().find(|a| a.pane == pane);
        let Some(of) = agent.filter(|a| a.judge.is_none()).map(|a| &mut a.eval_line) else {
            return;
        };
        (of.unit, of.moves, of.count) = (unit.clone(), moves, of.count + 1);
        let Some(unit) = unit else {
            of.line = Some(EvalLine::Nothing);
            return;
        };
        let count = of.count;
        let (root, transcripts) = (self.projects[at].root.clone(), self.reads(at).files());
        let (watch, tx) = (self.own.watch.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let read = watch.ask(move |units| {
                (units.works(&unit), crate::review::of(units, &unit, &transcripts))
            });
            let (works, unit) = read.unwrap_or_default();
            let files = unit.map_or(Some(0), |unit| {
                let review = crate::ringframe::review_status(&root, &unit).ok()?;
                Some(review["to_read"]["files"].as_u64()? as usize)
            });
            let _ = tx.send(Wake::ToRead { project: at, pane, count, works, files });
        });
    }

    pub(super) fn counted_for_eval(
        &mut self,
        (at, pane, count): (usize, u32, u64),
        works: bool,
        files: Option<usize>,
    ) {
        let record = self.projects[at].ledger.record();
        let Some(a) = self.projects[at].roster.agents.iter_mut().find(|a| a.pane == pane) else {
            return;
        };
        let of = &mut a.eval_line;
        let Some(unit) = of.unit.as_ref().filter(|_| of.count == count) else { return };
        let now = files.map(|files| line(&record, &format!("session:{unit}"), files));
        let reads = matches!(now, Some(EvalLine::Reading { .. }));
        let now = if works && !reads { Some(EvalLine::Works) } else { now };
        if std::mem::replace(&mut of.line, now.clone()) != now {
            self.tell_agent(at, pane);
        }
    }

    /// The record moved: an Eval may have opened, completed or stopped.
    pub(super) fn eval_lines_follow(&mut self, at: usize) {
        let p = &self.projects[at];
        let moves = p.ledger.moves();
        let behind = p.roster.agents.iter().filter(|a| a.eval_line.moves != moves);
        let behind: Vec<u32> = behind.filter(|a| a.judge.is_none()).map(|a| a.pane).collect();
        for pane in behind {
            self.count_for_eval(at, pane);
        }
    }
}
