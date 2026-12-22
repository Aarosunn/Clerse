//! What every driver's child process shares: which inherited variables it never sees, how its lines
//! are read, and that nothing of it outlives its owner.

use std::collections::HashSet;
use tokio::io::{AsyncBufRead, AsyncBufReadExt};
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;

/// What is kept of a process's stderr, for the message when it dies.
pub(crate) const STDERR_TAIL_BYTES: usize = 2048;
/// A longer line is skipped, not kept in memory. Command output comes whole at a command's end.
pub(crate) const MAX_LINE_BYTES: usize = 32 * 1024 * 1024;
/// What is kept of a skipped line's end, where its id can be.
pub(crate) const LINE_END_BYTES: usize = 256;

/// What carries or picks a login: `claude` must find its own (keychain / its config), never
/// inherit one from us. The names below the first three are in the 2.1.354 binary; what each does
/// was not tested. The settings folder is not here: the driver sets or removes it per account.
pub(crate) const SCRUBBED_ENV: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "ANTHROPIC_FEDERATION_RULE_ID",
    "ANTHROPIC_IDENTITY_TOKEN_FILE",
    "ANTHROPIC_PROFILE",
    "CLAUDE_CODE_HOST_CREDS_FILE",
    "CLAUDE_CODE_SESSION_ACCESS_TOKEN",
    "CLAUDE_SECURESTORAGE_CONFIG_DIR",
];
/// Also dropped by prefix. `CLERSE_*` keeps the agent (and its Bash) from finding our socket.
const SCRUBBED_ENV_PREFIXES: &[&str] = &[
    "CLAUDE_CODE_API_KEY_",
    "CLAUDE_CODE_GATEWAY_TOKEN_",
    "CLAUDE_CODE_OAUTH_",
    "CLAUDE_CODE_USE_",
    "CLERSE_",
];

/// Removes from `cmd` what `claude` must never inherit from this process: [`SCRUBBED_ENV`] and
/// every variable starting with one of [`SCRUBBED_ENV_PREFIXES`].
pub(crate) fn scrub_inherited_env(cmd: &mut Command) {
    scrub_env(cmd, std::env::vars_os().map(|(k, _)| k));
}

fn scrub_env(cmd: &mut Command, inherited: impl Iterator<Item = std::ffi::OsString>) {
    for k in SCRUBBED_ENV {
        cmd.env_remove(k);
    }
    for k in inherited {
        let name = k.to_string_lossy();
        if SCRUBBED_ENV_PREFIXES.iter().any(|p| name.starts_with(p)) {
            cmd.env_remove(&k);
        }
    }
}

/// A child process and everything it started, all killed when this is dropped (turn end, cancel, panic,
/// eviction, shutdown). Its process group is not enough: `claude` runs each command in a session of its
/// own (measured 2026-12-22), so its descendants are looked up, by parent, right before the kill: once
/// their parent is dead nothing says whose they were. A process that has left the tree by then
/// (`setsid x &`, whose shell has ended) is not found and lives on.
///
/// The child has to be the leader of its own group (`process_group(0)`). Where there is no `/proc`
/// (macOS: `rows` and `row` below would ask libproc), only the group is killed.
///
/// Keep it before the [`tokio::process::Child`] in a struct: that one kills the child when dropped, and
/// this one must come first.
pub(crate) struct KillTree {
    root: Option<Proc>,
    /// Descendants seen before: they are ended too if the child is dead by the time of the kill.
    seen: Vec<Proc>,
}

/// A process that cannot be mistaken for a later one with the same id.
#[derive(Clone, Copy, PartialEq)]
struct Proc {
    pid: i32,
    /// In clock ticks since the start of the system. `None`: not known here.
    started: Option<u64>,
}

struct Row {
    proc: Proc,
    parent: i32,
}

/// How often the tree is looked at again for what was started meanwhile.
const LOOKS: usize = 10;

impl KillTree {
    /// Of a child that was just started, and not waited for yet: its id is still its own.
    pub(crate) fn new(child: &Child) -> Self {
        let root = child.id().map(|pid| {
            let pid = pid as i32;
            row(pid).map_or(Proc { pid, started: None }, |r| r.proc)
        });
        Self { root, seen: vec![] }
    }

    /// Remembers what runs in it now, for a child that may end before it is killed.
    pub(crate) fn note(&mut self) {
        self.seen.retain(Proc::lives);
        let known: Vec<_> = self.root.into_iter().chain(self.seen.drain(..)).collect();
        let below = descendants(&known, &rows());
        self.seen = known.into_iter().chain(below).collect();
        self.seen.retain(|p| Some(*p) != self.root);
    }

    pub(crate) fn kill(&self) {
        let mut tree: Vec<_> = self.root.iter().chain(&self.seen).copied().collect();
        if tree.iter().any(Proc::lives) {
            // Stopped first, so that nobody starts another one, or ends and frees its id, while the
            // rest is looked up.
            self.signal_group(libc::SIGSTOP);
            self.seen.iter().for_each(|p| p.signal(libc::SIGSTOP));
            for _ in 0..LOOKS {
                let new = descendants(&tree, &rows());
                if new.is_empty() {
                    break;
                }
                new.iter().for_each(|p| p.signal(libc::SIGSTOP));
                tree.extend(new);
            }
        }
        self.signal_group(libc::SIGKILL);
        tree.iter().for_each(|p| p.signal(libc::SIGKILL));
    }

    /// The child is reaped and its group killed: nothing is left to do.
    pub(crate) fn forget(&mut self) {
        (self.root, self.seen) = (None, vec![]);
    }

    /// To the child's group, which outlives it as long as somebody is in it. Not if the id went to
    /// another process: then the group was empty.
    fn signal_group(&self, signal: i32) {
        let Some(root) = self.root else { return };
        if row(root.pid).is_some_and(|now| root.started.is_some() && now.proc != root) {
            return;
        }
        // SAFETY: a plain system call; a missing group just gives ESRCH.
        unsafe { libc::kill(-root.pid, signal) };
    }
}

impl Drop for KillTree {
    fn drop(&mut self) {
        self.kill();
    }
}

impl Proc {
    fn lives(&self) -> bool {
        self.started.is_some() && row(self.pid).is_some_and(|now| now.proc == *self)
    }

    /// Only if it is still the process that was looked up.
    fn signal(&self, signal: i32) {
        if self.lives() {
            // SAFETY: a plain system call; a process that has just ended gives ESRCH.
            unsafe { libc::kill(self.pid, signal) };
        }
    }
}

/// What the processes of `tree` that still live have started, directly or not, and is not in it.
fn descendants(tree: &[Proc], rows: &[Row]) -> Vec<Proc> {
    let mut parents: HashSet<i32> = (rows.iter())
        .filter(|r| tree.contains(&r.proc))
        .map(|r| r.proc.pid)
        .collect();
    let mut found = vec![];
    loop {
        let before = found.len();
        for r in rows {
            if parents.contains(&r.parent) && parents.insert(r.proc.pid) {
                found.push(r.proc);
            }
        }
        if found.len() == before {
            return found;
        }
    }
}

/// Every process there is.
#[cfg(target_os = "linux")]
fn rows() -> Vec<Row> {
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return vec![];
    };
    dir.flatten()
        .filter_map(|e| row(e.file_name().to_str()?.parse().ok()?))
        .collect()
}

#[cfg(target_os = "linux")]
fn row(pid: i32) -> Option<Row> {
    let stat = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
    parse_stat(pid, &String::from_utf8_lossy(&stat))
}

/// `pid (name) state parent …`, the start as the 22nd. The name can hold anything, `)` too.
#[cfg(target_os = "linux")]
fn parse_stat(pid: i32, stat: &str) -> Option<Row> {
    let mut rest = stat[stat.rfind(')')? + 1..].split_ascii_whitespace();
    let parent = rest.nth(1)?.parse().ok()?;
    let started = Some(rest.nth(17)?.parse().ok()?);
    let proc = Proc { pid, started };
    Some(Row { proc, parent })
}

#[cfg(not(target_os = "linux"))]
fn rows() -> Vec<Row> {
    vec![]
}

#[cfg(not(target_os = "linux"))]
fn row(_pid: i32) -> Option<Row> {
    None
}

/// Aborts the task when dropped, so nothing we spawn outlives the owner that created it.
pub(crate) struct AbortOnDrop<T = ()>(pub(crate) JoinHandle<T>);
impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Read {
    Whole,
    /// The output ended without a line end: what a dying process was saying.
    Last,
    /// With its last [`LINE_END_BYTES`].
    TooLong {
        end: Vec<u8>,
    },
    End,
}

/// Reads one line into `line`, without its end. Of a line over `max` bytes only the start is kept.
pub(crate) async fn read_line(
    from: &mut (impl AsyncBufRead + Unpin),
    line: &mut Vec<u8>,
    max: usize,
) -> std::io::Result<Read> {
    line.clear();
    let mut tail: Option<Vec<u8>> = None;
    loop {
        let bytes = from.fill_buf().await?;
        let end = bytes.iter().position(|b| *b == b'\n');
        let part = &bytes[..end.unwrap_or(bytes.len())];
        let (used, last) = (part.len() + usize::from(end.is_some()), bytes.is_empty());
        if tail.is_none() && line.len() + part.len() > max {
            tail = Some(line[line.len().saturating_sub(LINE_END_BYTES)..].to_vec());
        }
        match &mut tail {
            None => line.extend_from_slice(part),
            Some(tail) => {
                tail.extend_from_slice(part);
                let excess = tail.len().saturating_sub(LINE_END_BYTES);
                tail.drain(..excess);
            }
        }
        from.consume(used);
        if last && line.is_empty() && tail.is_none() {
            return Ok(Read::End);
        }
        if last || end.is_some() {
            let read = if last { Read::Last } else { Read::Whole };
            return Ok(tail.map_or(read, |end| Read::TooLong { end }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::BufReader;

    #[tokio::test]
    async fn lines_are_split_and_a_huge_one_is_skipped() {
        let mut from = BufReader::with_capacity(3, &b"abcd\n\n0123456789\nef"[..]);
        let mut line = Vec::new();
        let mut seen = Vec::new();
        loop {
            let read = read_line(&mut from, &mut line, 5).await.unwrap();
            let text = String::from_utf8(line.clone()).unwrap();
            match read {
                Read::Whole => seen.push(text),
                Read::Last => seen.push(format!("last {text}")),
                Read::TooLong { .. } => seen.push("skipped".into()),
                Read::End => break,
            }
        }
        assert_eq!(seen, ["abcd", "", "skipped", "last ef"]);
    }

    #[cfg(target_os = "linux")]
    mod tree {
        use super::super::*;
        use std::time::Duration;

        /// A child that starts `sleep`s in sessions of their own, one of them two steps down, and says
        /// their ids; then it does `then`.
        async fn child(then: &str) -> (Child, Vec<Proc>) {
            use tokio::io::{AsyncBufReadExt, BufReader};
            let script = format!(
                "setsid sh -c 'echo $$; sleep 600 & echo $!; wait' &\n\
                 setsid sh -c 'echo $$; exec sleep 600' &\n{then}"
            );
            let mut child = Command::new("sh")
                .args(["-c", &script])
                .process_group(0)
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
            let mut started = vec![];
            for _ in 0..3 {
                let pid = lines.next_line().await.unwrap().unwrap();
                started.push(row(pid.parse().unwrap()).unwrap().proc);
            }
            (child, started)
        }

        /// Killed is not gone yet: whoever inherits it has to reap it.
        async fn all_gone(procs: &[Proc]) {
            let gone = |p: &Proc| {
                let stat = std::fs::read_to_string(format!("/proc/{}/stat", p.pid));
                !p.lives() || stat.is_ok_and(|s| s.contains(") Z "))
            };
            for _ in 0..250 {
                if procs.iter().all(gone) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            panic!("something lives on");
        }

        #[tokio::test]
        async fn a_kill_ends_sessions_of_their_own_and_nobody_elses() {
            let mut other = std::process::Command::new("sleep");
            let mut other = other.arg("600").spawn().unwrap();
            let (mut child, started) = child("wait").await;
            drop(KillTree::new(&child));
            all_gone(&started).await;
            assert!(!child.wait().await.unwrap().success());
            assert!(other.try_wait().unwrap().is_none(), "same command line");
            other.kill().unwrap();
            other.wait().unwrap();
        }

        /// It ended by itself, and its commands have another parent by now.
        #[tokio::test]
        async fn what_was_noted_ends_although_the_child_is_dead() {
            let (mut child, started) = child("wait").await;
            let mut tree = KillTree::new(&child);
            tree.note();
            child.kill().await.unwrap();
            assert!(started.iter().all(Proc::lives));
            tree.kill();
            all_gone(&started).await;
        }

        /// Their ids went to other processes meanwhile.
        #[tokio::test]
        async fn a_process_with_the_same_id_and_another_start_is_left_alone() {
            let (mut child, started) = child("wait").await;
            let real = KillTree::new(&child);
            let older = |p: &Proc| Proc {
                pid: p.pid,
                started: p.started.map(|t| t - 1),
            };
            drop(KillTree {
                root: real.root.as_ref().map(older),
                seen: started.iter().map(older).collect(),
            });
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(child.try_wait().unwrap().is_none());
            assert!(started.iter().all(Proc::lives));
            drop(real);
            all_gone(&started).await;
        }

        #[test]
        fn a_name_cannot_fake_a_parent() {
            let stat = "7 (a) S 1 (b) S 42 7 7 0 -1 4194560 1 0 0 0 0 0 0 0 20 0 1 0 9001 5 6";
            let row = parse_stat(7, stat).unwrap();
            assert_eq!((row.parent, row.proc.started), (42, Some(9001)));
        }
    }

    /// On made-up environments (changing our own would race other tests).
    #[test]
    fn inherited_login_variables_are_removed() {
        let gone = [
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "ANTHROPIC_FEDERATION_RULE_ID",
            "ANTHROPIC_IDENTITY_TOKEN_FILE",
            "ANTHROPIC_PROFILE",
            "CLAUDE_CODE_API_KEY_X",
            "CLAUDE_CODE_GATEWAY_TOKEN_X",
            "CLAUDE_CODE_HOST_CREDS_FILE",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "CLAUDE_CODE_OAUTH_X",
            "CLAUDE_CODE_SESSION_ACCESS_TOKEN",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_SECURESTORAGE_CONFIG_DIR",
            "CLERSE_DATA_DIR",
            "CLERSE_SOCKET",
            "CLERSE_TRANSCRIPTS_DIR",
        ];
        // The user's network and tools, and the folder the driver decides on.
        let kept = [
            "ANTHROPIC_BASE_URL",
            "HTTPS_PROXY",
            "NODE_EXTRA_CA_CERTS",
            "PATH",
            "CLAUDE_CONFIG_DIR",
        ];
        let mut cmd = Command::new("claude");
        scrub_env(&mut cmd, gone.iter().chain(&kept).map(Into::into));
        let mut removed: Vec<_> = (cmd.as_std().get_envs())
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        removed.sort();
        assert_eq!(removed, gone);
    }
}
