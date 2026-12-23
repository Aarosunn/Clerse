//! Driving an agent that speaks the Agent Client Protocol (ACP, version 1): `agy acp` (ADR 0035;
//! recordings: `dev/fixtures/agy/`). ACP has no "turn started" and no turn id: a turn lasts from
//! `session/prompt` to its reply; a second prompt while one runs steers it, and the turn then ends
//! with the last reply.
//!
//! How each message is known (agy 1.6.0; `dev/fixtures/agy/` has the recordings):
//! - Recorded: `initialize`, `session/new` and `resume` with modes, models and options, `close`,
//!   `set_config_option`, `prompt` to `end_turn` with and without token counts, the updates for text,
//!   tool calls (an edit with its diff, commands with their output), mode, options, commands, title and
//!   usage; `agy usage --json`.
//! - Not recorded, but named in agy's own changelog or program: `fork` (with
//!   `_meta.jetbrains.air.fork.messageId`, since 1.5.28), `prompt` as steering, `cancel` (which also
//!   stops background work), `request_permission` with `allow_once`, `allow_always` and `reject_once`,
//!   forms for questions, the update for thought, error -32002 for a session that is gone.
//! - Only from the public protocol: the exact fields of all those, the other stop reasons, and the
//!   `plan` update (agy's program has no such message).
//!
//! Proven by the recorded turn: the mode Auto that we set is in force. An edit in the folder and `cat`
//! ran without an ask; a write outside it failed in agy's sandbox, without an ask too.
//!
//! Not proven, because only a real turn can show it:
//! - that a resumed session still knows what was said: it was taken, but the quota was used up;
//! - that `cancel` stops a turn;
//! - that it takes `reject_once`, a `cancelled` outcome and our error reply as a refusal;
//! - which keys the input of an ask has: a command is looked for under a few names, and the whole input
//!   goes along in `Ask::details`;
//! - whether the diff of a change holds the whole file or a part (a new file is whole). Line numbers
//!   count from the start of the text it sends, so for a part they are too low;
//! - whether a command in Auto can reach the daemon's socket;
//! - whether agy's own subagents ask under a session id of theirs: nobody would see that ask;
//! - whether it runs a folder's hooks and starts its servers when nobody marked the folder as trusted, and
//!   whether with `session/new` already (`features/folder/pages.rs::own_shelf` has the files, from its guide);
//! - whether both replies of a steered turn count the same tokens (we take the larger count).

use crate::App;
use crate::features::accounts::Cli;
use clerse_protocol::{Capabilities, PermissionMode, UsageWindow};
use session::Session;
use std::sync::Arc;
use wire::{Access, Open, SessionOptions};

mod asks;
mod chat;
pub(crate) mod command;
mod connection;
mod diff;
mod limits;
#[cfg(test)]
mod process_tests;
mod session;
pub(crate) mod shared;
#[cfg(test)]
mod tests;
mod translate;
mod wire;

pub(crate) use chat::AcpSession;

pub(crate) fn capabilities() -> Capabilities {
    Capabilities {
        modes: vec![PermissionMode::Auto],
        thinking: true,
        questions: true,
        live_output: true,
        // Not built, or not known to work.
        ..Capabilities::default()
    }
}

/// Only once a session of it was opened: what `agy usage` does in a login that is signed out is not
/// known.
pub(crate) async fn usage(app: &App, cli: &Cli) -> Option<Vec<UsageWindow>> {
    limits::ask(&chat::launch(app, cli)).await
}

pub(crate) fn has_opened(app: &App, cli: &Cli) -> bool {
    let known = app.agy.known(&cli.bin, cli.config_dir.as_deref());
    !known.models.is_empty()
}

/// In a session of its own, which gets no message, in our folder.
pub(crate) async fn learn_models(app: &Arc<App>, cli: &Cli) {
    let known = || app.agy.known(&cli.bin, cli.config_dir.as_deref());
    let launch = chat::launch(app, cli);
    let Some(_asking) = app.agy.asks(&launch).filter(|_| known().models.is_empty()) else {
        return;
    };
    let asked = async {
        let connection = app.agy.get(&launch).await?;
        let options = SessionOptions {
            cwd: app.data_dir.clone(),
            model: None,
            effort: None,
            access: Access::Auto,
            mcp_servers: Vec::new(),
        };
        let (opened, _session) = Session::open(&connection, &Open::New, &options).await?;
        app.agy.heard(&launch, &opened.settings);
        Ok(())
    };
    if let Err(e) = asked.await {
        let why = chat::explain(app, cli, &launch, &e);
        eprintln!("clerse-daemon: the models of Antigravity are not known: {why}");
    }
}
