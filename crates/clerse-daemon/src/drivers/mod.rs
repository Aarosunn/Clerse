//! DRIVERS: how the daemon talks to a coding agent. The app uses the `claude` CLI; `codex` and ACP (`agy`) are not
//! connected to it yet. `rpc` is what those two share.

pub mod acp;
pub mod claude;
pub mod codex;
mod rpc;
