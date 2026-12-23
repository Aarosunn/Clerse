use crate::errors::bad_request;
use crate::features::accounts;
use crate::{App, drivers};
use clerse_protocol::{Driver, PermissionMode, RpcError, TurnOptions};

const MAX_PROMPT_CHARS: usize = 1_000_000;

pub(crate) fn check_prompt(prompt: &str) -> Result<(), RpcError> {
    if prompt.trim().is_empty() {
        return Err(bad_request("prompt is empty or whitespace-only"));
    }
    if prompt.chars().count() > MAX_PROMPT_CHARS {
        return Err(bad_request(format!(
            "prompt exceeds {MAX_PROMPT_CHARS} characters; reference large files with @path instead"
        )));
    }
    Ok(())
}

/// `m` comes from the socket and becomes an argument: `claude` must not read it as a flag.
pub fn check_model(m: &str) -> Result<(), RpcError> {
    if m.is_empty() || m.chars().count() > 100 {
        return Err(bad_request("model must be 1-100 characters"));
    }
    if m.starts_with('-') || m.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(bad_request(
            "model must not start with '-' or contain whitespace or control characters",
        ));
    }
    Ok(())
}

pub(super) fn check_effort(effort: &str) -> Result<(), RpcError> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if effort.is_empty()
        || effort.len() > 32
        || effort.starts_with('-')
        || !effort.chars().all(word)
    {
        return Err(bad_request(format!("not an effort level: {effort:?}")));
    }
    Ok(())
}

pub(super) fn check_mode(driver: Driver, mode: PermissionMode) -> Result<(), RpcError> {
    if drivers::capabilities(driver).modes.contains(&mode) {
        return Ok(());
    }
    Err(bad_request(format!(
        "this account's CLI has no {mode:?} mode: pick another mode for the chat"
    )))
}

pub(crate) fn check_options(app: &App, o: &TurnOptions) -> Result<(), RpcError> {
    if let Some(m) = &o.model {
        check_model(m)?;
    }
    if let Some(e) = &o.effort {
        check_effort(e)?;
    }
    if let Some(a) = o.account_id {
        accounts::cli(app, a)?;
    }
    Ok(())
}
