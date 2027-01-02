use std::num::NonZeroU32;

use clerse_protocol::{AccountId, Schedule, TimeOfDay, Weekday, When};
use jiff::civil::{self, Date};
use jiff::tz::{AmbiguousOffset, Offset, TimeZone};
use jiff::{Timestamp, ToSpan};

const MIN_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MIN_MS;
const NINE: TimeOfDay = at(9, 0);
const LAST: TimeOfDay = at(23, 55);
pub const EVERY: [u32; 8] = [1, 2, 3, 4, 6, 8, 12, 24];
pub const WEEK: [Weekday; 7] = [
    Weekday::Monday,
    Weekday::Tuesday,
    Weekday::Wednesday,
    Weekday::Thursday,
    Weekday::Friday,
    Weekday::Saturday,
    Weekday::Sunday,
];

const fn at(hour: u8, minute: u8) -> TimeOfDay {
    TimeOfDay { hour, minute }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Habits {
    pub half_days: bool,
    pub week_begins: civil::Weekday,
}

impl Default for Habits {
    fn default() -> Self {
        Habits {
            half_days: true,
            week_begins: civil::Weekday::Sunday,
        }
    }
}

const HALF_DAYS: &str = "US CA AU NZ IN PH PK BD EG SA JO CO MY KR TW";
const FROM_SUNDAY: &str = "US CA MX BR CO PE VE JP KR TW HK IN PH PK IL SA ZA TH SG";
const FROM_SATURDAY: &str = "EG AE AF IR DZ KW QA JO IQ OM BH SY SD";

impl Habits {
    pub fn system() -> Self {
        let vars = ["LC_ALL", "LC_TIME", "LANG"];
        let set = vars.iter().filter_map(|name| std::env::var(name).ok());
        Self::of(&set.into_iter().find(|v| !v.is_empty()).unwrap_or_default())
    }

    fn of(locale: &str) -> Self {
        let name = locale.split(['.', '@']).next().unwrap_or_default();
        let (language, region) = name.split_once('_').unwrap_or((name, ""));
        let among = |all: &str| all.split(' ').any(|r| r == region);
        Habits {
            half_days: among(HALF_DAYS) && language != "fr",
            week_begins: match () {
                () if among(FROM_SUNDAY) => civil::Weekday::Sunday,
                () if among(FROM_SATURDAY) => civil::Weekday::Saturday,
                () => civil::Weekday::Monday,
            },
        }
    }

    pub fn clock(self, time: TimeOfDay) -> String {
        let TimeOfDay { hour, minute } = time;
        match self.half_days {
            true => format!("{}:{minute:02} {}", half(hour), noon(hour)),
            false => format!("{hour:02}:{minute:02}"),
        }
    }

    pub fn hour(self, hour: u8) -> String {
        match self.half_days {
            true => format!("{} {}", half(hour), noon(hour)),
            false => format!("{hour:02}"),
        }
    }
}

fn half(hour: u8) -> u8 {
    (hour + 11) % 12 + 1
}

fn noon(hour: u8) -> &'static str {
    if hour < 12 { "AM" } else { "PM" }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    time: TimeOfDay,
    habits: Habits,
}

impl LocalTime {
    pub fn says(self) -> String {
        self.habits.clock(self.time)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub ms: i64,
    pub tz: TimeZone,
    pub habits: Habits,
}

impl Default for Moment {
    fn default() -> Self {
        Moment {
            ms: 0,
            tz: TimeZone::UTC,
            habits: Habits::default(),
        }
    }
}

fn instant(offset: Offset, local: civil::DateTime) -> Option<i64> {
    Some(offset.to_timestamp(local).ok()?.as_millisecond())
}

impl Moment {
    fn local(&self, ms: i64) -> civil::DateTime {
        let t = Timestamp::from_millisecond(ms).unwrap_or(Timestamp::UNIX_EPOCH);
        self.tz.to_datetime(t)
    }

    pub fn today(&self) -> Date {
        self.local(self.ms).date()
    }

    fn in_days(&self, days: i64) -> Date {
        self.today().saturating_add(days.days())
    }

    fn time_of(&self, ms: i64) -> TimeOfDay {
        let local = self.local(ms);
        at(local.hour().unsigned_abs(), local.minute().unsigned_abs())
    }

    pub fn local_time(&self, ms: i64) -> LocalTime {
        LocalTime {
            time: self.time_of(ms),
            habits: self.habits,
        }
    }

    pub fn clock(&self, ms: i64) -> String {
        self.habits.clock(self.time_of(ms))
    }

    pub fn day_and_clock(&self, ms: i64) -> String {
        format!("{}, {}", self.day(ms), self.clock(ms))
    }

    pub fn in_a_line(&self, ms: i64) -> String {
        format!("{} at {}", self.day_in_a_line(ms), self.clock(ms))
    }

    fn days_to(&self, date: Date) -> i32 {
        (date - self.today()).get_days()
    }

    fn ahead(&self, date: Date, time: TimeOfDay) -> Option<i64> {
        let hour = i8::try_from(time.hour).ok()?;
        let minute = i8::try_from(time.minute).ok()?;
        let local = civil::DateTime::new(date.year(), date.month(), date.day(), hour, minute, 0, 0);
        let local = local.ok()?;
        let comes = match self.tz.to_ambiguous_timestamp(local).offset() {
            AmbiguousOffset::Unambiguous { offset } => [instant(offset, local), None],
            AmbiguousOffset::Gap { .. } => [None, None],
            AmbiguousOffset::Fold { before, after } => {
                [instant(before, local), instant(after, local)]
            }
        };
        let mut comes = comes.into_iter().flatten();
        comes.find(|ms| *ms > self.ms + MIN_MS)
    }

    fn can_be_on(&self, date: Date) -> bool {
        self.ahead(date, LAST).is_some()
    }

    fn day(&self, ms: i64) -> String {
        let date = self.local(ms).date();
        match self.days_to(date) {
            0 => "Today".into(),
            1 => "Tomorrow".into(),
            -1 => "Yesterday".into(),
            _ => date.strftime("%a, %b %-d").to_string(),
        }
    }

    fn day_in_a_line(&self, ms: i64) -> String {
        let date = self.local(ms).date();
        match self.days_to(date) {
            0 => "today".into(),
            1 => "tomorrow".into(),
            _ => date.strftime("%a, %B %-d").to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Limit,
    Today,
    Tomorrow,
    Day,
    EveryDay,
    Weekdays,
    Weekly,
    Hours,
}

impl Kind {
    pub const ALL: [Kind; 8] = [
        Kind::Limit,
        Kind::Today,
        Kind::Tomorrow,
        Kind::Day,
        Kind::EveryDay,
        Kind::Weekdays,
        Kind::Weekly,
        Kind::Hours,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Limit => "When my limit resets",
            Kind::Today => "Today",
            Kind::Tomorrow => "Tomorrow",
            Kind::Day => "Pick a day\u{2026}",
            Kind::EveryDay => "Every day",
            Kind::Weekdays => "Weekdays",
            Kind::Weekly => "Once a week",
            Kind::Hours => "Every few hours",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reset {
    pub account: AccountId,
    pub at: i64,
    pub of: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub kind: Kind,
    time: TimeOfDay,
    today: Option<TimeOfDay>,
    pub weekday: Weekday,
    pub every: u32,
    seen: Option<Date>,
    date: Option<Date>,
    month: Option<Date>,
}

impl Default for Plan {
    fn default() -> Self {
        Plan {
            kind: Kind::Limit,
            time: NINE,
            today: None,
            weekday: Weekday::Monday,
            every: 6,
            seen: None,
            date: None,
            month: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DayCell {
    pub day: i8,
    pub over: bool,
    pub today: bool,
    pub chosen: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonthPage {
    pub name: String,
    pub letters: [&'static str; 7],
    pub empty: usize,
    pub days: Vec<DayCell>,
    pub first: bool,
}

impl Plan {
    pub fn of(s: &Schedule, now: &Moment) -> Self {
        let plan = Plan {
            seen: Some(now.today()),
            ..Plan::default()
        };
        let rule = Rule::of(s, now);
        match s.when {
            When::Once { at } => {
                let date = now.local(at).date();
                let (time, kind) = (now.time_of(at), now.days_to(date));
                let kind = match kind {
                    0 => Kind::Today,
                    1 => Kind::Tomorrow,
                    _ => Kind::Day,
                };
                Plan {
                    kind,
                    time,
                    today: (kind == Kind::Today).then_some(time),
                    date: Some(date),
                    ..plan
                }
            }
            When::Daily { .. } => plan.with(Kind::EveryDay, rule),
            When::Weekdays { .. } => plan.with(Kind::Weekdays, rule),
            When::Weekly { .. } => plan.with(Kind::Weekly, rule),
            When::Hours { hours } => Plan {
                kind: Kind::Hours,
                every: hours.get(),
                ..plan
            },
            When::Limit { .. } => plan,
            When::Unknown => Plan {
                kind: Kind::Tomorrow,
                ..plan
            },
        }
    }

    fn with(self, kind: Kind, rule: Rule) -> Self {
        Plan {
            kind,
            time: rule.time,
            weekday: rule.day.unwrap_or(self.weekday),
            ..self
        }
    }

    pub fn kinds(now: &Moment, limit: Option<Reset>) -> Vec<Kind> {
        let mut all = vec![];
        all.extend(limit.map(|_| Kind::Limit));
        all.extend(now.can_be_on(now.today()).then_some(Kind::Today));
        all.extend([
            Kind::Tomorrow,
            Kind::Day,
            Kind::EveryDay,
            Kind::Weekdays,
            Kind::Weekly,
            Kind::Hours,
        ]);
        all
    }

    fn date(&self, now: &Moment) -> Option<Date> {
        match self.kind {
            Kind::Today => Some(now.today()),
            Kind::Tomorrow => Some(now.in_days(1)),
            Kind::Day => self.date,
            _ => None,
        }
    }

    pub fn time(&self) -> TimeOfDay {
        match (self.kind, self.today) {
            (Kind::Today, Some(today)) => today,
            _ => self.time,
        }
    }

    fn set_time(&mut self, time: TimeOfDay) {
        match self.kind {
            Kind::Today => self.today = Some(time),
            _ => self.time = time,
        }
    }

    pub fn opens(&mut self, now: &Moment, limit: Option<Reset>) {
        self.seen = None;
        self.settle(now, limit);
    }

    fn keep_its_day(&mut self, now: &Moment) {
        let today = now.today();
        let seen = self.seen.replace(today).unwrap_or(today);
        let time = self.time();
        let date = match self.kind {
            Kind::Today => seen,
            Kind::Tomorrow => seen.saturating_add(1.days()),
            _ => return,
        };
        if seen == today || !now.can_be_on(date) {
            return;
        }
        (self.date, self.month) = (Some(date), None);
        self.kind = match now.days_to(date) {
            0 => Kind::Today,
            1 => Kind::Tomorrow,
            _ => Kind::Day,
        };
        self.set_time(time);
    }

    pub fn settle(&mut self, now: &Moment, limit: Option<Reset>) {
        self.keep_its_day(now);
        let kinds = Self::kinds(now, limit);
        if !kinds.contains(&self.kind) {
            self.kind = kinds[0];
        }
        self.today.get_or_insert_with(|| {
            let soon = now.ms + 70 * MIN_MS;
            match now.local(soon).date() == now.today() {
                true => at(now.time_of(soon).hour, 0),
                false => LAST,
            }
        });
        let in_two_days = now.in_days(2);
        let date = self.date.get_or_insert(in_two_days);
        if !now.can_be_on(*date) {
            *date = in_two_days;
        }
        let hours = self.hours(now);
        let time = self.time();
        let hour = nearest(&hours, time.hour).unwrap_or(time.hour);
        let minutes = self.minutes(now, hour);
        let minute = match hour == time.hour {
            true => nearest(&minutes, time.minute),
            false => {
                (minutes.contains(&time.minute).then_some(time.minute)).or(minutes.first().copied())
            }
        };
        self.set_time(at(hour, minute.unwrap_or(time.minute)));
    }

    pub fn hours(&self, now: &Moment) -> Vec<u8> {
        let any = |hour: &u8| !self.minutes(now, *hour).is_empty();
        (0..24).filter(any).collect()
    }

    pub fn minutes(&self, now: &Moment, hour: u8) -> Vec<u8> {
        let date = self.date(now);
        let comes = |minute: &u8| date.is_none_or(|d| now.ahead(d, at(hour, *minute)).is_some());
        let steps = (0..60).step_by(5);
        let own = Some(self.time())
            .filter(|t| t.hour == hour)
            .map(|t| t.minute);
        let mut all: Vec<u8> = steps.chain(own.filter(|m| m % 5 != 0)).collect();
        all.sort_unstable();
        all.retain(comes);
        all
    }

    pub fn is_today(&self, now: &Moment) -> bool {
        self.date(now) == Some(now.today())
    }

    pub fn pick_kind(&mut self, kind: Kind) {
        (self.kind, self.month) = (kind, None);
    }

    pub fn pick_hour(&mut self, hour: u8) {
        self.set_time(at(hour, self.time().minute));
    }

    pub fn pick_minute(&mut self, minute: u8) {
        self.set_time(at(self.time().hour, minute));
    }

    pub fn pick_date(&mut self, now: &Moment, day: i8) {
        let shown = self.shown_month(now);
        let date = Date::new(shown.year(), shown.month(), day).ok();
        if let Some(date) = date.filter(|d| now.can_be_on(*d)) {
            self.date = Some(date);
            self.month = Some(shown);
        }
    }

    fn shown_month(&self, now: &Moment) -> Date {
        let shown = self.month.or(self.date).unwrap_or_else(|| now.today());
        shown.first_of_month()
    }

    pub fn turn_month(&mut self, now: &Moment, by: i32) {
        let to = self.shown_month(now).saturating_add(by.months());
        self.month = Some(to.max(now.today().first_of_month()));
    }

    pub fn month(&self, now: &Moment) -> MonthPage {
        let (shown, today) = (self.shown_month(now), now.today());
        let begins = now.habits.week_begins;
        let of_week = std::iter::successors(Some(begins), |d| Some(d.next()));
        let mut letters = [""; 7];
        letters
            .iter_mut()
            .zip(of_week)
            .for_each(|(l, d)| *l = two_letters(d));
        let days = (1..=shown.days_in_month()).filter_map(|day| {
            let date = Date::new(shown.year(), shown.month(), day).ok()?;
            Some(DayCell {
                day,
                over: !now.can_be_on(date),
                today: date == today,
                chosen: self.date == Some(date),
            })
        });
        MonthPage {
            name: shown.strftime("%B %Y").to_string(),
            letters,
            empty: usize::from(begins.until(shown.weekday()).unsigned_abs()),
            days: days.collect(),
            first: shown <= today.first_of_month(),
        }
    }

    pub fn moment(&self, now: &Moment, limit: Option<Reset>) -> Option<(When, Option<i64>)> {
        let reset = limit.filter(|_| self.kind == Kind::Limit).map(|l| l.at);
        Some((self.when(now, limit)?, reset))
    }

    pub fn when(&self, now: &Moment, limit: Option<Reset>) -> Option<When> {
        let time = self.time();
        Some(match self.kind {
            Kind::Limit => When::Limit {
                account_id: limit?.account,
            },
            Kind::Today | Kind::Tomorrow | Kind::Day => When::Once {
                at: now.ahead(self.date(now)?, time)?,
            },
            Kind::EveryDay => When::Daily { time },
            Kind::Weekdays => When::Weekdays { time },
            Kind::Weekly => When::Weekly {
                day: self.weekday,
                time,
            },
            Kind::Hours => When::Hours {
                hours: NonZeroU32::new(self.every)?,
            },
        })
    }

    fn says(&self, now: &Moment, limit: Option<Reset>) -> String {
        let t = now.habits.clock(self.time());
        match self.kind {
            Kind::Limit => {
                let resets = limit.map(|l| format!(", {}", now.clock(l.at)));
                format!("when my limit resets{}", resets.unwrap_or_default())
            }
            Kind::Today => format!("today at {t}"),
            Kind::Tomorrow => format!("tomorrow at {t}"),
            Kind::Day => match self.date(now).and_then(|d| now.ahead(d, self.time())) {
                Some(at) => format!("{} at {t}", now.day_in_a_line(at)),
                None => format!("at {t}"),
            },
            Kind::EveryDay => format!("every day at {t}"),
            Kind::Weekdays => format!("on weekdays at {t}"),
            Kind::Weekly => format!("every {} at {t}", day_name(self.weekday)),
            Kind::Hours => {
                let first = now.clock(now.ms + i64::from(self.every) * HOUR_MS);
                format!("every {}, first at {first}", n_hours(self.every))
            }
        }
    }

    pub fn send(&self, now: &Moment, limit: Option<Reset>) -> String {
        format!("Send {}", self.says(now, limit))
    }

    pub fn save(&self, now: &Moment, limit: Option<Reset>) -> String {
        let says = self.says(now, limit);
        format!("Save for {}", says.strip_prefix("on ").unwrap_or(&says))
    }
}

fn nearest(all: &[u8], of: u8) -> Option<u8> {
    (all.iter().find(|n| **n >= of).or(all.first())).copied()
}

fn two_letters(day: civil::Weekday) -> &'static str {
    &day_name(WEEK[usize::from(day.to_monday_zero_offset().unsigned_abs())])[..2]
}

pub fn day_name(day: Weekday) -> &'static str {
    match day {
        Weekday::Monday => "Monday",
        Weekday::Tuesday => "Tuesday",
        Weekday::Wednesday => "Wednesday",
        Weekday::Thursday => "Thursday",
        Weekday::Friday => "Friday",
        Weekday::Saturday => "Saturday",
        Weekday::Sunday => "Sunday",
        Weekday::Unknown => "one day",
    }
}

pub fn n_hours(n: u32) -> String {
    match n {
        1 => "hour".into(),
        n => format!("{n} hours"),
    }
}

struct Rule {
    time: TimeOfDay,
    day: Option<Weekday>,
}

impl Rule {
    fn of(s: &Schedule, now: &Moment) -> Self {
        let (time, day) = match s.when {
            When::Daily { time } | When::Weekdays { time } => (time, None),
            When::Weekly { day, time } => (time, Some(day)),
            _ => (NINE, None),
        };
        let here = s.zone.as_deref() == now.tz.iana_name();
        match s.next_at.filter(|_| s.zone.is_some() && !here) {
            Some(next) => {
                let local = now.local(next).weekday().to_monday_zero_offset();
                let local = WEEK[usize::from(local.unsigned_abs())];
                Rule {
                    time: now.time_of(next),
                    day: day.map(|_| local),
                }
            }
            None => Rule { time, day },
        }
    }
}

pub fn row_says(s: &Schedule, now: &Moment, has_word: bool) -> (String, Option<String>) {
    let rule = Rule::of(s, now);
    let due = s.next_at.or(s.missed_at);
    match s.when {
        When::Once { at } => (now.day(at), Some(now.clock(at))),
        When::Limit { .. } => ("Limit resets".into(), due.map(|at| now.clock(at))),
        When::Daily { .. } => ("Every day".into(), Some(now.habits.clock(rule.time))),
        When::Weekdays { .. } => ("Weekdays".into(), Some(now.habits.clock(rule.time))),
        When::Weekly { .. } => {
            let day = day_name(rule.day.unwrap_or(Weekday::Unknown));
            (format!("{day}s"), Some(now.habits.clock(rule.time)))
        }
        When::Hours { hours } => {
            let due = due.filter(|_| !has_word).map(|at| now.clock(at));
            (format!("Every {}", n_hours(hours.get())), due)
        }
        When::Unknown => match due {
            Some(at) => (now.day(at), Some(now.clock(at))),
            None => ("Later".into(), None),
        },
    }
}

pub fn goes(s: &Schedule, now: &Moment) -> String {
    let t = now.habits.clock(Rule::of(s, now).time);
    let how = match s.when {
        When::Once { at } => format!("{} at {}", now.day_in_a_line(at), now.clock(at)),
        When::Limit { .. } => "when your limit resets".into(),
        When::Daily { .. } => format!("every day at {t}"),
        When::Weekdays { .. } => format!("on weekdays at {t}"),
        When::Weekly { day, .. } => format!("on {}s at {t}", day_name(day)),
        When::Hours { hours } => format!("every {}", n_hours(hours.get())),
        When::Unknown => "later".into(),
    };
    format!("Goes {how}")
}

#[cfg(test)]
mod tests;
