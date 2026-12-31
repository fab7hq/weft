//! What is not settled in an item, and in which words.

use super::*;

/// What stands between a run and its end.
pub struct Left {
    pub agent: String,
    pub step: Option<String>,
    pub why: Why,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    // It may still come.
    AtWork,
    Sending,
    /// Whether its agent received it is not known.
    Unproven,
    NotSent,
    Queued,
    NeedsYou,
    // It will not.
    Failed,
    Stopped,
    OtherWords,
    Exited,
    /// Its state is one this Weft does not know.
    NotKnown,
    TakenBack,
    OverLimit,
    NeverAsked,
}

pub(super) fn may_come(why: Why) -> bool {
    use Why::*;
    matches!(why, AtWork | Sending | Unproven | NotSent | Queued | NeedsYou)
}

/// Why a run is not done, and what its lead may do of it.
pub fn said(item: &str, left: &[Left]) -> String {
    let each: Vec<String> = left
        .iter()
        .map(|l| {
            let step = l.step.as_ref().map(|s| format!(" ({s})")).unwrap_or_default();
            format!("{}{step} {}", l.agent, in_words(l.why))
        })
        .collect();
    let mut said = format!("item {item} is not done: {}.", each.join("; "));
    if left.iter().any(|l| may_come(l.why)) {
        said += " Wait for what may still come.";
    }
    if let Some(l) = left.iter().find(|l| !may_come(l.why)) {
        said += &format!(
            " Ask again what will not, or end without it: weft ready --item {item} --without {} \
             \"<what was done, and why without it>\".",
            l.agent
        );
    }
    said + &format!(
        " If it ends here: weft ready --item {item} --not-done \"<what is left, and why>\"."
    )
}

pub(super) fn in_words(why: Why) -> &'static str {
    match why {
        Why::AtWork => "is at work",
        Why::Sending => "was not said to have received its step yet",
        Why::Unproven => "may not have received its step: the person decides",
        Why::NotSent => "has its step waiting, unsent, for the person",
        Why::Queued => "has a step queued",
        Why::NeedsYou => "has a step waiting for the person's Send",
        Why::Failed => "failed its step",
        Why::Stopped => "was stopped before its report",
        Why::OtherWords => "received other words than its step",
        Why::Exited => "exited before its report",
        Why::NotKnown => "has a step of which this Weft does not know how it went",
        Why::OverLimit => "was refused its step: the item is at its limit",
        Why::NeverAsked => "is a step of every item, and was never asked",
        Why::TakenBack => "had its step taken back",
    }
}

pub fn cancelled(agent: &str, why: NotAsked) -> Value {
    json!({"agent": agent, "why": why})
}

impl Step {
    /// Whether nothing closed it: it may go on.
    pub fn unsettled(&self) -> bool {
        self.state.in_flight() || matches!(self.state, StepState::Failed | StepState::Stopped)
    }
}

impl Work {
    /// What a run's end still waits for. The lead may end it `without` an agent
    /// whose step will not come, never past one that may.
    pub fn unsettled(&self, item: &Item, without: &[String]) -> Vec<Left> {
        let steps = item.steps.iter().filter(|s| !s.replaced);
        let mut left: Vec<Left> = steps.filter_map(|s| self.of_step(s)).collect();
        let mine = |i: &Option<String>| i.as_ref() == Some(&item.id);
        let waiting = |s: &Staged, why| Left { agent: s.who(), step: Some(s.id.clone()), why };
        left.extend(self.queued.iter().filter(|q| mine(&q.item)).map(|q| waiting(q, Why::Queued)));
        left.extend(
            self.staged.iter().filter(|s| mine(&s.item)).map(|s| waiting(s, Why::NeedsYou)),
        );

        // An agent given up is every copy of it.
        let gives_up =
            |who: &str| without.iter().any(|w| w == who || who.starts_with(&format!("{w}.")));
        left.retain(|l| may_come(l.why) || !gives_up(&l.agent));
        for c in &item.cancelled {
            let agent = c["agent"].as_str().unwrap_or_default();
            if !gives_up(agent) {
                let why = match NotAsked::of(&c["why"]) {
                    NotAsked::Cancelled => Why::TakenBack,
                    NotAsked::OverLimit => Why::OverLimit,
                    NotAsked::Unknown => Why::NotKnown,
                };
                left.push(Left { agent: agent.into(), step: None, why });
            }
        }
        for step in self.folder.team.steps() {
            let asked = item.steps.iter().any(|s| s.agent == step.agent)
                || left.iter().any(|l| {
                    l.agent == step.agent || l.agent.starts_with(&format!("{}.", step.agent))
                });
            if !asked && !gives_up(&step.agent) {
                left.push(Left { agent: step.agent, step: None, why: Why::NeverAsked });
            }
        }
        left
    }

    pub(super) fn of_step(&self, s: &Step) -> Option<Left> {
        use StepState as S;
        let why = match s.state {
            S::Reported | S::Superseded => return None,
            _ if self.exited.contains(&s.pane) => Why::Exited,
            S::Delivered if s.ended() => Why::Stopped,
            S::Delivered => Why::AtWork,
            // Its subagent works on whatever words it was handed.
            S::NotTheAsk if s.native_open() => Why::AtWork,
            S::NotTheAsk => Why::OtherWords,
            S::Failed => Why::Failed,
            S::Unknown => Why::NotKnown,
            S::Stopped => Why::Stopped,
            _ if s.ended() => Why::Stopped,
            S::Sending => Why::Sending,
            S::Unproven | S::Unconfirmed => Why::Unproven,
            S::NotSent => Why::NotSent,
        };
        Some(Left { agent: s.who(), step: Some(s.id.clone()), why })
    }

    /// Whether `item` is one the person stopped: nothing of it goes, and
    /// nothing asks for it, until they resume it.
    pub fn rests(&self, item: &str) -> bool {
        self.items.iter().any(|i| i.id == item && i.state == ItemState::Stopped)
    }

    /// The same, of a waiting step.
    pub fn step_rests(&self, step: &Staged) -> bool {
        step.item.as_deref().is_some_and(|i| self.rests(i))
    }
}
