//! The bounded queue from the reader of a connection to one chat. A chat that reads too slowly
//! holds the reader back for a limited time, then loses its place ([`End::TooSlow`]): one stuck
//! chat must not freeze the others.

use super::link::{Exit, Limits, Link};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio::time::timeout;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum End {
    Closed(Exit),
    TooSlow,
    Replaced,
}

pub(crate) struct Patience {
    left: Duration,
    at: Instant,
}

impl Patience {
    pub(crate) fn new(stall: Duration) -> Self {
        Self {
            left: stall * 2,
            at: Instant::now(),
        }
    }

    pub(crate) fn left(&mut self, stall: Duration, now: Instant) -> Duration {
        let passed = now.saturating_duration_since(self.at);
        self.left = (self.left + passed / 4).min(stall * 2);
        self.at = now;
        self.left
    }

    pub(crate) fn spend(&mut self, waited: Duration, now: Instant) {
        self.left = self.left.saturating_sub(waited);
        self.at = now;
    }
}

type Queued<M> = (M, Option<OwnedSemaphorePermit>);

pub(crate) struct Slot<M> {
    queue: mpsc::Sender<Queued<M>>,
    room: Arc<Semaphore>,
    bytes: usize,
    first: mpsc::UnboundedSender<M>,
    waiting: Arc<watch::Sender<usize>>,
    end: Arc<OnceLock<End>>,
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

pub(crate) struct Inbox<M> {
    queue: mpsc::Receiver<Queued<M>>,
    first: mpsc::UnboundedReceiver<M>,
    waiting: Arc<watch::Sender<usize>>,
    taking: bool,
    end: Arc<OnceLock<End>>,
}

pub(crate) fn inbox<M>(limits: &Limits) -> (Slot<M>, Inbox<M>) {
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
    pub(crate) fn belongs_to(&self, inbox: &Inbox<M>) -> bool {
        Arc::ptr_eq(&self.end, &inbox.end)
    }

    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.end, &other.end)
    }

    pub(crate) fn end(&self, why: End) {
        let _ = self.end.set(why);
    }

    pub(crate) fn jump(&self, message: M) {
        let _ = self.first.send(message);
    }

    pub(crate) fn unread(&self) -> bool {
        *self.waiting.borrow() > 0
    }

    pub(crate) async fn all_read(&self) {
        let mut waiting = self.waiting.subscribe();
        tokio::select! {
            _ = waiting.wait_for(|n| *n == 0) => {}
            () = self.queue.closed() => {}
        }
    }

    pub(crate) async fn queue(&self, message: M, limit: Duration) -> bool {
        self.waiting.send_modify(|n| *n += 1);
        let sent = (self.queue.send_timeout((message, None), limit).await).is_ok();
        if !sent {
            self.waiting.send_modify(|n| *n -= 1);
            self.end(End::TooSlow);
        }
        sent
    }

    pub(crate) async fn deliver(&self, message: M, link: &Link) -> bool {
        self.waiting.send_modify(|n| *n += 1);
        let stall = link.limits.stall;
        let half_free = |free: usize, all: usize| free * 2 >= all;
        if half_free(self.queue.capacity(), self.queue.max_capacity())
            && half_free(self.room.available_permits(), self.bytes)
        {
            self.stalled.store(0, Ordering::Relaxed);
        }
        let stalled = Duration::from_micros(self.stalled.load(Ordering::Relaxed));
        let since = Instant::now();
        let in_all = link.patience().left(stall, since);
        let left = stall.saturating_sub(stalled).min(in_all);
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
    pub(crate) async fn next(&mut self) -> Result<M, End> {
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
