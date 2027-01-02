#![cfg(target_os = "linux")]

use clerse_far::{Line, Machine, SOCKET};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::{Errno, retry_on_intr};
use rustix::process::{Pid, PidfdFlags, pidfd_open};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::SocketAddr;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(30);

fn in_time<T: Send + 'static>(what: &str, wait: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, is_done) = channel();
    std::thread::spawn(move || done.send(wait()));
    let result = is_done.recv_timeout(LIMIT);
    result.unwrap_or_else(|e| panic!("{what}: {e}"))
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

struct Ends(Child);

impl Drop for Ends {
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
    forward.args(["-o", "ExitOnForwardFailure=yes", "-L"]);
    forward.arg(format!("{}:{SOCKET}", socket.display()));
    forward.arg("echo; cat").stdin(Stdio::piped());
    let forward = forward.stdout(Stdio::piped()).spawn();
    let mut forward = Ends(forward.unwrap());
    let mut shows = forward.0.stdout.take().unwrap();
    in_time("ssh forwards the socket", move || {
        shows.read_exact(&mut [0]).unwrap();
    });
    let stream = UnixStream::connect(&socket).unwrap();
    stream.set_read_timeout(Some(LIMIT)).unwrap();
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
    open.arg("echo; sleep 600").stdin(Stdio::null());
    let mut open = open.stdout(Stdio::piped()).spawn().unwrap();
    open.stdout.take().unwrap().read_exact(&mut [0]).unwrap();
    let (server, line, ssh) = (machine.at(), line.at(), open.id());
    println!("\nup {server} {line} {ssh} {}", processes.trim());
    std::io::stdin().read_line(&mut String::new()).unwrap();
    assert!(how != "panics", "as planned");
    open.wait().unwrap();
}

fn running_in(processes: &str) -> Vec<Pid> {
    let all = std::fs::read_dir("/proc").unwrap().flatten();
    let ours = all.filter(|process| {
        let space = std::fs::read_link(process.path().join("ns/pid"));
        space.is_ok_and(|space| space == Path::new(processes))
    });
    let pid = |process: std::fs::DirEntry| process.file_name().to_str()?.parse().ok();
    ours.filter_map(pid).filter_map(Pid::from_raw).collect()
}

fn parent(pid: &Pid) -> Option<Pid> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let parent = status.lines().find_map(|l| l.strip_prefix("PPid:"))?;
    Pid::from_raw(parent.trim().parse().ok()?)
}

fn ends(process: &OwnedFd) {
    let limit = Timespec::try_from(LIMIT).unwrap();
    let mut end = [PollFd::new(process, PollFlags::IN)];
    let ended = retry_on_intr(|| poll(&mut end, Some(&limit))).unwrap();
    assert_eq!(ended, 1, "a process lives on");
}

fn listener(at: &str) -> Option<String> {
    let at: SocketAddr = at.parse().unwrap();
    let port = format!(":{:04X}", at.port());
    let sockets = std::fs::read_to_string("/proc/net/tcp").unwrap();
    sockets.lines().find_map(|socket| {
        let fields: Vec<&str> = socket.split_whitespace().collect();
        let (local, state, inode) = (fields[1], fields[3], fields.get(9)?);
        (local.ends_with(&port) && state == "0A").then(|| (*inode).to_owned())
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
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut test = Ends(test.unwrap());
        let lines = BufReader::new(test.0.stdout.take().unwrap()).lines();
        let up = lines.map_while(Result::ok).find_map(|line| {
            let up = line.strip_prefix("up ")?;
            Some(up.split(' ').map(str::to_owned).collect::<Vec<_>>())
        });
        let Some([server, line, ssh, processes]) = up.as_deref() else {
            let mut errors = String::new();
            let mut said = test.0.stderr.take().unwrap();
            said.read_to_string(&mut errors).unwrap();
            panic!("it did not come up: {errors}");
        };
        let ssh = Pid::from_raw(ssh.parse().unwrap()).unwrap();
        let mut all = running_in(processes);
        let bwrap_that_reaps_the_first: Vec<_> = all.iter().filter_map(parent).collect();
        all.extend(bwrap_that_reaps_the_first);
        all.push(ssh);
        let open = |pid| match pidfd_open(pid, PidfdFlags::empty()) {
            Err(Errno::SRCH) => None,
            opened => Some(opened.unwrap()),
        };
        let all: Vec<_> = all.into_iter().filter_map(open).collect();
        assert!(all.len() > 3, "{all:?}");
        let listeners = [server, line].map(|at| (at, listener(at)));
        assert!(listeners.iter().all(|(_, socket)| socket.is_some()));

        match how {
            "panics" => test.0.stdin.take().unwrap().write_all(b"go on\n").unwrap(),
            _ => test.0.kill().unwrap(),
        }
        let ended = in_time("the test ends", move || test.0.wait().unwrap());
        assert!(!ended.success());
        if how == "panics" {
            let left: Vec<_> = std::fs::read_dir(folder.path()).unwrap().collect();
            assert!(left.is_empty(), "{left:?}");
        }
        all.iter().for_each(ends);
        assert_eq!(running_in(processes), []);
        for (at, socket) in listeners {
            assert_ne!(listener(at), socket, "{at} is still listened on");
        }
    }
}
