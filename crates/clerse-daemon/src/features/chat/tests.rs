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
