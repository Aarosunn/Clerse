use super::*;
use crate::NO_PROJECT;
use crate::communication::socket::serve;
use crate::data::store::Store;
use clerse_protocol::Event;
use serde_json::Value;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};

const KEY: &str = "0123456789abcdef";

fn app(window_key: Option<&str>) -> (tempfile::TempDir, Arc<App>) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("a.db")).unwrap();
    let app = App {
        window_key: window_key.map(Into::into),
        ..Arc::into_inner(App::for_test(store)).unwrap()
    };
    (dir, Arc::new(app))
}

struct Client(BufReader<UnixStream>);

impl Client {
    fn new(app: &Arc<App>) -> Client {
        let (ours, theirs) = UnixStream::pair().unwrap();
        app.spawn(serve(app.clone(), theirs));
        Client(BufReader::new(ours))
    }

    async fn says(&mut self, lines: &[Value]) {
        let lines: String = lines.iter().map(|line| format!("{line}\n")).collect();
        self.0.get_mut().write_all(lines.as_bytes()).await.unwrap();
    }

    async fn hears(&mut self) -> Value {
        let mut line = String::new();
        self.0.read_line(&mut line).await.unwrap();
        serde_json::from_str(&line).unwrap()
    }

    async fn ask(&mut self, method: &str, params: Value) -> Value {
        self.says(&[json!({"id": 7, "method": method, "params": params})])
            .await;
        self.hears().await
    }
}

fn code(answer: &Value) -> &str {
    answer["error"]["code"].as_str().unwrap_or_default()
}

#[tokio::test]
async fn without_the_key_only_the_version_is_answered() {
    let (_dir, app) = app(Some(KEY));
    let mut c = Client::new(&app);
    let version = c.ask("daemon.version", json!({})).await["result"].take();
    assert_eq!(version["protocol"], PROTOCOL);
    assert_eq!(
        (&version["locked"], &version["started_at"]),
        (&json!(true), &json!(0))
    );
    let every = [
        ("project.list", json!({})),
        ("daemon.stop", json!({"force": true})),
        (
            "permission.respond",
            json!({"request_id": "r", "decision": "allow"}),
        ),
        ("chat.set_mode", json!({"node_id": 1, "mode": "bypass"})),
        (
            "settings.set",
            json!({"scope": "global", "key": "claude_bin", "value": "/x"}),
        ),
        ("project.add", json!({"path": "/"})),
    ];
    for (method, params) in every {
        assert_eq!(
            code(&c.ask(method, params).await),
            "not_allowed",
            "{method}"
        );
    }
    app.emit(NO_PROJECT, Event::NodeDeleted { node_id: 1 });
    assert_eq!(c.ask("project.list", json!({})).await["id"], 7, "no event");
    assert_eq!(app.store.list_projects().unwrap(), []);
    assert_eq!(app.store.get_setting("global", "claude_bin").unwrap(), None);
}

#[tokio::test]
async fn a_wrong_key_opens_nothing_and_the_right_one_everything_after_it() {
    let (_dir, app) = app(Some(KEY));
    let mut c = Client::new(&app);
    let long = "0".repeat(1000);
    for wrong in [
        "",
        "0123456789abcde",
        "0123456789abcdef\n",
        "0123456789ABCDEF",
        &long,
    ] {
        let answer = c.ask("daemon.version", json!({"key": wrong})).await;
        assert_eq!(code(&answer), "not_allowed", "{wrong:?}");
        assert!(!answer.to_string().contains(KEY));
        assert_eq!(code(&c.ask("project.list", json!({})).await), "not_allowed");
    }
    c.says(&[
        json!({"id": 1, "method": "daemon.version", "params": {"key": KEY}}),
        json!({"id": 2, "method": "project.list", "params": {}}),
    ])
    .await;
    let version = c.hears().await["result"].take();
    assert_eq!(version["locked"], Value::Null);
    assert!(version["started_at"].as_i64().unwrap() > 0);
    assert_eq!(c.hears().await, json!({"id": 2, "result": []}));
    app.emit(NO_PROJECT, Event::NodeDeleted { node_id: 1 });
    assert_eq!(c.hears().await["event"], "node_deleted");
}

#[tokio::test]
async fn a_daemon_without_a_key_lets_nobody_in() {
    let (_dir, app) = app(None);
    let mut c = Client::new(&app);
    for key in ["", KEY] {
        let answer = c.ask("daemon.version", json!({"key": key})).await;
        assert_eq!(code(&answer), "not_allowed");
    }
}

#[tokio::test]
async fn what_is_no_request_is_said_and_too_much_of_it_ends_the_connection() {
    let (_dir, app) = app(Some(KEY));
    let mut c = Client::new(&app);
    c.0.get_mut().write_all(b"\n{\"id\": 5}\n").await.unwrap();
    let answer = c.hears().await;
    assert_eq!((code(&answer), &answer["id"]), ("bad_request", &json!(5)));
    let long = vec![b'x'; MAX_FIRST_LINES];
    let _ = c.0.get_mut().write_all(&long).await;
    let mut rest = String::new();
    let _ = c.0.read_to_string(&mut rest).await;
    assert!(rest.contains("before the key"), "{rest}");
}

#[test]
fn from_an_agents_shell_the_right_key_opens_nothing() {
    let open = |key: &str| Call::DaemonVersion {
        key: Some(key.into()),
    };
    assert_eq!(judge(Some(KEY), false, &open(KEY)), Ok(true));
    assert_eq!(judge(Some(KEY), true, &open(KEY)), Err(AGENTS_SHELL));
    assert_eq!(judge(Some(KEY), true, &open("x")), Err(AGENTS_SHELL));
    let asks = Call::ProjectList {};
    assert_eq!(judge(Some(KEY), true, &asks), Err(AGENTS_SHELL));
    let version = Call::DaemonVersion { key: None };
    assert_eq!(judge(Some(KEY), true, &version), Ok(false));
}

#[test]
fn the_key_file_is_new_and_private_and_no_link_is_followed() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("my.sock");
    let (path, first) = make_key(&socket).unwrap();
    assert_eq!(path, dir.path().join("my.sock.key"));
    assert_eq!(first.len(), 64);
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&path), 0o600);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let (_, second) = make_key(&socket).unwrap();
    assert_ne!(first, second);
    assert_eq!(
        (std::fs::read_to_string(&path).unwrap(), mode(&path)),
        (second, 0o600)
    );

    let other = dir.path().join("other");
    std::fs::write(&other, "precious").unwrap();
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&other, &path).unwrap();
    make_key(&socket).unwrap();
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "precious");
    assert!(!std::fs::symlink_metadata(&path).unwrap().is_symlink());
}
