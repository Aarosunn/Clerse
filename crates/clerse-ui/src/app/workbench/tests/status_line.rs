use super::*;
use clerse_protocol::{EndReason, NodeStatus};

fn two_chats(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    for n in [node(3, None, Role::User), node(4, Some(3), Role::Assistant)] {
        tell(&wb, cx, Event::NodeCreated { node: n });
    }
    (wb, cx)
}

fn tell(wb: &Entity<Workbench>, cx: &mut VisualTestContext, e: Event) {
    incoming(wb, cx, Incoming::msg(ServerMsg::event(e)));
    draw(cx);
}

fn go_to(wb: &Entity<Workbench>, cx: &mut VisualTestContext, reply: NodeId) {
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(reply));
        l.dirty = true;
        cx.notify();
    });
    draw(cx);
}

fn line_under(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId) -> Option<String> {
    wb.read_with(cx, |t, cx| {
        assert_eq!(t.scene.selected, Some(win));
        let line = t.windows[&win].read(cx).status.clone();
        line.map(|(said, _)| said)
    })
}

fn failed(node_id: NodeId, reason: EndReason) -> Event {
    Event::Error {
        node_id: Some(node_id),
        message: "claude exited without a result".into(),
        reason: Some(reason),
    }
}

fn side_question(status: NodeStatus) -> Event {
    let aside = json!({
        "id": 9, "project_id": 1, "node_id": 2, "question": "why",
        "status": status, "content": {"text": "because"}, "created_at": 0,
    });
    Event::AsideUpdated {
        aside: serde_json::from_value(aside).unwrap(),
    }
}

#[gpui::test]
fn a_failed_turn_is_told_under_its_own_chat_only(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    go_to(&wb, cx, 4);
    tell(&wb, cx, failed(2, EndReason::Crashed));
    assert_eq!(line_under(&wb, cx, 3), None);
    go_to(&wb, cx, 2);
    let said = line_under(&wb, cx, 1);
    assert_eq!(said.as_deref(), Some("claude exited without a result"));
}

#[gpui::test]
fn the_answer_to_a_side_question_is_told_under_the_chat_it_is_about(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    tell(&wb, cx, side_question(NodeStatus::Streaming));
    go_to(&wb, cx, 4);
    tell(&wb, cx, side_question(NodeStatus::Done));
    assert_eq!(line_under(&wb, cx, 3), None);
    go_to(&wb, cx, 2);
    assert_eq!(line_under(&wb, cx, 1).as_deref(), Some("btw: because"));
}

#[gpui::test]
fn a_refused_message_is_told_under_the_chat_it_was_for(cx: &mut TestAppContext) {
    use clerse_protocol::{ErrorCode, RpcError};
    let (wb, cx) = two_chats(cx);
    go_to(&wb, cx, 4);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let send = Call::TurnSend {
                node_id: 2,
                prompt: "hi".into(),
                options: Default::default(),
                attachments: vec![],
                goes_on: true,
            };
            let why = RpcError::new(ErrorCode::BadRequest, "no such model");
            l.model.on_response(&send, Err(why));
            l.dirty = true;
        });
    });
    draw(cx);
    assert_eq!(line_under(&wb, cx, 3), None);
    go_to(&wb, cx, 2);
    assert_eq!(line_under(&wb, cx, 1).as_deref(), Some("No such model"));
}

#[gpui::test]
fn the_end_of_another_chats_turn_leaves_the_line_alone(cx: &mut TestAppContext) {
    let ends = [held::done_at(2), failed(2, EndReason::Cancelled)];
    for end in ends {
        let (wb, cx) = two_chats(cx);
        go_to(&wb, cx, 4);
        wb.update_in(cx, |t, w, cx| {
            t.attach_note("no image on the clipboard".into(), w, cx);
        });
        tell(&wb, cx, end);
        let said = line_under(&wb, cx, 3);
        assert_eq!(said.as_deref(), Some("no image on the clipboard"));
        tell(&wb, cx, held::done_at(4));
        assert_eq!(line_under(&wb, cx, 3), None, "its own turn is over");
    }
}
