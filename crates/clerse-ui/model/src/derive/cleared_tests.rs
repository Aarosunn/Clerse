use clerse_protocol::{Agent, Event, ShellStatus};

use super::*;
use crate::chat::shells::tests::shell;
use crate::state::side_windows::{SideId, SideKey};
use crate::state::tests::{heads_branch, model, node, permission};

const AGENTS: SideKind = SideKind::Agents;
const SHELLS: SideKind = SideKind::Shells;

fn said(id: NodeId, parent: Option<NodeId>, epoch: u32) -> Node {
    let role = [Role::Assistant, Role::User][id as usize % 2];
    let mut n = node(id, parent, role);
    n.content.text = format!("text {id}");
    n.content.session_epoch = epoch;
    n
}

fn cleared(mut head: Node) -> Node {
    head.content.window_session_epoch = Some(1);
    head
}

fn holding(nodes: Vec<Node>) -> Model {
    let mut m = model();
    m.nodes = nodes;
    m
}

fn agent(id: SideId, reply: NodeId, under: Option<SideId>, status: AgentStatus) -> Agent {
    let some = crate::fixtures::sides::model().agents_of(1)[1].clone();
    Agent {
        id,
        parent_node_id: reply,
        parent_agent_id: under,
        tool_call_id: format!("a{id}"),
        status,
        started_at: 1_000,
        ended_at: (status != AgentStatus::Running).then_some(6_000),
        ..some
    }
}

fn runs_agent(m: &mut Model, agent: Agent) {
    m.apply(Event::AgentUpdated { agent });
}

fn runs_shell(m: &mut Model, id: SideId, reply: NodeId, status: ShellStatus) {
    let shell = clerse_protocol::Shell {
        parent_node_id: reply,
        ..shell(id, status)
    };
    m.apply(Event::ShellUpdated { shell });
}

fn asks(m: &mut Model, id: &str, reply: NodeId) {
    m.permissions.push(PermissionRequest {
        node_id: reply,
        ..permission(id, "Bash", serde_json::json!({"command": "ls"}))
    });
}

fn run(m: &Model, ui: &UiState) -> Derived {
    let d = derive(m, ui, 9_000);
    d.scene.validate().unwrap();
    d
}

fn listed(d: &Derived, kind: SideKind, owner: NodeId) -> Vec<SideId> {
    let list = d.sides.get(&SideKey { kind, owner });
    list.map_or(vec![], |l| l.iter().map(|e| e.id).collect())
}

fn tabs(d: &Derived, kind: SideKind) -> Vec<SideId> {
    let heads = d.scene.windows.iter().filter_map(|w| w.side.head.as_ref());
    let of_kind = heads.filter(|h| h.key.kind == kind);
    of_kind.flat_map(|h| h.tabs.iter().map(|t| t.id)).collect()
}

fn thread(d: &Derived, id: WinId) -> Vec<String> {
    let window = d.scene.windows.iter().find(|w| w.id == id).unwrap();
    let Body::Thread { items, .. } = &window.body else {
        panic!("a chat");
    };
    (items.iter().enumerate())
        .map(|(i, it)| match it {
            Item::User { .. } => format!("text {}", d.node_of_item[&(id, i)]),
            Item::Assistant { .. } => "reply".to_string(),
            Item::Permission(_) => d.request_of_item[&(id, i)].clone(),
            other => panic!("{other:?}"),
        })
        .collect()
}

fn status(d: &Derived, id: WinId) -> TabStatus {
    let mut windows = d.scene.windows.iter();
    windows.find(|w| w.id == id).unwrap().status.clone()
}

#[test]
fn what_runs_or_waits_stays_in_sight_after_a_clear_and_what_ended_does_not() {
    use AgentStatus::{Done, Failed, Running, Stopped};
    for goes_on in [false, true] {
        let mut nodes = vec![cleared(said(1, None, 0)), said(2, Some(1), 0)];
        if goes_on {
            nodes.extend([said(3, Some(2), 1), said(4, Some(3), 1)]);
        }
        let mut m = holding(nodes);
        for (id, under, status) in [
            (10, None, Running),
            (11, Some(10), Done),
            (12, None, Done),
            (13, None, Failed),
            (14, None, Stopped),
            (15, Some(12), Stopped),
            (16, None, Done),
            (17, Some(16), Running),
        ] {
            runs_agent(&mut m, agent(id, 2, under, status));
        }
        for (id, status) in [
            (20, ShellStatus::Running),
            (21, ShellStatus::Done),
            (22, ShellStatus::Failed),
            (23, ShellStatus::Stopped),
        ] {
            runs_shell(&mut m, id, 2, status);
        }
        asks(&mut m, "r", 2);
        let d = run(&m, &UiState::default());
        assert_eq!(listed(&d, AGENTS, 1), [10, 11, 16, 17], "{goes_on}");
        assert_eq!(listed(&d, SHELLS, 1), [20], "{goes_on}");
        let new = [&["text 3", "reply", "r"][..], &["r"]][usize::from(!goes_on)];
        assert_eq!(thread(&d, 1), new);
        assert_eq!(status(&d, 1), TabStatus::Waiting, "{goes_on}");
        let chat = d.scene.windows.iter().find(|w| w.id == 1).unwrap();
        assert_eq!(chat.side.chips.len(), 1, "the agents' button");
    }
}

#[test]
fn a_message_after_the_clear_keeps_its_own_that_ended() {
    let mut m = holding(vec![
        cleared(said(1, None, 0)),
        said(2, Some(1), 0),
        said(3, Some(2), 1),
        said(4, Some(3), 1),
    ]);
    for (id, reply) in [(10, 2), (11, 4)] {
        runs_agent(&mut m, agent(id, reply, None, AgentStatus::Done));
        runs_shell(&mut m, id, reply, ShellStatus::Done);
    }
    let d = run(&m, &UiState::default());
    assert_eq!(
        (listed(&d, AGENTS, 1), listed(&d, SHELLS, 1)),
        (vec![11], vec![11])
    );
}

#[test]
fn an_open_window_keeps_what_ends_in_it_after_a_clear() {
    let mut m = holding(vec![cleared(said(1, None, 0)), said(2, Some(1), 0)]);
    let mut ui = UiState::default();
    for (id, under) in [(10, None), (11, None), (12, None), (13, Some(12))] {
        runs_agent(&mut m, agent(id, 2, under, AgentStatus::Running));
    }
    runs_shell(&mut m, 20, 2, ShellStatus::Running);
    runs_shell(&mut m, 21, 2, ShellStatus::Running);
    let key = |kind| SideKey { kind, owner: 1 };
    ui.sides.open(key(AGENTS), 10);
    ui.sides.open(key(AGENTS), 13);
    ui.sides.open(key(SHELLS), 20);
    let d = run(&m, &ui);
    assert_eq!(
        (tabs(&d, AGENTS), tabs(&d, SHELLS)),
        (vec![10, 13], vec![20])
    );

    for (id, under) in [(10, None), (11, None), (12, None), (13, Some(12))] {
        runs_agent(&mut m, agent(id, 2, under, AgentStatus::Done));
    }
    runs_shell(&mut m, 20, 2, ShellStatus::Done);
    runs_shell(&mut m, 21, 2, ShellStatus::Done);
    let d = run(&m, &ui);
    assert_eq!(
        (tabs(&d, AGENTS), tabs(&d, SHELLS)),
        (vec![10, 13], vec![20])
    );
    assert_eq!(listed(&d, AGENTS, 1), [10, 12, 13], "11 has no window");
    assert_eq!(listed(&d, SHELLS, 1), [20], "21 has no window");

    ui.sides.close_tab(key(AGENTS), 13);
    ui.sides.close(key(SHELLS));
    let d = run(&m, &ui);
    assert_eq!(
        (listed(&d, AGENTS, 1), listed(&d, SHELLS, 1)),
        (vec![10], vec![])
    );
}

#[test]
fn what_a_cleared_branch_started_shows_at_the_branch_only() {
    let mut m = holding(vec![
        said(1, None, 0),
        said(2, Some(1), 0),
        cleared(heads_branch(said(3, Some(2), 0))),
        said(4, Some(3), 0),
    ]);
    runs_agent(&mut m, agent(10, 4, None, AgentStatus::Running));
    runs_shell(&mut m, 20, 4, ShellStatus::Running);
    asks(&mut m, "r", 4);
    let d = run(&m, &UiState::default());
    let lists = |owner| (listed(&d, AGENTS, owner), listed(&d, SHELLS, owner));
    assert_eq!(lists(3), (vec![10], vec![20]));
    assert_eq!(lists(1), (vec![], vec![]));
    assert_eq!(thread(&d, 3), ["r"]);
    assert_eq!(thread(&d, 1), ["text 1", "reply"]);
}

#[test]
fn a_folded_branch_shown_in_the_chat_does_not_hide_what_ran_before_the_clear() {
    let mut branch = heads_branch(said(5, Some(4), 1));
    branch.content.docked = true;
    let mut m = holding(vec![
        cleared(said(1, None, 0)),
        said(2, Some(1), 0),
        said(3, Some(2), 1),
        said(4, Some(3), 1),
        branch,
        said(6, Some(5), 1),
    ]);
    runs_agent(&mut m, agent(10, 2, None, AgentStatus::Running));
    runs_shell(&mut m, 20, 2, ShellStatus::Running);
    asks(&mut m, "r", 2);
    let mut ui = UiState::default();
    ui.dock_pick.insert(3, 5);
    let d = run(&m, &ui);
    assert_eq!(
        (listed(&d, AGENTS, 1), listed(&d, SHELLS, 1)),
        (vec![10], vec![20])
    );
    assert_eq!(thread(&d, 1), ["text 3", "reply", "text 5", "reply", "r"]);
}

fn sent_again(mut n: Node, of: NodeId) -> Node {
    n.content.resend_of = Some(of);
    n
}

fn replaced(mut n: Node) -> Node {
    n.content.replaced = true;
    n
}

#[test]
fn a_command_goes_on_in_its_list_when_its_message_is_sent_again() {
    let in_the_chat = vec![
        said(1, None, 0),
        said(2, Some(1), 0),
        replaced(said(3, Some(2), 0)),
        said(4, Some(3), 0),
        sent_again(said(5, Some(2), 0), 3),
        said(6, Some(5), 0),
    ];
    let first_message = vec![
        replaced(said(1, None, 0)),
        said(4, Some(1), 0),
        sent_again(said(5, None, 0), 1),
        said(6, Some(5), 0),
    ];
    let on_a_branch = vec![
        said(1, None, 0),
        said(2, Some(1), 0),
        replaced(heads_branch(said(3, Some(2), 0))),
        said(4, Some(3), 0),
        sent_again(said(5, Some(2), 0), 3),
        said(6, Some(5), 0),
    ];
    for (nodes, owner) in [(in_the_chat, 1), (first_message, 1), (on_a_branch, 3)] {
        let mut m = holding(nodes);
        runs_shell(&mut m, 20, 4, ShellStatus::Running);
        runs_shell(&mut m, 21, 4, ShellStatus::Done);
        runs_shell(&mut m, 22, 6, ShellStatus::Done);
        let d = run(&m, &UiState::default());
        let lists: Vec<_> = (d.sides.iter())
            .map(|(k, l)| (*k, l.iter().map(|e| e.id).collect::<Vec<_>>()))
            .collect();
        let key = SideKey {
            kind: SHELLS,
            owner,
        };
        assert_eq!(lists, [(key, vec![20, 22])], "21 ended with its reply gone");
    }
}

#[test]
fn an_open_command_keeps_its_window_when_its_message_is_sent_again() {
    let mut m = holding(vec![
        replaced(said(1, None, 0)),
        said(2, Some(1), 0),
        sent_again(said(3, None, 0), 1),
        said(4, Some(3), 0),
    ]);
    let (kind, owner) = (SHELLS, 1);
    let key = SideKey { kind, owner };
    let mut ui = UiState::default();
    ui.sides.open(key, 20);
    for status in [ShellStatus::Running, ShellStatus::Stopped] {
        runs_shell(&mut m, 20, 2, status);
        assert_eq!(tabs(&run(&m, &ui), SHELLS), [20], "{status:?}");
    }
    ui.sides.close(key);
    assert_eq!(listed(&run(&m, &ui), SHELLS, 1), [0i64; 0]);
}

#[test]
fn a_branch_in_the_place_of_the_whole_chat_does_not_hide_its_command() {
    let mut branch = heads_branch(said(5, None, 0));
    branch.content.docked = true;
    branch.content.branch_of = Some(3);
    let mut m = holding(vec![
        replaced(said(1, None, 0)),
        said(2, Some(1), 0),
        sent_again(said(3, None, 0), 1),
        said(4, Some(3), 0),
        branch,
        said(6, Some(5), 0),
    ]);
    runs_shell(&mut m, 20, 2, ShellStatus::Running);
    let (kind, owner) = (SHELLS, 1);
    let mut ui = UiState::default();
    ui.sides.open(SideKey { kind, owner }, 20);
    ui.dock_pick.insert(1, 5);
    let d = run(&m, &ui);
    assert_eq!(thread(&d, 1), ["text 5", "reply"], "the branch is shown");
    assert_eq!(listed(&d, SHELLS, 1), [20]);
    assert_eq!(tabs(&d, SHELLS), [20]);
}
