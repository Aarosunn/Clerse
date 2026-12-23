//! The bounded queue from the reader of a connection to one chat: bounded by its messages and by the
//! bytes of the lines they came in.
//!
//! A chat that reads too slowly holds the reader back for a limited time in all, then loses its
//! place ([`End::TooSlow`]), so one stuck chat cannot freeze the others. Nor can many together:
//! [`Patience`].

use super::link::{Exit, Limits, Link};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio::time::timeout;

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

/// A message with the room it takes until it is read.
type Queued<M> = (M, Option<OwnedSemaphorePermit>);

/// The reader's side.
pub struct Slot<M> {
    queue: mpsc::Sender<Queued<M>>,
    /// Bytes that may still wait, of `bytes` in all.
    room: Arc<Semaphore>,
    bytes: usize,
    first: mpsc::UnboundedSender<M>,
    /// How many messages the chat has not taken in ([`Self::unread`]).
    waiting: Arc<watch::Sender<usize>>,
    /// Also tells two owners of the same conversation apart.
    end: Arc<OnceLock<End>>,
    /// Microseconds it has held the reader back. Only the reader uses it.
    stalled: Arc<AtomicU64>,
}

impl<M> Clone for Slot<M> {
    fn clone(&self) -> Self {
        Self {
            queue: self.queue.clone(),
            room: self.room.clone(),
            bytes: self.bytes,
            first: self.first.clone(),
            waiting: self.waiting.clone(),
            end: self.end.clone(),
            stalled: self.stalled.clone(),
        }
    }
}

/// The chat's side.
pub struct Inbox<M> {
    queue: mpsc::Receiver<Queued<M>>,
    first: mpsc::UnboundedReceiver<M>,
    waiting: Arc<watch::Sender<usize>>,
    /// The last message came from `queue`, and is one of `waiting` until the next is asked for.
    taking: bool,
    end: Arc<OnceLock<End>>,
}

pub fn inbox<M>(limits: &Limits) -> (Slot<M>, Inbox<M>) {
    let (queue, messages) = mpsc::channel(limits.queue.max(1));
    let bytes = limits.queue_bytes.clamp(1, u32::MAX as usize);
    let (first, jumped) = mpsc::unbounded_channel();
    let waiting = Arc::new(watch::Sender::new(0));
    let end = Arc::default();
    let slot = Slot {
        queue,
        room: Arc::new(Semaphore::new(bytes)),
        bytes,
        first,
        waiting: waiting.clone(),
        end: Arc::clone(&end),
        stalled: Arc::default(),
    };
    let inbox = Inbox {
        queue: messages,
        first: jumped,
        waiting,
        taking: false,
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
    pub fn jump(&self, message: M) {
        let _ = self.first.send(message);
    }

    /// Has something arrived that the chat has not taken in? It has once it asks for the next message.
    pub fn unread(&self) -> bool {
        *self.waiting.borrow() > 0
    }

    /// Waits until it has all, or is gone.
    pub async fn all_read(&self) {
        let mut waiting = self.waiting.subscribe();
        tokio::select! {
            _ = waiting.wait_for(|n| *n == 0) => {}
            () = self.queue.closed() => {}
        }
    }

    /// Queues `message` from beside the reader, so it may wait: for `limit`.
    /// `false`: nobody gets it, and the slot should be forgotten.
    pub async fn queue(&self, message: M, limit: Duration) -> bool {
        self.waiting.send_modify(|n| *n += 1);
        let sent = (self.queue.send_timeout((message, None), limit).await).is_ok();
        if !sent {
            self.waiting.send_modify(|n| *n -= 1);
            self.end(End::TooSlow);
        }
        sent
    }

    /// Queues `message` from the reader, waiting for at most `Limits::stall` in all since the chat
    /// last caught up, and for no more than the link's [`Patience`].
    /// `false`: nobody gets it, and the slot should be forgotten.
    pub async fn deliver(&self, message: M, link: &Link) -> bool {
        self.waiting.send_modify(|n| *n += 1); // if it does not get there, the slot is over
        let stall = link.limits.stall;
        let half_free = |free: usize, all: usize| free * 2 >= all;
        if half_free(self.queue.capacity(), self.queue.max_capacity())
            && half_free(self.room.available_permits(), self.bytes)
        {
            self.stalled.store(0, Ordering::Relaxed); // it has caught up
        }
        let stalled = Duration::from_micros(self.stalled.load(Ordering::Relaxed));
        let since = Instant::now();
        let in_all = link.patience().left(stall, since);
        let left = stall.saturating_sub(stalled).min(in_all);
        // A line longer than all of the room takes all of it. If the chat goes, so does what waits,
        // and there is room.
        let bytes = link.line_bytes().min(self.bytes) as u32;
        let sent = timeout(left, async {
            let place = self.queue.reserve().await.ok()?;
            let room = self.room.clone().acquire_many_owned(bytes).await.ok();
            place.send((message, room));
            Some(())
        })
        .await;
        let waited = since.elapsed();
        link.patience().spend(waited, since + waited);
        match sent {
            Ok(Some(())) => {
                let stalled = (stalled + waited).as_micros();
                let stalled = u64::try_from(stalled).unwrap_or(u64::MAX);
                self.stalled.store(stalled, Ordering::Relaxed);
                true
            }
            Ok(None) => false,
            Err(_) => {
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
        if std::mem::take(&mut self.taking) {
            self.waiting.send_modify(|n| *n -= 1);
        }
        let message = tokio::select! {
            biased;
            Some(message) = self.first.recv() => Some(message),
            queued = self.queue.recv() => {
                self.taking = queued.is_some();
                queued.map(|(message, _)| message)
            }
        };
        message.ok_or_else(|| self.end.get().cloned().unwrap_or(End::Replaced))
    }
}
