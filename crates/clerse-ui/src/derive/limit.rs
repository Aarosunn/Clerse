//! Until when an account is out of its limit, read from what its CLI said. Each has its own words, and
//! some are only there: "try again at 11:41 PM." (Codex; "at Dec 26th, 2026 3:41 PM." on another day),
//! "resets 3pm (Europe/Berlin)" or "resets Dec 26 at 3pm" (Claude), "Resets in 80h23m11s." (agy).

use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ToSpan};

/// The end of the limit that `text`, said at `said_ms`, tells of, on the clock of `tz`: "23:41", or
/// "Dec 26, 3:23" on another day than it was said. `None`: it names no time this can read.
pub(super) fn until(text: &str, said_ms: i64, tz: &TimeZone) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let said = Timestamp::from_millisecond(said_ms).ok()?;
    let end = ["try again ", "resets ", "reset "].iter().find_map(|key| {
        (lower.match_indices(key)).find_map(|(i, _)| moment(&text[i + key.len()..], said, tz))
    })?;
    let (said, end) = (tz.to_datetime(said), tz.to_datetime(end));
    let same_day = said.date() == end.date();
    let form = if same_day { "%-H:%M" } else { "%b %-d, %-H:%M" };
    Some(end.strftime(form).to_string())
}

/// The time that `rest` begins with.
fn moment(rest: &str, said: Timestamp, tz: &TimeZone) -> Option<Timestamp> {
    let rest = rest.to_ascii_lowercase();
    if let Some(span) = ["in ", "after "].iter().find_map(|w| rest.strip_prefix(w)) {
        return said.checked_add(duration(span)?).ok();
    }
    let ends = |c: char| c.is_whitespace() || c == ',';
    let mut words = rest.split(ends).filter(|w| !w.is_empty()).peekable();
    let (mut month, mut day, mut year) = (None, None, None);
    let time = loop {
        let word = words.next()?;
        if matches!(word, "at" | "on") {
            continue;
        }
        // "11:41 PM" is two words, "3pm" one.
        let half = words.peek().map(|w| w.trim_end_matches(['.', ';', ')']));
        let half = half.filter(|w| matches!(*w, "am" | "pm")).unwrap_or("");
        if let Some(time) = clock(&format!("{word}{half}")) {
            if !half.is_empty() {
                words.next();
            }
            break time;
        }
        if let Some(m) = MONTHS.iter().position(|m| word.starts_with(m)) {
            month = Some(m as i8 + 1);
            continue;
        }
        let digits = word.trim_end_matches(|c: char| !c.is_ascii_digit());
        match digits.parse::<i16>().ok()? {
            n @ 1..=31 => day = Some(n as i8),
            n if n > 2000 => year = Some(n),
            _ => return None,
        }
    };
    // A zone it names, as "(Europe/Berlin)"; else it means the clock of this machine.
    let zone = words.next().and_then(|w| w.strip_prefix('('));
    let zone = zone.and_then(|w| TimeZone::get(w.split(')').next()?).ok());
    let zone = zone.as_ref().unwrap_or(tz);
    let now = zone.to_datetime(said);
    let on = match (month, day) {
        (Some(month), Some(day)) => {
            let date = Date::new(year.unwrap_or(now.year()), month, day).ok()?;
            match year.is_none() && date < now.date() {
                true => date.checked_add(1.year()).ok()?,
                false => date,
            }
        }
        (None, None) => match (time.hour(), time.minute()) < (now.hour(), now.minute()) {
            true => now.date().tomorrow().ok()?,
            false => now.date(),
        },
        _ => return None,
    };
    zone.to_timestamp(on.to_datetime(time)).ok()
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// "3pm", "11:41pm", "23:41". A number alone is none: it is a day.
fn clock(word: &str) -> Option<Time> {
    let word = word.trim_end_matches(['.', ';', ')']);
    let (digits, late) = match (word.strip_suffix("am"), word.strip_suffix("pm")) {
        (Some(d), _) => (d, Some(false)),
        (_, Some(d)) => (d, Some(true)),
        _ => (word, None),
    };
    let (hour, minute) = match digits.split_once(':') {
        Some((h, m)) => (h, m.parse().ok()?),
        None if late.is_some() => (digits, 0),
        None => return None,
    };
    let hour: i8 = hour.parse().ok()?;
    let hour = match late {
        None => hour,
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some(late) => hour % 12 + if late { 12 } else { 0 },
    };
    Time::new(hour, minute, 0, 0).ok()
}

/// "80h23m11s", "3 days 4 hours 5 minutes".
fn duration(text: &str) -> Option<SignedDuration> {
    let (mut secs, mut rest) = (0_i64, text);
    loop {
        rest = rest.trim_start_matches([' ', ',']);
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits == 0 {
            break;
        }
        let n: i64 = rest[..digits].parse().ok()?;
        rest = rest[digits..].trim_start();
        let unit = match rest.bytes().next()? {
            b'd' => 86_400,
            b'h' => 3600,
            b'm' => 60,
            b's' => 1,
            _ => return None,
        };
        secs = secs.checked_add(n.checked_mul(unit)?)?;
        rest = rest.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    }
    (secs > 0).then(|| SignedDuration::from_secs(secs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::tz::Offset;

    #[test]
    fn each_clis_words_for_the_end_of_a_limit_are_read() {
        let tz = TimeZone::fixed(Offset::constant(-5));
        // 2026-12-22 19:00 there.
        let said = "2026-12-23T00:00:30Z".parse::<Timestamp>().unwrap();
        for (text, says) in [
            ("credits or try again at 11:41 PM.", Some("23:41")),
            ("try again at 7:00 PM.", Some("19:00")),
            ("try again at 6:30 AM.", Some("Dec 23, 6:30")),
            ("try again at Jan 2nd, 2027 3:41 PM.", Some("Jan 2, 15:41")),
            (
                "try again in 3 days 4 hours 5 minutes.",
                Some("Dec 25, 23:05"),
            ),
            (
                "hit your session limit \u{b7} resets 9pm (America/New_York)",
                Some("21:00"),
            ),
            ("hit your limit \u{b7} resets 3am (UTC)", Some("22:00")),
            (
                "weekly limit \u{b7} resets Dec 26 at 3pm (America/New_York)",
                Some("Dec 26, 15:00"),
            ),
            ("limit \u{b7} resets Jan 3, 12:30am", Some("Jan 3, 0:30")),
            (
                "Your resets are used. Resets in 80h23m11s.",
                Some("Dec 26, 3:23"),
            ),
            ("try again later", None),
            ("resets at noon", None),
            ("resets Dec 40 at 3pm", None),
            ("resets in 99999999999999999d", None),
            ("resets 26", None),
            ("", None),
        ] {
            let got = until(text, said.as_millisecond(), &tz);
            assert_eq!(got.as_deref(), says, "{text}");
        }
    }
}
