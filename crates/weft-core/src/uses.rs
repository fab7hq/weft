//! What a session has used: how full its conversation is, and the limits of
//! the person's plan. A part its app does not tell is left out.

use crate::session::{Limit, Session};
use crate::sessions::{clock, day, local_day};
use crate::words::{fill, word};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Use {
    pub name: String,
    pub said: String,
    /// Of 100.
    pub percent: u8,
}

/// How full its conversation is, of 100.
pub fn filled(s: &Session) -> Option<u8> {
    let c = s.context.filter(|c| c.size > 0)?;
    let percent = (c.used as f64 * 100.0 / c.size as f64).round();
    Some(percent.min(100.0) as u8)
}

/// A limit whose reset has passed is of before, and says nothing of now.
/// `offset` is the distance from UTC, in milliseconds.
pub fn uses(s: &Session, now: i64, offset: i64) -> Vec<Use> {
    let conversation = filled(s).map(|percent| Use {
        name: word("uses.conversation").into(),
        said: fill("uses.full", &[("n", &percent.to_string())]),
        percent,
    });
    let holds = |l: &&Limit| l.resets.is_none_or(|at| at > now);
    let limits = s.limits.iter().filter(holds).map(|l| {
        let n = l.percent.to_string();
        let said = match l.resets {
            Some(at) => fill("uses.resets", &[("n", &n), ("when", &resets(at, now, offset))]),
            None => fill("uses.percent", &[("n", &n)]),
        };
        Use { name: span(l.minutes), said, percent: l.percent.min(100) }
    });
    conversation.into_iter().chain(limits).collect()
}

/// The span a limit is for: `5-hour limit`, `Week`.
fn span(minutes: u32) -> String {
    const HOUR: u32 = 60;
    const DAY: u32 = 24 * HOUR;
    let of = |key, n: u32| fill(key, &[("n", &n.to_string())]);
    match minutes {
        m if m == 7 * DAY => word("uses.week").into(),
        m if m >= DAY && m % DAY == 0 => of("uses.days", m / DAY),
        m if m >= HOUR && m % HOUR == 0 => of("uses.hours", m / HOUR),
        m => of("uses.minutes", m),
    }
}

/// Today by its time, within the week by its day, else by its date.
fn resets(at: i64, now: i64, offset: i64) -> String {
    const DAYS: [&str; 7] =
        ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"];
    let on = local_day(at, offset);
    match on - local_day(now, offset) {
        0 => clock(at + offset),
        // The first day counted was a Thursday.
        1..7 => DAYS[on.rem_euclid(7) as usize].into(),
        _ => day(at, at + 2 * 24 * 60 * 60 * 1000, offset),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Context;

    #[test]
    fn each_use_is_said_as_its_app_told_it_and_what_is_over_is_left_out() {
        const HOUR: i64 = 3_600_000;
        let now = 1_767_268_800_000; // Thursday, 1 January 2026, 12:00 UTC
        let limit = |minutes, percent, resets| Limit { minutes, percent, resets };
        let s = Session {
            context: Some(Context { used: 124_400, size: 200_000 }),
            limits: vec![
                limit(300, 41, Some(now + 4 * HOUR)),
                limit(10_080, 20, Some(now + 4 * 24 * HOUR)),
                limit(43_200, 7, Some(now + 7 * 24 * HOUR)),
                limit(45, 1, None),
                limit(1_440, 99, Some(now - 1)),
            ],
            ..Session::default()
        };
        let said: Vec<_> = uses(&s, now, 0).into_iter().map(|u| (u.name, u.said)).collect();
        let is = |name: &str, said: &str| (name.to_string(), said.to_string());
        assert_eq!(
            said,
            [
                is("This conversation", "62% full"),
                is("5-hour limit", "41% · resets 16:00"),
                is("Week", "20% · resets Monday"),
                is("30-day limit", "7% · resets Jan 8"),
                is("45-minute limit", "1%"),
            ]
        );
        // Where it is a day later, the first is tomorrow's.
        assert_eq!(uses(&s, now, 9 * HOUR)[1].said, "41% · resets Friday");
        assert_eq!(uses(&Session::default(), now, 0), []);
        let empty = Session { context: Some(Context { used: 5, size: 0 }), ..Session::default() };
        assert_eq!(filled(&empty), None);
    }
}
