//! A question card is answered on purpose: what a stray key, a second click or a held key does.

use super::requests::{click_decision_of, decision_of, let_go_on, press_on};
use super::*;
use std::time::Duration;

const PAUSE: Duration = Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);

/// Request "q" in the open chat with `n` questions, two options each (none: whether a command may
/// run), drawn and read.
fn asked(cx: &mut TestAppContext, n: usize) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let mut ask = permission("q", 1);
    if n > 0 {
        ask.tool_name = "AskUserQuestion".into();
        ask.kind = crate::fixtures::kind_of("AskUserQuestion");
        let options = json!([{"label": "A"}, {"label": "B"}]);
        let q = |i| json!({"question": format!("{i}?"), "options": options});
        ask.input = json!({"questions": (0..n).map(q).collect::<Vec<_>>()});
    }
    let msg = Incoming::msg(ServerMsg::event(Event::ControlRequest(ask)));
    incoming(&wb, cx, msg);
    pause(&wb, cx);
    sent(&wb, cx);
    (wb, cx)
}

fn pause(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    land_rows(wb, cx);
    opened(cx);
    cx.executor().advance_clock(PAUSE);
    draw(cx);
}

/// How many questions have an answer.
fn given(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> usize {
    wb.read_with(cx, |t, _| t.live_ref().unwrap().model.question_index())
}

/// One press of `key` as the keyboard sends it, or a repeat of it while it is `held`.
fn press_key(cx: &mut VisualTestContext, key: &str, held: bool) {
    let mut keystroke = gpui::Keystroke::parse(key).unwrap();
    if key.len() == 1 {
        keystroke.key_char = Some(key.into());
    }
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke,
        is_held: held,
    });
    draw(cx);
}

/// Pressed on an answer while a key answers the question: the next one, in its place, has no answer.
#[gpui::test]
fn a_press_on_an_answer_never_ends_on_the_next_question(cx: &mut TestAppContext) {
    let (wb, cx) = asked(cx, 2);
    let first = decision_of(&wb, cx, "q", "1");
    press_on(cx, first);
    press_key(cx, "2", false);
    assert_eq!(given(&wb, cx), 1);
    pause(&wb, cx);
    let next = decision_of(&wb, cx, "q", "1");
    let_go_on(cx, next);
    assert_eq!((given(&wb, cx), responses(&sent(&wb, cx))), (1, vec![]));
}

/// The connection is back before its loss is told: a question that is still here takes its time from
/// the daemon's list, and keeps the answer given so far.
#[gpui::test]
fn a_kept_question_takes_its_time_from_the_daemons_list(cx: &mut TestAppContext) {
    let (wb, cx) = asked(cx, 2);
    press_key(cx, "1", false);
    let asked = Call::EventsSubscribe { project_id: 1 };
    let now = crate::chat::live::unix_ms();
    for time in [(Some(now + 60_000), Some(now)), (None, None)] {
        wb.update(cx, |t, _| {
            let m = &mut t.live_mut().unwrap().model;
            m.on_closed("gone");
            m.on_connected();
            let mut waits = m.permissions.clone();
            (waits[0].deadline_ms, waits[0].counts_from) = time;
            m.on_response(&asked, Ok(json!(waits)));
            let [p] = &m.permissions[..] else {
                panic!("{:?}", m.permissions)
            };
            assert_eq!((p.deadline_ms, p.counts_from), time);
            assert_eq!(m.question_index(), 1);
        });
    }
}

/// `i` leads to the text box and is no answer.
#[gpui::test]
fn i_goes_to_the_text_box_and_answers_no_card(cx: &mut TestAppContext) {
    for questions in [1, 2, 0] {
        let (wb, cx) = asked(cx, questions);
        cx.simulate_keystrokes("i");
        draw(cx);
        assert_eq!(responses(&sent(&wb, cx)), [], "{questions}");
        assert_eq!(given(&wb, cx), 0);
        assert!(wb.update_in(cx, |t, w, cx| t.input.read(cx).focus.is_focused(w)));
        cx.simulate_input("1 y");
        let text = wb.read_with(cx, |t, cx| t.input.read(cx).text().to_string());
        assert_eq!(text, "1 y", "all of it, and no `i`");
        assert_eq!(responses(&sent(&wb, cx)), []);
    }
}

/// The next question stands where the last one did: it takes a click only once it can be read.
#[gpui::test]
fn a_double_click_or_a_quick_second_key_answers_one_question(cx: &mut TestAppContext) {
    for click in [true, false] {
        let (wb, cx) = asked(cx, 3);
        let one = |cx: &mut VisualTestContext| {
            if click {
                let button = decision_of(&wb, cx, "q", "1");
                let at = cx.debug_bounds(button).unwrap().center();
                cx.simulate_click(at, Modifiers::none());
                draw(cx);
            } else {
                press_key(cx, "1", false);
            }
        };
        one(cx);
        assert_eq!(given(&wb, cx), 1);
        one(cx);
        one(cx);
        assert_eq!(given(&wb, cx), 1, "not read yet (click: {click})");
        let said = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
        assert!(said.starts_with("nothing answered"), "{said}");
        for n in [2, 3] {
            pause(&wb, cx);
            one(cx);
            if n < 3 {
                assert_eq!(given(&wb, cx), n);
            }
        }
        assert_eq!(responses(&sent(&wb, cx)).len(), 1);
    }
}

/// The click may come before the next question is even drawn.
#[gpui::test]
fn two_clicks_in_one_frame_answer_one_question(cx: &mut TestAppContext) {
    let (wb, cx) = asked(cx, 2);
    click_decision_of(&wb, cx, "q", "1");
    click_decision_of(&wb, cx, "q", "1");
    assert_eq!(given(&wb, cx), 1);
    assert_eq!(responses(&sent(&wb, cx)), []);
}

/// A held Enter is one press: it reaches neither the next question nor the next card.
#[gpui::test]
fn a_held_enter_answers_one_question(cx: &mut TestAppContext) {
    let (wb, cx) = asked(cx, 3);
    press_key(cx, "enter", false);
    assert_eq!(given(&wb, cx), 1, "the row of the cursor");
    for _ in 0..4 {
        cx.executor().advance_clock(PAUSE);
        press_key(cx, "enter", true);
        assert_eq!(given(&wb, cx), 1);
    }
    // Let go: Enter counts again once the question has stood there for a moment.
    press_key(cx, "enter", false);
    assert_eq!(given(&wb, cx), 1, "the pause began again");
    cx.executor().advance_clock(PAUSE);
    press_key(cx, "enter", false);
    assert_eq!(given(&wb, cx), 2);
    assert_eq!(responses(&sent(&wb, cx)), []);
}

/// Ticks change nothing under the pointer: they stay as quick as one likes.
#[gpui::test]
fn ticks_wait_for_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = asked(cx, 1);
    let mut ask = permission("s", 1);
    ask.tool_name = "AskUserQuestion".into();
    ask.kind = crate::fixtures::kind_of("AskUserQuestion");
    ask.input = json!({"questions": [{"question": "Which?", "multiSelect": true,
        "options": [{"label": "A"}, {"label": "B"}]}]});
    cx.simulate_keystrokes("1");
    assert_eq!(responses(&sent(&wb, cx)).len(), 1);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.permissions.clear());
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::ControlRequest(ask))),
    );
    pause(&wb, cx);
    cx.simulate_keystrokes("1 2 1 1");
    let ticked = wb.read_with(cx, |t, _| {
        t.live_ref().unwrap().model.ticked.options.clone()
    });
    assert_eq!(ticked.into_iter().collect::<Vec<_>>(), [0, 1]);
}

/// The countdown on the card of the open question.
fn seconds_left(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<u32> {
    wb.read_with(cx, |t, _| {
        let items = t.scene.windows.iter().flat_map(|w| match &w.body {
            Body::Thread { items, .. } => &items[..],
            _ => &[],
        });
        let mut cards = items.filter_map(|i| match i {
            Item::Permission(p) => Some(p.seconds_left),
            _ => None,
        });
        cards.next().expect("the card")
    })
}

/// A question waits, and Settings are one click from "Don't wait": then its card counts down, as the
/// daemon says, and it stops when any window turns it back. The card stays the same question.
#[gpui::test]
fn the_setting_reaches_a_question_that_waits(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let mut ask = permission("q", 1);
    ask.tool_name = "AskUserQuestion".into();
    ask.kind = crate::fixtures::kind_of("AskUserQuestion");
    ask.input = json!({"questions": [{"question": "Which?", "options": [{"label": "A"}]}]});
    ask.deadline_ms = None;
    let pending = json!([ask]);
    let ask = ServerMsg::event(Event::ControlRequest(ask));
    incoming(&wb, cx, Incoming::msg(ask));
    pause(&wb, cx);
    assert_eq!(seconds_left(&wb, cx), None);
    sent(&wb, cx);

    click_on(cx, "rail-Settings");
    click_on(cx, "settings-nav-1");
    click_on(cx, "settings-questions-1");
    let set = Call::SettingsSet {
        scope: "global".into(),
        key: "questions_wait".into(),
        value: json!(false),
    };
    assert!(sent(&wb, cx).contains(&set));
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(view_of(&wb, cx), View::Canvas);

    let now = crate::chat::live::unix_ms();
    let deadline = |deadline_ms, counts_from| {
        Incoming::msg(ServerMsg::event(Event::PermissionDeadline {
            request_id: "q".into(),
            deadline_ms,
            counts_from,
        }))
    };
    incoming(&wb, cx, deadline(Some(now + 60_000), Some(now)));
    draw(cx);
    let left = seconds_left(&wb, cx).expect("it counts down");
    assert!((30..=60).contains(&left), "{left}");
    incoming(&wb, cx, deadline(None, None));
    draw(cx);
    assert_eq!(seconds_left(&wb, cx), None);

    // The connection is made again: the list says how it stands now.
    let asked = Call::EventsSubscribe { project_id: 1 };
    wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        m.on_disconnected("gone");
        m.on_connected();
        m.on_response(&asked, Ok(pending));
        assert_eq!(m.permissions.len(), 1);
        assert_eq!(m.permissions[0].deadline_ms, None);
    });
}
