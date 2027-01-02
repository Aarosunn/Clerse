use super::messages::{NewMessage, add_message_on, pass_over_on};
use super::{DbResult, Store, done_on, is_hidden_db, now_ms, to_json};
use clerse_protocol::{MessageId, NodeId, Schedule, ScheduleId, Weekday, When};
use jiff::civil::{self, Weekday as Day};
use jiff::{Timestamp, tz::TimeZone};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::HashSet;

const HOUR_MS: i64 = 60 * 60 * 1000;
const LATE_MS: i64 = 5 * 60 * 1000;
const DAYS: [Day; 7] = [
    Day::Monday,
    Day::Tuesday,
    Day::Wednesday,
    Day::Thursday,
    Day::Friday,
    Day::Saturday,
    Day::Sunday,
];

pub(crate) struct NewSchedule<'a> {
    pub head: NodeId,
    pub text: &'a str,
    pub when: &'a When,
    pub zone: Option<&'a str>,
    pub next_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Alarm {
    pub id: ScheduleId,
    pub head: NodeId,
    pub at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Came {
    Sent,
    LeftOut,
    Missed,
    PutOff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Go {
    Wait(i64),
    Send { past: Option<NodeId> },
}

const SCHEDULE: &str = "SELECT s.id, s.window_head, n.project_id, s.text, s.when_json, s.zone,
                               s.next_at, s.missed_at, s.created_at
                        FROM schedules s JOIN nodes n ON n.id = s.window_head";

impl Store {
    pub(crate) fn visible_schedules(&self) -> DbResult<Vec<Schedule>> {
        let db = self.db();
        let mut visible = vec![];
        for schedule in all_on(&db)? {
            if !is_hidden_db(&db, schedule.node_id)? {
                visible.push(schedule);
            }
        }
        Ok(visible)
    }

    pub(crate) fn schedule(&self, id: ScheduleId) -> DbResult<Option<Schedule>> {
        one_on(&self.db(), id)
    }

    pub(crate) fn has_schedule_in(&self, windows: &HashSet<NodeId>) -> DbResult<bool> {
        let db = self.db();
        let mut heads = db.prepare_cached("SELECT DISTINCT window_head FROM schedules")?;
        let mut heads = heads.query([])?;
        while let Some(row) = heads.next()? {
            if windows.contains(&row.get(0)?) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn alarms(&self) -> DbResult<Vec<Alarm>> {
        self.db()
            .prepare_cached(
                "SELECT id, window_head, next_at FROM schedules
                 WHERE next_at IS NOT NULL ORDER BY next_at, id",
            )?
            .query_map([], |r| {
                Ok(Alarm {
                    id: r.get(0)?,
                    head: r.get(1)?,
                    at: r.get(2)?,
                })
            })?
            .collect()
    }

    pub(crate) fn add_schedule(&self, new: &NewSchedule) -> DbResult<Schedule> {
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute(
            "INSERT INTO schedules (window_head, text, when_json, zone, next_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                new.head,
                new.text,
                to_json(new.when),
                new.zone,
                new.next_at,
                now_ms()
            ],
        )?;
        let id = tx.last_insert_rowid();
        let added = one_on(&tx, id)?;
        done_on(&tx, &["schedule.add"], &[id])?;
        tx.commit()?;
        self.to_disk.notify_one();
        added.ok_or(rusqlite::Error::QueryReturnedNoRows)
    }

    pub(crate) fn change_schedule(
        &self,
        id: ScheduleId,
        new: &NewSchedule,
    ) -> DbResult<Option<Schedule>> {
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute(
            "UPDATE schedules
             SET text = ?2, when_json = ?3, zone = ?4, next_at = ?5, missed_at = NULL
             WHERE id = ?1",
            params![id, new.text, to_json(new.when), new.zone, new.next_at],
        )?;
        let changed = one_on(&tx, id)?;
        if changed.is_some() {
            done_on(&tx, &["schedule.change"], &[])?;
        }
        tx.commit()?;
        self.to_disk.notify_one();
        Ok(changed)
    }

    pub(crate) fn delete_schedule(&self, id: ScheduleId) -> DbResult<bool> {
        self.in_one(|db| {
            done_on(db, &["schedule.delete"], &[])?;
            delete_on(db, id)
        })
    }

    pub(crate) fn send_schedule_now(&self, id: ScheduleId) -> DbResult<Option<MessageId>> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let Some(schedule) = one_on(&tx, id)? else {
            return Ok(None);
        };
        let message = add_message_on(&tx, &NewMessage::of_schedule(&schedule))?;
        let next_at = match schedule.when {
            When::Once { .. } | When::Limit { .. } => None,
            _ => schedule.next_at,
        };
        goes_on_at(&tx, id, next_at, None)?;
        done_on(&tx, &["schedule.send"], &[message])?;
        tx.commit()?;
        self.to_disk.notify_one();
        Ok(Some(message))
    }

    pub(crate) fn send_due(&self, id: ScheduleId, now: i64, go: Go) -> DbResult<Option<Came>> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let Some(schedule) = one_on(&tx, id)? else {
            return Ok(None);
        };
        let Some(due) = schedule.next_at.filter(|due| *due <= now) else {
            return Ok(None);
        };
        let came = match go {
            _ if now - due > LATE_MS => comes_due(&tx, &schedule, due, now, true)?,
            Go::Wait(until) => {
                goes_on_at(&tx, id, Some(until), None)?;
                Came::PutOff
            }
            Go::Send { past } => {
                let came = comes_due(&tx, &schedule, due, now, false)?;
                if let (Came::Sent, Some(reply)) = (came, past) {
                    pass_over_on(&tx, schedule.node_id, reply)?;
                }
                came
            }
        };
        tx.commit()?;
        self.to_disk.notify_one();
        Ok(Some(came))
    }

    pub(crate) fn miss_all_due(&self, now: i64) -> DbResult<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        for schedule in all_on(&tx)? {
            if let Some(due) = schedule.next_at.filter(|due| *due <= now) {
                comes_due(&tx, &schedule, due, now, true)?;
            }
        }
        tx.commit()
    }
}

pub(crate) fn next_after(
    when: &When,
    zone: Option<&str>,
    due: i64,
    now: i64,
) -> Result<Option<i64>, jiff::Error> {
    let (time, days) = match *when {
        When::Once { .. } | When::Limit { .. } | When::Unknown => return Ok(None),
        When::Hours { hours } => {
            let step = i64::from(hours.get()) * HOUR_MS;
            let steps_over = (now - due).max(0) / step;
            return Ok(Some(due + (steps_over + 1) * step));
        }
        When::Daily { time } => (time, DAYS.to_vec()),
        When::Weekdays { time } => (time, DAYS[..5].to_vec()),
        When::Weekly { day, time } => (time, weekday(day).into_iter().collect()),
    };
    if days.is_empty() {
        return Ok(None);
    }
    let hand = |at: u8| i8::try_from(at).unwrap_or(i8::MAX);
    let time = civil::Time::new(hand(time.hour), hand(time.minute), 0, 0)?;
    let zone = TimeZone::get(zone.unwrap_or_default())?;
    let after = due.max(now);
    let mut date = zone.to_datetime(Timestamp::from_millisecond(after)?).date();
    loop {
        if days.contains(&date.weekday()) {
            let at = zone.to_timestamp(date.to_datetime(time))?.as_millisecond();
            if at > after {
                return Ok(Some(at));
            }
        }
        date = date.tomorrow()?;
    }
}

fn weekday(day: Weekday) -> Option<Day> {
    Some(match day {
        Weekday::Monday => Day::Monday,
        Weekday::Tuesday => Day::Tuesday,
        Weekday::Wednesday => Day::Wednesday,
        Weekday::Thursday => Day::Thursday,
        Weekday::Friday => Day::Friday,
        Weekday::Saturday => Day::Saturday,
        Weekday::Sunday => Day::Sunday,
        Weekday::Unknown => return None,
    })
}

fn comes_due(
    db: &Connection,
    schedule: &Schedule,
    due: i64,
    now: i64,
    is_too_late: bool,
) -> DbResult<Came> {
    let id = schedule.id;
    let next = next_after(&schedule.when, schedule.zone.as_deref(), due, now);
    let next = next.inspect_err(|e| {
        eprintln!("clerse-daemon: schedule {id} has no next time and stops as missed: {e}");
    });
    let came = match next {
        Err(_) => Came::Missed,
        Ok(_) if last_waits(db, schedule)? => Came::LeftOut,
        Ok(_) if is_too_late => Came::Missed,
        Ok(_) => Came::Sent,
    };
    if came == Came::Sent {
        add_message_on(db, &NewMessage::of_schedule(schedule))?;
    }
    let missed_at = (came == Came::Missed).then_some(due);
    goes_on_at(db, id, next.ok().flatten(), missed_at)?;
    Ok(came)
}

fn last_waits(db: &Connection, schedule: &Schedule) -> DbResult<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM messages
                        WHERE window_head = ?1 AND state = 'waiting' AND schedule_id = ?2)",
        [schedule.node_id, schedule.id],
        |r| r.get(0),
    )
}

fn goes_on_at(
    db: &Connection,
    id: ScheduleId,
    next_at: Option<i64>,
    missed_at: Option<i64>,
) -> DbResult<()> {
    if next_at.is_none() && missed_at.is_none() {
        delete_on(db, id)?;
        return Ok(());
    }
    db.execute(
        "UPDATE schedules SET next_at = ?2, missed_at = ?3 WHERE id = ?1",
        params![id, next_at, missed_at],
    )?;
    Ok(())
}

fn delete_on(db: &Connection, id: ScheduleId) -> DbResult<bool> {
    Ok(db.execute("DELETE FROM schedules WHERE id = ?1", [id])? > 0)
}

fn all_on(db: &Connection) -> DbResult<Vec<Schedule>> {
    db.prepare_cached(&format!("{SCHEDULE} ORDER BY s.id"))?
        .query_map([], from_row)?
        .collect()
}

fn one_on(db: &Connection, id: ScheduleId) -> DbResult<Option<Schedule>> {
    db.query_row(&format!("{SCHEDULE} WHERE s.id = ?1"), [id], from_row)
        .optional()
}

fn from_row(r: &Row) -> DbResult<Schedule> {
    let when = r.get_ref(4)?.as_str()?;
    let when = serde_json::from_str(when).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(Schedule {
        id: r.get(0)?,
        node_id: r.get(1)?,
        project_id: r.get(2)?,
        text: r.get(3)?,
        when,
        zone: r.get(5)?,
        next_at: r.get(6)?,
        missed_at: r.get(7)?,
        created_at: r.get(8)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::{NodeContent, NodeStatus, Role, TimeOfDay};
    use std::num::NonZeroU32;

    fn ms(at: &str) -> i64 {
        at.parse::<Timestamp>().unwrap().as_millisecond()
    }

    #[test]
    fn each_repeating_form_keeps_its_time_when_the_clocks_change() {
        let at = |hour, minute| TimeOfDay { hour, minute };
        let sunday = |time| When::Weekly {
            day: Weekday::Sunday,
            time,
        };
        let hours = |hours| When::Hours {
            hours: NonZeroU32::new(hours).unwrap(),
        };
        let new_york = "America/New_York";
        let lord_howe = "Australia/Lord_Howe";
        for (what, when, zone, times) in [
            (
                "an hour that does not exist comes later",
                When::Daily { time: at(2, 30) },
                new_york,
                [
                    "2024-03-09T02:30-05",
                    "2024-03-10T03:30-04",
                    "2024-03-11T02:30-04",
                ],
            ),
            (
                "an hour that comes twice counts once",
                When::Daily { time: at(1, 30) },
                new_york,
                [
                    "2024-11-02T01:30-04",
                    "2024-11-03T01:30-04",
                    "2024-11-04T01:30-05",
                ],
            ),
            (
                "half an hour that does not exist",
                When::Daily { time: at(2, 15) },
                lord_howe,
                [
                    "2024-10-05T02:15+10:30",
                    "2024-10-06T02:45+11",
                    "2024-10-07T02:15+11",
                ],
            ),
            (
                "weekdays over the spring weekend",
                When::Weekdays { time: at(9, 0) },
                new_york,
                [
                    "2024-03-07T09:00-05",
                    "2024-03-08T09:00-05",
                    "2024-03-11T09:00-04",
                ],
            ),
            (
                "weekdays over the autumn weekend",
                When::Weekdays { time: at(0, 0) },
                new_york,
                [
                    "2024-11-01T00:00-04",
                    "2024-11-04T00:00-05",
                    "2024-11-05T00:00-05",
                ],
            ),
            (
                "a week over spring",
                sunday(at(2, 30)),
                new_york,
                [
                    "2024-03-03T02:30-05",
                    "2024-03-10T03:30-04",
                    "2024-03-17T02:30-04",
                ],
            ),
            (
                "a week over autumn",
                sunday(at(1, 30)),
                new_york,
                [
                    "2024-10-27T01:30-04",
                    "2024-11-03T01:30-04",
                    "2024-11-10T01:30-05",
                ],
            ),
            (
                "hours over spring",
                hours(3),
                new_york,
                [
                    "2024-03-10T00:30-05",
                    "2024-03-10T04:30-04",
                    "2024-03-10T07:30-04",
                ],
            ),
            (
                "hours over autumn",
                hours(1),
                new_york,
                [
                    "2024-11-03T01:30-04",
                    "2024-11-03T01:30-05",
                    "2024-11-03T02:30-05",
                ],
            ),
        ] {
            let times = times.map(ms);
            for step in times.windows(2) {
                let (due, next) = (step[0], Some(step[1]));
                for (now, asked) in [
                    (due, "on time"),
                    (due + LATE_MS, "late"),
                    (step[1] - 1, "just before the next"),
                    (due - HOUR_MS, "the clock was set back"),
                ] {
                    let got = next_after(&when, Some(zone), due, now).unwrap();
                    assert_eq!(got, next, "{what}, {asked}");
                }
            }
            let after_all = next_after(&when, Some(zone), times[0], times[1]).unwrap();
            assert_eq!(after_all, Some(times[2]), "{what}, two passed");
        }
    }

    #[test]
    fn what_has_no_next_time_says_so() {
        let time = TimeOfDay { hour: 9, minute: 0 };
        let daily = |hour, minute| When::Daily {
            time: TimeOfDay { hour, minute },
        };
        let day = Weekday::Unknown;
        for when in [
            When::Once { at: 5 },
            When::Unknown,
            When::Weekly { day, time },
        ] {
            assert_eq!(next_after(&when, Some("UTC"), 1, 1).unwrap(), None);
        }
        for (when, zone) in [
            (daily(24, 0), Some("UTC")),
            (daily(255, 0), Some("UTC")),
            (daily(9, 60), Some("UTC")),
            (daily(9, 0), Some("Nowhere/Atall")),
            (daily(9, 0), None),
        ] {
            assert!(next_after(&when, zone, 1, 1).is_err(), "{when:?} {zone:?}");
        }
    }

    #[test]
    fn a_database_from_before_schedules_keeps_its_messages_and_takes_schedules() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canvas.db");
        let old = Store::open_old(&path, 16).unwrap();
        let project = old.add_project("/p", "p").unwrap().id;
        let none = NodeContent::default();
        let head = old.insert_node(project, None, Role::User, NodeStatus::Done, none);
        let head = head.unwrap().id;
        let waits = "INSERT INTO messages (window_head, writer, text, created_at, changed_at)
                     VALUES (?1, 'owner', 'waits', 1, 1)";
        old.db().execute(waits, [head]).unwrap();
        drop(old);

        let store = Store::open(&path).unwrap();
        assert!(dir.path().join("canvas.db.v16.bak").is_file());
        let kept = store.chat_inbox(head).unwrap().waiting;
        let kept: Vec<_> = kept.iter().map(|m| (&*m.text, m.schedule_id)).collect();
        assert_eq!(kept, [("waits", None)]);
        let when = When::Once { at: 9 };
        let new = NewSchedule {
            head,
            text: "later",
            when: &when,
            zone: None,
            next_at: 9,
        };
        let added = store.add_schedule(&new).unwrap();
        assert_eq!(store.visible_schedules().unwrap(), [added]);
    }
}
