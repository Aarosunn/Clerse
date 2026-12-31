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

pub(crate) const COMMAND_FOLDER: [&str; 3] = ["cwd", "Cwd", "working_directory"];

pub(crate) fn capabilities() -> Capabilities {
    Capabilities {
        modes: vec![PermissionMode::Auto],
        agents: true,
        ..Capabilities::default()
    }
}

pub(crate) fn no_command(prompt: &str) -> Option<String> {
    let first = prompt.split_whitespace().next()?;
    (first == "/compact").then(|| format!("{first} is not available with Antigravity"))
}

pub(crate) async fn usage(app: &App, cli: &Cli) -> Option<Vec<UsageWindow>> {
    limits::ask(&chat::launch(app, cli)).await
}

pub(crate) fn has_opened(app: &App, cli: &Cli) -> bool {
    let known = app.agy.known(&cli.bin, cli.config_dir.as_deref());
    !known.models.is_empty()
}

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
            also_in: Vec::new(),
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
        let why = match wire::is_signed_out(&e) {
            true => chat::signed_out(app, cli),
            false => e.for_log(shared::NAME),
        };
        eprintln!("clerse-daemon: the models of Antigravity are not known: {why}");
    }
}
