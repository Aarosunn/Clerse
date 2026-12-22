//! Driving an agent that speaks the Agent Client Protocol (ACP, version 1). The first and only one
//! is Antigravity: `agy acp`. One process per account holds many sessions (ACP's word for a
//! conversation) and speaks JSON messages, one per line, over stdin and stdout.
//!
//! `command` builds the process · `wire` is the message types · `connection` routes messages by
//! session · `translate` turns one session's messages into neutral events, with `diff` for its
//! edits · `session` joins the two for one chat · `shared` has the one process per login · `asks`
//! makes the cards · `chat` is the driver's `Session`, which the turns use (ADR 0035). `drivers/rpc`
//! holds what Codex needs too.
//!
//! Rules that must hold:
//! - Every ask has a number of our own, unique in the daemon, tied to its session and process.
//! - An ask is answered once or refused, never lost: also when its chat closes, its turn ends or is
//!   stopped, the queue to the agent is full, or it cannot be read.
//! - What the user is shown is what is approved, and only once: "always" options are never
//!   chosen. Where we cannot show it, or there is not exactly one "allow once", "Allow" is not
//!   offered (`Ask::can_allow`) and not sent (`Session::answer`), nor after the tool call changed.
//! - The mode is set on every session and read back; a session in a wider mode than asked is not
//!   opened. There is no Bypass: no flag and no mode for it exists here.
//! - A turn that nobody follows is stopped: its chat closed, or does not read.
//! - Stop is the connection's, and does not depend on anybody reading events.
//! - We announce neither a file system nor a terminal, so the agent uses its own.
//!
//! What ACP leaves to us: it has no "turn started" and no turn id. A turn lasts from
//! `session/prompt` to its reply. A second prompt while one runs steers it, and the turn then ends
//! with the last reply.
//!
//! How each message is known (agy 1.6.0; `dev/fixtures/agy/` has the recording):
//! - Recorded: `initialize`, `session/new` with its modes, models and options,
//!   `available_commands_update`, `usage_update`.
//! - Not recorded, but named in agy's own changelog or program: `session/resume`, `fork` (with
//!   `_meta.jetbrains.air.fork.messageId`, since 1.5.28), `close`, `prompt` (also as steering),
//!   `cancel` (which also stops background work), `set_config_option`, `request_permission` with
//!   `allow_once`, `allow_always` and `reject_once`, forms for questions, the updates for text,
//!   thought, tool calls, mode and options, error -32002 for a session that is gone.
//! - Only from the public protocol: the exact fields of all those, the stop reasons, the token
//!   counts of a reply, and the `plan` update (agy's program has no such message).
//!
//! Not proven, because only a real turn can show it:
//! - that a mode agy reports after we set it is the one it works in;
//! - that it takes `reject_once`, a `cancelled` outcome and our error reply as a refusal;
//! - which keys its `rawInput` has: a command is looked for under a few names, and the whole input
//!   goes along in `Ask::details`;
//! - whether a diff holds the whole file or a part. Line numbers count from the start of the text
//!   it sends, so for a part they are too low;
//! - what runs in Auto without an ask, and whether such a command can reach the daemon's socket;
//! - whether agy's own subagents ask under a session id of theirs: nobody would see that ask;
//! - which files of a folder it takes hooks and servers from, and whether those start with
//!   `session/new` (`features/folder/pages.rs::own_shelf` has what we look for);
//! - whether both replies of a steered turn count the same tokens (we take the larger count).

use crate::App;
use crate::features::accounts::Cli;
use clerse_protocol::{Capabilities, PermissionMode};
use session::Session;
use std::sync::Arc;
use wire::{Access, Open, SessionOptions};

mod asks;
mod chat;
pub(crate) mod command;
mod connection;
mod diff;
#[cfg(test)]
mod process_tests;
mod session;
pub(crate) mod shared;
#[cfg(test)]
mod tests;
mod translate;
mod wire;

pub(crate) use chat::AcpSession;

/// What Clerse gets out of Antigravity.
pub(crate) fn capabilities() -> Capabilities {
    Capabilities {
        modes: vec![PermissionMode::Auto], // its Bypass is a flag that our hard rules ban
        thinking: true,
        questions: true,
        live_output: true,
        // Not built, or not known to work: no plan list, images, agents, shells and side questions.
        ..Capabilities::default()
    }
}

/// Asks agy for the models of `cli`'s login, unless they are known: in a session of its own, which
/// gets no message, in our folder. A process that runs only for that ends with the answer.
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
            access: Access::Auto, // to hear whether the login has it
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
