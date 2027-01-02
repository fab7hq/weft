//! The next time of a schedule written in cron's five fields.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};

/// Minute, hour, day of the month, month and day of the week, each with the
/// values it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cron {
    zone: Option<TimeZone>,
    minutes: Vec<i8>,
    hours: Vec<i8>,
    days: Vec<i8>,
    months: Vec<i8>,
    weekdays: Vec<i8>,
    /// A day is right by either of the two when both are limited.
    either: bool,
}

const MONTHS: [&str; 12] =
    ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
/// No schedule waits longer than for the next 29 February.
const DAYS_AHEAD: usize = 366 * 8;

impl Cron {
    /// None for what does not read, such as `@every 5m`.
    pub fn of(text: &str) -> Option<Self> {
        let mut fields: Vec<_> = text.split_whitespace().collect();
        let zone = fields.first()?.strip_prefix("CRON_TZ=").or(fields[0].strip_prefix("TZ="));
        let zone = match zone {
            Some(name) => Some(TimeZone::get(name).ok()?),
            None => None,
        };
        if zone.is_some() {
            fields.remove(0);
        }
        let [minutes, hours, days, months, weekdays] = fields[..] else { return None };
        let mut on = values(weekdays, 0, 7, &WEEKDAYS, 0)?;
        // Sunday is 0, and 7 too.
        on.iter_mut().for_each(|d| *d %= 7);
        Some(Cron {
            zone,
            minutes: values(minutes, 0, 59, &[], 0)?,
            hours: values(hours, 0, 23, &[], 0)?,
            days: values(days, 1, 31, &[], 0)?,
            months: values(months, 1, 12, &MONTHS, 1)?,
            weekdays: on,
            either: !days.starts_with('*') && !weekdays.starts_with('*'),
        })
    }

    /// Whether it comes more than once in a day.
    pub fn within_a_day(&self) -> bool {
        self.minutes.len() * self.hours.len() > 1
    }

    /// Its first time after `now` (milliseconds), `here` being the machine's
    /// zone.
    pub fn next(&self, now: i64, here: &TimeZone) -> Option<i64> {
        let from = self.at(now, here)?;
        let days = std::iter::successors(Some(from.date()), |d| d.tomorrow().ok());
        let mut times = days.take(DAYS_AHEAD).filter(|d| self.on(*d)).flat_map(|d| self.times(d));
        times.find_map(|t| self.stamp(t, &from).filter(|at| *at > now))
    }

    /// Its last time up to `now`, no further back than the day before.
    pub fn last(&self, now: i64, here: &TimeZone) -> Option<i64> {
        let from = self.at(now, here)?;
        let days = [from.date().yesterday().ok()?, from.date()];
        let times = days.into_iter().filter(|d| self.on(*d)).flat_map(|d| self.times(d));
        times.filter_map(|t| self.stamp(t, &from)).take_while(|at| *at <= now).last()
    }

    fn at(&self, now: i64, here: &TimeZone) -> Option<ZonedDateTime> {
        let zone = self.zone.as_ref().unwrap_or(here).clone();
        Some(Timestamp::from_millisecond(now).ok()?.to_zoned_datetime(zone))
    }

    fn stamp(&self, (day, hour, minute): (Date, i8, i8), in_zone: &ZonedDateTime) -> Option<i64> {
        let at = day.at(hour, minute, 0, 0).to_zoned_datetime(in_zone.time_zone().clone()).ok()?;
        Some(at.timestamp().as_millisecond())
    }

    fn times(&self, day: Date) -> impl Iterator<Item = (Date, i8, i8)> + '_ {
        self.hours.iter().flat_map(move |h| self.minutes.iter().map(move |m| (day, *h, *m)))
    }

    fn on(&self, day: Date) -> bool {
        let of_month = self.days.contains(&day.day());
        let of_week = self.weekdays.contains(&day.weekday().to_sunday_zero_offset());
        let right = if self.either { of_month || of_week } else { of_month && of_week };
        self.months.contains(&day.month()) && right
    }
}

/// The values of one field, in order: `*`, `5`, `1-5`, `*/15`, `1-30/2`, a
/// name, or several with commas.
fn values(field: &str, low: i8, high: i8, names: &[&str], first: i8) -> Option<Vec<i8>> {
    let one = |word: &str| {
        let named = names.iter().position(|n| word.eq_ignore_ascii_case(n));
        let value = named.map(|n| n as i8 + first).or_else(|| word.parse().ok())?;
        (low..=high).contains(&value).then_some(value)
    };
    let mut all = Vec::new();
    for part in field.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => (range, Some(step.parse::<usize>().ok().filter(|s| *s > 0)?)),
            None => (part, None),
        };
        let (from, to) = match range.split_once('-') {
            Some((from, to)) => (one(from)?, one(to)?),
            None if range == "*" => (low, high),
            None => (one(range)?, if step.is_some() { high } else { one(range)? }),
        };
        if from > to {
            return None;
        }
        all.extend((from..=to).step_by(step.unwrap_or(1)));
    }
    all.sort_unstable();
    all.dedup();
    Some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(at: &str) -> i64 {
        at.parse::<Timestamp>().unwrap().as_millisecond()
    }

    #[test]
    fn the_next_time_is_the_first_after_now() {
        // A Saturday.
        let now = ms("2027-01-02T12:27:30Z");
        for (cron, next) in [
            ("* * * * *", "2027-01-02T12:28:00Z"),
            ("*/15 * * * *", "2027-01-02T12:30:00Z"),
            ("5 * * * *", "2027-01-02T13:05:00Z"),
            ("27 12 * * *", "2027-01-03T12:27:00Z"),
            ("0 9 * * 1-5", "2027-01-04T09:00:00Z"),
            ("0 9 * * MON,wed", "2027-01-04T09:00:00Z"),
            ("0 9 * * 7", "2027-01-03T09:00:00Z"),
            ("0 0 1 feb *", "2027-02-01T00:00:00Z"),
            // Both limited: either one is enough.
            ("0 9 15 * sun", "2027-01-03T09:00:00Z"),
            ("0 0 29 2 *", "2028-02-29T00:00:00Z"),
            ("TZ=Asia/Ho_Chi_Minh 0 9 * * *", "2027-01-03T02:00:00Z"),
        ] {
            let at = Cron::of(cron).and_then(|c| c.next(now, &TimeZone::UTC));
            assert_eq!(at, Some(ms(next)), "{cron}");
        }
    }

    #[test]
    fn its_last_time_is_the_one_now_belongs_to() {
        let now = ms("2027-01-02T00:10:30Z");
        for (cron, last) in [
            ("*/15 * * * *", Some("2027-01-02T00:00:00Z")),
            ("50 * * * *", Some("2027-01-01T23:50:00Z")),
            ("10 0 * * *", Some("2027-01-02T00:10:00Z")),
            ("0 0 1 6 *", None),
        ] {
            let at = Cron::of(cron).unwrap().last(now, &TimeZone::UTC);
            assert_eq!(at, last.map(ms), "{cron}");
        }
    }

    #[test]
    fn what_does_not_read_is_no_schedule() {
        for text in
            ["", "@every 5m", "* * * *", "60 * * * *", "5-1 * * * *", "*/0 * * * *", "TZ=UTC"]
        {
            assert_eq!(Cron::of(text), None, "{text}");
        }
        assert!(Cron::of("0 9 * * *").is_some_and(|c| !c.within_a_day()));
        assert!(Cron::of("0 9,17 * * *").is_some_and(|c| c.within_a_day()));
    }
}
