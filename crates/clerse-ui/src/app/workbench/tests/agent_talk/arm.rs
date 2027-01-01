use super::super::inbox::look_at_chat;
use super::*;

const ON_AN_ARM: [(NodeId, u8); 3] = [(NOTES, 0), (1, 1), (DOCS, 2)];
const IN_THE_MIDDLE: [(NodeId, u8); 3] = [(1, 0), (NOTES, 1), (DOCS, 2)];

fn stand(wb: &Entity<Workbench>, cx: Cx, places: &[(NodeId, u8)]) {
    super::super::plus::stand(wb, cx, places);
    done(wb, cx);
    look_at_chat(wb, cx);
    advance_chats(cx, 0.5);
}

#[gpui::test]
fn on_an_arm_too_a_box_is_open_while_it_works_and_folds_afterwards(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    stand(&wb, cx, &ON_AN_ARM);
    assert!(is_there(cx, "talk-3"));
    asks(&wb, cx, 11, NOTES, "Please look");
    works(&wb, cx, 12, NodeStatus::Streaming);
    advance_chats(cx, 1.);
    assert!(is_there(cx, "msg-1-10"), "it is open while it works");
    points_at(cx, "talk-count-11");
    assert!(!is_there(cx, "talk-minus-11"), "no minus on an arm");
    press(cx, "talk-11");
    assert!(is_there(cx, "msg-1-10"), "a click does not fold it");
    works(&wb, cx, 12, NodeStatus::Done);
    advance_chats(cx, 0.5);
    assert!(is_there(cx, "msg-1-10"), "it stays a moment");
    advance_chats(cx, 1.5);
    assert!(!is_there(cx, "msg-1-10"));
}

#[gpui::test]
fn on_an_arm_too_it_stays_open_while_more_messages_wait(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    stand(&wb, cx, &ON_AN_ARM);
    asks(&wb, cx, 11, NOTES, "Please look");
    answers(&wb, cx, 12, "I did.");
    now(&wb, cx, inbox(&two()));
    advance_chats(cx, 2.);
    assert!(is_there(cx, "msg-1-10"));
    now(&wb, cx, inbox(&[]));
    advance_chats(cx, 2.);
    assert!(!is_there(cx, "msg-1-10"));
}

#[gpui::test]
fn a_minimized_box_is_a_folded_one_on_an_arm_and_open_by_hand_it_stays_open(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = talked(cx);
    asks(&wb, cx, 11, OTHER, "One more");
    done(&wb, cx);
    stand(&wb, cx, &IN_THE_MIDDLE);
    minimize(cx, 3);
    assert!(is_there(cx, "talk-icon-3") && is_there(cx, "talk-icon-11"));
    stand(&wb, cx, &ON_AN_ARM);
    for (there, gone) in [("talk-3", "talk-icon-3"), ("talk-11", "talk-icon-11")] {
        assert!(is_there(cx, there) && !is_there(cx, gone), "{there}");
    }
    press(cx, "talk-3");
    assert!(is_there(cx, "msg-1-2"), "one gets at it there");
    stand(&wb, cx, &IN_THE_MIDDLE);
    assert!(is_there(cx, "msg-1-2"), "opened by hand it stays open");
    assert!(is_there(cx, "talk-icon-11"), "the other is an icon again");
}
