//! The daemon itself: socket, lock against a second daemon, restart, private files; and projects
//! basics.

use crate::harness::{Env, perm_of, wire_code};
use clerse_daemon::{Config, start};
use clerse_protocol::{EndReason, ErrorCode, Event, NodeStatus, PermissionOutcome};
use serde_json::json;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::time::timeout;

#[tokio::test]
async fn projects_start_empty_and_add_is_idempotent() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    assert_eq!(c.call("project.list", json!({})).await, json!([]));
    let p = c.call("project.add", json!({"path": env.proj()})).await;
    assert_eq!(p["name"], "proj");
    // Same dir through a different spelling → same project.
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

/// The CLIs are told their folder as text: one whose name is none would become another folder.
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

/// A new workspace is announced, also to a connection that has subscribed to none (a Hub with no
/// canvas open); adding its folder again is not.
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
    // Again, then a second folder: the next announcement is the second folder's.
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

/// An app after an update asks the daemon it finds which protocol it speaks, and may stop it: not
/// under a running turn unless it insists.
#[tokio::test]
async fn a_client_reads_the_version_and_stops_the_daemon() {
    let mut env = Env::new("deny").await; // blocks on its control_request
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

    // Only a stop that was accepted closes the door.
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
    // Not stopped yet: nothing starts that would be cut off at once.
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

/// A name given in the tab is kept with the chat, and goes with the title on `/clear`.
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
    let mut env = Env::new("deny").await; // blocks on its control_request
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
    let config = Config {
        socket: d.join("run/clerse.sock"),
        db_path: d.join("other.db"),
        claude_bin: "x".into(),
        codex_bin: None,
        agy_bin: None,
        transcripts_dir: d.join("transcripts"),
        agent_tools: None,
    };
    let err = start(config).await.err().expect("must refuse");
    assert!(err.to_string().contains("already listening"), "{err}");
    // Socket dir is private to the user.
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
    let config = Config {
        socket: d.join("run/clerse.sock"),
        db_path: d.join("data/clerse.db"),
        claude_bin: "x".into(),
        codex_bin: None,
        agy_bin: None,
        transcripts_dir: d.join("transcripts"),
        agent_tools: None,
    };
    let err = start(config).await.err().expect("must refuse");
    assert!(err.to_string().contains("already listening"), "{err}");
    assert_eq!(c.nodes(pid).await[1].status, NodeStatus::Streaming);
}

/// The daemon itself, with a full disk under its data and its log: the reply says so, the daemon
/// goes on, and what it could not write is written when it stops.
#[tokio::test]
async fn a_full_disk_ends_the_reply_and_not_the_daemon() {
    let mut env = Env::new("deny").await; // blocks on its control_request
    env.daemon.take().unwrap().shutdown().await;
    let d = env.dir.path();
    let full = std::fs::File::options()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let mut daemon = tokio::process::Command::new(env!("CARGO_BIN_EXE_clerse-daemon"))
        .env("CLERSE_SOCKET", d.join("run/clerse.sock"))
        .env("CLERSE_DATA_DIR", d.join("data"))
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
    let db = rusqlite::Connection::open(d.join("data/canvas.db")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER no_room BEFORE UPDATE ON nodes BEGIN SELECT RAISE(ABORT, 'no room'); END",
    )
    .unwrap();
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

    db.execute_batch("DROP TRIGGER no_room").unwrap();
    c.call("daemon.stop", json!({})).await;
    let ended = timeout(Duration::from_secs(30), daemon.wait()).await;
    assert!(ended.expect("it stops").unwrap().success());
    let status: String = db
        .query_row("SELECT status FROM nodes WHERE id = ?1", [read.id], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(status, "error");
}

/// A database that a development build made: the daemon starts on an empty one, keeps the old one
/// and says where, once.
#[tokio::test]
async fn a_database_of_a_development_build_is_put_aside_and_told_once() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("data/clerse.db");
    std::fs::create_dir(dir.path().join("data")).unwrap();
    let old = include_str!("../../src/data/store/old/v0.2.0-dev.sql");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(old).unwrap();
    conn.pragma_update(None, "user_version", 1).unwrap();
    drop(conn);
    let env = Env::build(dir, "allow", "").await;
    let mut c = env.client().await;
    let kept = env.dir.path().join("data/clerse.db.old");
    assert!(kept.exists());
    let first = c.call("daemon.version", json!({})).await;
    assert_eq!(first["put_aside"], json!(kept));
    let second = c.call("daemon.version", json!({})).await;
    assert!(second.get("put_aside").is_none(), "{second}");
    let (pid, root) = c.setup(&env.proj()).await;
    let nodes = c.nodes(pid).await;
    assert_eq!(nodes.iter().map(|n| n.id).collect::<Vec<_>>(), [root]);
}

/// The app shows what a daemon says about its start: the file, what is wrong with it, what to do.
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

/// With its own socket a second daemon would pass the first lock: the database has one too.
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
        let config = Config {
            socket: d.join("other.sock"),
            db_path: d.join(db),
            claude_bin: "x".into(),
            codex_bin: None,
            agy_bin: None,
            transcripts_dir: d.join("transcripts"),
            agent_tools: None,
        };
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
    let cfg = || Config {
        socket: dir.path().join("run/clerse.sock"),
        db_path: dir.path().join("data/clerse.db"),
        claude_bin: "x".into(),
        codex_bin: None,
        agy_bin: None,
        transcripts_dir: dir.path().join("transcripts"),
        agent_tools: None,
    };
    let tasks: Vec<_> = (0..4).map(|_| tokio::spawn(start(cfg()))).collect();
    let mut winners = Vec::new();
    for t in tasks {
        if let Ok(h) = t.await.unwrap() {
            winners.push(h);
        }
    }
    assert_eq!(winners.len(), 1);
    // The survivor serves.
    UnixStream::connect(dir.path().join("run/clerse.sock"))
        .await
        .unwrap();
}

/// A stopping daemon's socket is gone before its locks are (it closes the database in between):
/// the one an updated app starts then waits for it instead of giving up.
#[tokio::test(start_paused = true)]
async fn a_daemon_waits_for_one_that_is_stopping() {
    for held in ["clerse.sock.lock", "clerse.db.lock"] {
        let dir = tempfile::tempdir().unwrap();
        let config = || Config {
            socket: dir.path().join("clerse.sock"),
            db_path: dir.path().join("clerse.db"),
            claude_bin: "x".into(),
            codex_bin: None,
            agy_bin: None,
            transcripts_dir: dir.path().join("transcripts"),
            agent_tools: None,
        };
        let stopping = std::fs::File::create(dir.path().join(held)).unwrap();
        stopping.lock().unwrap();
        let waits = tokio::spawn(start(config()));
        tokio::time::sleep(Duration::from_secs(9)).await;
        assert!(!waits.is_finished(), "it neither gave up nor went ahead");
        drop(stopping);
        waits.await.unwrap().unwrap().shutdown().await;

        // One that never ends is not waited for forever.
        let stuck = std::fs::File::create(dir.path().join(held)).unwrap();
        stuck.lock().unwrap();
        let err = start(config()).await.err().expect("must refuse");
        assert_eq!(err.kind(), std::io::ErrorKind::AddrInUse, "{err}");
    }
}

#[tokio::test]
async fn non_socket_at_socket_path_is_not_removed() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("clerse.sock");
    std::fs::write(&sock, "precious").unwrap();
    let config = Config {
        socket: sock.clone(),
        db_path: dir.path().join("clerse.db"),
        claude_bin: "x".into(),
        codex_bin: None,
        agy_bin: None,
        transcripts_dir: dir.path().join("transcripts"),
        agent_tools: None,
    };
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
    assert_eq!(mode(d.join("data")), 0o700);
    assert_eq!(mode(d.join("data/clerse.db")), 0o600);
}

#[tokio::test]
async fn pre_existing_dirs_are_not_chmodded() {
    // CLERSE_SOCKET may point into a user's own dir (even $HOME); never tighten those.
    let dir = tempfile::tempdir().unwrap();
    let mine = dir.path().join("mine");
    std::fs::create_dir(&mine).unwrap();
    std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o755)).unwrap();
    let config = Config {
        socket: mine.join("clerse.sock"),
        db_path: mine.join("clerse.db"),
        claude_bin: "x".into(),
        codex_bin: None,
        agy_bin: None,
        transcripts_dir: dir.path().join("transcripts"),
        agent_tools: None,
    };
    let handle = start(config).await.unwrap();
    assert_eq!(
        std::fs::metadata(&mine).unwrap().permissions().mode() & 0o777,
        0o755
    );
    handle.shutdown().await;
}

#[tokio::test]
async fn a_request_line_over_32_mb_is_refused_and_the_connection_closed() {
    // No newline for 33 MB used to be buffered whole.
    let env = Env::new("allow").await;
    let s = UnixStream::connect(env.dir.path().join("run/clerse.sock"))
        .await
        .unwrap();
    let (rd, mut wr) = s.into_split();
    let chunk = vec![b'x'; 1 << 20];
    for _ in 0..33 {
        if wr.write_all(&chunk).await.is_err() {
            break; // the daemon already closed
        }
    }
    let _ = wr.shutdown().await;
    let mut lines = BufReader::new(rd).lines();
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

/// `--help`, `--version` and a mistake start no daemon: no socket, no data, no log.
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
