//! A chat whose first message was retried (ADR 0016): the retry is a root of its own in the DAG,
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
