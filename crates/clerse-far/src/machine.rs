use crate::programs::{self, Programs};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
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

#[derive(Default)]
pub struct Bare {
    fixture: Option<PathBuf>,
    stand_ins: Vec<(String, String)>,
    room: Option<u64>,
}

impl Bare {
    pub fn stand_in(mut self, program: &str, script: &str) -> Bare {
        self.stand_ins.push((program.into(), script.into()));
        self
    }

    pub fn room(mut self, bytes: u64) -> Bare {
        self.room = Some(bytes);
        self
    }

    pub fn start(self) -> Machine {
        Machine::with(None, &self)
    }
}

pub struct Machine {
    at: SocketAddr,
    near: TempDir,
    _running: Running,
}

struct Running {
    process: Child,
    log: PathBuf,
    is_up: Receiver<()>,
    keeps_log: Option<JoinHandle<()>>,
}

impl Machine {
    pub fn start() -> Machine {
        Machine::with(None, &Bare::default())
    }

    pub fn with_daemon(fixture: &str) -> Machine {
        let daemon = (programs::built(), programs::fixture(fixture));
        Machine::with(Some(daemon), &Bare::default())
    }

    pub fn without_daemon(fixture: &str) -> Bare {
        Bare {
            fixture: Some(programs::fixture(fixture)),
            ..Bare::default()
        }
    }

    fn with(daemon: Option<(&Programs, PathBuf)>, bare: &Bare) -> Machine {
        let near = tempfile::tempdir().unwrap();
        make_keys_and_settings(near.path());
        for (nth, (_, script)) in bare.stand_ins.iter().enumerate() {
            let here = near.path().join(format!("stand-in-{nth}"));
            fs::write(&here, script).unwrap();
            fs::set_permissions(here, fs::Permissions::from_mode(0o755)).unwrap();
        }
        for _ in 0..PORTS_TRIED {
            let free = TcpListener::bind("127.0.0.1:0").unwrap();
            let at = free.local_addr().unwrap();
            drop(free);
            let running = Running::start(near.path(), daemon.as_ref(), bare, at.port());
            if running.has_its_port(LIMIT) {
                return Machine {
                    at,
                    near,
                    _running: running,
                };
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
    fn start(
        near: &Path,
        daemon: Option<&(&Programs, PathBuf)>,
        bare: &Bare,
        port: u16,
    ) -> Running {
        let mut bwrap = Command::new("bwrap");
        bwrap.env_clear().env("HOME", "/home/far").env("PATH", PATH);
        bwrap.args(WALLS.split_whitespace());
        if let Some(bytes) = bare.room {
            bwrap.args(["--size", &bytes.to_string(), "--tmpfs", "/home/far"]);
        }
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
        if let Some(fixture) = &bare.fixture {
            show(&programs::built().fake_claude, "/opt/cli/claude");
            show(fixture, "/opt/cli/fixture.ndjson");
        }
        for (nth, (program, _)) in bare.stand_ins.iter().enumerate() {
            show(&near.join(format!("stand-in-{nth}")), program);
        }
        let started = bwrap
            .args(["bash", "/far/init.sh", &port.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn();
        let mut process = started.expect("bwrap is missing: install bubblewrap");
        let said = process.stderr.take().unwrap();
        let log = near.join("log");
        let file = File::create(&log).unwrap();
        let (listens, is_up) = channel();
        let keeps_log = std::thread::spawn(move || keep_log(said, file, &listens));
        Running {
            process,
            log,
            is_up,
            keeps_log: Some(keeps_log),
        }
    }

    fn has_its_port(&self, limit: Duration) -> bool {
        let up = self.is_up.recv_timeout(limit);
        let log = fs::read_to_string(&self.log).unwrap();
        match up {
            Ok(()) => true,
            Err(RecvTimeoutError::Disconnected) => {
                let port_is_taken = log.contains("Address already in use");
                assert!(port_is_taken, "the far machine ended: {log}");
                false
            }
            Err(RecvTimeoutError::Timeout) => panic!("no ssh server: {log}"),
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

#[cfg(test)]
mod tests {
    use super::*;

    const STALLS: &str = "#!/bin/sh\nexec 5>/far/holds\necho stalls >&5\nexec tail -f /dev/null\n";

    #[test]
    fn a_daemon_that_stalls_gives_a_failing_test_that_ends() {
        let near = tempfile::tempdir().unwrap();
        make_keys_and_settings(near.path());
        let daemon = near.path().join("stalls");
        fs::write(&daemon, STALLS).unwrap();
        fs::set_permissions(&daemon, fs::Permissions::from_mode(0o755)).unwrap();
        let holds = near.path().join("far/holds");
        let made = Command::new("mkfifo").arg(&holds).status().unwrap();
        assert!(made.success());
        let programs = Programs {
            fake_claude: daemon.clone(),
            daemon,
        };
        let daemon = (&programs, programs.daemon.clone());

        let running = Running::start(near.path(), Some(&daemon), &Bare::default(), 1);
        let mut held = BufReader::new(File::open(&holds).unwrap());
        held.read_line(&mut String::new()).unwrap();
        let (ended, has_ended) = channel();
        let fails = std::thread::spawn(move || {
            let _dropped_last = ended;
            let running = running;
            running.has_its_port(Duration::ZERO);
        });
        let end = has_ended.recv_timeout(LIMIT);
        assert_eq!(end, Err::<(), _>(RecvTimeoutError::Disconnected));
        assert!(fails.join().is_err());
        let end_of_the_daemon = held.read_line(&mut String::new()).unwrap();
        assert_eq!(end_of_the_daemon, 0);
    }
}
