use super::super::cards::{pause, state};
use super::*;

const KEY: NodeId = 11;
const HEAD: &str = "talk-stuck-11";

fn asked(id: &str, node_id: NodeId, lines: usize) -> PermissionRequest {
    PermissionRequest {
        node_id,
        details: (0..lines).map(|i| format!("line {i}")).collect(),
        ..permission(id, 1)
    }
}

pub(in super::super) fn a_question(id: &str, node_id: NodeId) -> PermissionRequest {
    PermissionRequest {
        tool_name: "AskUserQuestion".into(),
        kind: crate::fixtures::kind_of("AskUserQuestion"),
        input: json!({"questions": [{
            "question": "Which one?",
            "header": "Which",
            "options": [{"label": "This"}, {"label": "That"}],
        }]}),
        node_id,
        ..permission(id, 1)
    }
}

fn box_with(
    cx: &mut TestAppContext,
    asks_for: Vec<PermissionRequest>,
) -> (Entity<Workbench>, Cx<'_>) {
    let (wb, cx) = talked(cx);
    asks(&wb, cx, KEY, NOTES, &"Please delete it. ".repeat(80));
    works(&wb, cx, 12, NodeStatus::Streaming);
    for asked in asks_for {
        let asked = ServerMsg::event(Event::ControlRequest(asked));
        incoming(&wb, cx, Incoming::msg(asked));
    }
    advance_chats(cx, 2.);
    pause(&wb, cx);
    goes_out(&wb, cx);
    (wb, cx)
}

fn card(wb: &Entity<Workbench>, cx: Cx, id: &str) -> Option<(f32, f32)> {
    draw(cx);
    wb.read_with(cx, |t, cx| {
        let l = t.live_ref().unwrap();
        let (at, _) = l.request_of_item.iter().find(|(_, r)| *r == id)?;
        t.windows[&at.0].read(cx).card_in_list(at.1)
    })
}

fn scrolled_to(wb: &Entity<Workbench>, cx: Cx, id: &str, y: f32) {
    for _ in 0..12 {
        let by = card(wb, cx, id).map_or(-300., |c| y - c.0);
        if by.abs() < 1. {
            break;
        }
        wheel_on(cx, "body-1", by);
        advance_chats(cx, 0.2);
    }
    let at = card(wb, cx, id).expect("the card is drawn").0;
    assert!((at - y).abs() < 2., "{id} at {at}, not {y}");
    pause(wb, cx);
    goes_out(wb, cx);
}

fn under(cx: Cx) -> f32 {
    let (head, body) = (
        cx.debug_bounds(HEAD).expect("the head is stuck"),
        cx.debug_bounds("body-1").unwrap(),
    );
    (head.bottom() - body.top()).into()
}

fn is_refused_and_then_shown(wb: &Entity<Workbench>, cx: Cx, id: &str, key: &str) {
    cx.simulate_keystrokes(key);
    assert_eq!(goes_out(wb, cx), [], "{key}: nobody saw the card");
    let said = state(wb, cx).2;
    assert!(said.contains("out of sight"), "{key}: {said}");
    advance_chats(cx, 0.5);
    let top = card(wb, cx, id).expect("the card is drawn").0;
    let under = under(cx);
    assert!(top >= under, "{key}: {top} is clear of {under}");
    pause(wb, cx);
}

#[gpui::test]
fn no_key_answers_a_card_under_the_stuck_head(cx: &mut TestAppContext) {
    let answers = [
        ("y", Decision::Allow),
        ("a", Decision::AllowAlways),
        ("n", Decision::Deny),
    ];
    for (key, decision) in answers {
        let (wb, cx) = box_with(cx, vec![asked("r1", 12, 2), asked("r2", 12, 60)]);
        scrolled_to(&wb, cx, "r1", 6.);
        is_refused_and_then_shown(&wb, cx, "r1", key);
        cx.simulate_keystrokes(key);
        let calls = responses(&goes_out(&wb, cx));
        assert_eq!(calls, [("r1".to_string(), decision)]);
    }
}

#[gpui::test]
fn a_tall_card_is_shown_clear_of_the_head_from_both_sides(cx: &mut TestAppContext) {
    for (lines, y) in [(25, 420.), (28, 420.), (25, -400.), (28, -400.)] {
        let (wb, cx) = box_with(cx, vec![asked("r1", 12, lines), asked("r2", 12, 60)]);
        scrolled_to(&wb, cx, "r1", y);
        is_refused_and_then_shown(&wb, cx, "r1", "y");
        cx.simulate_keystrokes("y");
        let calls = responses(&goes_out(&wb, cx));
        assert_eq!(calls, [("r1".to_string(), Decision::Allow)], "{lines} {y}");
    }
}

#[gpui::test]
fn a_card_taller_than_the_chat_takes_a_key_under_the_head_too(cx: &mut TestAppContext) {
    let (wb, cx) = box_with(cx, vec![asked("r1", 12, 90)]);
    scrolled_to(&wb, cx, "r1", 6.);
    for _ in 0..4 {
        cx.simulate_keystrokes("y");
        let calls = responses(&goes_out(&wb, cx));
        if !calls.is_empty() {
            return;
        }
        pause(&wb, cx);
    }
    panic!("no key ever answers");
}

#[gpui::test]
fn a_question_under_the_stuck_head_is_not_answered(cx: &mut TestAppContext) {
    let (wb, cx) = box_with(cx, vec![a_question("q1", 12), asked("r2", 12, 60)]);
    scrolled_to(&wb, cx, "q1", 6.);
    is_refused_and_then_shown(&wb, cx, "q1", "1");
    cx.simulate_keystrokes("1");
    assert_eq!(responses(&goes_out(&wb, cx)).len(), 1);
}

#[gpui::test]
fn a_card_that_the_head_does_not_cover_is_answered_at_once(cx: &mut TestAppContext) {
    let (wb, cx) = box_with(cx, vec![asked("r1", 12, 2), asked("r2", 12, 60)]);
    scrolled_to(&wb, cx, "r1", 6.);
    let under = under(cx);
    scrolled_to(&wb, cx, "r1", under + 2.);
    assert!(is_there(cx, HEAD));
    cx.simulate_keystrokes("y");
    let calls = responses(&goes_out(&wb, cx));
    assert_eq!(
        calls,
        [("r1".to_string(), Decision::Allow)],
        "just under it"
    );
}

#[gpui::test]
fn a_card_below_the_box_is_answered_at_once(cx: &mut TestAppContext) {
    for (y, stuck) in [(300., true), (20., false)] {
        let (wb, cx) = talked(cx);
        press(cx, "talk-3");
        own(&wb, cx, 11, "Now delete it.");
        works(&wb, cx, 12, NodeStatus::Streaming);
        for r in [asked("r1", 12, 2), asked("r2", 12, 60)] {
            let asked = ServerMsg::event(Event::ControlRequest(r));
            incoming(&wb, cx, Incoming::msg(asked));
        }
        advance_chats(cx, 2.);
        scrolled_to(&wb, cx, "r1", y);
        assert_eq!(is_there(cx, "talk-stuck-3"), stuck, "{y}");
        cx.simulate_keystrokes("y");
        let calls = responses(&goes_out(&wb, cx));
        assert_eq!(calls, [("r1".to_string(), Decision::Allow)], "{y}");
    }
}

#[gpui::test]
fn a_jump_to_a_tall_message_shows_its_first_line_below_the_head(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    asks(&wb, cx, KEY, NOTES, "Please look");
    for i in 0..4 {
        answers(&wb, cx, 12 + 2 * i, &"A long answer. ".repeat(260));
        asks(&wb, cx, 13 + 2 * i, NOTES, "And then?");
    }
    done(&wb, cx);
    press(cx, "talk-11");
    for from in [-90_000., 90_000.] {
        wheel_on(cx, "body-1", from);
        advance_chats(cx, 0.5);
        let item = wb.read_with(cx, |t, _| {
            let l = t.live_ref().unwrap();
            let at = l.node_of_item.iter().find(|(_, n)| **n == 14);
            at.expect("it has a row").0.1
        });
        wb.update(cx, |t, cx| {
            t.scroll_to(1, item, cx);
            t.sync(cx);
        });
        advance_chats(cx, 1.);
        let top = top(cx, &format!("reply-1-{item}"));
        let body = cx.debug_bounds("body-1").unwrap().top();
        let under = under(cx);
        assert!(top - f32::from(body) >= under, "{from}: {top} {under}");
    }
}

#[gpui::test]
fn a_message_is_dragged_out_from_below_the_head(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    asks(&wb, cx, KEY, NOTES, "Please look");
    answers(&wb, cx, 12, &"A long answer. ".repeat(260));
    done(&wb, cx);
    press(cx, "talk-11");
    wheel_on(cx, "body-1", -90_000.);
    advance_chats(cx, 1.);
    let head = cx.debug_bounds(HEAD).expect("the head is stuck");
    wb.update(cx, |t, cx| {
        let l = t.live_ref().unwrap();
        let at = l.node_of_item.iter().find(|(_, n)| **n == 12);
        let from = t.message_rect(1, at.unwrap().0.1, cx).unwrap();
        let head = t.drawn_camera().world_rect(head);
        assert!((from.y - head.y - head.h).abs() < 1., "{from:?} {head:?}");
    });
}
