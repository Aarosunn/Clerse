//! Driving `codex app-server`: one process per account holds many threads (Codex's word for a saved
//! conversation) and speaks JSON messages, one per line, over stdin and stdout (ADR 0029).
//! What no recording proves: docs/spec/DRIVERS.md §9.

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

async fn keep_limits(app: Arc<App>, cli: Cli, mut said: watch::Receiver<Vec<LimitWindow>>) {
    while said.changed().await.is_ok() {
        let windows = said.borrow_and_update().clone();
        let windows = windows.into_iter().map(translate::usage_window).collect();
        usage::record(&app, &cli, windows);
    }
}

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

const COMPACT: &str = "/compact";

pub(crate) fn is_compact(prompt: &str) -> bool {
    prompt.trim() == COMPACT
}

pub(crate) fn no_command(prompt: &str, attached: bool) -> Option<String> {
    let with = match prompt.split_whitespace().next() {
        Some(COMPACT) if !is_compact(prompt) => "words behind it",
        Some(COMPACT) if attached => "attachments",
        _ => return None,
    };
    Some(format!("Codex takes {COMPACT} only without {with}"))
}

pub(crate) fn capabilities() -> Capabilities {
    Capabilities {
        modes: vec![PermissionMode::Auto, PermissionMode::Bypass],
        plan: true,
        images: true,
        asides: true,
        agents: true,
        shells: true,
    }
}
