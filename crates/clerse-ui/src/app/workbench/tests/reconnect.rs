use super::*;
use crate::state::unsent::Unsent;
use clerse_protocol::{Node, NodeStatus, PermissionOutcome};

fn delta(offset: usize, text: &str) -> Incoming {
    Incoming::msg(ServerMsg::event(Event::AssistantDelta {
        node_id: 4,
        text: text.into(),
        offset: Some(offset as u32),
    }))
}

fn on_model<R>(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut Model) -> R,
) -> R {
    let mut out = None;
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            out = Some(f(&mut l.model));
            l.dirty = true;
        })
    });
    draw(cx);
    out.unwrap()
}

fn nodes(text: &str) -> Vec<Node> {
    let mut reply = node(4, Some(3), Role::Assistant);
    reply.status = NodeStatus::Streaming;
    reply.content.text = text.into();
    vec![
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        node(3, Some(2), Role::User),
        reply,
    ]
}

fn back(wb: &Entity<Workbench>, cx: &mut VisualTestContext, waiting: &[PermissionRequest]) {
    back_with(wb, cx, 0, waiting);
}

/// `made`: when its workspace was.
fn back_with(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    made: i64,
    waiting: &[PermissionRequest],
) {
    let p = Project {
        created_at: made,
        id: 1,
        path: "/w".into(),
        name: "w".into(),
        ..Default::default()
    };
    on_model(wb, cx, |m| {
        assert!(m.on_connected().contains(&Call::ProjectList {}));
        let next = m.on_response(&Call::ProjectList {}, Ok(json!([p])));
        for call in [
            Call::EventsSubscribe { project_id: 1 },
            Call::NodeList { project_id: 1 },
        ] {
            assert!(next.contains(&call), "{next:?}");
        }
        m.on_response(&Call::EventsSubscribe { project_id: 1 }, Ok(json!(waiting)));
    });
}

fn listed(wb: &Entity<Workbench>, cx: &mut VisualTestContext, nodes: &[Node]) {
    on_model(wb, cx, |m| {
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    });
}

fn reply_text(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    on_model(wb, cx, |m| {
        let i = m.index_of(4).unwrap();
        m.nodes[i].content.text.clone()
    })
}

#[gpui::test]
fn a_gap_in_the_middle_of_a_reply_ends_with_the_full_text(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    super::stream::start_turn(&wb, cx);
    let (first, missed) = ("a line\n\n".repeat(80), "missed\n\n");
    incoming(&wb, cx, delta(0, &first));
    draw(cx);
    advance_chats(cx, 3.);
    wb.update(cx, |t, cx| {
        t.windows[&1].update(cx, |w, _| {
            w.follow_tail = false;
            w.scroll.set_offset(point(px(0.), px(-40.)));
        })
    });
    cx.simulate_input("held");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("half typed");
    draw(cx);
    let undo = Call::ViewRestore { view_id: 9 };
    on_model(&wb, cx, |m| {
        let delete = Call::ViewDelete { view_id: 9 };
        m.act("close", vec![undo.clone()], vec![delete.clone()]);
        m.on_response(&delete, Ok(json!(null)));
        m.status = "as it was".into();
    });
    camera_saved(&wb, cx);
    let looks = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        let typed = box_text(wb, cx);
        wb.read_with(cx, |t, cx| {
            let m = &t.live_ref().unwrap().model;
            let w = t.windows[&1].read(cx);
            let rects: Vec<_> = t.scene.windows.iter().map(|w| (w.id, w.rect)).collect();
            (
                (typed, t.queue.paragraphs(1), w.scroll.offset()),
                (m.status.clone(), m.is_away(), m.selected),
                (rects, t.camera.pan, t.camera.zoom),
            )
        })
    };
    let before = looks(&wb, cx);
    assert_eq!(before.0.0, "half typed");
    assert_eq!(before.0.1, ["held"]);
    assert_eq!(before.0.2.y, px(-40.));

    incoming(&wb, cx, Incoming::Closed("socket closed".into()));
    draw(cx);
    assert_eq!(looks(&wb, cx), before);
    back(&wb, cx, &[]);
    let at = first.len() + missed.len();
    incoming(&wb, cx, delta(at, "later"));
    assert_eq!(reply_text(&wb, cx), first);
    assert_eq!(looks(&wb, cx), before);
    let whole = format!("{first}{missed}later");
    listed(&wb, cx, &nodes(&whole));
    incoming(&wb, cx, delta(whole.len(), ", the end"));
    let whole = whole + ", the end";
    assert_eq!(reply_text(&wb, cx), whole);
    draw(cx);
    assert_eq!(looks(&wb, cx), before);
    on_model(&wb, cx, Model::on_late);
    assert_eq!(looks(&wb, cx), before);
    assert_eq!(sent(&wb, cx), [], "nothing went out for it");

    assert_eq!(on_model(&wb, cx, Model::undo), [undo]);
    let end = Event::Result {
        node_id: 4,
        text: whole.clone(),
        cost_usd: None,
        session_id: None,
        usage: json!(null),
        is_error: false,
        reason: None,
    };
    turn_ends(&wb, cx, end);
    assert_eq!(reply_text(&wb, cx), whole);
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::TurnSend { node_id: 4, prompt, .. }] if prompt == "held"),
        "{calls:?}"
    );
    assert_eq!(box_text(&wb, cx), "half typed");
}

#[gpui::test]
fn a_reply_that_ended_in_the_gap_lets_the_held_message_go(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    super::stream::start_turn(&wb, cx);
    cx.simulate_input("held");
    cx.simulate_keystrokes("enter");
    sent(&wb, cx);
    incoming(&wb, cx, Incoming::Closed("socket closed".into()));
    back(&wb, cx, &[]);
    assert_eq!(sent(&wb, cx), []);
    let mut done = nodes("all of it");
    done[3].status = NodeStatus::Done;
    listed(&wb, cx, &done);
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::TurnSend { node_id: 4, prompt, .. }] if prompt == "held"),
        "{calls:?}"
    );
}

/// The daemon's node 2 after the request of its call was answered so.
fn asked_nodes(outcome: PermissionOutcome, message: Option<&str>) -> Vec<Node> {
    let mut nodes = nodes("");
    nodes[1].content.tools = vec![clerse_protocol::ToolCall {
        id: "t1".into(),
        name: "Bash".into(),
        permission: Some(clerse_protocol::ToolPermission {
            outcome,
            requested_at: 1,
            resolved_at: Some(2),
            message: message.map(str::to_string),
        }),
        ..Default::default()
    }];
    nodes
}

/// If the request still waits, its card has the reason in its field, not sent. If the daemon had it, it
/// is nowhere. If the request ended otherwise, it is in the chat's box, a paragraph of its own.
#[gpui::test]
fn a_reason_is_in_one_place_after_the_connection_broke_under_it(cx: &mut TestAppContext) {
    use PermissionOutcome::{Denied, Pending, TimedOut};
    let mut ask = permission("r1", 1);
    ask.tool_use_id = Some("t1".into());
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let grace = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
    for away in [false, true] {
        // (how the request ended while nobody listened, the box then)
        for (end, in_box) in [
            (None, "draft"),
            (Some((Denied, Some("because"))), "draft"),
            (Some((TimedOut, None)), "because\n\ndraft"),
            (Some((Denied, Some("another window"))), "because\n\ndraft"),
        ] {
            cx.simulate_keystrokes("enter");
            cx.simulate_input("draft");
            cx.simulate_keystrokes("escape");
            let event = Event::ControlRequest(ask.clone());
            incoming(&wb, cx, Incoming::msg(ServerMsg::event(event)));
            cx.executor().advance_clock(grace);
            sent(&wb, cx);
            cx.simulate_keystrokes("r");
            cx.simulate_input("because");
            cx.simulate_keystrokes("enter");
            let calls = sent(&wb, cx);
            assert_eq!(responses(&calls), [("r1".into(), Decision::Deny)]);
            on_model(&wb, cx, |m| m.on_lost(9, &calls[0]));
            incoming(&wb, cx, Incoming::Closed("socket closed".into()));
            if away {
                on_model(&wb, cx, Model::on_late);
            }
            assert_eq!(box_text(&wb, cx), "draft", "not known yet");
            let waiting = if end.is_none() {
                vec![ask.clone()]
            } else {
                vec![]
            };
            back(&wb, cx, &waiting);
            assert_eq!(box_text(&wb, cx), "draft", "not known yet");
            let (outcome, message) = end.unwrap_or((Pending, None));
            listed(&wb, cx, &asked_nodes(outcome, message));
            assert_eq!(box_text(&wb, cx), in_box, "{away} {end:?}");
            assert!(responses(&sent(&wb, cx)).is_empty());
            if end.is_none() {
                cx.executor().advance_clock(grace);
                cx.simulate_keystrokes("r");
                let field = wb.read_with(cx, |t, _| t.perm_reply.as_ref().unwrap().input.clone());
                assert_eq!(field.read_with(cx, |i, _| i.content.to_string()), "because");
                cx.simulate_keystrokes("enter");
                assert_eq!(sent(&wb, cx), calls);
                on_model(&wb, cx, |m| m.on_response(&calls[0], Ok(json!(null))));
                assert_eq!(box_text(&wb, cx), "draft");
            }
            wb.update_in(cx, |t, _, cx| {
                t.input.update(cx, |i, cx| i.set_text("", cx))
            });
        }
    }
}

/// The connection breaks and is back at once, with a new database: a request there has the id of the one
/// whose field is open. The field does not stay on its card, which takes no key at first.
#[gpui::test]
fn a_field_does_not_stay_on_a_request_of_a_new_database(cx: &mut TestAppContext) {
    let mut ask = permission("r1", 1);
    ask.requested_at = Some(1);
    let mut new = ask.clone();
    new.requested_at = Some(9);
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let grace = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
    let event = Event::ControlRequest(ask);
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(event)));
    cx.executor().advance_clock(grace);
    cx.simulate_keystrokes("r");
    cx.simulate_input("because");
    incoming(&wb, cx, Incoming::Closed("socket closed".into()));
    back(&wb, cx, std::slice::from_ref(&new));
    draw(cx);
    assert!(wb.read_with(cx, |t, _| t.perm_reply.is_none()));
    assert_eq!(on_model(&wb, cx, |m| m.permissions.clone()), [new]);
    sent(&wb, cx);
    wb.update(cx, |t, _| {
        let l = t.live_ref().unwrap();
        assert!(
            l.guard.blocks(l.now_ms()),
            "a y may have been for the other one"
        );
    });
}

/// It is on the disk with its own project and message, so it is not placed in the new database, and
/// comes back with the old one.
#[gpui::test]
fn an_answer_to_a_request_of_another_database_waits_for_that_one(cx: &mut TestAppContext) {
    let mut ask = permission("r1", 1);
    (ask.requested_at, ask.tool_use_id) = (Some(1), Some("t1".into()));
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let old = nodes("");
    listed(&wb, cx, &old);
    let event = Event::ControlRequest(ask);
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(event)));
    let calls = on_model(&wb, cx, |m| m.deny_with_reply("r1", "because"));
    on_model(&wb, cx, |m| m.on_lost(9, &calls[0]));
    incoming(&wb, cx, Incoming::Closed("socket closed".into()));
    on_model(&wb, cx, Model::on_late);
    let before = left(&wb, cx);
    assert_eq!(before.len(), 1);
    back_with(&wb, cx, 7, &[]);
    let mut new = old.clone();
    new.iter_mut().for_each(|n| n.created_at = 7);
    listed(&wb, cx, &new);
    super::unsent::select(&wb, cx, 2);
    assert_eq!(box_text(&wb, cx), "");
    assert_eq!(left(&wb, cx), before);
}

/// What the app leaves for the next one, as it is on the disk.
fn left(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Unsent> {
    let all = wb.update(cx, |t, cx| t.unsent(cx));
    serde_json::from_value(json!(all)).unwrap()
}

/// The daemon is away and nobody knows whether it has the answer, and the app ends; the next one
/// starts without a daemon, too.
#[gpui::test]
fn a_lost_answer_outlives_the_app(cx: &mut TestAppContext) {
    use PermissionOutcome::{Denied, Pending, TimedOut};
    let mut ask = permission("r1", 1);
    ask.tool_use_id = Some("t1".into());
    let grace = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
    let (wb, first) = open_live(cx);
    first.simulate_resize(gpui::size(px(1600.), px(1000.)));
    listed(&wb, first, &asked_nodes(Pending, None));
    first.simulate_keystrokes("enter");
    first.simulate_input("draft");
    first.simulate_keystrokes("escape");
    let event = Event::ControlRequest(ask.clone());
    incoming(&wb, first, Incoming::msg(ServerMsg::event(event)));
    first.executor().advance_clock(grace);
    sent(&wb, first);
    first.simulate_keystrokes("r");
    first.simulate_input("because");
    first.simulate_keystrokes("enter");
    let calls = sent(&wb, first);
    assert_eq!(responses(&calls), [("r1".into(), Decision::Deny)]);
    on_model(&wb, first, |m| m.on_lost(9, &calls[0]));
    incoming(&wb, first, Incoming::Closed("socket closed".into()));
    on_model(&wb, first, Model::on_late);
    let all = left(&wb, first);
    // (how the request ended while no app was there, the box then)
    for (end, in_box) in [
        (None, "draft"),
        (Some((Denied, Some("because"))), "draft"),
        (Some((TimedOut, None)), "because\n\ndraft"),
    ] {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        incoming(&wb, cx, Incoming::Closed("socket closed".into()));
        on_model(&wb, cx, Model::on_late);
        wb.update(cx, |t, cx| t.unsent_found(all.clone(), cx));
        draw(cx);
        assert_eq!(left(&wb, cx), all);
        let waiting = Vec::from_iter(end.is_none().then(|| ask.clone()));
        back(&wb, cx, &waiting);
        let (outcome, message) = end.unwrap_or((Pending, None));
        listed(&wb, cx, &asked_nodes(outcome, message));
        assert!(responses(&sent(&wb, cx)).is_empty());
        if end.is_none() {
            assert_eq!(left(&wb, cx), all);
            cx.executor().advance_clock(grace);
            cx.simulate_keystrokes("r");
            let field = wb.read_with(cx, |t, _| t.perm_reply.as_ref().unwrap().input.clone());
            assert_eq!(field.read_with(cx, |i, _| i.content.to_string()), "because");
            cx.simulate_keystrokes("escape");
        }
        super::unsent::select(&wb, cx, 2);
        assert_eq!(box_text(&wb, cx), in_box, "{end:?}");
        assert!(responses(&sent(&wb, cx)).is_empty());
    }
}
