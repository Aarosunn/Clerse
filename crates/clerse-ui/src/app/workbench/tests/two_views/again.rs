use super::*;
use crate::app::workbench::tests::agent_talk::minimize;

fn sent_again(wb: &Entity<Workbench>, cx: Cx, (first, old, new): (NodeId, NodeId, NodeId)) {
    let mut user = sent_message(new, first - 1, Some(by_chat(Some(NOTES))));
    user.content.resend_of = Some(first);
    let mut reply = said(new + 1, Some(new), Role::Assistant, "On it.");
    reply.status = NodeStatus::Streaming;
    let call = Call::TurnResend {
        node_id: old,
        prompt: None,
        options: Default::default(),
    };
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let started = json!({"user_node": user, "assistant_node": reply});
        l.model.on_response(&call, Ok(started));
        l.dirty = true;
    });
    draw(cx);
}

fn again(wb: &Entity<Workbench>, cx: Cx, ids: (NodeId, NodeId, NodeId)) {
    sent_again(wb, cx, ids);
    works(wb, cx, ids.2 + 1, NodeStatus::Done);
    done(wb, cx);
}

fn stands_now(wb: &Entity<Workbench>, cx: Cx, attempts: &[NodeId], id: NodeId) {
    for one in attempts {
        let mut node = wb.read_with(cx, |t, _| {
            let m = &t.live_ref().unwrap().model;
            m.nodes.iter().find(|n| n.id == *one).unwrap().clone()
        });
        node.content.replaced = *one != id;
        tell(wb, cx, Event::NodeUpdated { node });
    }
    done(wb, cx);
}

fn one_part<'a>(cx: &'a mut TestAppContext, how: &str) -> (Entity<Workbench>, Cx<'a>) {
    ends(cx, how, NodeStatus::Done)
}

fn ends<'a>(
    cx: &'a mut TestAppContext,
    how: &str,
    status: NodeStatus,
) -> (Entity<Workbench>, Cx<'a>) {
    let (wb, cx) = two_rows(cx);
    asks(&wb, cx, 3, NOTES, "Is it done?");
    works(&wb, cx, 4, status);
    done(&wb, cx);
    talk_is(&wb, cx, how);
    (wb, cx)
}

fn the_only_part_is_tried_again(cx: &mut TestAppContext, view: &str, shown: &str) {
    let (wb, cx) = ends(cx, "views", NodeStatus::Error);
    look_at(cx, view);
    sent(&wb, cx);
    press(cx, "retry");
    let calls = sent(&wb, cx);
    let asked = |c: &Call| matches!(c, Call::TurnResend { node_id: 3, .. });
    assert!(calls.iter().any(asked), "{calls:?}");
    sent_again(&wb, cx, (3, 3, 5));
    advance_chats(cx, 1.);
    shows(cx, shown);
    works(&wb, cx, 6, NodeStatus::Done);
    done(&wb, cx);
    shows(cx, shown);
    assert!(is_there(cx, "msg-1-2") && is_there(cx, "reply-1-3"));
    stands_now(&wb, cx, &[3, 5], 3);
    shows(cx, shown);
    stands_now(&wb, cx, &[3, 5], 5);
    shows(cx, shown);
    again(&wb, cx, (3, 5, 7));
    shows(cx, shown);
}

#[gpui::test]
fn the_only_part_tried_again_stays_in_agents(cx: &mut TestAppContext) {
    the_only_part_is_tried_again(cx, "agents", "Agents");
}

#[gpui::test]
fn the_only_part_tried_again_stays_in_everything(cx: &mut TestAppContext) {
    the_only_part_is_tried_again(cx, "everything", "Everything");
}

#[gpui::test]
fn the_first_of_two_parts_tried_again_leaves_the_view(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    look_at(cx, "agents");
    asks(&wb, cx, 11, NOTES, "More");
    answers(&wb, cx, 12, "Yes.");
    done(&wb, cx);
    again(&wb, cx, (3, 3, 13));
    shows(cx, "Agents");
    stands_now(&wb, cx, &[3, 13], 3);
    shows(cx, "Agents");
    assert!(is_there(cx, "msg-1-10"), "the second part is back");
}

#[gpui::test]
fn after_a_cleared_chat_an_agent_writes_in_yours(cx: &mut TestAppContext) {
    let (wb, cx) = one_part(cx, "views");
    look_at(cx, "agents");
    again(&wb, cx, (3, 3, 5));
    shows(cx, "Agents");
    let nodes = [
        said(1, None, Role::User, "Begin."),
        said(2, Some(1), Role::Assistant, "Ready."),
    ];
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        (l.model).on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        l.dirty = true;
    });
    done(&wb, cx);
    let node = sent_message(21, 2, Some(by_chat(Some(NOTES))));
    tell(&wb, cx, Event::NodeCreated { node });
    advance_chats(cx, 1.);
    shows(cx, "Yours");
}

#[gpui::test]
fn a_message_tried_again_is_no_news(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    points_at(cx, "talk-views-1");
    asks(&wb, cx, 11, OTHER, "One");
    answers(&wb, cx, 12, "Yes.");
    done(&wb, cx);
    says_so(cx, "talk-news-1", "1");
    again(&wb, cx, (11, 11, 13));
    says_so(cx, "talk-news-1", "1");
    look_at(cx, "agents");
    look_at(cx, "yours");
    assert!(!is_there(cx, "talk-news-1"), "seen");
    again(&wb, cx, (11, 13, 15));
    assert!(!is_there(cx, "talk-news-1"), "tried again");
    asks(&wb, cx, 17, OTHER, "Two");
    advance_chats(cx, 1.);
    says_so(cx, "talk-news-1", "1");
}

#[gpui::test]
fn what_an_earlier_attempt_brings_back_is_no_news(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    look_at(cx, "agents");
    again(&wb, cx, (5, 5, 13));
    look_at(cx, "yours");
    assert!(!is_there(cx, "msg-1-6"));
    stands_now(&wb, cx, &[5, 13], 5);
    assert!(is_there(cx, "msg-1-8"), "all are back");
    assert!(!is_there(cx, "talk-news-1"));
}

#[gpui::test]
fn the_line_of_a_part_tried_again_does_not_come_anew(cx: &mut TestAppContext) {
    let (wb, cx) = one_part(cx, "views");
    let line = cx.debug_bounds("talk-line-3").unwrap();
    sent_again(&wb, cx, (3, 3, 5));
    for _ in 0..4 {
        assert_eq!(cx.debug_bounds("talk-line-3"), Some(line));
        advance_chats(cx, 0.05);
    }
}

#[gpui::test]
fn a_minimized_line_tried_again_stays_an_icon(cx: &mut TestAppContext) {
    let (wb, cx) = one_part(cx, "views");
    points_at(cx, "talk-line-3");
    press(cx, "talk-minus-3");
    again(&wb, cx, (3, 3, 5));
    assert!(is_there(cx, "talk-icon-3") && !is_there(cx, "talk-dot-3"));
}

#[gpui::test]
fn the_reply_one_reads_keeps_its_place_when_it_is_tried_again(cx: &mut TestAppContext) {
    let (wb, cx) = long(cx, 30);
    let words = "A long answer. ".repeat(900);
    asks(&wb, cx, 87, NOTES, "How far?");
    answers(&wb, cx, 88, &words);
    done(&wb, cx);
    look_at(cx, "agents");
    wheel_on(cx, "win-1", -90_000.);
    advance_chats(cx, 1.);
    wheel_on(cx, "win-1", 300.);
    advance_chats(cx, 1.);
    let at = top(cx, "reply-1-87");
    look_at(cx, "yours");
    sent_again(&wb, cx, (87, 87, 89));
    answers(&wb, cx, 90, &words);
    done(&wb, cx);
    look_at(cx, "agents");
    stands(cx, "reply-1-87", at);
}

#[gpui::test]
fn an_open_box_tried_again_stays_open(cx: &mut TestAppContext) {
    let (wb, cx) = one_part(cx, "boxes");
    press(cx, "talk-3");
    assert!(is_there(cx, "msg-1-2"));
    again(&wb, cx, (3, 3, 5));
    assert!(is_there(cx, "msg-1-2"), "after the new attempt");
    stands_now(&wb, cx, &[3, 5], 3);
    assert!(is_there(cx, "msg-1-2"), "back at the first one");
    press(cx, "talk-3");
    stands_now(&wb, cx, &[3, 5], 5);
    assert!(!is_there(cx, "msg-1-2"), "folded by hand, it stays so");
}

#[gpui::test]
fn a_minimized_box_tried_again_stays_an_icon(cx: &mut TestAppContext) {
    let (wb, cx) = one_part(cx, "boxes");
    minimize(cx, 3);
    again(&wb, cx, (3, 3, 5));
    assert!(is_there(cx, "talk-icon-3") && !is_there(cx, "talk-dot-3"));
    stands_now(&wb, cx, &[3, 5], 3);
    assert!(is_there(cx, "talk-icon-3") && !is_there(cx, "talk-dot-3"));
}

#[gpui::test]
fn the_first_of_two_boxes_tried_again_stays_as_it_is(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    asks(&wb, cx, 11, OTHER, "One more");
    answers(&wb, cx, 12, "Yes.");
    done(&wb, cx);
    press(cx, "talk-3");
    again(&wb, cx, (3, 3, 13));
    assert!(is_there(cx, "msg-1-2"));
    stands_now(&wb, cx, &[3, 13], 3);
    assert!(is_there(cx, "msg-1-2") && is_there(cx, "talk-11"));
    assert!(!is_there(cx, "msg-1-10"), "the second one is still folded");
}

#[gpui::test]
fn an_icon_tells_of_a_message_after_one_tried_again_in_the_middle(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    minimize(cx, 3);
    again(&wb, cx, (5, 5, 13));
    assert!(is_there(cx, "talk-icon-3") && !is_there(cx, "talk-dot-3"));
    asks(&wb, cx, 15, NOTES, "And this?");
    answers(&wb, cx, 16, "Yes.");
    done(&wb, cx);
    assert!(is_there(cx, "talk-icon-3") && is_there(cx, "talk-dot-3"));
}
