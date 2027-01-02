//! The contract between the daemon and any client, newline-delimited JSON over a Unix socket:
//! `docs/spec/PROTOCOL.md`. All times are unix milliseconds, UTC, by the daemon's clock.

mod accounts;
mod bridge;
mod edits;
mod events;
mod figures;
mod helper_note;
mod install;
pub mod keeper;
mod key;
mod messages;
mod paths;
mod records;

pub use accounts::*;
pub use bridge::*;
pub use edits::*;
pub use events::*;
pub use helper_note::{HelperNote, HelperState, in_quotes, read_helper_note, start_helper_note};
pub use install::*;
pub use key::*;
pub use messages::*;
pub use paths::*;
pub use records::*;

#[cfg(test)]
mod tests;
