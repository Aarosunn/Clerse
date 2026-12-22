//! The bounded queue from the reader of a connection to one chat.
//!
//! A chat that reads too slowly holds the reader back for a limited time in all, then loses its
//! place ([`End::TooSlow`]), so one stuck chat cannot freeze the others.

use super::link::Exit;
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
    pub fn jump(&self, message: M) {
        let _ = self.first.send(message);
    }

    /// Queues `message`, waiting for at most `stall` in all since the chat last caught up.
    /// `false`: nobody gets it, and the slot should be forgotten.
    pub async fn deliver(&self, message: M, stall: Duration, agent: &str) -> bool {
        if self.queue.capacity() * 2 >= self.queue.max_capacity() {
            self.stalled.store(0, Ordering::Relaxed); // it has caught up
        }
        let stalled = Duration::from_micros(self.stalled.load(Ordering::Relaxed));
        let left = stall.saturating_sub(stalled);
        let since = Instant::now();
        match self.queue.send_timeout(message, left).await {
            Ok(()) => {
                let stalled = (stalled + since.elapsed()).as_micros();
                let stalled = u64::try_from(stalled).unwrap_or(u64::MAX);
                self.stalled.store(stalled, Ordering::Relaxed);
                true
            }
            Err(mpsc::error::SendTimeoutError::Closed(_)) => false,
            Err(mpsc::error::SendTimeoutError::Timeout(_)) => {
                eprintln!("clerse-daemon: warn: {agent}: a chat reads its messages too slowly");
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
