//! Persistent `claude` processes (ADR 0009).
//!
//! A `claude -p --input-format stream-json` process takes a second user message after `result`,
//! so a turn that continues from the node a process last produced can write to its stdin instead
//! of paying a spawn + `--resume` (recorded: `dev/fixtures/claude/multiturn.ndjson`).
//!
//! Ownership: a [`Live`] is owned by exactly one place. While a turn runs it, the `Turn` owns it
//! (so it is neither idle nor evictable). When the turn ends well it goes into the [`Pool`], keyed
//! by the assistant node it produced (its "tip"); the next turn from that node takes it back out.
//! Dropping a `Live` SIGKILLs its process group, so eviction, idle timeout, cancel and daemon
//! shutdown all just drop it.

use crate::App;
use crate::drivers::claude::{AbortOnDrop, KillGroup, STDERR_TAIL_BYTES};
use crate::features::accounts::Cli;
use clerse_protocol::{NodeId, PermissionMode};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Notify;
use tokio::sync::mpsc::{self, error::TryRecvError};

/// `global/max_live_processes`: idle processes kept (0-8, default 3, LRU).
const DEFAULT_MAX_LIVE: usize = 3;
/// `global/live_idle_secs`: an idle process is killed after this (1-86400, default 10 minutes).
const DEFAULT_IDLE_SECS: u64 = 600;

/// What a running process was started with. A process is reused only for a turn whose own
/// choices are identical (ADR 0006: model, effort and permission mode are per turn and fixed on
/// the command line; there is no recorded control request that changes them, so a difference
/// means a fresh spawn).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Key {
    /// The account too: a process is signed in as one.
    pub cli: Cli,
    pub cwd: PathBuf,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: PermissionMode,
}

pub(crate) struct Live {
    child: Child,
    group: KillGroup,
    /// Lines for the process's stdin (a task writes them, so a stalled process cannot block us).
    pub tx: mpsc::UnboundedSender<String>,
    /// Stdout lines; closed (`None`) once the process's stdout ends.
    pub lines: mpsc::UnboundedReceiver<String>,
    /// Set while parked: the reader task kills the process if it starts a turn on its own.
    parked: Arc<AtomicBool>,
    tail: Arc<Mutex<Vec<u8>>>,
    stderr_task: AbortOnDrop,
    _writer: AbortOnDrop,
    _pump: AbortOnDrop,
}

impl Live {
    pub(crate) fn spawn(cmd: &mut Command) -> std::io::Result<Live> {
        let mut child = cmd.spawn()?;
        let group = KillGroup(child.id());
        let mut stdin = child.stdin.take().expect("piped");
        let stdout = child.stdout.take().expect("piped");
        let mut stderr = child.stderr.take().expect("piped");

        // Keep the last few KB of stderr for the error message if the process dies.
        let tail = Arc::new(Mutex::new(Vec::<u8>::new()));
        let tail_w = tail.clone();
        let stderr_task = AbortOnDrop(tokio::spawn(async move {
            let mut buf = [0u8; 1024];
            while let Ok(n) = stderr.read(&mut buf).await {
                if n == 0 {
                    break;
                }
                let mut t = tail_w.lock().unwrap_or_else(|e| e.into_inner());
                t.extend_from_slice(&buf[..n]);
                let excess = t.len().saturating_sub(STDERR_TAIL_BYTES);
                t.drain(..excess);
            }
        }));
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let writer = AbortOnDrop(tokio::spawn(async move {
            while let Some(line) = rx.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
            }
        }));
        // Stdout is read by a task, not by whoever holds the process now: an idle process's
        // output (and its exit) must not be lost between turns.
        let (line_tx, lines) = mpsc::unbounded_channel::<String>();
        let parked = Arc::new(AtomicBool::new(false));
        let (parked_p, pid) = (parked.clone(), child.id());
        let pump = AbortOnDrop(tokio::spawn(async move {
            let mut out = BufReader::new(stdout).lines();
            while let Ok(Some(l)) = out.next_line().await {
                if parked_p.load(Ordering::Acquire) && starts_a_turn(&l) {
                    // Paid output nobody asked for (a finished background shell wakes the CLI,
                    // recorded: `bg.ndjson`). Kill now so it cannot go on; the next send forks.
                    eprintln!(
                        "clerse-daemon: parked process {pid:?} started a turn on its own; killed"
                    );
                    KillGroup(pid).kill();
                    break;
                }
                if line_tx.send(l).is_err() {
                    break;
                }
            }
        }));
        Ok(Live {
            child,
            group,
            tx,
            lines,
            parked,
            tail,
            stderr_task,
            _writer: writer,
            _pump: pump,
        })
    }

    pub(crate) fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    pub(crate) fn kill(&self) {
        self.group.kill(); // the whole tree, so a hung tool can't linger
    }

    /// Still usable for a new message? Throws away whatever it printed while idle (a late context
    /// answer, rate-limit notices); false when its stdout closed or it exited, or when it printed
    /// output of a turn nobody sent (review-7 #2: then it is killed, the caller forks).
    pub(crate) fn alive(&mut self) -> bool {
        loop {
            match self.lines.try_recv() {
                Ok(l) if starts_a_turn(&l) => {
                    self.kill();
                    return false;
                }
                Ok(_) => {}
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
        matches!(self.child.try_wait(), Ok(None))
    }

    /// The process is done (or being killed): its exit status, killing it if it will not exit
    /// within 10 s.
    pub(crate) async fn reap(&mut self) -> String {
        match tokio::time::timeout(Duration::from_secs(10), self.child.wait()).await {
            Ok(s) => s.map(|s| s.to_string()).unwrap_or_else(|e| e.to_string()),
            Err(_) => {
                self.group.kill();
                let _ = self.child.wait().await;
                "killed after not exiting within 10s".into()
            }
        }
    }

    /// The last bytes of stderr, once the process has ended (waits a moment for the reader).
    pub(crate) async fn stderr_tail(&mut self) -> String {
        let _ = tokio::time::timeout(Duration::from_secs(1), &mut self.stderr_task.0).await;
        let t = self.tail.lock().unwrap_or_else(|e| e.into_inner());
        String::from_utf8_lossy(&t).trim().to_owned()
    }
}

/// A line only a turn prints. Late context answers, rate-limit and task bookkeeping lines are
/// not; a `task_notification` / new `init` / `assistant` / `result` / `control_request` while
/// parked means the CLI woke up by itself.
fn starts_a_turn(line: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
        return false;
    };
    match v["type"].as_str() {
        Some("assistant" | "result" | "control_request") => true,
        Some("system") => matches!(v["subtype"].as_str(), Some("init" | "task_notification")),
        _ => false,
    }
}

struct Idle {
    id: u64,
    tip: NodeId,
    key: Key,
    live: Live,
}

/// Idle processes, least recently used first.
#[derive(Default)]
pub(crate) struct Pool {
    idle: Mutex<Vec<Idle>>,
    next_id: AtomicU64,
    /// Tips whose turn has its `result` but still holds the process (waiting for the context
    /// answer, up to 3 s). A turn from such a tip waits for it instead of spawning a fork.
    settling: Mutex<HashSet<NodeId>>,
    changed: Notify,
}

/// Marks `tip` as settling until dropped (after the process was parked or killed).
pub(crate) struct Settling(Arc<App>, NodeId);
impl Drop for Settling {
    fn drop(&mut self) {
        self.0
            .live
            .settling
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.1);
        self.0.live.changed.notify_waiters();
    }
}

impl Pool {
    pub(crate) fn settling(app: &Arc<App>, tip: NodeId) -> Settling {
        app.live
            .settling
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(tip);
        Settling(app.clone(), tip)
    }

    /// [`Self::take`], first waiting for a turn that is just finishing with that process.
    pub(crate) async fn take_wait(&self, tip: NodeId, key: &Key) -> Option<Live> {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable(); // before the checks: a change in between must wake us
            if let Some(l) = self.take(tip, key) {
                return Some(l);
            }
            if !self
                .settling
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(&tip)
            {
                return None;
            }
            changed.await;
        }
    }

    /// The idle process that last produced `tip`, if it was started with `key` and still lives.
    pub(crate) fn take(&self, tip: NodeId, key: &Key) -> Option<Live> {
        let mut live = {
            let mut idle = self.idle.lock().unwrap_or_else(|e| e.into_inner());
            let i = idle.iter().position(|p| p.tip == tip && p.key == *key)?;
            idle.remove(i).live
        };
        live.parked.store(false, Ordering::Release);
        live.alive().then_some(live)
    }

    /// Park `live` as the process of `tip`; evicts (kills) the least recently used beyond `cap`.
    /// Returns the entry's id, for [`Self::expire`].
    pub(crate) fn put(&self, tip: NodeId, key: Key, live: Live, cap: usize) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        live.parked.store(true, Ordering::Release);
        let evicted: Vec<Idle> = {
            let mut idle = self.idle.lock().unwrap_or_else(|e| e.into_inner());
            idle.push(Idle { id, tip, key, live });
            let over = idle.len().saturating_sub(cap);
            idle.drain(..over).collect()
        };
        drop(evicted); // kills them, outside the lock
        id
    }

    /// Kill the least recently used idle processes beyond `cap` (the cap was lowered).
    pub(crate) fn trim(&self, cap: usize) {
        let evicted: Vec<Idle> = {
            let mut idle = self.idle.lock().unwrap_or_else(|e| e.into_inner());
            let over = idle.len().saturating_sub(cap);
            idle.drain(..over).collect()
        };
        drop(evicted);
    }

    /// Snapshot of `(entry_id, tip, mode)` for every currently idle process, so a caller can
    /// decide which to evict without holding the pool lock across store reads.
    pub(crate) fn idle_modes(&self) -> Vec<(u64, NodeId, PermissionMode)> {
        self.idle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|p| (p.id, p.tip, p.key.mode))
            .collect()
    }

    /// Kill entry `id` if it is still idle (the idle timer).
    pub(crate) fn expire(&self, id: u64) {
        let gone = {
            let mut idle = self.idle.lock().unwrap_or_else(|e| e.into_inner());
            idle.iter().position(|p| p.id == id).map(|i| idle.remove(i))
        };
        drop(gone);
    }

    /// Kill everything (daemon shutdown).
    pub(crate) fn clear(&self) {
        let all = std::mem::take(&mut *self.idle.lock().unwrap_or_else(|e| e.into_inner()));
        drop(all);
    }
}

fn setting_u64(app: &App, key: &str) -> Option<u64> {
    app.store
        .get_setting("global", key)
        .ok()
        .flatten()?
        .as_u64()
}

pub(crate) fn max_live(app: &App) -> usize {
    setting_u64(app, "max_live_processes").map_or(DEFAULT_MAX_LIVE, |n| n.min(8) as usize)
}

pub(crate) fn idle_for(app: &App) -> Duration {
    Duration::from_secs(
        setting_u64(app, "live_idle_secs").map_or(DEFAULT_IDLE_SECS, |n| n.clamp(1, 86_400)),
    )
}

/// Park a finished turn's process and arm its idle timer.
pub(crate) fn park(app: &Arc<App>, tip: NodeId, key: Key, live: Live) {
    let id = app.live.put(tip, key, live, max_live(app));
    let (a, idle) = (app.clone(), idle_for(app));
    app.spawn(async move {
        tokio::time::sleep(idle).await;
        a.live.expire(id);
    });
}
