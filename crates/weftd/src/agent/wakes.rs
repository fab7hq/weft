//! The timers and schedules an agent sets with a tool of its app, where the
//! app's protocol tells the call and no more.

use serde_json::Value;

use jiff::tz::TimeZone;
use weft_core::cron::Cron;
use weft_core::headless::Wakes as How;

use super::{Event, Kind, Running, text};

pub(super) struct Wakes {
    how: Option<How>,
    set: Vec<Set>,
    /// At rest, and whether a wake alone can end that.
    rests: Option<bool>,
}

struct Set {
    is: Running,
    cron: Option<Cron>,
    /// How long after each of its times it comes: the app spreads them. None
    /// until it came once.
    late: Option<i64>,
    /// It goes on once its turn is over.
    stays: bool,
}

/// How much sooner than worked out one may be heard of.
const SLACK: i64 = 5_000;

impl Set {
    /// Its time has come; not when that is not known.
    fn due(&self, now: i64) -> bool {
        self.is.at.is_some_and(|at| at <= now + SLACK)
    }

    /// It came: when it comes again.
    fn came(&mut self, now: i64, here: &TimeZone) -> [Event; 2] {
        let cron = self.cron.as_ref();
        let late = self.late.or_else(|| Some(now - cron?.last(now, here)?));
        self.late = late;
        let next = cron.and_then(|c| c.next(now + SLACK - late.unwrap_or_default(), here));
        self.is.at = next.zip(late).map(|(at, late)| at + late);
        [Event::Woke(self.is.id.clone()), Event::Began(self.is.clone())]
    }
}

impl Wakes {
    pub(super) fn new(how: Option<How>) -> Self {
        Wakes { how, set: Vec::new(), rests: None }
    }

    /// A call of this tool, when it is the one that sets them.
    pub(super) fn called(
        &mut self,
        tool: &str,
        call: &Value,
        now: i64,
        here: &TimeZone,
    ) -> Option<Event> {
        let how = self.how.as_ref().filter(|h| h.tool == tool)?;
        let input = &call["rawInput"];
        let says = |key: &Option<String>| key.as_ref().is_some_and(|k| input[k] == true);
        let cron = input[&how.cron].as_str().and_then(Cron::of);
        // One that comes once a day or less comes within its minute.
        let sure = cron.as_ref().is_some_and(|c| !c.within_a_day()) || says(&how.exact);
        let late = sure.then_some(0);
        let at = match input[&how.seconds].as_i64() {
            Some(seconds) => Some(now + seconds * 1000),
            None => cron.as_ref().filter(|_| sure).and_then(|c| c.next(now, here)),
        };
        let id = text(&call["toolCallId"]);
        let is = Running { at, ..Running::new(id, Kind::Wake, text(&input[&how.name]), now) };
        self.set.push(Set { is: is.clone(), cron, late, stays: says(&how.stays) });
        Some(Event::Began(is))
    }

    /// The call is done: it came for the last time, or was taken back.
    pub(super) fn done(&mut self, call: &str, now: i64) -> Vec<Event> {
        let Some(at) = self.set.iter().position(|s| s.is.id == call) else { return Vec::new() };
        let set = self.set.remove(at);
        let over = Event::Over(set.is.id.clone(), None);
        if set.due(now) { vec![Event::Woke(set.is.id), over] } else { vec![over] }
    }

    /// Its turn is over, and those that do not outlive it.
    pub(super) fn turn_over(&mut self) -> Vec<Event> {
        let over = self.set.extract_if(.., |s| !s.stays);
        over.map(|s| Event::Over(s.is.id, None)).collect()
    }

    /// No turn runs. `alone`: nothing else that the agent started goes on.
    pub(super) fn rest(&mut self, alone: bool) {
        self.rests = Some(alone);
    }

    /// The agent works. From rest and with no `prompt`, a schedule can be why:
    /// the one whose time it is, or the only one when nothing else can.
    pub(super) fn works(&mut self, prompt: bool, now: i64, here: &TimeZone) -> Vec<Event> {
        let Some(alone) = self.rests.take().filter(|_| !prompt) else { return Vec::new() };
        // A timer's own call says that it came.
        let repeats = || self.set.iter().enumerate().filter(|(_, s)| s.cron.is_some());
        let due = repeats().find(|(_, s)| s.due(now)).map(|(at, _)| at);
        let only = match repeats().collect::<Vec<_>>()[..] {
            [(at, one)] if alone && one.is.at.is_none() => Some(at),
            _ => None,
        };
        let came = due.or(only).map(|at| self.set[at].came(now, here));
        came.into_iter().flatten().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const MINUTE: i64 = 60_000;
    /// 2 January 2027, 12:00 UTC.
    const NOON: i64 = 1_798_891_200_000;

    fn wakes() -> Wakes {
        let how = json!({"tool": "schedule", "name": "Prompt", "seconds": "Seconds",
            "cron": "Cron", "exact": "Exact", "stays": "Stays"});
        Wakes::new(serde_json::from_value(how).unwrap())
    }

    fn set(w: &mut Wakes, id: &str, input: Value) -> Option<i64> {
        let call = json!({"toolCallId": id, "rawInput": input});
        match w.called("schedule", &call, NOON + 10_000, &TimeZone::UTC) {
            Some(Event::Began(r)) => r.at,
            other => panic!("{other:?}"),
        }
    }

    fn next(events: &[Event]) -> Option<i64> {
        match events {
            [Event::Woke(_), Event::Began(r)] => r.at,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_time_is_told_when_it_is_known() {
        let mut w = wakes();
        assert_eq!(set(&mut w, "timer", json!({"Seconds": 60})), Some(NOON + 10_000 + MINUTE));
        let daily = json!({"Cron": "30 12 * * *"});
        assert_eq!(set(&mut w, "daily", daily), Some(NOON + 30 * MINUTE));
        let exact = json!({"Cron": "*/5 * * * *", "Exact": true});
        assert_eq!(set(&mut w, "exact", exact), Some(NOON + 5 * MINUTE));
        // The app may come anywhere in the five minutes.
        assert_eq!(set(&mut w, "spread", json!({"Cron": "*/5 * * * *"})), None);
        assert_eq!(set(&mut w, "unread", json!({"Cron": "@every 5m"})), None);
        assert_eq!(w.called("other", &Value::Null, NOON, &TimeZone::UTC), None);
    }

    #[test]
    fn a_schedule_that_is_spread_has_a_time_once_it_came() {
        let mut w = wakes();
        set(&mut w, "spread", json!({"Cron": "*/5 * * * *"}));
        w.rest(true);
        let first = NOON + 7 * MINUTE;
        let told = next(&w.works(false, first, &TimeZone::UTC));
        assert_eq!(told, Some(NOON + 12 * MINUTE));
        // Heard of a little sooner than that.
        w.rest(false);
        let again = next(&w.works(false, NOON + 12 * MINUTE - 20, &TimeZone::UTC));
        assert_eq!(again, Some(NOON + 17 * MINUTE));
    }

    #[test]
    fn what_wakes_the_agent_otherwise_is_no_schedule() {
        let mut w = wakes();
        set(&mut w, "spread", json!({"Cron": "*/5 * * * *"}));
        let none: [Event; 0] = [];
        assert_eq!(w.works(false, NOON + MINUTE, &TimeZone::UTC), none, "it did not rest");
        w.rest(true);
        assert_eq!(w.works(true, NOON + MINUTE, &TimeZone::UTC), none, "a prompt");
        w.rest(false);
        assert_eq!(w.works(false, NOON + MINUTE, &TimeZone::UTC), none, "a command may be why");
    }

    #[test]
    fn a_call_that_is_done_came_only_at_its_time() {
        let mut w = wakes();
        set(&mut w, "timer", json!({"Seconds": 60}));
        set(&mut w, "dropped", json!({"Seconds": 600}));
        let over = |id: &str| Event::Over(id.into(), None);
        let now = NOON + 10_000 + MINUTE;
        assert_eq!(w.done("timer", now), [Event::Woke("timer".into()), over("timer")]);
        assert_eq!(w.done("dropped", now), [over("dropped")]);
        assert_eq!(w.done("dropped", now), []);
    }

    #[test]
    fn only_a_standing_one_outlives_its_turn() {
        let mut w = wakes();
        set(&mut w, "turn's", json!({"Cron": "* * * * *"}));
        set(&mut w, "standing", json!({"Cron": "* * * * *", "Exact": true, "Stays": true}));
        assert_eq!(w.turn_over(), [Event::Over("turn's".into(), None)]);
        w.rest(true);
        let told = next(&w.works(false, NOON + MINUTE + 40, &TimeZone::UTC));
        assert_eq!(told, Some(NOON + 2 * MINUTE));
    }
}
