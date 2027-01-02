use crate::harness::Db;
use clerse_protocol::{InstallLine, Installing, PROTOCOL};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::Duration;

const PROGRAM: &str = env!("CARGO_BIN_EXE_clerse-daemon");
const FAKE_CLAUDE: &str = env!("CARGO_BIN_EXE_clerse-fake-claude");
const OURS: &str = env!("CARGO_PKG_VERSION");
const LIMIT: Duration = Duration::from_secs(60);
const OLD: &str = "00000000000000aa";
const NEW: &str = "00000000000000bb";
const NEWER: &str = "00000000000000cc";

fn program_with(word: &str, other: &str) -> Vec<u8> {
    assert_eq!(word.len(), other.len());
    let change = format!("s/{}/{other}/g", word.replace('.', "\\."));
    let mut sed = Command::new("sed");
    let sed = sed.env("LC_ALL", "C").args([&change, PROGRAM]);
    let changed = sed.output().unwrap().stdout;
    let program = fs::read(PROGRAM).unwrap();
    assert_eq!(changed.len(), program.len());
    assert!(changed != program, "{word} is not in the program");
    changed
}

fn of_release(release: &str) -> Vec<u8> {
    program_with(OURS, release)
}

fn that_does_not_start() -> Vec<u8> {
    program_with("INSERT INTO event_runs", "INSERT INTO event_nope")
}

struct Home(tempfile::TempDir);

struct Installer {
    process: Child,
    says: BufReader<ChildStdout>,
}

struct Daemon {
    says: BufReader<UnixStream>,
    version: Value,
}

impl Home {
    fn new() -> Home {
        let home = Home(tempfile::tempdir().unwrap());
        let claude = format!(
            "#!/bin/sh\n(echo; env) > '{}/environment'\nexec '{FAKE_CLAUDE}' \"$@\"\n",
            home.0.path().display()
        );
        fs::write(home.claude(), claude).unwrap();
        fs::set_permissions(home.claude(), fs::Permissions::from_mode(0o700)).unwrap();
        home
    }

    fn claude(&self) -> PathBuf {
        self.0.path().join("claude")
    }

    fn with(build: &str, program: &[u8]) -> Home {
        let home = Home::new();
        home.put(build, program);
        let line = home.install(build);
        assert_eq!(line.is, Installing::Done, "{line:?}");
        home
    }

    fn root(&self) -> PathBuf {
        self.0.path().join(".local/lib/clerse")
    }

    fn data(&self) -> PathBuf {
        self.0.path().join(".local/share/clerse")
    }

    fn put(&self, build: &str, program: &[u8]) {
        let folder = self.root().join(build);
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("clerse-daemon");
        fs::write(&file, program).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn command(&self, program: &Path) -> Command {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"));
        let fixture = fixture.join("../../dev/fixtures/claude/deny.ndjson");
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.0.path())
            .env("SSH_CONNECTION", "127.0.0.1 1 127.0.0.1 2")
            .env("CLERSE_CLAUDE_BIN", self.claude())
            .env("FAKE_CLAUDE_FIXTURE", fixture)
            .envs(["CLERSE_CODEX_BIN", "CLERSE_AGY_BIN"].map(|name| (name, "none")))
            .current_dir(self.0.path());
        command
    }

    fn start_install(&self, build: &str, more: &[&str]) -> Installer {
        let mut installer = self.command(&self.root().join(build).join("clerse-daemon"));
        let installer = installer.arg("install").args(more);
        let installer = installer.stdin(Stdio::null()).stdout(Stdio::piped());
        let mut process = installer.spawn().unwrap();
        let says = BufReader::new(process.stdout.take().unwrap());
        Installer { process, says }
    }

    fn install(&self, build: &str) -> InstallLine {
        self.start_install(build, &[]).last()
    }

    fn current(&self) -> Option<String> {
        let current = fs::read_link(self.root().join("current")).ok()?;
        Some(current.to_str().unwrap().to_owned())
    }

    fn holder(&self) -> Option<clerse_protocol::Holder> {
        match clerse_protocol::holder(&self.data().join("canvas.db")).unwrap() {
            clerse_protocol::Held::By(by) => Some(by),
            _ => None,
        }
    }

    fn daemon(&self) -> Daemon {
        let by = self.holder().expect("a daemon runs");
        let key = clerse_protocol::read_key(&clerse_protocol::key_path(&by.socket)).unwrap();
        let stream = UnixStream::connect(&by.socket).unwrap();
        stream.set_read_timeout(Some(LIMIT)).unwrap();
        let mut daemon = Daemon {
            says: BufReader::new(stream),
            version: Value::Null,
        };
        daemon.version = daemon.ask("daemon.version", json!({"key": key}));
        assert_eq!(daemon.version["pid"], by.pid);
        daemon
    }

    fn pid(&self) -> u32 {
        self.holder().expect("a daemon runs").pid
    }

    fn end_daemon(&self, signal: Signal) {
        let Some(by) = self.holder() else { return };
        let process = watched(by.pid);
        pidfd_send_signal(&process, signal).unwrap();
        has_ended(&process);
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        self.end_daemon(Signal::KILL);
    }
}

impl Installer {
    fn next(&mut self) -> Option<InstallLine> {
        let mut line = String::new();
        self.says.read_line(&mut line).unwrap();
        (!line.is_empty()).then(|| serde_json::from_str(&line).unwrap())
    }

    fn last(mut self) -> InstallLine {
        let lines: Vec<_> = std::iter::from_fn(|| self.next()).collect();
        assert!(self.process.wait().unwrap().success());
        let (last, before) = lines.split_last().expect("it says something");
        assert!(before.iter().all(|line| line.is == Installing::Doing));
        last.clone()
    }
}

impl Daemon {
    fn ask(&mut self, method: &str, params: Value) -> Value {
        let asked = json!({"id": 7, "method": method, "params": params});
        writeln!(self.says.get_mut(), "{asked}").unwrap();
        let answer = self.hear(|said| said["id"] == 7);
        assert!(answer.get("error").is_none(), "{method}: {answer}");
        answer["result"].clone()
    }

    fn hear(&mut self, is_it: impl Fn(&Value) -> bool) -> Value {
        loop {
            let mut line = String::new();
            assert!(self.says.read_line(&mut line).unwrap() > 0, "it ended");
            let said = serde_json::from_str(&line).unwrap();
            if is_it(&said) {
                return said;
            }
        }
    }

    fn reply_that_waits(&mut self, folder: &Path) -> Value {
        let project = self.ask("project.add", json!({"path": folder}));
        let project = json!({"project_id": project["id"]});
        self.ask("events.subscribe", project.clone());
        let chat = self.ask("branch.create", project);
        let sent = json!({"node_id": chat["id"], "prompt": "write"});
        let sent = self.ask("turn.send", sent);
        self.hear(|said| said["event"] == "control_request");
        sent["assistant_node"]["id"].clone()
    }

    fn stop_reply(&mut self, reply: &Value) {
        self.ask("turn.cancel", json!({"node_id": reply}));
        let has_ended = |said: &Value| {
            said["event"] == "project_activity"
                && said.get("running_since").is_none_or(Value::is_null)
        };
        self.hear(has_ended);
    }
}

fn watched(pid: u32) -> OwnedFd {
    let pid = Pid::from_raw(pid as i32).unwrap();
    pidfd_open(pid, PidfdFlags::empty()).unwrap()
}

fn has_ended(process: &OwnedFd) {
    let limit = Timespec::try_from(LIMIT).unwrap();
    let mut end = [PollFd::new(process, PollFlags::IN)];
    assert_eq!(poll(&mut end, Some(&limit)), Ok(1), "it lives on");
}

fn field(pid: u32, nth: usize) -> String {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let after_name = stat.rsplit_once(") ").unwrap().1;
    after_name.split(' ').nth(nth - 3).unwrap().to_owned()
}

#[test]
fn a_first_install_starts_a_daemon_of_its_own_session_on_the_usual_data() {
    let home = Home::with(NEW, &fs::read(PROGRAM).unwrap());
    assert_eq!(home.current().as_deref(), Some(NEW));
    let data = fs::read_link(home.root().join("data")).unwrap();
    assert_eq!(data, home.data());
    let pid = home.pid();
    assert_eq!(field(pid, 6), pid.to_string(), "its own session");
    home.daemon().reply_that_waits(home.0.path());
    let environment = fs::read_to_string(home.0.path().join("environment")).unwrap();
    assert!(
        environment.contains("\nHOME=") && !environment.contains("SSH_"),
        "{environment}"
    );
    assert_eq!(
        home.holder().unwrap().socket,
        home.data().join("clerse.sock")
    );
    let log = home.data().join("daemon.log");
    assert_eq!(fs::metadata(log).unwrap().mode() & 0o777, 0o600);

    let again = home.install(NEW);
    assert_eq!(
        (again.is, again.release.as_deref()),
        (Installing::Done, Some(OURS))
    );
    assert_eq!(home.pid(), pid, "the one that runs goes on");
}

#[test]
fn what_ended_is_started_again_and_two_kills_in_a_row_are_told() {
    let home = Home::with(NEW, &fs::read(PROGRAM).unwrap());
    home.end_daemon(Signal::TERM);
    assert_eq!(home.install(NEW).why, None);
    for told in [false, true] {
        home.end_daemon(Signal::KILL);
        let line = home.install(NEW);
        assert_eq!(line.is, Installing::Done);
        let why = line.why.unwrap_or_default();
        assert_eq!(why.contains("loginctl enable-linger"), told, "{why}");
    }
}

#[test]
fn an_update_waits_for_a_reply_and_then_replaces_the_old_daemon() {
    let home = Home::with(OLD, &of_release("0.0.1"));
    let old = home.pid();
    let mut window = home.daemon();
    assert_eq!(window.version["version"], "0.0.1");
    let reply = window.reply_that_waits(home.0.path());
    home.put(NEW, &fs::read(PROGRAM).unwrap());
    let busy = home.install(NEW);
    assert_eq!(busy.is, Installing::Busy, "{busy:?}");
    assert_eq!(busy.work.unwrap().turns, 1);
    assert_eq!((home.pid(), home.current().as_deref()), (old, Some(OLD)));

    window.stop_reply(&reply);
    for build in ["00000000000000dd", "0000000000000ee0.part-1"] {
        fs::create_dir(home.root().join(build)).unwrap();
    }
    let done = home.install(NEW);
    assert_eq!(done.is, Installing::Done, "{done:?}");
    assert_eq!(home.current().as_deref(), Some(NEW));
    let mut now = home.daemon();
    assert_eq!(now.version["version"], OURS);
    assert_eq!(now.version["protocol"], PROTOCOL);
    assert_eq!(
        now.ask("project.list", json!({})).as_array().unwrap().len(),
        1
    );
    let left = |build: &str| home.root().join(build).exists();
    assert!(left(OLD) && left(NEW) && left("0000000000000ee0.part-1"));
    assert!(!left("00000000000000dd"), "older than the last one");
    assert!(!home.data().join("canvas.db.try").exists());
}

#[test]
fn restart_now_ends_the_reply() {
    let home = Home::with(OLD, &of_release("0.0.1"));
    home.daemon().reply_that_waits(home.0.path());
    home.put(NEW, &fs::read(PROGRAM).unwrap());
    let done = home.start_install(NEW, &["--force"]).last();
    assert_eq!(done.is, Installing::Done, "{done:?}");
    assert_eq!(home.daemon().version["version"], OURS);
}

#[test]
fn a_new_version_that_does_not_start_gives_way_to_the_old_one() {
    let home = Home::with(OLD, &of_release("0.0.1"));
    home.put(NEW, &that_does_not_start());
    let failed = home.install(NEW);
    assert_eq!(failed.is, Installing::Failed);
    let why = failed.why.unwrap();
    assert!(
        why.contains("event_nope") && why.contains("runs again"),
        "{why}"
    );
    assert_eq!(home.current().as_deref(), Some(OLD));
    assert_eq!(home.daemon().version["version"], "0.0.1");
}

#[test]
fn a_new_version_that_fails_after_the_upgrade_names_the_copy() {
    let home = Home::with(OLD, &of_release("0.0.1"));
    home.end_daemon(Signal::TERM);
    let db = Db::open(&home.data().join("canvas.db"));
    let now: i64 = db.value("PRAGMA user_version", ());
    db.run(&format!(
        "DROP TABLE event_changes; PRAGMA user_version = {}",
        now - 1
    ));
    drop(db);
    home.put(NEW, &that_does_not_start());
    let failed = home.install(NEW);
    let why = failed.why.unwrap();
    let copy = format!("canvas.db.v{}.bak", now - 1);
    assert!(why.contains(&copy), "{why}");
    assert!(home.data().join(copy).exists());
    assert_eq!(home.current().as_deref(), Some(NEW), "nothing is put back");
}

#[test]
fn a_newer_daemon_is_left_alone() {
    let home = Home::with(NEWER, &of_release("9.9.9"));
    let pid = home.pid();
    home.put(NEW, &fs::read(PROGRAM).unwrap());
    for force in [&[][..], &["--force"]] {
        let newer = home.start_install(NEW, force).last();
        assert_eq!(
            (newer.is, newer.release.as_deref()),
            (Installing::Newer, Some("9.9.9"))
        );
        assert_eq!((home.pid(), home.current().as_deref()), (pid, Some(NEWER)));
    }
    home.end_daemon(Signal::TERM);
    assert_eq!(
        home.install(NEW).is,
        Installing::Newer,
        "also when it rests"
    );
    assert_eq!(home.current().as_deref(), Some(NEWER));
}

#[test]
fn a_daemon_of_a_package_is_replaced_and_its_program_is_not_touched() {
    let home = Home::new();
    let package = home.0.path().join("usr-bin");
    fs::create_dir(&package).unwrap();
    let package = package.join("clerse-daemon");
    fs::write(&package, of_release("0.0.1")).unwrap();
    fs::set_permissions(&package, fs::Permissions::from_mode(0o755)).unwrap();
    let socket = home.0.path().join("run/clerse.sock");
    let mut daemon = home.command(&package);
    let daemon = daemon.env("CLERSE_SOCKET", &socket).stderr(Stdio::piped());
    let mut daemon = daemon.spawn().unwrap();
    let mut says = BufReader::new(daemon.stderr.take().unwrap()).lines();
    assert!(says.any(|line| line.unwrap().contains("listening on")));
    let reaps = std::thread::spawn(move || daemon.wait());

    home.put(OLD, &that_does_not_start());
    assert_eq!(home.install(OLD).is, Installing::Failed);
    assert_eq!(home.current(), None);
    assert_eq!(home.daemon().version["version"], "0.0.1");
    assert_eq!(
        home.holder().unwrap().socket,
        socket,
        "where its windows look"
    );

    home.put(NEW, &fs::read(PROGRAM).unwrap());
    assert_eq!(home.install(NEW).is, Installing::Done);
    assert_eq!(home.daemon().version["version"], OURS);
    assert_eq!(fs::read(&package).unwrap(), of_release("0.0.1"));
    reaps.join().unwrap().unwrap();
}

#[test]
fn two_laptops_install_one_after_the_other() {
    let home = Home::new();
    home.put(NEW, &fs::read(PROGRAM).unwrap());
    let lock = File::create(home.root().join("install.lock")).unwrap();
    lock.try_lock().unwrap();
    let mut both = [(); 2].map(|()| home.start_install(NEW, &[]));
    for installer in &mut both {
        let waits = std::iter::from_fn(|| installer.next()).find(|line| {
            let why = line.why.as_deref().unwrap_or_default();
            why.contains("being installed there already")
        });
        assert!(waits.is_some(), "it waits and says so");
    }
    assert!(home.holder().is_none(), "nothing starts meanwhile");
    lock.unlock().unwrap();
    for installer in both {
        assert_eq!(installer.last().is, Installing::Done);
    }
}

#[test]
fn a_path_too_long_for_a_socket_is_refused_with_a_sentence() {
    let home = Home::new();
    home.put(NEW, &fs::read(PROGRAM).unwrap());
    let long = home.0.path().join("x".repeat(100));
    symlink(&long, home.root().join("data")).unwrap();
    let failed = home.install(NEW);
    assert_eq!(failed.is, Installing::Failed);
    assert!(failed.why.unwrap().contains("too long for a socket"));
    assert!(!long.exists() && home.current().is_none());
}

#[test]
fn an_installer_outside_of_its_folder_does_nothing() {
    let home = Home::new();
    let mut installer = home.command(PROGRAM.as_ref());
    let said = installer.arg("install").output().unwrap().stdout;
    let said = String::from_utf8(said).unwrap();
    let last = said.lines().last().expect("it says something");
    let line: InstallLine = serde_json::from_str(last).unwrap();
    assert_eq!(line.is, Installing::Failed);
    assert_eq!(
        fs::read_dir(home.0.path()).unwrap().count(),
        1,
        "only the CLI"
    );
}
