//! The question about a folder's own settings: what waits for it, and where it goes.

use super::*;
use clerse_protocol::{FolderAnswered, FolderChoice};

fn send(node_id: NodeId, prompt: &str) -> Call {
    Call::TurnSend {
        node_id,
        prompt: prompt.into(),
        options: Default::default(),
        attachments: vec![],
    }
}

fn refuse(m: &mut Model, call: &Call) -> Vec<Call> {
    m.on_response(call, Err(RpcError::new(ErrorCode::FolderQuestion, "ask")))
}

const GET: Call = Call::FolderGet { project_id: 1 };

fn record() -> Value {
    json!({"project_id": 1, "files": [".mcp.json"], "found": [], "problems": []})
}

/// A model whose send from node 2 waits, its card up.
fn asked() -> Model {
    let mut m = model();
    assert_eq!(refuse(&mut m, &send(2, "go")), [GET]);
    assert!(m.folder_card(|_| true).is_none(), "nothing to show yet");
    assert_eq!(m.on_response(&GET, Ok(record())), []);
    m
}

#[test]
fn a_refused_send_waits_and_goes_out_with_the_answer() {
    let mut m = asked();
    assert!(m.prompt.text.is_empty() && m.returned.is_empty());
    assert_eq!(m.folder_card(|n| n == 2).unwrap().0, 2);
    assert!(m.folder_card(|n| n == 3).is_none(), "only in its window");
    let calls = m.answer_folder(FolderChoice::No);
    let answer = Call::FolderAnswer {
        project_id: 1,
        claude: FolderChoice::No,
    };
    assert_eq!(calls, std::slice::from_ref(&answer));
    assert_eq!(m.answer_folder(FolderChoice::Yes), [], "one click counts");
    assert_eq!(m.on_response(&answer, Ok(record())), [send(2, "go")]);
    assert!(m.folder_card(|_| true).is_none());
    assert_eq!(m.folders.len(), 1);
}

#[test]
fn one_answer_lets_every_window_go_in_order() {
    let mut m = asked();
    let retry = Call::TurnResend {
        node_id: 3,
        prompt: None,
    };
    assert_eq!(refuse(&mut m, &retry), []);
    // More for the same place joins what waits there: alone it would find the window busy.
    assert_eq!(refuse(&mut m, &send(2, "and more")), []);
    let told = FolderAnswered {
        project_id: 1,
        claude: FolderChoice::Yes,
    };
    assert_eq!(m.folder_answered(told), [send(2, "go\n\nand more"), retry]);
    assert_eq!(m.folder_answered(told), [], "never twice");
}

#[test]
fn another_clients_answer_found_on_reading_sends_at_once() {
    let mut m = model();
    refuse(&mut m, &send(2, "go"));
    let mut answered = record();
    answered["claude"] = json!("yes");
    assert_eq!(m.on_response(&GET, Ok(answered)), [send(2, "go")]);
}

#[test]
fn not_now_gives_back_what_waits_in_that_window_only() {
    let mut m = asked();
    refuse(&mut m, &send(4, "other"));
    let edit = Call::TurnResend {
        node_id: 3,
        prompt: Some("edited".into()),
    };
    refuse(&mut m, &edit);
    assert!(m.folder_not_now(|n| n == 2));
    assert_eq!(m.returned, [(2, "go".to_string())]);
    assert!(!m.folder_not_now(|n| n == 2));
    assert!(m.folder_not_now(|n| n == 3));
    assert_eq!((m.prompt.text.as_str(), m.resend), ("edited", Some(3)));
    assert!(m.folder_card(|n| n == 4).is_some());
}

#[test]
fn a_lost_connection_or_a_failed_read_gives_everything_back() {
    let mut m = asked();
    m.answer_folder(FolderChoice::Yes);
    m.on_disconnected("gone");
    assert_eq!(m.returned, [(2, "go".to_string())]);
    assert!(m.folder_card(|_| true).is_none());

    let mut m = model();
    refuse(&mut m, &send(2, "go"));
    m.on_response(&GET, Err(RpcError::new(ErrorCode::Internal, "disk")));
    assert_eq!(m.returned, [(2, "go".to_string())]);
}

#[test]
fn a_failed_answer_can_be_given_again() {
    let mut m = asked();
    let call = m.answer_folder(FolderChoice::Yes).remove(0);
    assert!(!m.folder_not_now(|_| true), "it is on its way");
    m.on_response(&call, Err(RpcError::new(ErrorCode::Internal, "disk")));
    assert_eq!(m.answer_folder(FolderChoice::Yes), [call]);
}
