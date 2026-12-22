//! Driving `codex app-server`: one process per account holds many threads (Codex's word for a
//! saved conversation) and speaks JSON messages, one per line, over stdin and stdout.
//!
//! `command` builds the process (environment, version) · `wire` is the message types ·
//! `connection` owns the process and routes messages by thread · `translate` turns one thread's
//! messages into neutral events (`docs/spec/DRIVERS.md` §3), with `diff` for its patches ·
//! `session` joins the two for one chat.
//!
//! Wire format checked against 0.179.0-alpha.5.1: recordings and pinned schema in
//! `dev/fixtures/codex/` (its README says what each shows). Not in a recording, only in the
//! schema: file, permission, MCP and `requestUserInput` asks, thinking, live command output,
//! the plan list, `terminate`, and the diff text of an added or deleted file.

pub mod command;
pub mod connection;
mod diff;
pub mod session;
#[cfg(test)]
mod tests;
pub mod translate;
pub mod wire;
