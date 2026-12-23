//! ADR 0025.

use super::{DbResult, Store, enum_str, to_json};
use clerse_protocol::{AccountId, AccountUsage, Driver, Model};
use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct AccountRow {
    pub id: AccountId,
    pub driver: Driver,
    pub name: String,
    pub bin: Option<String>,
    pub config_dir: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelList {
    pub offered: Vec<Model>,
    /// What the CLI still takes but does not offer.
    pub older: Vec<Model>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelsSaid {
    /// `None`: its program was not found.
    pub build: Option<String>,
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

pub(super) fn driver(r: &Row, i: usize) -> DbResult<Driver> {
    let name = Value::String(r.get(i)?);
    Ok(serde_json::from_value(name).unwrap_or(Driver::Unknown))
}

impl Store {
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

    /// `a.id` is ignored.
    pub fn add_account(&self, a: &AccountRow) -> DbResult<AccountId> {
        let db = self.db();
        db.execute(
            "INSERT INTO accounts (driver, name, bin, config_dir) VALUES (?1, ?2, ?3, ?4)",
            params![enum_str(&a.driver), a.name, a.bin, a.config_dir],
        )?;
        Ok(db.last_insert_rowid())
    }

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

    /// `None`: never asked, or what is stored does not read.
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
