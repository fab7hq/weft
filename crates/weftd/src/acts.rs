//! The dialogs of an Eval: they type nothing. What to *say* in them is a rule
//! and lives in [`weft_core::offers`].

use weft_core::inject::Handoff;
use weft_core::offers::Asking;

/// A dialog ready to be put in front of a person.
pub struct Built {
    pub payload: Vec<u8>,
    pub how: Handoff,
    pub asking: Asking,
    /// The Eval its Stop voids.
    pub stop: Option<String>,
    /// Its yes button, when not Send.
    pub go: Option<weft_proto::Go>,
    /// What it types stays out of the dialog, whose sentence says what
    /// happens.
    pub hidden: bool,
}

/// The dialog that stops a running Eval: nothing is typed; Stop voids it.
pub fn stop(eval_id: &str, title: &str) -> Built {
    Built {
        payload: Vec::new(),
        how: Handoff::Whole,
        asking: weft_core::offers::stopping(title),
        stop: Some(eval_id.to_string()),
        go: Some(weft_proto::Go { word: "dialog.stop_eval.go".into(), warn: true }),
        hidden: false,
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
