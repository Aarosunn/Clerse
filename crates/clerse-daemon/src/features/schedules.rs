use crate::App;
use crate::data::store::{Alarm, Came, Go, NewSchedule, next_after, now_ms};
use crate::errors::{bad_request, internal, not_found};
use crate::execution::start::{account_of_next, check_prompt, not_hidden};
use crate::features::usage::{self, Limit};
use crate::features::{chat, inbox};
use crate::in_time::in_place;
use clerse_protocol::{
    AccountId, ChatMessage, EndReason, Event, NodeId, NodeStatus, RpcError, Schedule, ScheduleId,
    When,
};
use jiff::tz::TimeZone;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

const LONGEST_SLEEP_MS: i64 = 60 * 1000;
const AFTER_RESET_MS: i64 = 5 * 1000;
const LOOK_AGAIN_MS: i64 = 60 * 1000;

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
    let Some(schedule) = app.store.schedule(alarm.id).map_err(internal)? else {
        return Ok(());
    };
    let go = match schedule.when {
        When::Limit { account_id } => once_free(app, alarm.head, account_id, now)?,
        _ => Go::Send { past: None },
    };
    let came = app.store.send_due(alarm.id, now, go).map_err(internal)?;
    let Some(came) = came else {
        return Ok(());
    };
    announce(app);
    if came == Came::Sent {
        inbox::notes_changed(app, alarm.head);
    }
    app.inbox_changed.notify_waiters();
    Ok(())
}

fn once_free(app: &App, head: NodeId, named: AccountId, now: i64) -> Result<Go, RpcError> {
    let chats_own = usage::limit(app, account_of_next(app, head)?, now)?;
    let again = now + LOOK_AGAIN_MS;
    Ok(match usage::limit(app, named, now)?.max(chats_own) {
        Limit::Free => Go::Send {
            past: reply_ended_by_limit(app, head, named)?,
        },
        Limit::Until(at) => Go::Wait(after_reset(at).max(again)),
        Limit::NoTime => Go::Wait(again),
    })
}

fn after_reset(at: i64) -> i64 {
    at.saturating_add(AFTER_RESET_MS)
}

fn reply_ended_by_limit(
    app: &App,
    head: NodeId,
    account: AccountId,
) -> Result<Option<NodeId>, RpcError> {
    let passed = app.store.inbox_opened_after(head).map_err(internal)?;
    let last = inbox::last_reply(app, head)?.filter(|reply| {
        Some(reply.id) != passed
            && reply.account_id == account
            && reply.status == NodeStatus::Error
            && reply.content.end == Some(EndReason::RateLimited)
            && !reply.content.from_session_file
    });
    Ok(last.map(|reply| reply.id))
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
    let (zone, next_at) = checked(app, text, when, zone, now)?;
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

fn checked<'a>(
    app: &App,
    text: &str,
    when: When,
    zone: Option<&'a str>,
    now: i64,
) -> Result<(Option<&'a str>, i64), RpcError> {
    check_prompt(text)?;
    let zone = match when {
        When::Once { .. } | When::Hours { .. } | When::Limit { .. } | When::Unknown => None,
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
        When::Limit { account_id } => reset_of(app, account_id, now)?,
        _ => next_after(&when, zone, now, now)
            .map_err(|e| bad_request(e.to_string()))?
            .ok_or_else(|| bad_request("this Clerse does not know that kind of time"))?,
    };
    Ok((zone, next_at))
}

pub(crate) fn change(
    app: &App,
    id: ScheduleId,
    text: &str,
    when: When,
) -> Result<Schedule, RpcError> {
    let zone = TimeZone::system();
    change_at(app, id, text, when, zone.iana_name(), now_ms())
}

fn change_at(
    app: &App,
    id: ScheduleId,
    text: &str,
    when: When,
    zone: Option<&str>,
    now: i64,
) -> Result<Schedule, RpcError> {
    let _order = app.clear_changes();
    let head = one(app, id)?.node_id;
    refuse_put_away(app, head)?;
    refuse_while_last_waits(app, head, id)?;
    let (zone, next_at) = checked(app, text, when, zone, now)?;
    let new = NewSchedule {
        head,
        text,
        when: &when,
        zone,
        next_at,
    };
    let changed = app.store.change_schedule(id, &new).map_err(internal)?;
    let changed = changed.ok_or_else(|| no_schedule(id))?;
    announce(app);
    app.inbox_changed.notify_waiters();
    Ok(changed)
}

fn reset_of(app: &App, account: AccountId, now: i64) -> Result<i64, RpcError> {
    if app.store.account(account).map_err(internal)?.is_none() {
        return Err(not_found(format!("no account {account}")));
    }
    match usage::limit(app, account, now)? {
        Limit::Free => Err(bad_request(
            "no limit of this account is used up as far as its CLI has said, so there is no reset \
             to wait for",
        )),
        Limit::NoTime => Err(bad_request(
            "a limit of this account is used up, but its CLI has not said when it resets: pick a \
             time instead",
        )),
        Limit::Until(at) => Ok(after_reset(at)),
    }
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
    refuse_while_last_waits(app, head, id)?;
    let sent = app.store.send_schedule_now(id).map_err(internal)?;
    let sent = sent.ok_or_else(|| no_schedule(id))?;
    announce(app);
    inbox::announce(app, head)?;
    app.inbox_changed.notify_waiters();
    inbox::message(app, sent)
}

fn refuse_while_last_waits(app: &App, head: NodeId, id: ScheduleId) -> Result<(), RpcError> {
    let waiting = app.store.chat_inbox(head).map_err(internal)?.waiting;
    match waiting.iter().any(|m| m.schedule_id == Some(id)) {
        true => Err(bad_request("its last message still waits in this chat")),
        false => Ok(()),
    }
}

pub(crate) fn one(app: &App, id: ScheduleId) -> Result<Schedule, RpcError> {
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
