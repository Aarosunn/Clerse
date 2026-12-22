//! Persistent sessions (ADR 0009).
//!
//! A `claude -p --input-format stream-json` process takes a second user message after `result`,
//! so a turn that continues from the node a session last produced can go on in it instead of
//! paying a spawn + `--resume` (recorded: `dev/fixtures/claude/multiturn.ndjson`).
//!
//! Ownership: an [`AnySession`] is owned by exactly one place. While a turn runs in it, the `Turn`
//! owns it (so it is neither idle nor evictable). When the turn ends well it goes into the
//! [`Pool`], keyed by the assistant node it produced (its "tip"); the next turn from that node
//! takes it back out. Dropping a session kills its process (Claude: the whole group), so eviction,
//! idle timeout and daemon shutdown all just drop it.

use crate::App;
use crate::drivers::{self, AnySession, Purpose, Setup};
use clerse_protocol::NodeId;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

/// `global/max_live_processes`: idle processes kept (0-8, default 3, LRU).
const DEFAULT_MAX_LIVE: usize = 3;
/// `global/live_idle_secs`: an idle process is killed after this (1-86400, default 10 minutes).
const DEFAULT_IDLE_SECS: u64 = 600;

struct Idle {
    id: u64,
    tip: NodeId,
    /// What its last turn ran with.
    setup: Setup,
    session: AnySession,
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
    pub(crate) async fn take_wait(&self, tip: NodeId, wanted: &Setup) -> Option<AnySession> {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable(); // before the checks: a change in between must wake us
            if let Some(s) = self.take(tip, wanted) {
                return Some(s);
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

    /// The idle session that last produced `tip`, if it can run a turn as `wanted` and still lives.
    pub(crate) fn take(&self, tip: NodeId, wanted: &Setup) -> Option<AnySession> {
        let mut session = {
            let mut idle = self.idle.lock().unwrap_or_else(|e| e.into_inner());
            let i = (idle.iter()).position(|p| p.tip == tip && drivers::fits(&p.setup, wanted))?;
            idle.remove(i).session
        };
        session.park(false);
        session.alive().then_some(session)
    }

    /// Park `session` as the one of `tip`; evicts (kills) the least recently used beyond `cap`.
    /// Returns the entry's id, for [`Self::expire`].
    pub(crate) fn put(&self, tip: NodeId, setup: Setup, session: AnySession, cap: usize) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        session.park(true);
        let evicted: Vec<Idle> = {
            let mut idle = self.idle.lock().unwrap_or_else(|e| e.into_inner());
            idle.push(Idle {
                id,
                tip,
                setup,
                session,
            });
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

    /// `(entry_id, tip, purpose)` of every session idle now, so a caller can decide which to evict
    /// without holding the pool lock across store reads.
    pub(crate) fn idle(&self) -> Vec<(u64, NodeId, Purpose)> {
        self.idle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|p| (p.id, p.tip, p.setup.purpose.clone()))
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

/// Park a finished turn's session and arm its idle timer.
pub(crate) fn park(app: &Arc<App>, tip: NodeId, setup: Setup, session: AnySession) {
    let id = app.live.put(tip, setup, session, max_live(app));
    let (a, idle) = (app.clone(), idle_for(app));
    app.spawn(async move {
        tokio::time::sleep(idle).await;
        a.live.expire(id);
    });
}
