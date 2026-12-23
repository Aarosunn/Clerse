//! What `/clear` leaves of a chat and of what hung from it.

use super::*;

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
