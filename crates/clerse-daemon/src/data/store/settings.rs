//! The `settings` table, and the mark of a window head that is one of its rows.

use super::{DbResult, Store};
use clerse_protocol::{NodeId, PermissionMode};
use rusqlite::{Connection, OptionalExtension, params};
use serde::de::DeserializeOwned;
use serde_json::Value;

impl Store {
    pub fn get_setting(&self, scope: &str, key: &str) -> DbResult<Option<Value>> {
        let raw = self.raw_setting(scope, key)?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
    }

    fn raw_setting(&self, scope: &str, key: &str) -> DbResult<Option<String>> {
        self.db()
            .prepare_cached("SELECT value_json FROM settings WHERE scope = ?1 AND key = ?2")?
            .query_row([scope, key], |r| r.get(0))
            .optional()
    }

    /// What the user has set as `global/<key>`; `None`: nothing, or `null`. An error, in words for the user, if it
    /// cannot be read or is no `T`: the default could be what the user has turned off.
    pub fn global<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, String> {
        let failed = |e: &dyn std::fmt::Display| format!("the setting {key} cannot be read: {e}");
        match self.raw_setting("global", key).map_err(|e| failed(&e))? {
            Some(raw) => serde_json::from_str(&raw).map_err(|e| failed(&e)),
            None => Ok(None),
        }
    }

    /// Puts what `scope` has as `key` out of the way, as `<key>_unread:<at>`: it does not read, and
    /// the next one stored would be written over it. False: there is none.
    pub fn set_setting_aside(&self, scope: &str, key: &str, at: i64) -> DbResult<bool> {
        let moved = self.db().execute(
            "UPDATE settings SET key = key || '_unread:' || ?3 WHERE scope = ?1 AND key = ?2",
            params![scope, key, at],
        )?;
        Ok(moved > 0)
    }

    /// `key` in every scope that has it: `(scope, value)`.
    pub fn settings_named(&self, key: &str) -> DbResult<Vec<(String, Value)>> {
        let db = self.db();
        let mut q = db.prepare("SELECT scope, value_json FROM settings WHERE key = ?1")?;
        let rows = q.query_map([key], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
        let read = |(scope, raw): (String, String)| Some((scope, serde_json::from_str(&raw).ok()?));
        Ok(rows
            .collect::<DbResult<Vec<_>>>()?
            .into_iter()
            .filter_map(read)
            .collect())
    }

    pub fn set_setting(&self, scope: &str, key: &str, value: &Value) -> DbResult<()> {
        set_setting_on(&self.db(), scope, key, value)
    }
}

fn set_setting_on(db: &Connection, scope: &str, key: &str, value: &Value) -> DbResult<()> {
    db.execute(
        "INSERT INTO settings (scope, key, value_json) VALUES (?1, ?2, ?3)
         ON CONFLICT (scope, key) DO UPDATE SET value_json = excluded.value_json",
        params![scope, key, value.to_string()],
    )?;
    Ok(())
}

/// Marks `head` as the head of its own window, in `mode` ([`Store::is_marked_window_head`]).
pub(super) fn mark_head_on(db: &Connection, head: NodeId, mode: PermissionMode) -> DbResult<()> {
    let (scope, mode) = (format!("window:{head}"), serde_json::json!(mode));
    set_setting_on(db, &scope, "permission_mode", &mode)
}
