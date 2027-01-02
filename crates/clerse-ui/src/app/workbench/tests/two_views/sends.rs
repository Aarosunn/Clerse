use super::super::schedules::{missed, once};
use super::*;
use crate::chat::shells::tests::shell;
use clerse_protocol::{Schedule, ShellStatus};
use clerse_theme::components::LaterHit;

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
    started(wb, cx, &resend, user);
}

fn started(wb: &Entity<Workbench>, cx: Cx, call: &Call, user: clerse_protocol::Node) {
    let mut reply = said(user.id + 1, Some(user.id), Role::Assistant, "On it.");
    reply.status = NodeStatus::Streaming;
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let started = json!({"user_node": user, "assistant_node": reply});
        l.model.on_response(call, Ok(started));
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

fn queued(cx: &mut TestAppContext) -> (Entity<Workbench>, Cx<'_>) {
    let (wb, cx) = long(cx, 30);
    own(&wb, cx, 87, "First");
    works(&wb, cx, 88, NodeStatus::Streaming);
    look_at(cx, "agents");
    wb.update(cx, |t, cx| t.click_window(1, None, cx));
    wb.update_in(cx, |t, w, cx| t.on_submit("Then this".into(), w, cx));
    advance_chats(cx, 1.);
    at_the_end(&wb, cx);
    assert!(goes_out(&wb, cx).is_empty(), "it waits");
    (wb, cx)
}

fn leaves_the_queue(wb: &Entity<Workbench>, cx: Cx) {
    works(wb, cx, 88, NodeStatus::Done);
    advance_chats(cx, 1.);
    let calls = goes_out(wb, cx);
    let [call @ Call::TurnSend { node_id: 88, .. }] = &calls[..] else {
        panic!("{calls:?}");
    };
    started(wb, cx, call, said(89, Some(88), Role::User, "Then this"));
}

#[gpui::test]
fn a_message_that_leaves_the_queue_by_itself_leaves_the_view(cx: &mut TestAppContext) {
    let (wb, cx) = queued(cx);
    look_at(cx, "agents");
    wheel_on(cx, "win-1", 300.);
    advance_chats(cx, 1.);
    let there = messages(cx, 90);
    let name = &there[there.len() / 2];
    let at = top(cx, name);
    leaves_the_queue(&wb, cx);
    shows(cx, "Agents");
    stands(cx, name, at);
}

#[gpui::test]
fn a_message_that_leaves_the_queue_is_followed_in_yours(cx: &mut TestAppContext) {
    let (wb, cx) = queued(cx);
    leaves_the_queue(&wb, cx);
    at_the_end(&wb, cx);
    assert!(is_there(cx, "msg-1-88"), "it is in sight");
}

#[gpui::test]
fn a_message_kept_for_a_folder_that_goes_out_later_leaves_the_view(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    wb.update(cx, |t, cx| t.click_window(1, None, cx));
    wb.update_in(cx, |t, w, cx| t.on_submit("Go".into(), w, cx));
    let calls = goes_out(&wb, cx);
    let [call @ Call::TurnSend { node_id: 10, .. }] = &calls[..] else {
        panic!("{calls:?}");
    };
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let why = clerse_protocol::RpcError::folder_question(
            clerse_protocol::Driver::Claude,
            "/w",
            "ask",
        );
        l.model.on_response(call, Err(why));
        l.dirty = true;
    });
    advance_chats(cx, 1.);
    look_at(cx, "agents");
    goes_out(&wb, cx);
    let answer = clerse_protocol::FolderAnswered {
        project_id: 1,
        path: Some("/w".into()),
        driver: clerse_protocol::Driver::Claude,
        answer: clerse_protocol::FolderChoice::Yes,
    };
    tell(&wb, cx, Event::FolderAnswered(answer));
    advance_chats(cx, 1.);
    let calls = goes_out(&wb, cx);
    assert!(
        calls
            .iter()
            .any(|c| matches!(c, Call::TurnSend { node_id: 10, .. })),
        "{calls:?}"
    );
    shows(cx, "Agents");
}

#[gpui::test]
fn an_answer_to_a_question_left_open_shows_yours(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    let mut node = said(10, Some(9), Role::Assistant, "Which one?");
    let options = json!([{"label": "This"}, {"label": "That"}]);
    node.content.tools = vec![clerse_protocol::ToolCall {
        id: "q".into(),
        name: "question".into(),
        kind: clerse_protocol::ToolKind::Question,
        input: json!({"questions": [{"question": "Which?", "options": options}]}),
        result: Some(String::new()),
        ..Default::default()
    }];
    tell(&wb, cx, Event::NodeUpdated { node });
    advance_chats(cx, 1.);
    look_at(cx, "agents");
    sent(&wb, cx);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let calls = l.model.answer_question(10, 0);
            assert_eq!(calls.len(), 1);
            l.send_all(calls);
        });
    });
    advance_chats(cx, 1.);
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

const YEAR_2100: i64 = 4_102_444_800_000;

fn set_for_later(cx: &mut TestAppContext, of: Schedule) -> (Entity<Workbench>, Cx<'_>) {
    let (wb, cx) = long(cx, 30);
    let schedules = vec![of];
    tell(&wb, cx, Event::SchedulesUpdated { schedules });
    wb.update(cx, |t, cx| t.click_window(1, None, cx));
    advance_chats(cx, 1.);
    look_at(cx, "agents");
    wheel_on(cx, "win-1", 300.);
    advance_chats(cx, 1.);
    shows(cx, "Agents");
    sent(&wb, cx);
    (wb, cx)
}

#[track_caller]
fn send_now_shows_yours(wb: &Entity<Workbench>, cx: Cx) {
    press(cx, "set-now-1");
    advance_chats(cx, 1.);
    assert_eq!(goes_out(wb, cx), [Call::ScheduleSend { schedule_id: 1 }]);
    at_the_end(wb, cx);
}

#[gpui::test]
fn a_missed_message_sent_now_shows_yours(cx: &mut TestAppContext) {
    let (wb, cx) = set_for_later(cx, missed(1, 0));
    send_now_shows_yours(&wb, cx);
}

#[gpui::test]
fn a_message_with_a_set_time_sent_now_shows_yours(cx: &mut TestAppContext) {
    let (wb, cx) = set_for_later(cx, once(1, YEAR_2100));
    wb.update_in(cx, |t, w, cx| t.later_hit(1, LaterHit::Clock, w, cx));
    advance_chats(cx, 1.);
    sent(&wb, cx);
    send_now_shows_yours(&wb, cx);
}

#[gpui::test]
fn a_message_that_goes_out_at_its_time_leaves_the_view(cx: &mut TestAppContext) {
    let (wb, cx) = set_for_later(cx, once(1, YEAR_2100));
    let there = messages(cx, 90);
    let name = &there[there.len() / 2];
    let at = top(cx, name);
    tell(&wb, cx, Event::SchedulesUpdated { schedules: vec![] });
    own(&wb, cx, 87, "Look at the tests again");
    works(&wb, cx, 88, NodeStatus::Streaming);
    advance_chats(cx, 1.);
    shows(cx, "Agents");
    stands(cx, name, at);
}
