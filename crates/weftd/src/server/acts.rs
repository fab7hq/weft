//! Each act an app gave an id, done once: the same id again, from this
//! connection or a later one, is answered as the first was.

use std::collections::{HashMap, VecDeque};

use weft_proto::Call;

use super::{Answer, Session};

/// A call, by its client and its number there.
type By = (u64, u64);

/// How many acts that are over are remembered: an app asks after one as soon
/// as it is connected again.
const KEPT: usize = 512;

struct Known {
    /// The call its app follows it by now: the last that asked.
    by: By,
    /// Every call its answer goes to, while it is under way.
    waits: Vec<By>,
    over: Option<Answer>,
}

#[derive(Default)]
pub(super) struct Acts {
    known: HashMap<String, Known>,
    /// The act each call began.
    begun: HashMap<By, String>,
    /// Those that are over, the oldest first.
    over: VecDeque<String>,
}

impl Acts {
    /// What to do for a call: the call itself, to be done now, or how it is
    /// answered with nothing done. With it, the call that asked for the same
    /// act before.
    fn meet(&mut self, by: By, call: Call) -> (Result<Call, Answer>, Option<By>) {
        let (act, call) = match call {
            Call::Once { act, call } => (act, Some(*call)),
            Call::Became { act } => (act, None),
            call => return (Ok(call), None),
        };
        if let Some(known) = self.known.get_mut(&act) {
            let before = std::mem::replace(&mut known.by, by);
            let answer = known.over.clone().unwrap_or_else(|| {
                known.waits.push(by);
                Answer::Later
            });
            return (Err(answer), Some(before));
        }
        let Some(call) = call else {
            let why = format!("this Weft knows no act {act}");
            return (Err(Answer::No("unknown_act_id", why)), None);
        };
        self.known.insert(act.clone(), Known { by, waits: vec![by], over: None });
        self.begun.insert(by, act);
        (Ok(call), None)
    }

    /// A call is answered: every call its answer goes to.
    fn answered(&mut self, by: By, answer: &Answer) -> Vec<By> {
        let Some(act) = self.begun.remove(&by) else { return vec![by] };
        let Some(known) = self.known.get_mut(&act) else { return vec![by] };
        known.over = Some(answer.clone());
        let waits = std::mem::take(&mut known.waits);
        self.over.push_back(act);
        if self.over.len() > KEPT
            && let Some(oldest) = self.over.pop_front()
        {
            self.known.remove(&oldest);
        }
        waits
    }
}

impl Session {
    /// What to do for a call: the call itself, or how it is answered when its
    /// act was asked for before. A job the act began is then this call's.
    pub(super) fn meet(&mut self, by: By, call: Call) -> Result<Call, Answer> {
        let (met, before) = self.acts.meet(by, call);
        if let Some(before) = before {
            self.board.asked_again(before, by);
        }
        met
    }

    /// Answer a call, and every other that waits for the same act.
    pub(super) fn answer(&mut self, by: By, answer: Answer) {
        if matches!(answer, Answer::Later) {
            return;
        }
        for (client, call_id) in self.acts.answered(by, &answer) {
            self.clients.send_to(client, &answer.clone().line(call_id));
        }
    }
}
