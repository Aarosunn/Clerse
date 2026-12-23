use super::*;
use crate::execution::start::restore_attempt;
use clerse_protocol::NodeContent;

/// Undo and then redo, pressed while the turn still runs: the undo has to stop it first.
#[tokio::test]
async fn the_later_of_two_undo_steps_holds_though_the_first_had_to_wait() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let project = store.add_project("/tmp/undo", "demo").unwrap().id;
    let app = App::for_test(store);
    let node = |parent, role, content| {
        let n = (app.store).insert_node(project, parent, role, NodeStatus::Done, content);
        n.unwrap().id
    };
    let chat = node(None, Role::User, NodeContent::default());
    let reply = node(Some(chat), Role::Assistant, NodeContent::default());

    let message = node(Some(reply), Role::User, NodeContent::default());
    let again = NodeContent {
        resend_of: Some(message),
        ..Default::default()
    };
    let retry = node(Some(reply), Role::User, again);
    let runs = app.claim_turn(Some(chat), 1).unwrap();
    let (undo, redo) = (restore_attempt(&app, message), restore_attempt(&app, retry));
    let (undone, redone, ()) = tokio::join!(undo, redo, async { drop(runs) });
    assert!(undone.is_ok() && redone.is_ok());
    assert_eq!(app.store.standing(message).unwrap(), retry);

    let head = NodeContent {
        branch_head: true,
        ..Default::default()
    };
    let branch = node(Some(reply), Role::User, head);
    mode::mark_window_head(&app.store, branch, Default::default()).unwrap();
    let runs = app.claim_turn(Some(branch), 1).unwrap();
    let (undo, redo) = (delete_branch(&app, branch), restore_branch(&app, branch));
    let (undone, redone, ()) = tokio::join!(undo, redo, async { drop(runs) });
    assert!(undone.is_ok());
    assert_eq!(redone.unwrap().len(), 1, "it came back");
    assert!(!app.store.is_hidden(branch).unwrap());
}

fn renamed(app: &Arc<App>, node_id: NodeId, title: &str) -> Result<Node, RpcError> {
    let patch = ChatPatch {
        title: Some(title.into()),
        tab_named: None,
        description: None,
        by: Author::Owner,
        collection: None,
        state: None,
        off_canvas: None,
    };
    update_chat(app, node_id, patch)
}

/// A branch is renamed and deleted at once. Whichever is first, no app hears of the branch after it
/// heard that it went: it would show it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_deleted_branch_is_not_heard_of_again_by_its_rename() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let project = store.add_project("/tmp/rename", "demo").unwrap().id;
    let app = App::for_test(store);
    let node = |parent, role, content| {
        let n = (app.store).insert_node(project, parent, role, NodeStatus::Done, content);
        n.unwrap().id
    };
    let chat = node(None, Role::User, NodeContent::default());
    let reply = node(Some(chat), Role::Assistant, NodeContent::default());
    let mut heard = app.events.subscribe();
    let mut renames_after_delete = 0;
    for _ in 0..200 {
        let head = NodeContent {
            branch_head: true,
            ..Default::default()
        };
        let branch = node(Some(reply), Role::User, head);
        mode::mark_window_head(&app.store, branch, Default::default()).unwrap();
        let start = Arc::new(std::sync::Barrier::new(2));
        let (other, go) = (app.clone(), start.clone());
        let rename = std::thread::spawn(move || {
            go.wait();
            renamed(&other, branch, "At once")
        });
        start.wait();
        delete_branch(&app, branch).await.unwrap();
        let _either = rename.join().unwrap();
        let late = renamed(&app, branch, "Too late").unwrap_err();
        assert_eq!(late.code, clerse_protocol::ErrorCode::NotFound);

        let mut gone = false;
        while let Ok((_, ev)) = heard.try_recv() {
            match &*ev {
                Event::NodeDeleted { node_id } if *node_id == branch => gone = true,
                Event::NodeUpdated { node } if node.id == branch => {
                    renames_after_delete += usize::from(gone);
                }
                _ => {}
            }
        }
        assert!(gone);
    }
    assert_eq!(renames_after_delete, 0);
}
