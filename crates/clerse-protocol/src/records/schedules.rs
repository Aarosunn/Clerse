use super::*;
use std::num::NonZeroU32;

pub type ScheduleId = i64;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum When {
    Once {
        at: i64,
    },
    Daily {
        time: TimeOfDay,
    },
    Weekdays {
        time: TimeOfDay,
    },
    Weekly {
        day: Weekday,
        time: TimeOfDay,
    },
    Hours {
        hours: NonZeroU32,
    },
    Limit {
        account_id: AccountId,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeOfDay {
    pub hour: u8,
    pub minute: u8,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
    #[serde(other)]
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    pub id: ScheduleId,
    pub node_id: NodeId,
    pub project_id: ProjectId,
    pub text: String,
    pub when: When,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missed_at: Option<i64>,
    pub created_at: i64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Call, Event, Request};
    use serde_json::json;

    fn same<T: Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(
        value: T,
        on_the_wire: Value,
    ) {
        assert_eq!(serde_json::to_value(&value).unwrap(), on_the_wire);
        assert_eq!(serde_json::from_value::<T>(on_the_wire).unwrap(), value);
    }

    #[test]
    fn the_calls_and_the_event_of_schedules_round_trip() {
        let time = TimeOfDay {
            hour: 9,
            minute: 30,
        };
        let when = When::Daily { time };
        let on_the_wire = json!({"kind": "daily", "time": {"hour": 9, "minute": 30}});
        let add = Call::ScheduleAdd {
            node_id: 3,
            text: "look".into(),
            when,
        };
        let change = Call::ScheduleChange {
            schedule_id: 5,
            text: "look".into(),
            when,
        };
        for (call, name, params) in [
            (Call::ScheduleList {}, "list", json!({})),
            (
                change,
                "change",
                json!({"schedule_id": 5, "text": "look", "when": on_the_wire}),
            ),
            (
                add,
                "add",
                json!({"node_id": 3, "text": "look", "when": on_the_wire}),
            ),
            (
                Call::ScheduleDelete { schedule_id: 5 },
                "delete",
                json!({"schedule_id": 5}),
            ),
            (
                Call::ScheduleSend { schedule_id: 5 },
                "send",
                json!({"schedule_id": 5}),
            ),
        ] {
            let line = json!({"id": 1, "method": format!("schedule.{name}"), "params": params});
            same(
                Request {
                    id: 1,
                    call,
                    once: None,
                },
                line,
            );
        }
        let schedule = Schedule {
            id: 5,
            node_id: 3,
            project_id: 1,
            text: "look".into(),
            when,
            zone: Some("Europe/Berlin".into()),
            next_at: Some(8),
            missed_at: Some(7),
            created_at: 6,
        };
        same(
            Event::SchedulesUpdated {
                schedules: vec![schedule],
            },
            json!({"event": "schedules_updated", "schedules": [{"id": 5, "node_id": 3,
                "project_id": 1, "text": "look", "when": on_the_wire, "zone": "Europe/Berlin",
                "next_at": 8, "missed_at": 7, "created_at": 6}]}),
        );
    }

    #[test]
    fn every_form_of_a_time_round_trips_and_one_of_later_reads_as_unknown() {
        let time = TimeOfDay { hour: 0, minute: 5 };
        let on_the_wire = json!({"hour": 0, "minute": 5});
        let hours = NonZeroU32::new(2).unwrap();
        let day = Weekday::Sunday;
        for (when, wire) in [
            (When::Once { at: 7 }, json!({"kind": "once", "at": 7})),
            (
                When::Weekdays { time },
                json!({"kind": "weekdays", "time": on_the_wire}),
            ),
            (
                When::Weekly { day, time },
                json!({"kind": "weekly", "day": "sunday", "time": on_the_wire}),
            ),
            (When::Hours { hours }, json!({"kind": "hours", "hours": 2})),
            (
                When::Limit { account_id: 4 },
                json!({"kind": "limit", "account_id": 4}),
            ),
        ] {
            same(when, wire);
        }
        let later = json!({"kind": "at_full_moon", "moon": 1});
        assert_eq!(
            serde_json::from_value::<When>(later).unwrap(),
            When::Unknown
        );
        let never = json!({"kind": "hours", "hours": 0});
        assert!(serde_json::from_value::<When>(never).is_err());
        let day = serde_json::from_value::<Weekday>(json!("someday")).unwrap();
        assert_eq!(day, Weekday::Unknown);
    }
}
