//! `derive` on small hand-built models: threads, links, cards, selection (SPEC §7.7).

use clerse_protocol::{
    Call, Event, Node, NodeContent, NodeId, NodeStatus, PermissionOutcome, PermissionRequest,
    Project, Role, ToolCall, ToolPermission,
};
use clerse_ui::canvas::scene::*;
use clerse_ui::derive::{
    Derived, PinnedFile, UiState, derive, format_duration, pinned_win, relative_time,
};
use clerse_ui::state::Model;
use serde_json::{Value, json};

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
        claude_session_id: None,
        x: 0.,
        y: 0.,
        created_at: NOW - 4 * 60_000,
    }
}

fn u(id: NodeId, parent: Option<NodeId>) -> Node {
    node(id, parent, Role::User, &format!("prompt {id}"))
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

#[test]
fn single_chain_is_one_window() {
    let m = model(chain());
    let d = run(&m, &UiState::default());
    assert_eq!(threads(&d), [1]);
    assert_eq!(items(&d, 1).len(), 4);
    assert_eq!(win(&d, 1).title, "prompt 1");
    assert_eq!(win(&d, 1).branch.as_deref(), Some("main"));
    assert_eq!(win(&d, 1).status, TabStatus::Idle("4 min ago".into()));
    assert_eq!(
        win(&d, 1).meta,
        None,
        "meta is for windows that are not chats"
    );
    assert_eq!(d.node_of_item[&(1, 2)], 3);
    let labels: Vec<_> = d.scene.sections.iter().map(|s| s.label.as_str()).collect();
    // One section per chat row, labelled with the chat's title (V010-SPEC 2).
    assert_eq!(labels, ["prompt 1"]);
    assert!(d.scene.links.is_empty());
}

#[test]
fn a_chat_shows_the_root_nodes_title_and_description_and_is_renamable() {
    let mut nodes = chain();
    nodes[0].content.title = Some("Fix the parser".into());
    nodes[0].content.description = Some("Why the tape replay drops lines".into());
    nodes[0].content.described_by = Some(clerse_protocol::Author::Agent);
    // A branch off reply 2 keeps its derived name: titles belong to the chat's root only.
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let m = model(nodes);
    let d = run(&m, &UiState::default());
    assert_eq!(win(&d, 1).title, "Fix the parser");
    assert_eq!(d.title_key[&1], clerse_ui::derive::TitleKey::Chat(1));
    // The description is the row above the messages, not one of them: the items are the
    // messages and map to their nodes from index 0.
    assert_eq!(
        win(&d, 1).about,
        Some(About {
            text: "Why the tape replay drops lines".into(),
            by_agent: true,
            rewriting: false,
        })
    );
    assert_eq!(items(&d, 1).len(), 4);
    assert_eq!(d.node_of_item[&(1, 0)], 1);
    assert_eq!(win(&d, 5).about, None, "a branch has no description row");
    assert_eq!(win(&d, 5).title, "prompt 5");
    assert!(matches!(
        d.title_key[&5],
        clerse_ui::derive::TitleKey::Branch(5)
    ));
    // Without stored text the title comes from the first message; the row invites one.
    let d = run(&model(chain()), &UiState::default());
    assert_eq!(win(&d, 1).title, "prompt 1");
    assert_eq!(items(&d, 1).len(), 4);
    assert_eq!(win(&d, 1).about, Some(About::default()));
}

#[test]
fn fork_in_the_middle_is_a_second_window_with_a_branch_link() {
    // 1 → 2 → 3 → 4, and 5 → 6 forked from reply 2.
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let m = model(nodes);
    let d = run(&m, &UiState::default());
    assert_eq!(threads(&d), [1, 5]);
    assert_eq!(items(&d, 5).len(), 2);
    assert_eq!(win(&d, 5).branch.as_deref(), Some("prompt-5"));
    let l = &d.scene.links[0];
    assert_eq!(
        (l.kind, l.from_win, l.from_item, l.to_win),
        (LinkKind::Branch, 1, 1, 5)
    );
    assert_eq!(d.node_of_item[&(1, 1)], 2);
}

#[test]
fn a_branch_window_has_a_chats_size_and_a_long_slug_is_capped() {
    // 1 → 2 → 3 → 4, and 5 → 6 forked from reply 2 with a long-worded prompt.
    let mut nodes = chain();
    nodes.extend([
        node(
            5,
            Some(2),
            Role::User,
            "Internationalisation considerations everywhere please",
        ),
        a(6, 5),
    ]);
    let mut m = model(nodes);
    m.select(Some(4));
    let d = run(&m, &UiState::default());
    let branch = win(&d, 5).branch.clone().unwrap();
    assert!(branch.chars().count() <= 24, "{branch}");
    assert!(branch.starts_with("internationalisation-"), "{branch}");
    // A branch is a chat: a new chat's size (unmeasured canvas: the caps), like its chat's,
    // selected or not (the full composer fits inside; longer threads scroll).
    let size = |d: &Derived, id| (win(d, id).rect.w, win(d, id).rect.h);
    assert_eq!(size(&d, 5), (860., 900.));
    assert_eq!(size(&d, 1), (860., 900.));
    m.select(Some(6));
    let d = run(&m, &UiState::default());
    assert_eq!(size(&d, 5), (860., 900.));
    // Measured, it keeps the size it was made with, like a chat.
    let mut ui = UiState {
        new_chat_size: Some((700., 600.)),
        ..Default::default()
    };
    ui.keep_chat_sizes(&run(&m, &ui));
    ui.new_chat_size = Some((500., 400.));
    assert_eq!(size(&run(&m, &ui), 5), (700., 600.));
}

#[test]
fn fork_at_a_leaf_then_continue_on_the_parent() {
    // `f` on leaf 4 made draft 5; then Continue on 4 added user 6.
    let mut nodes = chain();
    let mut draft = node(5, Some(4), Role::User, "");
    draft.status = NodeStatus::Draft;
    nodes.push(draft);
    let mut m = model(nodes);
    let ui = UiState {
        fork_heads: [5].into(),
        ..Default::default()
    };
    let d = run(&m, &ui);
    assert_eq!(threads(&d), [1, 5]);
    assert!(items(&d, 5).is_empty());
    // A new, empty branch is named "branch" (its slug), not "New chat" like a new chat.
    assert_eq!(win(&d, 5).title, "branch");
    assert_eq!(win(&d, 5).branch.as_deref(), Some("branch"));

    m.apply(Event::NodeCreated {
        node: u(6, Some(4)),
    });
    let d = run(&m, &ui);
    assert_eq!(threads(&d), [1, 5]);
    assert_eq!(d.win_of_node[&6], 1);
    assert_eq!(d.win_of_node[&5], 5);
    assert_eq!(items(&d, 1).len(), 5);
    let l = &d.scene.links[0];
    assert_eq!((l.from_win, l.from_item, l.to_win), (1, 3, 5));
}

#[test]
fn second_root_is_another_thread() {
    let mut nodes = chain();
    nodes.extend([u(7, None), a(8, 7)]);
    let d = run(&model(nodes), &UiState::default());
    assert_eq!(threads(&d), [1, 7]);
    // Rows = chats: the second chat has a row (section) of its own, below the first.
    assert_eq!(
        win(&d, 7).section,
        Some(clerse_ui::canvas::layout::chat_section(1))
    );
    assert_eq!(win(&d, 7).rect.x, win(&d, 1).rect.x);
    assert!(win(&d, 7).rect.y > win(&d, 1).rect.y + win(&d, 1).rect.h);
    assert!(d.scene.links.is_empty());
}

#[test]
fn a_closed_chat_is_not_drawn_and_its_row_goes() {
    let mut nodes = chain();
    nodes.extend([u(7, None), a(8, 7), u(9, Some(8))]);
    nodes[0].content.off_canvas = true;
    let mut m = model(nodes);
    m.select(Some(3));
    let d = run(&m, &UiState::default());
    // Chat 1 is closed: only chat 7 is drawn, in the first row; nothing maps to chat 1.
    assert_eq!(threads(&d), [7]);
    assert_eq!(win(&d, 7).section, Some(clerse_ui::canvas::layout::MAIN));
    assert!(!d.win_of_node.contains_key(&3));
    assert_eq!(
        d.scene.selected, None,
        "the selection was in the closed chat"
    );
}

#[test]
fn a_branch_opens_at_its_chats_bottom_right_corner() {
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let d = run(&model(nodes), &UiState::default());
    let (c, b) = (win(&d, 1).rect, win(&d, 5).rect);
    assert_eq!((b.x, b.y), (c.x + c.w + 24., c.y + c.h + 24.));
    assert_eq!(win(&d, 5).section, win(&d, 1).section);
}

/// C13: a branch with no saved spot follows its parent window where it is drawn; a saved spot
/// wins; a sibling keeps its own spot when the one above it moved.
#[test]
fn a_branch_with_no_saved_spot_follows_its_parent_and_a_saved_spot_wins() {
    use clerse_protocol::{CanvasLayout, WindowKind, WindowPlacement};
    // 5 forks reply 2, 7 forks reply 6 (a branch of 5), 8 forks reply 4 (5's sibling).
    let mut nodes = chain();
    nodes.extend([
        u(5, Some(2)),
        a(6, 5),
        u(7, Some(6)),
        a(9, 7),
        u(8, Some(4)),
    ]);
    let mut m = model(nodes);
    let ui = UiState {
        fork_heads: [7, 8].into(),
        ..Default::default()
    };
    let at = |kind, id, x, y| WindowPlacement {
        kind,
        id,
        x,
        y,
        w: 0.,
        h: 0.,
    };
    let corner = |r: Rect| (r.x + r.w + 24., r.y + r.h + 24.);
    let xy = |r: Rect| (r.x, r.y);
    let before = run(&m, &ui);
    assert_eq!(threads(&before), [1, 5, 7, 8]);
    let r = |d: &Derived, id| win(d, id).rect;
    assert_eq!(
        xy(r(&before, 7)),
        corner(r(&before, 5)),
        "a branch of a branch"
    );
    assert_eq!(
        xy(r(&before, 8)),
        (r(&before, 5).x, r(&before, 5).y + r(&before, 5).h + 24.),
        "a sibling under the previous one"
    );
    // The chat saved elsewhere: its branches open at its drawn corner.
    m.layout = Some(CanvasLayout {
        camera: None,
        windows: vec![at(WindowKind::Chat, 1, 40., 50.)],
    });
    let d = run(&m, &ui);
    assert_eq!(xy(r(&d, 5)), corner(r(&d, 1)));
    assert_eq!(xy(r(&d, 7)), corner(r(&d, 5)));
    // Branch 5 saved far away: its spot wins, its sub-branch follows it, its sibling stays.
    m.layout = Some(CanvasLayout {
        camera: None,
        windows: vec![at(WindowKind::Branch, 5, 3000., 100.)],
    });
    let d = run(&m, &ui);
    assert_eq!(xy(r(&d, 5)), (3000., 100.));
    assert_eq!(xy(r(&d, 7)), corner(r(&d, 5)));
    assert_eq!(r(&d, 8), r(&before, 8), "the sibling does not re-stack");
}

/// R-A6: a resized chat (bigger or smaller) takes its unsaved branches to its drawn corner; the
/// next sibling stays stacked under the first.
#[test]
fn unsaved_branches_open_off_a_resized_chats_drawn_corner() {
    // 5 forks reply 2, 8 forks reply 4 (5's sibling).
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5), u(8, Some(4))]);
    let m = model(nodes);
    let mut ui = UiState {
        fork_heads: [8].into(),
        ..Default::default()
    };
    for size in [(1200., 1000.), (500., 400.)] {
        ui.win_size.insert(1, size);
        let d = run(&m, &ui);
        let (c, b5, b8) = (win(&d, 1).rect, win(&d, 5).rect, win(&d, 8).rect);
        assert_eq!((c.w, c.h), size);
        assert_eq!(
            (b5.x, b5.y),
            (c.x + c.w + 24., c.y + c.h + 24.),
            "first branch at the drawn corner of a {size:?} chat"
        );
        assert_eq!((b8.x, b8.y), (b5.x, b5.y + b5.h + 24.));
    }
}

fn tool(name: &str, input: Value, result: Option<&str>, is_error: bool) -> ToolCall {
    ToolCall {
        id: format!("t-{name}"),
        name: name.into(),
        input,
        result: result.map(str::to_string),
        is_error,
        ..Default::default()
    }
}

#[test]
fn tools_become_tool_lines_and_attachments_and_open_as_windows() {
    let mut nodes = chain();
    nodes[3].content.tools = vec![
        tool(
            "Edit",
            json!({"file_path": "src/a.rs", "old_string": "x\ny", "new_string": "x\nz\nw"}),
            Some("ok"),
            false,
        ),
        tool("Grep", json!({"pattern": "foo"}), None, false),
        tool("Bash", json!({"command": "cargo test"}), Some("boom"), true),
    ];
    let mut m = model(nodes);
    let d = run(&m, &UiState::default());
    let it = items(&d, 1);
    assert_eq!(it.len(), 4 + 3);
    let Item::Assistant { attachments, .. } = &it[3] else {
        panic!()
    };
    let kinds: Vec<_> = attachments.iter().map(|a| a.kind).collect();
    assert_eq!(kinds, [WinKind::Diff, WinKind::Terminal]);
    let Item::Tool(edit) = &it[4] else { panic!() };
    assert_eq!(
        (
            edit.verb.as_str(),
            edit.target.as_str(),
            edit.stat.as_deref()
        ),
        ("Edit", "src/a.rs", Some("+3 \u{2212}2"))
    );
    assert_eq!(
        (edit.state, edit.index, edit.opens),
        (ToolState::Done, 0, true)
    );
    // A lone search stays a plain line; it has no result and its reply is done: stopped.
    let Item::Tool(grep) = &it[5] else { panic!() };
    assert_eq!(
        (grep.verb.as_str(), grep.target.as_str()),
        ("Search", "foo")
    );
    assert_eq!((grep.state, grep.opens), (ToolState::Stopped, false));
    let Item::Tool(bash) = &it[6] else { panic!() };
    assert_eq!(
        (bash.verb.as_str(), bash.state, bash.index),
        ("$", ToolState::Failed, 2)
    );

    // Open the Bash terminal (tool 2 = second attachment) in a View.
    let ui = UiState::default();
    with_view(&mut m, &[(4, 2)]);
    let d = run(&m, &ui);
    let id = view1();
    let w = win(&d, id);
    assert_eq!(
        (w.kind, w.title.as_str(), w.meta.as_deref()),
        (WinKind::Terminal, "cargo test", None)
    );
    assert_eq!(
        w.body,
        Body::Terminal {
            lines: vec!["$ cargo test".into(), "boom".into()],
            footer: Some("failed".into())
        }
    );
    let Item::Assistant { attachments, .. } = &items(&d, 1)[3] else {
        panic!()
    };
    assert_eq!(
        (attachments[1].opens, attachments[1].active),
        (Some(id), true)
    );
    assert_eq!(attachments[0].opens, None);
    let l = &d.scene.links[0];
    assert_eq!(
        (l.kind, l.from_win, l.from_item, l.from_attachment, l.to_win),
        (LinkKind::Attachment, 1, 3, Some(1), id)
    );

    // The diff numbers from 1.
    with_view(&mut m, &[(4, 0)]);
    let d = run(&m, &ui);
    let Body::Unified { rows, path, .. } = &win(&d, view1()).body else {
        panic!()
    };
    assert!(path.ends_with(".rs") || !path.is_empty());
    let removed: Vec<_> = rows
        .iter()
        .filter(|l| l.kind == DiffKind::Removed)
        .collect();
    let added: Vec<_> = rows.iter().filter(|l| l.kind == DiffKind::Added).collect();
    assert_eq!(removed.len(), 2);
    assert_eq!((added[2].number, added[2].kind), (3, DiffKind::Added));
    assert_eq!(removed[1].number, 2);
    assert!(
        rows[..2].iter().all(|l| l.kind == DiffKind::Removed),
        "removed first"
    );
}

#[test]
fn reads_in_a_row_fold_into_one_line_and_keep_item_indices_right() {
    let mut nodes = chain();
    nodes[3].content.tools = vec![
        tool("Read", json!({"file_path": "src/a.rs"}), Some("x"), false),
        tool("Grep", json!({"pattern": "foo"}), Some("y"), false),
        tool("Read", json!({"file_path": "src/b.rs"}), Some("x"), false),
        tool("Bash", json!({"command": "ls"}), Some("z"), false),
        tool("Read", json!({"file_path": "src/c.rs"}), Some("x"), false),
    ];
    let m = model(nodes);
    let d = run(&m, &UiState::default());
    let it = items(&d, 1);
    // user, reply, user, reply, then: group(3), Bash, lone Read.
    assert_eq!(it.len(), 4 + 3);
    let Item::ToolGroup(g) = &it[4] else { panic!() };
    assert_eq!(
        (g.lead.as_str(), g.rest.as_str()),
        ("Read 2 files", "\u{b7} 1 search")
    );
    assert_eq!(g.state, ToolState::Done);
    assert_eq!(
        g.rows.iter().map(|r| r.index).collect::<Vec<_>>(),
        [0, 1, 2]
    );
    assert!(!g.open);
    assert!(matches!(&it[5], Item::Tool(r) if r.verb == "$" && r.index == 3));
    assert!(matches!(&it[6], Item::Tool(r) if r.verb == "Read" && r.index == 4));
    // Every item still maps to its node, and the reply keeps its margin icons.
    for i in 0..it.len() {
        assert!(d.node_of_item.contains_key(&(1, i)), "item {i}");
    }
    assert_eq!(d.node_of_item[&(1, 6)], 4);

    // Opened by view state; a row's time is the daemon's (finished_at - started_at).
    let mut ui = UiState::default();
    ui.tools_open.insert((4, 0));
    let mut m = m;
    let read = m
        .nodes
        .iter_mut()
        .flat_map(|n| n.content.tools.iter_mut())
        .find(|t| t.id == "t-Read")
        .unwrap();
    read.started_at = Some(10_000);
    read.finished_at = Some(11_200);
    let d = run(&m, &ui);
    let Item::ToolGroup(g) = &items(&d, 1)[4] else {
        panic!()
    };
    assert!(g.open);
    assert_eq!(
        g.rows[0].time.as_deref(),
        Some("1.2s"),
        "a row keeps its own time"
    );
    assert_eq!(g.rows[1].time, None, "the group itself has none");
}

#[test]
fn minimised_tools_leave_one_chip_per_reply_and_keep_running_ones() {
    let mut nodes = chain();
    nodes[3].content.tools = vec![
        tool("Read", json!({"file_path": "a.rs"}), Some("x"), false),
        tool("Read", json!({"file_path": "b.rs"}), Some("x"), false),
        tool("Bash", json!({"command": "ls"}), Some("z"), true),
    ];
    let m = model(nodes);
    let ui = UiState {
        tools_min: true,
        ..Default::default()
    };
    let d = run(&m, &ui);
    let it = items(&d, 1);
    assert_eq!(it.len(), 4 + 1, "reply, then one chip");
    assert_eq!(
        it[4],
        Item::ToolsFolded(3),
        "two reads and a failed command"
    );
    assert_eq!(d.node_of_item[&(1, 4)], 4);

    // A tool still running stays; a streaming reply's folded count excludes it.
    let mut nodes = chain();
    nodes[3].status = NodeStatus::Streaming;
    nodes[3].content.tools = vec![
        tool("Bash", json!({"command": "ls"}), Some("z"), false),
        tool("Bash", json!({"command": "sleep 9"}), None, false),
    ];
    let d = run(&model(nodes), &ui);
    let it = items(&d, 1);
    assert!(matches!(&it[4], Item::Tool(r) if r.state == ToolState::Running));
    assert_eq!(it[5], Item::ToolsFolded(1));
}

#[test]
fn a_running_read_names_its_file() {
    let mut nodes = chain();
    nodes[3].status = NodeStatus::Streaming;
    nodes[3].content.tools = vec![
        tool("Read", json!({"file_path": "src/a.rs"}), Some("x"), false),
        tool("Read", json!({"file_path": "/w/src/store.rs"}), None, false),
    ];
    let d = run(&model(nodes), &UiState::default());
    let Item::ToolGroup(g) = &items(&d, 1)[4] else {
        panic!()
    };
    assert_eq!((g.lead.as_str(), g.rest.as_str()), ("Reading", "store.rs"));
    assert_eq!(g.state, ToolState::Running);
}

fn request(id: &str, project: i64, node: NodeId, tool: &str, input: Value) -> PermissionRequest {
    PermissionRequest {
        request_id: id.into(),
        project_id: project,
        node_id: node,
        tool_name: tool.into(),
        input,
        description: None,
        decision_reason: None,
        requested_at: None,
        deadline_ms: NOW + 41_000,
        tool_use_id: None,
        mode: Default::default(),
    }
}

#[test]
fn pending_request_is_a_card_in_its_thread() {
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let mut m = model(nodes);
    m.apply(Event::ControlRequest(request(
        "r1",
        1,
        6,
        "Bash",
        json!({"command": "cargo clippy"}),
    )));
    let d = run(&m, &UiState::default());
    let it = items(&d, 5);
    let Item::Permission(card) = it.last().unwrap() else {
        panic!()
    };
    assert_eq!(card.title, "Allow Claude to run this command?");
    assert_eq!(card.command, "cargo clippy");
    assert_eq!(card.seconds_left, 41);
    let opts: Vec<_> = card
        .options
        .iter()
        .map(|o| (o.key.as_str(), o.label.as_str()))
        .collect();
    assert_eq!(
        opts,
        [
            ("y", "Allow once"),
            ("a", "Always allow Bash"),
            ("n", "Deny"),
            ("d", "Defer")
        ]
    );
    assert_eq!(d.request_of_item[&(5, it.len() - 1)], "r1");
    assert_eq!(win(&d, 5).status, TabStatus::Waiting);
    assert_eq!(win(&d, 1).status, TabStatus::Idle("4 min ago".into()));
    assert_eq!(d.scene.inbox, 1);
}

#[test]
fn request_of_another_project_only_counts_in_the_inbox() {
    let mut m = model(chain());
    // Node 4 exists here, but the request is project 2's.
    m.apply(Event::ControlRequest(request(
        "r2",
        2,
        4,
        "Bash",
        json!({}),
    )));
    let d = run(&m, &UiState::default());
    assert!(
        !items(&d, 1)
            .iter()
            .any(|i| matches!(i, Item::Permission(_)))
    );
    assert!(d.request_of_item.is_empty());
    assert_eq!(d.scene.inbox, 1);
}

#[test]
fn ask_user_question_lists_its_options_with_the_cursor() {
    let mut m = model(chain());
    m.apply(Event::ControlRequest(request(
        "q1",
        1,
        4,
        "AskUserQuestion",
        json!({"questions": [{"question": "Which?", "header": "Pick",
            "options": [{"label": "A", "description": ""}, {"label": "B", "description": ""}]}]}),
    )));
    m.key("j"); // the model is in request mode: j moves the option cursor
    let d = run(&m, &UiState::default());
    let Some(Item::Permission(card)) = items(&d, 1).last() else {
        panic!()
    };
    assert_eq!(card.title, "Which?");
    let opts: Vec<_> = card
        .options
        .iter()
        .map(|o| (o.key.as_str(), o.label.as_str(), o.primary))
        .collect();
    assert_eq!(
        opts,
        [("1", "A", false), ("2", "B", true), ("n", "Decline", false)]
    );
}

#[test]
fn streaming_marks_the_last_reply_and_writes_writing() {
    let mut m = model(chain());
    m.apply(Event::AssistantDelta {
        node_id: 4,
        text: " more".into(),
    });
    let d = run(&m, &UiState::default());
    assert!(matches!(
        items(&d, 1)[3],
        Item::Assistant {
            streaming: true,
            ..
        }
    ));
    assert!(matches!(
        items(&d, 1)[1],
        Item::Assistant {
            streaming: false,
            ..
        }
    ));
    assert_eq!(win(&d, 1).status, TabStatus::Writing);
}

/// The tab status of `chain()` with its last reply (node 4) streaming `text` and `tools`.
fn live_status(text: &str, tools: Vec<ToolCall>) -> TabStatus {
    let mut nodes = chain();
    nodes[3].status = NodeStatus::Streaming;
    nodes[3].content.text = text.into();
    nodes[3].content.tools = tools;
    win(&run(&model(nodes), &UiState::default()), 1)
        .status
        .clone()
}

#[test]
fn a_live_tab_says_what_the_turn_is_doing() {
    let out = |name: &str| tool(name, json!({}), None, false);
    let done = |name: &str| tool(name, json!({}), Some("ok"), false);
    assert_eq!(live_status("", vec![]), TabStatus::Thinking);
    assert_eq!(live_status("Let me look.", vec![]), TabStatus::Writing);
    for name in ["Read", "Grep", "Glob"] {
        assert_eq!(live_status("", vec![out(name)]), TabStatus::Reading);
    }
    assert_eq!(live_status("", vec![out("Bash")]), TabStatus::Running);
    assert_eq!(live_status("", vec![out("WebFetch")]), TabStatus::Running);
    // Only the last tool counts, and only while its result is out.
    assert_eq!(
        live_status("", vec![out("Read"), done("Bash")]),
        TabStatus::Writing
    );
    assert_eq!(
        live_status("text", vec![done("Bash"), out("Read")]),
        TabStatus::Reading
    );
}

#[test]
fn durations_read_like_a_shell_timer() {
    assert_eq!(format_duration(0), "0s");
    assert_eq!(format_duration(4_999), "4s");
    assert_eq!(format_duration(59_999), "59s");
    assert_eq!(format_duration(60_000), "1m 0s");
    assert_eq!(format_duration(72_300), "1m 12s");
    assert_eq!(format_duration(3_725_000), "62m 5s");
    assert_eq!(format_duration(-5), "0s", "a clock that ran backwards");
}

#[test]
fn a_running_turn_shows_its_time_so_far_and_a_finished_one_does_not() {
    let mut nodes = chain();
    assert_eq!(
        win(&run(&model(nodes.clone()), &UiState::default()), 1).turn_time,
        None
    );
    // The reply node was created 72 s ago and still streams.
    nodes[3].status = NodeStatus::Streaming;
    nodes[3].created_at = NOW - 72_300;
    let d = run(&model(nodes), &UiState::default());
    assert_eq!(win(&d, 1).turn_time.as_deref(), Some("1m 12s"));
}

#[test]
fn a_finished_tab_says_how_the_turn_ended() {
    let ended = |error: &str, reason| {
        let mut m = model(chain());
        m.apply(Event::Error {
            node_id: Some(4),
            message: error.into(),
            reason,
        });
        win(&run(&m, &UiState::default()), 1).status.clone()
    };
    // `turn.cancel` ends the turn as an error with the typed reason, whatever the text says.
    assert_eq!(
        ended("whatever", Some(clerse_protocol::EndReason::Cancelled)),
        TabStatus::Stopped
    );
    assert_eq!(ended("cancelled", None), TabStatus::Failed);
    assert_eq!(
        ended("claude exited 1", Some(clerse_protocol::EndReason::Crashed)),
        TabStatus::Failed
    );
}

#[test]
fn a_pending_request_outranks_a_live_turn_and_only_chats_have_a_status() {
    let mut nodes = chain();
    nodes[3].status = NodeStatus::Streaming;
    nodes[3].content.tools = vec![tool("Bash", json!({"command": "ls"}), None, false)];
    let mut m = model(nodes);
    with_view(&mut m, &[(4, 0)]);
    let ui = UiState::default();
    assert_eq!(win(&run(&m, &ui), 1).status, TabStatus::Running);
    m.apply(Event::ControlRequest(request(
        "r1",
        1,
        4,
        "Bash",
        json!({"command": "ls"}),
    )));
    let d = run(&m, &ui);
    assert_eq!(win(&d, 1).status, TabStatus::Waiting);
    assert_eq!(win(&d, view1()).status, TabStatus::None);
    // Answered: back to what the turn is doing.
    m.apply(Event::PermissionResolved {
        request_id: "r1".into(),
        allowed: true,
        reason: String::new(),
        outcome: None,
        resolved_at: None,
        tool_use_id: None,
    });
    assert_eq!(win(&run(&m, &ui), 1).status, TabStatus::Running);
}

#[test]
fn selection_gives_exactly_one_full_composer_and_the_cursor() {
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let mut m = model(nodes);
    m.selected = Some(5);
    let ui = UiState {
        context_tokens: [(5, 11_800)].into(),
        ..Default::default()
    };
    let d = run(&m, &ui);
    assert_eq!(d.scene.selected, Some(5));
    assert_eq!(d.cursor, Some((5, 0)));
    let Body::Thread { composer, .. } = &win(&d, 5).body else {
        panic!()
    };
    let Composer::Full {
        branch,
        mode,
        context_tokens,
        context_fill,
        model,
        ..
    } = composer
    else {
        panic!("{composer:?}")
    };
    assert_eq!(
        (
            branch.as_str(),
            mode.as_str(),
            context_tokens.as_str(),
            model.as_str()
        ),
        ("prompt-5", "normal", "11.8k", "default")
    );
    assert!((context_fill - 0.059).abs() < 1e-3);
    let Body::Thread { composer, .. } = &win(&d, 1).body else {
        panic!()
    };
    assert_eq!(
        composer,
        &Composer::Compact {
            placeholder: "Reply on main".into()
        }
    );
    let crumb: Vec<_> = d.scene.crumb.iter().map(|c| c.text.as_str()).collect();
    // workspace / chat (the root window's title) / branch.
    assert_eq!(crumb, ["clerse", "prompt 1", "prompt-5"]);
}

#[test]
fn no_project_and_empty_project() {
    let m = Model::new("/tmp");
    let d = run(&m, &UiState::default());
    assert!(d.scene.windows.is_empty());
    assert_eq!(d.scene.crumb[0].text, "clerse");

    let d = run(&model(vec![]), &UiState::default());
    assert_eq!(threads(&d), [clerse_ui::derive::EMPTY_WIN]);
    assert_eq!(d.scene.selected, Some(clerse_ui::derive::EMPTY_WIN));
}

#[test]
fn the_empty_projects_new_chat_follows_the_canvas() {
    let m = model(vec![]);
    let size = |ui: &UiState| {
        let r = win(&run(&m, ui), clerse_ui::derive::EMPTY_WIN).rect;
        (r.w, r.h)
    };
    // Unmeasured: the caps. Measured: the canvas's size, every time (no chat is made yet).
    assert_eq!(size(&UiState::default()), (860., 900.));
    let mut ui = UiState {
        new_chat_size: Some((700., 600.)),
        ..Default::default()
    };
    assert_eq!(size(&ui), (700., 600.));
    ui.keep_chat_sizes(&run(&m, &ui));
    ui.new_chat_size = Some((650., 500.));
    assert_eq!(size(&ui), (650., 500.));
}

#[test]
fn a_chat_keeps_the_size_it_was_made_with_and_a_stored_size_wins() {
    let mut nodes = chain();
    let mut ui = UiState {
        new_chat_size: Some((700., 600.)),
        ..Default::default()
    };
    let d = run(&model(nodes.clone()), &ui);
    assert_eq!(d.sizes, [(1, (700., 600.))]);
    ui.keep_chat_sizes(&d);
    // The canvas shrinks, then a second chat is made: only the new chat gets the new size.
    ui.new_chat_size = Some((500., 400.));
    nodes.extend([u(10, None), a(11, 10)]);
    let mut m = model(nodes);
    let d = run(&m, &ui);
    let size = |d: &Derived, id| (win(d, id).rect.w, win(d, id).rect.h);
    assert_eq!(size(&d, 1), (700., 600.));
    assert_eq!(size(&d, 10), (500., 400.));
    ui.keep_chat_sizes(&d);
    assert_eq!(ui.chat_size[&10], (500., 400.));
    // A size the user stored (`canvas.set` w/h) wins over the kept one.
    m.layout = Some(clerse_protocol::CanvasLayout {
        camera: None,
        windows: vec![clerse_protocol::WindowPlacement {
            kind: clerse_protocol::WindowKind::Chat,
            id: 1,
            x: 40.,
            y: 50.,
            w: 610.,
            h: 480.,
        }],
    });
    assert_eq!(size(&run(&m, &ui), 1), (610., 480.));
}

/// C9: a chat's frame is fitted round its windows where they are drawn (artifact
/// `C.fitSection`), so a section moved by one delta takes its frame along; other rows stay.
#[test]
fn a_chats_frame_follows_its_windows_where_they_are_drawn() {
    use clerse_ui::canvas::layout::{MAIN, chat_section};
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5), u(10, None), a(11, 10)]);
    let mut m = model(nodes);
    m.apply(Event::ViewUpdated {
        view: clerse_protocol::View {
            id: 1,
            project_id: 1,
            node_id: Some(4),
            linked_id: None,
            state: clerse_protocol::ViewState::Open,
            item: clerse_protocol::ViewItem {
                kind: clerse_protocol::ViewKind::Note,
                title: "note".into(),
                node_id: None,
                tool_use_id: None,
                path: None,
                text: Some("n".into()),
                media_type: None,
                data: None,
            },
            place: None,
            created_at: 0,
            updated_at: 0,
        },
    });
    let frame = |d: &Derived, id| {
        d.scene
            .sections
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.rect)
            .unwrap()
    };
    let mut ui = UiState::default();
    let before = run(&m, &ui);
    let section: Vec<WinId> = before
        .scene
        .windows
        .iter()
        .filter(|w| w.section == Some(MAIN))
        .map(|w| w.id)
        .collect();
    assert_eq!(section, [1, 5, view1()], "the chat, its branch, its View");
    for &id in &section {
        let r = win(&before, id).rect;
        ui.win_pos.insert(id, (r.x + 200., r.y - 60.));
    }
    let after = run(&m, &ui);
    let f = frame(&before, MAIN);
    assert_eq!(
        frame(&after, MAIN),
        Rect {
            x: f.x + 200.,
            y: f.y - 60.,
            ..f
        }
    );
    assert_eq!(
        frame(&after, chat_section(1)),
        frame(&before, chat_section(1)),
        "the next chat's frame stays"
    );
}

#[test]
fn parked_threads_fold_and_drop_their_lines() {
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let ui = UiState {
        parked: [5].into(),
        ..Default::default()
    };
    let d = run(&model(nodes), &ui);
    let w = win(&d, 5);
    assert!(w.folded && w.body == Body::Empty);
    assert!(d.scene.links.is_empty());
    assert!(!d.node_of_item.keys().any(|k| k.0 == 5));
}

#[test]
fn error_node_shows_a_stopped_tag_or_a_failed_row_not_a_bubble() {
    let mut nodes = chain();
    nodes[3].status = NodeStatus::Error;
    nodes[3].content.error = Some("cancelled".into());
    nodes[3].content.end = Some(clerse_protocol::EndReason::Cancelled);
    let d = run(&model(nodes.clone()), &UiState::default());
    assert_eq!(items(&d, 1).last(), Some(&Item::Stopped(None)));
    nodes[3].content.error = Some("boom".into());
    nodes[3].content.end = None;
    let d = run(&model(nodes.clone()), &UiState::default());
    assert_eq!(items(&d, 1).last(), Some(&Item::Failed("boom".into())));
    // The typed reason picks the wording; the CLI's text is the detail.
    nodes[3].content.end = Some(clerse_protocol::EndReason::Overloaded);
    nodes[3].content.error = Some("API Error: 529\nmore".into());
    let d = run(&model(nodes), &UiState::default());
    assert_eq!(
        items(&d, 1).last(),
        Some(&Item::Failed("Overloaded \u{b7} API Error: 529".into()))
    );
}

#[test]
fn relative_time_words() {
    let t = |ago_ms: i64| relative_time(NOW - ago_ms, NOW);
    assert_eq!(t(10_000), "just now");
    assert_eq!(t(4 * 60_000), "4 min ago");
    assert_eq!(t(65 * 60_000), "1 h ago");
    assert_eq!(t(30 * 3_600_000), "yesterday");
    assert_eq!(t(3 * 86_400_000), "Nov 23");
    assert_eq!(relative_time(0, NOW), "Jan 1");
}

#[test]
fn messages_are_parsed_as_markdown() {
    let mut nodes = chain();
    nodes[0].content.text = "Do **this** with `x`".into();
    nodes[1].content.text = "Plan:\n\n- one\n- **two**\n\n```rust\nfn a() {}\n```".into();
    // The last reply is still arriving: its open `**` is closed, no raw marker is left.
    nodes[3].content.text = "so far **bol".into();
    nodes[3].status = NodeStatus::Streaming;
    let d = run(&model(nodes), &UiState::default());
    let its = items(&d, 1);
    let Item::User { blocks: u, .. } = &its[0] else {
        panic!()
    };
    assert_eq!(
        u,
        &[Block::Paragraph(vec![
            Span::plain("Do "),
            Span::plain("this").bold(),
            Span::plain(" with "),
            Span::plain("x").code(),
        ])]
    );
    let Item::Assistant {
        blocks, streaming, ..
    } = &its[1]
    else {
        panic!()
    };
    assert!(!streaming);
    assert!(matches!(&blocks[0], Block::Paragraph(_)));
    let Block::List { items, .. } = &blocks[1] else {
        panic!("{blocks:?}")
    };
    assert_eq!(items.len(), 2);
    assert_eq!(
        items[1].blocks,
        [Block::Paragraph(vec![Span::plain("two").bold()])]
    );
    assert_eq!(
        blocks[2],
        Block::CodeBlock {
            lang: Some("rust".into()),
            text: "fn a() {}\n".into()
        }
    );
    let Item::Assistant {
        blocks, streaming, ..
    } = &its[3]
    else {
        panic!()
    };
    assert!(streaming);
    assert_eq!(
        blocks,
        &[Block::Paragraph(vec![
            Span::plain("so far "),
            Span::plain("bol").bold()
        ])]
    );
}

#[test]
fn window_ids_are_stable_across_a_delta() {
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let mut m = model(nodes);
    let before = threads(&run(&m, &UiState::default()));
    m.apply(Event::NodeCreated {
        node: u(7, Some(6)),
    });
    m.apply(Event::NodeCreated { node: a(8, 7) });
    let d = run(&m, &UiState::default());
    assert_eq!(threads(&d), before);
    assert_eq!(d.win_of_node[&8], 5);
}

#[test]
fn two_hundred_nodes_twenty_forks_derive_fast() {
    // A 180-node main chain with 20 one-prompt forks off its replies.
    let mut nodes = vec![u(1, None)];
    for id in 2..=180 {
        nodes.push(if id % 2 == 0 {
            a(id, id - 1)
        } else {
            u(id, Some(id - 1))
        });
    }
    for f in 0..20 {
        nodes.push(u(181 + f, Some(2 + f * 8)));
    }
    let m = model(nodes);
    let ui = UiState::default();
    let start = std::time::Instant::now();
    let d = derive(&m, &ui, NOW);
    let took = start.elapsed();
    d.scene.validate().unwrap();
    assert_eq!(threads(&d).len(), 21);
    assert!(took.as_millis() < 50, "{took:?}");
    // Router precondition: main-thread lines reach the branch column in the same top-to-bottom
    // order they leave the main window.
    let targets: Vec<f32> = d
        .scene
        .links
        .iter()
        .map(|l| win(&d, l.to_win).rect.y)
        .collect();
    assert!(targets.windows(2).all(|p| p[0] < p[1]), "{targets:?}");
}

#[test]
fn a_stopped_turn_keeps_its_reply_and_a_failed_one_is_a_quiet_row() {
    let end = |id, parent, why: &str| {
        let mut n = a(id, parent);
        n.status = NodeStatus::Error;
        n.content.error = Some(why.into());
        n
    };
    let m = model(vec![
        u(1, None),
        end(2, 1, "cancelled"),
        u(3, Some(2)),
        end(4, 3, "boom"),
    ]);
    let mut m = m;
    m.nodes[1].content.end = Some(clerse_protocol::EndReason::Cancelled);
    m.nodes[1].content.finished_at = Some(m.nodes[1].created_at + 12_000);
    let ui = UiState::default();
    let d = run(&m, &ui);
    let it = items(&d, 1);
    assert!(
        matches!(&it[1], Item::Assistant { .. }),
        "partial reply stays"
    );
    assert_eq!(it[2], Item::Stopped(Some("12s".into())));
    assert_eq!(it[5], Item::Failed("boom".into()));
    assert_eq!(it.len(), 6, "no \"failed: cancelled\" bubble");
}

#[test]
fn consecutive_file_edits_fold_into_one_line_with_summed_counts() {
    let edit = |f: &str, old: &str, new: &str| {
        tool(
            "Edit",
            json!({"file_path": f, "old_string": old, "new_string": new}),
            Some("ok"),
            false,
        )
    };
    let mut nodes = chain();
    nodes[3].content.tools = vec![
        edit("a.rs", "x", "x\ny"),
        edit("a.rs", "p\nq", "r"),
        tool(
            "Write",
            json!({"file_path": "b.rs", "content": "1\n2\n3"}),
            Some("ok"),
            false,
        ),
        tool("Read", json!({"file_path": "c.rs"}), Some("ok"), false),
    ];
    let d = run(&model(nodes), &UiState::default());
    let it = items(&d, 1);
    let Item::ToolGroup(g) = &it[4] else {
        panic!("{it:?}")
    };
    assert_eq!(g.lead, "Edited 2 files", "two edits of a.rs are one file");
    assert_eq!(g.stat.as_deref(), Some("+6 \u{2212}3"));
    assert_eq!(g.rows.len(), 3);
    assert!(
        matches!(&it[5], Item::Tool(r) if r.verb == "Read"),
        "a read does not join the edits"
    );
}

#[test]
fn an_edit_request_card_previews_the_change_and_a_denied_edit_reads_rejected() {
    let mut m = model(chain());
    m.apply(Event::ControlRequest(request(
        "r1",
        1,
        4,
        "Edit",
        json!({"file_path": "a.rs", "old_string": "x", "new_string": (0..12).map(|i| i.to_string()).collect::<Vec<_>>().join("\n")}),
    )));
    let d = run(&m, &UiState::default());
    let Some(Item::Permission(card)) = items(&d, 1).last() else {
        panic!()
    };
    assert_eq!(card.command, "a.rs");
    assert_eq!(card.preview.len(), 8, "cut to a few rows");
    assert_eq!(card.preview_more, 5);
    assert_eq!(card.preview[0].kind, DiffKind::Removed);
    assert_eq!(card.preview[1].kind, DiffKind::Added);

    let mut nodes = chain();
    nodes[3].content.tools = vec![tool(
        "Edit",
        json!({"file_path": "a.rs", "old_string": "x", "new_string": "y"}),
        Some("User denied in Clerse"),
        true,
    )];
    // The text says nothing: only the daemon's typed outcome makes it "rejected".
    let d = run(&model(nodes.clone()), &UiState::default());
    assert!(matches!(&items(&d, 1)[4], Item::Tool(r)
        if r.stat.as_deref() != Some("rejected") && r.state == ToolState::Failed));
    for outcome in [PermissionOutcome::Denied, PermissionOutcome::TimedOut] {
        nodes[3].content.tools[0].permission = Some(ToolPermission {
            outcome,
            requested_at: 1,
            resolved_at: Some(2),
        });
        let d = run(&model(nodes.clone()), &UiState::default());
        assert!(matches!(&items(&d, 1)[4], Item::Tool(r)
            if r.stat.as_deref() == Some("rejected") && r.state == ToolState::Failed));
    }
}

#[test]
fn a_tool_row_shows_its_run_time_and_a_live_running_time() {
    let row = |tools: Vec<ToolCall>, status: NodeStatus, now: i64| {
        let mut nodes = chain();
        nodes[3].status = status;
        nodes[3].content.tools = tools;
        let d = run_at(&model(nodes), &UiState::default(), now);
        match items(&d, 1)[4].clone() {
            Item::Tool(r) => r,
            other => panic!("{other:?}"),
        }
    };
    let mut t = tool("Bash", json!({"command": "ls"}), None, false);
    t.started_at = Some(10_000);
    // Running: "running Ns" from the daemon's started_at, ticking with `now`.
    let r = row(vec![t.clone()], NodeStatus::Streaming, 22_300);
    assert_eq!(
        (r.state, r.time.as_deref()),
        (ToolState::Running, Some("running 12s"))
    );
    // Finished: its time is finished_at - started_at.
    t.result = Some("ok".into());
    t.finished_at = Some(11_250);
    let r = row(vec![t.clone()], NodeStatus::Streaming, 99_000);
    assert_eq!(
        (r.state, r.time.as_deref()),
        (ToolState::Done, Some("1.2s"))
    );
    // A tool that waited for approval is timed from the owner's answer, not from tool_use.
    t.permission = Some(ToolPermission {
        outcome: PermissionOutcome::Allowed,
        requested_at: 10_100,
        resolved_at: Some(10_750),
    });
    let r = row(vec![t.clone()], NodeStatus::Streaming, 99_000);
    assert_eq!(r.time.as_deref(), Some("0.5s"));
    // Still pending: no run time at all, and the row waits.
    let mut w = tool("Bash", json!({"command": "ls"}), None, false);
    w.started_at = Some(10_000);
    w.permission = Some(ToolPermission {
        outcome: PermissionOutcome::Pending,
        requested_at: 10_100,
        resolved_at: None,
    });
    let r = row(vec![w], NodeStatus::Streaming, 30_000);
    assert_eq!((r.state, r.time), (ToolState::Waiting, None));
    // A row from before the daemon recorded times shows none.
    let r = row(
        vec![tool("Bash", json!({"command": "ls"}), Some("ok"), false)],
        NodeStatus::Done,
        30_000,
    );
    assert_eq!(r.time, None);
}

#[test]
fn a_request_waits_the_tool_it_names_by_id_not_by_looks() {
    let mut nodes = chain();
    nodes[3].status = NodeStatus::Streaming;
    nodes[3].content.tools = vec![
        // Same name and input as the request's, but not the tool it is for.
        ToolCall {
            id: "other".into(),
            ..tool("Bash", json!({"command": "ls"}), None, false)
        },
        ToolCall {
            id: "mine".into(),
            ..tool("Bash", json!({"command": "ls"}), None, false)
        },
    ];
    let mut m = model(nodes);
    let mut req = request("r1", 1, 4, "Bash", json!({"command": "ls"}));
    req.tool_use_id = Some("mine".into());
    m.apply(Event::ControlRequest(req));
    let d = run(&m, &UiState::default());
    let states: Vec<_> = items(&d, 1)
        .iter()
        .filter_map(|i| match i {
            Item::Tool(r) => Some(r.state),
            _ => None,
        })
        .collect();
    assert_eq!(states, [ToolState::Running, ToolState::Waiting]);
}

#[test]
fn the_daemon_plan_is_a_card_where_the_thread_last_used_a_task_tool() {
    use clerse_protocol::{PlanTask, TaskStatus};
    let task = |id: &str, status| PlanTask {
        id: id.into(),
        subject: format!("step {id}"),
        description: String::new(),
        active_form: None,
        status,
    };
    let mut nodes = chain();
    nodes[1].content.tools = vec![tool(
        "TaskCreate",
        json!({"subject": "old"}),
        Some("ok"),
        false,
    )];
    nodes[3].content.tools = vec![
        tool("TaskUpdate", json!({"taskId": "1"}), Some("ok"), false),
        tool("Bash", json!({"command": "ls"}), Some("ok"), false),
        tool("TaskList", json!({}), Some("ok"), false),
    ];
    let mut m = model(nodes);
    // No plan from the daemon yet: Task tool lines still draw nothing.
    let d = run(&m, &UiState::default());
    assert!(!items(&d, 1).iter().any(|i| matches!(i, Item::Plan(_))));
    assert!(
        !items(&d, 1)
            .iter()
            .any(|i| matches!(i, Item::Tool(r) if r.verb.starts_with("Task")))
    );
    // Stored at reply 2; the tip (4) reads it as its nearest ancestor's.
    m.apply(Event::PlanUpdated {
        node_id: 2,
        tasks: vec![
            task("1", TaskStatus::Completed),
            task("2", TaskStatus::InProgress),
            task("3", TaskStatus::Pending),
        ],
    });
    let d = run(&m, &UiState::default());
    let its = items(&d, 1);
    let plans: Vec<_> = its
        .iter()
        .filter_map(|i| match i {
            Item::Plan(p) => Some(p),
            _ => None,
        })
        .collect();
    assert_eq!(plans.len(), 1, "one card per thread");
    let states: Vec<_> = plans[0].iter().map(|s| s.state).collect();
    assert_eq!(states, [PlanState::Done, PlanState::Doing, PlanState::Todo]);
    assert_eq!(plans[0][0].text, "step 1");
    // The card is the last item: it took reply 4's last Task line, after the Bash line.
    assert!(matches!(its.last(), Some(Item::Plan(_))), "{its:?}");
    assert!(matches!(&its[its.len() - 2], Item::Tool(r) if r.verb == "$" && r.target == "ls"));
}

#[test]
fn a_user_bubble_lists_what_was_attached() {
    let mut nodes = chain();
    nodes[0].content.attachments = vec![clerse_protocol::AttachmentRef {
        id: 1,
        kind: clerse_protocol::AttachmentKind::Image,
        name: "shot.png".into(),
        media_type: Some("image/png".into()),
        size: 8,
    }];
    let d = run(&model(nodes), &UiState::default());
    let Item::User { blocks: u, .. } = &items(&d, 1)[0] else {
        panic!()
    };
    assert_eq!(
        u.last(),
        Some(&Block::Paragraph(vec![Span::plain("Attached: shot.png")]))
    );
}

#[test]
fn a_pinned_file_is_a_read_only_file_window_after_the_attachments() {
    let m = model(chain());
    let dir = std::env::temp_dir().join(format!("clerse-pin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("notes.txt");
    std::fs::write(&path, "one\ntwo\n").unwrap();
    let ui = UiState {
        pinned_files: vec![
            PinnedFile::read(path.to_str().unwrap()),
            PinnedFile::read("/no/such/file"),
        ],
        ..Default::default()
    };
    let d = run(&m, &ui);
    let w = win(&d, pinned_win(0));
    assert_eq!((w.kind, w.title.as_str()), (WinKind::File, "notes.txt"));
    let Body::Terminal { lines, .. } = &w.body else {
        panic!()
    };
    assert_eq!(lines, &["one", "two"]);
    assert!(w.rect.w > 0. && w.rect.h > 0.);
    assert_ne!(w.rect, win(&d, pinned_win(1)).rect);
    let Body::Terminal { lines, .. } = &win(&d, pinned_win(1)).body else {
        panic!()
    };
    assert!(lines[0].starts_with("cannot read"));
    // No chat link: a pin belongs to no message.
    assert!(d.scene.links.iter().all(|l| l.to_win != pinned_win(0)));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_failed_edit_says_so_on_its_row_and_in_its_window_and_nothing_opens_by_itself() {
    let mut nodes = chain();
    nodes[3].content.tools = vec![tool(
        "Edit",
        json!({"file_path": "src/a.rs", "old_string": "a", "new_string": "b"}),
        Some("String to replace not found in file.\nmore"),
        true,
    )];
    let mut m = model(nodes);
    let d = run(&m, &UiState::default());
    assert!(
        d.scene.windows.iter().all(|w| w.kind != WinKind::Diff),
        "no attachment window opens on its own"
    );
    let Item::Tool(r) = &items(&d, 1)[4] else {
        panic!()
    };
    assert_eq!(
        r.stat.as_deref(),
        Some("did not apply \u{b7} String to replace not found in file.")
    );
    with_view(&mut m, &[(4, 0)]);
    let d = run(&m, &UiState::default());
    let Body::Unified { banner, .. } = &win(&d, view1()).body else {
        panic!()
    };
    assert_eq!(
        banner.as_deref(),
        Some("Edit did not apply: String to replace not found in file. Nothing changed.")
    );
}

#[test]
fn a_renamed_branch_shows_everywhere_and_a_root_chat_renames_through_the_daemon() {
    use clerse_ui::derive::TitleKey;
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5), u(7, None), a(8, 7)]);
    let m = model(nodes);
    let mut ui = UiState::default();
    ui.titles.insert(TitleKey::Branch(5), "Per tool".into());
    let d = run(&m, &ui);
    let w = win(&d, 5);
    assert_eq!(w.title, "Per tool");
    assert_eq!(
        w.branch.as_deref(),
        Some("per-tool"),
        "the composer tab follows"
    );
    // Rewritten for the titles backend: the root chats (1 and 7) are renamable too, but their
    // key names the chat's root node, because the title is the daemon's (`chat.update`).
    let mut keys: Vec<_> = d.title_key.keys().copied().collect();
    keys.sort();
    assert_eq!(keys, [1, 5, 7]);
    assert_eq!(d.title_key[&1], TitleKey::Chat(1));
    assert_eq!(d.title_key[&7], TitleKey::Chat(7));
    assert_eq!(d.title_key[&5], TitleKey::Branch(5));
}

#[test]
fn a_pinned_files_title_follows_its_path_not_its_position() {
    use clerse_ui::derive::TitleKey;
    let pin = |p: &str| PinnedFile {
        path: p.into(),
        lines: vec![],
    };
    let m = model(chain());
    let mut ui = UiState {
        pinned_files: vec![pin("/w/a.txt"), pin("/w/b.txt")],
        ..Default::default()
    };
    ui.titles
        .insert(TitleKey::File("/w/a.txt".into()), "Spec".into());
    let d = run(&m, &ui);
    assert_eq!(win(&d, pinned_win(0)).title, "Spec");
    assert_eq!(win(&d, pinned_win(1)).title, "b.txt");
    // a.txt unpinned: b.txt is index 0 now and keeps its own name.
    ui.pinned_files.remove(0);
    let d = run(&m, &ui);
    assert_eq!(win(&d, pinned_win(0)).title, "b.txt");
}

/// V1 + V16: Views come from the daemon. Each is its own card named by its item; a minimised
/// or closed one is not drawn at all.
#[test]
fn a_view_is_one_card_named_by_its_item_and_leaves_when_minimised_or_closed() {
    use clerse_protocol::ViewState;
    let mut nodes = chain();
    nodes[3].content.tools = vec![
        tool(
            "Edit",
            json!({"file_path": "a.rs", "old_string": "x", "new_string": "y"}),
            Some("ok"),
            false,
        ),
        tool("Bash", json!({"command": "ls"}), Some("ok"), false),
    ];
    let mut m = model(nodes);
    with_view(&mut m, &[(4, 0), (4, 1)]);
    let ui = UiState::default();
    let d = run(&m, &ui);
    let (edit, ls) = (win(&d, view1()), win(&d, clerse_ui::viewer::view_win(2)));
    assert_eq!((edit.kind, edit.title.as_str()), (WinKind::Diff, "a.rs"));
    assert_eq!((ls.kind, ls.title.as_str()), (WinKind::Terminal, "ls"));
    // Each card keeps its tool's line from its margin icon.
    for v in [1, 2] {
        let to = clerse_ui::viewer::view_win(v);
        assert_eq!(d.scene.links.iter().filter(|l| l.to_win == to).count(), 1);
    }
    let set = |m: &mut Model, state| {
        let mut v = m.views[0].clone();
        v.state = state;
        m.apply(Event::ViewUpdated { view: v });
    };
    for gone in [ViewState::Minimised, ViewState::Closed, ViewState::Hidden] {
        set(&mut m, gone);
        let d = run(&m, &ui);
        assert!(d.scene.windows.iter().all(|w| w.id != view1()), "{gone:?}");
        assert!(
            d.scene
                .windows
                .iter()
                .any(|w| w.id == clerse_ui::viewer::view_win(2)),
            "its neighbour stays"
        );
    }
}

/// The added lines of a diff card.
fn rows_of(body: &Body) -> Vec<&str> {
    let Body::Unified { rows, .. } = body else {
        panic!("{body:?}")
    };
    (rows.iter())
        .filter(|l| l.kind == DiffKind::Added)
        .map(|l| l.text.as_str())
        .collect()
}

/// V1: two edits of one file are one View whose item is the newer edit: the daemon answers the
/// second `view.create` with the same View, and its event replaces the card's diff.
#[test]
fn a_newer_edit_of_a_file_replaces_the_diff_in_its_one_card() {
    let mut nodes = chain();
    let edit = |new: &str| {
        tool(
            "Edit",
            json!({"file_path": "a.rs", "old_string": "x", "new_string": new}),
            Some("ok"),
            false,
        )
    };
    nodes[3].content.tools = vec![edit("first")];
    let mut m = model(nodes);
    with_view(&mut m, &[(4, 0)]);
    let before = run(&m, &UiState::default());
    assert_eq!(rows_of(&win(&before, view1()).body), ["first"]);
    let mut second = edit("second");
    second.id = "t-second".into();
    m.nodes[3].content.tools.push(second);
    let mut v = m.views[0].clone();
    v.item = clerse_ui::viewer::item_for_tool(&m.nodes[3], 1).unwrap();
    m.apply(Event::ViewUpdated { view: v });
    let d = run(&m, &UiState::default());
    let cards = d
        .scene
        .windows
        .iter()
        .filter(|w| w.kind == WinKind::Diff)
        .count();
    assert_eq!(cards, 1, "one card");
    assert_eq!(rows_of(&win(&d, view1()).body), ["second"]);
}

/// 1 -> 2 -> 3 -> 4 (failed). Retry of 3 is 5 -> 6; a retry of that retry (of 5) is 7 -> 8.
fn retried() -> Vec<Node> {
    let mut nodes = chain();
    nodes[3].status = NodeStatus::Error;
    for (id, of) in [(5, 3), (7, 5)] {
        let mut n = u(id, Some(2));
        n.content.resend_of = Some(of);
        nodes.push(n);
        nodes.push(a(id + 1, id));
    }
    nodes
}

/// The nodes window `win` draws.
fn drawn(d: &Derived, win: WinId) -> Vec<NodeId> {
    let mut v: Vec<_> = (d.node_of_item.iter())
        .filter(|(k, _)| k.0 == win)
        .map(|(_, v)| *v)
        .collect();
    v.sort();
    v.dedup();
    v
}

/// The `‹ n/N ›` pill on window `win`'s user message showing `node`.
fn pill(d: &Derived, win: WinId, node: NodeId) -> Option<clerse_theme::components::Attempts> {
    let (_, i) = *d
        .node_of_item
        .iter()
        .find(|(k, v)| k.0 == win && **v == node)
        .unwrap()
        .0;
    match &items(d, win)[i] {
        Item::User { attempts, .. } => *attempts,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_attempts_of_a_message_are_one_message_showing_the_newest() {
    let d = run(&model(retried()), &UiState::default());
    // No extra branch window for the older attempts (ADR 0016 supersedes ADR 0005's branches).
    assert_eq!(threads(&d), [1]);
    // The newest attempt continues the chain; the others are not drawn.
    assert_eq!(drawn(&d, 1), [1, 2, 7, 8]);
    let p = pill(&d, 1, 7).unwrap();
    assert_eq!((p.index, p.count, p.ran_tools), (2, 3, false));
    assert!(!p.can_next() && p.can_prev());
    // A message with one attempt has no pill.
    assert_eq!(pill(&d, 1, 1), None);
}

#[test]
fn a_flipped_message_shows_that_attempts_chain_and_marks_only_its_tools() {
    use clerse_ui::derive::AttemptPick;
    let mut nodes = retried();
    nodes[5]
        .content
        .tools
        .push(tool("Bash", json!({}), None, false)); // reply 6, of attempt 5
    let m = model(nodes);
    let mut ui = UiState::default();
    ui.attempt_pick.insert(
        3,
        AttemptPick {
            shown: 5,
            newest: 7,
        },
    );
    let d = run(&m, &ui);
    assert_eq!(drawn(&d, 1), [1, 2, 5, 6]);
    let p = pill(&d, 1, 5).unwrap();
    assert_eq!((p.index, p.count, p.ran_tools), (1, 3, true));
    // The first attempt: its failed reply is drawn, and it ran no tools.
    ui.attempt_pick.insert(
        3,
        AttemptPick {
            shown: 3,
            newest: 7,
        },
    );
    let d = run(&m, &ui);
    assert_eq!(drawn(&d, 1), [1, 2, 3, 4]);
    assert!(matches!(items(&d, 1).last(), Some(Item::Failed(_))));
    let p = pill(&d, 1, 3).unwrap();
    assert_eq!((p.index, p.ran_tools, p.can_prev()), (0, false, false));
    // A pick older than the newest attempt (a retry since) gives way to the newest.
    ui.attempt_pick.insert(
        3,
        AttemptPick {
            shown: 3,
            newest: 5,
        },
    );
    assert_eq!(drawn(&run(&m, &ui), 1), [1, 2, 7, 8]);
    // Still no window for an attempt, whichever is shown.
    assert_eq!(threads(&d), [1]);
}

#[test]
fn deliberate_forks_stay_windows_and_one_in_a_hidden_attempt_leaves_from_the_message() {
    // Branch 9 was made from reply 4 (attempt 3, hidden now); branch 11 from reply 8 (shown).
    let mut nodes = retried();
    nodes.extend([u(9, Some(4)), a(10, 9), u(11, Some(8)), a(12, 11)]);
    let ui = UiState {
        fork_heads: [9, 11].into(),
        ..Default::default()
    };
    let d = run(&model(nodes), &ui);
    assert_eq!(threads(&d), [1, 9, 11]);
    assert_eq!(drawn(&d, 9), [9, 10]);
    let from = |to: WinId| {
        let l = d.scene.links.iter().find(|l| l.to_win == to).unwrap();
        (l.from_win, d.node_of_item[&(l.from_win, l.from_item)])
    };
    // Branch 9's line leaves from the message its attempt shares (shown as 7).
    assert_eq!(from(9), (1, 7));
    assert_eq!(from(11), (1, 8));
    // Selecting a node of the hidden attempt still finds its window.
    assert_eq!(d.win_of_node[&4], 1);
}

#[test]
fn a_retried_branch_inside_a_hidden_attempt_stays_its_own_window() {
    // R-A7: branch 9 was made from reply 4 (attempt 3, hidden behind 7); its first message was
    // retried as 11. Branch 9's older attempt and its reply belong to branch 9, not the chat.
    let mut nodes = retried();
    let mut retry = u(11, Some(4));
    retry.content.resend_of = Some(9);
    nodes.extend([u(9, Some(4)), a(10, 9), retry, a(12, 11)]);
    let ui = UiState {
        fork_heads: [9].into(),
        ..Default::default()
    };
    let d = run(&model(nodes), &ui);
    assert_eq!(threads(&d), [1, 9]);
    assert_eq!(drawn(&d, 9), [11, 12]);
    for hidden in [9, 10] {
        assert_eq!(d.win_of_node[&hidden], 9, "node {hidden}");
    }
}

#[test]
fn views_made_inside_a_hidden_attempt_leave_from_the_message_it_shares() {
    // R-A7 minor (ADR 0016): Views made at reply 4 (attempt 3, hidden behind 7). Linked one
    // (view 1, feeding chat 1) and a note (view 2): both lines leave from message 7, the
    // shown attempt of the message, not from the window's last item or nowhere.
    let mut m = model(retried());
    let note = |id, linked_id| clerse_protocol::View {
        id,
        project_id: 1,
        node_id: Some(4),
        linked_id,
        state: clerse_protocol::ViewState::Open,
        item: clerse_protocol::ViewItem {
            kind: clerse_protocol::ViewKind::Note,
            title: "note".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: Some("n".into()),
            media_type: None,
            data: None,
        },
        place: None,
        created_at: 0,
        updated_at: 0,
    };
    for view in [note(1, Some(1)), note(2, None)] {
        m.apply(Event::ViewUpdated { view });
    }
    let d = run(&m, &UiState::default());
    let from = |to: WinId| {
        let l = d.scene.links.iter().find(|l| l.to_win == to).unwrap();
        (
            l.kind,
            l.from_win,
            d.node_of_item[&(l.from_win, l.from_item)],
        )
    };
    assert_eq!(from(view1()), (LinkKind::ViewLinked, 1, 7));
    let view2 = clerse_ui::viewer::view_win(2);
    assert_eq!(from(view2), (LinkKind::Attachment, 1, 7));
}

#[test]
fn retrying_a_branchs_first_message_stays_in_that_branch() {
    // Branch 5 (from reply 2) and a retry of its first message, 7.
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let mut retry = u(7, Some(2));
    retry.content.resend_of = Some(5);
    nodes.extend([retry, a(8, 7)]);
    let ui = UiState {
        fork_heads: [5].into(),
        ..Default::default()
    };
    let d = run(&model(nodes), &ui);
    assert_eq!(threads(&d), [1, 5]);
    assert_eq!(drawn(&d, 1), [1, 2, 3, 4]);
    assert_eq!(drawn(&d, 5), [7, 8]);
    assert_eq!(pill(&d, 5, 7).map(|p| (p.index, p.count)), Some((1, 2)));
}

#[test]
fn a_retried_first_message_keeps_its_chat_window_and_title() {
    let mut nodes = vec![u(1, None), a(2, 1)];
    nodes[0].content.title = Some("Stored title".into());
    let mut retry = u(3, None);
    retry.content.resend_of = Some(1);
    nodes.extend([retry, a(4, 3)]);
    let d = run(&model(nodes), &UiState::default());
    assert_eq!(threads(&d), [1]);
    assert_eq!(drawn(&d, 1), [3, 4]);
    assert_eq!(win(&d, 1).title, "Stored title");
    assert_eq!(pill(&d, 1, 3).map(|p| p.label()), Some("2/2".into()));
}

/// The daemon's answer naming window `head`'s mode.
fn mode_of(m: &mut Model, head: NodeId, mode: clerse_protocol::PermissionMode) {
    m.apply(Event::ChatModeUpdated {
        node_id: head,
        mode,
    });
}

#[test]
fn the_mode_pill_is_the_shown_attempts_daemon_window() {
    use clerse_protocol::PermissionMode as P;
    use clerse_ui::derive::AttemptPick;
    // `retried()`: message 3 has attempts 3, 5 and 7; the chat (window 1) was set to Bypass.
    let mut m = model(retried());
    mode_of(&mut m, 1, P::Bypass);
    // Each retry is a window of its own in the daemon, in Ask until set (ADR 0013).
    let mut ui = UiState::default();
    let d = run(&m, &ui);
    assert_eq!(d.daemon_window.get(&1).map(|w| w.head), Some(7));
    assert_eq!(win(&d, 1).mode, Some(P::Ask));
    mode_of(&mut m, 7, P::Plan);
    assert_eq!(win(&run(&m, &ui), 1).mode, Some(P::Plan));
    // Flipped to the first attempt: the chat's own window again.
    ui.attempt_pick.insert(
        3,
        AttemptPick {
            shown: 3,
            newest: 7,
        },
    );
    let d = run(&m, &ui);
    assert_eq!(d.daemon_window.get(&1).map(|w| w.head), Some(1));
    assert_eq!(win(&d, 1).mode, Some(P::Bypass));
}

#[test]
fn a_retried_first_message_keeps_the_chats_window_but_shows_the_retrys_mode() {
    use clerse_protocol::PermissionMode as P;
    let mut nodes = vec![u(1, None), a(2, 1)];
    let mut retry = u(3, None);
    retry.content.resend_of = Some(1);
    nodes.extend([retry, a(4, 3)]);
    let mut m = model(nodes);
    mode_of(&mut m, 1, P::Auto);
    let d = run(&m, &UiState::default());
    assert_eq!(threads(&d), [1]);
    assert_eq!(d.daemon_window.get(&1).map(|w| w.head), Some(3));
    assert_eq!(win(&d, 1).mode, Some(P::Ask));
}

#[test]
fn a_clear_of_the_shown_attempt_divides_only_its_chain() {
    use clerse_ui::derive::AttemptPick;
    let fresh = |d: &Derived| items(d, 1).last() == Some(&Item::Cleared { fresh: true });
    // 1 -> 2 -> 3 -> 4, and 5 -> 6 a retry of 3 (shown).
    let mut nodes = chain();
    let mut retry = u(5, Some(2));
    retry.content.resend_of = Some(3);
    nodes.extend([retry, a(6, 5)]);
    let cleared = |head: NodeId| {
        let mut m = model(nodes.clone());
        m.apply(Event::ChatCleared {
            node_id: head,
            session_epoch: 1,
        });
        m
    };
    let first = UiState {
        attempt_pick: [(
            3,
            AttemptPick {
                shown: 3,
                newest: 5,
            },
        )]
        .into(),
        ..Default::default()
    };
    // The retry's window cleared: the chain on screen ends in the divider, the first attempt's
    // does not.
    let m = cleared(5);
    assert!(fresh(&run(&m, &UiState::default())));
    assert!(!fresh(&run(&m, &first)));
    // The chat's own window (1 -> 2 -> 3 -> 4) cleared: the retry's next message still resumes.
    let m = cleared(1);
    assert!(!fresh(&run(&m, &UiState::default())));
    assert!(fresh(&run(&m, &first)));
}

#[test]
fn the_context_meter_and_panel_follow_the_daemons_snapshot() {
    use clerse_protocol::{ContextCategory, ContextKind, ContextUsage};
    let cat = |name: &str, tokens, kind| ContextCategory {
        id: None,
        name: name.into(),
        tokens,
        kind,
        items: vec![],
    };
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let mut m = model(nodes);
    m.selected = Some(5);
    // Header-only first: the old meter from the last `result`, and a line saying so.
    let ui = UiState {
        context_tokens: [(5, 11_800)].into(),
        ..Default::default()
    };
    let rows = |d: &clerse_ui::derive::Derived| match &win(d, 5).body {
        Body::Thread {
            composer: Composer::Full { context_rows, .. },
            ..
        } => context_rows.clone(),
        other => panic!("{other:?}"),
    };
    let d = run(&m, &ui);
    assert_eq!(
        rows(&d),
        [
            ("Context".to_string(), "11.8k".to_string()),
            ("Breakdown".into(), "not available".into())
        ]
    );
    // With the daemon's snapshot of reply 6: exact total over the model's own window.
    m.context.insert(
        6,
        ContextUsage {
            node_id: 6,
            captured_at: 0,
            model: "m".into(),
            total_tokens: 42_263,
            max_tokens: 1_000_000,
            auto_compact_threshold: None,
            categories: vec![
                cat("Free space", 900_000, ContextKind::Free),
                cat("Skills", 4_100, ContextKind::Used),
                cat("Messages", 21_363, ContextKind::Used),
                cat("Reserved", 50_000, ContextKind::Buffer),
            ],
        },
    );
    let d = run(&m, &ui);
    let Body::Thread {
        composer:
            Composer::Full {
                context_tokens,
                context_fill,
                ..
            },
        ..
    } = &win(&d, 5).body
    else {
        panic!()
    };
    assert_eq!(context_tokens, "42.3k");
    assert!((context_fill - 0.042).abs() < 1e-3, "{context_fill}");
    let names: Vec<_> = rows(&d).into_iter().map(|r| r.0).collect();
    assert_eq!(
        names,
        [
            "Context",
            "As of the last finished turn",
            "Messages",
            "Skills",
            "Reserved",
            "Free space"
        ]
    );
    assert_eq!(rows(&d)[0].1, "42.3k of 1M · 4%");
}

#[test]
fn hidden_frames_are_not_drawn_and_showing_them_again_changes_nothing() {
    let m = model(chain());
    let shown = run(&m, &UiState::default());
    assert!(!shown.scene.sections_hidden);
    assert!(!shown.scene.drawn_sections().is_empty());
    let hidden = run(
        &m,
        &UiState {
            sections_hidden: true,
            ..Default::default()
        },
    );
    assert!(hidden.scene.sections_hidden);
    assert!(
        hidden.scene.drawn_sections().is_empty(),
        "no frame to draw, so none to hit"
    );
    // The flag is the only difference: windows, lines and the frames' data are the same.
    let mut flipped = hidden.scene.clone();
    flipped.sections_hidden = false;
    assert_eq!(flipped, shown.scene);
    // Hiding and showing again derives the first scene.
    assert_eq!(run(&m, &UiState::default()).scene, shown.scene);
}

#[test]
fn a_chat_dragged_while_its_frame_is_hidden_has_a_fitting_frame_when_shown() {
    use clerse_ui::canvas::layout::{MAIN, row_fill};
    let m = model(chain());
    let mut ui = UiState {
        sections_hidden: true,
        ..Default::default()
    };
    let before = run(&m, &ui);
    let moved: Vec<WinId> = before
        .scene
        .windows
        .iter()
        .filter(|w| w.section == Some(MAIN))
        .map(|w| w.id)
        .collect();
    for &id in &moved {
        let r = win(&before, id).rect;
        ui.win_pos.insert(id, (r.x + 200., r.y - 60.));
    }
    ui.sections_hidden = false;
    let d = run(&m, &ui);
    let fit = row_fill(
        d.scene
            .windows
            .iter()
            .filter(|w| w.section == Some(MAIN))
            .map(|w| w.rect),
    );
    let frame = d.scene.drawn_sections().iter().find(|s| s.id == MAIN);
    assert_eq!(frame.map(|s| s.rect), fit);
}

/// `chain()` with the second turn (nodes 3 and 4) created in epoch `e`.
fn cleared_chain(e: u32) -> Vec<Node> {
    let mut nodes = chain();
    nodes[2].content.session_epoch = e;
    nodes[3].content.session_epoch = e;
    nodes
}

#[test]
fn a_clear_between_two_messages_is_one_divider_between_them() {
    let d = run(&model(cleared_chain(1)), &UiState::default());
    let it = items(&d, 1);
    assert_eq!(it.len(), 5);
    assert_eq!(it[2], Item::Cleared { fresh: false });
    assert!(matches!(&it[1], Item::Assistant { .. }));
    assert!(matches!(&it[3], Item::User { .. }));
    // The divider is not a message (R-B4): selecting the message after it puts the cursor on
    // that message's bubble, not on the hairline above it.
    assert_eq!(d.node_of_item.get(&(1, 2)), None);
    let mut m = model(cleared_chain(1));
    m.selected = Some(3);
    let d = run(&m, &UiState::default());
    assert_eq!(d.cursor, Some((1, 3)));
}

#[test]
fn several_clears_are_several_dividers() {
    let mut nodes = vec![
        u(1, None),
        a(2, 1),
        u(3, Some(2)),
        a(4, 3),
        u(5, Some(4)),
        a(6, 5),
    ];
    for (i, epoch) in [(2, 1), (3, 1), (4, 2), (5, 2)] {
        nodes[i].content.session_epoch = epoch;
    }
    let d = run(&model(nodes), &UiState::default());
    let dividers: Vec<usize> = (items(&d, 1).iter().enumerate())
        .filter(|(_, it)| matches!(it, Item::Cleared { .. }))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(dividers, [2, 5]);
}

#[test]
fn a_cleared_window_with_nothing_sent_ends_in_the_fresh_session_divider() {
    // Straight from `node.list` (a reconnect or a daemon restart): the head carries the epoch.
    let mut nodes = chain();
    nodes[0].content.window_session_epoch = Some(1);
    let d = run(&model(nodes), &UiState::default());
    assert_eq!(items(&d, 1).last(), Some(&Item::Cleared { fresh: true }));
    assert_eq!(items(&d, 1).len(), 5);
}

#[test]
fn the_chat_cleared_event_adds_the_trailing_divider_and_a_later_message_settles_it() {
    let mut m = model(chain());
    m.apply(Event::ChatCleared {
        node_id: 1,
        session_epoch: 1,
    });
    let d = run(&m, &UiState::default());
    assert_eq!(items(&d, 1).last(), Some(&Item::Cleared { fresh: true }));
    // The next message is created in epoch 1: the divider moves above it and loses its tail.
    let mut sent = cleared_chain(1);
    sent[0].content.window_session_epoch = Some(1);
    let d = run(&model(sent), &UiState::default());
    let it = items(&d, 1);
    assert_eq!(it[2], Item::Cleared { fresh: false });
    assert!(!it.iter().skip(3).any(|i| matches!(i, Item::Cleared { .. })));
}

#[test]
fn a_branch_made_after_a_clear_has_no_divider_of_its_own_start() {
    // Branch window 5 forks from node 2 and was created in epoch 1: nothing to divide.
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    nodes[4].content.session_epoch = 1;
    nodes[5].content.session_epoch = 1;
    let d = run(&model(nodes), &UiState::default());
    assert!(
        !items(&d, 5)
            .iter()
            .any(|i| matches!(i, Item::Cleared { .. }))
    );
}

#[test]
fn a_chats_subagent_strip_is_part_of_its_box_for_the_frame_and_for_pushes() {
    use clerse_protocol::{Subagent, SubagentStatus};
    use clerse_ui::canvas::{layout::MAIN, relax::sections_from_windows};
    let mut m = model(chain());
    let before = run(&m, &UiState::default());
    let frame = |d: &Derived| d.scene.sections.iter().find(|s| s.id >= MAIN).unwrap().rect;
    let boxes = |d: &Derived| {
        sections_from_windows(&d.scene.windows, &[])[0]
            .rects
            .clone()
    };
    assert!(win(&before, 1).agents.is_none());

    m.apply(Event::SubagentUpdated {
        chat_root: 1,
        node_id: Some(2),
        agent: Subagent {
            tool_use_id: "t".into(),
            task_id: None,
            node_id: Some(2),
            description: "scan".into(),
            subagent_type: None,
            model: None,
            status: SubagentStatus::Running,
            tool_call_count: 0,
            recent_tools: vec![],
            steps: vec![],
            started_at: NOW,
            ended_at: None,
        },
    });
    let after = run(&m, &UiState::default());
    assert!(win(&after, 1).agents.is_some());
    let up = clerse_ui::chat::agents::STRIP_H;
    assert_eq!(up, 26.);
    assert_eq!(
        win(&after, 1).rect,
        win(&before, 1).rect,
        "the window stays"
    );
    let (f0, f1) = (frame(&before), frame(&after));
    assert_eq!(
        (f1.y, f1.h),
        (f0.y - up, f0.h + up),
        "the frame reaches up to the strip"
    );
    assert_eq!((f1.x, f1.w), (f0.x, f0.w));
    let (b0, b1) = (boxes(&before)[0], boxes(&after)[0]);
    assert_eq!(
        (b1.y, b1.h),
        (b0.y - up, b0.h + up),
        "so does what a push collides with"
    );
}

/// V21: a diff card knows if its edit writes a whole new file, how many changes it holds, and
/// says why a refused edit changed nothing.
#[test]
fn a_diff_card_carries_its_new_file_flag_hunk_count_and_banner() {
    let mut nodes = chain();
    nodes[3].content.tools = vec![
        tool(
            "Write",
            json!({"file_path": "n.rs", "content": "a\nb"}),
            Some("ok"),
            false,
        ),
        tool(
            "MultiEdit",
            json!({"file_path": "m.rs", "edits": [
                {"old_string": "a", "new_string": "b"},
                {"old_string": "c", "new_string": "d"},
            ]}),
            Some("ok"),
            false,
        ),
        {
            let mut t = tool(
                "Edit",
                json!({"file_path": "r.rs", "old_string": "x", "new_string": "y"}),
                Some("denied"),
                true,
            );
            t.id = "t-rejected".into();
            t.permission = Some(clerse_protocol::ToolPermission {
                outcome: clerse_protocol::PermissionOutcome::Denied,
                requested_at: 0,
                resolved_at: Some(1),
            });
            t
        },
    ];
    let mut m = model(nodes);
    with_view(&mut m, &[(4, 0), (4, 1), (4, 2)]);
    let d = run(&m, &UiState::default());
    let facts = |id| {
        let Body::Unified {
            new_file,
            hunks,
            banner,
            ..
        } = &win(&d, id).body
        else {
            panic!()
        };
        (*new_file, *hunks, banner.clone())
    };
    assert_eq!(facts(clerse_ui::viewer::view_win(1)), (true, 1, None));
    assert_eq!(facts(clerse_ui::viewer::view_win(2)), (false, 2, None));
    assert_eq!(
        facts(clerse_ui::viewer::view_win(3)),
        (
            false,
            1,
            Some("You rejected this edit. Nothing changed.".to_string())
        )
    );
}

/// V17: a Read's result is Claude's numbered listing; the card takes the numbers off and draws its
/// own gutter, starting at the first line's number.
#[test]
fn a_read_card_is_its_files_lines_from_the_first_number() {
    let mut nodes = chain();
    nodes[3].content.tools = vec![tool(
        "Read",
        json!({"file_path": "src/lib.rs"}),
        Some("    10\tfn a() {}\n    11\t\n    12\t}"),
        false,
    )];
    let mut m = model(nodes);
    with_view(&mut m, &[(4, 0)]);
    let d = run(&m, &UiState::default());
    let Body::Code {
        lines, lang, first, ..
    } = &win(&d, clerse_ui::viewer::view_win(1)).body
    else {
        panic!()
    };
    assert_eq!(
        (*first, lines.as_slice(), *lang),
        (
            10,
            &["fn a() {}".to_string(), String::new(), "}".to_string()][..],
            clerse_ui::canvas::scene::CodeLang::Rust
        )
    );
}
