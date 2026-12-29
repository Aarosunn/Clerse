pub(crate) mod guard;
#[cfg(target_os = "linux")]
pub(crate) mod peer;
#[cfg(not(target_os = "linux"))]
pub(crate) mod peer {
    #[derive(Debug, PartialEq, Eq)]
    pub(crate) struct NotSure;

    pub(crate) fn descends_from_us<T>(_connection: &T, _pid: i32) -> Result<bool, NotSure> {
        Err(NotSure)
    }
}

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Duration, Instant};

pub(crate) const STDERR_TAIL_BYTES: usize = 2048;
pub(crate) const MAX_LINE_BYTES: usize = 32 * 1024 * 1024;
pub(crate) const LINE_END_BYTES: usize = 256;

/// What carries or picks a login (CLAUDE.md, hard rules). The names from
/// `ANTHROPIC_FEDERATION_RULE_ID` on are in the 2.1.354 binary.
pub(crate) const SCRUBBED_ENV: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "ANTHROPIC_CUSTOM_HEADERS",
    "ANTHROPIC_FEDERATION_RULE_ID",
    "ANTHROPIC_IDENTITY_TOKEN_FILE",
    "ANTHROPIC_PROFILE",
    "CLAUDE_CODE_HOST_CREDS_FILE",
    "CLAUDE_CODE_SESSION_ACCESS_TOKEN",
    "CLAUDE_SECURESTORAGE_CONFIG_DIR",
];
const SCRUBBED_ENV_PREFIXES: &[&str] = &[
    "CLAUDE_CODE_API_KEY_",
    "CLAUDE_CODE_GATEWAY_TOKEN_",
    "CLAUDE_CODE_OAUTH_",
    "CLAUDE_CODE_USE_",
    "CLERSE_",
];

/// Removes the login variables and `CLERSE_*` from `cmd` (CLAUDE.md, Hard rules). Not
/// `CLAUDE_CONFIG_DIR`: each account sets or removes its own.
pub fn scrub_inherited_env(cmd: &mut Command) {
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

#[derive(Default)]
pub(crate) struct Life {
    told_to_end: AtomicBool,
    end: watch::Sender<Option<Ended>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Ended {
    Surely,
    Unknown,
}

impl Life {
    pub(crate) fn tell_to_end(&self) {
        self.told_to_end.store(true, Ordering::Relaxed);
    }

    pub(crate) fn is_told_to_end(&self) -> bool {
        self.told_to_end.load(Ordering::Relaxed)
    }

    pub(crate) fn end(&self) {
        self.end.send_replace(Some(Ended::Surely));
    }

    pub(crate) fn lose_sight(&self) {
        self.end.send_if_modified(|end| {
            let open = end.is_none();
            end.get_or_insert(Ended::Unknown);
            open
        });
    }

    pub(crate) fn has_ended(&self) -> bool {
        *self.end.borrow() == Some(Ended::Surely)
    }

    pub(crate) async fn surely_ended(&self) -> bool {
        let mut end = self.end.subscribe();
        let end = end.wait_for(Option::is_some).await;
        *end.expect("its sender is in `self`") == Some(Ended::Surely)
    }
}

pub(crate) struct KillTree {
    root: Option<Proc>,
    seen: Vec<Proc>,
    look: Option<(Instant, Duration)>,
}

const FIRST_LOOK: Duration = Duration::from_millis(100);
const LOOK_FACTOR: u32 = 4;
const LAST_WAIT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Proc {
    pid: i32,
    started: Option<u64>,
}

struct Row {
    proc: Proc,
    parent: i32,
    ended: bool,
}

const LOOKS: usize = 10;

impl KillTree {
    pub(crate) fn new(child: &Child) -> Self {
        let root = child.id().map(|pid| {
            let pid = pid as i32;
            row(pid).map_or(Proc { pid, started: None }, |r| r.proc)
        });
        let tree = Self {
            root,
            seen: vec![],
            look: None,
        };
        tree.tell_guard(&[], false);
        tree
    }

    fn of(root: Proc, seen: Vec<Proc>) -> Self {
        Self {
            root: Some(root),
            seen,
            look: None,
        }
    }

    pub(crate) fn note(&mut self) {
        let mut known = self.known();
        let mut below = descendants(&known, &rows());
        if self.known() != known {
            known = self.known();
            below = descendants(&known, &rows());
        }
        known.extend(below);
        known.retain(|p| Some(*p) != self.root && p.lives());
        if self.seen != known {
            self.seen = known;
            self.tell_guard(&[], false);
        }
    }

    pub(crate) fn expect_change(&mut self) {
        self.look = Some((Instant::now() + FIRST_LOOK, FIRST_LOOK * LOOK_FACTOR));
    }

    pub(crate) fn look_at(&self) -> Option<Instant> {
        self.look.map(|(at, _)| at)
    }

    pub(crate) fn look(&mut self) {
        self.note();
        self.look = (self.look)
            .filter(|(_, wait)| *wait <= LAST_WAIT)
            .map(|(_, wait)| (Instant::now() + wait, wait * LOOK_FACTOR));
    }

    fn known(&self) -> Vec<Proc> {
        known_procs(self.root, &self.seen, Proc::runs)
    }

    pub(crate) fn kill(&self) {
        let tree = self.stop();
        self.signal_group(libc::SIGKILL);
        tree.iter().for_each(|p| p.signal(libc::SIGKILL));
    }

    fn stop(&self) -> Vec<Proc> {
        let Some(mut tree) = to_stop(self.root, &self.seen, Proc::runs) else {
            return vec![];
        };
        let stop = |tree: &[Proc], new: &[Proc]| {
            if self.tell_guard(tree, true) {
                new.iter().for_each(|p| p.signal(libc::SIGSTOP));
            }
        };
        stop(&tree, &tree);
        for _ in 0..LOOKS {
            let mut new = descendants(&tree, &rows());
            let known = self.known().into_iter();
            let more: Vec<_> = known
                .filter(|p| !tree.contains(p) && !new.contains(p))
                .collect();
            new.extend(more);
            if new.is_empty() {
                break;
            }
            tree.extend(&new);
            stop(&tree, &new);
        }
        tree
    }

    fn tell_guard(&self, more: &[Proc], ending: bool) -> bool {
        let others = [&self.seen, more].concat();
        (self.root).is_some_and(|root| guard::knows(root, &others, ending))
    }

    fn may_run(&self) -> bool {
        (self.root).is_some_and(|root| root.started.is_none() || root.runs())
    }

    pub(crate) fn forget(&mut self) {
        if let Some(root) = self.root.take() {
            guard::gone(root);
        }
        (self.seen, self.look) = (vec![], None);
    }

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
        self.forget();
    }
}

impl Proc {
    fn lives(&self) -> bool {
        self.started.is_some() && row(self.pid).is_some_and(|now| now.proc == *self)
    }

    fn runs(&self) -> bool {
        self.started.is_some() && row(self.pid).is_some_and(|now| now.proc == *self && !now.ended)
    }

    fn signal(&self, signal: i32) {
        if self.lives() {
            // SAFETY: a plain system call; a process that has just ended gives ESRCH.
            unsafe { libc::kill(self.pid, signal) };
        }
    }
}

pub(crate) fn runs_since(pid: u32, started: u64) -> bool {
    let (pid, started) = (pid as i32, Some(started));
    Proc { pid, started }.runs()
}

pub(crate) fn pid_namespace() -> Option<String> {
    let name = std::fs::read_link("/proc/self/ns/pid").ok()?;
    name.into_os_string().into_string().ok()
}

fn known_procs(
    root: Option<Proc>,
    seen: &[Proc],
    mut runs: impl FnMut(&Proc) -> bool,
) -> Vec<Proc> {
    match root {
        Some(root) if runs(&root) => vec![root],
        root => root.into_iter().chain(seen.iter().copied()).collect(),
    }
}

fn to_stop(
    root: Option<Proc>,
    seen: &[Proc],
    mut runs: impl FnMut(&Proc) -> bool,
) -> Option<Vec<Proc>> {
    let tree = known_procs(root, seen, &mut runs);
    if tree.iter().any(&mut runs) {
        return Some(tree);
    }
    let tree = known_procs(root, seen, &mut runs);
    tree.iter().any(&mut runs).then_some(tree)
}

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

/// Bytes used by each process and all it started, as PSS: RSS counts shared memory in each. One
/// that cannot be read is missing. Reads `/proc`: not for a task that must not wait.
/// proc_pid_smaps_rollup(5).
pub(crate) fn memory(pids: &[u32]) -> HashMap<u32, u64> {
    let all = rows();
    let of = |pid: u32| {
        let root = row(pid as i32)?.proc;
        let own = pss(root.pid)?;
        let below = descendants(&[root], &all);
        Some(own + below.iter().filter_map(|p| pss(p.pid)).sum::<u64>())
    };
    pids.iter().filter_map(|&p| Some((p, of(p)?))).collect()
}

#[cfg(target_os = "linux")]
fn pss(pid: i32) -> Option<u64> {
    parse_pss(&std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()?)
}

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
    parse_stat(pid, &stat(pid).ok()?)
}

#[cfg(target_os = "linux")]
fn stat(pid: i32) -> std::io::Result<String> {
    let stat = std::fs::read(format!("/proc/{pid}/stat"))?;
    Ok(String::from_utf8_lossy(&stat).into_owned())
}

#[cfg(target_os = "linux")]
pub(crate) fn has_ended(pid: u32) -> bool {
    match stat(pid as i32) {
        Ok(stat) => parse_stat(pid as i32, &stat).is_some_and(|row| row.ended),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound && pid_namespace().is_some(),
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn has_ended(_pid: u32) -> bool {
    false
}

/// proc_pid_stat(5): the name can hold anything, `)` too; the start is field 22.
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

#[derive(Clone, Default)]
pub(crate) struct StderrTail(Arc<Mutex<Vec<u8>>>);

impl StderrTail {
    pub(crate) fn keep(
        &self,
        mut stderr: impl AsyncRead + Unpin + Send + 'static,
    ) -> JoinHandle<()> {
        let tail = self.0.clone();
        tokio::spawn(async move {
            let mut part = [0; 4096];
            while let Ok(n @ 1..) = stderr.read(&mut part).await {
                let mut tail = tail
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                tail.extend_from_slice(&part[..n]);
                let excess = tail.len().saturating_sub(STDERR_TAIL_BYTES);
                tail.drain(..excess);
            }
        })
    }

    pub(crate) fn text(&self) -> String {
        let tail = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        String::from_utf8_lossy(&tail).into_owned()
    }
}

pub(crate) struct AbortOnDrop<T = ()>(pub(crate) JoinHandle<T>);
impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Read {
    Whole,
    Last,
    TooLong { end: Vec<u8> },
    End,
}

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
    #[tokio::test]
    async fn the_stderr_tail_can_be_read_while_something_still_holds_stderr_open() {
        use tokio::io::AsyncWriteExt;
        let (mut writes, reads) = tokio::io::duplex(64);
        let tail = super::StderrTail::default();
        let task = tail.keep(reads);
        let long = "x".repeat(super::STDERR_TAIL_BYTES);
        writes.write_all(long.as_bytes()).await.unwrap();
        writes.write_all(b"boom").await.unwrap();
        let read = tokio::time::timeout(std::time::Duration::from_secs(1), async {
            while !tail.text().ends_with("boom") {
                tokio::task::yield_now().await;
            }
        });
        read.await.expect("the tail before stderr closes");
        assert_eq!(tail.text().len(), super::STDERR_TAIL_BYTES);
        assert!(!task.is_finished());
    }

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

        #[test]
        fn stop_keeps_the_noted_command_when_the_cli_ends_between_looks() {
            let cli = Proc {
                pid: 10,
                started: Some(1),
            };
            let command = Proc {
                pid: 20,
                started: Some(2),
            };
            let mut cli_alive = true;
            let targets = to_stop(Some(cli), &[command], |p| {
                if *p == cli {
                    std::mem::take(&mut cli_alive)
                } else {
                    *p == command
                }
            });
            assert_eq!(targets, Some(vec![cli, command]));
            assert_eq!(to_stop(Some(cli), &[command], |_| true), Some(vec![cli]));
            assert_eq!(to_stop(Some(cli), &[command], |_| false), None);
        }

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

        #[tokio::test]
        async fn what_left_the_tree_after_it_was_noted_lives_on() {
            let (mut child, started) = child("wait").await;
            let mut tree = KillTree::new(&child);
            tree.note();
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

        #[tokio::test]
        async fn the_guard_ends_what_a_dead_daemon_left_and_nobody_else() {
            let root = |child: &Child| row(child.id().unwrap() as i32).unwrap().proc;
            let older = |p: &Proc| Proc {
                pid: p.pid,
                started: p.started.map(|t| t - 1),
            };
            let (mut hangs, below) = child("wait").await;
            let (mut other, others) = child("wait").await;
            let mut guard = guard::Guard::new();
            assert!(guard.knows(root(&hangs), &[], false));
            let not_these: Vec<_> = others.iter().map(older).collect();
            assert!(guard.knows(older(&root(&other)), &not_these, true));
            drop(guard);
            all_gone(&below).await;
            assert!(!hangs.wait().await.unwrap().success());
            assert!(other.try_wait().unwrap().is_none());
            assert!(others.iter().all(Proc::lives));
            drop(KillTree::new(&other));
            all_gone(&others).await;
        }

        #[tokio::test]
        async fn a_cli_has_time_to_end_by_itself_after_the_daemon() {
            let (mut ends, below) = child("sleep 0.5; exit 7").await;
            let root = row(ends.id().unwrap() as i32).unwrap().proc;
            let mut guard = guard::Guard::new();
            assert!(guard.knows(root, &below, false));
            drop(guard);
            assert_eq!(ends.wait().await.unwrap().code(), Some(7));
            all_gone(&below).await;
        }

        #[tokio::test]
        async fn a_new_guard_knows_what_the_last_one_did() {
            let (mut one, below_one) = child("wait").await;
            let (mut two, below_two) = child("wait").await;
            let root = |child: &Child| row(child.id().unwrap() as i32).unwrap().proc;
            let mut guard = guard::Guard::new();
            assert!(guard.knows(root(&one), &[], false));
            guard.dies();
            assert!(guard.knows(root(&two), &[], false));
            assert!(one.try_wait().unwrap().is_none());
            drop(guard);
            all_gone(&[below_one, below_two].concat()).await;
            assert!(!one.wait().await.unwrap().success());
            assert!(!two.wait().await.unwrap().success());
        }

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
            "CLERSE_HOME",
            "CLERSE_SOCKET",
            "CLERSE_TRANSCRIPTS_DIR",
        ];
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
