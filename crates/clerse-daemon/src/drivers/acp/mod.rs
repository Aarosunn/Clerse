//! Driving an agent that speaks the Agent Client Protocol (ACP, version 1): `agy acp` (ADR 0035;
//! recordings: `dev/fixtures/agy/`). ACP has no "turn started" and no turn id: a turn lasts from
//! `session/prompt` to its reply; a second prompt while one runs steers it, and the turn then ends
//! with the last reply.
//! What no recording proves: docs/spec/DRIVERS.md §9.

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

/// Why `prompt` is not sent: agy would take it for plain text.
pub(crate) fn no_command(prompt: &str) -> Option<String> {
    let first = prompt.split_whitespace().next()?;
    (first == "/compact").then(|| format!("{first} is not available with Antigravity"))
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
