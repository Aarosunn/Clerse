use super::*;
use crate::hub::live::when::Tz;
use clerse_protocol::{
    AccountUsage, AttachmentInput, ChatInbox, ChatMessage, ErrorCode, MessageState, NodeId,
    RpcError, Schedule, TimeOfDay, UsageWindow, Weekday, When, Writer, WrittenBy,
};
use clerse_theme::components::Tone;
use serde_json::Value;
use std::cell::Cell;
use std::num::NonZeroU32;

mod changing;
mod clocks;
mod first;
mod lost;
mod typed;

type Cx<'a> = &'a mut VisualTestContext;

const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;
const WORDS: &str = "Look at the tests again";

thread_local! {
    static NOW: Cell<i64> = const { Cell::new(0) };
}

fn utc(s: &str) -> i64 {
    s.parse::<jiff::Timestamp>().unwrap().as_millisecond()
}

fn monday_10_12() -> i64 {
    utc("2027-01-04T15:12:00Z")
}

fn it_is(at: i64) {
    NOW.set(at);
}

fn sel(name: &str) -> &'static str {
    name.to_owned().leak()
}

fn is_there(cx: Cx, name: &str) -> bool {
    draw(cx);
    cx.debug_bounds(sel(name)).is_some()
}

fn press(cx: Cx, name: &str) {
    click_on(cx, sel(name));
    opened(cx);
}

fn on_model<R>(wb: &Entity<Workbench>, cx: Cx, f: impl FnOnce(&mut Model) -> R) -> R {
    let mut out = None;
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            out = Some(f(&mut l.model));
            l.dirty = true;
        });
    });
    draw(cx);
    out.expect("a live window")
}

fn answers(wb: &Entity<Workbench>, cx: Cx, call: &Call, result: Result<Value, RpcError>) {
    let next = on_model(wb, cx, |m| m.on_response(call, result));
    wb.update(cx, |t, _| t.live_mut().unwrap().outbox.extend(next));
    draw(cx);
}

fn hears(wb: &Entity<Workbench>, cx: Cx, schedules: &[Schedule]) {
    let schedules = schedules.to_vec();
    let event = Event::SchedulesUpdated { schedules };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(event)));
    draw(cx);
}

fn inbox_is(wb: &Entity<Workbench>, cx: Cx, waiting: &[ChatMessage]) {
    let inbox = ChatInbox {
        node_id: 1,
        project_id: 1,
        receives: true,
        paused: None,
        error: None,
        asks_about: None,
        in_row: 0,
        waiting: waiting.to_vec(),
    };
    let event = Event::ChatInboxUpdated { inbox };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(event)));
    draw(cx);
}

fn message(id: i64, schedule: i64, sent_as: Option<NodeId>, created_at: i64) -> ChatMessage {
    ChatMessage {
        id,
        node_id: 1,
        by: WrittenBy {
            writer: Writer::Owner,
            chat: None,
            reply: None,
        },
        state: match sent_as {
            Some(_) => MessageState::Sent,
            None => MessageState::Waiting,
        },
        text: WORDS.into(),
        attachments: vec![],
        goes_along: false,
        created_at,
        sent_as,
        schedule_id: Some(schedule),
    }
}

fn schedule(id: i64, when: When, next_at: i64) -> Schedule {
    Schedule {
        id,
        node_id: 1,
        project_id: 1,
        text: WORDS.into(),
        when,
        zone: None,
        next_at: Some(next_at),
        missed_at: None,
        created_at: 0,
    }
}

pub(super) fn once(id: i64, at: i64) -> Schedule {
    schedule(id, When::Once { at }, at)
}

pub(super) fn missed(id: i64, at: i64) -> Schedule {
    Schedule {
        next_at: None,
        missed_at: Some(at),
        ..once(id, at)
    }
}

fn no(message: &str) -> RpcError {
    RpcError::new(ErrorCode::BadRequest, message)
}

fn used(used: f64, resets_at: Option<i64>) -> AccountUsage {
    let window = UsageWindow {
        id: "five_hour".into(),
        label: "Session".into(),
        used,
        resets_at,
        group: None,
    };
    AccountUsage {
        account_id: 1,
        windows: vec![window],
        received_at: 0,
        refresh_failed: false,
    }
}

fn typed(wb: &Entity<Workbench>, cx: Cx, text: &str) {
    wb.update(cx, |t, cx| {
        t.input.update(cx, |i, cx| {
            i.fill(text.into());
            cx.notify();
        });
    });
    draw(cx);
}

fn boxed(wb: &Entity<Workbench>, cx: Cx) -> String {
    wb.read_with(cx, |t, cx| t.input.read(cx).text().to_string())
}

fn said(wb: &Entity<Workbench>, cx: Cx) -> String {
    draw(cx);
    wb.read_with(cx, |t, cx| {
        let chat = t.scene.selected.expect("a chat");
        let status = t.windows[&chat].read(cx).status.clone();
        status.map_or_default(|(words, tone)| {
            assert_ne!(tone, Tone::News);
            words
        })
    })
}

fn asked(wb: &Entity<Workbench>, cx: Cx) -> Vec<Call> {
    let mut calls = sent_all(wb, cx);
    calls.retain(|c| {
        matches!(
            c,
            Call::ScheduleAdd { .. }
                | Call::ScheduleChange { .. }
                | Call::ScheduleDelete { .. }
                | Call::ScheduleSend { .. }
                | Call::MessageDelete { .. }
                | Call::TurnSend { .. }
        )
    });
    calls
}

fn add(text: &str, when: When) -> Call {
    Call::ScheduleAdd {
        node_id: 1,
        text: text.into(),
        when,
    }
}

fn a_chat(cx: &mut TestAppContext) -> (Entity<Workbench>, Cx<'_>) {
    let (wb, cx) = a_chat_unheard(cx);
    hears(&wb, cx, &[]);
    sent_all(&wb, cx);
    (wb, cx)
}

fn a_chat_unheard(cx: &mut TestAppContext) -> (Entity<Workbench>, Cx<'_>) {
    super::zoom_places::with_fonts(cx);
    it_is(monday_10_12());
    let mut m = live_model();
    m.clock = || NOW.get();
    m.tz = Tz(jiff::tz::TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap());
    cx.update(crate::app::bind_keys);
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    on_model(&wb, cx, |m| m.select(Some(2)));
    super::side::settle(&wb, cx);
    wb.update(cx, |t, cx| {
        let chat = t.scene.windows.iter().find(|w| w.id == 1).unwrap().rect;
        t.camera.zoom = 1.;
        t.camera.pan = point(300. - chat.x, 100. - chat.y);
        cx.notify();
    });
    draw(cx);
    (wb, cx)
}

fn opens_later(wb: &Entity<Workbench>, cx: Cx, text: &str) {
    typed(wb, cx, text);
    press(cx, "later-clock");
    assert!(is_there(cx, "later-menu"));
}

fn says(cx: Cx, name: &str, words: &str) {
    assert!(is_there(cx, &format!("{name}: {words}")), "{name}: {words}");
}

fn time(hour: u8, minute: u8) -> TimeOfDay {
    TimeOfDay { hour, minute }
}

#[gpui::test]
fn each_choice_sends_its_own_time(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    let hours = NonZeroU32::new(4).unwrap();
    let sunday = Weekday::Sunday;
    let table: [(&[&str], &str, When, &str); 7] = [
        (
            &["later-kind: Today", "later-hour: 1 PM", "later-minute: 20"],
            "Send today at 1:20 PM",
            When::Once {
                at: utc("2027-01-04T18:20:00Z"),
            },
            "Goes today at 1:20 PM",
        ),
        (
            &[
                "later-kind: Tomorrow",
                "later-hour: 8 AM",
                "later-minute: 10",
            ],
            "Send tomorrow at 8:10 AM",
            When::Once {
                at: utc("2027-01-05T13:10:00Z"),
            },
            "Goes tomorrow at 8:10 AM",
        ),
        (
            &[
                "later-kind: Pick a day\u{2026}",
                "later-next",
                "later-date: 12",
                "later-hour: 9 AM",
            ],
            "Send Fri, February 12 at 9:10 AM",
            When::Once {
                at: utc("2027-02-12T14:10:00Z"),
            },
            "Goes Fri, February 12 at 9:10 AM",
        ),
        (
            &["later-kind: Every day", "later-minute: 15"],
            "Send every day at 9:15 AM",
            When::Daily { time: time(9, 15) },
            "Goes every day at 9:15 AM",
        ),
        (
            &["later-kind: Weekdays", "later-hour: 10 AM"],
            "Send on weekdays at 10:15 AM",
            When::Weekdays { time: time(10, 15) },
            "Goes on weekdays at 10:15 AM",
        ),
        (
            &["later-kind: Once a week", "later-day: Sun"],
            "Send every Sunday at 10:15 AM",
            When::Weekly {
                day: sunday,
                time: time(10, 15),
            },
            "Goes on Sundays at 10:15 AM",
        ),
        (
            &["later-kind: Every few hours", "later-every: 4 hours"],
            "Send every 4 hours, first at 2:12 PM",
            When::Hours { hours },
            "Goes every 4 hours",
        ),
    ];
    for (i, (clicks, button, when, goes)) in table.into_iter().enumerate() {
        opens_later(&wb, cx, WORDS);
        for on in clicks {
            press(cx, on);
        }
        says(cx, "later-go", button);
        press(cx, "later-go");
        let call = add(WORDS, when);
        assert_eq!(asked(&wb, cx), std::slice::from_ref(&call), "{button}");
        assert_eq!(boxed(&wb, cx), WORDS, "not before the daemon says yes");
        press(cx, "later-go");
        assert_eq!(asked(&wb, cx), [], "one click, one message");
        let new = schedule(i as i64 + 1, when, NOW.get() + HOUR);
        answers(&wb, cx, &call, Ok(json!(new)));
        assert_eq!(boxed(&wb, cx), "");
        assert_eq!(said(&wb, cx), goes);
        opened(cx);
        assert!(!is_there(cx, "later-menu"));
    }
    let input = wb.read_with(cx, |t, _| t.input.clone());
    input.update(cx, |i, cx| i.replace(0..0, "n", cx));
    assert_eq!(said(&wb, cx), "", "typing clears the line");
}

#[gpui::test]
fn what_the_daemon_refuses_stays_in_the_box(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    opens_later(&wb, cx, WORDS);
    press(cx, "later-kind: Tomorrow");
    press(cx, "later-go");
    let call = asked(&wb, cx).remove(0);
    answers(&wb, cx, &call, Err(no("this chat is archived")));
    assert_eq!(boxed(&wb, cx), WORDS);
    assert!(said(&wb, cx).starts_with("Not set: this chat is archived"));
    opened(cx);
    assert!(!is_there(cx, "later-menu"));
    opens_later(&wb, cx, WORDS);
    press(cx, "later-go");
    assert_eq!(asked(&wb, cx), [call], "the same choice again");
}

#[gpui::test]
fn what_was_typed_meanwhile_stays(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    opens_later(&wb, cx, WORDS);
    press(cx, "later-go");
    let call = asked(&wb, cx).remove(0);
    typed(&wb, cx, "something else");
    let new = once(1, NOW.get() + HOUR);
    answers(&wb, cx, &call, Ok(json!(new)));
    assert_eq!(boxed(&wb, cx), "something else");
}

#[gpui::test]
fn a_list_from_the_daemon_is_drawn_and_its_buttons_ask(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    assert!(!is_there(cx, "later-count: 1"));
    let day = Weekday::Monday;
    let weekly = When::Weekly {
        day,
        time: time(9, 0),
    };
    let other = Schedule {
        node_id: 77,
        ..once(9, NOW.get() + HOUR)
    };
    let all = [
        schedule(2, weekly, utc("2027-01-11T14:00:00Z")),
        once(1, utc("2027-01-05T13:30:00Z")),
        other,
    ];
    hears(&wb, cx, &all);
    assert!(is_there(cx, "later-count: 2"));
    press(cx, "later-clock");
    says(cx, "set-at-1", "Tomorrow 8:30 AM");
    says(cx, "set-at-2", "Mondays 9:00 AM");
    says(cx, "set-text-1", WORDS);
    let top = |cx: Cx, name| cx.debug_bounds(name).unwrap().top();
    assert!(
        top(cx, "set-at-1") < top(cx, "set-at-2"),
        "the next one first"
    );

    press(cx, "set-x-1");
    assert_eq!(asked(&wb, cx), [Call::ScheduleDelete { schedule_id: 1 }]);
    hears(&wb, cx, &all[..1]);
    says(cx, "set-at-1", "Tomorrow 8:30 AM removed");
    assert!(is_there(cx, "later-count: 1"));
    let delete = Call::ScheduleDelete { schedule_id: 1 };
    answers(&wb, cx, &delete, Ok(json!(null)));
    press(cx, "set-undo-1");
    let again = add(WORDS, all[1].when);
    assert_eq!(asked(&wb, cx), [again]);
    says(cx, "set-at-1", "Tomorrow 8:30 AM");
    let back = Schedule {
        id: 3,
        ..all[1].clone()
    };
    hears(&wb, cx, &[all[0].clone(), back]);
    says(cx, "set-at-3", "Tomorrow 8:30 AM");
    assert!(!is_there(cx, "set-at-1"), "one row, not two");

    press(cx, "set-x-3");
    hears(&wb, cx, &all[..1]);
    asked(&wb, cx);
    advance_chats(cx, 6.5);
    assert!(!is_there(cx, "set-at-3"), "gone after six seconds");

    press(cx, "set-now-2");
    assert_eq!(asked(&wb, cx), [Call::ScheduleSend { schedule_id: 2 }]);
    opened(cx);
    assert!(!is_there(cx, "later-menu"));
    press(cx, "later-clock");
    says(cx, "set-at-2", "Mondays 9:00 AM waiting");
    assert!(!is_there(cx, "set-now-2"), "not twice");
}

#[gpui::test]
fn nothing_set_says_so(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    opens_later(&wb, cx, WORDS);
    press(cx, "later-tab-list");
    says(cx, "later-none", "Nothing scheduled");
}

#[gpui::test]
fn a_missed_one_stands_in_the_box_with_its_word(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    let yesterday = utc("2027-01-03T19:00:00Z");
    hears(&wb, cx, &[missed(1, yesterday)]);
    advance_chats(cx, 1.);
    assert!(is_there(cx, "missed-1"));
    says(cx, "set-at-1", "Yesterday 2:00 PM missed");
    assert!(
        !is_there(cx, "later-count: 1"),
        "it does not wait for its time"
    );

    press(cx, "set-x-1");
    assert_eq!(asked(&wb, cx), [], "a past time cannot be set again");
    says(cx, "set-at-1", "Yesterday 2:00 PM removed");
    press(cx, "set-undo-1");
    says(cx, "set-at-1", "Yesterday 2:00 PM missed");
    advance_chats(cx, 7.);
    assert_eq!(asked(&wb, cx), [], "undone");
    press(cx, "set-x-1");
    advance_chats(cx, 7.);
    assert_eq!(asked(&wb, cx), [Call::ScheduleDelete { schedule_id: 1 }]);
    hears(&wb, cx, &[missed(2, yesterday)]);
    advance_chats(cx, 1.);
    assert!(!is_there(cx, "missed-1"));

    press(cx, "set-now-2");
    assert_eq!(asked(&wb, cx), [Call::ScheduleSend { schedule_id: 2 }]);
    hears(&wb, cx, &[]);
    inbox_is(&wb, cx, &[message(5, 2, None, NOW.get())]);
    says(cx, "set-at-2", "Yesterday 2:00 PM waiting");
    assert!(!is_there(cx, "set-now-2"));
    let call = Call::ScheduleSend { schedule_id: 2 };
    answers(&wb, cx, &call, Ok(json!(message(5, 2, None, NOW.get()))));
    assert!(is_there(cx, "missed-2"), "until it has gone out");
    inbox_is(&wb, cx, &[]);
    advance_chats(cx, 1.);
    assert!(!is_there(cx, "missed-2"));
}

#[gpui::test]
fn each_cross_on_a_missed_one_gives_its_own_six_seconds(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    hears(&wb, cx, &[missed(1, utc("2027-01-03T19:00:00Z"))]);
    advance_chats(cx, 1.);

    press(cx, "set-x-1");
    advance_chats(cx, 2.);
    press(cx, "set-undo-1");
    press(cx, "set-x-1");
    advance_chats(cx, 5.);
    says(cx, "set-at-1", "Yesterday 2:00 PM removed");
    assert_eq!(asked(&wb, cx), [], "the first cross was undone");
    assert!(is_there(cx, "set-undo-1"));

    advance_chats(cx, 1.5);
    assert_eq!(asked(&wb, cx), [Call::ScheduleDelete { schedule_id: 1 }]);
    assert!(!is_there(cx, "missed-1"));
}

#[gpui::test]
fn a_cross_after_a_refused_one_gives_its_own_six_seconds(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    hears(&wb, cx, &[once(1, utc("2027-01-05T13:30:00Z"))]);
    press(cx, "later-clock");
    let delete = Call::ScheduleDelete { schedule_id: 1 };

    press(cx, "set-x-1");
    assert_eq!(asked(&wb, cx), std::slice::from_ref(&delete));
    answers(&wb, cx, &delete, Err(no("try again")));
    says(cx, "set-at-1", "Tomorrow 8:30 AM");
    advance_chats(cx, 2.);

    press(cx, "set-x-1");
    assert_eq!(asked(&wb, cx), std::slice::from_ref(&delete));
    hears(&wb, cx, &[]);
    answers(&wb, cx, &delete, Ok(json!(null)));
    advance_chats(cx, 5.);
    assert!(is_there(cx, "set-undo-1"), "the second cross still stands");
    advance_chats(cx, 1.5);
    assert!(!is_there(cx, "set-at-1"));
}

#[gpui::test]
fn more_than_three_missed_ones_open_with_a_click(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    let at = |id: i64| missed(id, NOW.get() - 10 * HOUR + id * MIN);
    hears(&wb, cx, &[1, 2, 3].map(at));
    advance_chats(cx, 1.);
    let shown = |cx: Cx| {
        (1..=5)
            .filter(|id| is_there(cx, &format!("missed-{id}")))
            .count()
    };
    assert_eq!(shown(cx), 3);
    hears(&wb, cx, &[1, 2, 3, 4, 5].map(at));
    advance_chats(cx, 1.);
    assert_eq!(shown(cx), 2);
    says(cx, "missed-more", "3 more");
    press(cx, "missed-more");
    advance_chats(cx, 1.);
    assert_eq!(shown(cx), 5);
    says(cx, "missed-more", "Less");
}

#[gpui::test]
fn with_a_file_or_no_text_it_says_so_and_sends_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    press(cx, "later-clock");
    assert_eq!(said(&wb, cx), "Write the message first");
    assert!(!is_there(cx, "later-menu"));
    let file = AttachmentInput {
        kind: clerse_protocol::AttachmentKind::File,
        name: "notes.txt".into(),
        media_type: None,
        data: "aGk=".into(),
        upload: None,
    };
    typed(&wb, cx, WORDS);
    on_model(&wb, cx, |m| m.attach(file));
    press(cx, "later-clock");
    assert_eq!(said(&wb, cx), "Only text can wait, not a file");
    assert!(!is_there(cx, "later-menu"));

    hears(&wb, cx, &[once(1, NOW.get() + HOUR)]);
    press(cx, "later-clock");
    press(cx, "later-tab-new");
    says(cx, "later-go", "Only text can wait, not a file");
    press(cx, "later-go");
    assert_eq!(asked(&wb, cx), []);
    assert_eq!(boxed(&wb, cx), WORDS);
}

#[gpui::test]
fn the_limits_reset_is_offered_only_while_it_is_used_up(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    let resets = utc("2027-01-04T18:00:00Z");
    let limit = "later-kind: When my limit resets";
    for (usage, offered) in [
        (used(0.9, Some(resets)), false),
        (used(1., None), false),
        (used(1., Some(NOW.get() - MIN)), false),
        (used(1., Some(resets)), true),
    ] {
        on_model(&wb, cx, |m| m.usage = vec![usage.clone()]);
        opens_later(&wb, cx, WORDS);
        assert_eq!(is_there(cx, limit), offered, "{usage:?}");
        cx.simulate_keystrokes("escape");
        opened(cx);
        assert!(!is_there(cx, "later-menu"));
    }
    opens_later(&wb, cx, WORDS);
    press(cx, limit);
    says(
        cx,
        "later-tells",
        "Your session limit resets today at 1:00 PM",
    );
    says(cx, "later-go", "Send when my limit resets, 1:00 PM");
    press(cx, "later-go");
    let when = When::Limit { account_id: 1 };
    assert_eq!(asked(&wb, cx), [add(WORDS, when)]);
    let new = schedule(1, when, resets + 5_000);
    hears(&wb, cx, std::slice::from_ref(&new));
    answers(&wb, cx, &add(WORDS, when), Ok(json!(new)));
    assert_eq!(said(&wb, cx), "Goes when your limit resets");
    press(cx, "later-clock");
    says(cx, "set-at-1", "Limit resets 1:00 PM");
}
