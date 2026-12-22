use super::*;
use crate::features::transcripts::tests::test_store;
use clerse_protocol::{NodeContent, Role};

/// `/clear` is whole or not at all: else the next message starts afresh in a chat that looks as
/// before, and a second `/clear` finds nothing to do.
#[test]
fn a_clear_that_cannot_be_stored_whole_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(test_store(dir.path()));
    let p = app.store.add_project("/tmp/whole", "demo").unwrap().id;
    let node = |parent, role, branch_head| {
        let content = NodeContent {
            branch_head,
            title: Some("a title".into()),
            ..Default::default()
        };
        (app.store
            .insert_node(p, parent, role, NodeStatus::Done, content))
        .unwrap()
        .id
    };
    let root = node(None, Role::User, false);
    let reply = node(Some(root), Role::Assistant, false);
    let branch = node(Some(reply), Role::User, true);
    mode::mark_window_head(&app.store, branch, Default::default()).unwrap();
    let before = app.store.list_visible_nodes(p).unwrap();
    app.store.refuse_detaching();
    let mut events = app.events.subscribe();
    assert!(clear_window(&app, root).is_err());
    assert_eq!(app.store.window_epoch(root).unwrap(), 0);
    assert_eq!(app.store.list_visible_nodes(p).unwrap(), before);
    assert!(events.try_recv().is_err(), "nothing has happened");
}

#[test]
fn epoch_suffix_drops_everything_at_or_before_the_last_clear_boundary() {
    let mk = |id: NodeId, session_epoch: u32| Step {
        id,
        first: id,
        role: if id % 2 == 1 {
            Role::User
        } else {
            Role::Assistant
        },
        status: NodeStatus::Done,
        account_id: 1,
        session_epoch,
        has_session: false,
    };
    let chain = vec![mk(1, 0), mk(2, 0), mk(3, 1), mk(4, 1)];
    let ids = |v: &[Step]| v.iter().map(|n| n.id).collect::<Vec<_>>();
    assert_eq!(ids(epoch_suffix(&chain[..2], 0)), vec![1, 2]);
    assert_eq!(ids(epoch_suffix(&chain[..2], 1)), Vec::<NodeId>::new());
    assert_eq!(ids(epoch_suffix(&chain, 1)), vec![3, 4]);
    assert_eq!(ids(epoch_suffix(&chain, 2)), Vec::<NodeId>::new());
}
