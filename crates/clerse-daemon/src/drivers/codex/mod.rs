//! Driving `codex app-server`: one process per account holds many threads (Codex's word for a
//! saved conversation) and speaks JSON messages, one per line, over stdin and stdout.
//!
//! `command` builds the process (environment, version) · `wire` is the message types ·
//! `connection` owns the process and routes messages by thread · `translate` turns one thread's
//! messages into neutral events (`docs/spec/DRIVERS.md` §3), with `diff` for its patches ·
//! `session` joins the two for one chat.
//!
//! Rules that must hold:
//! - Every ask has a number of our own, unique in the daemon, tied to its thread and process.
//! - An ask is answered once or refused, never lost: also when its chat closes, its turn ends, the
//!   queue to Codex is full, or it cannot be read.
//! - What the user is shown is what is approved. Where we cannot show it, "Allow" is not offered
//!   (`Ask::can_allow`) and not sent (`Session::answer`), whoever asks for it.
//! - Stop ends every command the turn started, approved ones too, and nothing else (older commands
//!   of the thread go only if Codex cannot end single ones).
//! - That cleanup is the connection's, and does not depend on anybody reading events. What it could
//!   not end is told to the chat (`Event::StillRunning`).
//!
//! Not proven, because only a real Codex can show it:
//! - that it takes our error reply as a refusal;
//! - that an approved command survives an interrupt and is then in `backgroundTerminals/list` (the
//!   recorded one had no ask), and what `terminate` answers for one that has ended;
//! - how a Codex without `terminate` refuses it (we take -32601, and -32600 "unknown variant");
//! - what `command` holds in a `writeStdin` ask (we show it, and it can only be denied), and what
//!   `_meta` holds in an MCP ask (we show it as it is);
//! - that a subagent's asks name its own thread, that stopping a turn stops its subagents, and that
//!   an old subagent is announced as `interacted` after a restart;
//! - that commands end with the process, and that a resumed thread takes a new access (check
//!   `Opened::access`) and sends refused asks again;
//! - that MCP tools cannot act in an `Access::Aside` thread;
//! - that a `turn/start` without a reply in time does not run later: do not blindly send it again;
//! - `thread/start` marks the folder as trusted in the user's Codex config (known, not prevented).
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
