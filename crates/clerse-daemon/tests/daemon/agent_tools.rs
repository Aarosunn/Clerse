//! `clerse-daemon agent-tools`, the program a CLI starts to reach its chat's agent tools (ADR 0031).

use crate::harness::*;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::process::{Child, Command};
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(30);

fn relay(socket: &Path, key: &str) -> Child {
    Command::new(env!("CARGO_BIN_EXE_clerse-daemon"))
        .arg("agent-tools")
        .env("CLERSE_AGENT_SOCKET", socket)
        .env("CLERSE_AGENT_KEY", key)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap()
}

/// It says its key first, passes what both sides say as it is, and ends with either of them.
#[tokio::test]
async fn the_relay_says_its_key_and_passes_lines_until_one_side_closes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.sock");
    let listener = UnixListener::bind(&path).unwrap();
    for daemon_closes in [true, false] {
        let mut cli = relay(&path, "the-key");
        let (daemon, _) = timeout(LIMIT, listener.accept()).await.unwrap().unwrap();
        let mut daemon = BufReader::new(daemon);
        let mut stdin = cli.stdin.take().unwrap();
        let mut stdout = BufReader::new(cli.stdout.take().unwrap());
        let mut line = String::new();
        daemon.read_line(&mut line).await.unwrap();
        assert_eq!(line, "the-key\n");

        stdin
            .write_all("{\"id\": 1, \"ü\": 2}\n".as_bytes())
            .await
            .unwrap();
        line.clear();
        timeout(LIMIT, daemon.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(line, "{\"id\": 1, \"ü\": 2}\n");
        daemon
            .get_mut()
            .write_all(b"{\"result\": {}}\n")
            .await
            .unwrap();
        line.clear();
        timeout(LIMIT, stdout.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(line, "{\"result\": {}}\n");

        if daemon_closes {
            drop(daemon);
        } else {
            drop(stdin);
        }
        let ended = timeout(LIMIT, cli.wait()).await.expect("it ends").unwrap();
        assert!(ended.success(), "{ended}");
    }
}

/// The daemon answers nobody it did not give a key to; the socket is the user's alone, and goes
/// with the daemon.
#[tokio::test]
async fn without_a_key_of_the_daemon_nothing_is_answered() {
    let mut env = Env::new("allow").await;
    let socket = env.dir.path().join("run/clerse-agents.sock");
    let mode = std::fs::metadata(&socket).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    let mut cli = relay(&socket, &"0".repeat(64));
    let hello = b"{\"id\": 1, \"method\": \"initialize\", \"params\": {}}\n";
    // It may have been closed already.
    let _ = cli.stdin.as_mut().unwrap().write_all(hello).await;
    let mut said = String::new();
    let read = cli.stdout.as_mut().unwrap().read_to_string(&mut said);
    timeout(LIMIT, read).await.expect("it ends").unwrap();
    assert_eq!(said, "");

    env.daemon.take().unwrap().shutdown().await;
    assert!(!socket.exists());
}
