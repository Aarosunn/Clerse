use super::*;
use crate::execution::pool::Pool;
use crate::features::transcripts::tests::test_store;
use clerse_protocol::{NodeContent, NodeStatus, Role};
use std::task::{Context, Poll, Waker};

fn chat() -> (tempfile::TempDir, Arc<App>, [NodeId; 2]) {
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(test_store(dir.path()));
    let project = app.store.add_project("/tmp/wipes", "demo").unwrap().id;
    let node = |parent, role| {
        let content = NodeContent::default();
        let node = (app.store).insert_node(project, parent, role, NodeStatus::Done, content);
        node.unwrap().id
    };
    let head = node(None, Role::User);
    let reply = node(Some(head), Role::Assistant);
    (dir, app, [head, reply])
}

#[test]
fn undo_is_refused_while_a_reply_starts_in_the_new_chat() {
    let (_dir, app, [head, _]) = chat();
    let Wiped { wipe_id, heir_id } = wipe(&app, head).unwrap();
    let slot = app.claim_turn(Some(heir_id), 1).unwrap();
    assert_eq!(unwipe(&app, wipe_id).unwrap_err().code, ErrorCode::Busy);
    assert_eq!(list(&app).unwrap().len(), 1);
    drop(slot);
    unwipe(&app, wipe_id).unwrap();
    assert_eq!(list(&app).unwrap(), []);
}

#[test]
fn a_wipe_waits_until_the_process_of_the_last_reply_is_at_rest() {
    let (_dir, app, [head, reply]) = chat();
    let settling = Pool::settling(&app, reply);
    let mut looks = Box::pin(look(app, head));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(matches!(looks.as_mut().poll(&mut cx), Poll::Pending));
    drop(settling);
    let runtime = tokio::runtime::Builder::new_current_thread().build();
    runtime.unwrap().block_on(looks).unwrap();
}
