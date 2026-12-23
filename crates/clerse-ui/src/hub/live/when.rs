//! Hub times on the local calendar: the "Last active" text, the Today / This week /
//! Earlier groups of Recent, and the status pill's `m:ss` clock.
//!
//! Text and group come from the same count of local calendar days, so they always agree: a
//! minute-old canvas seen just after midnight reads "yesterday" and sits under This week.

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

/// The time zone the Hub reads days and clock times in. The default is UTC, so fixtures and tests
/// read the same on every machine; the live app passes the system's ([`Tz::system`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tz(pub TimeZone);

impl Default for Tz {
    fn default() -> Self {
        Self(TimeZone::UTC)
    }
}

impl Tz {
    /// The OS's time zone (`TZ`, else `/etc/localtime`); UTC when it cannot be found.
    pub fn system() -> Self {
        Self(TimeZone::system())
    }

    fn local(&self, at_ms: i64) -> DateTime {
        // Daemon times are unix-ms of this century: always inside jiff's range.
        let t = Timestamp::from_millisecond(at_ms).unwrap_or(Timestamp::UNIX_EPOCH);
        self.0.to_datetime(t)
    }

    /// Local calendar days from `at_ms` to `now_ms`: 0 the same day, 1 yesterday; negative for a
    /// time after now (a clock that stepped back).
    fn days_before(&self, at_ms: i64, now_ms: i64) -> i64 {
        i64::from((self.local(now_ms).date() - self.local(at_ms).date()).get_days())
    }
}

/// Recent's day groups (menu.js `whenGroup`), newest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// The local calendar day of now (and anything after it).
    Today,
    /// The six local days before today.
    ThisWeek,
    /// Seven days back and older.
    Earlier,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Group::Today => "Today",
            Group::ThisWeek => "This week",
            Group::Earlier => "Earlier",
        }
    }
}

/// The days a [`Group::ThisWeek`] spans: day 7 is Earlier (the design left day 7 open; "< 7").
const WEEK_DAYS: i64 = 7;
/// Under this many hours today reads "N h ago"; from it on, the clock time ("today 9:12").
const HOURS_AGO: i64 = 4;

pub fn group(at_ms: i64, now_ms: i64, tz: &Tz) -> Group {
    match tz.days_before(at_ms, now_ms) {
        ..=0 => Group::Today,
        d if d < WEEK_DAYS => Group::ThisWeek,
        _ => Group::Earlier,
    }
}

/// "just now", "4 min ago", "3 h ago", "today 9:12", "yesterday", "2 days ago", "Nov 25", and
/// "Nov 25 2024" for an earlier year.
pub fn last_active(at_ms: i64, now_ms: i64, tz: &Tz) -> String {
    let at = tz.local(at_ms);
    match tz.days_before(at_ms, now_ms) {
        ..=0 => match (now_ms - at_ms).max(0) / 60_000 {
            0 => "just now".into(),
            m @ 1..60 => format!("{m} min ago"),
            m if m / 60 < HOURS_AGO => format!("{} h ago", m / 60),
            _ => at.strftime("today %-H:%M").to_string(),
        },
        1 => "yesterday".into(),
        d if d < WEEK_DAYS => format!("{d} days ago"),
        _ if at.year() == tz.local(now_ms).year() => at.strftime("%b %-d").to_string(),
        _ => at.strftime("%b %-d %Y").to_string(),
    }
}

/// Since when something waits: "since 14:05", of another day "since Dec 22 23:47".
pub fn since(at_ms: i64, now_ms: i64, tz: &Tz) -> String {
    let format = match tz.days_before(at_ms, now_ms) {
        ..=0 => "since %-H:%M",
        _ => "since %b %-d %-H:%M",
    };
    tz.local(at_ms).strftime(format).to_string()
}

/// A running pill's clock (menu.js `clk`): minutes and two-digit seconds, "0:05", "1:03",
/// "75:00"; minutes are not carried into hours.
pub fn clock(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::tz::Offset;

    const MIN: i64 = 60_000;
    const HOUR: i64 = 60 * MIN;
    const DAY: i64 = 24 * HOUR;

    /// Unix-ms of a UTC wall time.
    fn utc(s: &str) -> i64 {
        s.parse::<Timestamp>().unwrap().as_millisecond()
    }

    /// Five hours behind UTC, no DST: local midnight is 05:00 UTC.
    fn minus_five() -> Tz {
        Tz(TimeZone::fixed(Offset::constant(-5)))
    }

    #[test]
    fn since_names_the_day_only_if_it_is_another() {
        let z = Tz::default();
        let now = utc("2025-12-03T14:00:00Z");
        for (at, want) in [
            ("2025-12-03T13:59:30Z", "since 13:59"),
            ("2025-12-03T00:05:00Z", "since 0:05"),
            ("2025-12-02T23:47:00Z", "since Dec 2 23:47"),
        ] {
            assert_eq!(since(utc(at), now, &z), want);
        }
        assert_eq!(
            since(utc("2025-12-03T01:00:00Z"), now, &minus_five()),
            "since Dec 2 20:00"
        );
    }

    #[test]
    fn last_active_reads_minutes_hours_the_clock_then_days_then_dates() {
        let z = Tz::default();
        // Wednesday 2025-12-03, 14:00.
        let now = utc("2025-12-03T14:00:00Z");
        for (at, want) in [
            (now, "just now"),
            (now - 59_000, "just now"),
            (now - MIN, "1 min ago"),
            (now - 59 * MIN, "59 min ago"),
            (now - HOUR, "1 h ago"),
            (now - 4 * HOUR + MIN, "3 h ago"),
            (now - 4 * HOUR, "today 10:00"),
            (utc("2025-12-03T09:12:00Z"), "today 9:12"),
            (utc("2025-12-03T00:00:00Z"), "today 0:00"),
            (utc("2025-12-02T23:59:00Z"), "yesterday"),
            (utc("2025-12-02T00:00:00Z"), "yesterday"),
            (utc("2025-12-01T23:59:00Z"), "2 days ago"),
            (utc("2025-11-27T00:00:00Z"), "6 days ago"),
            (utc("2025-11-26T23:59:00Z"), "Nov 26"),
            (utc("2025-01-05T08:00:00Z"), "Jan 5"),
            (utc("2024-12-31T08:00:00Z"), "Dec 31 2024"),
            // A time after now (the clock stepped back) is just now, not "in 3 min".
            (now + 3 * MIN, "just now"),
        ] {
            assert_eq!(last_active(at, now, &z), want, "{at}");
        }
    }

    /// Across New Year the week still counts days; only a date from the old year carries its
    /// year ("Dec 27 2025", 11 mono characters: 79 px at 12 px, inside Last active's 84 px
    /// minimum).
    #[test]
    fn a_date_from_last_year_carries_its_year() {
        let z = Tz::default();
        let now = utc("2026-01-03T14:00:00Z");
        for (at, want, group_) in [
            (utc("2026-01-02T08:00:00Z"), "yesterday", Group::ThisWeek),
            (utc("2025-12-31T08:00:00Z"), "3 days ago", Group::ThisWeek),
            (utc("2025-12-28T00:00:00Z"), "6 days ago", Group::ThisWeek),
            (utc("2025-12-27T23:59:00Z"), "Dec 27 2025", Group::Earlier),
            (utc("2025-01-03T14:00:00Z"), "Jan 3 2025", Group::Earlier),
        ] {
            assert_eq!(last_active(at, now, &z), want, "{at}");
            assert_eq!(group(at, now, &z), group_, "{at}");
        }
    }

    #[test]
    fn groups_split_at_local_midnight_and_day_seven() {
        let z = Tz::default();
        let now = utc("2025-12-03T00:05:00Z");
        for (at, want) in [
            (now + HOUR, Group::Today),
            (utc("2025-12-03T00:00:00Z"), Group::Today),
            // Ten minutes ago, but yesterday: This week, and its text says so.
            (utc("2025-12-02T23:55:00Z"), Group::ThisWeek),
            (utc("2025-11-27T00:00:00Z"), Group::ThisWeek),
            (utc("2025-11-26T23:59:59Z"), Group::Earlier),
            (now - 400 * DAY, Group::Earlier),
        ] {
            assert_eq!(group(at, now, &z), want, "{at}");
        }
        assert_eq!(
            last_active(utc("2025-12-02T23:55:00Z"), now, &z),
            "yesterday"
        );
        assert_eq!(Group::ThisWeek.label(), "This week");
    }

    /// Days and clock times are the zone's, not UTC's: at 03:00 UTC it is still the evening before
    /// five hours west.
    #[test]
    fn days_and_clock_times_follow_the_zone() {
        let now = utc("2025-12-03T14:00:00Z"); // 09:00 local
        let at = utc("2025-12-03T03:00:00Z"); // 22:00 local, the day before
        assert_eq!(last_active(at, now, &Tz::default()), "today 3:00");
        assert_eq!(last_active(at, now, &minus_five()), "yesterday");
        assert_eq!(group(at, now, &minus_five()), Group::ThisWeek);
        let at = utc("2025-12-03T05:30:00Z"); // 00:30 local
        assert_eq!(last_active(at, now, &minus_five()), "today 0:30");
    }

    /// Across a DST change each time takes its own offset: the hours before the change still read
    /// on the clock they happened on.
    #[test]
    fn a_dst_change_reads_each_time_on_its_own_offset() {
        let z = Tz(TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap());
        // 2025-03-09: clocks go from 02:00 EST to 03:00 EDT (07:00 UTC).
        let now = utc("2025-03-09T16:00:00Z"); // 12:00 EDT
        assert_eq!(
            last_active(utc("2025-03-09T06:30:00Z"), now, &z),
            "today 1:30"
        );
        assert_eq!(
            last_active(utc("2025-03-09T07:30:00Z"), now, &z),
            "today 3:30"
        );
        assert_eq!(
            last_active(utc("2025-03-09T04:59:00Z"), now, &z),
            "yesterday"
        );
    }

    #[test]
    fn the_pill_clock_is_minutes_and_seconds() {
        for (s, want) in [(0, "0:00"), (5, "0:05"), (63, "1:03"), (4500, "75:00")] {
            assert_eq!(clock(s), want);
        }
    }
}
