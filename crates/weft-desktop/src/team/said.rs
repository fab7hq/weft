//! Times and lengths in words.

use super::*;

/// A period as the folder writes it (`10m`, `2h`, `1d`), as the screens say it.
pub fn when(every: &str) -> String {
    let (n, unit) = every.split_at(every.len().saturating_sub(1));
    match (unit, n) {
        ("m", n) => fill("team.minutes", &[("n", n)]),
        ("h", n) => fill("team.hours", &[("n", n)]),
        ("d", "1") => word("team.day").to_string(),
        ("d", n) => fill("team.days", &[("n", n)]),
        _ => every.to_string(),
    }
}

/// When a trigger comes next: in minutes within the hour, its time of day
/// within a day, else in days.
pub(crate) fn next_time(next: i64, now: i64, zone: i64) -> String {
    let n = ((next - now).max(0) + 59_999) / 60_000;
    match n {
        0..60 => fill("team.next_in", &[("n", &n.to_string())]),
        60..=1440 => fill("team.next_at", &[("time", &crate::tree_view::clock(next, zone))]),
        _ => fill("team.next_in_days", &[("n", &((n + 1439) / 1440).to_string())]),
    }
}

/// An `at` trigger as its line says it: its days, its time, its zone's city.
pub(super) fn at_said(at: &str, zone: Option<&str>, days: &[String]) -> String {
    const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    let on: Vec<usize> = days.iter().filter_map(|d| DAYS.iter().position(|n| d == n)).collect();
    let name = |i: usize| word(&format!("team.day_{}", DAYS[i])).to_string();
    let run = on.windows(2).all(|w| w[1] == w[0] + 1);
    let days = match on.as_slice() {
        [] => word("team.every_day").to_string(),
        [first, .., last] if run && on.len() >= 3 => format!("{}–{}", name(*first), name(*last)),
        _ => on.iter().map(|i| name(*i)).collect::<Vec<_>>().join(", "),
    };
    let said = fill("team.at_days", &[("days", &days), ("at", at)]);
    match zone {
        Some(zone) => {
            let city = zone.rsplit('/').next().unwrap_or(zone).replace('_', " ");
            fill("team.at_zone", &[("said", &said), ("city", &city)])
        }
        None => said,
    }
}

/// A time as a row says it, nothing when there is none.
pub(super) fn said_at(at: i64, now: i64, zone: i64) -> String {
    if at > 0 { day_time(at, now, zone) } else { String::new() }
}

pub(super) fn minutes(every: &str) -> String {
    match every.split_at(every.len().saturating_sub(1)) {
        (n, "h") => n.parse::<u64>().map_or(n.to_string(), |n| (n * 60).to_string()),
        (n, "d") => n.parse::<u64>().map_or(n.to_string(), |n| (n * 24 * 60).to_string()),
        (n, _) => n.to_string(),
    }
}

/// A time as a short duration: minutes within the hour, hours within the
/// day, else days.
pub(super) fn lasted(ms: i64) -> String {
    let n = ms.max(0) / 60_000;
    let (key, n) = match n {
        0..60 => ("team.short_minutes", n),
        60..1440 => ("team.short_hours", n / 60),
        _ => ("team.short_days", n / 1440),
    };
    fill(key, &[("n", &n.to_string())])
}

/// A day as a row says it, without its time: `Nov 28`, `Today`.
pub(super) fn day(at: i64, now: i64, zone: i64) -> String {
    let said = day_time(at, now, zone);
    said.rsplit_once(' ').map_or(said.clone(), |(d, _)| d.to_string())
}

/// Words that follow a name, as they stand on their own.
pub fn capital(said: &str) -> String {
    let mut chars = said.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}
