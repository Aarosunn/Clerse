//! Accounts (`account.*`, ADR 0025): one login of one CLI. Clerse stores where a login lives and
//! hands that folder to the CLI; it never opens it and never handles a sign-in.

use crate::App;
use crate::data::store::AccountRow;
use crate::drivers::{self, acp, claude, codex};
use crate::errors::{bad_request, internal, not_found};
use crate::execution::start;
use crate::features::models;
use clerse_protocol::{Account, AccountId, Driver, ErrorCode, Event, Model, RpcError};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

const MAX_NAME: usize = 40;
const MAX_PATH: usize = 4096;

/// How to start an account's CLI: part of what makes a parked process fit a turn.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Cli {
    pub account: AccountId,
    pub driver: Driver,
    pub bin: PathBuf,
    /// Its own settings folder; `None` = the CLI's default, whatever the daemon inherited.
    pub config_dir: Option<PathBuf>,
}

/// How to start account `id`: its own `bin`, else the `global/claude_bin` setting, else the one
/// the daemon was started with, else the installed one ([`claude::claude_bin`]).
pub(crate) fn cli(app: &App, id: AccountId) -> Result<Cli, RpcError> {
    let a = row(app, id)?;
    let bin = match a.driver {
        Driver::Claude => match a.bin {
            Some(bin) => bin.into(),
            None => claude::claude_bin(app)?,
        },
        Driver::Codex => codex_bin(app, &a),
        Driver::Antigravity => agy_bin(app, &a).ok_or_else(|| {
            bad_request(format!(
                "Antigravity is not installed: there is no `agy` for the account {}. Install it and \
                 start the daemon again, or name it in the account",
                a.name
            ))
        })?,
        Driver::Unknown => {
            return Err(bad_request(format!(
                "account {} needs a newer Clerse",
                a.name
            )));
        }
    };
    Ok(Cli {
        account: id,
        driver: a.driver,
        bin,
        config_dir: a.config_dir.map(PathBuf::from),
    })
}

fn row(app: &App, id: AccountId) -> Result<AccountRow, RpcError> {
    (app.store.account(id).map_err(internal)?).ok_or_else(|| not_found(format!("no account {id}")))
}

/// The error of a turn that `cli` ended for want of a login: what to do first, then what it said.
/// Codex's driver says it itself (`drivers/codex/chat.rs`).
pub(crate) fn not_signed_in(app: &App, cli: &Cli, said: String) -> String {
    match (cli.driver, row(app, cli.account)) {
        (Driver::Claude, Ok(a)) => {
            let line = sign_in_line(app, cli);
            format!("{} is not signed in. In a terminal: {line}\n{said}", a.name)
        }
        _ => said,
    }
}

/// The command that signs in the login of `cli`, and no other: for the user to run, Clerse never does.
pub(crate) fn sign_in_line(app: &App, cli: &Cli) -> String {
    let own = row(app, cli.account).ok().and_then(|a| a.bin);
    sign_in(cli.driver, cli.config_dir.as_deref(), own.as_deref())
}

fn sign_in(driver: Driver, folder: Option<&Path>, own_bin: Option<&str>) -> String {
    let quoted = |s: &str| format!("'{}'", s.replace('\'', r"'\''"));
    let (var, bin, login) = match driver {
        // It asks for a login when it starts, and takes its folder as an argument.
        Driver::Antigravity => {
            let bin = own_bin.map_or_else(|| "agy".to_owned(), quoted);
            let folder = folder.map(|f| format!(" --gemini-dir={}", quoted(&f.to_string_lossy())));
            return bin + &folder.unwrap_or_default();
        }
        Driver::Codex => (codex::command::HOME_ENV, "codex", "login"),
        Driver::Claude | Driver::Unknown => (claude::CONFIG_DIR_ENV, "claude", "auth login"),
    };
    let folder = match folder {
        Some(f) => format!("{var}={}", quoted(&f.to_string_lossy())),
        // The terminal may have another login's.
        None => format!("env -u {var}"),
    };
    let bin = own_bin.map_or_else(|| bin.to_owned(), quoted);
    format!("{folder} {bin} {login}")
}

/// The model of a turn that names none; `None`: the CLI picks. The `global/model` setting holds a
/// Claude model, so no other CLI gets it.
pub(crate) fn default_model(app: &App, id: AccountId) -> Result<Option<String>, RpcError> {
    Ok(match row(app, id)?.driver {
        Driver::Claude => start::setting_str(app, "model")?,
        Driver::Codex | Driver::Antigravity | Driver::Unknown => None,
    })
}

/// The Antigravity of account `a`: its own, else the one found when the daemon started.
fn agy_bin(app: &App, a: &AccountRow) -> Option<PathBuf> {
    (a.bin.as_ref().map(PathBuf::from)).or_else(|| app.agy_bin.clone())
}

/// The Codex of account `a`: its own, else the one found when the daemon started, else (there was
/// none, or it was moved since) the installed one.
fn codex_bin(app: &App, a: &AccountRow) -> PathBuf {
    let found = || app.codex_bin.clone().filter(|bin| bin.is_file());
    (a.bin.as_ref().map(PathBuf::from))
        .or_else(found)
        .unwrap_or_else(codex::command::installed)
}

/// `said`, or if its CLI has not said its models since the daemon started, what it said last.
fn or_kept(app: &App, id: AccountId, said: Vec<Model>) -> Vec<Model> {
    match said.is_empty() {
        true => models::kept(app, id),
        false => said,
    }
}

fn full(app: &App, a: AccountRow) -> Account {
    let (mut auto_asks, mut older_models) = (false, vec![]);
    let (cli_version, models) = match a.driver {
        Driver::Codex => {
            let bin = codex_bin(app, &a);
            let version = app.codex.version(&bin).map(|v| v.shown());
            let folder = a.config_dir.as_deref().map(Path::new);
            (version, or_kept(app, a.id, app.codex.models(&bin, folder)))
        }
        Driver::Antigravity => {
            let folder = a.config_dir.as_deref().map(Path::new);
            let bin = agy_bin(app, &a).unwrap_or_default();
            let known = app.agy.known(&bin, folder);
            auto_asks = known.auto_asks;
            (known.version(), or_kept(app, a.id, known.models))
        }
        Driver::Claude => {
            let list = models::of(app, a.id);
            older_models = list.older;
            (None, list.offered)
        }
        Driver::Unknown => (None, vec![]),
    };
    Account {
        id: a.id,
        driver: a.driver,
        name: a.name,
        bin: a.bin,
        config_dir: a.config_dir,
        cli_version,
        capabilities: drivers::capabilities(a.driver),
        auto_asks,
        models,
        older_models,
    }
}

/// `account.list`.
pub(crate) fn list(app: &App) -> Result<Vec<Account>, RpcError> {
    let rows = app.store.accounts().map_err(internal)?;
    Ok(rows.into_iter().map(|a| full(app, a)).collect())
}

/// `account.models`: asks an Antigravity or a Codex that has not said its models since the daemon
/// started, and a Claude whose models are due.
pub(crate) fn ask_models(app: &Arc<App>, id: AccountId) -> Result<(), RpcError> {
    let driver = row(app, id)?.driver;
    if driver == Driver::Unknown {
        return Ok(());
    }
    app.not_stopping()?;
    let cli = cli(app, id)?;
    let app_c = app.clone();
    match driver {
        Driver::Claude => models::ask(app, &cli),
        Driver::Codex => app.spawn(async move { codex::learn_models(&app_c, &cli).await }),
        _ => app.spawn(async move { acp::learn_models(&app_c, &cli).await }),
    }
    Ok(())
}

/// One spelling per folder: no `//`, `/./` or slash at the end. Links are not resolved: that needs
/// the folder to exist, and a wrong guess only shows one login twice.
fn tidy_folder(dir: &str) -> Result<String, RpcError> {
    let dir = Path::new(dir);
    if !dir.is_absolute() {
        return Err(bad_request(
            "config_dir must be an absolute path (`~` is not expanded)",
        ));
    }
    if dir.components().any(|c| c == Component::ParentDir) {
        return Err(bad_request("config_dir must not contain `..`"));
    }
    let tidy: PathBuf = dir.components().collect();
    Ok(tidy.to_string_lossy().into_owned())
}

/// The folder `a`'s login is in: its own, else its CLI's default one (`None`: no home folder).
fn login_folder(a: &AccountRow) -> Option<PathBuf> {
    if let Some(dir) = &a.config_dir {
        return Some(dir.into());
    }
    let default = match a.driver {
        Driver::Claude => ".claude",
        Driver::Codex => ".codex",
        Driver::Antigravity => ".gemini",
        Driver::Unknown => return None,
    };
    Some(directories::BaseDirs::new()?.home_dir().join(default))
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
    a.config_dir = a.config_dir.as_deref().map(tidy_folder).transpose()?;
    // Two accounts on one folder would be one login counted twice.
    let folder = login_folder(&a);
    let taken = (app.store.accounts().map_err(internal)?.into_iter())
        .find(|o| o.id != a.id && o.driver == a.driver && login_folder(o) == folder);
    if let Some(o) = taken {
        let dir = (a.config_dir.as_deref()).unwrap_or("the default settings folder");
        return Err(RpcError::new(
            ErrorCode::AlreadyExists,
            format!("account {} already uses {dir}", o.name),
        ));
    }
    Ok(a)
}

/// Tells every client the accounts. The caller holds [`App::account_changes`].
pub(crate) fn changed(app: &App) -> Result<(), RpcError> {
    app.emit_to_all(Event::AccountsUpdated {
        accounts: list(app)?,
    });
    Ok(())
}

/// Tells the clients when a CLI that was started has said its version or its models.
pub(crate) fn tell_news(app: &Arc<App>) {
    let (mut versions, mut models) = (app.codex.versions(), app.codex.all_models());
    let mut agy = app.agy.news();
    let app_c = app.clone();
    app.spawn(async move {
        loop {
            let change = tokio::select! {
                v = versions.changed() => v,
                m = models.changed() => m,
                a = agy.changed() => a,
            };
            if change.is_err() {
                return;
            }
            let _order = app_c.account_changes();
            let told = list(&app_c).map(|accounts| {
                accounts.iter().for_each(|a| models::keep(&app_c, a));
                app_c.emit_to_all(Event::AccountsUpdated { accounts });
            });
            if let Err(e) = told {
                eprintln!("clerse-daemon: could not send the accounts: {}", e.message);
            }
        }
    });
}

/// Gives each CLI found on this computer an account, unless one is there: its login, if the user
/// has one, is the CLI's default. At the daemon's start.
pub(crate) fn add_found(app: &Arc<App>) {
    for (bin, driver, name) in [
        (&app.codex_bin, Driver::Codex, "Codex"),
        (&app.agy_bin, Driver::Antigravity, "Antigravity"),
    ] {
        if bin.is_none() {
            continue;
        }
        let added = list(app).and_then(|all| {
            if all.iter().any(|a| a.driver == driver) {
                return Ok(());
            }
            add(app, driver, name.into(), None, None).map(drop)
        });
        if let Err(e) = added {
            let why = e.message;
            eprintln!("clerse-daemon: could not add an account for {name}: {why}");
        }
    }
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
    Ok(full(app, a))
}

/// `account.update`: `None` leaves a field as it is, `""` clears it. Another folder is another
/// login: the limits of the old one are forgotten.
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
    Ok(full(app, after))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Store;
    use crate::drivers::codex::command::Launch;
    use crate::features::btw;
    use clerse_protocol::{NodeContent, NodeStatus, Role};
    use std::os::unix::fs::PermissionsExt;

    fn app(dir: &Path) -> Arc<App> {
        App::for_test(Store::open(&dir.join("accounts.db")).unwrap())
    }

    fn codex(app: &Arc<App>, bin: Option<String>) -> Account {
        add(app, Driver::Codex, "Codex".into(), bin, None).unwrap()
    }

    #[test]
    fn the_sign_in_line_is_of_that_login_and_a_shell_reads_it_right() {
        let folder = Some(Path::new("/my work/it's; $(x)"));
        let bin = Some("/o'ne/cli");
        for (driver, folder, bin, line) in [
            (
                Driver::Claude,
                None,
                None,
                "env -u CLAUDE_CONFIG_DIR claude auth login",
            ),
            (
                Driver::Claude,
                folder,
                bin,
                r"CLAUDE_CONFIG_DIR='/my work/it'\''s; $(x)' '/o'\''ne/cli' auth login",
            ),
            (Driver::Codex, None, None, "env -u CODEX_HOME codex login"),
            (
                Driver::Codex,
                folder,
                None,
                r"CODEX_HOME='/my work/it'\''s; $(x)' codex login",
            ),
            (Driver::Antigravity, None, None, "agy"),
            (
                Driver::Antigravity,
                folder,
                bin,
                r"'/o'\''ne/cli' --gemini-dir='/my work/it'\''s; $(x)'",
            ),
            (
                Driver::Codex,
                None,
                bin,
                r"env -u CODEX_HOME '/o'\''ne/cli' login",
            ),
        ] {
            assert_eq!(sign_in(driver, folder, bin), line);
        }
    }

    #[tokio::test]
    async fn the_claude_model_setting_is_not_sent_to_codex() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(dir.path());
        let opus = serde_json::json!("opus");
        app.store.set_setting("global", "model", &opus).unwrap();
        let codex = codex(&app, None).id;
        assert_eq!(default_model(&app, 1).unwrap().as_deref(), Some("opus"));
        assert_eq!(default_model(&app, codex).unwrap(), None);

        // A side question takes the account of the chat it was asked from.
        let p = app.store.add_project("/tmp/notes", "demo").unwrap();
        for (account, model) in [(1, Some("opus")), (codex, None)] {
            let (role, status) = (Role::User, NodeStatus::Done);
            let content = NodeContent::default();
            let node = (app.store)
                .insert_node_as(Some(account), p.id, None, role, status, content)
                .unwrap();
            let fork = btw::resolve_fork(&app, &app.store.path(node.id).unwrap()).unwrap();
            assert_eq!((fork.account, fork.model.as_deref()), (account, model));
        }
    }

    /// The first message ran on Claude with a model and failed; the next one runs on Codex, which has
    /// no reply yet.
    #[tokio::test]
    async fn a_side_question_does_not_take_the_model_of_another_account() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(dir.path());
        let codex = codex(&app, None).id;
        let p = app.store.add_project("/tmp/notes", "demo").unwrap();
        let node = |account, parent, role, status, content| {
            (app.store)
                .insert_node_as(Some(account), p.id, parent, role, status, content)
                .unwrap()
                .id
        };
        let picked = NodeContent {
            model: Some("opus".into()),
            effort: Some("max".into()),
            ..Default::default()
        };
        let none = NodeContent::default;
        let u1 = node(1, None, Role::User, NodeStatus::Done, picked);
        let a1 = node(1, Some(u1), Role::Assistant, NodeStatus::Error, none());
        let u2 = node(codex, Some(a1), Role::User, NodeStatus::Done, none());
        let a2 = node(
            codex,
            Some(u2),
            Role::Assistant,
            NodeStatus::Streaming,
            none(),
        );
        let fork = btw::resolve_fork(&app, &app.store.path(a2).unwrap()).unwrap();
        assert_eq!(fork.account, codex);
        assert_eq!((fork.model, fork.effort), (None, None));
    }

    #[tokio::test]
    async fn clients_hear_the_version_of_a_codex_that_was_started() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("codex");
        // Not an app-server: the version counts also when the start fails.
        std::fs::write(&bin, "#!/bin/sh\necho codex-cli 0.181.0\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let app = app(dir.path());
        tell_news(&app);
        let account = codex(&app, Some(bin.to_string_lossy().into_owned()));
        assert_eq!(account.cli_version, None, "not started yet");
        assert!(account.capabilities.live_output && !account.capabilities.cost);

        let mut events = app.events.subscribe();
        let launch = Launch::new(&bin, dir.path());
        assert!(app.codex.get(&launch, Default::default()).await.is_err());
        let limit = std::time::Duration::from_secs(20);
        let (_, event) = (tokio::time::timeout(limit, events.recv()).await)
            .expect("an event")
            .unwrap();
        let Event::AccountsUpdated { accounts } = &*event else {
            panic!("{event:?}");
        };
        let shown = accounts.last().unwrap().cli_version.as_deref();
        assert_eq!(shown, Some("0.181.0, not tested with this Clerse"));
    }
}
