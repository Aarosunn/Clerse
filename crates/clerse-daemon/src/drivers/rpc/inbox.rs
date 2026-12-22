//! The bounded queue from the reader of a connection to one chat.
//!
//! A chat that reads too slowly holds the reader back for a limited time in all, then loses its
//! place ([`End::TooSlow`]), so one stuck chat cannot freeze the others. Nor can many together:
//! [`Patience`].

use super::link::{Exit, Link};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Why no more messages come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// The process is gone; a running turn was cut off.
    Closed(Exit),
    /// The queue stayed full. The conversation may still be working: interrupt its turn.
    TooSlow,
    /// The same conversation was opened again, and the newer owner gets its messages.
    Replaced,
}

/// How long full queues may still hold the reader back, over all threads: several stuck chats, one
/// after the other, must not freeze the others either. At most two `Limits::stall` at once; a
/// quarter of the time that passes is won back. So of any `t` it takes at most `2 * stall + t / 4`,
/// which leaves room for a reply within `Limits::stop`.
pub struct Patience {
    left: Duration,
    at: Instant,
}

impl Patience {
    pub fn new(stall: Duration) -> Self {
        Self {
            left: stall * 2,
            at: Instant::now(),
        }
    }

    pub fn left(&mut self, stall: Duration, now: Instant) -> Duration {
        let passed = now.saturating_duration_since(self.at);
        self.left = (self.left + passed / 4).min(stall * 2);
        self.at = now;
        self.left
    }

    /// The reader was held back for `waited`, until `now`.
    pub fn spend(&mut self, waited: Duration, now: Instant) {
        self.left = self.left.saturating_sub(waited);
        self.at = now;
    }
}

/// The reader's side.
pub struct Slot<M> {
    queue: mpsc::Sender<M>,
    first: mpsc::UnboundedSender<M>,
    /// Also tells two owners of the same conversation apart.
    end: Arc<OnceLock<End>>,
    /// Microseconds it has held the reader back. Only the reader uses it.
    stalled: Arc<AtomicU64>,
}

impl<M> Clone for Slot<M> {
    fn clone(&self) -> Self {
        Self {
            queue: self.queue.clone(),
            first: self.first.clone(),
            end: self.end.clone(),
            stalled: self.stalled.clone(),
        }
    }
}

/// The chat's side.
pub struct Inbox<M> {
    queue: mpsc::Receiver<M>,
    first: mpsc::UnboundedReceiver<M>,
    end: Arc<OnceLock<End>>,
}

pub fn inbox<M>(size: usize) -> (Slot<M>, Inbox<M>) {
    let (queue, messages) = mpsc::channel(size.max(1));
    let (first, jumped) = mpsc::unbounded_channel();
    let end = Arc::default();
    let slot = Slot {
        queue,
        first,
        end: Arc::clone(&end),
        stalled: Arc::default(),
    };
    let inbox = Inbox {
        queue: messages,
        first: jumped,
        end,
    };
    (slot, inbox)
}

impl<M> Slot<M> {
    pub fn belongs_to(&self, inbox: &Inbox<M>) -> bool {
        Arc::ptr_eq(&self.end, &inbox.end)
    }

    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.end, &other.end)
    }

    /// Says why the messages stop. The first reason counts. Before the slot is let go of, always.
    pub fn end(&self, why: End) {
        let _ = self.end.set(why);
    }

    /// Puts `message` before all that waits. Never waits: for the few that a chat causes itself.
    #[allow(dead_code)] // The ACP driver uses it, and comes with the next merge of its lane.
    pub fn jump(&self, message: M) {
        let _ = self.first.send(message);
    }

    /// Queues `message` from beside the reader, so it may wait: for `limit`, and then it is lost.
    pub async fn queue(&self, message: M, limit: Duration) {
        let _ = self.queue.send_timeout(message, limit).await;
    }

    /// Queues `message` from the reader, waiting for at most `Limits::stall` in all since the chat
    /// last caught up, and for no more than the link's [`Patience`].
    /// `false`: nobody gets it, and the slot should be forgotten.
    pub async fn deliver(&self, message: M, link: &Link) -> bool {
        let stall = link.limits.stall;
        if self.queue.capacity() * 2 >= self.queue.max_capacity() {
            self.stalled.store(0, Ordering::Relaxed); // it has caught up
        }
        let stalled = Duration::from_micros(self.stalled.load(Ordering::Relaxed));
        let since = Instant::now();
        let in_all = link.patience().left(stall, since);
        let left = stall.saturating_sub(stalled).min(in_all);
        let sent = self.queue.send_timeout(message, left).await;
        let waited = since.elapsed();
        link.patience().spend(waited, since + waited);
        match sent {
            Ok(()) => {
                let stalled = (stalled + waited).as_micros();
                let stalled = u64::try_from(stalled).unwrap_or(u64::MAX);
                self.stalled.store(stalled, Ordering::Relaxed);
                true
            }
            Err(mpsc::error::SendTimeoutError::Closed(_)) => false,
            Err(mpsc::error::SendTimeoutError::Timeout(_)) => {
                eprintln!(
                    "clerse-daemon: warn: {}: a chat reads its messages too slowly",
                    link.agent
                );
                self.end(End::TooSlow);
                false
            }
        }
    }
}

impl<M> Inbox<M> {
    /// The next message; after the last one, why there are no more. Cancel safe.
    pub async fn next(&mut self) -> Result<M, End> {
        let message = tokio::select! {
            biased;
            Some(message) = self.first.recv() => Some(message),
            message = self.queue.recv() => message,
        };
        message.ok_or_else(|| self.end.get().cloned().unwrap_or(End::Replaced))
    }
}
