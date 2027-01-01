use super::*;
use crate::chat::shells::tests::shell;
use clerse_protocol::ShellStatus;

fn failed(cx: &mut TestAppContext, by_agents: bool) -> (Entity<Workbench>, Cx<'_>) {
    let (wb, cx) = with_views(cx);
    match by_agents {
        true => asks(&wb, cx, 11, NOTES, "Try this"),
        false => own(&wb, cx, 11, "Try this"),
    }
    works(&wb, cx, 12, NodeStatus::Error);
    done(&wb, cx);
    look_at(cx, "agents");
    sent(&wb, cx);
    (wb, cx)
}

fn starts(wb: &Entity<Workbench>, cx: Cx, resend: Call, mut user: clerse_protocol::Node) {
    user.content.resend_of = Some(11);
    let mut reply = said(user.id + 1, Some(user.id), Role::Assistant, "On it.");
    reply.status = NodeStatus::Streaming;
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let started = json!({"user_node": user, "assistant_node": reply});
        l.model.on_response(&resend, Ok(started));
        l.dirty = true;
    });
    advance_chats(cx, 1.);
}

#[track_caller]
fn at_the_end(wb: &Entity<Workbench>, cx: Cx) {
    shows(cx, "Yours");
    let follows = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).follow_tail);
    assert!(follows, "the chat follows");
}

#[gpui::test]
fn try_again_shows_yours_and_follows(cx: &mut TestAppContext) {
    let (wb, cx) = failed(cx, false);
    press(cx, "retry");
    let [call @ Call::TurnResend { node_id: 11, .. }] = &goes_out(&wb, cx)[..] else {
        panic!("sent again");
    };
    at_the_end(&wb, cx);
    starts(
        &wb,
        cx,
        call.clone(),
        said(13, Some(10), Role::User, "Try this"),
    );
    at_the_end(&wb, cx);
    works(&wb, cx, 14, NodeStatus::Done);
    advance_chats(cx, 1.);
    assert!(is_there(cx, "reply-1-11"), "its reply is in sight");
}

#[gpui::test]
fn try_again_of_a_message_of_agents_stays_with_them(cx: &mut TestAppContext) {
    let (wb, cx) = failed(cx, true);
    press(cx, "retry");
    let [call @ Call::TurnResend { node_id: 11, .. }] = &goes_out(&wb, cx)[..] else {
        panic!("sent again");
    };
    shows(cx, "Agents");
    let again = sent_message(13, 10, Some(by_chat(Some(NOTES))));
    starts(&wb, cx, call.clone(), again);
    shows(cx, "Agents");
    works(&wb, cx, 14, NodeStatus::Done);
    advance_chats(cx, 1.);
    assert!(is_there(cx, "reply-1-11"), "its reply is in sight");
}

#[gpui::test]
fn a_saved_edit_shows_yours_and_follows(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    wb.update_in(cx, |t, w, cx| t.start_msg_edit(1, 8, w, cx));
    advance_chats(cx, 0.5);
    look_at(cx, "agents");
    sent(&wb, cx);
    cx.simulate_input(" And then");
    wb.update_in(cx, |t, w, cx| {
        t.finish_msg_edit(clerse_theme::components::EditEnd::Save, w, cx);
    });
    advance_chats(cx, 1.);
    let calls = goes_out(&wb, cx);
    assert!(
        matches!(calls[..], [Call::TurnResend { node_id: 9, .. }]),
        "{calls:?}"
    );
    at_the_end(&wb, cx);
}

#[gpui::test]
fn a_cancelled_edit_leaves_the_view(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    wb.update_in(cx, |t, w, cx| t.start_msg_edit(1, 8, w, cx));
    advance_chats(cx, 0.5);
    look_at(cx, "agents");
    wb.update_in(cx, |t, w, cx| {
        t.finish_msg_edit(clerse_theme::components::EditEnd::Cancel, w, cx);
    });
    advance_chats(cx, 1.);
    shows(cx, "Agents");
}

#[gpui::test]
fn an_earlier_version_brought_back_shows_yours(cx: &mut TestAppContext) {
    let (wb, cx) = failed(cx, false);
    let call = Call::TurnResend {
        node_id: 11,
        prompt: None,
        options: Default::default(),
    };
    starts(&wb, cx, call, said(13, Some(10), Role::User, "Try this"));
    works(&wb, cx, 14, NodeStatus::Done);
    done(&wb, cx);
    look_at(cx, "agents");
    sent(&wb, cx);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let calls = l.model.undo();
            l.send_all(calls);
        });
    });
    advance_chats(cx, 1.);
    let calls = goes_out(&wb, cx);
    assert!(
        matches!(calls[..], [Call::TurnRestore { node_id: 11 }]),
        "{calls:?}"
    );
    at_the_end(&wb, cx);
}

#[gpui::test]
fn a_queued_message_that_goes_out_shows_yours(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    own(&wb, cx, 11, "First");
    works(&wb, cx, 12, NodeStatus::Streaming);
    wb.update(cx, |t, cx| t.click_window(1, None, cx));
    wb.update_in(cx, |t, w, cx| t.on_submit("Then this".into(), w, cx));
    advance_chats(cx, 1.);
    look_at(cx, "agents");
    sent(&wb, cx);
    works(&wb, cx, 12, NodeStatus::Done);
    advance_chats(cx, 1.);
    let calls = goes_out(&wb, cx);
    assert!(
        matches!(calls[..], [Call::TurnSend { node_id: 12, .. }]),
        "{calls:?}"
    );
    at_the_end(&wb, cx);
}

#[gpui::test]
fn a_command_that_starts_a_reply_shows_yours(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    look_at(cx, "agents");
    wb.update(cx, |t, cx| t.click_window(1, None, cx));
    wb.update_in(cx, |t, w, cx| t.on_submit("/compact".into(), w, cx));
    advance_chats(cx, 1.);
    at_the_end(&wb, cx);
}

#[gpui::test]
fn an_ended_shell_one_tells_of_shows_yours(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    let shell = shell(3, ShellStatus::Done);
    tell(&wb, cx, Event::ShellUpdated { shell });
    look_at(cx, "agents");
    sent(&wb, cx);
    wb.update(cx, |t, cx| {
        t.send_from_model(cx, |m| m.tell_shell(3));
    });
    advance_chats(cx, 1.);
    assert_eq!(goes_out(&wb, cx), [Call::ShellTell { shell_id: 3 }]);
    at_the_end(&wb, cx);
}
