use crate::harness::*;
#[cfg(target_os = "linux")]
use crate::startup::may_be_dumped;
use clerse_protocol::{BridgeLine, BridgeSays, NoBridge};
use serde_json::{Value, json};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::time::timeout;

const PROGRAM: &str = env!("CARGO_BIN_EXE_clerse-daemon");
const BUILD: &str = "0123456789abcdef";

fn program(program: &Path, home: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .current_dir(home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    command
}

fn data_of(home: &Path) -> PathBuf {
    home.join(".local/share/clerse")
}

async fn line_of(from: &mut (impl AsyncBufRead + Unpin)) -> String {
    let mut line = String::new();
    let read = timeout(WAIT, from.read_line(&mut line)).await;
    read.expect("a line in time").unwrap();
    line
}

struct Daemon {
    home: tempfile::TempDir,
    process: Child,
}

impl Daemon {
    async fn start(data: &str) -> Daemon {
        let home = tempfile::tempdir().unwrap();
        let mut daemon = program(PROGRAM.as_ref(), home.path());
        daemon
            .env("CLERSE_SOCKET", home.path().join("s/clerse.sock"))
            .env("CLERSE_DATA_DIR", home.path().join(data))
            .envs(["CLERSE_CLAUDE_BIN", "CLERSE_CODEX_BIN", "CLERSE_AGY_BIN"].map(|k| (k, "none")));
        let mut process = daemon.spawn().unwrap();
        let mut says = BufReader::new(process.stderr.take().unwrap());
        while !line_of(&mut says).await.contains("listening on") {}
        tokio::spawn(async move { says.read_to_end(&mut vec![]).await });
        Daemon { home, process }
    }

    fn socket(&self) -> PathBuf {
        self.home.path().join("s/clerse.sock")
    }
}

struct Bridge {
    process: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
}

impl Bridge {
    fn start(mut command: Command) -> Bridge {
        let mut process = command.arg("connect").spawn().unwrap();
        Bridge {
            to: process.stdin.take().unwrap(),
            from: BufReader::new(process.stdout.take().unwrap()),
            process,
        }
    }

    fn at(home: &Path) -> Bridge {
        Bridge::start(program(PROGRAM.as_ref(), home))
    }

    async fn first(&mut self) -> BridgeLine {
        let line = line_of(&mut self.from).await;
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("no line of a bridge: {e}"))
    }

    async fn key(&mut self) -> String {
        match self.first().await.says {
            BridgeSays::Key { key } => key,
            BridgeSays::No { no, why } => panic!("{no:?}: {why}"),
        }
    }

    async fn no(mut self) -> (NoBridge, String) {
        let first = self.first().await;
        let ended = timeout(WAIT, self.process.wait()).await;
        assert!(ended.expect("it ends").unwrap().success());
        match first.says {
            BridgeSays::No { no, why } => (no, why),
            BridgeSays::Key { .. } => panic!("it gives a key"),
        }
    }

    async fn ask(&mut self, asked: Value) -> Value {
        let line = format!("{asked}\n");
        self.to.write_all(line.as_bytes()).await.unwrap();
        loop {
            let answer: Value = serde_json::from_str(&line_of(&mut self.from).await).unwrap();
            if answer["id"] == asked["id"] {
                return answer;
            }
        }
    }
}

fn opens(key: &str) -> Value {
    json!({"id": 1, "method": "daemon.version", "params": {"key": key}})
}

#[tokio::test]
async fn the_bridge_gives_the_key_and_passes_everything_on() {
    let mut daemon = Daemon::start(".local/share/clerse").await;
    let mut bridge = Bridge::at(daemon.home.path());
    let first = bridge.first().await;
    assert_eq!(first.clerse_bridge, 1);
    assert_eq!(first.release, env!("CARGO_PKG_VERSION"));
    assert_eq!(first.build, None, "it was not installed");
    let BridgeSays::Key { key } = first.says else {
        panic!("no key");
    };
    let there = std::fs::read_to_string(daemon.socket().with_extension("sock.key"));
    assert!(key == there.unwrap(), "another key");
    let opened = bridge.ask(opens(&key)).await;
    assert_eq!(opened["result"]["pid"], daemon.process.id().unwrap());

    let long = "x".repeat(2 << 20);
    let asked = json!({"id": 2, "method": "settings.set",
        "params": {"scope": "global", "key": "long", "value": long}});
    assert_eq!(bridge.ask(asked).await, json!({"id": 2, "result": null}));
    let asked = json!({"id": 3, "method": "settings.get",
        "params": {"scope": "global", "key": "long"}});
    assert!(bridge.ask(asked).await["result"] == long, "not the same");

    drop(bridge.to);
    let ended = timeout(WAIT, bridge.process.wait()).await;
    assert!(ended.expect("it ends with its client").unwrap().success());

    let mut second = Bridge::at(daemon.home.path());
    second.key().await;
    daemon.process.start_kill().unwrap();
    let ended = timeout(WAIT, second.process.wait()).await;
    ended.expect("it ends with the daemon").unwrap();
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_crash_of_the_bridge_leaves_no_memory_on_the_disk() {
    let daemon = Daemon::start(".local/share/clerse").await;
    let mut bridge = Bridge::at(daemon.home.path());
    bridge.key().await;
    assert!(!may_be_dumped(bridge.process.id().unwrap()));
}

#[tokio::test]
async fn an_installed_bridge_names_its_build_and_follows_the_link_to_the_data() {
    let daemon = Daemon::start("elsewhere").await;
    let home = daemon.home.path();
    assert_eq!(Bridge::at(home).no().await.0, NoBridge::NoDaemon);

    let installed = home.join(".local/lib/clerse");
    std::fs::create_dir_all(installed.join(BUILD)).unwrap();
    std::fs::copy(PROGRAM, installed.join(BUILD).join("clerse-daemon")).unwrap();
    symlink(BUILD, installed.join("current")).unwrap();
    symlink(home.join("elsewhere"), installed.join("data")).unwrap();
    let current = installed.join("current/clerse-daemon");
    let mut bridge = Bridge::start(program(&current, home));
    let first = bridge.first().await;
    assert_eq!(first.build.as_deref(), Some(BUILD));
    assert!(matches!(first.says, BridgeSays::Key { .. }));
}

struct HeldByUs {
    home: tempfile::TempDir,
    lock: std::fs::File,
}

impl HeldByUs {
    fn new() -> HeldByUs {
        let home = tempfile::tempdir().unwrap();
        let data = data_of(home.path());
        std::fs::create_dir_all(&data).unwrap();
        let lock = std::fs::File::create(data.join("canvas.db.lock")).unwrap();
        lock.try_lock().unwrap();
        HeldByUs { home, lock }
    }

    fn socket(&self) -> PathBuf {
        data_of(self.home.path()).join("clerse.sock")
    }

    fn names_us(&mut self) {
        use std::io::Write;
        let us = json!({"pid": std::process::id(), "socket": self.socket()});
        write!(self.lock, "{us}").unwrap();
    }

    fn listens(&self) -> tokio::net::UnixListener {
        tokio::net::UnixListener::bind(self.socket()).unwrap()
    }
}

#[tokio::test]
async fn each_reason_for_no_connection_is_told_apart() {
    let home = tempfile::tempdir().unwrap();
    let (no, why) = Bridge::at(home.path()).no().await;
    assert_eq!(no, NoBridge::NoDaemon, "{why}");
    let left = std::fs::read_dir(home.path()).unwrap().count();
    assert_eq!(left, 0, "looking makes nothing");

    let mut ended = HeldByUs::new();
    ended.names_us();
    ended.lock.unlock().unwrap();
    let (no, why) = Bridge::at(ended.home.path()).no().await;
    assert_eq!(no, NoBridge::NoDaemon, "{why}");

    let daemon = Daemon::start(".local/share/clerse").await;
    std::fs::remove_file(daemon.socket().with_extension("sock.key")).unwrap();
    let (no, why) = Bridge::at(daemon.home.path()).no().await;
    assert_eq!(no, NoBridge::NoKey, "{why}");

    let mut silent = HeldByUs::new();
    silent.names_us();
    let _never_answers = silent.listens();
    let (no, why) = Bridge::at(silent.home.path()).no().await;
    assert_eq!(no, NoBridge::NoAnswer, "{why}");
}

#[tokio::test]
async fn the_bridge_waits_for_a_daemon_that_is_just_starting() {
    let mut daemon = HeldByUs::new();
    let mut bridge = Bridge::at(daemon.home.path());
    daemon.names_us();
    std::fs::write(daemon.socket().with_extension("sock.key"), "its key").unwrap();
    let listener = daemon.listens();
    let accepted = timeout(WAIT, listener.accept()).await;
    let (stream, _) = accepted.expect("the bridge comes").unwrap();
    let mut stream = BufReader::new(stream);
    let asked: Value = serde_json::from_str(&line_of(&mut stream).await).unwrap();
    assert_eq!(asked["method"], "daemon.version");
    assert_eq!(asked["params"], json!({}), "it gives the key to its client");
    let answer = json!({"id": asked["id"], "result": {"locked": true}});
    let line = format!("{answer}\n");
    stream.get_mut().write_all(line.as_bytes()).await.unwrap();
    assert!(bridge.key().await == "its key", "another key");
}

#[tokio::test]
async fn an_agent_that_runs_the_bridge_is_refused_with_the_right_key() {
    let env = Env::new("deny").await;
    let home = tempfile::tempdir().unwrap();
    let data = data_of(home.path());
    std::fs::create_dir_all(&data).unwrap();
    symlink(
        env.dir.path().join("data/clerse.db"),
        data.join("canvas.db"),
    )
    .unwrap();
    let mut bridge = Bridge::at(home.path());
    let key = bridge.key().await;
    assert!(key == env.key(), "another key");
    for asked in [
        opens(&key),
        json!({"id": 2, "method": "project.list", "params": {}}),
    ] {
        let answer = bridge.ask(asked).await;
        assert_eq!(answer["error"]["code"], "not_allowed", "{answer}");
        let why = answer["error"]["message"].as_str().unwrap();
        assert!(why.contains("started by an agent"), "{why}");
    }
}
