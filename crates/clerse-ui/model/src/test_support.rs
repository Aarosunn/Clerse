use clerse_protocol::*;
use serde_json::json;

use crate::state::Model;

pub fn node(id: NodeId, parent: Option<NodeId>, role: Role) -> Node {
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

pub fn heads_branch(mut n: Node) -> Node {
    n.content.branch_head = true;
    n
}

pub fn project(id: ProjectId, name: &str) -> Project {
    Project {
        id,
        path: format!("/tmp/{name}"),
        name: name.into(),
        created_at: 0,
        ..Default::default()
    }
}

pub fn model() -> Model {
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

pub fn agent(id: &str, status: AgentStatus, started_at: i64) -> Agent {
    Agent {
        id: id.as_bytes()[0].into(),
        project_id: 1,
        chat_id: 1,
        parent_node_id: 2,
        parent_agent_id: None,
        tool_call_id: id.into(),
        child_node_id: None,
        reply_node_id: None,
        description: format!("task {id}"),
        agent_type: None,
        model: Some("claude-haiku".into()),
        account_id: None,
        effort: None,
        status,
        stuck: None,
        asks_folder: false,
        asks_about: None,
        tool_call_count: 0,
        recent_tools: vec![],
        steps: vec![],
        answer: None,
        started_at,
        ended_at: None,
        quiet_since: None,
    }
}

pub fn shell(id: ShellId, status: ShellStatus) -> Shell {
    Shell {
        id,
        project_id: 1,
        chat_id: 1,
        parent_node_id: 2,
        tool_call_id: format!("t{id}"),
        command: format!("npm run s{id}"),
        title: String::new(),
        status,
        exit_code: match status {
            ShellStatus::Done => Some(0),
            ShellStatus::Failed => Some(1),
            _ => None,
        },
        started_at: 1_000,
        ended_at: (status != ShellStatus::Running).then_some(6_000),
        waited: false,
        told: false,
        quiet_since: None,
    }
}
