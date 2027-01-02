use super::*;
use clerse_protocol::{ErrorCode, NodeContent};
use serde_json::json;

mod about;
mod agents;
mod answer;
mod attempts;
mod chat_read;
mod chats;
mod daemon;
mod files;
mod folder;
mod keys;
mod lost;
mod menu;
mod moved_shell;
mod notes;
mod picked_mode;
mod repos;
mod rules;
mod start;
mod stopping;

pub(crate) fn node(id: NodeId, parent: Option<NodeId>, role: Role) -> Node {
    Node {
        id,
        project_id: 1,
        parent_id: parent,
        role,
        status: NodeStatus::Done,
        content: NodeContent::default(),
        account_id: 1,
        claude_session_id: None,
        created_at: 0,
    }
}

pub(crate) fn heads_branch(mut n: Node) -> Node {
    n.content.branch_head = true;
    n
}

pub(crate) fn project(id: ProjectId, name: &str) -> Project {
    Project {
        id,
        path: format!("/tmp/{name}"),
        name: name.into(),
        created_at: 0,
        ..Default::default()
    }
}

fn connect_again(m: &mut Model) {
    m.on_connected();
    m.on_response(&Call::ProjectList {}, Ok(json!([project(1, "a")])));
}

pub(crate) fn model() -> Model {
    let mut m = Model::new("/home/me");
    m.on_connected();
    let calls = m.on_response(&Call::ProjectList {}, Ok(json!([project(1, "a")])));
    assert_eq!(
        calls,
        vec![
            Call::EventsSubscribe { project_id: 1 },
            Call::CanvasChats { project_id: 1 },
            Call::NodeList { project_id: 1 },
            Call::AsideList { project_id: 1 },
            Call::ViewList { project_id: 1 },
            Call::CanvasGet { project_id: 1 },
            Call::RepoList { project_id: 1 },
            Call::CopyList { project_id: 1 },
        ]
    );
    let nodes = vec![
        node(4, Some(2), Role::User),
        node(1, None, Role::User),
        node(3, Some(2), Role::User),
        node(2, Some(1), Role::Assistant),
    ];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m
}

pub(crate) fn aside(id: i64, node: Option<NodeId>, status: NodeStatus) -> Aside {
    Aside {
        id,
        project_id: 1,
        node_id: node,
        question: format!("q{id}"),
        status,
        content: Default::default(),
        created_at: id,
        account_id: 1,
        branch_node_id: None,
        view_id: None,
    }
}

fn att(name: &str) -> AttachmentInput {
    AttachmentInput {
        kind: clerse_protocol::AttachmentKind::File,
        name: name.into(),
        media_type: None,
        data: "x".into(),
        upload: None,
    }
}

fn ids(m: &Model) -> Vec<NodeId> {
    m.nodes.iter().map(|n| n.id).collect()
}

fn press(m: &mut Model, keys: &[&str]) -> Vec<Call> {
    keys.iter().flat_map(|k| m.key(k)).collect()
}

pub(crate) fn permission(id: &str, tool: &str, input: Value) -> PermissionRequest {
    PermissionRequest {
        driver: clerse_protocol::Driver::Claude,
        request_id: id.into(),
        project_id: 1,
        node_id: 2,
        agent_id: None,
        allow: clerse_protocol::Allow::Always,
        tool_name: tool.into(),
        kind: crate::fixtures::kind_of(tool),
        input,
        description: None,
        decision_reason: None,
        ask_rule: None,
        opens: None,
        files: vec![],
        details: vec![],
        requested_at: None,
        deadline_ms: Some(0),
        counts_from: None,
        tool_use_id: None,
        mode: Default::default(),
    }
}

fn rpc(code: ErrorCode) -> RpcError {
    RpcError::new(code, "boom")
}

fn respond_call(id: &str) -> Call {
    Call::PermissionRespond {
        request_id: id.into(),
        decision: Decision::Allow,
        updated_input: None,
        message: None,
    }
}

fn armed_edit(m: &mut Model, id: NodeId, text: &str) {
    m.select(Some(id));
    let calls = m.resend_edited(id, text);
    let [call @ Call::TurnResend { .. }] = calls.as_slice() else {
        panic!("{calls:?}")
    };
    m.on_response(call, Err(rpc(ErrorCode::Busy)));
    assert_eq!((m.resend, m.mode), (Some(id), Mode::Insert));
}
