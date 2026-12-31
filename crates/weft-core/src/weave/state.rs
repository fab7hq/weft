//! The words a team's record and its view are kept and sent in: how an item,
//! a step, an agent or a message for the lead stands, why a step waits, what
//! a card is. A word this Weft does not know reads as not known, never as
//! another one.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

macro_rules! words {
    ($(#[$of:meta])* $name:ident { $($(#[$doc:meta])* $variant:ident = $word:literal,)+ }) => {
        $(#[$of])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
        pub enum $name {
            $($(#[$doc])* $variant,)+
            /// None, or a word another Weft wrote, that this one does not know.
            #[default]
            Unknown,
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant,)+];

            pub fn word(self) -> &'static str {
                match self {
                    $($name::$variant => $word,)+
                    $name::Unknown => "unknown",
                }
            }

            pub fn read(word: &str) -> $name {
                match word {
                    $($word => $name::$variant,)+
                    _ => $name::Unknown,
                }
            }

            /// As a saved file has it.
            pub fn of(saved: &Value) -> $name {
                saved.as_str().map_or($name::Unknown, $name::read)
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.word())
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
                to.serialize_str(self.word())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
                Ok($name::of(&Value::deserialize(from)?))
            }
        }
    };
}

words! {
    /// Where an item stands.
    ItemState {
        /// Started, and no step of it has arrived.
        Open = "open",
        /// A step arrived.
        Working = "working",
        /// Said ready for an Eval, in a run from before.
        Ready = "ready",
        /// Its lead said so, and nothing it was asked is left.
        Done = "done",
        /// It ended without what it was for.
        NotDone = "not_done",
        /// Sealed, in a run from before.
        Sealed = "sealed",
        /// The person stopped its run.
        Stopped = "stopped",
    }
}

impl ItemState {
    /// It is going on.
    pub fn open(self) -> bool {
        matches!(self, ItemState::Open | ItemState::Working)
    }
}

words! {
    /// Where a step stands.
    StepState {
        /// On its way to its agent.
        Sending = "sending",
        /// Its agent received these words.
        Delivered = "delivered",
        /// Its agent received other words.
        NotTheAsk = "not_the_ask",
        /// Whether it arrived could not be said.
        Unproven = "unproven",
        /// Its turn ended, with its report.
        Reported = "reported",
        /// Its harness ended the turn on an error.
        Failed = "failed",
        /// Its agent was given a later step, which answers it too.
        Superseded = "superseded",
        /// Its team, or its lead's session, ended before it reported.
        Stopped = "stopped",
        /// In its agent's inbox, never sent.
        NotSent = "not_sent",
        /// In its agent's inbox, sent and not confirmed.
        Unconfirmed = "unconfirmed",
    }
}

impl StepState {
    /// Nothing says yet that it arrived: it is on its way, or in its agent's
    /// inbox for the person.
    pub fn unarrived(self) -> bool {
        matches!(self, StepState::Sending | StepState::NotSent | StepState::Unconfirmed)
    }

    /// It was sent, or stands to be, and its end is still to come.
    pub fn in_flight(self) -> bool {
        self.unarrived() || matches!(self, StepState::Delivered | StepState::Unproven)
    }

    /// It ended with no report.
    pub fn lost(self) -> bool {
        matches!(self, StepState::Failed | StepState::Stopped | StepState::NotTheAsk)
    }

    /// Nothing more comes of it: it reported, or it was lost.
    pub fn ended(self) -> bool {
        self.lost() || matches!(self, StepState::Reported | StepState::Superseded)
    }

    /// Once its agent reported. The report closes it, and proves it arrived
    /// where that could not be said. One received as other words stays so:
    /// the report answers those words.
    pub fn on_report(self) -> StepState {
        match self {
            StepState::Sending | StepState::Delivered | StepState::Unproven => StepState::Reported,
            other => other,
        }
    }
}

words! {
    /// Where a message for the lead stands.
    MailState {
        Queued = "queued",
        Typed = "typed",
        /// The lead's session reported the batch it was in.
        Received = "received",
        /// Its batch was given up.
        Dropped = "dropped",
    }
}

words! {
    /// What a message for the lead is.
    MailKind {
        Report = "report",
        Trigger = "trigger",
        Watch = "watch",
        /// Weft's own words to it.
        System = "system",
    }
}

words! {
    /// Why a step has not been sent: what Weft holds it for, or what the
    /// person decides.
    Waits {
        /// As many agents work as may at once.
        AgentsAtOnce = "agents_at_once",
        /// Its own agent works.
        AtWork = "at_work",
        /// Steps before it have not reported.
        After = "after",
        /// The team is held.
        Held = "held",
        /// The team is stopping.
        Stopping = "stopping",
        /// Its agent is sent to only by the person.
        NeedsMe = "needs_me",
        /// Only the person starts work.
        StartsWork = "starts_work",
        /// The person sends each step.
        EachStep = "each_step",
        /// A step before it was lost.
        Lost = "lost",
        /// Its agent could not be started.
        NotStarted = "not_started",
    }
}

words! {
    /// What woke a team that has no lead to tell.
    Woke {
        /// Its clock: the words are the team's own.
        Trigger = "trigger",
        /// What a watch found: outside text.
        Watch = "watch",
    }
}

words! {
    /// What began an item before its lead asked a step of it.
    Began {
        /// The person's Start or Test.
        Person = "person",
        /// The team's own trigger.
        Team = "team",
    }
}

words! {
    /// Why a step an item was to have will not be asked.
    NotAsked {
        /// The person took it back.
        Cancelled = "cancelled",
        /// The item was at its limit.
        OverLimit = "over_limit",
    }
}

words! {
    /// Where an agent of a team, or one of its panes, stands.
    Stands {
        Working = "working",
        Idle = "idle",
        /// Its last step reported.
        Reported = "reported",
        /// Its app asks its person, or a step for it waits for their Send.
        WaitsForYou = "waits_for_you",
        /// Its app stopped, and stopped again once restarted.
        StoppedTwice = "stopped_twice",
        /// At work, and not heard from for as long as the team allows.
        Silent = "silent",
        Stopped = "stopped",
    }
}

words! {
    /// Why one of the agents a team runs for each of many needs the person.
    Needs {
        /// Its step failed.
        Failed = "failed",
        /// Its step may not have reached it.
        Unproven = "unproven",
        WaitsForYou = "waits_for_you",
        StoppedTwice = "stopped_twice",
        Silent = "silent",
        Stopped = "stopped",
    }
}

words! {
    /// What a row of a team is.
    RowKind {
        Lead = "lead",
        Step = "step",
        Coach = "coach",
    }
}

words! {
    /// How a row of a team stands.
    Mark {
        Working = "working",
        Reported = "reported",
        NotAsked = "not_asked",
        Idle = "idle",
        NeedsYou = "needs_you",
    }
}

words! {
    /// What a card puts in front of the person.
    CardKind {
        /// A step in its agent's inbox: never sent, or not confirmed.
        NotSent = "not_sent",
        Unconfirmed = "unconfirmed",
        /// Whether a step arrived could not be said, or other words did.
        Unproven = "unproven",
        NotTheAsk = "not_the_ask",
        Failed = "failed",
        /// An agent stopped twice.
        Exited = "exited",
        Stalled = "stalled",
        NotStarted = "not_started",
        /// An agent's app asks.
        AsksYou = "asks_you",
        LeadGone = "lead_gone",
        WatchFailed = "watch_failed",
        /// The coach offers a change.
        Proposal = "proposal",
        CoachFailed = "coach_failed",
        /// Git did not commit the team's files: no round started.
        CoachHeld = "coach_held",
        CoachOff = "coach_off",
    }
}

words! {
    /// How a run stands, as its work row says it.
    RunState {
        /// A test round that ended.
        Trial = "trial",
        /// A test round at work.
        Testing = "testing",
        Done = "done",
        NotDone = "not_done",
        Stopped = "stopped",
        Held = "held",
        NeedsYou = "needs_you",
        /// Set for a time.
        Pending = "pending",
        Working = "working",
    }
}

words! {
    /// How an agent's step on a run went, or that it has not been asked.
    GivenState {
        Working = "working",
        Failed = "failed",
        Stopped = "stopped",
        Done = "done",
        Queued = "queued",
        Waits = "waits",
    }
}

words! {
    /// What a pane does to a team: makes a new one, or changes one.
    MakingKind {
        New = "new",
        Change = "change",
    }
}

words! {
    /// A file of a team against when its pane opened.
    FileState {
        New = "new",
        Changed = "changed",
        Gone = "gone",
        Same = "same",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_state_reads_back_as_it_is_saved_and_no_other_word_is_taken_for_one() {
        fn check<T>(all: &[T], unknown: T)
        where
            T: Copy + PartialEq + std::fmt::Debug + Serialize + for<'a> Deserialize<'a>,
        {
            for state in all {
                let saved = serde_json::to_string(state).unwrap();
                assert_eq!(serde_json::from_str::<T>(&saved).unwrap(), *state, "{saved}");
            }
            for other in [r#""a_later_word""#, "null", "7", r#""""#] {
                assert_eq!(serde_json::from_str::<T>(other).unwrap(), unknown, "{other}");
            }
        }
        check(ItemState::ALL, ItemState::Unknown);
        check(StepState::ALL, StepState::Unknown);
        check(MailState::ALL, MailState::Unknown);
        check(MailKind::ALL, MailKind::Unknown);
        check(Waits::ALL, Waits::Unknown);
        check(NotAsked::ALL, NotAsked::Unknown);
        check(Stands::ALL, Stands::Unknown);
        check(Needs::ALL, Needs::Unknown);
        check(RowKind::ALL, RowKind::Unknown);
        check(Mark::ALL, Mark::Unknown);
        check(CardKind::ALL, CardKind::Unknown);
        check(RunState::ALL, RunState::Unknown);
        check(GivenState::ALL, GivenState::Unknown);
        check(MakingKind::ALL, MakingKind::Unknown);
        check(FileState::ALL, FileState::Unknown);
    }

    #[test]
    fn a_report_closes_a_step_even_one_that_could_not_be_proved() {
        for open in [StepState::Sending, StepState::Delivered, StepState::Unproven] {
            assert_eq!(open.on_report(), StepState::Reported, "{open}");
        }
        assert_eq!(StepState::NotTheAsk.on_report(), StepState::NotTheAsk);
        assert_eq!(StepState::Unknown.on_report(), StepState::Unknown);
    }
}
