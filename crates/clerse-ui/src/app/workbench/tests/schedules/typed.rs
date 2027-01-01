use super::super::unsent::{finds, left};
use super::*;
use crate::state::unsent::Unsent;

const TYPED: &str = "Only the slow tests";

fn tomorrow() -> Schedule {
    once(1, utc("2027-01-05T13:30:00Z"))
}

fn types(cx: Cx, id: i64, text: &str) {
    press(cx, &format!("set-edit-{id}"));
    cx.simulate_keystrokes("ctrl-a delete");
    cx.simulate_input(text);
    draw(cx);
}

fn types_a_change(wb: &Entity<Workbench>, cx: Cx, schedules: &[Schedule]) {
    hears(wb, cx, schedules);
    press(cx, "later-clock");
    types(cx, schedules[0].id, TYPED);
}

fn saves(wb: &Entity<Workbench>, cx: Cx) -> (i64, String, Call) {
    press(cx, "later-go");
    let mut calls = asked(wb, cx);
    assert_eq!(calls.len(), 1, "{calls:?}");
    let call = calls.remove(0);
    let Call::ScheduleChange {
        schedule_id, text, ..
    } = &call
    else {
        panic!("{call:?}");
    };
    (*schedule_id, text.clone(), call)
}

fn is_kept(wb: &Entity<Workbench>, cx: Cx, text: &str) -> bool {
    format!("{:?}", left(wb, cx)).contains(text)
}

#[gpui::test]
fn the_words_of_a_change_stay_however_the_menu_closes(cx: &mut TestAppContext) {
    for way in ["the clock", "beside the menu", "the other tab"] {
        let (wb, cx) = a_chat(cx);
        types_a_change(&wb, cx, &[tomorrow()]);
        match way {
            "the clock" => press(cx, "later-clock"),
            "beside the menu" => {
                cx.simulate_click(point(px(40.), px(500.)), Modifiers::default());
                opened(cx);
            }
            _ => press(cx, "later-tab-new"),
        }
        assert!(!is_there(cx, "later-words"), "{way}");
        if way == "the other tab" {
            press(cx, "later-tab-list");
        } else {
            assert!(!is_there(cx, "later-menu"), "{way}");
            press(cx, "later-clock");
        }
        says(cx, "set-text-1", WORDS);
        press(cx, "set-edit-1");
        assert_eq!(saves(&wb, cx).1, TYPED, "{way}");
    }
}

#[gpui::test]
fn only_cancel_and_escape_give_the_words_up(cx: &mut TestAppContext) {
    for way in ["cancel", "escape"] {
        let (wb, cx) = a_chat(cx);
        types_a_change(&wb, cx, &[tomorrow()]);
        press(cx, "later-clock");
        press(cx, "later-clock");
        press(cx, "set-edit-1");
        assert!(is_kept(&wb, cx, TYPED), "{way}");
        match way {
            "cancel" => press(cx, "later-cancel"),
            _ => cx.simulate_keystrokes("escape"),
        }
        opened(cx);
        assert!(!is_kept(&wb, cx, TYPED), "{way}");
        press(cx, "set-edit-1");
        assert_eq!(saves(&wb, cx).1, WORDS, "{way}");
    }
}

#[gpui::test]
fn the_words_of_a_change_outlive_the_app(cx: &mut TestAppContext) {
    for open in [true, false] {
        let (wb, first) = a_chat(cx);
        types_a_change(&wb, first, &[tomorrow()]);
        if !open {
            press(first, "later-clock");
        }
        let all: Vec<Unsent> = left(&wb, first);
        assert_eq!(all.len(), 1, "{all:?}");

        let (wb, cx) = a_chat_unheard(cx);
        finds(&wb, cx, all);
        assert_eq!(boxed(&wb, cx), "", "nobody knows yet whether it is set");
        hears(&wb, cx, &[tomorrow()]);
        assert!(is_kept(&wb, cx, TYPED));
        press(cx, "later-clock");
        press(cx, "set-edit-1");
        assert_eq!(saves(&wb, cx).1, TYPED);
    }
}

#[gpui::test]
fn the_words_go_to_no_other_message_of_the_same_number(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    types_a_change(&wb, cx, &[tomorrow()]);
    press(cx, "later-clock");
    let other = Schedule {
        created_at: 5,
        ..tomorrow()
    };
    hears(&wb, cx, &[other]);
    assert_eq!(boxed(&wb, cx), TYPED);
    press(cx, "later-clock");
    press(cx, "later-tab-list");
    press(cx, "set-edit-1");
    assert_eq!(saves(&wb, cx).1, WORDS);
}

#[gpui::test]
fn when_its_message_is_gone_the_words_are_in_the_text_box(cx: &mut TestAppContext) {
    for open in [true, false] {
        let (wb, cx) = a_chat(cx);
        types_a_change(&wb, cx, &[tomorrow()]);
        if !open {
            press(cx, "later-clock");
        }
        typed(&wb, cx, "In the box");
        hears(&wb, cx, &[]);
        if open {
            assert!(is_there(cx, "later-words"), "he is still typing");
            press(cx, "later-clock");
        }
        assert_eq!(boxed(&wb, cx), format!("{TYPED}\n\nIn the box"), "{open}");
        assert!(said(&wb, cx).contains("is gone"), "{}", said(&wb, cx));
        draw(cx);
        assert_eq!(left(&wb, cx).len(), 1, "once, in the box");
    }
}

#[gpui::test]
fn while_the_old_words_wait_in_the_chat_the_new_ones_stay(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    types_a_change(&wb, cx, &[tomorrow()]);
    press(cx, "later-clock");
    inbox_is(&wb, cx, &[message(9, 1, None, NOW.get())]);
    hears(&wb, cx, &[]);
    assert_eq!(boxed(&wb, cx), "");
    assert!(is_kept(&wb, cx, TYPED));
    inbox_is(&wb, cx, &[]);
    assert_eq!(boxed(&wb, cx), TYPED);
}

#[gpui::test]
fn a_new_one_that_is_set_leaves_an_open_change_alone(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    hears(&wb, cx, &[tomorrow()]);
    opens_later(&wb, cx, "A new one");
    press(cx, "later-kind: Tomorrow");
    press(cx, "later-go");
    let call = asked(&wb, cx).remove(0);
    press(cx, "later-tab-list");
    types(cx, 1, TYPED);
    let new = Schedule {
        text: "A new one".into(),
        ..once(2, utc("2027-01-05T14:00:00Z"))
    };
    hears(&wb, cx, &[tomorrow(), new.clone()]);
    answers(&wb, cx, &call, Ok(json!(new)));
    assert_eq!(boxed(&wb, cx), "");
    assert!(is_there(cx, "later-words"), "he is still typing");
    says(cx, "later-go", "Save for tomorrow at 8:30 AM");
    let (id, text, _) = saves(&wb, cx);
    assert_eq!((id, &*text), (1, TYPED));
}

#[gpui::test]
fn a_refused_new_one_is_not_said_on_the_button_of_a_change(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    hears(&wb, cx, &[tomorrow()]);
    opens_later(&wb, cx, "A new one");
    press(cx, "later-go");
    let call = asked(&wb, cx).remove(0);
    press(cx, "later-tab-list");
    types(cx, 1, TYPED);
    answers(&wb, cx, &call, Err(no("that time is over")));
    assert_eq!(boxed(&wb, cx), "A new one");
    assert_eq!(said(&wb, cx), "Not set: that time is over");
    says(cx, "later-go", "Save for tomorrow at 8:30 AM");
}

#[gpui::test]
fn a_saved_change_closes_no_other_editor(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    let all = [tomorrow(), once(2, utc("2027-01-05T15:00:00Z"))];
    types_a_change(&wb, cx, &all);
    let (_, _, call) = saves(&wb, cx);
    press(cx, "later-tab-list");
    types(cx, 2, "Words for the other");
    let new = Schedule {
        text: TYPED.into(),
        ..tomorrow()
    };
    hears(&wb, cx, &[new.clone(), all[1].clone()]);
    answers(&wb, cx, &call, Ok(json!(new)));
    assert!(!is_kept(&wb, cx, TYPED), "the daemon has it");
    let (id, text, _) = saves(&wb, cx);
    assert_eq!((id, &*text), (2, "Words for the other"));
}

#[gpui::test]
fn what_is_typed_after_save_stays_in_the_editor(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    types_a_change(&wb, cx, &[tomorrow()]);
    let (_, _, call) = saves(&wb, cx);
    cx.simulate_input(" and more");
    let new = Schedule {
        text: TYPED.into(),
        ..tomorrow()
    };
    hears(&wb, cx, std::slice::from_ref(&new));
    answers(&wb, cx, &call, Ok(json!(new)));
    assert_eq!(saves(&wb, cx).1, format!("{TYPED} and more"));
}

#[gpui::test]
fn a_change_refused_after_the_menu_closed_keeps_its_words(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    types_a_change(&wb, cx, &[tomorrow()]);
    let (_, _, call) = saves(&wb, cx);
    press(cx, "later-clock");
    let waits = no("its last message still waits in this chat");
    answers(&wb, cx, &call, Err(waits));
    assert!(said(&wb, cx).contains("still waits"));
    press(cx, "later-clock");
    press(cx, "set-edit-1");
    assert_eq!(saves(&wb, cx).1, TYPED);
}
