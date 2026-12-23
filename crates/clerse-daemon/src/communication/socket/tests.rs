use super::*;
use std::time::Duration;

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
    let mut sub = Sub::default();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    // Request `method`, done but not written yet.
    let mut late = async |method: &str| {
        let request = json!({"id": 1, "method": method, "params": {"node_id": asked}});
        let request = serde_json::from_value(request).unwrap();
        let before = app.undo_order.lock().await;
        assert_eq!(answer(&app, request, &mut sub, &tx), None, "it waits");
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

/// While it is there, nothing that changes a workspace or a window goes on.
struct Held {
    _until: std::sync::mpsc::Sender<()>,
}

fn hold(app: &Arc<App>) -> Held {
    let (until, dropped) = std::sync::mpsc::channel();
    let (tell, held) = std::sync::mpsc::channel();
    let app = app.clone();
    std::thread::spawn(move || {
        let _windows = app.clear_changes();
        let _workspaces = app.workspace_changes();
        tell.send(()).unwrap();
        let _ = dropped.recv();
    });
    held.recv().unwrap();
    Held { _until: until }
}

struct Client {
    lines: tokio::io::Lines<BufReader<OwnedReadHalf>>,
    wr: OwnedWriteHalf,
}

impl Client {
    fn of(app: &Arc<App>) -> Self {
        let (client, server) = UnixStream::pair().unwrap();
        app.spawn(serve(app.clone(), server));
        let (rd, wr) = client.into_split();
        let lines = BufReader::new(rd).lines();
        Self { lines, wr }
    }

    async fn ask(&mut self, id: u64, method: &str, params: Value) {
        let line = json!({"id": id, "method": method, "params": params});
        let line = format!("{line}\n");
        self.wr.write_all(line.as_bytes()).await.unwrap();
    }

    /// The id of the next answer ("no" before that of a refusal), or the name of the next event.
    async fn next(&mut self) -> String {
        let line = tokio::time::timeout(LONG, self.lines.next_line()).await;
        let line = line.expect("in time").unwrap().expect("it is served");
        let line: Value = serde_json::from_str(&line).unwrap();
        let no = line.get("error").map_or("", |_| "no ");
        match line["event"].as_str() {
            Some(event) => event.to_owned(),
            None => format!("{no}{}", line["id"]),
        }
    }
}

/// A workspace, and in it a chat with its reply.
fn chat_in(app: &App) -> (ProjectId, NodeId, NodeId) {
    use clerse_protocol::{NodeStatus, Role};
    let project = app.store.add_project("/p", "p").unwrap().id;
    let add = |parent, role| {
        let (done, empty) = (NodeStatus::Done, Default::default());
        let node = (app.store).insert_node(project, parent, role, done, empty);
        node.unwrap().id
    };
    let message = add(None, Role::User);
    (project, message, add(Some(message), Role::Assistant))
}

/// An app with a workspace, and in it a chat with its reply.
fn with_chat(dir: &tempfile::TempDir) -> (Arc<App>, ProjectId, NodeId, NodeId) {
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let app = App::for_test(store);
    let (project, message, reply) = chat_in(&app);
    (app, project, message, reply)
}

/// Asks to run a command, and gives the id of the request.
fn asks(app: &Arc<App>, asks: &mut permissions::Asks, project: ProjectId, reply: NodeId) -> String {
    let ask = permissions::Ask {
        id: crate::drivers::event::AskId::next(),
        driver: Default::default(),
        agent_id: None,
        started_by: None,
        tool_use_id: None,
        tool_name: "Bash".into(),
        kind: clerse_protocol::ToolKind::Command,
        input: json!({"command": "ls"}),
        files: vec![],
        details: vec![],
        description: None,
        decision_reason: None,
        ask_rule: None,
        allow: clerse_protocol::Allow::Always,
        mode: Default::default(),
        outlives: false,
    };
    asks.ask(project, reply, ask);
    app.perms.pending()[0].request_id.clone()
}

/// Two slow calls stopped the daemon for every window, its Stop and its permission cards too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_and_an_answer_get_through_while_other_calls_are_slow() {
    let dir = tempfile::tempdir().unwrap();
    let (app, project, message, reply) = with_chat(&dir);
    let slot = app.claim_turn(Some(message), 1).unwrap();
    slot.writes(reply);
    let mut session = permissions::Asks::new(&app);
    let request = asks(&app, &mut session, project, reply);
    let held = hold(&app);
    for _ in 0..2 {
        let app_c = app.clone();
        app.spawn(async move { drop(app_c.clear_changes()) }); // turns that end now
    }
    let slow = json!({"project_id": project, "state": "active"});
    let mut clients = [Client::of(&app), Client::of(&app), Client::of(&app)];
    for client in &mut clients[..2] {
        client.ask(1, "project.update", slow.clone()).await;
    }
    clients[2].ask(1, "project.list", json!({})).await;
    assert_eq!(clients[2].next().await, "1", "another window goes on");

    let [first, ..] = &mut clients;
    first.ask(2, "turn.cancel", json!({"node_id": reply})).await;
    let stopped = tokio::time::timeout(LONG, slot.cancel.notified()).await;
    stopped.expect("the Stop does not wait");
    assert_eq!(first.next().await, "2");
    let yes = json!({"request_id": request, "decision": "allow"});
    first.ask(3, "permission.respond", yes).await;
    assert_eq!(first.next().await, "3");
    let decided = tokio::time::timeout(LONG, session.decided()).await;
    assert!(decided.unwrap().unwrap().verdict.unwrap().is_yes());
    drop(held);
    assert_eq!(first.next().await, "1");
}

async fn is_stopped(slot: &crate::TurnSlot) -> bool {
    let stopped = slot.cancel.notified();
    tokio::time::timeout(Duration::ZERO, stopped).await.is_ok()
}

/// A Stop behind slow calls ends what runs, and what those start. A turn that another client has
/// started there meanwhile is none of its business.
#[tokio::test]
async fn a_stop_ends_what_the_calls_before_it_start_and_no_later_turn() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, message, reply) = with_chat(&dir);
    let (_, other_message, other_reply) = chat_in(&app);
    let runs = |head, reply| {
        let slot = app.claim_turn(Some(head), 9).unwrap();
        slot.writes(reply);
        slot
    };
    let started = [Started::Reply(reply), Started::Reply(other_reply)];

    let (ours, others) = (runs(message, reply), runs(other_message, other_reply));
    stop_started(&app, Some(message), &started).unwrap();
    assert!(
        is_stopped(&ours).await && !is_stopped(&others).await,
        "its window's"
    );
    stop_started(&app, None, &started).unwrap();
    assert!(
        is_stopped(&ours).await && is_stopped(&others).await,
        "or all"
    );
    stop_started(&app, Some(message), &started[1..]).unwrap();
    assert!(
        !is_stopped(&ours).await,
        "none of those before it has started this one"
    );
}

/// Over the socket: the Stop acts at once, is answered once in its place, and spares a later turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_behind_a_send_acts_at_once_and_spares_the_turn_of_another_client() {
    let dir = tempfile::tempdir().unwrap();
    let (app, project, message, reply) = with_chat(&dir);
    let runs = |app: &Arc<App>| {
        let slot = app.claim_turn(Some(message), 1).unwrap();
        slot.writes(reply);
        slot
    };
    let slot = runs(&app);
    let held = hold(&app);
    let mut client = Client::of(&app);
    let slow = json!({"project_id": project, "state": "active"});
    client.ask(1, "project.update", slow).await;
    // It starts none, but it could.
    let send = json!({"node_id": 99, "prompt": "go on"});
    client.ask(2, "turn.send", send).await;
    let stop = json!({"node_id": reply});
    client.ask(3, "turn.cancel", stop).await;
    client.ask(4, "project.list", json!({})).await;
    let stopped = tokio::time::timeout(LONG, slot.cancel.notified()).await;
    stopped.expect("at once");
    drop(slot);
    let later = runs(&app); // of another client
    drop(held);
    for id in ["1", "no 2", "3", "4"] {
        assert_eq!(client.next().await, id, "each is answered once");
    }
    assert!(!is_stopped(&later).await, "it was sent after the Stop");
}

/// A client takes the events after an answer as newer than it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn calls_are_done_in_order_and_each_answer_is_before_the_events_since() {
    let dir = tempfile::tempdir().unwrap();
    let (app, project, message, reply) = with_chat(&dir);
    let mut session = permissions::Asks::new(&app);
    let request = asks(&app, &mut session, project, reply);
    let mut client = Client::of(&app);
    client.ask(1, "project.list", json!({})).await;
    assert_eq!(client.next().await, "1");
    let held = hold(&app);
    for (id, state) in [(2, "archived"), (3, "active")] {
        let change = json!({"project_id": project, "state": state});
        client.ask(id, "project.update", change).await;
    }
    // The answer is for the mode that was set before it.
    let mode = json!({"node_id": message, "mode": "auto"});
    client.ask(4, "chat.set_mode", mode).await;
    let yes = json!({"request_id": request, "decision": "allow"});
    client.ask(5, "permission.respond", yes).await;
    client.ask(6, "aside.cancel", json!({"aside_id": 99})).await;
    assert_eq!(client.next().await, "6", "all are read by now");
    app.emit(NO_PROJECT, piece("meanwhile".into()));
    drop(held);
    let mut said = vec![];
    while said.last().is_none_or(|s| s != "5") {
        said.push(client.next().await);
    }
    let changed = "project_updated";
    let want = ["2", "assistant_delta", changed, "3", changed, "4", "5"];
    assert_eq!(said, want);
}

/// The user says no to the folder's settings, or changes the login, and then allows an agent: it had
/// started with what was there before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_answer_waits_for_what_was_refused_or_changed_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let (app, project, _, reply) = with_chat(&dir);
    let mut client = Client::of(&app);
    for (method, params) in [
        (
            "folder.answer",
            json!({"project_id": project, "claude": "no"}),
        ),
        ("account.update", json!({"account_id": 1, "name": "other"})),
    ] {
        let mut session = permissions::Asks::new(&app);
        let request = asks(&app, &mut session, project, reply);
        let held = hold(&app);
        let slow = json!({"project_id": project, "state": "active"});
        client.ask(1, "project.update", slow).await;
        client.ask(2, method, params).await;
        let yes = json!({"request_id": request, "decision": "allow"});
        client.ask(3, "permission.respond", yes).await;
        client.ask(4, "aside.cancel", json!({"aside_id": 99})).await;
        assert_eq!(client.next().await, "4", "{method}: all are read by now");
        assert_eq!(app.perms.pending().len(), 1, "{method}");
        drop(held);
        let mut answers = vec![];
        while answers.len() < 3 {
            let said = client.next().await;
            if let Some(id) = said
                .split(' ')
                .next_back()
                .and_then(|id| id.parse::<u64>().ok())
            {
                answers.push(id);
            }
        }
        assert_eq!(answers, [1, 2, 3], "{method}");
        assert!(app.perms.pending().is_empty(), "{method}");
    }
}
