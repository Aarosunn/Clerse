use super::*;

fn breaks(wb: &Entity<Workbench>, cx: Cx, call: &Call) {
    on_model(wb, cx, |m| {
        m.on_closed("restart");
        m.on_lost(1, call);
    });
}

fn comes_back(wb: &Entity<Workbench>, cx: Cx, list: &[Schedule]) {
    let calls = on_model(wb, cx, Model::on_connected);
    let asks = |c: &&Call| matches!(c, Call::ScheduleList {});
    assert_eq!(calls.iter().filter(asks).count(), 1, "{calls:?}");
    let never = |c: &Call| matches!(c, Call::ScheduleAdd { .. } | Call::ScheduleSend { .. });
    assert!(!calls.iter().any(never), "never sent again: {calls:?}");
    answers(wb, cx, &Call::ScheduleList {}, Ok(json!(list)));
}

#[gpui::test]
fn after_a_reconnect_the_list_is_the_same(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    let all = [once(1, NOW.get() + HOUR), missed(2, NOW.get() - HOUR)];
    hears(&wb, cx, &all);
    on_model(&wb, cx, |m| m.on_closed("restart"));
    comes_back(&wb, cx, &all);
    advance_chats(cx, 1.);
    assert!(is_there(cx, "later-count: 1"));
    assert!(is_there(cx, "missed-2"));
    press(cx, "later-clock");
    says(cx, "set-at-1", "Today 11:12 AM");
    on_model(&wb, cx, |m| m.on_closed("restart"));
    comes_back(&wb, cx, &[]);
    assert!(!is_there(cx, "later-count: 1"));
}

#[gpui::test]
fn a_lost_answer_is_read_from_the_list(cx: &mut TestAppContext) {
    for done in [true, false] {
        let (wb, cx) = a_chat(cx);
        let old = once(1, utc("2027-01-05T14:00:00Z"));
        hears(&wb, cx, std::slice::from_ref(&old));
        opens_later(&wb, cx, WORDS);
        press(cx, "later-kind: Tomorrow");
        press(cx, "later-go");
        let call = asked(&wb, cx).remove(0);
        breaks(&wb, cx, &call);
        assert_eq!(boxed(&wb, cx), WORDS, "until it is known");
        let new = Schedule {
            id: 2,
            ..old.clone()
        };
        let list = if done { vec![old, new] } else { vec![old] };
        comes_back(&wb, cx, &list);
        assert_eq!(asked(&wb, cx), []);
        if done {
            assert_eq!(boxed(&wb, cx), "");
            assert_eq!(said(&wb, cx), "Goes tomorrow at 9:00 AM");
        } else {
            assert_eq!(boxed(&wb, cx), WORDS);
            assert_eq!(said(&wb, cx), "Not set: the daemon did not answer");
        }
    }
}

#[gpui::test]
fn a_lost_answer_about_a_time_that_has_passed_is_not_called_undone(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    opens_later(&wb, cx, WORDS);
    press(cx, "later-kind: Today");
    press(cx, "later-go");
    let call = asked(&wb, cx).remove(0);
    breaks(&wb, cx, &call);
    it_is(NOW.get() + 3 * HOUR);
    comes_back(&wb, cx, &[]);
    assert_eq!(boxed(&wb, cx), WORDS);
    assert!(said(&wb, cx).starts_with("It may have gone out"));
}

#[gpui::test]
fn a_change_lost_in_the_middle_never_leaves_both(cx: &mut TestAppContext) {
    let old = once(1, utc("2027-01-05T13:30:00Z"));
    let new = once(1, utc("2027-01-05T14:30:00Z"));
    for (list, done) in [
        (Some(&new), Ok(())),
        (Some(&old), Err("Not set")),
        (None, Err("It may")),
    ] {
        let (wb, cx) = a_chat(cx);
        hears(&wb, cx, std::slice::from_ref(&old));
        press(cx, "later-clock");
        press(cx, "set-edit-1");
        press(cx, "later-hour: 9 AM");
        press(cx, "later-go");
        let call = asked(&wb, cx).remove(0);
        assert!(matches!(call, Call::ScheduleChange { schedule_id: 1, .. }));
        breaks(&wb, cx, &call);
        comes_back(&wb, cx, list.map_or(&[], std::slice::from_ref));
        assert_eq!(asked(&wb, cx), [], "never changed twice");
        match done {
            Ok(()) => says(cx, "set-at-1", "Tomorrow 9:30 AM"),
            Err(why) => {
                assert!(said(&wb, cx).starts_with(why), "{}", said(&wb, cx));
                assert!(is_there(cx, "later-words"), "what he typed stays");
            }
        }
    }
}

#[gpui::test]
fn without_a_daemon_nothing_is_set_and_the_words_stay(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    opens_later(&wb, cx, WORDS);
    on_model(&wb, cx, |m| m.on_closed("restart"));
    press(cx, "later-go");
    assert_eq!(asked(&wb, cx), []);
    assert_eq!(boxed(&wb, cx), WORDS);
    assert_eq!(said(&wb, cx), "Not set: the daemon did not answer");
}

#[gpui::test]
fn a_cross_that_got_lost_gives_the_row_back(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    let one = once(1, utc("2027-01-05T13:30:00Z"));
    hears(&wb, cx, std::slice::from_ref(&one));
    press(cx, "later-clock");
    press(cx, "set-x-1");
    let call = asked(&wb, cx).remove(0);
    breaks(&wb, cx, &call);
    comes_back(&wb, cx, &[one]);
    says(cx, "set-at-1", "Tomorrow 8:30 AM");
}

#[gpui::test]
fn a_lost_send_now_is_not_sent_again(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    let one = once(1, utc("2027-01-05T13:30:00Z"));
    hears(&wb, cx, std::slice::from_ref(&one));
    press(cx, "later-clock");
    press(cx, "set-now-1");
    let call = asked(&wb, cx).remove(0);
    breaks(&wb, cx, &call);
    comes_back(&wb, cx, &[one]);
    assert_eq!(asked(&wb, cx), []);
    press(cx, "later-clock");
    says(cx, "set-at-1", "Tomorrow 8:30 AM");
    assert!(is_there(cx, "set-now-1"));
}

#[gpui::test]
fn a_lost_send_now_of_a_repeating_one_is_not_called_undone(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    let day = Weekday::Monday;
    let weekly = When::Weekly {
        day,
        time: time(9, 0),
    };
    let one = schedule(1, weekly, utc("2027-01-11T14:00:00Z"));
    hears(&wb, cx, std::slice::from_ref(&one));
    press(cx, "later-clock");
    press(cx, "set-now-1");
    let call = asked(&wb, cx).remove(0);
    breaks(&wb, cx, &call);
    comes_back(&wb, cx, &[one]);
    assert!(said(&wb, cx).contains("may not be done"));
}

#[gpui::test]
fn an_undo_waits_for_the_answer_of_its_cross(cx: &mut TestAppContext) {
    let soon = monday_10_12() + 3_000;
    let one = once(1, soon);
    let delete = Call::ScheduleDelete { schedule_id: 1 };
    let gone = || RpcError::new(ErrorCode::NotFound, "no message with a time 1");
    for (answer, again) in [(Ok(json!(null)), true), (Err(gone()), false)] {
        let (wb, cx) = a_chat(cx);
        hears(&wb, cx, std::slice::from_ref(&one));
        press(cx, "later-clock");
        press(cx, "set-x-1");
        assert_eq!(asked(&wb, cx), std::slice::from_ref(&delete));
        it_is(soon + 500);
        press(cx, "set-undo-1");
        assert_eq!(asked(&wb, cx), [], "it may be on its way");
        says(cx, "set-text-1", WORDS);
        hears(&wb, cx, &[]);
        assert_eq!(asked(&wb, cx), [], "a list without it says nothing");
        answers(&wb, cx, &delete, answer);
        if again {
            let at = NOW.get() + 2_000;
            assert_eq!(asked(&wb, cx), [add(WORDS, When::Once { at })]);
        } else {
            assert_eq!(asked(&wb, cx), [], "never twice");
            assert!(said(&wb, cx).contains("went out before"));
            assert!(!is_there(cx, "set-text-1"));
        }
    }
}

#[gpui::test]
fn an_undo_of_a_lost_cross_sets_nothing_that_may_be_out(cx: &mut TestAppContext) {
    let soon = monday_10_12() + 3_000;
    let late = utc("2027-01-05T13:30:00Z");
    for (at, again) in [(late, true), (soon, false)] {
        for first in ["undo", "break"] {
            let (wb, cx) = a_chat(cx);
            hears(&wb, cx, &[once(1, at)]);
            press(cx, "later-clock");
            press(cx, "set-x-1");
            let delete = asked(&wb, cx).remove(0);
            if first == "undo" {
                press(cx, "set-undo-1");
            }
            breaks(&wb, cx, &delete);
            it_is(soon + 500);
            comes_back(&wb, cx, &[]);
            if first == "break" {
                press(cx, "set-undo-1");
            }
            let expected = again.then(|| add(WORDS, When::Once { at }));
            let expected: Vec<Call> = expected.into_iter().collect();
            assert_eq!(asked(&wb, cx), expected, "{first}");
            if !again {
                assert!(said(&wb, cx).starts_with("It may have gone out"), "{first}");
            }
        }
    }
}

#[gpui::test]
fn the_same_message_of_another_window_counts_as_set_and_is_not_set_twice(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    opens_later(&wb, cx, WORDS);
    press(cx, "later-kind: Tomorrow");
    press(cx, "later-go");
    let call = asked(&wb, cx).remove(0);
    breaks(&wb, cx, &call);
    comes_back(&wb, cx, &[once(7, utc("2027-01-05T14:00:00Z"))]);
    assert_eq!(
        asked(&wb, cx),
        [],
        "one such message is set, and one goes out"
    );
    press(cx, "later-clock");
    says(cx, "set-text-7", WORDS);
}

#[gpui::test]
fn a_send_now_without_a_daemon_leaves_the_row_as_it_was(cx: &mut TestAppContext) {
    for one in [
        missed(1, monday_10_12() - HOUR),
        once(1, utc("2027-01-05T13:30:00Z")),
    ] {
        let is_missed = one.missed_at.is_some();
        let (wb, cx) = a_chat(cx);
        hears(&wb, cx, std::slice::from_ref(&one));
        advance_chats(cx, 1.);
        on_model(&wb, cx, |m| m.on_closed("restart"));
        if !is_missed {
            press(cx, "later-clock");
        }
        press(cx, "set-now-1");
        assert_eq!(asked(&wb, cx), []);
        assert_eq!(said(&wb, cx), "not connected");
        comes_back(&wb, cx, std::slice::from_ref(&one));
        advance_chats(cx, 1.);
        assert_eq!(asked(&wb, cx), [], "never sent by itself");
        if is_missed {
            says(cx, "set-at-1", "Today 9:12 AM missed");
        } else {
            press(cx, "later-clock");
            says(cx, "set-at-1", "Tomorrow 8:30 AM");
        }
        press(cx, "set-now-1");
        assert_eq!(asked(&wb, cx), [Call::ScheduleSend { schedule_id: 1 }]);
    }
}
