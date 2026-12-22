//! Accounts (`account.*`, ADR 0025): one login of one CLI. Clerse stores where a login lives and
//! hands that folder to the CLI; it never opens it and never handles a sign-in.

use crate::App;
use crate::data::store::AccountRow;
use crate::drivers::claude::{self, bad_request, internal, not_found, setting_str};
use clerse_protocol::{Account, AccountId, Driver, ErrorCode, Event, RpcError};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_NAME: usize = 40;
const MAX_PATH: usize = 4096;

/// How to start an account's CLI: part of what makes a parked process fit a turn.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Cli {
    pub account: AccountId,
    pub bin: PathBuf,
    /// Its own settings folder; `None` = the CLI's default (or what the daemon inherited).
    pub config_dir: Option<PathBuf>,
}

/// How to start account `id`: its own `bin`, else the `global/claude_bin` setting, else the one
/// the daemon was started with.
pub(crate) fn cli(app: &App, id: AccountId) -> Result<Cli, RpcError> {
    let a = row(app, id)?;
    match a.driver {
        Driver::Claude => {}
        Driver::Unknown => {
            return Err(bad_request(format!(
                "account {} needs a newer Clerse",
                a.name
            )));
        }
    }
    Ok(Cli {
        account: id,
        bin: (a.bin.or_else(|| setting_str(app, "claude_bin")))
            .map_or_else(|| app.claude_bin.clone(), PathBuf::from),
        config_dir: a.config_dir.map(PathBuf::from),
    })
}

fn row(app: &App, id: AccountId) -> Result<AccountRow, RpcError> {
    (app.store.account(id).map_err(internal)?).ok_or_else(|| not_found(format!("no account {id}")))
}

fn full(a: AccountRow) -> Account {
    let (capabilities, models) = match a.driver {
        Driver::Claude => (claude::capabilities(), claude::models()),
        Driver::Unknown => Default::default(),
    };
    Account {
        id: a.id,
        driver: a.driver,
        name: a.name,
        bin: a.bin,
        config_dir: a.config_dir,
        capabilities,
        models,
    }
}

/// `account.list`.
pub(crate) fn list(app: &App) -> Result<Vec<Account>, RpcError> {
    let rows = app.store.accounts().map_err(internal)?;
    Ok(rows.into_iter().map(full).collect())
}

/// Checks what the user entered and puts it in stored form ("" = none).
fn check(app: &App, mut a: AccountRow) -> Result<AccountRow, RpcError> {
    if a.driver == Driver::Unknown {
        return Err(bad_request("unknown driver"));
    }
    a.name = a.name.trim().to_owned();
    let chars = a.name.chars().count();
    if chars == 0 || chars > MAX_NAME || a.name.chars().any(char::is_control) {
        return Err(bad_request(format!(
            "an account's name needs 1 to {MAX_NAME} characters"
        )));
    }
    let tidy = |v: Option<String>| v.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    (a.bin, a.config_dir) = (tidy(a.bin), tidy(a.config_dir));
    for p in [&a.bin, &a.config_dir].into_iter().flatten() {
        if p.len() > MAX_PATH || p.starts_with('-') || p.chars().any(char::is_control) {
            return Err(bad_request(format!("not a path: {p:?}")));
        }
    }
    // A bare name is looked up on PATH; `./x` would be looked up in each workspace's folder.
    if let Some(bin) = &a.bin
        && !Path::new(bin).is_absolute()
        && Path::new(bin).components().count() != 1
    {
        return Err(bad_request(
            "bin must be an absolute path or a name on PATH",
        ));
    }
    if let Some(dir) = &a.config_dir {
        if !Path::new(dir).is_absolute() {
            return Err(bad_request("config_dir must be an absolute path"));
        }
        // Two accounts on one folder would be one login counted twice.
        let taken = (app.store.accounts().map_err(internal)?.into_iter())
            .find(|o| o.id != a.id && o.driver == a.driver && o.config_dir == a.config_dir);
        if let Some(o) = taken {
            return Err(RpcError::new(
                ErrorCode::AlreadyExists,
                format!("account {} already uses {dir}", o.name),
            ));
        }
    }
    Ok(a)
}

fn changed(app: &App) -> Result<(), RpcError> {
    app.emit_to_all(Event::AccountsUpdated {
        accounts: list(app)?,
    });
    Ok(())
}

/// `account.add`.
pub(crate) fn add(
    app: &Arc<App>,
    driver: Driver,
    name: String,
    bin: Option<String>,
    config_dir: Option<String>,
) -> Result<Account, RpcError> {
    let _order = app.account_changes();
    let mut a = check(
        app,
        AccountRow {
            id: 0,
            driver,
            name,
            bin,
            config_dir,
        },
    )?;
    a.id = app.store.add_account(&a).map_err(internal)?;
    changed(app)?;
    Ok(full(a))
}

/// `account.update`: `None` leaves a field as it is, `""` clears it.
pub(crate) fn update(
    app: &Arc<App>,
    id: AccountId,
    name: Option<String>,
    bin: Option<String>,
    config_dir: Option<String>,
) -> Result<Account, RpcError> {
    let _order = app.account_changes();
    let before = row(app, id)?;
    let after = check(
        app,
        AccountRow {
            id,
            driver: before.driver,
            name: name.unwrap_or_else(|| before.name.clone()),
            bin: bin.or_else(|| before.bin.clone()),
            config_dir: config_dir.or_else(|| before.config_dir.clone()),
        },
    )?;
    if after != before {
        app.store.save_account(&after).map_err(internal)?;
        changed(app)?;
    }
    Ok(full(after))
}
