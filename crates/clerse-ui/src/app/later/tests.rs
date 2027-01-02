use super::*;

fn utc(s: &str) -> i64 {
    s.parse::<Timestamp>().unwrap().as_millisecond()
}

fn new_york(s: &str) -> Moment {
    Moment {
        ms: utc(s),
        tz: TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap(),
        habits: Habits::default(),
    }
}

fn settled(now: &Moment, kind: Kind) -> Plan {
    let mut plan = Plan {
        kind,
        ..Plan::default()
    };
    plan.settle(now, None);
    plan
}

fn set(when: When, next_at: Option<i64>, zone: Option<&str>) -> Schedule {
    Schedule {
        id: 1,
        node_id: 1,
        project_id: 1,
        text: String::new(),
        when,
        zone: zone.map(Into::into),
        next_at,
        missed_at: None,
        created_at: 0,
    }
}

#[test]
fn a_time_the_clocks_skip_never_comes() {
    let now = new_york("2027-03-13T17:00:00Z");
    let mut plan = settled(&now, Kind::Tomorrow);
    assert!(!plan.hours(&now).contains(&2));
    assert!(plan.hours(&now).contains(&3));
    plan.pick_hour(2);
    assert_eq!(plan.when(&now, None), None);
    plan.settle(&now, None);
    assert_eq!(plan.send(&now, None), "Send tomorrow at 3:00 AM");
    plan.pick_kind(Kind::EveryDay);
    assert!(plan.hours(&now).contains(&2), "other days have it");
}

#[test]
fn a_time_that_comes_twice_is_the_next_one() {
    let first = utc("2027-11-07T05:30:00Z");
    let second = utc("2027-11-07T06:30:00Z");
    for (now, comes) in [
        ("2027-11-07T05:00:00Z", first),
        ("2027-11-07T05:40:00Z", second),
    ] {
        let now = new_york(now);
        let mut plan = settled(&now, Kind::Today);
        plan.pick_hour(1);
        plan.pick_minute(30);
        assert_eq!(plan.when(&now, None), Some(When::Once { at: comes }));
    }
}

#[test]
fn today_ends_when_no_time_is_left() {
    for (now, offered) in [
        ("2027-01-05T04:53:59Z", true),
        ("2027-01-05T04:54:00Z", false),
    ] {
        let now = new_york(now);
        let kinds = Plan::kinds(&now, None);
        assert_eq!(kinds.contains(&Kind::Today), offered);
    }
    let late = new_york("2027-01-05T04:20:00Z");
    let plan = settled(&late, Kind::Today);
    assert_eq!(plan.send(&late, None), "Send today at 11:55 PM");
}

#[test]
fn a_month_begins_as_the_system_has_it() {
    let mut now = new_york("2027-01-04T15:12:00Z");
    let mut plan = settled(&now, Kind::Day);
    let page = plan.month(&now);
    assert_eq!((page.empty, page.letters[0], page.first), (5, "Su", true));
    let over: Vec<i8> = (page.days.iter().filter(|d| d.over))
        .map(|d| d.day)
        .collect();
    assert_eq!(over, [1, 2, 3]);
    now.habits.week_begins = civil::Weekday::Monday;
    let page = plan.month(&now);
    assert_eq!((page.empty, page.letters[0]), (4, "Mo"));
    plan.turn_month(&now, -1);
    assert_eq!(plan.month(&now).name, "January 2027");
    plan.turn_month(&now, 1);
    assert_eq!(plan.month(&now).name, "February 2027");
    assert!(plan.month(&now).days.iter().all(|d| !d.chosen));
    plan.pick_kind(Kind::Day);
    assert_eq!(plan.month(&now).name, "January 2027", "where the day is");
}

#[test]
fn the_system_says_how_a_time_is_written() {
    let nine = at(21, 5);
    for (locale, clock, hour, begins) in [
        ("en_US.UTF-8", "9:05 PM", "9 PM", civil::Weekday::Sunday),
        ("en_GB.UTF-8", "21:05", "21", civil::Weekday::Monday),
        ("fr_CA.UTF-8", "21:05", "21", civil::Weekday::Sunday),
        ("ar_EG", "9:05 PM", "9 PM", civil::Weekday::Saturday),
        ("de_DE@euro", "21:05", "21", civil::Weekday::Monday),
        ("C", "21:05", "21", civil::Weekday::Monday),
        ("", "21:05", "21", civil::Weekday::Monday),
    ] {
        let habits = Habits::of(locale);
        assert_eq!(habits.clock(nine), clock, "{locale}");
        assert_eq!(habits.hour(21), hour, "{locale}");
        assert_eq!(habits.week_begins, begins, "{locale}");
    }
    assert_eq!(Habits::default().clock(at(0, 0)), "12:00 AM");
    assert_eq!(Habits::default().clock(at(12, 0)), "12:00 PM");
}

#[test]
fn a_repeating_time_of_another_zone_is_said_in_this_one() {
    let now = new_york("2027-01-04T15:12:00Z");
    let when = When::Weekly {
        day: Weekday::Monday,
        time: at(3, 0),
    };
    let next = utc("2027-01-11T02:00:00Z");
    let here = row_says(&set(when, Some(next), None), &now, false);
    assert_eq!(here, ("Mondays".into(), Some("3:00 AM".into())));
    let there = set(when, Some(next), Some("Europe/Berlin"));
    let says = row_says(&there, &now, false);
    assert_eq!(says, ("Sundays".into(), Some("9:00 PM".into())));
    let plan = Plan::of(&there, &now);
    let (day, time) = (Weekday::Sunday, at(21, 0));
    assert_eq!(plan.when(&now, None), Some(When::Weekly { day, time }));
}

#[test]
fn a_set_message_opens_with_its_own_time() {
    let now = new_york("2027-01-04T15:12:00Z");
    let hours = NonZeroU32::new(3).unwrap();
    let time = at(7, 40);
    for when in [
        When::Once {
            at: utc("2027-01-04T20:10:00Z"),
        },
        When::Once {
            at: utc("2027-01-05T20:10:00Z"),
        },
        When::Once {
            at: utc("2027-04-05T20:10:00Z"),
        },
        When::Daily { time },
        When::Weekdays { time },
        When::Weekly {
            day: Weekday::Friday,
            time,
        },
        When::Hours { hours },
    ] {
        let mut plan = Plan::of(&set(when, None, None), &now);
        plan.settle(&now, None);
        assert_eq!(plan.when(&now, None), Some(when));
    }
    let limit = Some(Reset {
        account: 4,
        at: 9,
        of: "",
    });
    let when = When::Limit { account_id: 4 };
    let mut plan = Plan::of(&set(when, Some(9), None), &now);
    plan.settle(&now, limit);
    assert_eq!(plan.when(&now, limit), Some(when));
}

#[test]
fn rows_name_the_near_days() {
    let now = new_york("2027-01-04T15:12:00Z");
    for (at, day) in [
        ("2027-01-03T15:00:00Z", "Yesterday"),
        ("2027-01-04T15:00:00Z", "Today"),
        ("2027-01-05T15:00:00Z", "Tomorrow"),
        ("2027-01-02T15:00:00Z", "Sat, Jan 2"),
    ] {
        let s = set(When::Once { at: utc(at) }, None, None);
        assert_eq!(
            row_says(&s, &now, false),
            (day.into(), Some("10:00 AM".into()))
        );
    }
    let hours = set(
        When::Hours {
            hours: NonZeroU32::new(1).unwrap(),
        },
        Some(now.ms),
        None,
    );
    assert_eq!(row_says(&hours, &now, false).1.as_deref(), Some("10:12 AM"));
    assert_eq!(row_says(&hours, &now, true), ("Every hour".into(), None));
}
