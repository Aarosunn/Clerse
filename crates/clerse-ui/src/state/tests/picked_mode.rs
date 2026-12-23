//! A mode the user picked is set before the message it was picked for, or the message is not sent.

use super::*;
use clerse_protocol::{AttachmentInput, AttachmentKind, ChatMode, PermissionMode as P};

fn set(node_id: NodeId, mode: P) -> Call {
    Call::ChatSetMode {
        node_id,
        mode,
        account_id: None,
    }
}

fn told(node_id: NodeId, mode: P) -> Result<Value, RpcError> {
    Ok(json!(ChatMode {
        node_id,
        mode,
        bypass_cli: None
    }))
}

fn click() -> crate::chat::window::PillClick {
    crate::chat::window::PillClick::in_a_test()
}

fn draft(id: NodeId) -> Node {
    let mut n = node(id, None, Role::User);
    n.status = NodeStatus::Draft;
    n
}

fn picture() -> AttachmentInput {
    AttachmentInput {
        name: "a.png".into(),
        media_type: Some("image/png".into()),
        kind: AttachmentKind::Image,
        data: "AAAA".into(),
    }
}

/// Project 1 is empty, Bypass is picked in its window and "hi" with a picture is sent: the
/// `branch.create` that went out.
fn first_message() -> (Model, Call) {
    let mut m = Model::new("/");
    m.on_connected();
    m.on_response(&Call::ProjectList {}, Ok(json!([project(1, "a")])));
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!([])));
    m.set_first_mode(&click(), P::Bypass, None);
    m.attach(picture());
    let mut calls = m.submit("hi");
    assert!(
        matches!(calls[..], [Call::BranchCreate { .. }]),
        "{calls:?}"
    );
    (m, calls.remove(0))
}

fn is_turn(calls: &[Call], id: NodeId, text: &str) -> bool {
    matches!(calls, [Call::TurnSend { node_id, prompt, .. }] if *node_id == id && prompt == text)
}

/// The text that is back, in the box or on its way to its window's, and how many files.
fn given_back(m: &mut Model) -> (String, usize) {
    let mut all = m.prompt.take();
    let mut files = std::mem::take(&mut m.attachments).len();
    for (_, message) in std::mem::take(&mut m.returned) {
        all += &message.text;
        files += message.files.len();
    }
    (all, files)
}

#[test]
fn the_first_message_goes_once_its_mode_is_set_and_only_once() {
    let (mut m, create) = first_message();
    // Enter again before the chat is there: that text stays, the first one is not lost.
    assert_eq!(m.submit("more"), []);
    assert_eq!(m.prompt.take(), "more");
    let calls = m.on_response(&create, Ok(json!(draft(5))));
    assert_eq!(calls, [set(5, P::Bypass)], "the message waits");
    assert_eq!(m.permission_mode(5), P::Bypass, "the pill shows the pick");
    // Another Enter meanwhile, and the read of the new window's mode, send nothing.
    assert_eq!(m.submit("more"), []);
    assert_eq!(given_back(&mut m), ("more".to_string(), 0));
    let read = Call::ChatGetMode { node_id: 5 };
    assert_eq!(m.on_response(&read, told(5, P::Auto)), []);
    assert_eq!(m.permission_mode(5), P::Bypass);
    m.apply(Event::ChatModeUpdated {
        node_id: 5,
        mode: P::Bypass,
        bypass_cli: None,
    });
    let calls = m.on_response(&set(5, P::Bypass), told(5, P::Bypass));
    assert!(is_turn(&calls, 5, "hi"), "{calls:?}");
    assert!(matches!(&calls[0], Call::TurnSend { attachments, .. } if attachments.len() == 1));
    // Nothing is left that could send it again.
    assert_eq!(m.on_response(&set(5, P::Bypass), told(5, P::Bypass)), []);
    m.on_disconnected("gone");
    assert_eq!(given_back(&mut m), (String::new(), 0));
}

#[test]
fn a_mode_that_cannot_be_set_gives_the_message_back() {
    let (mut m, create) = first_message();
    m.on_response(&create, Ok(json!(draft(5))));
    let calls = m.on_response(&set(5, P::Bypass), Err(rpc(ErrorCode::Internal)));
    assert_eq!(calls, [], "not in Auto either");
    assert_eq!(given_back(&mut m), ("hi".to_string(), 1));
    assert_eq!(m.permission_mode(5), P::Bypass, "the pill keeps the pick");
    assert_eq!(m.status, "not sent: the mode could not be set (boom)");
    assert!(m.status_is_error());
    // The next Enter sets it first again.
    assert_eq!(m.submit("hi"), [set(5, P::Bypass)]);
    let calls = m.on_response(&set(5, P::Bypass), told(5, P::Bypass));
    assert!(is_turn(&calls, 5, "hi"), "{calls:?}");
    // From here on the chat is in it: nothing to wait for.
    assert!(is_turn(&m.submit("next"), 5, "next"));
}

#[test]
fn a_connection_lost_before_the_mode_is_set_gives_the_message_back() {
    let (mut m, create) = first_message();
    m.on_response(&create, Ok(json!(draft(5))));
    m.on_lost(9, &set(5, P::Bypass));
    m.on_disconnected("gone");
    assert_eq!(given_back(&mut m), ("hi".to_string(), 1));
    assert!(m.status.starts_with("daemon disconnected"), "{}", m.status);
    m.on_connected();
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!([draft(5)])));
    assert_eq!(m.permission_mode(5), P::Bypass);
    assert_eq!(m.submit("hi"), [set(5, P::Bypass)]);
}

/// Its Bypass was still to be set when the user picked an account of another CLI, and that call was
/// lost too: the next message does not set the Bypass after all.
#[test]
fn a_bypass_that_was_left_is_not_set_later() {
    let (mut m, create) = first_message();
    m.on_response(&create, Ok(json!(draft(5))));
    m.on_response(&set(5, P::Bypass), Err(rpc(ErrorCode::Internal)));
    given_back(&mut m);
    assert_eq!(m.leave_bypass(5), [set(5, P::Auto)]);
    assert_eq!(m.permission_mode(5), P::Auto);
    m.on_lost(9, &set(5, P::Auto));
    m.on_disconnected("gone");
    m.on_connected();
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!([draft(5)])));
    assert_eq!(m.submit("hi"), [set(5, P::Auto)]);
    let calls = m.on_response(&set(5, P::Auto), told(5, P::Auto));
    assert!(is_turn(&calls, 5, "hi"), "{calls:?}");
}

/// The daemon made the chat, but nobody heard: the message is typed there again, in its mode.
#[test]
fn a_connection_lost_before_the_chat_is_known_keeps_the_pick() {
    let (mut m, create) = first_message();
    m.on_lost(9, &create);
    m.on_disconnected("gone");
    assert_eq!(given_back(&mut m), ("hi".to_string(), 1));
    assert_eq!(m.first_mode(), P::Bypass);
    m.on_connected();
    let other = node(4, None, Role::User);
    let list = json!([other, draft(5)]);
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(list));
    assert_eq!(m.selected, Some(5));
    assert_eq!(m.permission_mode(5), P::Bypass);
    assert_eq!(m.permission_mode(4), P::Auto, "not the other chat's");
    assert_eq!(m.submit("hi"), [set(5, P::Bypass)]);
}

#[test]
fn the_picked_mode_goes_to_the_messages_chat_whatever_appeared() {
    let (mut m, create) = first_message();
    let mut other = draft(4);
    m.apply(Event::NodeCreated {
        node: other.clone(),
    });
    other.status = NodeStatus::Done;
    m.apply(Event::NodeUpdated { node: other });
    let calls = m.on_response(&create, Ok(json!(draft(5))));
    assert_eq!(calls, [set(5, P::Bypass)]);
    assert_eq!(m.permission_mode(4), P::Auto, "not the other chat's");
}

/// The message used to stay behind and go into the next chat made, in another workspace.
#[test]
fn a_message_whose_workspace_was_left_still_goes_to_its_own_chat() {
    let (mut m, create) = first_message();
    m.projects.push(project(7, "b"));
    m.open_project(7);
    assert_eq!(m.first_mode(), P::Auto, "another workspace");
    let calls = m.on_response(&create, Ok(json!(draft(5))));
    assert_eq!(calls, [set(5, P::Bypass)]);
    let calls = m.on_response(&set(5, P::Bypass), told(5, P::Bypass));
    assert!(is_turn(&calls, 5, "hi"), "{calls:?}");
}

#[test]
fn a_new_chat_without_a_message_takes_the_pick_until_someone_else_sends_in_it() {
    let (mut m, _) = first_message();
    m.on_disconnected("gone");
    m.on_connected();
    m.prompt.take();
    // The daemon's event comes before the answer.
    m.apply(Event::NodeCreated { node: draft(5) });
    assert_eq!(m.permission_mode(5), P::Bypass);
    let calls = m.new_root_chat();
    let calls = m.on_response(&calls[0], Ok(json!(draft(5))));
    assert_eq!(calls, [set(5, P::Bypass)]);
    m.on_response(&set(5, P::Bypass), Err(rpc(ErrorCode::Internal)));
    // Its turn runs in the stored mode: the pill must not say another.
    m.apply(Event::NodeUpdated {
        node: node(5, None, Role::User),
    });
    assert_eq!(m.permission_mode(5), P::Auto);
}

/// The same in a chat that has messages: pick, then Enter before the daemon has answered.
#[test]
fn a_turn_waits_for_a_pick_that_is_still_on_its_way() {
    // The branch 4, 5: its reply is what a message goes on from.
    let mut m = model();
    m.apply(Event::NodeCreated {
        node: node(5, Some(4), Role::Assistant),
    });
    m.select(Some(5));
    assert!(is_turn(&m.submit("before"), 5, "before"), "nothing picked");
    assert_eq!(
        m.pick_mode(&click(), 5, P::Bypass, None),
        [set(5, P::Bypass)]
    );
    assert_eq!(m.submit("go"), []);
    assert_eq!(m.prompt.text, "", "taken");
    assert_eq!(m.retry(4), [], "one at a time");
    // A newer pick: the turn waits for that one too.
    assert_eq!(m.pick_mode(&click(), 5, P::Auto, None), [set(5, P::Auto)]);
    assert_eq!(m.on_response(&set(5, P::Bypass), told(4, P::Bypass)), []);
    let calls = m.on_response(&set(5, P::Auto), told(4, P::Auto));
    assert!(is_turn(&calls, 5, "go"), "{calls:?}");
    // Refused, it comes back, and the pill shows the mode the chat is in.
    m.pick_mode(&click(), 5, P::Bypass, None);
    assert_eq!(m.submit("again"), []);
    let refused = Err(rpc(ErrorCode::Internal));
    assert_eq!(m.on_response(&set(5, P::Bypass), refused), []);
    assert_eq!(m.returned, [(5, "again".into())]);
    assert_eq!(m.permission_mode(4), P::Auto);
    // Another chat's message does not wait.
    m.pick_mode(&click(), 5, P::Bypass, None);
    m.apply(Event::NodeCreated { node: draft(9) });
    assert!(is_turn(&m.submit_to(9, "other"), 9, "other"));
}

/// The send waits for the answer about the folder's settings while the user picks a mode.
#[test]
fn a_send_kept_for_the_folder_question_waits_for_the_pick_too() {
    let mut m = model();
    m.select(Some(2));
    let mut go = m.submit_to(2, "go");
    let asks = Err(RpcError::folder_question(
        clerse_protocol::Driver::Claude,
        "ask",
    ));
    let get = m.on_response(&go.remove(0), asks);
    assert_eq!(
        get,
        [Call::FolderGet {
            project_id: 1,
            driver: clerse_protocol::Driver::Claude
        }]
    );
    m.pick_mode(&click(), 2, P::Bypass, None);
    let yes = clerse_protocol::FolderAnswered {
        project_id: 1,
        driver: clerse_protocol::Driver::Claude,
        claude: clerse_protocol::FolderChoice::Yes,
    };
    assert_eq!(m.folder_answered(yes), []);
    let calls = m.on_response(&set(2, P::Bypass), told(1, P::Bypass));
    assert!(is_turn(&calls, 2, "go"), "{calls:?}");
}

/// REV2 D11: the pick named another node than the turn that waits for it, and the answer comes when
/// another workspace is open: nothing says any more that both are of one window.
#[test]
fn a_turn_that_waits_for_a_pick_goes_out_with_another_workspace_open() {
    let mut m = model();
    m.select(Some(2));
    m.pick_mode(&click(), 2, P::Bypass, None);
    assert_eq!(m.retry(1), [], "waits for the pick");
    m.open_project(2);
    let retry = Call::TurnResend {
        node_id: 1,
        prompt: None,
        options: Default::default(),
    };
    assert_eq!(
        m.on_response(&set(2, P::Bypass), told(1, P::Bypass)),
        [retry]
    );
    assert!(!m.turn_waits(1));
}
