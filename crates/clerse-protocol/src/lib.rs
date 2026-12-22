//! The Clerse client API — the one contract between the daemon and any UI client.
//!
//! Transport: a Unix socket carrying newline-delimited JSON (one message per line).
//!
//! - Client → daemon: [`Request`] `{"id": 1, "method": "project.list", "params": {}}`
//! - Daemon → client: [`Response`] `{"id": 1, "result": ...}` or `{"id": 1, "error": {...}}`,
//!   or an [`Event`] `{"event": "assistant_delta", ...}` (events never carry `id`).
//!
//! A future client (C++/Quickshell, web) speaks exactly this; see `docs/spec/PROTOCOL.md`.
//!
//! Modules (all re-exported flat, so paths stay `clerse_protocol::X`):
//! `records` = data types + `preorder`, `accounts` = accounts, models, limits, `messages` = requests/responses/envelope,
//! `events` = server-pushed events, `paths` = socket and data dirs, `edits` = which edits of a
//! reply one diff shows.

mod accounts;
mod edits;
mod events;
mod messages;
mod paths;
mod records;

pub use accounts::*;
pub use edits::*;
pub use events::*;
pub use messages::*;
pub use paths::*;
pub use records::*;

#[cfg(test)]
mod tests;
