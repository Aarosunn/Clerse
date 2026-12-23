//! What the drivers of JSON-RPC agents share: one process that holds many conversations and speaks
//! JSON messages, one per line, over stdin and stdout (`codex app-server`, `agy acp`). Nothing here
//! knows a method name or approves anything.

pub(super) mod command;
pub(super) mod event;
pub(super) mod inbox;
pub(super) mod link;
pub(super) mod message;
pub(super) mod processes;

use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct AskNumber(u64);

impl AskNumber {
    pub(in crate::drivers) fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}
