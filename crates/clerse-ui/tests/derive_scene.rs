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
    // One section per chat row, labelled with the chat's title.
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
            agent: "Claude".into(),
            text: "Why the tape replay drops lines".into(),
            describes: true,
            by_agent: true,
            rewriting: false,
        })
    );
    assert_eq!(items(&d, 1).len(), 4);
    assert_eq!(d.node_of_item[&(1, 0)], 1);
    assert_eq!(
        win(&d, 5).about,
        Some(About {
            agent: "Claude".into(),
            text: "Working on: prompt 5".into(),
            describes: true,
            by_agent: false,
            rewriting: false,
        })
    );
    assert_eq!(win(&d, 5).title, "Branch");
    assert!(matches!(
        d.title_key[&5],
        clerse_ui::derive::TitleKey::Branch(5)
    ));
    // Without stored text the title comes from the first message; the row invites one.
    let d = run(&model(chain()), &UiState::default());
    assert_eq!(win(&d, 1).title, "prompt 1");
    assert_eq!(items(&d, 1).len(), 4);
    assert_eq!(
        win(&d, 1).about,
        Some(About {
            agent: "Claude".into(),
            describes: true,
            ..Default::default()
        })
    );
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
    ui.keep_homes(&run(&m, &ui));
    ui.new_chat_size = Some((500., 400.));
    assert_eq!(size(&run(&m, &ui), 5), (700., 600.));
}

#[test]
fn fork_at_a_leaf_then_continue_on_the_parent() {
    // `b` on leaf 4 made draft 5; then Continue on 4 added user 6.
    let mut nodes = chain();
    let mut draft = node(5, Some(4), Role::User, "");
    draft.status = NodeStatus::Draft;
    draft.content.branch_head = true;
    nodes.push(draft);
    let mut m = model(nodes);
    let ui = UiState::default();
    let d = run(&m, &ui);
    assert_eq!(threads(&d), [1, 5]);
    assert!(items(&d, 5).is_empty());
    // A new, empty branch is named "branch" (its slug), not "New chat" like a new chat.
    assert_eq!(win(&d, 5).title, "Branch");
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

/// C23, C24: a branch is a tile of its chat's section, beside the chat (a gap apart), as tall as
/// the chat and as wide.
#[test]
fn a_branch_tiles_beside_its_chat_in_its_section() {
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let d = run(&model(nodes), &UiState::default());
    let (c, b) = (win(&d, 1).rect, win(&d, 5).rect);
    assert_eq!(
        (b.x, b.y, b.w, b.h),
        (c.x + c.w + section::GAP as f32, c.y, c.w, c.h)
    );
    assert_eq!(win(&d, 5).section, win(&d, 1).section);
}

/// C23, C33: a branch of a branch and a sibling are tiles of the same chat's section, side by side
/// at the chat's top, none over another; a stored section moves every tile with it.
#[test]
fn every_branch_of_a_chat_tiles_in_its_section_and_a_stored_section_moves_them_all() {
    // 5 forks reply 2, 7 forks reply 6 (a branch of 5), 8 forks reply 4 (5's sibling).
    let mut nodes = chain();
    nodes.extend([
        b(5, Some(2)),
        a(6, 5),
        b(7, Some(6)),
        a(9, 7),
        b(8, Some(4)),
    ]);
    let mut m = model(nodes);
    let ui = UiState::default();
    let before = run(&m, &ui);
    assert_eq!(threads(&before), [1, 5, 7, 8]);
    let r = |d: &Derived, id| win(d, id).rect;
    let chat = r(&before, 1);
    for id in [5, 7, 8] {
        let b = r(&before, id);
        assert_eq!(win(&before, id).section, win(&before, 1).section, "{id}");
        assert_eq!(b.y, chat.y, "{id} at the chat's top");
        assert!(b.x >= chat.x + chat.w, "{id} right of the chat");
    }
    let mut xs: Vec<f32> = [5, 7, 8].iter().map(|&id| r(&before, id).x).collect();
    xs.sort_by(f32::total_cmp);
    for p in xs.windows(2) {
        assert!(p[1] - p[0] >= r(&before, 5).w, "side by side: {xs:?}");
    }
    // The section stored elsewhere: every tile moves by the same delta.
    let home = section::Home::new((chat.w, chat.h), false);
    m.layout = Some(clerse_protocol::CanvasLayout {
        sections: vec![home.layout(1, (40., 50.))],
        ..Default::default()
    });
    let d = run(&m, &ui);
    let (dx, dy) = (r(&d, 1).x - chat.x, r(&d, 1).y - chat.y);
    assert_eq!(
        (r(&d, 1).x, r(&d, 1).y),
        (40. + section::PAD as f32, 50. + section::HEAD as f32)
    );
    for id in [5, 7, 8] {
        let (a, b) = (r(&before, id), r(&d, id));
        assert_eq!(
            (b.x - a.x, b.y - a.y),
            (dx, dy),
            "{id} moves with the section"
        );
    }
}

/// R-A6, C28: a section stored with another chat width (its edge or gutter dragged) draws the
/// chat at that width and its branch tile right after it, a gap apart, at the chat's height.
#[test]
fn branch_tiles_follow_a_stored_chat_width() {
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let mut m = model(nodes);
    let d = run(&m, &UiState::default());
    let chat = win(&d, 1).rect;
    let home = section::Home::new((chat.w, chat.h), false);
    for chat_w in [1200., 500.] {
        let base = home.layout(1, (40., 50.));
        m.layout = Some(clerse_protocol::CanvasLayout {
            sections: vec![clerse_protocol::SectionLayout {
                w: chat_w + 2. * section::PAD,
                chat_w,
                widths: vec![clerse_protocol::TileWidth {
                    tile: clerse_protocol::SectionTile::Chat,
                    w: chat_w,
                }],
                ..base
            }],
            ..Default::default()
        });
        let d = run(&m, &UiState::default());
        let (c, b) = (win(&d, 1).rect, win(&d, 5).rect);
        assert_eq!(c.w, chat_w as f32);
        assert_eq!(
            (b.x, b.y, b.h),
            (c.x + c.w + section::GAP as f32, c.y, c.h),
            "the branch after a {chat_w} wide chat"
        );
    }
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
            lines: ["$ cargo test", "boom"].map(String::from).into(),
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

    // A finished group draws no rows under its line (its click opens a panel); a row's time is
    // the daemon's (finished_at - started_at).
    let ui = UiState::default();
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
    assert!(!g.open);
    assert_eq!(
        g.rows[0].time.as_deref(),
        Some("1.2s"),
        "a row keeps its own time"
    );
    assert_eq!(g.rows[1].time, None, "the group itself has none");
}

#[test]
fn minimised_tools_become_wrenches_after_their_sentence_and_running_ones_stay() {
    // UX page `setMin`: a finished tool line folds into a wrench after the sentence before it;
    // a run of reads is one line, so one wrench.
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
    assert_eq!(it.len(), 4, "no line of their own: the reply carries them");
    let wrenches: Vec<String> = it[3].minimised().iter().map(said).collect();
    assert_eq!(
        wrenches,
        ["[Read 2 files]", "[$]"],
        "two reads and a failed command"
    );
    assert_eq!(d.node_of_item[&(1, 3)], 4);

    // A tool still running stays a line; a finished one after it has no sentence before it,
    // so it starts a line of wrenches of its own (`.tmin-bare`).
    let mut nodes = chain();
    nodes[3].status = NodeStatus::Streaming;
    nodes[3].content.tools = vec![
        tool("Bash", json!({"command": "ls"}), Some("z"), false),
        tool("Bash", json!({"command": "sleep 9"}), None, false),
    ];
    let d = run(&model(nodes.clone()), &ui);
    let it = items(&d, 1);
    assert_eq!(it[3].minimised().len(), 1, "ls: after the reply's words");
    assert!(matches!(&it[4], Item::Tool(r) if r.state == ToolState::Running));
    assert_eq!(it.len(), 5);
    nodes[3].content.tools.swap(0, 1);
    let d = run(&model(nodes), &ui);
    let it = items(&d, 1);
    assert!(it[3].minimised().is_empty());
    assert!(matches!(&it[4], Item::Tool(r) if r.state == ToolState::Running));
    assert!(matches!(&it[5], Item::ToolsFolded(v) if v.len() == 1));
    assert_eq!(d.node_of_item[&(1, 5)], 4);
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
        files: vec![],
        details: vec![],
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
    assert_eq!(card.title, "Claude wants to run");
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
            ("y", "allow once"),
            ("a", "always allow Bash"),
            ("n", "deny"),
            ("d", "defer"),
            ("r", "deny and tell Claude why"),
        ]
    );
    assert_eq!(d.request_of_item[&(5, it.len() - 1)], "r1");
    // The card offers no more than the request takes.
    for (allow, keys) in [
        (clerse_protocol::Allow::Once, "yndr"),
        (clerse_protocol::Allow::No, "ndr"),
    ] {
        m.permissions[0].allow = allow;
        let d = run(&m, &UiState::default());
        let Some(Item::Permission(card)) = items(&d, 5).last() else {
            panic!("no card")
        };
        let got: String = card.options.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(got, keys);
    }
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
        [("1", "A", false), ("2", "B", true), ("n", "decline", false)]
    );
}

/// All of it shows, with why; there is nothing to pick.
#[test]
fn a_question_that_takes_no_answer_can_only_be_declined() {
    let questions = json!({"questions": [
        {"question": "Password\u{202e}?", "options": [{"label": "A"}]},
        {"question": "And\nthe user?", "options": [{"label": "B"}]},
    ]});
    let mut ask = request("q1", 1, 4, "AskUserQuestion", questions);
    ask.allow = clerse_protocol::Allow::No;
    ask.driver = clerse_protocol::Driver::Codex;
    ask.details = vec!["asks for a secret".into()];
    let mut m = model(chain());
    m.apply(Event::ControlRequest(ask));
    let d = run(&m, &UiState::default());
    let Some(Item::Permission(card)) = items(&d, 1).last() else {
        panic!()
    };
    assert_eq!(card.title, "Codex asks");
    assert_eq!(card.command, "Password\u{fffd}?\nAnd\nthe user?");
    assert!(card.whole);
    assert_eq!(card.details, ["asks for a secret"]);
    let keys: Vec<_> = card.options.iter().map(|o| o.key.as_str()).collect();
    assert_eq!(keys, ["n"]);
}

#[test]
fn streaming_marks_the_last_reply_and_writes_writing() {
    let mut m = model(chain());
    m.apply(Event::AssistantDelta {
        node_id: 4,
        text: " more".into(),
        offset: None,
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
    for name in ["Edit", "Write", "MultiEdit", "NotebookEdit"] {
        assert_eq!(live_status("", vec![out(name)]), TabStatus::Editing);
        assert_eq!(TabStatus::Editing.word(), "editing");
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
        message: None,
        tool_use_id: None,
    });
    assert_eq!(win(&run(&m, &ui), 1).status, TabStatus::Running);
}

/// The model button names the model in use as the page does, never "default": the setting, else the
/// thread's newest reply, else the newest reply anywhere; "Model" while none is known.
#[test]
fn the_model_button_names_the_model_in_use() {
    let label = |m: &Model| {
        let d = run(m, &UiState::default());
        let Body::Thread {
            composer: Composer::Full { model, .. },
            ..
        } = &win(&d, 5).body
        else {
            panic!("window 5 has the full composer")
        };
        model.clone()
    };
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let mut m = model(nodes.clone());
    m.selected = Some(5);
    assert_eq!(label(&m), "Model", "nothing says which model runs yet");
    // This thread's newest reply names it (ids and dates are shown the page's way).
    nodes[1].content.model = Some("claude-opus-4-1-20250805".into());
    nodes[5].content.model = Some("claude-sonnet-5-5".into());
    let mut m = model(nodes.clone());
    m.selected = Some(5);
    assert_eq!(label(&m), "Sonnet 5.5");
    // A reply of another thread names it while this one has none.
    nodes[5].content.model = None;
    let mut m = model(nodes);
    m.selected = Some(5);
    assert_eq!(label(&m), "Opus 4.1");
    // What the next turn is sent with beats any reply.
    m.model_name = Some("haiku".into());
    m.accounts = clerse_ui::fixtures::accounts();
    assert_eq!(label(&m), "Haiku 5.5");
    // The setting is Claude's: on the second Claude account it counts too, and the account is named.
    let on = |m: &mut Model, account| {
        let of_thread = m.nodes.iter_mut().filter(|n| n.id >= 5);
        of_thread.for_each(|n| n.account_id = account);
    };
    on(&mut m, 2);
    assert_eq!(label(&m), "Haiku 5.5 \u{b7} Claude 2");
    // A Codex chat takes neither it nor another account's replies.
    on(&mut m, 4);
    assert_eq!(label(&m), "Codex");
    m.nodes.last_mut().unwrap().content.model = Some("gpt-5.6-sol".into());
    assert_eq!(label(&m), "GPT-5.6 Sol");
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
        ("prompt-5", "normal", "11.8k", "Model")
    );
    assert!((context_fill - 0.059).abs() < 1e-3);
    let Body::Thread { composer, .. } = &win(&d, 1).body else {
        panic!()
    };
    assert!(
        matches!(composer, Composer::Full { branch, .. } if branch == "main"),
        "unselected tiles keep full composers: {composer:?}"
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
    ui.keep_homes(&run(&m, &ui));
    ui.new_chat_size = Some((650., 500.));
    assert_eq!(size(&ui), (650., 500.));
}

#[test]
fn a_chat_keeps_the_size_it_was_made_with_and_a_stored_section_wins() {
    let mut nodes = chain();
    let mut ui = UiState {
        new_chat_size: Some((700., 600.)),
        ..Default::default()
    };
    let d = run(&model(nodes.clone()), &ui);
    ui.keep_homes(&d);
    // The canvas shrinks, then a second chat is made: only the new chat gets the new size.
    ui.new_chat_size = Some((500., 400.));
    nodes.extend([u(10, None), a(11, 10)]);
    let mut m = model(nodes);
    let d = run(&m, &ui);
    let size = |d: &Derived, id| (win(d, id).rect.w, win(d, id).rect.h);
    assert_eq!(size(&d, 1), (700., 600.));
    assert_eq!(size(&d, 10), (500., 400.));
    ui.keep_homes(&d);
    assert_eq!(ui.homes[&10].chat_w, 500.);
    // A section the user arranged (`canvas.set`) wins over the kept size.
    let stored = clerse_protocol::SectionLayout {
        w: 610. + 2. * section::PAD,
        h: 480. + section::HEAD + section::PAD,
        chat_w: 610.,
        ..ui.homes[&1].layout(1, (40., 50.))
    };
    m.layout = Some(clerse_protocol::CanvasLayout {
        sections: vec![stored],
        ..Default::default()
    });
    let d = run(&m, &ui);
    assert_eq!(size(&d, 1), (610., 480.));
    assert_eq!(
        (win(&d, 1).rect.x, win(&d, 1).rect.y),
        (40. + section::PAD as f32, 50. + section::HEAD as f32)
    );
}

/// C9 / C30: a chat, its branch and its View are tiles of one section; a section held by its
/// title (`UiState::section_hold`) is drawn where the hold puts it, every tile by the same delta,
/// and the next chat's section stays.
#[test]
fn a_held_section_moves_its_tiles_by_one_delta() {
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
            call: None,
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
    let tiles: Vec<WinId> = before
        .scene
        .windows
        .iter()
        .filter(|w| w.section == Some(MAIN))
        .map(|w| w.id)
        .collect();
    assert_eq!(tiles, [1, 5, view1()], "the chat, its branch, its View");
    // The tiles stand inside the section, the chat first, then the branch, then the Views
    // window, whose cards sit 8 px inside its frame.
    let f = frame(&before, MAIN);
    let (c, b, v) = (
        win(&before, 1).rect,
        win(&before, 5).rect,
        win(&before, view1()).rect,
    );
    assert_eq!(
        (c.x, c.y),
        (f.x + section::PAD as f32, f.y + section::HEAD as f32)
    );
    assert_eq!(b.x, c.x + c.w + section::GAP as f32);
    let inset = clerse_ui::viewer::panel::INSET;
    assert_eq!(v.x, b.x + b.w + section::GAP as f32 + inset);
    assert_eq!(v.x + v.w, f.x + f.w - section::PAD as f32 - inset);
    let held = &before.sections[0].layout;
    ui.section_hold = Some(clerse_protocol::SectionLayout {
        x: held.x + 200.,
        y: held.y - 60.,
        ..held.clone()
    });
    let after = run(&m, &ui);
    assert_eq!(
        frame(&after, MAIN),
        Rect {
            x: f.x + 200.,
            y: f.y - 60.,
            ..f
        }
    );
    for &id in &tiles {
        let (r0, r1) = (win(&before, id).rect, win(&after, id).rect);
        assert_eq!(
            (r1.x - r0.x, r1.y - r0.y, r1.w, r1.h),
            (200., -60., r0.w, r0.h)
        );
    }
    assert_eq!(
        frame(&after, chat_section(1)),
        frame(&before, chat_section(1)),
        "the next chat's section stays"
    );
}

/// UX page `.cwin.min`: the head and a 32 px strip, in its place; its branch and everything the
/// chat holds stay.
#[test]
fn a_folded_chat_is_shorter_and_nothing_else_changes() {
    let mut nodes = chain();
    nodes.extend([b(5, Some(2)), a(6, 5)]);
    let m = model(nodes);
    let open = run(&m, &UiState::default());
    let ui = UiState {
        folded_chats: [1].into(),
        ..Default::default()
    };
    let mut d = run(&m, &ui);
    assert_eq!((win(&d, 1).folded, win(&d, 1).rect.h), (true, 58.));
    let chat = |d: &mut Derived| {
        let w = d.scene.windows.iter_mut().find(|w| w.id == 1).unwrap();
        (w.folded, w.rect.h) = (false, 0.);
    };
    let mut open = open;
    chat(&mut d);
    chat(&mut open);
    assert_eq!(d.scene, open.scene);
    assert_eq!(d.node_of_item, open.node_of_item);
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
    // The fastest of five: one run also counts the times another process had the processor.
    let took = (0..5).map(|_| {
        let start = std::time::Instant::now();
        std::hint::black_box(derive(&m, &ui, NOW));
        start.elapsed()
    });
    let took = took.min().unwrap();
    let d = derive(&m, &ui, NOW);
    d.scene.validate().unwrap();
    assert_eq!(threads(&d).len(), 21);
    assert!(took.as_millis() < 50, "{took:?}");
    // Every fork is a tile of the chat's section: no line is drawn (the tiles say what belongs
    // together), and the tiles run left to right in the order their lines leave the chat.
    assert!(!d.scene.links.iter().any(|l| d.scene.line_drawn(l)));
    let targets: Vec<f32> = d
        .scene
        .links
        .iter()
        .map(|l| win(&d, l.to_win).rect.x)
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
    let rows = &card.files[0].rows;
    assert_eq!(rows.len(), 13, "all of the change");
    assert_eq!(rows[0].kind, DiffKind::Removed);
    assert_eq!(rows[1].kind, DiffKind::Added);

    let mut nodes = chain();
    nodes[3].content.tools = vec![tool(
        "Edit",
        json!({"file_path": "a.rs", "old_string": "x", "new_string": "y"}),
        Some("User denied in Clerse"),
        true,
    )];
    // The text says nothing: only the daemon's typed outcome makes it "denied" / "timed out".
    let d = run(&model(nodes.clone()), &UiState::default());
    assert!(matches!(&items(&d, 1)[4], Item::Tool(r)
        if r.stat.as_deref() != Some("denied") && r.state == ToolState::Failed));
    for (outcome, expected) in [
        (PermissionOutcome::Denied, "denied"),
        (PermissionOutcome::Deferred, "deferred"),
        (PermissionOutcome::TimedOut, "timed out"),
    ] {
        nodes[3].content.tools[0].permission = Some(ToolPermission {
            outcome,
            requested_at: 1,
            resolved_at: Some(2),
            message: None,
        });
        let d = run(&model(nodes.clone()), &UiState::default());
        assert!(matches!(&items(&d, 1)[4], Item::Tool(r)
            if r.stat.as_deref() == Some(expected) && r.state == ToolState::Failed));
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
        message: None,
    });
    let r = row(vec![t.clone()], NodeStatus::Streaming, 99_000);
    assert_eq!(r.time.as_deref(), Some("0.5s"));
    // Still pending: no run time at all, and the row says that it waits.
    let mut w = tool("Bash", json!({"command": "ls"}), None, false);
    w.started_at = Some(10_000);
    w.permission = Some(ToolPermission {
        outcome: PermissionOutcome::Pending,
        requested_at: 10_100,
        resolved_at: None,
        message: None,
    });
    let r = row(vec![w], NodeStatus::Streaming, 30_000);
    assert_eq!(
        (r.state, r.time.as_deref()),
        (ToolState::Waiting, Some("waiting"))
    );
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
    assert!(!items(&d, 1).iter().any(|i| i.plan_card().is_some()));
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
    let plans: Vec<_> = its.iter().filter_map(|i| i.plan_card()).collect();
    assert_eq!(plans.len(), 1, "one card per thread");
    let states: Vec<_> = plans[0].iter().map(|s| s.state).collect();
    assert_eq!(states, [PlanState::Done, PlanState::Doing, PlanState::Todo]);
    assert_eq!(plans[0][0].text, "step 1");
    // The card is the last item: it took reply 4's last Task line, after the Bash line.
    assert!(matches!(its.last(), Some(Item::Plan(_))), "{its:?}");
    assert!(matches!(&its[its.len() - 2], Item::Tool(r) if r.verb == "$" && r.target == "ls"));
}

#[test]
fn a_message_carries_what_was_attached_apart_from_its_text() {
    let mut nodes = chain();
    nodes[0].content.attachments = vec![clerse_protocol::AttachmentRef {
        id: 1,
        kind: clerse_protocol::AttachmentKind::Image,
        name: "shot.png".into(),
        media_type: Some("image/png".into()),
        size: 8,
        view_id: None,
    }];
    let sent = nodes[0].content.attachments.clone();
    // A card linked to the chat went along too: the card shows that, not the message.
    nodes[0]
        .content
        .attachments
        .push(clerse_protocol::AttachmentRef {
            id: 2,
            kind: clerse_protocol::AttachmentKind::Note,
            name: "idea".into(),
            media_type: None,
            size: 5,
            view_id: Some(9),
        });
    let bare = run(&model(chain()), &UiState::default());
    let Item::User { blocks: text, .. } = &items(&bare, 1)[0] else {
        panic!()
    };
    let d = run(&model(nodes), &UiState::default());
    let Item::User { blocks, files, .. } = &items(&d, 1)[0] else {
        panic!()
    };
    assert_eq!((files, blocks), (&sent, text));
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
    assert_eq!(lines[..], ["one", "two"]);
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
        banner.clone(),
        Some(DiffBanner {
            text: "Edit did not apply: String to replace not found in file. Nothing changed."
                .into(),
            failed: true,
        })
    );
}

fn m_title(m: &mut Model, id: NodeId, title: &str, tab_named: bool) {
    let n = m.nodes.iter_mut().find(|n| n.id == id).unwrap();
    n.content.title = Some(title.into());
    n.content.tab_named = tab_named;
}

#[test]
fn a_renamed_branch_shows_everywhere_and_a_root_chat_renames_through_the_daemon() {
    use clerse_ui::derive::TitleKey;
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5), u(7, None), a(8, 7)]);
    let mut m = model(nodes);
    let ui = UiState::default();
    // The daemon's own title is not the user's: the tab keeps its word.
    m_title(&mut m, 5, "Per tool", false);
    assert_eq!(win(&run(&m, &ui), 5).title, "Branch");
    m_title(&mut m, 5, "Per tool", true);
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
/// second `view.create` with the same View, and its event replaces the card's diff. Edits with
/// nothing between them are one line in the chat and one diff (artifact `editLines`).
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
    assert_eq!(rows_of(&win(&d, view1()).body), ["first", "second"]);
    // With words between them each has its own line, and the newer one's diff is its own.
    m.nodes[3].content.text = "First. Then.".into();
    m.nodes[3].content.tools[0].text_offset = Some(6);
    m.nodes[3].content.tools[1].text_offset = Some(12);
    let d = run(&m, &UiState::default());
    assert_eq!(rows_of(&win(&d, view1()).body), ["second"]);
}

/// 1 -> 2 -> 3 -> 4 (failed). 3 was retried as 5 -> 6, then as 7 -> 8, which stands.
fn retried() -> Vec<Node> {
    let mut nodes = chain();
    nodes[3].status = NodeStatus::Error;
    for id in [5, 7] {
        nodes.push(attempt(id, Some(2), 3));
        nodes.push(a(id + 1, id));
    }
    stand(&mut nodes, 7);
    nodes
}

/// User node `id`: another attempt at message `first`.
fn attempt(id: NodeId, parent: Option<NodeId>, first: NodeId) -> Node {
    let mut n = u(id, parent);
    n.content.resend_of = Some(first);
    n
}

/// Put attempt `id` in its message's place, as the daemon does (ADR 0024).
fn stand(nodes: &mut [Node], id: NodeId) {
    let first = |n: &Node| n.content.resend_of.unwrap_or(n.id);
    let message = first(nodes.iter().find(|n| n.id == id).unwrap());
    for n in nodes.iter_mut().filter(|n| first(n) == message) {
        n.content.replaced = n.id != id;
    }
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
        Item::User { attempts, .. } => attempts.first().cloned(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_retried_message_shows_the_attempt_that_stands_and_counts_no_versions() {
    let mut nodes = retried();
    let d = run(&model(nodes.clone()), &UiState::default());
    // One window; the attempt that stands continues the chain and the others are not drawn.
    assert_eq!(threads(&d), [1]);
    assert_eq!(drawn(&d, 1), [1, 2, 7, 8]);
    assert_eq!(pill(&d, 1, 7), None, "a retry is no version (ADR 0024)");
    // `turn.restore` of the first attempt: it is back with its failed reply.
    stand(&mut nodes, 3);
    let d = run(&model(nodes), &UiState::default());
    assert_eq!(threads(&d), [1]);
    assert_eq!(drawn(&d, 1), [1, 2, 3, 4]);
    assert!(matches!(items(&d, 1).last(), Some(Item::Failed(_))));
}

#[test]
fn deliberate_forks_stay_windows_and_one_in_a_hidden_attempt_leaves_from_the_message() {
    // Branch 9 was made from reply 4 (attempt 3, hidden now); branch 11 from reply 8 (shown).
    let mut nodes = retried();
    nodes.extend([b(9, Some(4)), a(10, 9), b(11, Some(8)), a(12, 11)]);
    let ui = UiState::default();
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
    let retry = attempt(11, Some(4), 9);
    nodes.extend([b(9, Some(4)), a(10, 9), retry, a(12, 11)]);
    stand(&mut nodes, 11);
    let ui = UiState::default();
    let d = run(&model(nodes), &ui);
    assert_eq!(threads(&d), [1, 9]);
    assert_eq!(drawn(&d, 9), [11, 12]);
    for hidden in [9, 10] {
        assert_eq!(d.win_of_node[&hidden], 9, "node {hidden}");
    }
}

#[test]
fn views_made_inside_a_hidden_attempt_leave_from_the_message_it_shares() {
    // R-A7 minor (ADR 0024): Views made at reply 4 (attempt 3, hidden behind 7). Linked one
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
        call: None,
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
    assert!(
        !d.scene.links.iter().any(|l| l.to_win == view2),
        "unlinked views draw no dotted link line"
    );
}

#[test]
fn retrying_a_branchs_first_message_stays_in_that_branch() {
    // Branch 5 (from reply 2) and a retry of its first message, 7.
    let mut nodes = chain();
    nodes.extend([b(5, Some(2)), a(6, 5)]);
    nodes.extend([attempt(7, Some(2), 5), a(8, 7)]);
    stand(&mut nodes, 7);
    let ui = UiState::default();
    let d = run(&model(nodes), &ui);
    assert_eq!(threads(&d), [1, 5]);
    assert_eq!(drawn(&d, 1), [1, 2, 3, 4]);
    assert_eq!(drawn(&d, 5), [7, 8]);
}

#[test]
fn a_retried_first_message_keeps_its_chat_window_and_title() {
    let mut nodes = vec![u(1, None), a(2, 1)];
    nodes[0].content.title = Some("Stored title".into());
    nodes.extend([attempt(3, None, 1), a(4, 3)]);
    stand(&mut nodes, 3);
    let d = run(&model(nodes), &UiState::default());
    assert_eq!(threads(&d), [1]);
    assert_eq!(drawn(&d, 1), [3, 4]);
    assert_eq!(win(&d, 1).title, "Stored title");
}

/// The daemon's answer naming window `head`'s mode.
fn mode_of(m: &mut Model, head: NodeId, mode: clerse_protocol::PermissionMode) {
    m.apply(Event::ChatModeUpdated {
        node_id: head,
        mode,
    });
}

#[test]
fn a_retry_keeps_its_windows_mode_and_clear_epoch() {
    use clerse_protocol::PermissionMode as P;
    // A retried message inside the chat, and a retried first message: one daemon window each,
    // the chat's (ADR 0024).
    let mut first = vec![u(1, None), a(2, 1), attempt(3, None, 1), a(4, 3)];
    stand(&mut first, 3);
    for nodes in [retried(), first] {
        let mut m = model(nodes);
        mode_of(&mut m, 1, P::Bypass);
        let d = run(&m, &UiState::default());
        assert_eq!(threads(&d), [1]);
        assert_eq!(d.daemon_window.get(&1).map(|w| w.head), Some(1));
        assert_eq!(
            win(&d, 1).mode,
            Some((P::Bypass, clerse_protocol::Driver::Claude))
        );
        // Cleared (M72): the chat is empty whichever attempt stands.
        assert!(!items(&d, 1).is_empty());
        m.apply(Event::ChatCleared {
            node_id: 1,
            session_epoch: 1,
        });
        assert!(items(&run(&m, &UiState::default()), 1).is_empty());
    }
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
    let ctx = |d: &clerse_ui::derive::Derived| match &win(d, 5).body {
        Body::Thread {
            composer: Composer::Full { context, .. },
            ..
        } => context.clone(),
        other => panic!("{other:?}"),
    };
    let d = run(&m, &ui);
    let c = ctx(&d);
    assert_eq!(c.used, "11.8k");
    assert!(c.rows.is_empty());
    assert_eq!(c.note.as_deref(), Some("The breakdown is not available."));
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
            categories: Some(vec![
                cat("Free space", 900_000, ContextKind::Free),
                cat("Skills", 4_100, ContextKind::Used),
                cat("Messages", 21_363, ContextKind::Used),
                cat("Reserved", 50_000, ContextKind::Buffer),
            ]),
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
    let c = ctx(&d);
    let names: Vec<_> = c.rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Messages", "Skills"]);
    let dim: Vec<_> = c.dim.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(dim, ["Free", "Reserved for auto-compact"]);
    assert_eq!((c.used.as_str(), c.window.as_str()), ("42.3k", "1M"));
    assert_eq!(c.verdict, "4% used");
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
    // M72: `/clear` hides pre-clear epochs and shows only the current epoch's messages.
    let mut nodes = cleared_chain(1);
    nodes[0].content.window_session_epoch = Some(1);
    let d = run(&model(nodes.clone()), &UiState::default());
    let it = items(&d, 1);
    assert_eq!(it.len(), 2);
    assert!(matches!(&it[0], Item::User { .. }));
    assert!(matches!(&it[1], Item::Assistant { .. }));
    let mut m = model(nodes);
    m.selected = Some(3);
    let d = run(&m, &UiState::default());
    assert_eq!(d.cursor, Some((1, 0)));
}

#[test]
fn several_clears_are_several_dividers() {
    // M72: after two clears (epoch 2), only epoch 2's messages are shown.
    let mut nodes = vec![
        u(1, None),
        a(2, 1),
        u(3, Some(2)),
        a(4, 3),
        u(5, Some(4)),
        a(6, 5),
    ];
    nodes[0].content.window_session_epoch = Some(2);
    for (i, epoch) in [(2, 1), (3, 1), (4, 2), (5, 2)] {
        nodes[i].content.session_epoch = epoch;
    }
    let d = run(&model(nodes), &UiState::default());
    assert_eq!(items(&d, 1).len(), 2);
    assert_eq!(d.node_of_item.get(&(1, 0)), Some(&5));
    assert_eq!(d.node_of_item.get(&(1, 1)), Some(&6));
}

#[test]
fn a_cleared_window_with_nothing_sent_ends_in_the_fresh_session_divider() {
    // Straight from `node.list` (a reconnect or a daemon restart): the head carries the epoch,
    // so M72 shows the post-clear empty state ("New chat", empty items).
    let mut nodes = chain();
    nodes[0].content.window_session_epoch = Some(1);
    let d = run(&model(nodes), &UiState::default());
    assert!(items(&d, 1).is_empty());
    assert_eq!(win(&d, 1).title, "New chat");
}

#[test]
fn the_chat_cleared_event_empties_the_window_until_the_next_message() {
    let mut m = model(chain());
    m.apply(Event::ChatCleared {
        node_id: 1,
        session_epoch: 1,
    });
    let d = run(&m, &UiState::default());
    assert!(items(&d, 1).is_empty());
    // The next message is created in epoch 1: only epoch 1's turn is shown.
    let mut sent = cleared_chain(1);
    sent[0].content.window_session_epoch = Some(1);
    let d = run(&model(sent), &UiState::default());
    let it = items(&d, 1);
    assert_eq!(it.len(), 2);
    assert!(matches!(&it[0], Item::User { .. }));
    assert!(matches!(&it[1], Item::Assistant { .. }));
}

/// Chat 1 to 4 with branch 5 -> 6 at reply 2, and branch 7 -> 8 made in that one.
fn family() -> Vec<Node> {
    let mut v = chain();
    v.extend([b(5, Some(2)), a(6, 5), b(7, Some(6)), a(8, 7)]);
    v
}

/// [`family`] after `/clear` of the chat: branch 5 is a chat of its own.
fn family_cut() -> Vec<Node> {
    let mut v = family();
    v[4].parent_id = None;
    v[4].content.detached_from = Some(1);
    v
}

/// A note (id 1) made at reply `at`.
fn note_at(m: &mut Model, at: NodeId) {
    let view = json!({"id": 1, "project_id": 1, "node_id": at, "state": "open",
        "item": {"kind": "note", "title": "note", "text": "n"}, "created_at": 0, "updated_at": 0});
    let view = serde_json::from_value(view).unwrap();
    m.apply(Event::ViewUpdated { view });
}

/// The section of each window, by its chat.
fn section_chat_of(d: &Derived, win: WinId) -> Option<NodeId> {
    let id = d.scene.windows.iter().find(|w| w.id == win)?.section?;
    (d.sections.iter().find(|s| s.id == id)).map(|s| s.layout.root)
}

/// ADR 0015 amendment: with its own branch and Views, a branch `/clear` cut loose stands where it
/// stood. It is a chat for everything else.
#[test]
fn a_branch_cut_loose_by_clear_stays_a_tile_with_its_branch_and_views() {
    use clerse_ui::chat::pane::WindowKind;
    let (mut was, mut now) = (model(family()), model(family_cut()));
    note_at(&mut was, 6);
    note_at(&mut now, 6);
    let (was, d) = (
        run(&was, &UiState::default()),
        run(&now, &UiState::default()),
    );
    assert_eq!(d.sections.len(), 1);
    assert_eq!(d.sections[0].layout, was.sections[0].layout);
    assert_eq!(d.sections[0].open.branches, [5, 7]);
    for id in [1, 5, 7, view1()] {
        assert_eq!(section_chat_of(&d, id), Some(1), "window {id}");
        assert_eq!(win(&d, id).rect, win(&was, id).rect, "window {id}");
    }
    let kinds = [1, 5, 7].map(|id| win(&d, id).pane.unwrap());
    let want = [WindowKind::Chat, WindowKind::Detached, WindowKind::Branch];
    assert_eq!(kinds, want);
    // The card still says which branch it came from, and only the inner branch has a line.
    assert_eq!(win(&d, view1()).meta, win(&was, view1()).meta);
    let lines: Vec<_> = (d.scene.links.iter())
        .filter(|l| l.kind == LinkKind::Branch)
        .map(|l| (l.from_win, l.to_win))
        .collect();
    assert_eq!(lines, [(5, 7)]);
    // The chat's Views list has all of its section.
    let views =
        |owner| clerse_ui::viewer::collection(&now, &d.win_of_node, &d.sections, owner).len();
    assert_eq!((views(1), views(5), views(7)), (1, 1, 0));
}

#[test]
fn a_branch_cut_loose_says_what_was_cleared() {
    let meta = |nodes, id| {
        win(&run(&model(nodes), &UiState::default()), id)
            .meta
            .clone()
    };
    let chat = Some("forked from a cleared chat".to_string());
    assert_eq!(meta(family_cut(), 5), chat);
    // Its own branch, after it was cleared itself: that one was a branch, and it stays in the
    // same section, over two clears.
    let mut twice = family_cut();
    twice[6].parent_id = None;
    twice[6].content.detached_from = Some(5);
    let d = run(&model(twice.clone()), &UiState::default());
    assert_eq!(section_chat_of(&d, 7), Some(1));
    let branch = Some("forked from a cleared branch".to_string());
    assert_eq!(meta(twice, 7), branch);
}

#[test]
fn a_branch_cut_loose_has_its_own_section_while_the_old_chat_is_closed() {
    use clerse_ui::chat::pane::WindowKind;
    let mut nodes = family_cut();
    nodes[0].content.off_canvas = true;
    let d = run(&model(nodes), &UiState::default());
    assert_eq!(threads(&d), [5, 7]);
    let at = [5, 7].map(|id| section_chat_of(&d, id));
    assert_eq!(at, [Some(5), Some(5)]);
    assert_eq!(win(&d, 5).pane, Some(WindowKind::Chat));
}

/// A chat's agents show as a chip in its head: neither the chat nor its section moves for them.
#[test]
fn a_chats_agents_take_no_room_until_their_window_opens() {
    use clerse_protocol::{Agent, AgentStatus};
    use clerse_ui::canvas::layout::MAIN;
    let mut m = model(chain());
    let before = run(&m, &UiState::default());
    let frame = |d: &Derived| d.scene.sections.iter().find(|s| s.id >= MAIN).unwrap().rect;
    assert!(win(&before, 1).side.chips.is_empty());

    m.apply(Event::AgentUpdated {
        agent: Agent {
            id: 1,
            project_id: 1,
            chat_id: 1,
            parent_node_id: 2,
            parent_agent_id: None,
            tool_call_id: "t".into(),
            child_node_id: None,
            description: "scan".into(),
            agent_type: None,
            model: None,
            account_id: None,
            effort: None,
            status: AgentStatus::Running,
            stuck: None,
            asks_folder: false,
            tool_call_count: 0,
            recent_tools: vec![],
            steps: vec![],
            answer: None,
            started_at: NOW,
            ended_at: None,
        },
    });
    let after = run(&m, &UiState::default());
    assert_eq!(win(&after, 1).side.chips.len(), 1);
    assert_eq!(frame(&after), frame(&before));
    assert_eq!(win(&after, 1).rect, win(&before, 1).rect);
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
                message: None,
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
            Some(DiffBanner {
                text: "You rejected this edit. Nothing changed.".into(),
                failed: false,
            })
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
        (*first, &lines[..], *lang),
        (
            10,
            &["fn a() {}".to_string(), String::new(), "}".to_string()][..],
            clerse_ui::canvas::scene::CodeLang::Rust
        )
    );
}

/// What `it` is, for order checks: a reply's words, or a tool line's verb.
fn said(it: &Item) -> String {
    match it {
        Item::Assistant { blocks, after, .. } => {
            let words = format!("{blocks:?}");
            let words = words.split('"').nth(1).unwrap_or("");
            // Its minimised tools: a wrench each after its last word.
            let wrenches: String = after
                .tools
                .iter()
                .map(|t| format!(" +{}", said(t)))
                .collect();
            format!("{words}{wrenches}")
        }
        Item::Tool(r) => format!("[{}]", r.verb),
        Item::ToolGroup(g) => format!("[{}]", g.lead),
        Item::ToolsFolded(v) => {
            let wrenches: Vec<String> = v.iter().map(said).collect();
            format!("[wrenches {}]", wrenches.join(" "))
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_reply_reads_in_the_order_it_happened() {
    let at = |mut t: ToolCall, offset: usize| {
        t.text_offset = Some(offset as u32);
        t
    };
    let read = |p: &str| tool("Read", json!({"file_path": p}), Some("x"), false);
    let write = || {
        tool(
            "Write",
            json!({"file_path": "n.txt", "content": "x"}),
            Some("ok"),
            false,
        )
    };
    let order = |nodes: Vec<Node>, ui: &UiState| -> Vec<String> {
        items(&run(&model(nodes), ui), 1)[3..]
            .iter()
            .map(said)
            .collect()
    };
    let ui = UiState::default();

    // "Run the Write tool, then say Done."
    let mut nodes = chain();
    nodes[3].content.text = "Done.".into();
    nodes[3].content.tools = vec![at(write(), 0)];
    assert_eq!(order(nodes.clone(), &ui), ["[Write]", "Done."]);
    // Its margin icon, and the line of the View it opens, stay at its words.
    let mut m = model(nodes.clone());
    with_view(&mut m, &[(4, 0)]);
    let d = run(&m, &ui);
    let link = &d.scene.links[0];
    assert_eq!((link.from_item, link.from_attachment), (4, Some(0)));
    // A row from before the offsets: the words first, as it always drew.
    nodes[3].content.tools[0].text_offset = None;
    assert_eq!(order(nodes, &ui), ["Done.", "[Write]"]);

    // Words between reads keep them from folding into one line.
    let mut nodes = chain();
    nodes[3].content.text = "First.\n\nThen.\n\nDone.".into();
    nodes[3].content.tools = vec![
        at(read("a"), 6),
        at(read("b"), 6),
        at(read("c"), 13),
        at(write(), 13),
    ];
    assert_eq!(
        order(nodes.clone(), &ui),
        [
            "First.",
            "[Read 2 files]",
            "Then.",
            "[Read]",
            "[Write]",
            "Done."
        ]
    );
    let min = UiState {
        tools_min: true,
        ..Default::default()
    };
    assert_eq!(
        order(nodes.clone(), &min),
        ["First. +[Read 2 files]", "Then. +[Read] +[Write]", "Done."]
    );
    // Hidden, edited, or under its editor, the reply is one piece, where its last words are.
    // Nothing stands between the reads then, so they fold into one line.
    let tools = ["[Read 3 files]", "[Write]"];
    let editing = UiState {
        reply_editing: Some(4),
        ..Default::default()
    };
    let whole = |nodes: Vec<Node>, ui: &UiState| {
        let got = order(nodes, ui);
        assert_eq!(got[..2], tools, "{got:?}");
        assert_eq!(got.len(), 3, "{got:?}");
        got[2].clone()
    };
    whole(nodes.clone(), &editing);
    let mut hidden = nodes.clone();
    hidden[3].content.hidden = true;
    whole(hidden, &ui);
    nodes[3].content.display_text = Some("Mine.".into());
    assert_eq!(whole(nodes.clone(), &ui), "Mine.");
    let original = UiState {
        reply_show_orig: [4].into(),
        ..Default::default()
    };
    assert_eq!(order(nodes, &original).len(), 6);
}

#[test]
fn live_events_place_a_tool_call_among_the_words() {
    let mut m = model(chain());
    m.nodes[3].content.text.clear();
    m.nodes[3].status = NodeStatus::Streaming;
    let delta = |text: &str| Event::AssistantDelta {
        node_id: 4,
        text: text.into(),
        offset: None,
    };
    m.apply(delta("First."));
    m.apply(Event::ToolUse {
        node_id: 4,
        id: "t".into(),
        name: "Bash".into(),
        kind: clerse_ui::fixtures::kind_of("Bash"),
        input: json!({"command": "ls"}),
        started_at: None,
        text_offset: Some(6),
    });
    m.apply(delta("\n\n"));
    m.apply(delta("Done."));
    let d = run(&m, &UiState::default());
    let got: Vec<_> = items(&d, 1)[3..].iter().map(said).collect();
    assert_eq!(got, ["First.", "[$]", "Done."]);
}

fn edits(
    path: &str,
    change: clerse_protocol::FileChange,
    added: usize,
) -> clerse_protocol::FilePatch {
    clerse_protocol::FilePatch {
        path: path.into(),
        change,
        hunks: vec![clerse_protocol::PatchHunk {
            old_start: 1,
            new_start: 1,
            lines: (0..added).map(|i| format!("+{i}")).collect(),
        }],
    }
}

fn ask_card(req: PermissionRequest) -> clerse_ui::canvas::scene::PermissionCard {
    let mut m = model(chain());
    m.apply(Event::ControlRequest(req));
    let d = run(&m, &UiState::default());
    let Some(Item::Permission(card)) = items(&d, 1).last() else {
        panic!("no card")
    };
    card.clone()
}

/// What the user is shown is what is approved: every file is named, with all of its change.
#[test]
fn every_file_of_an_edit_ask_is_named() {
    use clerse_protocol::FileChange::{Added, Deleted, Edited};
    let mut req = request("r1", 1, 4, "Edit", json!({}));
    req.driver = clerse_protocol::Driver::Codex;
    req.tool_name = "edits outside this folder".into();
    req.files = vec![
        edits("a.rs", Edited, 7),
        edits("/x/b.rs", Added, 5),
        edits("c.rs", Deleted, 0),
        edits("d\u{202e}sr.rs\n", Edited, 3),
    ];
    let card = ask_card(req);
    assert_eq!(
        (card.title.as_str(), card.command.as_str()),
        ("Codex wants to edit", "4 files")
    );
    let files: Vec<_> = (card.files.iter())
        .map(|f| (f.path.as_str(), f.change, f.added, f.rows.len()))
        .collect();
    assert_eq!(
        files,
        [
            ("a.rs", None, 7, 7),
            ("/x/b.rs", Some("new"), 5, 5),
            ("c.rs", Some("deleted"), 0, 0),
            ("d\u{fffd}sr.rs\u{fffd}", None, 3, 3),
        ]
    );
    // The rule is named by what it covers, never "edits".
    let always = card.options.iter().find(|o| o.key == "a").unwrap();
    assert_eq!(
        always.label,
        "always, in this project: edits outside this folder"
    );
}

/// Claude's input says what its card shows, and what it says beside the change is a line of its own.
#[test]
fn a_claude_card_says_what_its_edit_does() {
    let input = json!({"file_path": "a.rs", "old_string": "x", "new_string": "y"});
    let card = ask_card(request("r1", 1, 4, "Edit", input));
    assert_eq!(
        (card.title.as_str(), card.command.as_str()),
        ("Claude wants to edit", "a.rs")
    );
    let [file] = &card.files[..] else {
        panic!("{:?}", card.files)
    };
    assert_eq!((file.path.as_str(), file.rows.len()), ("a.rs", 2));
    assert!(card.details.is_empty());
    let input =
        json!({"file_path": "a.rs", "old_string": "x", "new_string": "y", "replace_all": true});
    let all = ask_card(request("r1", 1, 4, "Edit", input));
    assert_eq!(
        all.details,
        ["in every place of the file that has this text"]
    );
    let input = json!({"notebook_path": "a.ipynb", "cell_id": "c1", "edit_mode": "delete"});
    let cell = ask_card(request("r1", 1, 4, "NotebookEdit", input));
    assert_eq!(cell.command, "a.ipynb");
    assert_eq!(cell.details, ["delete: cell c1"]);
    let labels: Vec<_> = card.options.iter().map(|o| o.label.as_str()).collect();
    assert_eq!(
        labels,
        ["allow once", "always allow edits", "reject", "defer"]
    );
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

fn one_task(node_id: NodeId) -> Event {
    Event::PlanUpdated {
        node_id,
        tasks: vec![clerse_protocol::PlanTask {
            id: "1".into(),
            subject: "step".into(),
            description: String::new(),
            active_form: None,
            status: clerse_protocol::TaskStatus::Pending,
        }],
    }
}

#[test]
fn a_plan_without_task_lines_is_shown() {
    let mut m = codex_model(chain());
    m.apply(one_task(2));
    let d = run(&m, &UiState::default());
    // With the words of the reply whose turn made it.
    let at = items(&d, 1).iter().position(|i| i.plan_card().is_some());
    assert_eq!(at.map(|i| d.node_of_item[&(1, i)]), Some(2));
    assert_eq!(at, Some(1));
}

#[test]
fn claudes_plan_card_stays_where_it_was() {
    // A plan in a window without Task lines is one from before a `/clear` or a fork.
    let mut m = model(chain());
    m.apply(one_task(4));
    let d = run(&m, &UiState::default());
    assert!(!items(&d, 1).iter().any(|i| i.plan_card().is_some()));
}

#[test]
fn an_answered_question_shows_the_choice() {
    let ask = ToolCall {
        id: "q".into(),
        name: "question".into(),
        kind: clerse_protocol::ToolKind::Question,
        input: json!({"questions": [{"question": "Which DB?", "options":
            [{"label": "SQLite"}, {"label": "Post\u{200b}gres"}]}]}),
        result: Some(String::new()),
        ..Default::default()
    };
    // The newest reply asks: the card is the last item, its call draws no line.
    let mut nodes = chain();
    nodes[3].content.tools = vec![ask.clone()];
    let d = run(&codex_model(nodes), &UiState::default());
    assert_eq!(items(&d, 1).len(), 5);
    let card = Item::Question {
        question: "Which DB?".into(),
        options: vec!["SQLite".into(), "Post\u{fffd}gres".into()],
    };
    assert_eq!(items(&d, 1).last(), Some(&card));
    // A message after it: what it picked, or what was asked when it says something else.
    for (said, verb, target) in [
        ("SQLite", "You chose:", "SQLite"),
        ("neither", "Asked:", "Which DB?"),
    ] {
        let mut nodes = chain();
        nodes[1].content.tools = vec![ask.clone()];
        nodes[2].content.text = said.into();
        let d = run(&codex_model(nodes), &UiState::default());
        assert!(!items(&d, 1).contains(&card));
        let row = items(&d, 1).iter().find_map(|i| match i {
            Item::Tool(r) => Some((r.verb.as_str(), r.target.as_str())),
            _ => None,
        });
        assert_eq!(row, Some((verb, target)));
    }
}

#[test]
fn codex_chats_do_not_name_claude() {
    let mut m = codex_model(chain());
    let agent = |m: &Model| {
        let d = run(m, &UiState::default());
        win(&d, 1).about.as_ref().unwrap().agent.clone()
    };
    assert_eq!(agent(&m), "Codex");
    m.edit_reply_display(4, None, "mine".into());
    assert!(!m.status.contains("Claude"), "{}", m.status);
    // One this build does not know goes by its account's name.
    m.accounts[1].driver = clerse_protocol::Driver::Unknown;
    assert_eq!(agent(&m), "Work");
    assert_eq!(agent(&model(chain())), "Claude");
}
