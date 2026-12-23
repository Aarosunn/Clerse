use super::*;
use crate::fixtures::menu as menu_fixtures;
use crate::state::NoDaemon;
use clerse_protocol::{Collection, CollectionId, INBOX, NodeContent, ProjectPatch};

mod added;
mod drag;
mod home;
mod marks;
mod mouse;
mod nav;
mod settings;
mod sidebar;
mod waiting;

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
        account_id: 1,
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

fn req(id: &str, project: ProjectId, node: NodeId, tool: &str, input: Value) -> PermissionRequest {
    PermissionRequest {
        driver: clerse_protocol::Driver::Claude,
        request_id: id.into(),
        project_id: project,
        node_id: node,
        agent_id: None,
        allow: clerse_protocol::Allow::Always,
        tool_name: tool.into(),
        kind: crate::fixtures::kind_of(tool),
        input,
        description: None,
        decision_reason: None,
        ask_rule: None,
        files: vec![],
        details: vec![],
        // Asked 19 s ago with the default 60 s timeout: 41 s left.
        requested_at: Some(NOW - 19_000),
        deadline_ms: Some(NOW + 41_000),
        counts_from: None,
        tool_use_id: None,
        mode: Default::default(),
    }
}

/// Projects with their nodes (project ids filled in), and the collection list a fresh daemon has.
fn live(ps: Vec<(Project, Vec<Node>)>) -> Live {
    let mut l = Live {
        connected: true,
        now_ms: NOW,
        accounts: vec![crate::fixtures::account(1, "Claude Code")],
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
    screen_of(l, st).main
}

/// The Waiting sheet as the scene shows it (checked by `validate`).
fn waiting_of(l: &Live, st: &MenuState) -> Waiting {
    let sc = scene(l, st);
    assert_eq!(sc.validate(), Ok(()));
    match sc.overlay {
        Some(Overlay::Waiting(w)) => *w,
        o => panic!("{o:?}"),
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

/// The collection "Work" of [`five`].
const WORK: CollectionId = 2;

/// Five canvases, newest first: a, b, c, d, e (ids 1 to 5). c and e are in Work, the rest in
/// the Inbox. The sidebar lists Inbox (0) and Work (1).
fn five() -> Live {
    let mut l = live(
        ["a", "b", "c", "d", "e"]
            .into_iter()
            .zip(1..)
            .map(|(name, i)| {
                (
                    project(i, name, 0),
                    turn(2 * i - 1, None, name, NOW - i * MIN),
                )
            })
            .collect(),
    );
    l.collections.push(Collection {
        id: WORK,
        name: "Work".into(),
        position: 1,
    });
    l.projects[2].collection_id = WORK;
    l.projects[4].collection_id = WORK;
    l
}

fn to(project_id: ProjectId, collection_id: CollectionId) -> ProjectPatch {
    ProjectPatch {
        project_id,
        collection_id: Some(collection_id),
        state: None,
    }
}

/// The status bar's extras: "Range · 4 marked · 2 cut".
fn extra(l: &Live, st: &MenuState) -> String {
    screen_of(l, st).shell.status.extra
}
