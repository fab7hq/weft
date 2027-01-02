//! What a session has used: how full its conversation is, and what is left of
//! the person's plan. A part its app does not tell is left out.

use crate::limits::Limit;
use crate::session::Session;
use crate::sessions::{clock, day, local_day};
use crate::words::{fill, word};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Use {
    pub name: String,
    pub said: String,
    /// How much of its bar is full, of 100: what is used of a conversation,
    /// what is left of a limit. None when that is not known.
    pub percent: Option<u8>,
}

/// The limits that some models share, under their name; under none, all do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub name: Option<String>,
    pub limits: Vec<Use>,
}

/// How full its conversation is, of 100.
pub fn filled(s: &Session) -> Option<u8> {
    let c = s.context.filter(|c| c.size > 0)?;
    let percent = (c.used as f64 * 100.0 / c.size as f64).round();
    Some(percent.min(100.0) as u8)
}

pub fn conversation(s: &Session) -> Option<Use> {
    filled(s).map(|percent| Use {
        name: word("uses.conversation").into(),
        said: fill("uses.full", &[("n", &percent.to_string())]),
        percent: Some(percent),
    })
}

/// A limit whose reset has passed is of before, and says nothing of now.
/// `offset` is the distance from UTC, in milliseconds.
pub fn limits(all: &[Limit], now: i64, offset: i64) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for l in all.iter().filter(|l| l.resets.is_none_or(|at| at > now)) {
        let one = left(l, now, offset);
        match groups.last_mut().filter(|g| g.name == l.group) {
            Some(g) => g.limits.push(one),
            None => groups.push(Group { name: l.group.clone(), limits: vec![one] }),
        }
    }
    groups
}

fn left(l: &Limit, now: i64, offset: i64) -> Use {
    let percent = l.percent.map(|used| 100 - used.min(100));
    let said = match (percent, l.count) {
        (Some(n), _) => fill("uses.left", &[("n", &n.to_string())]),
        (None, Some(n)) => fill("uses.count", &[("n", &n.to_string())]),
        (None, None) => word("uses.unknown").into(),
    };
    let said = match l.resets {
        Some(at) => fill("uses.resets", &[("said", &said), ("when", &resets(at, now, offset))]),
        None => said,
    };
    let name = match (l.minutes, &l.plan) {
        (Some(minutes), _) => span(minutes),
        (None, Some(plan)) => fill("uses.plan", &[("plan", plan)]),
        (None, None) => word("uses.limit").into(),
    };
    let name = [Some(name), l.model.clone()].into_iter().flatten().collect::<Vec<_>>();
    Use { name: name.join(" · "), said, percent }
}

/// The span a limit is for: `5-hour limit`, `Week`.
fn span(minutes: u32) -> String {
    const HOUR: u32 = 60;
    const DAY: u32 = 24 * HOUR;
    let of = |key, n: u32| fill(key, &[("n", &n.to_string())]);
    match minutes {
        m if m == 7 * DAY => word("uses.week").into(),
        m if (28 * DAY..=31 * DAY).contains(&m) => word("uses.month").into(),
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

    const HOUR: i64 = 3_600_000;
    /// Thursday, 1 January 2026, 12:00 UTC.
    const NOW: i64 = 1_767_268_800_000;

    fn limit(minutes: u32, percent: u8, resets: Option<i64>) -> Limit {
        Limit { minutes: Some(minutes), percent: Some(percent), resets, ..Limit::default() }
    }

    type Said = (Option<String>, Vec<(String, String, Option<u8>)>);

    fn said(all: &[Limit], offset: i64) -> Vec<Said> {
        let one = |u: Use| (u.name, u.said, u.percent);
        let groups = limits(all, NOW, offset).into_iter();
        groups.map(|g| (g.name, g.limits.into_iter().map(one).collect())).collect()
    }

    #[test]
    fn each_limit_is_said_by_what_is_left_and_one_that_is_over_is_left_out() {
        let all = [
            limit(300, 41, Some(NOW + 4 * HOUR)),
            limit(10_080, 20, Some(NOW + 4 * 24 * HOUR)),
            Limit { model: Some("Fable".into()), ..limit(10_080, 0, Some(NOW + 4 * 24 * HOUR)) },
            limit(43_200, 7, Some(NOW + 7 * 24 * HOUR)),
            limit(45, 100, None),
            limit(1_440, 99, Some(NOW - 1)),
            Limit { plan: Some("Free".into()), percent: Some(3), ..Limit::default() },
            Limit { count: Some(12), percent: None, ..limit(2_880, 0, None) },
            Limit { percent: None, ..limit(10_080, 0, Some(NOW + 4 * HOUR)) },
            Limit { percent: Some(1), ..Limit::default() },
        ];
        let is = |name: &str, said: &str, left| (name.to_string(), said.to_string(), left);
        let told = said(&all, 0);
        assert_eq!(
            told,
            [(
                None,
                vec![
                    is("5-hour limit", "59% left · resets 16:00", Some(59)),
                    is("Week", "80% left · resets Monday", Some(80)),
                    is("Week · Fable", "100% left · resets Monday", Some(100)),
                    is("Month", "93% left · resets Jan 8", Some(93)),
                    is("45-minute limit", "0% left", Some(0)),
                    is("Free plan", "97% left", Some(97)),
                    is("2-day limit", "12 left", None),
                    is("Week", "not known · resets 16:00", None),
                    is("Limit", "99% left", Some(99)),
                ]
            )]
        );
        // Where it is a day later, the first is tomorrow's.
        assert_eq!(said(&all, 9 * HOUR)[0].1[0].1, "59% left · resets Friday");
        assert_eq!(said(&[], 0), []);
    }

    #[test]
    fn limits_stand_under_the_models_that_share_them() {
        let of =
            |group: &str, minutes| Limit { group: Some(group.into()), ..limit(minutes, 0, None) };
        let all = [limit(300, 0, None), of("A", 300), of("A", 10_080), of("B", 300)];
        let told: Vec<_> = said(&all, 0).into_iter().map(|(g, all)| (g, all.len())).collect();
        assert_eq!(told, [(None, 1), (Some("A".into()), 2), (Some("B".into()), 1)]);
    }

    #[test]
    fn how_full_the_conversation_is_is_said_where_its_size_is_known() {
        let of =
            |used, size| Session { context: Some(Context { used, size }), ..Session::default() };
        assert_eq!(conversation(&of(124_400, 200_000)).unwrap().said, "62% full");
        assert_eq!(conversation(&of(5, 0)), None);
        assert_eq!(conversation(&Session::default()), None);
    }
}
