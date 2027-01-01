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
    let (wb, cx) = a_chat(cx);
    let old = once(1, utc("2027-01-05T13:30:00Z"));
    hears(&wb, cx, std::slice::from_ref(&old));
    press(cx, "later-clock");
    press(cx, "set-edit-1");
    press(cx, "later-hour: 9 AM");
    press(cx, "later-go");
    let call = asked(&wb, cx).remove(0);
    breaks(&wb, cx, &call);
    let new = once(2, utc("2027-01-05T14:30:00Z"));
    let both = [old, new];
    comes_back(&wb, cx, &both);
    let delete = Call::ScheduleDelete { schedule_id: 1 };
    assert_eq!(asked(&wb, cx), std::slice::from_ref(&delete));
    breaks(&wb, cx, &delete);
    comes_back(&wb, cx, &both);
    assert_eq!(asked(&wb, cx), [delete], "still there, so once more");
    hears(&wb, cx, &both[1..]);
    breaks(&wb, cx, &Call::ScheduleList {});
    comes_back(&wb, cx, &both[1..]);
    assert_eq!(asked(&wb, cx), []);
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
