//! DRIVERS: how the daemon talks to a coding agent. The app uses the `claude` CLI; `codex` is not
//! connected to it yet.

pub mod claude;
pub mod codex;
pub(crate) mod event;
pub(crate) mod process;
mod rpc;
