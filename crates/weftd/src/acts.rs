//! The dialogs of an Eval: they type nothing. What to *say* in them is a rule
//! and lives in [`weft_core::offers`].

use weft_core::inject::Handoff;
use weft_core::ledger::Unit;
use weft_core::offers::Asking;

/// A dialog ready to be put in front of a person.
pub struct Built {
    pub payload: Vec<u8>,
    pub how: Handoff,
    pub asking: Asking,
    /// The Eval its Send opens, then hands to judges.
    pub eval: Option<Debate>,
    /// The Eval its Stop voids.
    pub stop: Option<String>,
    /// Its yes button, when not Send.
    pub go: Option<weft_proto::Go>,
    /// What it types stays out of the dialog, whose sentence says what
    /// happens.
    pub hidden: bool,
    /// An Eval dialog's reads, said again when a line is written.
    pub reads: Option<Box<crate::reads::EvalReads>>,
}

/// An Eval of a unit of work, for judges in a harness once the person says
/// yes: the unit's own gathered Eval, or one RingFrame opens then.
#[derive(Debug, Clone)]
pub struct Debate {
    pub unit: Unit,
    pub stage: weft_core::eval_stages::Stage,
    pub open: Option<String>,
}

/// The dialog for an Eval: what it is of, and who checks it. Nothing is
/// typed or opened until its Send.
pub fn eval(debate: Debate, title: &str, asks: usize, judges: &str) -> Built {
    Built {
        payload: Vec::new(),
        how: Handoff::Whole,
        asking: weft_core::offers::evaluating(title, asks, judges),
        eval: Some(debate),
        stop: None,
        go: Some(weft_proto::Go { word: "act.eval".into(), warn: false }),
        hidden: false,
        reads: None,
    }
}

/// The dialog that stops a running Eval: nothing is typed; Stop voids it.
pub fn stop(eval_id: &str, title: &str) -> Built {
    Built {
        payload: Vec::new(),
        how: Handoff::Whole,
        asking: weft_core::offers::stopping(title),
        eval: None,
        stop: Some(eval_id.to_string()),
        go: Some(weft_proto::Go { word: "dialog.stop_eval.go".into(), warn: true }),
        hidden: false,
        reads: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_says_stop_eval_in_amber_and_types_nothing() {
        let built = stop("evl_1", "Build account erasure");
        let go = built.go.expect("its own button");
        assert_eq!((weft_core::words::word(&go.word), go.warn), ("Stop Eval", true));
        assert!(built.payload.is_empty());
        assert_eq!(built.stop.as_deref(), Some("evl_1"));
    }
}
