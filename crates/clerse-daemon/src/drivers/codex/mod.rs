//! Driving `codex app-server`: one process per account holds many threads (Codex's word for a
//! saved conversation) and speaks JSON messages, one per line, over stdin and stdout.
//!
//! `command` builds the process (environment, version) · `wire` is the message types ·
//! `connection` owns the process and routes messages by thread · `translate` turns one thread's
//! messages into neutral events (`docs/spec/DRIVERS.md` §3), with `diff` for its patches ·
//! `session` joins the two for one chat · `shared` gives the chats of one login the same process ·
//! `chat` is what the daemon's turns use, with `asks` for what the user is asked, `images` for what
//! goes to Codex as a file and `left` for the commands that run on after a turn.
//!
//! Rules that must hold:
//! - Every ask has a number of our own, unique in the daemon, tied to its thread and process.
//! - An ask is answered once or refused, never lost: also when its chat closes, its turn ends, the
//!   queue to Codex is full, or it cannot be read.
//! - What the user is shown is what is approved. Where we cannot show it, "Allow" is not offered
//!   (`Ask::can_allow`, `asks::present`) and not sent (`Session::answer`), whoever asks for it. If
//!   it is no longer the same when the answer is written, the answer is no (`Connection::answer`).
//! - Codex hears `accept` for one ask at a time, never an "always" or an answer for the session:
//!   the user's rules are kept, and can be taken back, on our side (ADR 0029).
//! - A question gets the option the user picked. One that would approve something, or asks for a
//!   secret, can only be declined (`asks::no_answer`). The words of a no follow it as a message.
//! - An ask in the name of our own server is about one of the reply's calls of the agent tools. Its
//!   card is that call's, with its id, so that the call waits for the answer (`asks::about_ours`). If
//!   Codex does not say which call, it can only be denied.
//! - A yes is said once. If Codex cannot take it, it is told no. After a Stop it is told nothing.
//! - The access of a chat is what we asked for, checked in Codex's own words before anything is
//!   sent, or there is no chat (`Error::OtherRights`). A new thread is opened read-only and gets its
//!   access after that (`Open::request` says why). Which access that is, only `chat::access` says.
//! - It stays that access: Codex names a thread's rights again when its settings change, and if they
//!   are others, or cannot be read, the turn is stopped and the thread given up
//!   (`session::Session::next`, `CodexSession::other_rights`). A subagent may also have less.
//! - A turn that nobody follows is stopped: its chat closed, or it is a subagent's and its parent's
//!   turn is over.
//! - Stop ends every command the turn started, approved ones too, and nothing else (older commands
//!   of the thread go only if Codex cannot end single ones).
//! - That cleanup is the connection's, and does not depend on anybody reading events. What it could
//!   not end is told to the chat (`Event::StillRunning`), and is a shell of it from then on.
//! - What a turn leaves running when it ends by itself is told as a background shell. It keeps the
//!   rights it was started with, also when the chat's mode changes: its thread stays open for it, and
//!   the next message goes to another one. It is ended with its chat's thread, never left alone:
//!   Codex does not end it for a `thread/unsubscribe`, only when its own process ends.
//! - A shell is over when Codex says how it ended, or lists it no more. A Stop that Codex could not
//!   carry out is told to the user (`BackgroundLine::NotEnded`), and ends nothing else.
//! - When nobody goes on in a chat's session (it was an agent's, or its turn failed), each command it
//!   left running is ended by itself (`CodexSession::end_left`). One that could not be ended stays a
//!   shell that runs, with its thread: nothing is said to be over that may go on.
//! - A Stop ends one chat's turn. The process is killed only if it did not answer the Stop
//!   (`chat::CodexSession::kill`), and then its other chats say why they ended.
//! - A chat goes on in its open thread, or in a fork cut at the turn it goes on from; never by
//!   `thread/resume`. If Codex refuses the fork, a new thread gets the history as text, once.
//!
//! Not proven, because only a real Codex can show it:
//! - that it takes our error reply as a refusal;
//! - that an approved command survives an interrupt and is then in `backgroundTerminals/list` (the
//!   recorded one had no ask), and what `terminate` answers for one that has ended;
//! - how a Codex without `terminate` refuses it (we take -32601, and -32600 "unknown variant");
//! - what `command` holds in a `writeStdin` ask (we show it, and it can only be denied);
//! - what `_meta` holds in an MCP ask (we show it as it is, but for the names in
//!   `asks::OF_THE_CALL` when the call is ours), whether Codex asks about our tools in that way or by
//!   a question, and that the call has begun before (`item/started`);
//! - that a subagent's asks name its own thread, and that an old subagent is announced as
//!   `interacted` after a restart;
//! - that a subagent's turn can be interrupted like any other;
//! - that a resumed thread sends refused asks again;
//! - that the folder stays unmarked after the first message of a widened thread, and that edits work
//!   in it without an ask (nothing was sent when that was tried);
//! - that `enabled: false` for a server, and `apps` and `plugins` off, leave a side question's thread
//!   without MCP tools (`Connection::servers_on` looks, and refuses the thread if not), and what
//!   `mcpServerStatus/list` says of a server that is off. The schema has the word `disabled`, and
//!   also null; that counts as on, so with it every side question would be refused;
//! - how Codex refuses a fork of a thread it does not have (we take any refusal);
//! - that a question by request (`requestUserInput`) comes outside plan mode at all, other than to
//!   approve an MCP tool, and that its id then starts with `asks::APPROVAL_ID` (read in the binary);
//! - that every change of a thread's rights is told (`thread/settings/updated`), and a subagent's too;
//! - that a `turn/start` without a reply in time does not run later: do not blindly send it again.
//!
//! Wire format checked against 0.179.0-alpha.5.1: recordings and pinned schema in
//! `dev/fixtures/codex/` (its README says what each shows). Not in a recording, only in the
//! schema: file, permission, MCP and `requestUserInput` asks, thinking, the plan list, and the diff text of an added or deleted file. Seen from the real one
//! on 2026-12-22 but not kept as a recording: file asks, a message after a `decline`, and a
//! compaction we asked for, which is a turn with an id of its own and no items, and can be forked
//! after; one that Codex makes by itself is an item of the running turn (`contextCompaction`).

use crate::App;
use crate::features::accounts::Cli;
use crate::features::usage;
use clerse_protocol::{Capabilities, PermissionMode, UsageWindow};
use std::sync::Arc;
use tokio::sync::watch;
use translate::LimitWindow;

pub(super) mod asks;
mod chat;
pub(crate) mod command;
mod connection;
mod diff;
mod images;
mod left;
#[cfg(test)]
mod process_tests;
mod session;
pub(crate) mod shared;
#[cfg(test)]
mod tests;
mod translate;
mod wire;

pub(crate) use chat::CodexSession;
pub(crate) use images::remove_old_files;

/// The account's usage windows as they are now: from its running process, else from one that ends
/// with the answer.
pub(crate) async fn usage(app: &Arc<App>, cli: &Cli) -> Option<Vec<UsageWindow>> {
    let mut launch = command::Launch::new(&cli.bin, &app.data_dir);
    launch.home = cli.config_dir.clone();
    let asked = async {
        let connection = app.codex.get(&launch, Default::default()).await?;
        connection.read_limits().await
    };
    let windows = (asked.await)
        .inspect_err(|e| eprintln!("clerse-daemon: {}", app.codex.explain(&cli.bin, e)))
        .ok()?;
    Some(windows.into_iter().map(translate::usage_window).collect())
}

/// Keeps what Codex says of the account's limits during turns, by itself, as long as its process runs.
async fn keep_limits(app: Arc<App>, cli: Cli, mut said: watch::Receiver<Vec<LimitWindow>>) {
    while said.changed().await.is_ok() {
        let windows = said.borrow_and_update().clone();
        let windows = windows.into_iter().map(translate::usage_window).collect();
        usage::record(&app, &cli, windows);
    }
}

/// Asks Codex for the models of `cli`'s login, unless they are known: its running process, else one
/// that ends with the answer. No thread is opened.
pub(crate) async fn learn_models(app: &Arc<App>, cli: &Cli) {
    if !(app.codex.models(&cli.bin, cli.config_dir.as_deref())).is_empty() {
        return;
    }
    let mut launch = command::Launch::new(&cli.bin, &app.data_dir);
    launch.home = cli.config_dir.clone();
    match app.codex.get(&launch, Default::default()).await {
        Ok(connection) => app.codex.learn_models(&launch, &connection).await,
        Err(e) => eprintln!("clerse-daemon: {}", app.codex.explain(&cli.bin, &e)),
    }
}

/// What Clerse gets out of Codex.
pub(crate) fn capabilities() -> Capabilities {
    Capabilities {
        modes: vec![PermissionMode::Auto, PermissionMode::Bypass],
        thinking: true,
        plan: true, // if the model has a plan tool; the two that were tried have none
        questions: true,
        images: true,
        cost: false,               // tokens only
        context_categories: false, // how full, not what fills it
        asides: true,
        live_output: true,
        agents: true,
        shells: true,
    }
}
