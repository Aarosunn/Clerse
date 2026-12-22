//! Accounts and the limits their CLIs last reported (ADR 0025). Never a secret.

use super::{DbResult, Store, enum_str, to_json};
use clerse_protocol::{AccountId, AccountUsage, Driver, Model};
use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One row: what the user entered. What its CLI can do comes from the driver.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountRow {
    pub id: AccountId,
    pub driver: Driver,
    pub name: String,
    pub bin: Option<String>,
    pub config_dir: Option<String>,
}

/// The models of an account, in its CLI's order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelList {
    pub offered: Vec<Model>,
    /// Those it still takes but does not offer any more.
    pub older: Vec<Model>,
}

/// What came of asking an account's CLI for its models.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelsSaid {
    /// The build that was asked; `None`: its program was not found.
    pub build: Option<String>,
    /// Unix ms.
    pub ask_again_at: i64,
    /// Empty: that build has never said.
    pub list: ModelList,
}

const ACCOUNT_SELECT: &str = "SELECT id, driver, name, bin, config_dir FROM accounts";

fn from_row(r: &Row) -> DbResult<AccountRow> {
    Ok(AccountRow {
        id: r.get(0)?,
        driver: driver(r, 1)?,
        name: r.get(2)?,
        bin: r.get(3)?,
        config_dir: r.get(4)?,
    })
}

/// The driver in column `i`.
pub(super) fn driver(r: &Row, i: usize) -> DbResult<Driver> {
    let name = Value::String(r.get(i)?);
    Ok(serde_json::from_value(name).unwrap_or(Driver::Unknown))
}

impl Store {
    /// Every account, by id.
    pub fn accounts(&self) -> DbResult<Vec<AccountRow>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!("{ACCOUNT_SELECT} ORDER BY id"))?;
        stmt.query_map([], from_row)?.collect()
    }

    pub fn account(&self, id: AccountId) -> DbResult<Option<AccountRow>> {
        self.db()
            .query_row(&format!("{ACCOUNT_SELECT} WHERE id = ?1"), [id], from_row)
            .optional()
    }

    /// Stores `a` as a new account (its `id` is ignored); returns the id it got.
    pub fn add_account(&self, a: &AccountRow) -> DbResult<AccountId> {
        let db = self.db();
        db.execute(
            "INSERT INTO accounts (driver, name, bin, config_dir) VALUES (?1, ?2, ?3, ?4)",
            params![enum_str(&a.driver), a.name, a.bin, a.config_dir],
        )?;
        Ok(db.last_insert_rowid())
    }

    /// Writes an account's name, CLI and folder. Its driver never changes. The limits and the models
    /// of a folder it no longer has go with it.
    pub fn save_account(&self, a: &AccountRow) -> DbResult<()> {
        self.db().execute(
            "UPDATE accounts SET name = ?2, bin = ?3, config_dir = ?4,
                 usage_json = CASE WHEN config_dir IS ?4 THEN usage_json END,
                 models_json = CASE WHEN config_dir IS ?4 THEN models_json END
             WHERE id = ?1",
            params![a.id, a.name, a.bin, a.config_dir],
        )?;
        Ok(())
    }

    /// The last reported limits of every account that has any, by id.
    pub fn usage_limits(&self) -> DbResult<Vec<AccountUsage>> {
        let db = self.db();
        let mut stmt =
            db.prepare("SELECT usage_json FROM accounts WHERE usage_json IS NOT NULL ORDER BY id")?;
        let rows: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<DbResult<_>>()?;
        Ok((rows.iter())
            .filter_map(|j| serde_json::from_str(j).ok())
            .collect())
    }

    pub fn save_usage_limits(&self, u: &AccountUsage) -> DbResult<()> {
        self.db().execute(
            "UPDATE accounts SET usage_json = ?2 WHERE id = ?1",
            params![u.account_id, to_json(u)],
        )?;
        Ok(())
    }

    /// `None`: its CLI was never asked, or what is stored does not read.
    pub fn models_said(&self, id: AccountId) -> DbResult<Option<ModelsSaid>> {
        let json: Option<Option<String>> = (self.db())
            .query_row(
                "SELECT models_json FROM accounts WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(json.flatten().and_then(|j| serde_json::from_str(&j).ok()))
    }

    pub fn save_models_said(&self, id: AccountId, said: &ModelsSaid) -> DbResult<()> {
        self.db().execute(
            "UPDATE accounts SET models_json = ?2 WHERE id = ?1",
            params![id, to_json(said)],
        )?;
        Ok(())
    }
}
