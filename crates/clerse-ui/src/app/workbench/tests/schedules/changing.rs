use super::*;

fn edited(cx: Cx, to: &str) {
    cx.simulate_keystrokes("ctrl-a delete");
    cx.simulate_input(to);
    draw(cx);
}

fn with_one(cx: &mut TestAppContext) -> (Entity<Workbench>, Cx<'_>, Schedule) {
    let (wb, cx) = a_chat(cx);
    let one = once(1, utc("2027-01-05T13:30:00Z"));
    hears(&wb, cx, std::slice::from_ref(&one));
    press(cx, "later-clock");
    press(cx, "set-edit-1");
    (wb, cx, one)
}

#[gpui::test]
fn a_change_adds_the_new_one_and_then_removes_the_old(cx: &mut TestAppContext) {
    let (wb, cx, one) = with_one(cx);
    says(cx, "later-go", "Save for tomorrow at 8:30 AM");
    edited(cx, "Other words");
    press(cx, "later-kind: Every day");
    press(cx, "later-go");
    let when = When::Daily { time: time(8, 30) };
    let call = add("Other words", when);
    assert_eq!(
        asked(&wb, cx),
        std::slice::from_ref(&call),
        "the old one still stands"
    );
    let new = Schedule {
        text: "Other words".into(),
        ..schedule(2, when, utc("2027-01-05T13:30:00Z"))
    };
    hears(&wb, cx, &[one, new.clone()]);
    answers(&wb, cx, &call, Ok(json!(new)));
    assert_eq!(asked(&wb, cx), [Call::ScheduleDelete { schedule_id: 1 }]);
    assert!(!is_there(cx, "set-at-1"), "never both");
    hears(&wb, cx, &[new]);
    says(cx, "set-at-2", "Every day 8:30 AM");
    says(cx, "set-text-2", "Other words");
}

#[gpui::test]
fn a_refused_change_leaves_the_old_one_and_the_words(cx: &mut TestAppContext) {
    let (wb, cx, _) = with_one(cx);
    edited(cx, "Other words");
    press(cx, "later-go");
    let call = asked(&wb, cx).remove(0);
    answers(&wb, cx, &call, Err(no("that time is over")));
    assert_eq!(asked(&wb, cx), []);
    assert!(said(&wb, cx).starts_with("Not set: that time is over"));
    says(cx, "later-go", "Not set: that time is over");
    press(cx, "later-go");
    assert_eq!(asked(&wb, cx), [call], "the words are still there");
    press(cx, "later-cancel");
    says(cx, "set-at-1", "Tomorrow 8:30 AM");
    says(cx, "set-text-1", WORDS);
}

#[gpui::test]
fn a_change_of_one_that_went_out_meanwhile_is_taken_back(cx: &mut TestAppContext) {
    let (wb, cx, _) = with_one(cx);
    edited(cx, "Other words");
    press(cx, "later-go");
    let call = asked(&wb, cx).remove(0);
    let when = When::Once {
        at: utc("2027-01-05T13:30:00Z"),
    };
    let new = Schedule {
        text: "Other words".into(),
        ..schedule(2, when, 0)
    };
    hears(&wb, cx, std::slice::from_ref(&new));
    answers(&wb, cx, &call, Ok(json!(new)));
    assert_eq!(asked(&wb, cx), [Call::ScheduleDelete { schedule_id: 2 }]);
    assert!(said(&wb, cx).contains("went out before"));
}

#[gpui::test]
fn escape_cancels_the_change_first_and_then_closes(cx: &mut TestAppContext) {
    let (wb, cx, _) = with_one(cx);
    edited(cx, "Other words");
    cx.simulate_keystrokes("escape");
    opened(cx);
    says(cx, "set-text-1", WORDS);
    press(cx, "later-tab-new");
    says(cx, "later-go", "Write the message first");
    cx.simulate_keystrokes("escape");
    opened(cx);
    assert!(!is_there(cx, "later-menu"));
    assert_eq!(asked(&wb, cx), []);
}

#[gpui::test]
fn an_empty_change_cannot_be_saved(cx: &mut TestAppContext) {
    let (wb, cx, _) = with_one(cx);
    edited(cx, "  ");
    press(cx, "later-go");
    assert_eq!(asked(&wb, cx), []);
}

#[gpui::test]
fn the_list_keeps_its_place_when_it_changes(cx: &mut TestAppContext) {
    let (wb, cx) = a_chat(cx);
    let all: Vec<_> = (1..=12).map(|id| once(id, NOW.get() + id * HOUR)).collect();
    hears(&wb, cx, &all);
    press(cx, "later-clock");
    let menu = cx.debug_bounds("later-list").unwrap();
    cx.simulate_event(gpui::ScrollEvent {
        position: menu.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-200.))),
        ..Default::default()
    });
    draw(cx);
    let at = |cx: Cx| cx.debug_bounds("set-at-6").unwrap().top();
    let before = at(cx);
    press(cx, "set-x-6");
    hears(&wb, cx, &[&all[..5], &all[6..]].concat());
    assert_eq!(at(cx), before);
    press(cx, "later-tab-new");
    press(cx, "later-tab-list");
    assert_eq!(at(cx), before, "also after the other tab");
}
