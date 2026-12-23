//! `derive` on small hand-built models: threads, links, cards, selection.

use clerse_protocol::{
    Call, Event, Node, NodeContent, NodeId, NodeStatus, PermissionOutcome, PermissionRequest,
    Project, Role, ToolCall, ToolPermission,
};
use clerse_ui::canvas::scene::DiffBanner;
use clerse_ui::canvas::scene::*;
use clerse_ui::canvas::section;
use clerse_ui::derive::{
    Derived, PinnedFile, UiState, derive, format_duration, pinned_win, relative_time,
};
use clerse_ui::state::Model;
use serde_json::{Value, json};

mod attempts;
mod cards;
mod clear;
mod requests;
mod status;
mod tools;
mod windows;

const NOW: i64 = 1_764_200_000_000; // 2025-11-26 23:33 UTC

fn node(id: NodeId, parent: Option<NodeId>, role: Role, text: &str) -> Node {
    Node {
        id,
        project_id: 1,
        parent_id: parent,
        role,
        status: NodeStatus::Done,
        content: NodeContent {
            text: text.into(),
            ..Default::default()
        },
        account_id: 1,
        claude_session_id: None,
        x: 0.,
        y: 0.,
        created_at: NOW - 4 * 60_000,
    }
}

fn u(id: NodeId, parent: Option<NodeId>) -> Node {
    node(id, parent, Role::User, &format!("prompt {id}"))
}

/// Message `id` made as the head of a branch.
fn b(id: NodeId, parent: Option<NodeId>) -> Node {
    let mut n = u(id, parent);
    n.content.branch_head = true;
    n
}

fn a(id: NodeId, parent: NodeId) -> Node {
    node(id, Some(parent), Role::Assistant, &format!("reply {id}"))
}

fn model(nodes: Vec<Node>) -> Model {
    let mut m = Model::new("/tmp");
    m.on_connected();
    let p = |id, name: &str| Project {
        id,
        path: format!("/tmp/{name}"),
        name: name.into(),
        created_at: 0,
        ..Default::default()
    };
    m.on_response(
        &Call::ProjectList {},
        Ok(json!([p(1, "clerse"), p(2, "other")])),
    );
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m
}

/// Give `m` one open View per tool (ids 1, 2, ... in order, made at node 4).
fn with_view(m: &mut Model, tools: &[(NodeId, usize)]) {
    for (i, &(n, t)) in tools.iter().enumerate() {
        let item = clerse_ui::viewer::item_for_tool(&m.nodes[m.index_of(n).unwrap()], t).unwrap();
        m.apply(Event::ViewUpdated {
            view: clerse_protocol::View {
                id: i as i64 + 1,
                project_id: 1,
                node_id: Some(4),
                linked_id: None,
                state: clerse_protocol::ViewState::Open,
                item,
                place: None,
                call: None,
                created_at: 0,
                updated_at: 0,
            },
        });
    }
}

/// The window of View 1.
fn view1() -> WinId {
    clerse_ui::viewer::view_win(1)
}

fn run(m: &Model, ui: &UiState) -> Derived {
    run_at(m, ui, NOW)
}

fn run_at(m: &Model, ui: &UiState, now: i64) -> Derived {
    let d = derive(m, ui, now);
    d.scene.validate().unwrap();
    d
}

fn win(d: &Derived, id: WinId) -> &Win {
    d.scene.windows.iter().find(|w| w.id == id).unwrap()
}

fn items(d: &Derived, id: WinId) -> &[Item] {
    match &win(d, id).body {
        Body::Thread { items, .. } => items,
        b => panic!("not a thread: {b:?}"),
    }
}

fn threads(d: &Derived) -> Vec<WinId> {
    d.scene
        .windows
        .iter()
        .filter(|w| w.kind == WinKind::Thread)
        .map(|w| w.id)
        .collect()
}

fn chain() -> Vec<Node> {
    vec![u(1, None), a(2, 1), u(3, Some(2)), a(4, 3)]
}

fn tool(name: &str, input: Value, result: Option<&str>, is_error: bool) -> ToolCall {
    ToolCall {
        id: format!("t-{name}"),
        name: name.into(),
        kind: clerse_ui::fixtures::kind_of(name),
        input,
        result: result.map(str::to_string),
        is_error,
        ..Default::default()
    }
}

fn request(id: &str, project: i64, node: NodeId, tool: &str, input: Value) -> PermissionRequest {
    PermissionRequest {
        driver: clerse_protocol::Driver::Claude,
        request_id: id.into(),
        project_id: project,
        node_id: node,
        agent_id: None,
        allow: clerse_protocol::Allow::Always,
        tool_name: tool.into(),
        kind: clerse_ui::fixtures::kind_of(tool),
        input,
        description: None,
        decision_reason: None,
        ask_rule: None,
        files: vec![],
        details: vec![],
        requested_at: None,
        deadline_ms: Some(NOW + 41_000),
        counts_from: None,
        tool_use_id: None,
        mode: Default::default(),
    }
}

/// [`chain`] in a chat of a Codex account that keeps plans.
fn codex_model(mut nodes: Vec<Node>) -> Model {
    for n in &mut nodes {
        n.account_id = 2;
    }
    let mut m = model(nodes);
    let mut codex = clerse_ui::fixtures::account(2, "Work");
    codex.driver = clerse_protocol::Driver::Codex;
    codex.capabilities.plan = true;
    let claude = clerse_ui::fixtures::account(1, "Claude Code");
    let asks = m.on_response(&Call::AccountList {}, Ok(json!([claude, codex])));
    // The nodes came first: only now is it known that this chat may have a plan.
    assert_eq!(asks, [Call::PlanGet { node_id: 4 }]);
    m
}
