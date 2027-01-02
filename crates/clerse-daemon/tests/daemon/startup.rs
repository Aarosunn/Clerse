use crate::harness::{Db, Env, perm_of, wire_code};
use crate::rough::Daemon;
use crate::spawned::until;
use clerse_daemon::{Config, start};
use clerse_protocol::{EndReason, ErrorCode, Event, NodeStatus, PermissionOutcome};
use serde_json::json;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::time::timeout;

pub(crate) fn config(dir: &Path, socket: &str, db: &str) -> Config {
    Config {
        socket: dir.join(socket),
        db_path: dir.join(db),
        clerse_home: dir.join("clerse-home"),
        claude_bin: "x".into(),
        codex_bin: None,
        find_agy: std::sync::Arc::new(|| None),
        transcripts_dir: dir.join("transcripts"),
        trash: None,
        agent_tools: None,
    }
}

#[tokio::test]
async fn projects_start_empty_and_add_is_idempotent() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    assert_eq!(c.call("project.list", json!({})).await, json!([]));
    let p = c.call("project.add", json!({"path": env.proj()})).await;
    assert_eq!(p["name"], "proj");
    let again = c
        .call("project.add", json!({"path": env.proj().join("../proj")}))
        .await;
    assert_eq!(again, p);
    assert_eq!(c.call("project.list", json!({})).await, json!([p]));
    let missing = c
        .try_call("project.add", json!({"path": env.proj().join("nope")}))
        .await;
    assert_eq!(missing.unwrap_err().0, "bad_request");
}

#[tokio::test]
async fn a_folder_whose_name_is_no_text_is_refused() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let odd = env.dir.path().join(OsStr::from_bytes(b"odd-\xff"));
    std::fs::create_dir(&odd).unwrap();
    let link = env.dir.path().join("link");
    std::os::unix::fs::symlink(&odd, &link).unwrap();
    let refused = c.try_call("project.add", json!({"path": link})).await;
    assert_eq!(refused.unwrap_err().0, "bad_request");
    assert_eq!(c.call("project.list", json!({})).await, json!([]));
}

#[tokio::test]
async fn a_new_project_is_announced_to_every_connection_once() {
    let env = Env::new("allow").await;
    let mut hub = env.client().await;
    hub.call("project.list", json!({})).await;
    let mut other = env.client().await;
    let first = other.call("project.add", json!({"path": env.proj()})).await;
    let ev = hub
        .wait_event(|e| matches!(e, Event::ProjectUpdated { .. }))
        .await;
    assert!(matches!(ev, Event::ProjectUpdated { project } if json!(project) == first));
    other.call("project.add", json!({"path": env.proj()})).await;
    let second = other
        .call("project.add", json!({"path": env.dir.path()}))
        .await;
    let ev = hub
        .wait_event(|e| matches!(e, Event::ProjectUpdated { .. }))
        .await;
    assert!(matches!(ev, Event::ProjectUpdated { project } if json!(project) == second));
}

#[tokio::test]
async fn restart_keeps_tree_and_content() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.turn(root, "hello").await;
    let before = c.nodes(pid).await;
    drop(c);

    env.restart().await;
    let mut c = env.client().await;
    assert_eq!(c.nodes(pid).await, before);
}

#[tokio::test]
async fn a_client_can_tell_a_new_daemon_from_the_last_one() {
    async fn started(env: &Env) -> i64 {
        let mut c = env.client().await;
        let v = c.call("daemon.version", json!({})).await;
        v["started_at"].as_i64().unwrap()
    }
    let mut env = Env::new("allow").await;
    let first = started(&env).await;
    assert_eq!(started(&env).await, first);
    env.restart().await;
    assert!(started(&env).await > first);
}

#[tokio::test]
async fn a_client_reads_the_version_and_stops_the_daemon() {
    let mut env = Env::new("deny").await;
    let mut c = env.client().await;
    let v = c.call("daemon.version", json!({})).await;
    assert_eq!(v["protocol"], clerse_protocol::PROTOCOL);
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(v["turns"], 0);

    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    c.control_request().await;
    let v = c.call("daemon.version", json!({})).await;
    assert_eq!(v["turns"], 1);
    let refused = c.try_call("daemon.stop", json!({})).await;
    assert_eq!(refused.unwrap_err().0, wire_code(ErrorCode::Busy));
    let daemon = env.daemon.take().unwrap();
    let wait = Duration::from_millis(100);
    assert!(timeout(wait, daemon.stop_asked()).await.is_err());

    let other = c.call("branch.create", json!({"project_id": pid})).await;
    let send = json!({"node_id": other["id"], "prompt": "hello"});
    let ran = c.call("turn.send", send).await["assistant_node"]["id"].as_i64();
    let ran = ran.unwrap();
    c.call("turn.cancel", json!({"node_id": ran})).await;
    c.wait_event(|e| {
        matches!(e, Event::NodeUpdated { node }
            if node.id == ran && node.status != NodeStatus::Streaming)
    })
    .await;
    let draft = c.call("branch.create", json!({"project_id": pid})).await;
    let send = json!({"node_id": draft["id"], "prompt": "hello"});

    let gone = c.call("daemon.stop", json!({"force": true})).await;
    assert_eq!(gone, json!(null), "answered before it goes");
    let before = c.nodes(pid).await;
    for (call, params) in [
        ("turn.send", send),
        (
            "aside.ask",
            json!({"node_id": before[1].id, "prompt": "why?"}),
        ),
    ] {
        let (code, why) = c.try_call(call, params).await.unwrap_err();
        assert_eq!(code, wire_code(ErrorCode::Busy), "{call}: {why}");
        assert!(why.contains("restarting"), "{call}: {why}");
    }
    assert_eq!(c.nodes(pid).await, before);
    timeout(Duration::from_secs(5), daemon.stop_asked())
        .await
        .expect("the daemon hears it");
    daemon.shutdown().await;
    assert!(!env.dir.path().join("run/clerse.sock").exists());
    env.start().await;
    let nodes = env.client().await.nodes(pid).await;
    assert_eq!(nodes[1].content.end, Some(EndReason::DaemonRestarted));
}

#[tokio::test]
async fn a_name_given_in_the_tab_survives_a_restart() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.turn(root, "hello").await;
    let update = |by| json!({"node_id": root, "title": "Mine", "tab_named": true, "by": by});
    let agent = c.try_call("chat.update", update("agent")).await;
    assert_eq!(agent.unwrap_err().0, "bad_request");
    c.call("chat.update", update("owner")).await;
    drop(c);

    env.restart().await;
    let mut c = env.client().await;
    assert!(c.nodes(pid).await[0].content.tab_named);
    c.call("chat.clear", json!({"node_id": root})).await;
    assert!(!c.nodes(pid).await[0].content.tab_named);
}

#[tokio::test]
async fn restart_mid_turn_marks_node_error() {
    let mut env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    c.control_request().await;
    drop(c);

    env.restart().await;
    let mut c = env.client().await;
    let a = c.nodes(pid).await.pop().unwrap();
    assert_eq!(a.status, NodeStatus::Error);
    assert_eq!(
        a.content.error.as_deref(),
        Some("daemon restarted mid-turn")
    );
    assert_eq!(
        a.content.finished_at, None,
        "end time of a lost turn is unknown"
    );
    assert_eq!(a.content.end, Some(EndReason::DaemonRestarted));
    assert_eq!(perm_of(&[a]).outcome, PermissionOutcome::Cancelled);
}

#[tokio::test]
async fn second_daemon_on_live_socket_refuses_to_start() {
    let env = Env::new("allow").await;
    let d = env.dir.path();
    let config = config(d, "run/clerse.sock", "other.db");
    let err = start(config).await.err().expect("must refuse");
    assert!(err.to_string().contains("already listening"), "{err}");
    let mode = std::fs::metadata(d.join("run"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
}

#[tokio::test]
async fn second_daemon_on_same_db_leaves_live_turn_streaming() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    c.control_request().await;

    let d = env.dir.path();
    let config = config(d, "run/clerse.sock", "data/clerse.db");
    let err = start(config).await.err().expect("must refuse");
    assert!(err.to_string().contains("already listening"), "{err}");
    assert_eq!(c.nodes(pid).await[1].status, NodeStatus::Streaming);
}

#[tokio::test]
async fn a_full_disk_ends_the_reply_and_not_the_daemon() {
    let mut env = Env::new("deny").await;
    env.daemon.take().unwrap().shutdown().await;
    let d = env.dir.path();
    let full = std::fs::File::options()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let mut daemon = tokio::process::Command::new(env!("CARGO_BIN_EXE_clerse-daemon"))
        .env("CLERSE_SOCKET", d.join("run/clerse.sock"))
        .env("CLERSE_DATA_DIR", d.join("data"))
        .env_remove("CLERSE_HOME")
        .env("CLERSE_TRANSCRIPTS_DIR", d.join("transcripts"))
        .env("CLERSE_TASKS_DIR", d.join("tasks"))
        .env("CLERSE_CLAUDE_BIN", d.join("claude.sh"))
        .env("CLERSE_CODEX_BIN", "none")
        .env("CLERSE_AGY_BIN", "none")
        .stderr(full)
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let up = async {
        while UnixStream::connect(d.join("run/clerse.sock"))
            .await
            .is_err()
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(Duration::from_secs(30), up)
        .await
        .expect("it is up");

    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    let ask = c.control_request().await;
    let db = Db::open(&d.join("data/canvas.db"));
    db.refuse("UPDATE ON nodes");
    let no = json!({"request_id": ask.request_id, "decision": "deny"});
    c.call("permission.respond", no).await;
    let Event::Error { message, .. } = c.wait_event(|e| matches!(e, Event::Error { .. })).await
    else {
        unreachable!()
    };
    let folder = d.join("data").display().to_string();
    assert!(message.contains(&folder), "{message}");
    let read = c.nodes(pid).await.pop().unwrap();
    assert_eq!(read.status, NodeStatus::Error);
    assert_eq!(read.content.error, Some(message));

    db.stop_refusing();
    c.call("daemon.stop", json!({})).await;
    let ended = timeout(Duration::from_secs(30), daemon.wait()).await;
    assert!(ended.expect("it stops").unwrap().success());
    let status: String = db.value("SELECT status FROM nodes WHERE id = ?1", [read.id]);
    assert_eq!(status, "error");
}

#[tokio::test]
async fn a_database_of_a_development_build_is_put_aside_and_told_once() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("data")).unwrap();
    let old = include_str!("../../src/data/store/old/v0.2.0-dev.sql");
    let db = Db::open(&dir.path().join("data/clerse.db"));
    db.run(old);
    db.run("PRAGMA user_version = 1");
    drop(db);
    let env = Env::build(dir, "allow", "").await;
    let mut c = env.client().await;
    let kept = env.dir.path().join("data/clerse.db.old");
    assert!(kept.exists());
    let script = c.first.take().unwrap();
    assert!(script.get("put_aside").is_none(), "nobody would see it");
    for told in [json!(kept), json!(null)] {
        let window = c.call("daemon.version", json!({"tells_user": true})).await;
        assert_eq!(window["put_aside"], told);
    }
    let (pid, root) = c.setup(&env.proj()).await;
    let nodes = c.nodes(pid).await;
    assert_eq!(nodes.iter().map(|n| n.id).collect::<Vec<_>>(), [root]);
}

#[tokio::test]
async fn a_start_that_fails_tells_the_app_which_file() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    std::fs::create_dir(d.join("data")).unwrap();
    let db = d.join("data/canvas.db");
    std::fs::write(&db, "").unwrap();
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o400)).unwrap();
    let note = d.join("note");
    std::fs::write(&note, "").unwrap();
    let ended = tokio::process::Command::new(env!("CARGO_BIN_EXE_clerse-daemon"))
        .env("CLERSE_SOCKET", d.join("run/clerse.sock"))
        .env("CLERSE_DATA_DIR", d.join("data"))
        .env_remove("CLERSE_HOME")
        .env("CLERSE_TRANSCRIPTS_DIR", d.join("transcripts"))
        .env("CLERSE_TASKS_DIR", d.join("tasks"))
        .env("CLERSE_CLAUDE_BIN", "none")
        .env("CLERSE_CODEX_BIN", "none")
        .env("CLERSE_AGY_BIN", "none")
        .env("CLERSE_START_NOTE", &note)
        .kill_on_drop(true)
        .output();
    let ended = timeout(Duration::from_secs(30), ended).await;
    let ended = ended.expect("it gives up").unwrap();
    assert_eq!(ended.status.code(), Some(1));
    let said = std::fs::read_to_string(&note).unwrap();
    assert!(said.contains(db.to_str().unwrap()), "{said}");
    assert!(said.contains("Permission denied"), "{said}");
    assert!(said.contains("try again"), "{said}");
    let log = String::from_utf8(ended.stderr).unwrap();
    assert!(log.contains(&said), "{log}");
}

#[tokio::test]
async fn a_daemon_on_another_socket_is_refused_the_same_database() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("turn.send", json!({"node_id": root, "prompt": "write"}))
        .await;
    c.control_request().await;

    let d = env.dir.path();
    std::os::unix::fs::symlink(d.join("data/clerse.db"), d.join("link.db")).unwrap();
    for db in ["data/clerse.db", "link.db"] {
        let config = config(d, "other.sock", db);
        let err = start(config).await.err().expect("must refuse").to_string();
        let socket = d.join("run/clerse.sock");
        let holder = format!(
            "process {}, socket {}",
            std::process::id(),
            socket.display()
        );
        assert!(err.contains(&holder), "{err}");
        assert!(err.contains("stop it first"), "{err}");
    }
    assert!(!d.join("other.sock").exists());
    assert_eq!(c.nodes(pid).await[1].status, NodeStatus::Streaming);
}

#[tokio::test(flavor = "multi_thread")]
async fn racing_daemons_on_the_same_paths_elect_exactly_one() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = || config(dir.path(), "run/clerse.sock", "data/clerse.db");
    let tasks: Vec<_> = (0..4).map(|_| tokio::spawn(start(cfg()))).collect();
    let mut winners = Vec::new();
    for t in tasks {
        if let Ok(h) = t.await.unwrap() {
            winners.push(h);
        }
    }
    assert_eq!(winners.len(), 1);
    UnixStream::connect(dir.path().join("run/clerse.sock"))
        .await
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_daemon_waits_for_one_that_is_stopping() {
    for held in ["clerse.sock.lock", "clerse.db.lock"] {
        let dir = tempfile::tempdir().unwrap();
        let start_one = || config(dir.path(), "clerse.sock", "clerse.db");
        let stopping = std::fs::File::create(dir.path().join(held)).unwrap();
        stopping.lock().unwrap();
        let waits = tokio::spawn(start(start_one()));
        tokio::time::sleep(Duration::from_secs(9)).await;
        assert!(!waits.is_finished(), "it neither gave up nor went ahead");
        drop(stopping);
        waits.await.unwrap().unwrap().shutdown().await;

        let stuck = std::fs::File::create(dir.path().join(held)).unwrap();
        stuck.lock().unwrap();
        let err = start(start_one()).await.err().expect("must refuse");
        assert_eq!(err.kind(), std::io::ErrorKind::AddrInUse, "{err}");
    }
}

#[tokio::test]
async fn non_socket_at_socket_path_is_not_removed() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("clerse.sock");
    std::fs::write(&sock, "precious").unwrap();
    let config = config(dir.path(), "clerse.sock", "clerse.db");
    assert!(start(config).await.is_err());
    assert_eq!(std::fs::read_to_string(&sock).unwrap(), "precious");
}

#[tokio::test]
async fn files_and_dirs_are_private() {
    let env = Env::new("allow").await;
    let d = env.dir.path();
    let mode = |p: PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(d.join("run")), 0o700);
    assert_eq!(mode(d.join("run/clerse.sock")), 0o600);
    assert_eq!(mode(d.join("run/clerse.sock.key")), 0o600);
    assert_eq!(mode(d.join("data")), 0o700);
    assert_eq!(mode(d.join("data/clerse.db")), 0o600);
}

#[tokio::test]
async fn pre_existing_dirs_are_not_chmodded() {
    let dir = tempfile::tempdir().unwrap();
    let mine = dir.path().join("mine");
    std::fs::create_dir(&mine).unwrap();
    std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o755)).unwrap();
    let config = config(dir.path(), "mine/clerse.sock", "mine/clerse.db");
    let handle = start(config).await.unwrap();
    assert_eq!(
        std::fs::metadata(&mine).unwrap().permissions().mode() & 0o777,
        0o755
    );
    handle.shutdown().await;
}

#[tokio::test]
async fn a_request_line_over_32_mb_is_refused_and_the_connection_closed() {
    let env = Env::new("allow").await;
    let s = UnixStream::connect(env.dir.path().join("run/clerse.sock"))
        .await
        .unwrap();
    let (rd, mut wr) = s.into_split();
    let mut lines = BufReader::new(rd).lines();
    let opens = json!({"id": 1, "method": "daemon.version", "params": {"key": env.key()}});
    wr.write_all(format!("{opens}\n").as_bytes()).await.unwrap();
    lines.next_line().await.unwrap().expect("the version");
    let chunk = vec![b'x'; 1 << 20];
    for _ in 0..33 {
        if wr.write_all(&chunk).await.is_err() {
            break;
        }
    }
    let _ = wr.shutdown().await;
    let answer = lines.next_line().await.unwrap().expect("an error line");
    assert!(
        answer.contains("bad_request") && answer.contains("32 MB"),
        "{answer}"
    );
    assert!(
        lines.next_line().await.unwrap().is_none(),
        "connection closed"
    );
}

#[tokio::test]
async fn project_files_rpc_returns_matching_files_over_the_socket() {
    let env = Env::new("allow").await;
    let proj_dir = env.dir.path().join("proj");
    std::fs::create_dir_all(proj_dir.join("src")).unwrap();
    std::fs::write(proj_dir.join("README.md"), "# hi\n").unwrap();
    std::fs::write(proj_dir.join("src/main.rs"), "fn main() {}\n").unwrap();

    let mut c = env.client().await;
    let (pid, _) = c.setup(&env.proj()).await;

    let all = c.call("project.files", json!({"project_id": pid})).await;
    assert_eq!(
        all,
        json!({"files": ["README.md", "src/main.rs"], "truncated": false})
    );

    let filtered = c
        .call(
            "project.files",
            json!({"project_id": pid, "query": "main", "limit": 10}),
        )
        .await;
    assert_eq!(
        filtered,
        json!({"files": ["src/main.rs"], "truncated": false})
    );

    let err = c
        .try_call("project.files", json!({"project_id": 9999}))
        .await;
    assert_eq!(err.unwrap_err().0, wire_code(ErrorCode::NotFound));
}

#[test]
fn an_argument_is_answered_without_a_daemon() {
    let dir = tempfile::tempdir().unwrap();
    let asked = |arg: &str| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_clerse-daemon"))
            .arg(arg)
            .env_clear()
            .env("HOME", dir.path())
            .env("CLERSE_SOCKET", dir.path().join("clerse.sock"))
            .env("CLERSE_DATA_DIR", dir.path().join("data"))
            .env("CLERSE_CODEX_BIN", "none")
            .env("CLERSE_AGY_BIN", "none")
            .output()
            .unwrap();
        let text = |b| String::from_utf8(b).unwrap();
        (out.status.code(), text(out.stdout), text(out.stderr))
    };
    for help in ["-h", "--help"] {
        let (code, out, err) = asked(help);
        assert_eq!((code, err.as_str()), (Some(0), ""));
        assert!(out.starts_with("Usage: clerse-daemon"), "{out}");
    }
    let version = concat!("clerse-daemon ", env!("CARGO_PKG_VERSION"), "\n");
    for v in ["-V", "--version"] {
        assert_eq!(asked(v), (Some(0), version.into(), String::new()));
    }
    for wrong in ["--halp", "/some/folder"] {
        let (code, out, err) = asked(wrong);
        assert_eq!((code, out.as_str()), (Some(2), ""));
        assert_eq!(err.lines().count(), 1, "{err}");
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn the_clerse_folders_are_where_the_variables_say() {
    let (data, home) = ("CLERSE_DATA_DIR", "CLERSE_HOME");
    for (set, folder) in [
        (vec![], ".clerse/x"),
        (vec![(home, "")], ".clerse/x"),
        (vec![(data, "data")], "data/projects/x"),
        (vec![(data, "data"), (home, "mine")], "mine/x"),
    ] {
        let env = Env {
            dir: tempfile::tempdir().unwrap(),
            daemon: None,
            codex_bin: None,
            agy_bin: None,
        };
        let d = env.dir.path().canonicalize().unwrap();
        let mut daemon = tokio::process::Command::new(env!("CARGO_BIN_EXE_clerse-daemon"))
            .current_dir(&d)
            .env_clear()
            .env("HOME", &d)
            .env("CLERSE_SOCKET", d.join("run/clerse.sock"))
            .env("CLERSE_CLAUDE_BIN", "none")
            .env("CLERSE_CODEX_BIN", "none")
            .env("CLERSE_AGY_BIN", "none")
            .envs(set.clone())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        until("it is up", || {
            std::os::unix::net::UnixStream::connect(d.join("run/clerse.sock")).is_ok()
        })
        .await;
        let mut c = env.client().await;
        let p = c.ask("project.create", json!({"name": "x"})).await;
        assert_eq!(p["home"], json!(d.join(folder)), "{set:?}");
        assert!(d.join(folder).join("CLAUDE.md").is_file());
        assert_eq!(d.join(".clerse").exists(), folder == ".clerse/x");
        c.call("daemon.stop", json!({})).await;
        let ended = timeout(Duration::from_secs(30), daemon.wait()).await;
        assert!(ended.expect("it stops").unwrap().success());
    }
}

const QUOTES: &str = "clerse-daemon: warn: a btw ran TaskCreate {\"subject\":\"Quittenbaum\"}\n";

struct Updated {
    dir: tempfile::TempDir,
    db: Db,
}

impl Updated {
    fn from_v0_2_1() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("data")).unwrap();
        let db = Db::open(&dir.path().join("data/canvas.db"));
        db.run("PRAGMA foreign_keys = OFF");
        db.run(include_str!("../../migrations/0001_v0.2.0.sql"));
        db.run(include_str!("../../migrations/0002_deny_notes.sql"));
        db.run(include_str!("../../migrations/0003_tool_outputs.sql"));
        db.run(include_str!("../../src/data/store/old/v0.2.1.sql"));
        db.run("PRAGMA user_version = 3");
        std::fs::write(dir.path().join("data/daemon.log"), QUOTES).unwrap();
        Self { dir, db }
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("data/daemon.log")).unwrap()
    }

    fn appends_to(&self, file: &str) -> Stdio {
        let mut log = std::fs::File::options();
        let log = log.append(true).open(self.dir.path().join(file));
        log.unwrap().into()
    }

    fn start(&self, stderr: Stdio) -> tokio::process::Child {
        let d = self.dir.path();
        tokio::process::Command::new(env!("CARGO_BIN_EXE_clerse-daemon"))
            .env("CLERSE_SOCKET", d.join("run/clerse.sock"))
            .env("CLERSE_DATA_DIR", d.join("data"))
            .env_remove("CLERSE_HOME")
            .env("CLERSE_TRANSCRIPTS_DIR", d.join("transcripts"))
            .env("CLERSE_TASKS_DIR", d.join("tasks"))
            .env("CLERSE_CLAUDE_BIN", "none")
            .env("CLERSE_CODEX_BIN", "none")
            .env("CLERSE_AGY_BIN", "none")
            .env("CLERSE_START_NOTE", d.join("note"))
            .stderr(stderr)
            .kill_on_drop(true)
            .spawn()
            .unwrap()
    }

    async fn gives_up(&self, stderr: Stdio, reached: i64) -> String {
        let ended = self.start(stderr).wait_with_output();
        let ended = timeout(Duration::from_secs(30), ended).await;
        let ended = ended.expect("it gives up").unwrap();
        assert_eq!(ended.status.code(), Some(1));
        let version: i64 = self.db.value("PRAGMA user_version", []);
        assert_eq!(version, reached);
        String::from_utf8(ended.stderr).unwrap()
    }

    async fn log_after_a_start(&self) -> String {
        self.log_after_a_start_with(self.appends_to("data/daemon.log"))
            .await
    }

    async fn log_after_a_start_with(&self, stderr: Stdio) -> String {
        let mut daemon = self.start(stderr);
        let socket = self.dir.path().join("run/clerse.sock");
        until("it is up", || {
            std::os::unix::net::UnixStream::connect(&socket).is_ok()
        })
        .await;
        daemon.kill().await.unwrap();
        self.log()
    }
}

#[tokio::test]
async fn the_app_is_told_of_the_cleaning_once_and_never_for_a_new_database() {
    let updated = Updated::from_v0_2_1();
    let note = updated.dir.path().join("note");
    let mut told = vec![];
    for start in ["after the update", "again", "with no database"] {
        if start == "with no database" {
            std::fs::remove_dir_all(updated.dir.path().join("data")).unwrap();
            std::fs::create_dir(updated.dir.path().join("data")).unwrap();
            std::fs::write(updated.dir.path().join("data/daemon.log"), "").unwrap();
        }
        std::fs::write(&note, "").unwrap();
        updated.log_after_a_start().await;
        told.push(std::fs::read_to_string(&note).unwrap());
    }
    assert_eq!(told, ["Cleaning up your canvases once", "", ""]);
}

#[tokio::test]
async fn no_client_can_say_that_the_old_words_are_gone() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let db = Db::open(&env.dir.path().join("data/clerse.db"));
    db.run("DELETE FROM settings WHERE key = 'old_words_gone'");
    for value in [json!(true), json!(false), json!(null)] {
        let set = json!({"scope": "global", "key": "old_words_gone", "value": value});
        let (code, _) = c.try_ask("settings.set", set).await.unwrap_err();
        assert_eq!(code, "bad_request");
        let marks = "SELECT COUNT(*) FROM settings WHERE key = 'old_words_gone'";
        assert_eq!(db.value::<i64>(marks, []), 0);
    }
}

const ANEW: &str = "clerse-daemon: the log begins anew: older versions quoted chats in it\n";

#[tokio::test]
async fn an_update_empties_the_log_once() {
    let updated = Updated::from_v0_2_1();
    let first = updated.log_after_a_start().await;
    assert!(first.starts_with(ANEW), "{first}");
    let second = updated.log_after_a_start().await;
    assert!(second.starts_with(&first), "{first}\n{second}");
    assert_eq!(second.matches(ANEW).count(), 1, "{second}");
}

#[tokio::test]
async fn an_update_that_breaks_off_leaves_the_log_until_it_works() {
    let updated = Updated::from_v0_2_1();
    updated.db.run("CREATE TABLE chat_repos (in_the_way)");
    updated
        .gives_up(updated.appends_to("data/daemon.log"), 10)
        .await;
    let log = updated.log();
    assert!(
        log.starts_with(QUOTES) && log.contains("chat_repos"),
        "{log}"
    );

    updated.db.run("DROP TABLE chat_repos");
    let log = updated.log_after_a_start().await;
    assert!(log.starts_with(ANEW), "{log}");
}

#[tokio::test]
async fn an_update_empties_the_log_of_clerse_wherever_its_messages_go() {
    let updated = Updated::from_v0_2_1();
    let log = updated.log_after_a_start_with(Stdio::null()).await;
    assert_eq!(log, "");

    let updated = Updated::from_v0_2_1();
    let shared = updated.dir.path().join("shared.log");
    std::fs::write(&shared, "of another program\n").unwrap();
    let to_shared = updated.appends_to("shared.log");
    let log = updated.log_after_a_start_with(to_shared).await;
    assert_eq!(log, "");
    let shared = std::fs::read_to_string(shared).unwrap();
    let said = shared.strip_prefix("of another program\n");
    assert!(said.is_some_and(|said| said.contains(ANEW)), "{shared}");
}

#[tokio::test]
async fn an_update_that_cannot_empty_the_log_waits_until_it_can() {
    let updated = Updated::from_v0_2_1();
    let log = updated.dir.path().join("data/daemon.log");
    let may = |mode| {
        std::fs::set_permissions(&log, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    may(0o400);
    let said = updated.gives_up(Stdio::piped(), 11).await;
    assert!(said.contains(log.to_str().unwrap()), "{said}");
    assert!(said.contains("Permission denied"), "{said}");
    assert_eq!(updated.log(), QUOTES);

    may(0o600);
    let log = updated.log_after_a_start().await;
    assert!(log.starts_with(ANEW), "{log}");
}

const CRASHES: &str = "CLERSE_TEST_CRASHES";

struct PanicsWhenWritten;

impl std::fmt::Display for PanicsWhenWritten {
    fn fmt(&self, _: &mut std::fmt::Formatter) -> std::fmt::Result {
        panic!("written with quokka")
    }
}

async fn crash(how: &str) {
    if how == "without words" {
        clerse_daemon::log::panics_without_words();
    }
    let task = tokio::spawn(async { panic!("cut inside quokka") });
    assert!(task.await.unwrap_err().is_panic());
    let in_a_line = async { clerse_daemon::eprintln!("{PanicsWhenWritten}") };
    assert!(tokio::spawn(in_a_line).await.unwrap_err().is_panic());
    clerse_daemon::eprintln!("still running");
}

async fn said_by_a_crash(how: &str, backtrace: &str) -> String {
    let this_test = "startup::a_panic_logs_its_place_and_no_words";
    let child = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", this_test, "--nocapture"])
        .env(CRASHES, how)
        .env("RUST_BACKTRACE", backtrace)
        .env_remove("RUST_LIB_BACKTRACE")
        .kill_on_drop(true)
        .output();
    let ended = timeout(Duration::from_secs(20), child).await;
    let ended = ended.expect("a panic does not hang").unwrap();
    let said = String::from_utf8(ended.stderr).unwrap();
    assert!(ended.status.success(), "{said}");
    assert!(said.contains("still running\n"), "{said}");
    said
}

#[tokio::test]
async fn a_panic_logs_its_place_and_no_words() {
    if let Ok(how) = std::env::var(CRASHES) {
        return crash(&how).await;
    }
    let usual = said_by_a_crash("as usual", "0").await;
    assert_eq!(usual.matches("quokka").count(), 2, "{usual}");

    for backtrace in ["0", "1"] {
        let said = said_by_a_crash("without words", backtrace).await;
        assert!(!said.contains("quokka"), "{said}");
        let places: Vec<_> = (said.lines())
            .filter(|line| line.starts_with("clerse-daemon: panicked at "))
            .collect();
        assert_eq!(places.len(), 2, "{said}");
        for place in places {
            let (_, at) = place.split_once("tests/daemon/startup.rs:").expect(place);
            let line = at.split(':').next().unwrap();
            assert!(line.parse::<u32>().is_ok(), "{place}");
            assert!(place.contains(" in thread "), "{place}");
        }
        let traced = said.contains("startup::crash");
        assert_eq!(traced, backtrace == "1", "{said}");
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn may_be_dumped(pid: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    let owner = |pid: &str| {
        let environ = std::fs::metadata(format!("/proc/{pid}/environ"));
        environ.unwrap().uid()
    };
    owner(&pid.to_string()) == owner("self")
}

#[cfg(target_os = "linux")]
fn first_opens_the_socket_itself(cli: &Path, dir: &Path) {
    let script = std::fs::read_to_string(cli).unwrap();
    let opens = format!(
        r#"#!/bin/sh
d='{}'
if mkfifo "$d/open"; then
  key=$(cat "$d/run/clerse.sock.key")
  CLERSE_AGENT_SOCKET=$d/run/clerse.sock \
    CLERSE_AGENT_KEY='{{"id": 1, "method": "daemon.version", "params": {{"key": "'$key'"}}}}' \
    '{}' agent-tools <"$d/open" | head -n 1 3>"$d/open" >"$d/answer"
fi
"#,
        dir.display(),
        env!("CARGO_BIN_EXE_clerse-daemon")
    );
    std::fs::write(cli, script.replacen("#!/bin/sh\n", &opens, 1)).unwrap();
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_crash_of_the_daemon_leaves_no_memory_on_the_disk_and_its_clis_stay_normal() {
    let env = Env::new("deny").await;
    first_opens_the_socket_itself(&env.dir.path().join("claude.sh"), env.dir.path());
    let daemon = Daemon::new(env).await;
    assert!(!may_be_dumped(daemon.child.id().unwrap()));

    let mut window = daemon.env.client().await;
    let (_, root) = window.setup(&daemon.env.proj()).await;
    window.start(root, "write").await.unwrap();
    window.control_request().await;
    let log = daemon.env.log();
    let cli = log
        .lines()
        .filter_map(|l| l.strip_prefix("pid "))
        .next_back();
    assert!(may_be_dumped(cli.unwrap().parse().unwrap()));

    let answer = std::fs::read_to_string(daemon.env.dir.path().join("answer")).unwrap();
    assert!(answer.contains("started by an agent"), "{answer}");
}
