use crate::App;
use crate::data::store::{Alarm, Came, NewSchedule, next_after, now_ms};
use crate::errors::{bad_request, internal, not_found};
use crate::execution::start::{check_prompt, not_hidden};
use crate::features::{chat, inbox};
use crate::in_time::in_place;
use clerse_protocol::{ChatMessage, Event, NodeId, RpcError, Schedule, ScheduleId, When};
use jiff::tz::TimeZone;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

const LONGEST_SLEEP_MS: i64 = 60 * 1000;

pub(crate) async fn run(app: Arc<App>, clock: impl Fn() -> i64) {
    loop {
        let mut changed = std::pin::pin!(app.inbox_changed.notified());
        changed.as_mut().enable();
        let next = in_place(|| look(&app, clock()));
        let next = next.map(|at| {
            let sleep = (at - clock()).clamp(0, LONGEST_SLEEP_MS);
            Instant::now() + Duration::from_millis(sleep.unsigned_abs())
        });
        tokio::select! {
            () = changed => {}
            () = tokio::time::sleep_until(next.unwrap_or_else(Instant::now)),
                if next.is_some() => {}
        }
    }
}

fn look(app: &App, now: i64) -> Option<i64> {
    let again = now + LONGEST_SLEEP_MS;
    let all_sent = send_all_due(app, now);
    match nearest(app, now) {
        Ok(next) if all_sent => next,
        Ok(next) => Some(next.map_or(again, |next| next.min(again))),
        Err(e) => {
            let why = e.message;
            eprintln!("clerse-daemon: when a message with a time is due cannot be read: {why}");
            Some(again)
        }
    }
}

fn send_all_due(app: &App, now: i64) -> bool {
    let due = match app.store.alarms() {
        Ok(alarms) => alarms,
        Err(e) => {
            eprintln!("clerse-daemon: the messages with a time cannot be read: {e}");
            return false;
        }
    };
    let mut all_sent = true;
    for alarm in due.iter().take_while(|alarm| alarm.at <= now) {
        if let Err(e) = send_due(app, alarm, now) {
            let (id, why) = (alarm.id, e.message);
            eprintln!("clerse-daemon: schedule {id} is due and could not be sent: {why}");
            all_sent = false;
        }
    }
    all_sent
}

fn nearest(app: &App, now: i64) -> Result<Option<i64>, RpcError> {
    let alarms = app.store.alarms().map_err(internal)?;
    for alarm in alarms.iter().skip_while(|alarm| alarm.at <= now) {
        if !is_put_away(app, alarm.head)? {
            return Ok(Some(alarm.at));
        }
    }
    Ok(None)
}

fn send_due(app: &App, alarm: &Alarm, now: i64) -> Result<(), RpcError> {
    let _order = app.clear_changes();
    if is_put_away(app, alarm.head)? {
        return Ok(());
    }
    let Some(came) = app.store.send_due(alarm.id, now).map_err(internal)? else {
        return Ok(());
    };
    announce(app);
    if came == Came::Sent {
        inbox::notes_changed(app, alarm.head);
    }
    app.inbox_changed.notify_waiters();
    Ok(())
}

fn is_put_away(app: &App, head: NodeId) -> Result<bool, RpcError> {
    let unread = || internal("whether its chat is deleted or archived cannot be read");
    chat::is_put_away(app, head).ok_or_else(unread)
}

fn refuse_put_away(app: &App, head: NodeId) -> Result<(), RpcError> {
    match is_put_away(app, head)? {
        true => Err(bad_request(
            "this chat or its folder is archived, and nothing with a time is sent there: bring it \
             back first",
        )),
        false => Ok(()),
    }
}

pub(crate) fn list(app: &App) -> Result<Vec<Schedule>, RpcError> {
    app.store.visible_schedules().map_err(internal)
}

pub(crate) fn add(app: &App, node: NodeId, text: &str, when: When) -> Result<Schedule, RpcError> {
    let zone = TimeZone::system();
    add_at(app, node, text, when, zone.iana_name(), now_ms())
}

fn add_at(
    app: &App,
    node: NodeId,
    text: &str,
    when: When,
    zone: Option<&str>,
    now: i64,
) -> Result<Schedule, RpcError> {
    check_prompt(text)?;
    let zone = match when {
        When::Once { .. } | When::Hours { .. } | When::Unknown => None,
        When::Daily { .. } | When::Weekdays { .. } | When::Weekly { .. } => {
            Some(zone.ok_or_else(|| {
                bad_request(
                    "this computer does not say by name which time zone it is in, so nobody knows \
                     when its clocks change: set its time zone, or send every so many hours",
                )
            })?)
        }
    };
    let next_at = match when {
        When::Once { at } if at <= now => return Err(bad_request("that time is over")),
        When::Once { at } => at,
        _ => next_after(&when, zone, now, now)
            .map_err(|e| bad_request(e.to_string()))?
            .ok_or_else(|| bad_request("this Clerse does not know that kind of time"))?,
    };
    let _order = app.clear_changes();
    let head = inbox::window(app, node)?.id;
    refuse_put_away(app, head)?;
    let new = NewSchedule {
        head,
        text,
        when: &when,
        zone,
        next_at,
    };
    let added = app.store.add_schedule(&new).map_err(internal)?;
    announce(app);
    app.inbox_changed.notify_waiters();
    Ok(added)
}

pub(crate) fn delete(app: &App, id: ScheduleId) -> Result<(), RpcError> {
    let _order = app.clear_changes();
    one(app, id)?;
    app.store.delete_schedule(id).map_err(internal)?;
    announce(app);
    app.inbox_changed.notify_waiters();
    Ok(())
}

pub(crate) fn send(app: &App, id: ScheduleId) -> Result<ChatMessage, RpcError> {
    let _order = app.clear_changes();
    let head = one(app, id)?.node_id;
    refuse_put_away(app, head)?;
    let waiting = app.store.chat_inbox(head).map_err(internal)?.waiting;
    if waiting.iter().any(|m| m.schedule_id == Some(id)) {
        return Err(bad_request("its last message still waits in this chat"));
    }
    let sent = app.store.send_schedule_now(id).map_err(internal)?;
    let sent = sent.ok_or_else(|| no_schedule(id))?;
    announce(app);
    inbox::announce(app, head)?;
    app.inbox_changed.notify_waiters();
    inbox::message(app, sent)
}

fn one(app: &App, id: ScheduleId) -> Result<Schedule, RpcError> {
    let found = app.store.schedule(id).map_err(internal)?;
    let schedule = found.ok_or_else(|| no_schedule(id))?;
    not_hidden(app, schedule.node_id)?;
    Ok(schedule)
}

fn no_schedule(id: ScheduleId) -> RpcError {
    not_found(format!("no message with a time {id}"))
}

fn announce(app: &App) {
    match app.store.visible_schedules() {
        Ok(schedules) => app.emit_to_all(Event::SchedulesUpdated { schedules }),
        Err(e) => {
            eprintln!("clerse-daemon: no window is told of the messages with a time: {e}");
        }
    }
}

pub(crate) fn windows_went_or_came(app: &App, windows: &HashSet<NodeId>) {
    match app.store.has_schedule_in(windows) {
        Ok(true) => announce(app),
        Ok(false) => {}
        Err(e) => {
            eprintln!("clerse-daemon: no window is told of the messages with a time: {e}");
        }
    }
}

#[cfg(test)]
mod tests;
