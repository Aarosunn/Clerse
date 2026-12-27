use crate::App;
use crate::errors::internal;
use clerse_protocol::RpcError;

pub(crate) const HOW_TO_DRAW: &str = include_str!("figures.md");

pub(crate) const SETTING: &str = "figures";

pub(crate) fn wanted(app: &App) -> Result<bool, RpcError> {
    let set: Option<bool> = app.store.global(SETTING).map_err(internal)?;
    Ok(set.unwrap_or(true))
}
