use super::*;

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

fn attempt(id: NodeId, parent: Option<NodeId>, first: NodeId) -> Node {
    let mut n = u(id, parent);
    n.content.resend_of = Some(first);
    n
}

fn stand(nodes: &mut [Node], id: NodeId) {
    let first = |n: &Node| n.content.resend_of.unwrap_or(n.id);
    let message = first(nodes.iter().find(|n| n.id == id).unwrap());
    for n in nodes.iter_mut().filter(|n| first(n) == message) {
        n.content.replaced = n.id != id;
    }
}

fn drawn(d: &Derived, win: WinId) -> Vec<NodeId> {
    let mut v: Vec<_> = (d.node_of_item.iter())
        .filter(|(k, _)| k.0 == win)
        .map(|(_, v)| *v)
        .collect();
    v.sort();
    v.dedup();
    v
}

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
    assert_eq!(threads(&d), [1]);
    assert_eq!(drawn(&d, 1), [1, 2, 7, 8]);
    assert_eq!(pill(&d, 1, 7), None, "a retry is no version (ADR 0024)");
    stand(&mut nodes, 3);
    let d = run(&model(nodes), &UiState::default());
    assert_eq!(threads(&d), [1]);
    assert_eq!(drawn(&d, 1), [1, 2, 3, 4]);
    assert!(matches!(items(&d, 1).last(), Some(Item::Failed { .. })));
}

#[test]
fn deliberate_forks_stay_windows_and_one_in_a_hidden_attempt_leaves_from_the_message() {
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
    assert_eq!(from(9), (1, 7));
    assert_eq!(from(11), (1, 8));
    assert_eq!(d.win_of_node[&4], 1);
}

#[test]
fn a_retried_branch_inside_a_hidden_attempt_stays_its_own_window() {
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
            versions: vec![],
            data_bytes: None,
        },
        place: None,
        calls: vec![],
        plan: vec![],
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

fn mode_of(m: &mut Model, head: NodeId, mode: clerse_protocol::PermissionMode) {
    m.apply(Event::ChatModeUpdated {
        node_id: head,
        mode,
        bypass_cli: None,
    });
}

#[test]
fn a_retry_keeps_its_windows_mode_and_clear_epoch() {
    use clerse_protocol::PermissionMode as P;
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
        assert!(!items(&d, 1).is_empty());
        m.apply(Event::ChatCleared {
            node_id: 1,
            session_epoch: 1,
        });
        assert!(items(&run(&m, &UiState::default()), 1).is_empty());
    }
}
