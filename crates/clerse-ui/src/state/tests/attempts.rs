//! A chat whose first message was retried (ADR 0024): the retry is a root of its own in the DAG,
//! but the chat is still one, named by its first attempt (as `derive` names its window).

use super::*;

/// Chat 1 (1 -> 2) whose first message was retried as root 3 (-> 4), and chat 5 (5 -> 6).
fn retried_chat() -> Model {
    let mut m = model();
    let mut retry = node(3, None, Role::User);
    retry.content.resend_of = Some(1);
    let nodes = vec![
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        retry,
        node(4, Some(3), Role::Assistant),
        node(5, None, Role::User),
        node(6, Some(5), Role::Assistant),
    ];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m
}

#[test]
fn a_retried_first_message_is_one_chat_named_by_its_first_attempt() {
    let mut m = retried_chat();
    assert_eq!(m.root_of(4), Some(1));
    assert_eq!(crate::btw::root_of(&m.nodes, 4), 1);
    let roots: Vec<NodeId> = m.chat_roots().iter().map(|n| n.id).collect();
    assert_eq!(roots, [1, 5]);
    // `[` / `]` land on a chat's newest node, the retry's reply included.
    m.select(Some(6));
    m.cycle_chat(1);
    assert_eq!(m.selected, Some(4));
    m.cycle_chat(-1);
    assert_eq!(m.selected, Some(6));
    // Closing chat 1 (its first attempt carries `off_canvas`) closes what the retry shows.
    m.select(Some(4));
    let mut closed = m.nodes[m.index_of(1).unwrap()].clone();
    closed.content.off_canvas = true;
    m.on_response(
        &Call::ChatCanvas {
            node_id: 1,
            off_canvas: true,
        },
        Ok(json!(closed)),
    );
    assert!(m.is_off_canvas(4));
    assert_eq!(m.live_selected(), None);
    let roots: Vec<NodeId> = m.chat_roots().iter().map(|n| n.id).collect();
    assert_eq!(roots, [5]);
}

/// The daemon's answer to `call` (a `turn.resend`): attempt `user` at message 1, and its reply.
fn asked_again(m: &mut Model, call: &Call, user: NodeId) {
    m.batch_tokens(std::slice::from_ref(call));
    let mut new = node(user, None, Role::User);
    new.content.resend_of = Some(1);
    let reply = node(user + 1, Some(user), Role::Assistant);
    let started = json!({"user_node": new, "assistant_node": reply});
    m.on_response(call, Ok(started));
    m.set_standing(user);
}

/// `calls` is one `turn.restore` of `id`; the daemon does it.
fn restored(m: &mut Model, calls: &[Call], id: NodeId) {
    assert_eq!(calls, [Call::TurnRestore { node_id: id }]);
    m.batch_tokens(calls);
    let mut back = m.nodes[m.index_of(id).unwrap()].clone();
    back.content.replaced = false;
    m.on_response(&calls[0], Ok(json!(back)));
}

#[test]
fn retry_is_one_undo_step() {
    let mut m = model();
    let nodes = vec![node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    let calls = m.retry(1);
    asked_again(&mut m, &calls[0], 5);
    assert_eq!(m.selected, Some(6));
    // An edit of the retry: what stood before it is the retry, not the first attempt.
    let calls = m.resend_edited(5, "better");
    asked_again(&mut m, &calls[0], 7);

    // Undo brings the old turn back, and the next message goes on from it: the daemon takes
    // none from the attempt that left.
    let calls = m.undo();
    assert_eq!(m.status, "undid edit a message");
    restored(&mut m, &calls, 5);
    assert_eq!((m.selected, m.send_target(8)), (Some(6), Some(6)));
    let calls = m.undo();
    assert_eq!(m.status, "undid retry a message");
    restored(&mut m, &calls, 1);
    assert_eq!(m.selected, Some(2));
    // Redo: the new turns, as they were. Nothing is asked again.
    let calls = m.redo();
    restored(&mut m, &calls, 5);
    let calls = m.redo();
    restored(&mut m, &calls, 7);
    assert_eq!(m.selected, Some(8));
}

#[test]
fn a_refused_retry_is_no_undo_step() {
    let mut m = model();
    let calls = m.retry(1);
    m.batch_tokens(&calls);
    m.on_response(&calls[0], Err(rpc(ErrorCode::Busy)));
    assert_eq!(m.undo(), []);
}
