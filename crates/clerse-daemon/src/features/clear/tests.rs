use super::*;
use crate::features::chat::{BranchAt, create_branch};
use crate::features::transcripts::tests::test_store;
use clerse_protocol::{NodeContent, ProjectId, Role};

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

fn done(
    app: &App,
    project: ProjectId,
    parent: Option<NodeId>,
    role: Role,
    content: NodeContent,
) -> NodeId {
    (app.store)
        .insert_node(project, parent, role, NodeStatus::Done, content)
        .unwrap()
        .id
}

#[test]
fn a_clear_reads_no_message_of_another_chat() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(test_store(dir.path()));
    let p = app.store.add_project("/tmp/others", "demo").unwrap().id;
    let plain = NodeContent::default;
    let root = done(&app, p, None, Role::User, plain());
    let reply = done(&app, p, Some(root), Role::Assistant, plain());
    let head = NodeContent {
        branch_head: true,
        ..plain()
    };
    let branch = done(&app, p, Some(reply), Role::User, head);
    mode::mark_window_head(&app.store, branch, Default::default()).unwrap();
    let other = done(&app, p, None, Role::User, plain());
    let answer = done(&app, p, Some(other), Role::Assistant, plain());
    rusqlite::Connection::open(dir.path().join("sweep.db"))
        .unwrap()
        .execute(
            "UPDATE nodes SET content_json = '1' WHERE id IN (?1, ?2)",
            [other, answer],
        )
        .unwrap();
    assert!(app.store.get_node(answer).is_err(), "cannot be read");

    assert_eq!(clear_window(&app, root).unwrap().session_epoch, 1);
    let branch = app.store.get_node(branch).unwrap().unwrap();
    assert_eq!(branch.content.detached_from, Some(root));
}

#[test]
fn a_clear_cuts_loose_every_branch_at_its_messages() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(test_store(dir.path()));
    let p = app.store.add_project("/tmp/loose", "demo").unwrap().id;
    let plain = NodeContent::default;
    let branch_at = |message| {
        let at = BranchAt::Message(message);
        let made = create_branch(&app, p, at, Default::default(), None).unwrap();
        assert_eq!(made.content.branch_of, Some(message));
        made.id
    };
    let cut_from = |branch| {
        let branch = app.store.get_node(branch).unwrap().unwrap();
        assert_eq!(branch.parent_id, None);
        branch.content.detached_from
    };

    let root = done(&app, p, None, Role::User, plain());
    let reply = done(&app, p, Some(root), Role::Assistant, plain());
    let at_first = branch_at(root);
    clear_window(&app, root).unwrap();
    assert_eq!(cut_from(at_first), Some(root), "at a chat's first message");

    let afresh = NodeContent {
        session_epoch: 1,
        ..plain()
    };
    let next = done(&app, p, Some(reply), Role::User, afresh);
    let after_clear = branch_at(next);
    clear_window(&app, root).unwrap();
    let cut = cut_from(after_clear);
    assert_eq!(cut, Some(root), "at the first message after a clear");

    for cut_loose_alone in [false, true] {
        let chat = done(&app, p, None, Role::User, plain());
        let answer = done(&app, p, Some(chat), Role::Assistant, plain());
        let head = NodeContent {
            branch_head: true,
            ..plain()
        };
        let branch = done(&app, p, Some(answer), Role::User, head);
        mode::mark_window_head(&app.store, branch, Default::default()).unwrap();
        let beside = branch_at(branch);
        if cut_loose_alone {
            app.store.soft_delete_node(beside).unwrap();
            clear_window(&app, chat).unwrap();
            app.store.restore_node(beside).unwrap();
            assert_eq!(cut_from(branch), Some(chat));
        }
        clear_window(&app, branch).unwrap();
        let cut = cut_from(beside);
        assert_eq!(cut, Some(branch), "cut loose alone: {cut_loose_alone}");
    }
}

#[test]
fn a_clear_leaves_a_deleted_branch() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(test_store(dir.path()));
    let p = app.store.add_project("/tmp/deleted", "demo").unwrap().id;
    let plain = NodeContent::default;
    let root = done(&app, p, None, Role::User, plain());
    let reply = done(&app, p, Some(root), Role::Assistant, plain());
    let head = NodeContent {
        branch_head: true,
        ..plain()
    };
    let branch = done(&app, p, Some(reply), Role::User, head);
    mode::mark_window_head(&app.store, branch, Default::default()).unwrap();
    app.store.soft_delete_node(branch).unwrap();

    let mut events = app.events.subscribe();
    clear_window(&app, root).unwrap();
    let told: Vec<Event> = std::iter::from_fn(|| events.try_recv().ok())
        .map(|(_, sent)| sent.event.clone())
        .collect();
    assert!(matches!(told[..], [Event::ChatCleared { .. }]), "{told:?}");
    let branch = app.store.get_node(branch).unwrap().unwrap();
    assert_eq!(branch.parent_id, Some(reply));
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
