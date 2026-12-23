//! Driving `codex app-server`: one process per account holds many threads (Codex's word for a saved
//! conversation) and speaks JSON messages, one per line, over stdin and stdout (ADR 0029).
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

/// From its running process, else from one that ends with the answer.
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

/// As long as its process runs.
async fn keep_limits(app: Arc<App>, cli: Cli, mut said: watch::Receiver<Vec<LimitWindow>>) {
    while said.changed().await.is_ok() {
        let windows = said.borrow_and_update().clone();
        let windows = windows.into_iter().map(translate::usage_window).collect();
        usage::record(&app, &cli, windows);
    }
}

/// Its running process is asked, else one that ends with the answer. No thread is opened.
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

pub(crate) fn capabilities() -> Capabilities {
    Capabilities {
        modes: vec![PermissionMode::Auto, PermissionMode::Bypass],
        thinking: true,
        plan: true, // if the model has a plan tool; the two that were tried have none
        questions: true,
        images: true,
        cost: false,
        context_categories: false,
        asides: true,
        live_output: true,
        agents: true,
        shells: true,
    }
}
