use super::*;

/// Review fix 4: an event tagged `NO_PROJECT` reaches every connection, subscribed or not,
/// whatever the event; nothing else reaches one that has not subscribed.
#[test]
fn a_no_project_event_reaches_every_connection_and_nothing_else_an_unsubscribed_one() {
    let any = Event::NodeDeleted { node_id: 1 };
    assert!(forwards(None, NO_PROJECT, &any));
    assert!(forwards(Some(5), NO_PROJECT, &any));
    assert!(!forwards(None, 5, &any));
    assert!(forwards(Some(5), 5, &any));
    assert!(!forwards(Some(5), 6, &any));
}

/// An app that serves one connection, whose other end this gives.
fn served(dir: &tempfile::TempDir) -> (Arc<App>, UnixStream, tokio::task::JoinHandle<()>) {
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let app = App::for_test(store);
    let (client, server) = UnixStream::pair().unwrap();
    let serving = tokio::spawn(serve(app.clone(), server));
    (app, client, serving)
}

fn piece(text: String) -> Event {
    Event::AssistantDelta {
        node_id: 1,
        text,
        offset: None,
    }
}

const LONG: std::time::Duration = std::time::Duration::from_secs(20);

/// It got the later events with nothing to tell that some were missing, a permission card's
/// among them.
#[tokio::test]
async fn a_client_that_missed_events_is_disconnected_and_gets_none_after_them() {
    use tokio::io::AsyncReadExt;
    let dir = tempfile::tempdir().unwrap();
    for (events, stays) in [(EVENTS_KEPT, true), (EVENTS_KEPT + 1, false)] {
        let (app, mut client, serving) = served(&dir);
        client.write_all(b"{\"id\":1}\n").await.unwrap();
        let mut answer = [0; 1024];
        assert!(client.read(&mut answer).await.unwrap() > 0, "it listens");
        // This test's thread serves too: nothing is read between these.
        for i in 0..events {
            app.emit(NO_PROJECT, piece(format!("{i};")));
        }
        let mut lines = BufReader::new(client).lines();
        if stays {
            for _ in 0..events {
                lines.next_line().await.unwrap().expect("each of them");
            }
            assert!(!serving.is_finished());
            continue;
        }
        assert_eq!(lines.next_line().await.unwrap(), None);
        tokio::time::timeout(LONG, serving).await.unwrap().unwrap();
    }
}

/// Nothing looked at the events while a write waited for the client, so one that never reads
/// held up to [`EVENTS_KEPT`] of them, each as long as a reply, for as long as it lived.
#[tokio::test]
async fn a_client_that_never_reads_is_disconnected_once_it_missed_an_event() {
    let dir = tempfile::tempdir().unwrap();
    let (app, client, serving) = served(&dir);
    tokio::task::yield_now().await; // it listens
    // More than a socket takes: the write of the first is stuck.
    app.emit(NO_PROJECT, piece("x".repeat(4 << 20)));
    for _ in 0..EVENTS_KEPT {
        tokio::task::yield_now().await;
        assert!(!serving.is_finished(), "nothing is missed yet");
        app.emit(NO_PROJECT, piece("y".into()));
    }
    app.emit(NO_PROJECT, piece("y".into()));
    tokio::time::timeout(LONG, serving).await.unwrap().unwrap();
    assert_eq!(app.events.receiver_count(), 0, "nothing is held for it");
    drop(client);
}

/// As a list of nodes and a `Value` of it, the answer took ten times its own size to make.
#[test]
fn the_answer_to_node_list_needs_little_more_than_its_own_size() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let project = store.add_project("/p", "p").unwrap().id;
    for i in 0..300 {
        let content = clerse_protocol::NodeContent {
            text: format!("{i} {}", "word ".repeat(300)),
            ..Default::default()
        };
        let (role, done) = (
            clerse_protocol::Role::User,
            clerse_protocol::NodeStatus::Done,
        );
        store
            .insert_node(project, None, role, done, content)
            .unwrap();
    }
    let app = App::for_test(store);
    let (line, peak) = crate::memory::counted::peak(|| node_list(&app, 7, project).unwrap());
    let answer: Response = serde_json::from_str(&line).unwrap();
    let want = serde_json::to_value(app.store.list_visible_nodes(project).unwrap()).unwrap();
    assert_eq!((answer.id, answer.outcome), (7, Outcome::Result(want)));
    // A string that grows doubles: at the worst the old and the new one are there together.
    assert!(peak < 3 * line.len() + 100_000, "{} -> {peak}", line.len());
    assert_eq!(
        node_list(&app, 7, 99).unwrap_err().code,
        clerse_protocol::ErrorCode::NotFound
    );
}

/// A restore that had to wait is answered after the events since, which the client has by then: with
/// the message as it was, a deleted branch came back in the app.
#[tokio::test]
async fn a_late_answer_says_what_is_so_when_it_is_written() {
    use clerse_protocol::{NodeContent, NodeStatus, Role};
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let project = store.add_project("/p", "p").unwrap().id;
    let add = |parent, role, resend_of| {
        let content = NodeContent {
            resend_of,
            ..Default::default()
        };
        let node = store.insert_node(project, parent, role, NodeStatus::Done, content);
        node.unwrap().id
    };
    let root = add(None, Role::User, None);
    let reply = add(Some(root), Role::Assistant, None);
    let asked = add(Some(reply), Role::User, None);
    let again = add(Some(reply), Role::User, Some(asked));
    let app = App::for_test(store);
    let mut sub = Sub {
        project: None,
        canvases_seen: HashMap::new(),
        stop: false,
        rx: None,
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    // Request `method`, done but not written yet.
    let mut late = async |method: &str| {
        let line = format!(r#"{{"id":1,"method":"{method}","params":{{"node_id":{asked}}}}}"#);
        let before = app.undo_order.lock().await;
        assert_eq!(handle_line(&app, &line, &mut sub, &tx), None, "it waits");
        drop(before);
        rx.recv().await.unwrap()
    };
    let result =
        |late: Late| -> Value { serde_json::from_str::<Value>(&late()).unwrap()["result"].take() };
    let restored = late("turn.restore").await;
    assert_eq!(result(restored)["id"], asked);

    let restored = late("turn.restore").await;
    start::restore_attempt(&app, again).await.unwrap();
    assert_eq!(result(restored)["content"]["replaced"], true);

    let restored = late("turn.restore").await;
    chat::delete_branch(&app, asked).await.unwrap();
    assert_eq!(result(restored), Value::Null);

    let restored = late("node.restore").await;
    assert_eq!(result(restored).as_array().unwrap().len(), 2);
    chat::delete_branch(&app, asked).await.unwrap();
    let restored = late("node.restore").await;
    chat::delete_branch(&app, asked).await.unwrap();
    assert_eq!(result(restored), serde_json::json!([]));
}

#[tokio::test]
async fn panicking_async_request_still_answers_with_internal_error() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let app = App::for_test(store);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();

    spawn_async_response(&app, 99, &tx, async {
        panic!("simulated handler panic");
    });

    let line = rx.recv().await.expect("must answer panicking request")();
    let resp: Response = serde_json::from_str(&line).unwrap();
    assert_eq!(resp.id, 99);
    match resp.outcome {
        Outcome::Error(e) => assert_eq!(e.code, clerse_protocol::ErrorCode::Internal),
        Outcome::Result(v) => panic!("expected Internal error, got {v:?}"),
    }
}

#[tokio::test]
async fn shutting_down_app_tasks_aborts_in_flight_async_request_handler() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let app = App::for_test(store);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let (dropped_tx, dropped_rx) = tokio::sync::oneshot::channel();

    struct OnDrop(Option<tokio::sync::oneshot::Sender<()>>);
    impl Drop for OnDrop {
        fn drop(&mut self) {
            if let Some(tx) = self.0.take() {
                let _ = tx.send(());
            }
        }
    }

    spawn_async_response(&app, 100, &tx, async move {
        let _guard = OnDrop(Some(dropped_tx));
        let _ = started_tx.send(());
        std::future::pending::<Result<Value, RpcError>>().await
    });

    started_rx.await.expect("handler must start");
    let mut tasks = std::mem::take(&mut *app.tasks.lock().unwrap());
    tasks.shutdown().await;

    tokio::time::timeout(std::time::Duration::from_secs(2), dropped_rx)
        .await
        .expect("in-flight async handler must be aborted when App.tasks shuts down")
        .expect("drop guard must signal");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_returns_only_after_an_in_flight_async_handler_is_gone() {
    // R-B3: `Handle::shutdown` flushes the store right after `tasks.shutdown()`. A handler in
    // a synchronous store write when shutdown starts must have finished it (and been
    // dropped) by then, not still be writing SQLite beside that flush.
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let app = App::for_test(store);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let wrote = Arc::new(AtomicBool::new(false));
    let flag = wrote.clone();
    spawn_async_response(&app, 101, &tx, async move {
        let _ = started_tx.send(());
        // Stands in for a synchronous store write (no await point: abort can't cut it).
        std::thread::sleep(std::time::Duration::from_millis(300));
        flag.store(true, Ordering::SeqCst);
        std::future::pending::<Result<Value, RpcError>>().await
    });
    started_rx.await.expect("handler must start");
    let mut tasks = std::mem::take(&mut *app.tasks.lock().unwrap());
    tasks.shutdown().await;
    assert!(
        wrote.load(Ordering::SeqCst),
        "shutdown returned while the handler was still writing"
    );
}
