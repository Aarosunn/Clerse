use super::*;
use clerse_protocol::NodeContent;
use serde_json::json;

mod chats;
mod daemon;
mod keys;
mod menu;

/// A done node of project 1 (shared by the state, workbench, btw and radial tests).
pub(crate) fn node(id: NodeId, parent: Option<NodeId>, role: Role) -> Node {
    Node {
        id,
        project_id: 1,
        parent_id: parent,
        role,
        status: NodeStatus::Done,
        content: NodeContent::default(),
        claude_session_id: None,
        x: 0.0,
        y: 0.0,
        created_at: 0,
    }
}

fn project(id: ProjectId, name: &str) -> Project {
    Project {
        id,
        path: format!("/tmp/{name}"),
        name: name.into(),
        created_at: 0,
        ..Default::default()
    }
}

/// Model with project 1 open and the SPEC §7.2 tree: 1 → 2 → {3, 4}, given
/// in scrambled order like a daemon replay might.
fn model() -> Model {
    let mut m = Model::new("/home/me");
    m.on_connected();
    let calls = m.on_response(
        &Call::ProjectList {
            include_trashed: true,
        },
        Ok(json!([project(1, "a")])),
    );
    assert_eq!(
        calls,
        vec![
            Call::EventsSubscribe { project_id: 1 },
            Call::NodeList { project_id: 1 },
            Call::AsideList { project_id: 1 },
            Call::SettingsGet {
                scope: "project:1".into(),
                key: FORK_HEADS_KEY.into()
            },
            Call::ViewList { project_id: 1 },
            Call::CanvasGet { project_id: 1 },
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

fn aside(id: i64, node: Option<NodeId>, status: NodeStatus) -> Aside {
    Aside {
        id,
        project_id: 1,
        node_id: node,
        question: format!("q{id}"),
        status,
        content: Default::default(),
        created_at: id,
        branch_node_id: None,
    }
}

fn att(name: &str) -> AttachmentInput {
    AttachmentInput {
        kind: clerse_protocol::AttachmentKind::File,
        name: name.into(),
        media_type: None,
        data: "x".into(),
    }
}

fn ids(m: &Model) -> Vec<NodeId> {
    m.nodes.iter().map(|n| n.id).collect()
}

fn press(m: &mut Model, keys: &[&str]) -> Vec<Call> {
    keys.iter().flat_map(|k| m.key(k)).collect()
}

fn permission(id: &str, tool: &str, input: Value) -> PermissionRequest {
    PermissionRequest {
        request_id: id.into(),
        project_id: 1,
        node_id: 2,
        tool_name: tool.into(),
        input,
        description: None,
        decision_reason: None,
        deadline_ms: 0,
        tool_use_id: None,
    }
}

fn rpc(code: &str) -> RpcError {
    RpcError {
        code: code.into(),
        message: "boom".into(),
    }
}

fn respond_call(id: &str) -> Call {
    Call::PermissionRespond {
        request_id: id.into(),
        decision: Decision::Allow,
        updated_input: None,
        message: None,
    }
}
