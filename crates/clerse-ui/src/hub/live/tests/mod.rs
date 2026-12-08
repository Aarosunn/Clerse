use super::*;
use crate::fixtures::menu as menu_fixtures;
use clerse_protocol::{Collection, CollectionId, INBOX, NodeContent};

mod drag;
mod home;
mod inbox;
mod marks;
mod mouse;
mod nav;
mod settings;
mod sidebar;

const NOW: i64 = 1_764_000_000_000;
const MIN: i64 = 60_000;

fn project(id: ProjectId, name: &str, created_at: i64) -> Project {
    Project {
        id,
        path: format!("/home/me/code/{name}"),
        name: name.into(),
        created_at,
        ..Default::default()
    }
}

fn node(id: NodeId, parent: Option<NodeId>, role: Role, text: &str, at: i64) -> Node {
    Node {
        id,
        project_id: 0,
        parent_id: parent,
        role,
        status: NodeStatus::Done,
        content: NodeContent {
            text: text.into(),
            ..Default::default()
        },
        claude_session_id: None,
        x: 0.,
        y: 0.,
        created_at: at,
    }
}

fn user(id: NodeId, parent: Option<NodeId>, text: &str, at: i64) -> Node {
    node(id, parent, Role::User, text, at)
}

fn reply(id: NodeId, parent: NodeId, text: &str, at: i64) -> Node {
    node(id, Some(parent), Role::Assistant, text, at)
}

fn tool(name: &str, input: Value, result: Option<&str>) -> ToolCall {
    ToolCall {
        id: format!("t-{name}"),
        name: name.into(),
        input,
        result: result.map(str::to_string),
        is_error: false,
        ..Default::default()
    }
}

fn req(id: &str, project: ProjectId, node: NodeId, tool: &str, input: Value) -> PermissionRequest {
    PermissionRequest {
        request_id: id.into(),
        project_id: project,
        node_id: node,
        tool_name: tool.into(),
        input,
        description: None,
        decision_reason: None,
        // Asked 19 s ago with the default 60 s timeout: 41 s left.
        requested_at: Some(NOW - 19_000),
        deadline_ms: NOW + 41_000,
        tool_use_id: None,
    }
}

/// Projects with their nodes (project ids filled in), and the collection list a fresh daemon has.
fn live(ps: Vec<(Project, Vec<Node>)>) -> Live {
    let mut l = Live {
        connected: true,
        now_ms: NOW,
        collections: vec![Collection {
            id: INBOX,
            name: "Inbox".into(),
            position: 0,
        }],
        ..Live::default()
    };
    for (p, mut ns) in ps {
        for n in &mut ns {
            n.project_id = p.id;
        }
        l.nodes.insert(p.id, ns);
        l.projects.push(p);
    }
    l
}

/// One turn: user `id`, reply `id + 1`.
fn turn(id: NodeId, parent: Option<NodeId>, prompt: &str, at: i64) -> Vec<Node> {
    vec![
        user(id, parent, prompt, at),
        reply(id + 1, id, &format!("re: {prompt}"), at),
    ]
}

fn screen_of(l: &Live, st: &MenuState) -> Screen {
    let sc = scene(l, st);
    assert_eq!(sc.validate(), Ok(()));
    sc.screen.unwrap()
}

fn home_of(l: &Live, st: &MenuState) -> Home {
    match screen_of(l, st).main {
        Main::Home(h) => h,
        m => panic!("{m:?}"),
    }
}

fn names(h: &Home) -> Vec<String> {
    h.table.rows().map(|r| r.name.clone()).collect()
}

fn keys(st: &mut MenuState, l: &Live, ks: &[&str]) -> Vec<Action> {
    ks.iter().filter_map(|k| key(st, l, k)).collect()
}

fn three() -> Live {
    live(vec![
        (project(1, "alpha", 0), turn(1, None, "a", NOW - 3 * MIN)),
        (project(2, "beta", 0), turn(3, None, "b", NOW - 2 * MIN)),
        (project(3, "gamma", 0), turn(5, None, "c", NOW - MIN)),
    ])
}

fn set(key: &str, value: Value) -> Action {
    Action::Send(Call::SettingsSet {
        scope: "global".into(),
        key: key.into(),
        value,
    })
}
