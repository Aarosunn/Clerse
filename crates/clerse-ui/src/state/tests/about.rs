//! A chat's description row: what saving and "Let Claude write it" send, and what they leave.

use super::*;
use clerse_protocol::{Author, ChatDescribed};

fn described(m: &mut Model, text: &str, by: Author) {
    m.nodes[0].content.description = Some(text.into());
    m.nodes[0].content.described_by = Some(by);
}

#[test]
fn what_is_typed_is_trimmed_cut_at_200_characters_and_compared_with_what_is_stored() {
    assert_eq!(edited("old", "  new words \n"), Some("new words".into()));
    assert_eq!(edited("same", " same "), None, "unchanged sends nothing");
    assert_eq!(edited("", "   "), None, "blank over nothing is nothing");
    assert_eq!(edited("old", ""), Some(String::new()), "blank clears");
    let long = "é".repeat(250);
    assert_eq!(edited("", &long), Some("é".repeat(DESCRIPTION_MAX)));
    assert_eq!(DESCRIPTION_MAX, 200);
}

#[test]
fn saving_sends_chat_update_as_the_owner_and_nothing_when_unchanged() {
    let mut m = model();
    let root = m.nodes[0].id;
    assert_eq!(
        m.save_description(root, " about the daemon "),
        vec![Call::ChatUpdate {
            node_id: root,
            title: None,
            tab_named: None,
            description: Some("about the daemon".into()),
            by: Author::Owner,
            collection: None,
            state: None,
        }]
    );
    described(&mut m, "about the daemon", Author::Owner);
    assert!(m.save_description(root, "about the daemon").is_empty());
}

#[test]
fn saving_offline_keeps_nothing_and_says_so() {
    let mut m = model();
    m.connected = false;
    let root = m.nodes[0].id;
    assert!(m.save_description(root, "x").is_empty());
    assert!(m.status.contains("not connected"), "{}", m.status);
}

#[test]
fn let_claude_write_it_sends_chat_describe_and_waits_for_the_answer() {
    let mut m = model();
    let root = m.nodes[0].id;
    assert!(!m.rewriting(root));
    assert_eq!(m.describe(root), vec![Call::ChatDescribe { node_id: root }]);
    assert!(m.rewriting(root));
    assert!(m.describe(root).is_empty(), "one request at a time");
    let call = Call::ChatDescribe { node_id: root };
    let answer = serde_json::to_value(ChatDescribed {
        description: "x".into(),
    })
    .unwrap();
    assert!(m.on_response(&call, Ok(answer)).is_empty());
    assert!(
        !m.rewriting(root),
        "answered: the node event shows the text"
    );
}

#[test]
fn a_busy_answer_leaves_the_owners_text_and_says_so() {
    let mut m = model();
    let root = m.nodes[0].id;
    described(&mut m, "mine", Author::Owner);
    m.describe(root);
    let call = Call::ChatDescribe { node_id: root };
    m.on_response(
        &call,
        Err(RpcError::new(ErrorCode::Busy, "edited meanwhile")),
    );
    assert!(!m.rewriting(root));
    assert_eq!(m.nodes[0].content.description.as_deref(), Some("mine"));
    assert!(m.status_is_error());
    assert!(m.status.contains("kept"), "{}", m.status);
}

#[test]
fn another_refusal_clears_the_wait_too() {
    let mut m = model();
    let root = m.nodes[0].id;
    m.describe(root);
    let call = Call::ChatDescribe { node_id: root };
    m.on_response(
        &call,
        Err(RpcError::new(
            ErrorCode::BadRequest,
            "nothing to describe yet",
        )),
    );
    assert!(!m.rewriting(root));
    assert!(m.status.contains("nothing to describe yet"), "{}", m.status);
}

#[test]
fn a_dropped_connection_ends_the_wait() {
    let mut m = model();
    let root = m.nodes[0].id;
    m.describe(root);
    m.on_disconnected("gone");
    assert!(!m.rewriting(root));
}
