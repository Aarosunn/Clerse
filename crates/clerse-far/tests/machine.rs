#![cfg(target_os = "linux")]

use clerse_far::{Line, Machine, SOCKET};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < Duration::from_secs(30), "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn says(mut command: Command) -> String {
    let out = command.stdin(Stdio::null()).output().unwrap();
    let errors = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{}: {errors}", out.status);
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn a_command_goes_through() {
    let machine = Machine::start();
    let line = Line::to(machine.at());
    let mut ssh = machine.ssh(line.at());
    ssh.arg("pwd; ls -A; echo kept > ~/note; whoami; printenv SSH_AUTH_SOCK");
    ssh.arg("; test ! -e")
        .arg(env!("CARGO_MANIFEST_DIR"))
        .arg("&& echo apart");
    assert_eq!(says(ssh), "/home/far\nfar\napart\n");
    let mut again = machine.ssh(line.at());
    again.arg("cat note");
    assert_eq!(says(again), "kept\n");
    assert!(!Path::new("/home/far/note").exists());
}

#[test]
fn a_cut_ends_ssh_and_a_swallowed_line_does_not() {
    let machine = Machine::start();
    let line = Line::to(machine.at());
    let mut ssh = machine.ssh(line.at());
    let mut ssh = ssh
        .arg("cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut types = ssh.stdin.take().unwrap();
    let mut shows = BufReader::new(ssh.stdout.take().unwrap());
    let mut shown = || {
        let mut text = String::new();
        shows.read_line(&mut text).unwrap();
        text
    };
    types.write_all(b"one\n").unwrap();
    assert_eq!(shown(), "one\n");
    line.swallow();
    types.write_all(b"two\n").unwrap();
    assert!(ssh.try_wait().unwrap().is_none());
    line.carry_on();
    assert_eq!(shown(), "two\n");
    line.cut();
    assert_eq!(ssh.wait().unwrap().code(), Some(255));
}

struct Client {
    lines: BufReader<UnixStream>,
    asked: u64,
}

impl Client {
    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.lines.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.asked += 1;
        let line = json!({"id": self.asked, "method": method, "params": params});
        writeln!(self.lines.get_mut(), "{line}").unwrap();
        loop {
            let answer = self.read();
            if answer["id"] == self.asked {
                assert!(answer.get("error").is_none(), "{method}: {answer}");
                return answer["result"].clone();
            }
        }
    }
}

struct Forward(Child);

impl Drop for Forward {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_daemon_behind_it_answers_with_the_fake_cli() {
    let machine = Machine::with_daemon("allow");
    let line = Line::to(machine.at());
    line.delay(Duration::from_millis(50));
    let mut read_key = machine.ssh(line.at());
    read_key.arg(format!("mkdir project; cat {SOCKET}.key"));
    let key = says(read_key);

    let here = tempfile::tempdir().unwrap();
    let socket = here.path().join("socket");
    let mut forward = machine.ssh(line.at());
    forward.args(["-N", "-L", &format!("{}:{SOCKET}", socket.display())]);
    let _forward = Forward(forward.spawn().unwrap());
    until("ssh forwards the socket", || socket.exists());
    let stream = UnixStream::connect(&socket).unwrap();
    let limit = Some(Duration::from_secs(30));
    stream.set_read_timeout(limit).unwrap();
    let mut client = Client {
        lines: BufReader::new(stream),
        asked: 0,
    };

    client.ask("daemon.version", json!({"key": key}));
    let project = client.ask("project.add", json!({"path": "/home/far/project"}));
    let project = json!({"project_id": project["id"]});
    client.ask("events.subscribe", project.clone());
    let chat = client.ask("branch.create", project);
    let sent = json!({"node_id": chat["id"], "prompt": "hello"});
    let sent = client.ask("turn.send", sent);
    let result = loop {
        let said = client.read();
        if said["event"] == "result" {
            break said;
        }
    };
    assert_eq!(result["node_id"], sent["assistant_node"]["id"]);
    assert_eq!(result["text"], "clerse-ok");
    assert!(!Path::new(SOCKET).exists());
    assert!(!Path::new("/home/far").exists());
}

const ENDS: &str = "CLERSE_FAR_TEST_ENDS";

fn a_test_that_does_not_end_well(how: &str) {
    let machine = Machine::with_daemon("allow");
    let line = Line::to(machine.at());
    let mut leaves = machine.ssh(line.at());
    leaves.arg("nohup sleep 600 >/dev/null 2>&1 & echo");
    says(leaves);
    let mut names = machine.ssh(line.at());
    names.arg("readlink /proc/self/ns/pid");
    let processes = says(names);
    let mut open = machine.ssh(line.at());
    let open = open.arg("echo; sleep 600").stdout(Stdio::piped()).spawn();
    let mut open = open.unwrap();
    open.stdout.take().unwrap().read_exact(&mut [0]).unwrap();
    let (server, line, ssh) = (machine.at(), line.at(), open.id());
    println!("\nup {server} {line} {ssh} {}", processes.trim());
    assert!(how != "panics", "as planned");
    open.wait().unwrap();
}

fn gone(pid: &str) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    stat.is_empty() || stat.contains(") Z ")
}

fn is_running(processes: &str) -> bool {
    let mut all = std::fs::read_dir("/proc").unwrap().flatten();
    all.any(|process| {
        let space = std::fs::read_link(process.path().join("ns/pid"));
        space.is_ok_and(|space| space == Path::new(processes))
    })
}

#[test]
fn nothing_is_left_after_a_test_that_panics() {
    if let Ok(how) = std::env::var(ENDS) {
        return a_test_that_does_not_end_well(&how);
    }
    for how in ["panics", "is killed"] {
        let folder = tempfile::tempdir().unwrap();
        let mut test = Command::new(std::env::current_exe().unwrap());
        let test = test
            .args(["--exact", "nothing_is_left_after_a_test_that_panics"])
            .arg("--nocapture")
            .env(ENDS, how)
            .env("TMPDIR", folder.path())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut test = test.unwrap();
        let lines = BufReader::new(test.stdout.take().unwrap()).lines();
        let up = lines.map_while(Result::ok).find_map(|line| {
            let up = line.strip_prefix("up ")?;
            Some(up.split(' ').map(str::to_owned).collect::<Vec<_>>())
        });
        let Some([server, line, ssh, processes]) = up.as_deref() else {
            let mut errors = String::new();
            let mut said = test.stderr.take().unwrap();
            said.read_to_string(&mut errors).unwrap();
            panic!("it did not come up: {errors}");
        };
        assert!(how == "panics" || is_running(processes));
        if how == "is killed" {
            test.kill().unwrap();
        }
        assert!(!test.wait().unwrap().success());
        if how == "panics" {
            let left: Vec<_> = std::fs::read_dir(folder.path()).unwrap().collect();
            assert!(left.is_empty(), "{left:?}");
        }
        until("every process ends", || gone(ssh) && !is_running(processes));
        for at in [server, line] {
            let at: SocketAddr = at.parse().unwrap();
            until("nobody listens", || TcpStream::connect(at).is_err());
        }
    }
}
