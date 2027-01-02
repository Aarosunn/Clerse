use super::*;

#[gpui::test]
fn a_time_that_is_over_is_not_offered(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    opens_later(&wb, cx, WORDS);
    press(cx, "later-kind: Today");
    assert!(!is_there(cx, "later-hour: 9 AM"));
    assert!(is_there(cx, "later-hour: 10 AM"));
    press(cx, "later-hour: 10 AM");
    assert!(!is_there(cx, "later-minute: 10"));
    press(cx, "later-minute: 15");
    it_is(monday_10_12() + 4 * MIN);
    press(cx, "later-go");
    assert_eq!(asked(&wb, cx), [], "10:15 has gone by while the menu stood");
    says(cx, "later-go", "Send today at 10:20 AM");
    it_is(utc("2027-01-05T04:56:00Z"));
    press(cx, "later-kind: Tomorrow");
    assert!(
        !is_there(cx, "later-kind: Today"),
        "nothing is left of today"
    );
}

#[gpui::test]
fn a_choice_left_open_over_midnight_keeps_the_day_it_showed(cx: &mut TestAppContext) {
    for redrawn in [false, true] {
        let (wb, cx) = a_chat(cx);
        it_is(utc("2027-01-04T04:59:00Z"));
        opens_later(&wb, cx, WORDS);
        press(cx, "later-kind: Tomorrow");
        says(cx, "later-go", "Send tomorrow at 9:00 AM");
        it_is(utc("2027-01-04T05:01:00Z"));
        if redrawn {
            on_model(&wb, cx, |_| ());
            says(cx, "later-go", "Send today at 9:00 AM");
        }
        press(cx, "later-go");
        let at = utc("2027-01-04T14:00:00Z");
        assert_eq!(asked(&wb, cx), [add(WORDS, When::Once { at })]);
    }
    let (wb, cx) = a_chat(cx);
    opens_later(&wb, cx, WORDS);
    press(cx, "later-kind: Today");
    it_is(utc("2027-01-05T05:01:00Z"));
    press(cx, "later-go");
    assert_eq!(asked(&wb, cx), [], "that day is over");
}

#[gpui::test]
fn past_days_and_months_cannot_be_picked(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    opens_later(&wb, cx, WORDS);
    press(cx, "later-kind: Pick a day\u{2026}");
    says(cx, "later-month", "January 2027");
    says(cx, "later-go", "Send Wed, January 6 at 9:00 AM");
    press(cx, "later-back");
    says(cx, "later-month", "January 2027");
    press(cx, "later-date: 3");
    says(cx, "later-go", "Send Wed, January 6 at 9:00 AM");
    press(cx, "later-date: 4");
    says(cx, "later-go", "Send today at 10:15 AM");
}

#[gpui::test]
fn a_time_that_summer_time_leaves_out_is_not_offered(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    it_is(utc("2027-03-13T15:00:00Z"));
    opens_later(&wb, cx, WORDS);
    press(cx, "later-kind: Tomorrow");
    press(cx, "later-go");
    let at = utc("2027-03-14T13:00:00Z");
    let call = add(WORDS, When::Once { at });
    assert_eq!(
        asked(&wb, cx),
        std::slice::from_ref(&call),
        "9:00 in summer time"
    );
    answers(&wb, cx, &call, Err(no("no")));
    it_is(utc("2027-03-14T05:30:00Z"));
    opens_later(&wb, cx, WORDS);
    press(cx, "later-kind: Today");
    for (hour, there) in [("1 AM", true), ("2 AM", false), ("3 AM", true)] {
        assert_eq!(
            is_there(cx, &format!("later-hour: {hour}")),
            there,
            "{hour}"
        );
    }
}

#[gpui::test]
fn what_went_out_has_its_small_clock(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    let mut asks = node(1, None, Role::User);
    asks.content.text = WORDS.into();
    asks.created_at = utc("2027-01-03T12:00:00Z");
    let mut reply = node(2, Some(1), Role::Assistant);
    reply.created_at = utc("2027-01-04T14:30:00Z");
    let nodes = json!([asks, reply]);
    let list = Call::NodeList { project_id: 1 };
    answers(&wb, cx, &list, Ok(nodes));
    assert!(!is_there(cx, "sent-at-1"));
    let call = Call::MessageSent { node_id: 1 };
    let at = utc("2027-01-04T14:00:03Z");
    inbox_is(&wb, cx, &[message(5, 3, None, at)]);
    sent_all(&wb, cx);
    inbox_is(&wb, cx, &[]);
    assert!(sent_all(&wb, cx).contains(&call));
    let note = ChatMessage {
        schedule_id: None,
        ..message(6, 0, Some(2), at)
    };
    answers(
        &wb,
        cx,
        &call,
        Ok(json!([message(5, 3, Some(1), at), note])),
    );
    says(cx, "sent-at-1", "9:30 AM");
    assert!(!is_there(cx, "sent-at-2"), "only what had a time");
}

#[gpui::test]
fn what_went_out_in_a_docked_branch_has_its_small_clock(cx: &mut TestAppContext) {
    let (wb, cx) = super::super::versions::open_versions(cx);
    super::super::versions::docked(&wb, cx, true);
    on_model(&wb, cx, |m| {
        m.tz = Tz(jiff::tz::TimeZone::UTC);
        let reply = m.nodes.iter_mut().find(|n| n.id == 6).unwrap();
        reply.created_at = utc("2027-01-04T14:30:00Z");
    });
    sent_all(&wb, cx);
    let due = utc("2027-01-04T14:00:00Z");
    let of_branch = |m| ChatMessage { node_id: 5, ..m };
    for waiting in [vec![of_branch(message(5, 3, None, due))], vec![]] {
        let inbox = ChatInbox {
            node_id: 5,
            project_id: 1,
            receives: true,
            paused: None,
            error: None,
            asks_about: None,
            in_row: 0,
            waiting,
        };
        let event = Event::ChatInboxUpdated { inbox };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(event)));
        draw(cx);
    }
    let call = Call::MessageSent { node_id: 5 };
    assert!(sent_all(&wb, cx).contains(&call));
    let all = json!([of_branch(message(5, 3, Some(5), due))]);
    answers(&wb, cx, &call, Ok(all));
    super::super::versions::docked_in_place(&wb, cx);
    says(cx, "sent-at-5", "2:30 PM");
}

#[gpui::test]
fn the_hub_marks_a_canvas_with_something_set(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    hears(&wb, cx, &[once(1, utc("2027-01-05T14:00:00Z"))]);
    super::clear::show_view(&wb, cx, crate::state::View::Menu);
    opened(cx);
    assert!(is_there(cx, "hub-later-1: Tomorrow, 9:00 AM"));
    hears(&wb, cx, &[]);
    assert!(!is_there(cx, "hub-later-1: Tomorrow, 9:00 AM"));
}
