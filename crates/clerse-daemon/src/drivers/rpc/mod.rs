//! What the drivers of JSON-RPC agents share: one process that holds many conversations and speaks
//! JSON messages, one per line, over stdin and stdout (`codex app-server`, `agy acp`). Nothing here
//! knows a method name or approves anything.

pub mod command;
pub mod event;
pub mod inbox;
pub mod link;
pub mod message;

use std::sync::atomic::{AtomicU64, Ordering};

/// An agent's ids start again in every process, so an old card could otherwise answer another
/// chat's ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AskNumber(u64);

impl AskNumber {
    pub(in crate::drivers) fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}
