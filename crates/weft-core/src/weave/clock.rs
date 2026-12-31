//! The time a trigger, a wake or a step is due.

use super::*;

pub(super) fn parse_duration(text: &str) -> Option<Duration> {
    let (number, unit) = text.split_at(text.len().checked_sub(1)?);
    let minutes = match unit {
        "m" => 1,
        "h" => 60,
        "d" => 24 * 60,
        _ => return None,
    };
    let n: u64 = number.parse().ok().filter(|n| *n > 0)?;
    Some(Duration::from_secs(n * minutes * 60))
}

/// A duration as the folder writes one: in days, hours or minutes, the
/// largest that is whole.
pub fn duration_text(d: Duration) -> String {
    let minutes = d.as_secs() / 60;
    match minutes {
        m if m > 0 && m % (24 * 60) == 0 => format!("{}d", m / (24 * 60)),
        m if m > 0 && m % 60 == 0 => format!("{}h", m / 60),
        m => format!("{m}m"),
    }
}

impl Trigger {
    /// Its next time after `now` (milliseconds), `here` being the machine's
    /// zone; none when its time, zone or days do not read.
    pub fn next(&self, now: i64, here: &TimeZone) -> Option<i64> {
        match self {
            Trigger::Every { every, .. } | Trigger::Watch { every, .. } => {
                Some(now + every.as_millis() as i64)
            }
            Trigger::At { at, zone, days, .. } => {
                let zone = match zone {
                    Some(zone) => TimeZone::get(zone).ok()?,
                    None => here.clone(),
                };
                next_at(at, &zone, days, now)
            }
        }
    }

    /// What it types into the lead, when it types words.
    pub fn say(&self) -> Option<&str> {
        match self {
            Trigger::Every { say, .. } | Trigger::At { say, .. } => Some(say),
            Trigger::Watch { .. } => None,
        }
    }
}

pub(super) const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// The first `at` ("HH:MM") after `now` in `tz` on one of `days`.
pub(super) fn next_at(at: &str, tz: &TimeZone, days: &[String], now: i64) -> Option<i64> {
    let (h, m) = at.split_once(':').filter(|(_, m)| m.len() == 2)?;
    let h = h.parse::<i8>().ok().filter(|h| (0..24).contains(h))?;
    let m = m.parse::<i8>().ok().filter(|m| (0..60).contains(m))?;
    let on: Vec<i8> = days
        .iter()
        .map(|d| DAYS.iter().position(|n| n == d).map(|i| i as i8 + 1))
        .collect::<Option<_>>()?;
    let now = jiff::Timestamp::from_millisecond(now).ok()?;
    let mut day = now.to_zoned_datetime(tz.clone()).date();
    for _ in 0..8 {
        let when = day.at(h, m, 0, 0).to_zoned_datetime(tz.clone()).ok()?.timestamp();
        if when > now && (on.is_empty() || on.contains(&day.weekday().to_monday_one_offset())) {
            return Some(when.as_millisecond());
        }
        day = day.tomorrow().ok()?;
    }
    None
}

/// When a wake is due: at the next "HH:MM" in `here`, the machine's zone,
/// the next "HH:MMZ" in UTC, or a duration (`30m`, `2h`, `1d`) from `now`.
pub fn wake_time(text: &str, now: i64, here: &TimeZone) -> Option<i64> {
    match parse_duration(text) {
        Some(d) => Some(now + d.as_millis() as i64),
        None => {
            let (clock, tz) = clock_of(text, here);
            next_at(clock, &tz, &[], now)
        }
    }
}

/// A wake's time, said in the machine's zone and in UTC:
/// "2026-12-11 15:00 -05 (20:00Z)".
pub fn wake_said(at: i64, here: &TimeZone) -> String {
    let Ok(t) = jiff::Timestamp::from_millisecond(at) else { return at.to_string() };
    let local = t.to_zoned_datetime(here.clone());
    let offset = local.offset().seconds();
    let (sign, offset) = (if offset < 0 { '-' } else { '+' }, offset.abs());
    let (h, m) = (offset / 3600, offset % 3600 / 60);
    let zone = if m == 0 { format!("{sign}{h:02}") } else { format!("{sign}{h:02}:{m:02}") };
    format!(
        "{} {zone} ({}Z)",
        local.strftime("%Y-%m-%d %H:%M"),
        t.to_zoned_datetime(TimeZone::UTC).strftime("%H:%M")
    )
}

/// Whether a wake due `at` is at the clock time `text` names, "HH:MM" in
/// `here` or "HH:MMZ" in UTC.
pub fn wake_at(at: i64, text: &str, here: &TimeZone) -> bool {
    let (clock, tz) = clock_of(text, here);
    let Ok(t) = jiff::Timestamp::from_millisecond(at) else { return false };
    t.to_zoned_datetime(tz).strftime("%H:%M").to_string() == clock
}

/// A clock time and the zone it is read in: UTC when it ends in `Z`.
pub(super) fn clock_of<'a>(text: &'a str, here: &TimeZone) -> (&'a str, TimeZone) {
    match text.strip_suffix('Z') {
        Some(clock) => (clock, TimeZone::UTC),
        None => (text, here.clone()),
    }
}

/// Which triggers are due at `now` (milliseconds), each once, with each
/// one's next time moved a period on. A trigger with no next time yet gets
/// one a period from now and is not due: starting is no trigger, and a time
/// kept from before a restart is honoured as it is.
pub fn due(
    triggers: &[Trigger],
    next: &mut Vec<Option<i64>>,
    now: i64,
    here: &TimeZone,
) -> Vec<usize> {
    next.resize(triggers.len(), None);
    let mut fired = Vec::new();
    for (i, t) in triggers.iter().enumerate() {
        match next[i] {
            Some(at) if now >= at => {
                fired.push(i);
                next[i] = t.next(now, here);
            }
            Some(_) => {}
            None => next[i] = t.next(now, here),
        }
    }
    fired
}

/// What each of the `new` triggers keeps of the `old` ones' schedule when a
/// team is changed: the next time of the trigger with the same times (its
/// words may differ), and a watch's last output and failing while it runs
/// the same command. A new trigger, or one whose times changed, starts its
/// period again.
pub fn carry_schedule(
    old: &[Trigger],
    new: &[Trigger],
    (next, last, failing): (&[Option<i64>], &[Option<String>], &[bool]),
) -> (Vec<Option<i64>>, Vec<Option<String>>, Vec<bool>) {
    let times = |t: &Trigger| match t {
        Trigger::Every { every, .. } => format!("every {every:?}"),
        Trigger::Watch { every, watch } => format!("watch {every:?} {watch}"),
        Trigger::At { at, zone, days, .. } => format!("at {at} {zone:?} {days:?}"),
    };
    let watch = |t: &Trigger| match t {
        Trigger::Watch { watch, .. } => Some(watch.clone()),
        _ => None,
    };
    let mut used = vec![false; old.len()];
    let mut out = (Vec::new(), Vec::new(), Vec::new());
    for t in new {
        // The same trigger first, then one with the same times.
        let found = (0..old.len())
            .find(|&i| !used[i] && &old[i] == t)
            .or_else(|| (0..old.len()).find(|&i| !used[i] && times(&old[i]) == times(t)));
        let Some(i) = found else {
            out.0.push(None);
            out.1.push(None);
            out.2.push(false);
            continue;
        };
        used[i] = true;
        let same_watch = watch(t).is_some() && watch(t) == watch(&old[i]);
        out.0.push(next.get(i).copied().flatten());
        out.1.push(last.get(i).cloned().flatten().filter(|_| same_watch));
        out.2.push(failing.get(i).copied().unwrap_or(false) && same_watch);
    }
    out
}
