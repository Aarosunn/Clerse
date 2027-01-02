use crate::programs::{self, Programs};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;
use tempfile::TempDir;

pub const SOCKET: &str = "/home/far/.local/share/clerse/clerse.sock";

const PORTS_TRIED: usize = 20;
const LIMIT: Duration = Duration::from_secs(30);
const PATH: &str = "/usr/local/bin:/usr/bin:/bin:/usr/local/sbin:/usr/sbin";
const WALLS: &str = "
    --unshare-user --unshare-pid --as-pid-1 --unshare-ipc --unshare-uts --hostname far
    --ro-bind /usr /usr
    --symlink usr/bin /bin --symlink usr/sbin /sbin
    --symlink usr/lib /lib --symlink usr/lib64 /lib64
    --ro-bind-try /etc/ld.so.cache /etc/ld.so.cache
    --ro-bind-try /etc/alternatives /etc/alternatives
    --dev /dev --proc /proc --tmpfs /tmp --tmpfs /run
    --dir /home/far --chdir /home/far
";
const SSHD_CONFIG: &str = "\
ListenAddress 127.0.0.1
HostKey /far/host_key
AuthorizedKeysFile /far/authorized_keys
StrictModes no
UsePAM no
PidFile none
PasswordAuthentication no
KbdInteractiveAuthentication no
Subsystem sftp internal-sftp
";

pub struct Machine {
    at: SocketAddr,
    near: TempDir,
    _running: Running,
}

struct Running {
    process: Child,
    keeps_log: Option<JoinHandle<()>>,
}

impl Machine {
    pub fn start() -> Machine {
        Machine::with(None)
    }

    pub fn with_daemon(fixture: &str) -> Machine {
        Machine::with(Some((programs::built(), programs::fixture(fixture))))
    }

    fn with(daemon: Option<(&Programs, PathBuf)>) -> Machine {
        let near = tempfile::tempdir().unwrap();
        make_keys_and_settings(near.path());
        for _ in 0..PORTS_TRIED {
            let free = TcpListener::bind("127.0.0.1:0").unwrap();
            let at = free.local_addr().unwrap();
            drop(free);
            if let Some(_running) =
                Running::unless_port_is_taken(near.path(), daemon.as_ref(), at.port())
            {
                return Machine { at, near, _running };
            }
        }
        panic!("no free port in {PORTS_TRIED} tries");
    }

    pub fn at(&self) -> SocketAddr {
        self.at
    }

    pub fn ssh(&self, through: SocketAddr) -> Command {
        let mut ssh = Command::new("ssh");
        ssh.arg("-F").arg(self.near.path().join("ssh_config"));
        ssh.args(["-p", &through.port().to_string(), "far"]);
        ssh
    }
}

fn make_keys_and_settings(near: &Path) {
    let far = near.join("far");
    fs::create_dir(&far).unwrap();
    for key in [near.join("key"), far.join("host_key")] {
        let mut keygen = Command::new("ssh-keygen");
        keygen.args(["-q", "-t", "ed25519", "-N", "", "-C", "", "-f"]);
        let made = keygen.arg(key).stdin(Stdio::null()).output();
        let made = made.expect("ssh-keygen is missing: install OpenSSH");
        assert!(made.status.success(), "{made:?}");
    }
    let host_key = fs::read_to_string(far.join("host_key.pub")).unwrap();
    fs::write(near.join("known_hosts"), format!("far {host_key}")).unwrap();
    fs::copy(near.join("key.pub"), far.join("authorized_keys")).unwrap();
    fs::write(far.join("sshd_config"), SSHD_CONFIG).unwrap();
    let us = fs::metadata(near).unwrap();
    let user = format!("far:x:{}:{}::/home/far:/bin/sh\n", us.uid(), us.gid());
    fs::write(far.join("passwd"), user).unwrap();
    fs::write(far.join("init.sh"), include_str!("init.sh")).unwrap();
    let near = near.display();
    let config = format!(
        "\
HostName 127.0.0.1
HostKeyAlias far
User far
IdentityFile \"{near}/key\"
IdentitiesOnly yes
IdentityAgent none
UserKnownHostsFile \"{near}/known_hosts\"
GlobalKnownHostsFile none
StrictHostKeyChecking yes
BatchMode yes
"
    );
    fs::write(format!("{near}/ssh_config"), config).unwrap();
}

impl Running {
    fn unless_port_is_taken(
        near: &Path,
        daemon: Option<&(&Programs, PathBuf)>,
        port: u16,
    ) -> Option<Running> {
        let log_file = near.join("log");
        let mut bwrap = Command::new("bwrap");
        bwrap.env_clear().env("HOME", "/home/far").env("PATH", PATH);
        bwrap.args(WALLS.split_whitespace());
        let mut show = |here: &Path, there: &str| {
            bwrap.arg("--ro-bind").arg(here).arg(there);
        };
        show(&near.join("far"), "/far");
        show(&near.join("far/passwd"), "/etc/passwd");
        if let Some((programs, fixture)) = daemon {
            show(&programs.daemon, "/opt/clerse/clerse-daemon");
            show(&programs.fake_claude, "/opt/clerse/clerse-fake-claude");
            show(fixture, "/opt/clerse/fixture.ndjson");
        }
        let started = bwrap
            .args(["bash", "/far/init.sh", &port.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn();
        let mut process = started.expect("bwrap is missing: install bubblewrap");
        let said = process.stderr.take().unwrap();
        let log = File::create(&log_file).unwrap();
        let (listens, is_up) = channel();
        let keeps_log = std::thread::spawn(move || keep_log(said, log, &listens));
        let running = Running {
            process,
            keeps_log: Some(keeps_log),
        };
        let log = || fs::read_to_string(&log_file).unwrap();
        match is_up.recv_timeout(LIMIT) {
            Ok(()) => Some(running),
            Err(RecvTimeoutError::Disconnected) => {
                let port_is_taken = log().contains("Address already in use");
                assert!(port_is_taken, "the far machine ended: {}", log());
                None
            }
            Err(RecvTimeoutError::Timeout) => panic!("no ssh server: {}", log()),
        }
    }
}

fn keep_log(said: impl Read, mut log: File, listens: &Sender<()>) {
    let mut said = BufReader::new(said);
    let mut line = vec![];
    while said.read_until(b'\n', &mut line).unwrap() > 0 {
        log.write_all(&line).unwrap();
        if line.starts_with(b"Server listening on") {
            listens.send(()).unwrap();
        }
        line.clear();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        drop(self.process.stdin.take());
        let _ = self.process.wait();
        if let Some(log) = self.keeps_log.take() {
            let _ = log.join();
        }
    }
}
