//! What every driver's child process shares: which inherited variables it never sees, how its lines
//! are read, and that nothing of it outlives its owner.

use std::collections::{HashMap, HashSet};
use tokio::io::{AsyncBufRead, AsyncBufReadExt};
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;
use tokio::time::{Duration, Instant};

/// What is kept of a process's stderr, for the message when it dies.
pub(crate) const STDERR_TAIL_BYTES: usize = 2048;
/// A longer line is skipped, not kept in memory. Command output comes whole at a command's end.
pub(crate) const MAX_LINE_BYTES: usize = 32 * 1024 * 1024;
/// What is kept of a skipped line's end, where its id can be.
pub(crate) const LINE_END_BYTES: usize = 256;

/// What carries or picks a login: `claude` must find its own (keychain / its config), never
/// inherit one from us. The names below the first four are in the 2.1.354 binary; what each does
/// was not tested. The settings folder is not here: the driver sets or removes it per account.
pub(crate) const SCRUBBED_ENV: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    // Any header of a request, so also one with a login.
    "ANTHROPIC_CUSTOM_HEADERS",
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
/// They are stopped before they are killed. If the daemon itself dies in between, a [`Helper`] sees to
/// them.
///
/// Keep it before the [`tokio::process::Child`] in a struct: that one kills the child when dropped, and
/// this one must come first.
pub(crate) struct KillTree {
    root: Option<Proc>,
    /// Its descendants when it was last looked at: they are ended too if the child is dead by the time
    /// of the kill.
    seen: Vec<Proc>,
    /// The next look, and how long after it the one after that comes.
    look: Option<(Instant, Duration)>,
}

/// The first look after a command may have started or ended.
const FIRST_LOOK: Duration = Duration::from_millis(100);
/// Each later one waits longer, as a command may wait before it starts. The last is after 34 s.
const LOOK_FACTOR: u32 = 4;
const LAST_WAIT: Duration = Duration::from_secs(30);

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
    /// It has ended, and nobody has asked how: what it started has another parent already.
    ended: bool,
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
        Self {
            root,
            seen: vec![],
            look: None,
        }
    }

    /// Remembers what runs in it now, for a child that may end before it is killed. What has left the
    /// tree since the last time is forgotten, unless it left because the child is dead.
    pub(crate) fn note(&mut self) {
        let mut known = self.known();
        let mut below = descendants(&known, &rows());
        if self.known() != known {
            // The child died while we looked: what it had started is no longer below it.
            known = self.known();
            below = descendants(&known, &rows());
        }
        known.extend(below);
        known.retain(|p| Some(*p) != self.root && p.lives());
        self.seen = known;
    }

    /// A command may start or end about now: [`Self::note`] is due a few times ([`Self::look_at`]).
    /// It is known from the first time its shell is seen: what that starts later is found by it.
    pub(crate) fn expect_change(&mut self) {
        self.look = Some((Instant::now() + FIRST_LOOK, FIRST_LOOK * LOOK_FACTOR));
    }

    /// When whoever owns this has to call [`Self::look`]. `None`: nothing has changed for a while.
    pub(crate) fn look_at(&self) -> Option<Instant> {
        self.look.map(|(at, _)| at)
    }

    pub(crate) fn look(&mut self) {
        self.note();
        self.look = (self.look)
            .filter(|(_, wait)| *wait <= LAST_WAIT)
            .map(|(_, wait)| (Instant::now() + wait, wait * LOOK_FACTOR));
    }

    /// Where a search for the whole tree begins.
    fn known(&self) -> Vec<Proc> {
        match self.root {
            Some(root) if root.runs() => vec![root],
            root => root.into_iter().chain(self.seen.iter().copied()).collect(),
        }
    }

    pub(crate) fn kill(&self) {
        let (tree, helper) = self.stop();
        self.signal_group(libc::SIGKILL);
        tree.iter().for_each(|p| p.signal(libc::SIGKILL));
        if let Some(helper) = helper {
            helper.done();
        }
    }

    /// The whole tree, stopped, so that nobody in it starts another one, or ends and frees its id,
    /// while the rest is looked up. Each is known to the helper before it is stopped; without a helper
    /// none is stopped.
    fn stop(&self) -> (Vec<Proc>, Option<Helper>) {
        let mut tree = self.known();
        if !tree.iter().any(Proc::runs) {
            return (tree, None);
        }
        let mut helper = Helper::start()
            .inspect_err(|e| eprintln!("clerse-daemon: warn: a CLI is ended without a stop: {e}"))
            .ok();
        let mut stop = |procs: &[Proc]| {
            if helper.as_mut().is_some_and(|h| h.knows(procs)) {
                procs.iter().for_each(|p| p.signal(libc::SIGSTOP));
            }
        };
        stop(&tree);
        for _ in 0..LOOKS {
            let mut new = descendants(&tree, &rows());
            // More than before if the child has died since: see `note`.
            let known = self.known().into_iter();
            let more: Vec<_> = known
                .filter(|p| !tree.contains(p) && !new.contains(p))
                .collect();
            new.extend(more);
            if new.is_empty() {
                break;
            }
            stop(&new);
            tree.extend(new);
        }
        if let Some(helper) = &mut helper {
            helper.has_all();
        }
        (tree, helper)
    }

    /// The child is reaped and its group killed: nothing is left to do.
    pub(crate) fn forget(&mut self) {
        (self.root, self.seen, self.look) = (None, vec![], None);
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

    fn runs(&self) -> bool {
        self.started.is_some() && row(self.pid).is_some_and(|now| now.proc == *self && !now.ended)
    }

    /// Only if it is still the process that was looked up.
    fn signal(&self, signal: i32) {
        if self.lives() {
            // SAFETY: a plain system call; a process that has just ended gives ESRCH.
            unsafe { libc::kill(self.pid, signal) };
        }
    }
}

/// Sees to what [`KillTree::kill`] has stopped if this process dies (SIGKILL, a crash) before it is
/// done: a stopped process stays so for ever, with its memory. It is a process of its own, and notices
/// by the end of its stdin. Dropped without [`Self::done`] is the same as that death.
struct Helper(std::process::Child);

/// Reads `id start` of each process, then `all`, then `done`. If the input ends before that: what it
/// knows goes on, as if nobody had touched it (a CLI ends by itself when its stdin closes, and ends its
/// commands), or is killed, if that was all. Never another process with the same id: the start is
/// compared, the 20th after the name in `/proc/<id>/stat`.
const HELPER: &str = r#"
signal=CONT procs=
while read -r id start; do
    case $id in
        all) signal=KILL ;;
        done) exit ;;
        *) procs="$procs $id:$start" ;;
    esac
done
for p in $procs; do
    read -r stat < "/proc/${p%:*}/stat" || continue
    set -- ${stat##*") "}
    [ "${20}" = "${p#*:}" ] && kill -s $signal "${p%:*}"
done
"#;

impl Helper {
    fn start() -> std::io::Result<Self> {
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", HELPER])
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // What ends our group does not end it.
            .process_group(0);
        cmd.spawn().map(Self)
    }

    fn say(&mut self, text: &str) -> bool {
        use std::io::Write;
        let stdin = self.0.stdin.as_mut();
        stdin.is_some_and(|to| to.write_all(text.as_bytes()).is_ok())
    }

    /// False: it does not, so they must not be stopped.
    fn knows(&mut self, procs: &[Proc]) -> bool {
        let line = |p: &Proc| Some(format!("{} {}\n", p.pid, p.started?));
        self.say(&procs.iter().filter_map(line).collect::<String>())
    }

    /// Nothing more is looked up: from here on they are killed, whoever does it.
    fn has_all(&mut self) {
        self.say("all\n");
    }

    fn done(mut self) {
        self.say("done\n");
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.0.wait(); // closes its stdin first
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

/// What each process uses in bytes, with everything it started: commands and MCP servers count, though
/// they are in groups of their own. As PSS: memory that several share counts once in all, where RSS
/// counts it in each. A process that cannot be read is missing, always so without `/proc` (macOS).
/// Reads `/proc`: not for a task that must not wait.
pub(crate) fn memory(pids: &[u32]) -> HashMap<u32, u64> {
    let all = rows();
    let of = |pid: u32| {
        let root = row(pid as i32)?.proc;
        let own = pss(root.pid)?;
        let below = descendants(&[root], &all);
        // One that has just ended uses nothing.
        Some(own + below.iter().filter_map(|p| pss(p.pid)).sum::<u64>())
    };
    pids.iter().filter_map(|&p| Some((p, of(p)?))).collect()
}

#[cfg(target_os = "linux")]
fn pss(pid: i32) -> Option<u64> {
    parse_pss(&std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()?)
}

/// The line `Pss:    1234 kB`; others start alike (`Pss_Anon:`).
#[cfg(target_os = "linux")]
fn parse_pss(rollup: &str) -> Option<u64> {
    let line = rollup.lines().find_map(|l| l.strip_prefix("Pss:"))?;
    let kb: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kb * 1024)
}

#[cfg(not(target_os = "linux"))]
fn pss(_pid: i32) -> Option<u64> {
    None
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
    let ended = matches!(rest.next()?, "Z" | "X");
    let parent = rest.next()?.parse().ok()?;
    let started = Some(rest.nth(17)?.parse().ok()?);
    let proc = Proc { pid, started };
    Some(Row {
        proc,
        parent,
        ended,
    })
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

        /// `setsid x &` of a command: noted while its shell ran, and nobody's by the time of the kill.
        #[tokio::test]
        async fn what_left_the_tree_after_it_was_noted_lives_on() {
            let (mut child, started) = child("wait").await;
            let mut tree = KillTree::new(&child);
            tree.note();
            // The shell with a `sleep` below it ends: that has another parent then.
            let below = |of: &Proc| {
                let child = |p: &&Proc| row(p.pid).unwrap().parent == of.pid;
                started.iter().find(child).copied()
            };
            let two = started.iter().find_map(|p| Some((*p, below(p)?)));
            let (shell, left) = two.expect("a shell and its command");
            let other = started.iter().find(|p| **p != shell && **p != left);
            let stays = *other.unwrap();
            shell.signal(libc::SIGKILL);
            all_gone(&[shell]).await;
            tree.note();
            assert!(!tree.seen.contains(&left) && tree.seen.contains(&stays));
            tree.kill();
            all_gone(&[stays]).await;
            child.wait().await.unwrap();
            assert!(left.lives());
            left.signal(libc::SIGKILL);
        }

        /// A look reads all of `/proc`: only around a change, and never without end.
        #[tokio::test(start_paused = true)]
        async fn a_change_is_followed_by_a_few_looks() {
            let (child, _started) = child("wait").await;
            let mut tree = KillTree::new(&child);
            assert_eq!(tree.look_at(), None);
            tree.expect_change();
            let (start, mut looks) = (Instant::now(), vec![]);
            while let Some(at) = tree.look_at() {
                tokio::time::sleep_until(at).await;
                looks.push(start.elapsed().as_millis() / 100);
                tree.look();
            }
            assert_eq!(looks, [1, 5, 21, 85, 341]);
            assert_eq!(tree.seen.len(), 3);
        }

        /// The daemon dies: its end of the pipe closes, and nothing else happens.
        #[tokio::test]
        async fn what_is_stopped_when_the_daemon_dies_goes_on_or_ends() {
            let state = |p: &Proc| {
                let stat = std::fs::read_to_string(format!("/proc/{}/stat", p.pid)).unwrap();
                stat.rsplit(") ").next().unwrap().chars().next()
            };
            let (mut child, started) = child("wait").await;
            let tree = KillTree::new(&child);
            // While it still looks: it knows two of them, and one it does not know is as it was.
            let older = Proc {
                pid: started[2].pid,
                started: started[2].started.map(|t| t - 1),
            };
            let mut helper = Helper::start().unwrap();
            assert!(helper.knows(&[started[0], started[1], older]));
            started.iter().for_each(|p| p.signal(libc::SIGSTOP));
            let stopped = |p: &Proc| state(p) == Some('T');
            while !started.iter().all(stopped) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            drop(helper);
            while started[..2].iter().any(stopped) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert!(stopped(&started[2]), "another process with that id");
            started[2].signal(libc::SIGCONT);

            // Right before the first kill.
            let (all, helper) = tree.stop();
            assert_eq!(all.len(), 4);
            drop(helper.expect("something runs"));
            all_gone(&started).await;
            assert!(!child.wait().await.unwrap().success());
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
                look: None,
            });
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(child.try_wait().unwrap().is_none());
            assert!(started.iter().all(Proc::lives));
            drop(real);
            all_gone(&started).await;
        }

        #[tokio::test]
        async fn memory_is_that_of_the_whole_tree() {
            let (child, started) = child("wait").await;
            let _tree = KillTree::new(&child);
            let pid = child.id().unwrap();
            let gone = u32::MAX / 2;
            let used = memory(&[pid, gone]);
            assert_eq!(used.len(), 1, "one that is not there is missing");
            let own = pss(pid as i32).unwrap();
            let below: Vec<_> = started.iter().map(|p| pss(p.pid).unwrap()).collect();
            assert!(below.iter().all(|b| *b > 0));
            // Shared pages move a little between two readings.
            assert!(used[&pid] > own + below.iter().sum::<u64>() / 2);
        }

        #[test]
        fn the_line_of_the_sum_is_read() {
            let text = "5581-7ffe ---p 00000000 00:00 0  [rollup]\nRss:  900 kB\n\
                        Pss_Anon:  7 kB\nPss:   \t   1234 kB\nPss_File: 3 kB\n";
            assert_eq!(parse_pss(text), Some(1234 * 1024));
            assert_eq!(parse_pss("Rss: 1 kB\nPss: many kB"), None);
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
            "ANTHROPIC_CUSTOM_HEADERS",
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
