use super::*;
use crate::control::permissions::Asks;
use crate::drivers::{AnySession, Folders, Purpose, Setup, script};
use crate::execution::pool::{Live, Parked, park};
use crate::execution::start::restore_attempt;
use crate::features::accounts::Cli;
use crate::features::agents::TurnAgents;
use crate::features::shells::Running;
use clerse_protocol::NodeContent;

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

#[tokio::test(start_paused = true)]
async fn a_delete_stops_the_turn_whose_window_could_not_be_read_at_its_start() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clerse.db");
    let store = crate::data::store::Store::open(&path).unwrap();
    let project = store.add_project("/tmp/unread", "demo").unwrap().id;
    let app = App::for_test(store);
    let node = |parent, role, status, content| {
        let n = (app.store).insert_node(project, parent, role, status, content);
        n.unwrap().id
    };
    let (done, plain) = (NodeStatus::Done, NodeContent::default);
    let chat = node(None, Role::User, done, plain());
    let reply = node(Some(chat), Role::Assistant, done, plain());
    let head = NodeContent {
        branch_head: true,
        ..Default::default()
    };
    let branch = node(Some(reply), Role::User, done, head);
    mode::mark_window_head(&app.store, branch, Default::default()).unwrap();
    let running = node(
        Some(branch),
        Role::Assistant,
        NodeStatus::Streaming,
        plain(),
    );
    let db = rusqlite::Connection::open(&path).unwrap();
    let parent = |to: &str| {
        let set = format!("UPDATE nodes SET parent_id = {to} WHERE id = {running}");
        db.execute_batch(&set).unwrap();
    };
    db.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA ignore_check_constraints = ON")
        .unwrap();
    parent("'x'");
    let slot = app.claim_turn(None, 1).unwrap();
    slot.writes(running);
    assert!(delete_branch(&app, branch).await.is_err());
    assert!(!app.store.is_hidden(branch).unwrap(), "it says so");

    parent(&branch.to_string());
    let turn = async {
        let stopped = slot.cancel.notified();
        let stopped = tokio::time::timeout(STOP_WAIT / 2, stopped).await;
        assert!(stopped.is_ok() && !app.store.is_hidden(branch).unwrap());
        drop(slot);
    };
    let (deleted, ()) = tokio::join!(delete_branch(&app, branch), turn);
    deleted.unwrap();
    assert!(app.store.is_hidden(branch).unwrap());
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
            match &ev.event {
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

#[tokio::test]
async fn archiving_ends_the_chats_process_and_none_of_a_chat_that_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("clerse.db");
    let store = crate::data::store::Store::open(&db).unwrap();
    let project = store.add_project("/tmp/unread", "demo").unwrap().id;
    let app = App::for_test(store);
    let parked = |pid| {
        let root = (app.store)
            .insert_node(
                project,
                None,
                Role::User,
                NodeStatus::Done,
                Default::default(),
            )
            .unwrap()
            .id;
        let (session, script) = script::session(pid);
        let whose = Parked {
            tip: root,
            project_id: project,
            chat_root: root,
            setup: Setup {
                cli: Cli {
                    account: 1,
                    driver: Default::default(),
                    bin: "claude".into(),
                    config_dir: None,
                },
                folders: Folders::unread("/tmp/unread".as_ref()),
                model: None,
                effort: None,
                purpose: Purpose::Chat {
                    mode: Default::default(),
                },
                chat_key: String::new(),
                agent_tools: None,
                figures: false,
                own_settings: true,
            },
        };
        let live = Live {
            session: AnySession::Script(Box::new(session)),
            running: Running::new(&app, project),
            agents: TurnAgents::new(project, root),
            asks: Asks::new(&app),
            woken: None,
        };
        park(&app, whose, live);
        (root, script)
    };
    let (archived, of_archived) = parked(1);
    let (unread, of_unread) = parked(2);
    let raw = rusqlite::Connection::open(&db).unwrap();
    let broken = "UPDATE nodes SET content_json = 'broken' WHERE id = ?1";
    raw.execute(broken, [unread]).unwrap();

    let archive = ChatPatch {
        title: None,
        tab_named: None,
        description: None,
        by: Author::Owner,
        collection: None,
        state: Some(ItemState::Archived),
        off_canvas: None,
    };
    update_chat(&app, archived, archive).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while of_archived.open() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the archived chat's session is dropped");
    let kept: Vec<_> = app.live.list().iter().map(|(_, tip, _)| *tip).collect();
    assert_eq!(kept, [unread]);
    assert!(of_unread.open());
}

#[tokio::test]
async fn nothing_changes_a_branch_before_its_restore_was_told_in_full() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let project = store.add_project("/tmp/restore", "demo").unwrap().id;
    let app = App::for_test(store);
    let node = |parent, role, content| {
        let n = (app.store).insert_node(project, parent, role, NodeStatus::Done, content);
        n.unwrap().id
    };
    let chat = node(None, Role::User, NodeContent::default());
    let reply = node(Some(chat), Role::Assistant, NodeContent::default());
    let head = NodeContent {
        branch_head: true,
        ..Default::default()
    };
    let branch = node(Some(reply), Role::User, head);
    mode::mark_window_head(&app.store, branch, Default::default()).unwrap();
    let output = clerse_protocol::ViewItem {
        kind: clerse_protocol::ViewKind::Output,
        title: "ls".into(),
        node_id: Some(branch),
        tool_use_id: Some("toolu_1".into()),
        path: None,
        text: None,
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    };
    let shown = clerse_protocol::ViewState::Open;
    (app.store)
        .insert_view(project, Some(branch), None, shown, output)
        .unwrap();
    delete_branch(&app, branch).await.unwrap();

    let mut heard = app.events.subscribe();
    let views = app.view_changes();
    let other = app.clone();
    let restore = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread().build();
        runtime.unwrap().block_on(restore_branch(&other, branch))
    });
    let created = async {
        while !matches!(
            &heard.recv().await.unwrap().1.event,
            Event::NodeCreated { .. }
        ) {}
    };
    tokio::time::timeout(STOP_WAIT, created).await.unwrap();
    let is_held = app.clear_changes.try_lock().is_err();
    drop(views);
    assert_eq!(restore.join().unwrap().unwrap().len(), 1);
    assert!(is_held, "its Views and saved prompts were not told yet");
}

#[tokio::test]
async fn an_undo_reads_no_message_of_another_chat() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clerse.db");
    let store = crate::data::store::Store::open(&path).unwrap();
    let project = store.add_project("/tmp/others", "demo").unwrap().id;
    let app = App::for_test(store);
    let node = |parent, role, content| {
        let n = (app.store).insert_node(project, parent, role, NodeStatus::Done, content);
        n.unwrap().id
    };
    let plain = NodeContent::default;
    let chat = node(None, Role::User, plain());
    let reply = node(Some(chat), Role::Assistant, plain());
    let head = NodeContent {
        branch_head: true,
        ..plain()
    };
    let branch = node(Some(reply), Role::User, head);
    mode::mark_window_head(&app.store, branch, Default::default()).unwrap();
    let other = node(None, Role::User, plain());
    let answer = node(Some(other), Role::Assistant, plain());
    delete_branch(&app, branch).await.unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE nodes SET content_json = '1' WHERE id IN (?1, ?2)",
            [other, answer],
        )
        .unwrap();
    assert!(app.store.get_node(answer).is_err(), "cannot be read");

    let back = restore_branch(&app, branch).await.unwrap();
    assert_eq!(back.iter().map(|n| n.id).collect::<Vec<_>>(), [branch]);
}

#[tokio::test]
async fn an_undo_brings_back_only_what_is_visible() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let project = store.add_project("/tmp/visible", "demo").unwrap().id;
    let app = App::for_test(store);
    let node = |parent, role, content| {
        let n = (app.store).insert_node(project, parent, role, NodeStatus::Done, content);
        n.unwrap().id
    };
    let plain = NodeContent::default;
    let head = || NodeContent {
        branch_head: true,
        ..plain()
    };
    let chat = node(None, Role::User, plain());
    let reply = node(Some(chat), Role::Assistant, plain());
    let branch = node(Some(reply), Role::User, head());
    let answer = node(Some(branch), Role::Assistant, plain());
    let inner = node(Some(answer), Role::User, head());
    node(Some(inner), Role::Assistant, plain());
    let again = NodeContent {
        resend_of: Some(branch),
        ..head()
    };
    let retry = node(Some(reply), Role::User, again);
    let retried = node(Some(retry), Role::Assistant, plain());
    let last = node(Some(answer), Role::User, plain());
    for head in [branch, inner] {
        mode::mark_window_head(&app.store, head, Default::default()).unwrap();
    }
    let output = serde_json::from_value(serde_json::json!({
        "kind": "output", "title": "ls", "node_id": inner, "tool_use_id": "toolu_1"
    }));
    let open = clerse_protocol::ViewState::Open;
    (app.store)
        .insert_view(project, Some(chat), None, open, output.unwrap())
        .unwrap();
    let ids = |back: Vec<Node>| back.iter().map(|n| n.id).collect::<Vec<_>>();

    delete_branch(&app, inner).await.unwrap();
    delete_branch(&app, branch).await.unwrap();
    let mut heard = app.events.subscribe();
    let mut created_and_views = || {
        let (mut created, mut views) = (vec![], 0);
        while let Ok((_, sent)) = heard.try_recv() {
            match &sent.event {
                Event::NodeCreated { node } => created.push(node.id),
                Event::ViewUpdated { .. } => views += 1,
                _ => {}
            }
        }
        (created, views)
    };
    let back = ids(restore_branch(&app, branch).await.unwrap());
    assert_eq!(back, [branch, answer, last, retry, retried]);
    assert_eq!(created_and_views(), (back, 1));

    delete_branch(&app, branch).await.unwrap();
    created_and_views();
    let hidden = ids(restore_branch(&app, inner).await.unwrap());
    assert!(hidden.is_empty(), "the message above it is deleted");
    assert_eq!(created_and_views(), (vec![], 1));
}
