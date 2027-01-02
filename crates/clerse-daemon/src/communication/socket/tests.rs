use super::*;
use crate::data::store::{FirstRepos, Starts};
use crate::execution::pool;
use clerse_protocol::EndReason;
use std::time::Duration;

mod inbox;
mod newer;
mod slow;

#[test]
fn a_no_project_event_reaches_every_connection_and_nothing_else_an_unsubscribed_one() {
    let any = Event::NodeDeleted { node_id: 1 };
    assert!(forwards(None, NO_PROJECT, &any));
    assert!(forwards(Some(5), NO_PROJECT, &any));
    assert!(!forwards(None, 5, &any));
    assert!(forwards(Some(5), 5, &any));
    assert!(!forwards(Some(5), 6, &any));
}

#[test]
fn a_free_terminal_at_no_finite_place_is_refused() {
    use clerse_protocol::{FreeCard, FreeWindow, ViewPlace, ViewsWindow};
    let layout = |window: ViewPlace, card: ViewPlace| CanvasLayout {
        free: vec![FreeWindow {
            id: 1,
            place: window,
            minimised: false,
            shown: 1,
            tabs: vec![ViewsWindow {
                id: 1,
                ..Default::default()
            }],
        }],
        free_cards: vec![FreeCard {
            terminal: 3,
            place: card,
        }],
        ..Default::default()
    };
    let (x, y, w, h) = (-7.5, 0., 300., 200.);
    let fine = ViewPlace { x, y, w, h };
    assert!(check_layout(&layout(fine, fine)).is_ok());
    for n in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for wrong in [
            ViewPlace { x: n, ..fine },
            ViewPlace { y: n, ..fine },
            ViewPlace { w: n, ..fine },
            ViewPlace { h: n, ..fine },
        ] {
            for layout in [layout(wrong, fine), layout(fine, wrong)] {
                let refused = check_layout(&layout);
                assert!(refused.is_err(), "{wrong:?} was taken");
            }
        }
    }
}

fn served(dir: &tempfile::TempDir) -> (Arc<App>, UnixStream, tokio::task::JoinHandle<()>) {
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let app = App::for_test(store);
    let (client, server) = UnixStream::pair().unwrap();
    let serving = tokio::spawn(serve_opened(app.clone(), server));
    (app, client, serving)
}

const FIRST: &str = r#"{"id": 0, "method": "daemon.version", "params": {}}"#;

async fn serve_opened(app: Arc<App>, stream: UnixStream) {
    let (rd, wr) = stream.into_split();
    serve_open(app, BufReader::new(rd), wr, FIRST).await;
}

fn piece(text: String) -> Event {
    Event::AssistantDelta {
        node_id: 1,
        text,
        offset: None,
    }
}

const LONG: std::time::Duration = std::time::Duration::from_secs(20);

#[tokio::test]
async fn a_client_that_missed_events_is_disconnected_and_gets_none_after_them() {
    use tokio::io::AsyncReadExt;
    let dir = tempfile::tempdir().unwrap();
    for (events, stays) in [(EVENTS_KEPT, true), (EVENTS_KEPT + 1, false)] {
        let (app, mut client, serving) = served(&dir);
        let mut answer = [0; 1024];
        assert!(client.read(&mut answer).await.unwrap() > 0, "it listens");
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

#[tokio::test]
async fn a_client_that_never_reads_is_disconnected_once_it_missed_an_event() {
    let dir = tempfile::tempdir().unwrap();
    let (app, client, serving) = served(&dir);
    tokio::task::yield_now().await;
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
    assert!(peak < 3 * line.len() + 100_000, "{} -> {peak}", line.len());
    assert_eq!(
        node_list(&app, 7, 99).unwrap_err().code,
        clerse_protocol::ErrorCode::NotFound
    );
}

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
    let mut late = async |method: &str| {
        let request = json!({"id": 1, "method": method, "params": {"node_id": asked}});
        let request = serde_json::from_value(request).unwrap();
        let before = app.undo_order.lock().await;
        assert_eq!(answer(&app, request, &mut sub, &tx), None, "it waits");
        drop(before);
        rx.recv().await.unwrap()
    };
    let result =
        |late: Late| -> Value { serde_json::to_value(late().unwrap()).unwrap()["result"].take() };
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
async fn a_slow_list_of_sessions_holds_up_no_call_and_leaves_out_a_chat_begun_meanwhile() {
    const OURS: &str = "11111111-1111-4111-8111-111111111111";
    const THEIRS: &str = "22222222-2222-4222-8222-222222222222";
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let projects = dir.path().canonicalize().unwrap().join("projects");
    let app = Arc::new(App {
        transcripts_dir: projects.clone(),
        ..App::idle_for_test(store)
    });
    let (project, _, reply) = chat_in(&app);
    std::fs::create_dir_all(projects.join("-p")).unwrap();
    let row = json!({"type": "user", "timestamp": "2026-12-25T10:00:00.000Z",
        "message": {"role": "user", "content": "Hello"}});
    for id in [OURS, THEIRS] {
        let file = projects.join("-p").join(format!("{id}.jsonl"));
        std::fs::write(file, format!("{row}\n")).unwrap();
    }

    let files = crate::in_time::lock(&app.session_files)
        .entry(project)
        .or_default()
        .clone();
    let reading = files.lock().await;
    let mut client = Client::of(&app).await;
    let of = json!({"project_id": project});
    client.ask(1, "session.list", of).await;
    client.ask(2, "project.list", json!({})).await;
    assert_eq!(client.next().await, "2", "while the list is read");
    let other = app.store.add_project("/other", "other").unwrap().id;
    let of = json!({"project_id": other});
    client.ask(3, "session.list", of).await;
    assert_eq!(client.next().await, "3", "a list of another workspace");
    let mut reply = app.store.get_node(reply).unwrap().unwrap();
    reply.claude_session_id = Some(OURS.into());
    app.store.save_node(&reply).unwrap();
    drop(reading);

    let line = tokio::time::timeout(LONG, client.lines.next_line()).await;
    let line = line.expect("in time").unwrap().expect("it is served");
    let theirs = json!([{"session_id": THEIRS, "account_id": 1, "title": "Hello",
        "last_used": 1_798_192_800_000_i64, "messages": 1}]);
    assert_eq!(
        serde_json::from_str::<Value>(&line).unwrap(),
        json!({"id": 1, "result": theirs})
    );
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

    let line = encode(&rx.recv().await.expect("must answer panicking request")().unwrap());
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
    async fn of(app: &Arc<App>) -> Self {
        let (client, server) = UnixStream::pair().unwrap();
        app.spawn(serve_opened(app.clone(), server));
        let (rd, wr) = client.into_split();
        let lines = BufReader::new(rd).lines();
        let mut client = Self { lines, wr };
        assert_eq!(client.next().await, "0", "the answer to its first line");
        client
    }

    async fn ask(&mut self, id: u64, method: &str, params: Value) {
        let line = json!({"id": id, "method": method, "params": params});
        let line = format!("{line}\n");
        self.wr.write_all(line.as_bytes()).await.unwrap();
    }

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

fn with_chat(dir: &tempfile::TempDir) -> (Arc<App>, ProjectId, NodeId, NodeId) {
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let app = App::for_test(store);
    let (project, message, reply) = chat_in(&app);
    (app, project, message, reply)
}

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
        opens: None,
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

fn terminal_calls() -> [(&'static str, Value); 8] {
    let (size, shell) = (json!({"cols": 80, "rows": 24}), "0f1e");
    let sized = |field: &str, value: Value| {
        let mut params = size.clone();
        params[field] = value;
        params
    };
    [
        ("terminal.list", json!({"project_id": 1})),
        ("terminal.open", sized("project_id", json!(1))),
        ("terminal.start", sized("terminal_id", json!(1))),
        (
            "terminal.rename",
            json!({"terminal_id": 1, "name": "build"}),
        ),
        ("terminal.close", json!({"terminal_id": 1})),
        ("terminal.read", json!({"shell": shell, "wait": true})),
        ("terminal.write", json!({"shell": shell, "data": "bHMN"})),
        ("terminal.resize", sized("shell", json!(shell))),
    ]
}

#[tokio::test]
async fn each_terminal_call_is_refused_with_the_same_words() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let app = App::for_test(store);
    let mut client = Client::of(&app).await;
    for (method, params) in terminal_calls() {
        client.ask(1, method, params).await;
        let line = tokio::time::timeout(LONG, client.lines.next_line()).await;
        let line = line.expect("in time").unwrap().expect("it is served");
        let said: Value = serde_json::from_str(&line).unwrap();
        let message = match method {
            "terminal.list" | "terminal.open" => "no project 1",
            "terminal.start" | "terminal.rename" | "terminal.close" => "no terminal 1",
            _ => "no terminal has this shell",
        };
        let no = json!({"code": "not_found", "message": message});
        assert_eq!(said, json!({"id": 1, "error": no}), "{method}");
    }
}

#[tokio::test]
async fn an_odd_terminal_call_is_refused_without_a_word_of_what_it_holds() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let app = App::for_test(store);
    let mut client = Client::of(&app).await;
    let no_params = |method: &str| format!("invalid request: the params of {method} do not read");
    let no_call = "invalid request: it is no call that reads".to_owned();
    let mut odd = vec![];
    for (method, _) in terminal_calls() {
        for params in [
            r#""plum-tart""#,
            r#"["plum-tart"]"#,
            r#"{"plum-tart": "plum-tart"}"#,
            r#"{"shell": ["plum-tart"], "project_id": "plum-tart", "terminal_id": "plum-tart"}"#,
            r#"{"shell": "0f1e", "data": "plum-tart", "cols": "plum-tart", "project_id": 1.5,
                "from": "plum-tart", "terminal_id": "plum-tart"}"#,
        ] {
            let params = params.replace('\n', " ");
            let line = format!(r#"{{"id": 1, "method": "{method}", "params": {params}}}"#);
            odd.push((1, line, no_params(method)));
        }
        let line = format!(r#"{{"id": 1, "method": "{method}"}}"#);
        odd.push((1, line, no_params(method)));
        let line = format!(r#"{{"params": "plum-tart", "method": "{method}", "id": "plum-tart"}}"#);
        odd.push((0, line, no_params(method)));
    }
    for line in [
        r#"{"id": "plum-tart", "method": "terminal.write", "params": {"data""#,
        r#"{"id": 1, "params": {"data": "plum-tart"}}"#,
        r#"{"id": 1, "method": ["plum-tart"], "params": {"data": "plum-tart"}}"#,
        r#"{"id": 1, "method": "terminal.plum-tart", "params": {"data": "plum-tart"}}"#,
        r#"{"id": 1, "method": " Terminal.write plum-tart", "params": "plum-tart"}"#,
        r#"["plum-tart"]"#,
        r#""plum-tart""#,
    ] {
        let id = u64::from(line.starts_with(r#"{"id": 1"#));
        odd.push((id, line.to_owned(), no_call.clone()));
    }
    for (id, line, message) in odd {
        client
            .wr
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
        let said = tokio::time::timeout(LONG, client.lines.next_line()).await;
        let said = said.expect("in time").unwrap().expect("it is served");
        let said: Value = serde_json::from_str(&said).unwrap();
        let no = json!({"code": "bad_request", "message": message});
        assert_eq!(said, json!({"id": id, "error": no}), "{line}");
    }
}

#[test]
fn what_is_wrong_with_another_call_or_with_the_json_is_still_said() {
    for line in [
        r#"{"id": 1, "method": "turn.cancel", "params": "x"}"#,
        r#"{"id": 1, "method": "turn.cancl", "params": {}}"#,
        r#"{"id": 1, "method": "node.list", "params": {}}"#,
        r#"{"id": 1, "method": "terminal.write", "params"#,
        "no json",
    ] {
        let e = serde_json::from_str::<Request>(line).unwrap_err();
        let Outcome::Error(no) = no_request(line, &e).outcome else {
            panic!("{line}");
        };
        assert_eq!(no.message, format!("invalid request: {e}"));
    }
}

#[test]
fn of_the_terminal_calls_only_the_reads_let_an_answer_go_ahead() {
    for (method, params) in terminal_calls() {
        let request = json!({"id": 1, "method": method, "params": params});
        let request: Request = serde_json::from_value(request).unwrap();
        let reads = ["terminal.list", "terminal.read"].contains(&method);
        assert_eq!(changes_no_answer(&request.call), reads, "{method}");
    }
}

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
        app.spawn(async move { drop(app_c.clear_changes()) });
    }
    let slow = json!({"project_id": project, "state": "active"});
    let mut clients = [
        Client::of(&app).await,
        Client::of(&app).await,
        Client::of(&app).await,
    ];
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
    assert!(decided.unwrap().verdict.unwrap().is_yes());
    drop(held);
    assert_eq!(first.next().await, "1");
}

async fn is_stopped(slot: &crate::TurnSlot) -> bool {
    let stopped = slot.cancel.notified();
    tokio::time::timeout(Duration::ZERO, stopped).await.is_ok()
}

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

#[tokio::test]
async fn a_stop_finds_the_turn_whose_window_could_not_be_read_at_its_start_or_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _, message, reply) = with_chat(&dir);
    let db = rusqlite::Connection::open(dir.path().join("clerse.db")).unwrap();
    let parent = |to: &str| {
        let set = format!("UPDATE nodes SET parent_id = {to} WHERE id = {reply}");
        db.execute_batch(&set).unwrap();
    };
    db.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA ignore_check_constraints = ON")
        .unwrap();
    parent("'x'");
    let slot = app.claim_turn(None, 1).unwrap();
    slot.writes(reply);
    assert!(stop(&app, Some(message)).is_err());
    assert!(!is_stopped(&slot).await);

    parent(&message.to_string());
    stop(&app, Some(message)).unwrap();
    assert!(is_stopped(&slot).await);
}

fn with_agent(app: &Arc<App>, project: ProjectId, tip: NodeId) -> crate::drivers::script::Script {
    let (mut session, script) = crate::drivers::script::session(1);
    session.agents_open = true;
    let setup = crate::drivers::Setup {
        cli: crate::features::accounts::Cli {
            account: 1,
            driver: Default::default(),
            bin: "claude".into(),
            config_dir: None,
        },
        folders: crate::drivers::Folders::unread("/p".as_ref()),
        model: None,
        effort: None,
        purpose: crate::drivers::Purpose::Chat {
            mode: Default::default(),
        },
        chat_key: String::new(),
        agent_tools: None,
        figures: false,
        own_settings: true,
    };
    let whose = pool::Parked {
        tip,
        project_id: project,
        chat_root: tip,
        setup,
    };
    let live = pool::Live {
        session: crate::drivers::AnySession::Script(Box::new(session)),
        running: crate::features::shells::Running::new(app, project),
        agents: crate::features::agents::TurnAgents::new(project, tip),
        asks: permissions::Asks::new(app),
        woken: None,
    };
    pool::park(app, whose, live);
    script
}

#[tokio::test(start_paused = true)]
async fn a_stop_of_a_turn_ends_all_agents_of_its_window_or_says_that_it_could_not() {
    let dir = tempfile::tempdir().unwrap();
    let (app, project, message, before) = with_chat(&dir);
    let (_, _, elsewhere) = chat_in(&app);
    let after = |parent, role| {
        let (done, content) = (clerse_protocol::NodeStatus::Done, Default::default());
        let node = (app.store).insert_node(project, Some(parent), role, done, content);
        node.unwrap().id
    };
    let next = after(before, clerse_protocol::Role::User);
    let reply = after(next, clerse_protocol::Role::Assistant);
    let slot = app.claim_turn(Some(message), 1).unwrap();
    slot.writes(reply);
    let mut others = with_agent(&app, project, elsewhere);
    let started = [Started::Reply(reply)];
    let stops: [&dyn Fn() -> Result<(), RpcError>; 4] = [
        &|| stop(&app, Some(reply)),
        &|| stop(&app, Some(before)),
        &|| stop(&app, None),
        &|| stop_started(&app, Some(message), &started),
    ];
    for (i, stop) in stops.iter().enumerate() {
        for settles in [true, false] {
            let settling = settles.then(|| pool::Pool::settling(&app, before));
            let parked = (!settles).then(|| with_agent(&app, project, before));
            stop().unwrap();
            assert!(is_stopped(&slot).await, "{i}");
            let mut script = parked.unwrap_or_else(|| with_agent(&app, project, before));
            drop(settling);
            tokio::time::sleep(Duration::from_secs(1)).await;
            let heard = script.stdin.try_recv();
            assert_eq!(heard.as_deref(), Ok("interrupt"), "{i} {settles}");
            assert!(!script.open());
        }
    }
    assert!(others.stdin.try_recv().is_err(), "another chat's go on");

    let db = rusqlite::Connection::open(dir.path().join("clerse.db")).unwrap();
    let parent = |to: &str| {
        let set = format!("UPDATE nodes SET parent_id = {to} WHERE id = {before}");
        db.execute_batch(&set).unwrap();
    };
    db.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA ignore_check_constraints = ON")
        .unwrap();
    parent("'x'");
    let mut script = with_agent(&app, project, before);
    assert!(stop(&app, Some(reply)).is_err());
    assert!(is_stopped(&slot).await);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(script.stdin.try_recv().is_err() && script.open());
    parent(&message.to_string());
    stop(&app, Some(reply)).unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!script.open());

    parent("'x'");
    drop(others);
    app.live.end_resting(|_| true);
    tokio::time::sleep(Duration::from_secs(1)).await;
    stop(&app, Some(reply)).expect("nobody works, there or elsewhere");
}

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
    let mut client = Client::of(&app).await;
    let slow = json!({"project_id": project, "state": "active"});
    client.ask(1, "project.update", slow).await;
    let send = json!({"node_id": 99, "prompt": "go on"});
    client.ask(2, "turn.send", send).await;
    let stop = json!({"node_id": reply});
    client.ask(3, "turn.cancel", stop).await;
    client.ask(4, "project.list", json!({})).await;
    let stopped = tokio::time::timeout(LONG, slot.cancel.notified()).await;
    stopped.expect("at once");
    drop(slot);
    let later = runs(&app);
    drop(held);
    for id in ["1", "no 2", "3", "4"] {
        assert_eq!(client.next().await, id, "each is answered once");
    }
    assert!(!is_stopped(&later).await, "it was sent after the Stop");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn calls_are_done_in_order_and_each_answer_is_before_the_events_since() {
    let dir = tempfile::tempdir().unwrap();
    let (app, project, message, reply) = with_chat(&dir);
    let mut session = permissions::Asks::new(&app);
    let request = asks(&app, &mut session, project, reply);
    let mut client = Client::of(&app).await;
    client.ask(1, "project.list", json!({})).await;
    assert_eq!(client.next().await, "1");
    let held = hold(&app);
    for (id, state) in [(2, "archived"), (3, "active")] {
        let change = json!({"project_id": project, "state": state});
        client.ask(id, "project.update", change).await;
    }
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_answer_waits_for_what_was_refused_or_changed_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let (app, project, _, reply) = with_chat(&dir);
    let mut client = Client::of(&app).await;
    for (method, params) in [
        (
            "folder.answer",
            json!({"project_id": project, "answer": "no"}),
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

#[tokio::test(start_paused = true)]
async fn a_stop_behind_a_send_ends_the_agents_of_a_reply_that_is_over() {
    let dir = tempfile::tempdir().unwrap();
    let (app, project, message, reply) = with_chat(&dir);
    let (_, _, elsewhere) = chat_in(&app);
    let started = [Started::Reply(reply)];
    for settles in [true, false] {
        let settling = settles.then(|| pool::Pool::settling(&app, reply));
        let parked = (!settles).then(|| with_agent(&app, project, reply));
        let others = with_agent(&app, project, elsewhere);
        stop_started(&app, Some(message), &started).unwrap();
        let mut script = parked.unwrap_or_else(|| with_agent(&app, project, reply));
        drop(settling);
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(script.stdin.try_recv().as_deref(), Ok("interrupt"));
        assert!(!script.open() && others.open(), "{settles}");
    }
}

fn helper_of(app: &Arc<App>, reply: NodeId) -> crate::TurnSlot {
    let turn = app.claim_turn(None, usize::MAX).unwrap();
    turn.writes(reply);
    turn.starts_agents();
    let limits = start::agent_limits(app).unwrap();
    app.claim_agent(reply, limits).unwrap()
}

#[tokio::test]
async fn a_stop_ends_the_helpers_of_replies_that_are_over_or_says_that_it_could_not() {
    use clerse_protocol::{NodeContent, NodeStatus, Role};
    let dir = tempfile::tempdir().unwrap();
    let (app, project, message, first) = with_chat(&dir);
    let (_, _, elsewhere) = chat_in(&app);
    let after = |parent, role, woken| {
        let content = NodeContent {
            woken,
            ..Default::default()
        };
        let node = (app.store).insert_node(project, Some(parent), role, NodeStatus::Done, content);
        node.unwrap().id
    };
    let reply = after(after(first, Role::User, false), Role::Assistant, false);
    let report = after(after(reply, Role::User, true), Role::Assistant, false);
    let behind_a_send = |began| stop_started(&app, Some(message), &[began]);
    type Stop<'a> = &'a dyn Fn() -> Result<(), RpcError>;
    let stops: [(&str, Stop, [bool; 4]); 6] = [
        (
            "a reply",
            &|| stop(&app, Some(reply)),
            [true, true, true, false],
        ),
        (
            "the chat",
            &|| stop(&app, Some(message)),
            [true, true, true, false],
        ),
        ("all", &|| stop(&app, None), [true; 4]),
        (
            "behind a send",
            &|| behind_a_send(Started::Reply(reply)),
            [false, true, true, false],
        ),
        (
            "behind a message",
            &|| behind_a_send(Started::Inbox(message)),
            [true, true, true, false],
        ),
        (
            "behind a send elsewhere",
            &|| behind_a_send(Started::Reply(elsewhere)),
            [false; 4],
        ),
    ];
    for (what, stop, want) in stops {
        for runs in [false, true] {
            let helpers = [first, reply, report, elsewhere].map(|by| helper_of(&app, by));
            let turn = runs.then(|| app.claim_turn(Some(message), usize::MAX).unwrap());
            turn.iter().for_each(|turn| turn.writes(reply));
            stop().unwrap();
            let mut ended = vec![];
            for helper in &helpers {
                ended.push(is_stopped(helper).await);
            }
            assert_eq!(ended, want, "{what}, a reply runs: {runs}");
        }
    }

    let db = rusqlite::Connection::open(dir.path().join("clerse.db")).unwrap();
    db.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA ignore_check_constraints = ON")
        .unwrap();
    let [unread, read] = [elsewhere, reply].map(|by| helper_of(&app, by));
    let lost = format!("UPDATE nodes SET parent_id = 'x' WHERE id = {elsewhere}");
    db.execute_batch(&lost).unwrap();
    assert!(stop(&app, Some(message)).is_err());
    assert!(is_stopped(&read).await && !is_stopped(&unread).await);
}

async fn report_begins(app: &App, script: &crate::drivers::script::Script) -> NodeId {
    use crate::drivers::event::{DriverEvent, Woke};
    let mut events = app.events.subscribe();
    script.says.send(DriverEvent::Woken(Woke::Unknown)).unwrap();
    let begun = async {
        let mut told = false;
        loop {
            if let Event::NodeCreated { node } = &events.recv().await.unwrap().1.event {
                if told {
                    return node.id;
                }
                told = node.content.woken;
            }
        }
    };
    let begun = tokio::time::timeout(LONG, begun).await;
    begun.expect("a report begins")
}

fn end_of(app: &App, report: NodeId) -> impl Future<Output = Option<EndReason>> + use<> {
    let mut events = app.events.subscribe();
    let end = async move {
        loop {
            match &events.recv().await.unwrap().1.event {
                Event::Result {
                    node_id, reason, ..
                } if *node_id == report => return *reason,
                Event::Error {
                    node_id, reason, ..
                } if *node_id == Some(report) => return *reason,
                _ => {}
            }
        }
    };
    async { tokio::time::timeout(LONG, end).await.expect("it ends") }
}

fn completes(script: &crate::drivers::script::Script) {
    use crate::drivers::event::{DriverEvent, End, TurnEnd};
    let end = TurnEnd {
        end: End::Completed,
        text: String::new(),
        session_id: None,
        usage: Value::Null,
        denied: 0,
        cost_turn: None,
        cost_session: None,
        context_follows: true,
        unsent: false,
    };
    script.says.send(DriverEvent::TurnEnd(end)).unwrap();
}

async fn report_is_over(app: &App, script: &crate::drivers::script::Script) {
    let end = end_of(app, report_begins(app, script).await);
    completes(script);
    assert_eq!(end.await, Some(EndReason::Completed));
    app.live.settled().await;
}

#[tokio::test(start_paused = true)]
async fn a_stop_behind_a_send_ends_the_report_that_began_meanwhile() {
    for (one_before, all) in [(false, false), (true, false), (false, true), (true, true)] {
        let dir = tempfile::tempdir().unwrap();
        let (app, project, message, reply) = with_chat(&dir);
        let (_, _, elsewhere) = chat_in(&app);
        let started = [Started::Reply(reply), Started::Reply(elsewhere)];
        let mut script = with_agent(&app, project, reply);
        if one_before {
            report_is_over(&app, &script).await;
        }
        let ours = end_of(&app, report_begins(&app, &script).await);
        let mut others = with_agent(&app, project, elsewhere);
        let theirs = end_of(&app, report_begins(&app, &others).await);

        stop_started(&app, (!all).then_some(message), &started).unwrap();
        assert_eq!(ours.await, Some(EndReason::Cancelled), "{one_before} {all}");
        assert_eq!(script.stdin.try_recv().as_deref(), Ok("interrupt"));
        if !all {
            completes(&others);
        }
        let end = match all {
            true => EndReason::Cancelled,
            false => EndReason::Completed,
        };
        assert_eq!(theirs.await, Some(end), "{one_before} {all}");
        assert_eq!(others.stdin.try_recv().is_ok(), all);
        assert!(app.replies().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn a_stop_behind_a_send_ends_the_agents_that_work_on_after_a_report() {
    let dir = tempfile::tempdir().unwrap();
    let (app, project, message, reply) = with_chat(&dir);
    let mut script = with_agent(&app, project, reply);
    report_is_over(&app, &script).await;

    stop_started(&app, Some(message), &[Started::Reply(reply)]).unwrap();
    let ended = tokio::time::timeout(LONG, script.says.closed()).await;
    ended.expect("no report of theirs can follow");
    assert_eq!(script.stdin.try_recv().as_deref(), Ok("interrupt"));
}

#[tokio::test(start_paused = true)]
async fn a_stop_behind_a_send_ends_a_report_on_a_branch_and_spares_a_later_message() {
    use clerse_protocol::{NodeStatus, Role};
    let dir = tempfile::tempdir().unwrap();
    let (app, project, message, reply) = with_chat(&dir);
    let started = [Started::Reply(reply)];
    let script = with_agent(&app, project, reply);
    let after = |parent, role| {
        let (done, content) = (NodeStatus::Done, Default::default());
        let node = (app.store).insert_node(project, Some(parent), role, done, content);
        node.unwrap().id
    };
    let later = after(after(reply, Role::User), Role::Assistant);
    let slot = app.claim_turn(Some(message), 1).unwrap();
    slot.writes(later);
    let end = end_of(&app, report_begins(&app, &script).await);

    stop_started(&app, Some(message), &started).unwrap();
    assert_eq!(end.await, Some(EndReason::Cancelled));
    assert_eq!(app.replies(), [later]);
    assert!(!is_stopped(&slot).await);

    drop(slot);
    let mut script = with_agent(&app, project, later);
    let end = end_of(&app, report_begins(&app, &script).await);
    stop_started(&app, Some(message), &started).unwrap();
    completes(&script);
    assert_eq!(end.await, Some(EndReason::Completed));
    assert!(script.stdin.try_recv().is_err(), "it is no report of ours");
}

#[tokio::test]
async fn saving_a_prompt_and_editing_one_each_ask_once_for_the_disk() {
    use crate::execution::turn::stop_pending;
    use clerse_protocol::{NodeContent, NodeStatus, Role};
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let project = store.add_project("/p", "p").unwrap().id;
    let content = NodeContent::default();
    let chat = store.insert_node(project, None, Role::User, NodeStatus::Done, content);
    let chat = chat.unwrap().id;
    let app = App::for_test(store);
    let mut sub = Sub::default();
    let (tx, _late) = tokio::sync::mpsc::unbounded_channel();
    let mut ask = |method: &str, params: Value| {
        let request = json!({"id": 1, "method": method, "params": params});
        let request = serde_json::from_value(request).unwrap();
        let line = answer(&app, request, &mut sub, &tx).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()["result"].take()
    };
    let asked = || {
        let once = stop_pending(app.store.to_disk());
        assert!(!stop_pending(app.store.to_disk()));
        once
    };
    let saved = ask("inbox.save", json!({"node_id": chat, "text": "later"}));
    assert_eq!(saved["text"], "later");
    assert!(asked(), "a saved prompt");
    let edit = json!({"saved_prompt_id": saved["id"], "version": saved["version"], "text": "new"});
    assert_eq!(ask("inbox.update", edit)["text"], "new");
    assert!(asked(), "an edit");
}

fn one_look_at_a_time() -> tokio::runtime::Runtime {
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    let runtime = runtime.enable_all().max_blocking_threads(1).build();
    runtime.unwrap()
}

#[test]
fn a_slow_look_at_a_chats_repos_holds_up_no_call_and_a_change_is_told_though_its_window_left() {
    let one_look_at_a_time = one_look_at_a_time();
    one_look_at_a_time.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let (app, project, chat, reply) = with_chat(&dir);
        let [a, b] = ["a", "b"].map(|name| {
            let folder = dir.path().canonicalize().unwrap().join(name);
            std::fs::create_dir(&folder).unwrap();
            folder
        });
        let (go_on, waits) = std::sync::mpsc::channel::<()>();
        tokio::task::spawn_blocking(move || waits.recv());

        let mut stays = Client::of(&app).await;
        let of = json!({"project_id": project});
        stays.ask(1, "events.subscribe", of.clone()).await;
        assert_eq!(stays.next().await, "1");
        let mut leaves = Client::of(&app).await;
        let add = |path| json!({"node_id": reply, "path": path});
        leaves.ask(1, "repo.add", add(&a)).await;
        leaves.ask(2, "project.list", json!({})).await;
        assert_eq!(leaves.next().await, "2");
        drop(leaves);
        stays.ask(2, "repo.add", add(&b)).await;
        stays.ask(3, "repo.list", of).await;
        stays.ask(4, "project.list", json!({})).await;
        assert_eq!(stays.next().await, "4");

        drop(go_on);
        let there = [a, b].map(|path| json!({"path": path, "there": true}));
        let now = json!({"chat_id": chat, "repos": there});
        let first = app.stands_at().n;
        let told = |n| json!({"event": "chat_repos_updated", "chat": now, "n": first + n});
        let mut want = vec![
            told(1),
            told(2),
            json!({"id": 2, "result": now}),
            json!({"id": 3, "result": [now]}),
        ];
        while !want.is_empty() {
            let line = tokio::time::timeout(LONG, stays.lines.next_line()).await;
            let line = line.expect("in time").unwrap().expect("it is served");
            let line: Value = serde_json::from_str(&line).unwrap();
            let at = want.iter().position(|w| *w == line);
            want.remove(at.unwrap_or_else(|| panic!("{line}")));
        }
    });
}

#[test]
fn a_chat_that_is_made_during_a_slow_look_is_looked_at_too() {
    one_look_at_a_time().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let (app, project, chat, _) = with_chat(&dir);
        let [here, gone] = ["", "gone"].map(|name| {
            let folder = dir.path().canonicalize().unwrap().join(name);
            folder.to_str().unwrap().trim_end_matches('/').to_owned()
        });
        app.store.add_repo(chat, &here).unwrap();
        let (go_on, waits) = std::sync::mpsc::channel::<()>();
        tokio::task::spawn_blocking(move || waits.recv());
        let mut asks = Client::of(&app).await;
        let of = json!({"project_id": project});
        asks.ask(1, "repo.list", of).await;
        asks.ask(2, "project.list", json!({})).await;
        assert_eq!(asks.next().await, "2");

        let elsewhere = app.store.add_project("/guest", "guest").unwrap().id;
        let guest = |starts| {
            let chat = (app.store).insert_draft(None, elsewhere, None, Default::default(), starts);
            chat.unwrap().id
        };
        let guest = guest(Starts::Chat(FirstRepos::These(vec![gone.clone()])));
        let its = app.store.repos(guest).unwrap().1;
        let (empty, repos) = (Default::default(), FirstRepos::These(its));
        let new = (app.store).insert_draft(None, project, None, empty, Starts::Chat(repos));
        let new = new.unwrap().id;
        drop(go_on);
        let line = tokio::time::timeout(LONG, asks.lines.next_line()).await;
        let line = line.expect("in time").unwrap().expect("it is served");
        let said: Value = serde_json::from_str(&line).unwrap();
        let want = json!([
            {"chat_id": chat, "repos": [{"path": here, "there": true}]},
            {"chat_id": new, "repos": [{"path": gone, "there": false}]},
        ]);
        assert_eq!(said, json!({"id": 1, "result": want}));
    });
}

#[test]
fn what_reads_or_uploads_for_another_machine_holds_up_no_permission_and_a_saved_file_does() {
    let id = "0123456789abcdef0123456789abcdef";
    let piece = json!({"project_id": 1, "path": "a", "from": 0, "most": 1});
    for (method, params, harmless) in [
        ("events.resume", json!({}), true),
        (
            "picture.read",
            json!({"view_id": 1, "from": 0, "most": 1}),
            true,
        ),
        ("dir.list", json!({}), true),
        ("file.read", piece, true),
        ("upload.begin", json!({"upload": id, "bytes": 1}), true),
        (
            "upload.piece",
            json!({"upload": id, "from": 0, "data": ""}),
            true,
        ),
        ("upload.drop", json!({"upload": id}), true),
        (
            "file.save",
            json!({"project_id": 1, "path": "a", "upload": id, "mark": "m"}),
            false,
        ),
    ] {
        let call = json!({"method": method, "params": params});
        let call: Call = serde_json::from_value(call).unwrap();
        assert_eq!(changes_no_answer(&call), harmless, "{method}");
    }
}

#[tokio::test]
async fn an_id_is_not_spent_when_its_upload_was_not_there() {
    let dir = tempfile::tempdir().unwrap();
    let (app, project, ..) = with_chat(&dir);
    let since = app.stands_at();
    let save = json!({"project_id": project, "path": "a.md", "mark": "m",
        "upload": "0123456789abcdef0123456789abcdef"});
    let add = json!({"name": "Work"});
    for (id, method, params) in [(1, "file.save", save), (2, "collection.add", add)] {
        let once = json!({"since": since});
        let line = json!({"id": id, "method": method, "params": params, "once": once});
        let line = line.to_string();
        let ask = Ask::new(serde_json::from_str(&line).unwrap(), &line);
        for code in [
            ErrorCode::NoUpload,
            ErrorCode::NoUpload,
            ErrorCode::Conflict,
        ] {
            let Claim::Mine(working) = take_up(&app, &ask) else {
                panic!("{method} was not carried out before {code:?}");
            };
            let outcome = Outcome::Error(RpcError::new(code, "no"));
            let again = false;
            working.over(Response { id, again, outcome });
        }
        assert!(matches!(take_up(&app, &ask), Claim::Said(_)), "{method}");
    }
}

#[tokio::test]
async fn a_repeat_that_waited_still_finds_the_uploads_of_its_own_connection() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let uploads = crate::features::uploads::Uploads::emptied(dir.path().join("uploads"));
    let app = Arc::new(App {
        uploads,
        ..App::idle_for_test(store)
    });
    let (project, ..) = chat_in(&app);
    let upload = "0123456789abcdef0123456789abcdef";
    let params = json!({"project_id": project, "path": "a.md", "mark": "m", "upload": upload});
    let once = json!({"since": app.stands_at()});
    let line = json!({"id": 1, "method": "file.save", "params": params, "once": once}).to_string();
    let ask = || Ask::new(serde_json::from_str(&line).unwrap(), &line);
    let Claim::Mine(first) = take_up(&app, &ask()) else {
        panic!("it is new");
    };
    let mut sub = Sub {
        owner: app.uploads.owner(None),
        ..Sub::default()
    };
    let (late, mut answers) = mpsc::unbounded_channel();
    let claim = take_up(&app, &ask());
    assert!(matches!(claim, Claim::AtWork(_)));
    assert_eq!(carry_out(&app, ask(), claim, &mut sub, &late), None);

    let upload = || serde_json::from_value(json!(upload)).unwrap();
    let owner = || sub.owner.clone();
    assert_eq!(app.uploads.begin(owner(), upload(), 2).unwrap(), 0);
    assert_eq!(app.uploads.add(owner(), upload(), 0, "aGk=").unwrap(), 2);
    let no = RpcError::new(ErrorCode::NoUpload, "no");
    first.over(Response {
        id: 1,
        again: false,
        outcome: Outcome::Error(no),
    });
    drop(first);
    let mut answer = None;
    while answer.is_none() {
        let piece = tokio::time::timeout(LONG, answers.recv()).await;
        answer = piece.expect("in time").unwrap()();
    }
    let Outcome::Error(e) = answer.unwrap().outcome else {
        panic!("there is no such project folder");
    };
    assert_eq!(e.code, ErrorCode::NotFound, "{}", e.message);
}
