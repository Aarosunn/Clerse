use super::{DbResult, Store, done_on, enum_from_row, enum_str};
use clerse_protocol::{Driver, NodeId, PermissionMode};
use rusqlite::{Connection, OptionalExtension, params};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::HashMap;

impl Store {
    pub(crate) fn get_setting(&self, scope: &str, key: &str) -> DbResult<Option<Value>> {
        let raw = self.raw_setting(scope, key)?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
    }

    fn raw_setting(&self, scope: &str, key: &str) -> DbResult<Option<String>> {
        self.db()
            .prepare_cached("SELECT value_json FROM settings WHERE scope = ?1 AND key = ?2")?
            .query_row([scope, key], |r| r.get(0))
            .optional()
    }

    pub(crate) fn global<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, String> {
        let failed = |e: &dyn std::fmt::Display| format!("the setting {key} cannot be read: {e}");
        match self.raw_setting("global", key).map_err(|e| failed(&e))? {
            Some(raw) => serde_json::from_str(&raw).map_err(|e| failed(&e)),
            None => Ok(None),
        }
    }

    pub(crate) fn set_setting_aside(&self, scope: &str, key: &str, at: i64) -> DbResult<bool> {
        let moved = self.db().execute(
            "UPDATE settings SET key = key || '_unread:' || ?3 WHERE scope = ?1 AND key = ?2",
            params![scope, key, at],
        )?;
        Ok(moved > 0)
    }

    pub(crate) fn settings_named(&self, key: &str) -> DbResult<Vec<(String, Value)>> {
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

    pub(crate) fn set_setting(&self, scope: &str, key: &str, value: &Value) -> DbResult<()> {
        self.set_settings(scope, &[(key, value)])
    }

    pub(crate) fn set_settings(&self, scope: &str, all: &[(&str, &Value)]) -> DbResult<()> {
        self.in_one(|db| {
            for (key, value) in all {
                set_setting_on(db, scope, key, value)?;
            }
            done_on(db, &["settings.set", "chat.set_mode"], &[])
        })
    }

    pub(crate) fn folder_answer(&self, path: &str, driver: Driver) -> DbResult<Option<Value>> {
        let raw: Option<String> = self
            .db()
            .prepare_cached(
                "SELECT answer_json FROM folder_answers WHERE path = ?1 AND driver = ?2",
            )?
            .query_row([path, &enum_str(&driver)], |r| r.get(0))
            .optional()?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub(crate) fn folder_answers(&self) -> DbResult<HashMap<(String, Driver), Value>> {
        let db = self.db();
        let mut q = db.prepare("SELECT path, driver, answer_json FROM folder_answers")?;
        let rows = q.query_map([], |r| {
            Ok(((r.get(0)?, enum_from_row(r, 1)?), r.get::<_, String>(2)?))
        })?;
        let rows: Vec<((String, Driver), String)> = rows.collect::<DbResult<_>>()?;
        let read = |(of, raw): (_, String)| Some((of, serde_json::from_str(&raw).ok()?));
        Ok(rows.into_iter().filter_map(read).collect())
    }

    pub(crate) fn set_folder_answer(
        &self,
        path: &str,
        driver: Driver,
        answer: &Value,
    ) -> DbResult<()> {
        self.in_one(|db| {
            db.execute(
                "INSERT INTO folder_answers (path, driver, answer_json) VALUES (?1, ?2, ?3)
                 ON CONFLICT (path, driver) DO UPDATE SET answer_json = excluded.answer_json, unresolved = 0",
                params![path, enum_str(&driver), answer.to_string()],
            )?;
            done_on(db, &["folder.answer"], &[])
        })
    }

    pub(crate) fn change_folder_answer(
        &self,
        path: &str,
        driver: Driver,
        answer: &Value,
    ) -> DbResult<bool> {
        self.in_one(|db| {
            let is_changed = db.execute(
                "UPDATE folder_answers SET answer_json = ?3 WHERE path = ?1 AND driver = ?2",
                params![path, enum_str(&driver), answer.to_string()],
            )? == 1;
            if is_changed {
                done_on(db, &["folder.answer"], &[])?;
            }
            Ok(is_changed)
        })
    }

    pub(crate) fn has_unresolved_folders(&self) -> DbResult<bool> {
        let any = "SELECT EXISTS (SELECT 1 FROM folder_answers WHERE unresolved)";
        self.db().query_row(any, [], |r| r.get(0))
    }

    pub(crate) fn resolve_folder(&self, named: &str, real: &str) -> DbResult<()> {
        let mut db = self.db();
        let waits: bool = (db.prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM folder_answers WHERE path = ?1 AND unresolved)",
        )?)
        .query_row([named], |r| r.get(0))?;
        if !waits {
            return Ok(());
        }
        let tx = db.transaction()?;
        if named != real {
            let says = |json: &str| {
                format!(
                    "iif(json_valid({json}), coalesce({json} ->> '$.claude', {json} ->> '$'), NULL)"
                )
            };
            let (moved, there) = (
                says("excluded.answer_json"),
                says("folder_answers.answer_json"),
            );
            let copy = format!(
                "INSERT INTO folder_answers (path, driver, answer_json)
                 SELECT ?2, driver, answer_json FROM folder_answers WHERE path = ?1 AND unresolved
                 ON CONFLICT (path, driver) DO UPDATE SET answer_json = excluded.answer_json
                 WHERE {moved} IS 'no' AND {there} IS NOT 'no'"
            );
            tx.execute(&copy, [named, real])?;
            let named_rows = "DELETE FROM folder_answers WHERE path = ?1 AND unresolved";
            tx.execute(named_rows, [named])?;
        }
        let is_real = "UPDATE folder_answers SET unresolved = 0 WHERE path = ?1";
        tx.execute(is_real, [real])?;
        tx.commit()
    }
}

pub(super) fn set_setting_on(
    db: &Connection,
    scope: &str,
    key: &str,
    value: &Value,
) -> DbResult<()> {
    db.execute(
        "INSERT INTO settings (scope, key, value_json) VALUES (?1, ?2, ?3)
         ON CONFLICT (scope, key) DO UPDATE SET value_json = excluded.value_json",
        params![scope, key, value.to_string()],
    )?;
    Ok(())
}

pub(super) fn mark_head_on(db: &Connection, head: NodeId, mode: PermissionMode) -> DbResult<()> {
    let (scope, mode) = (format!("window:{head}"), serde_json::json!(mode));
    set_setting_on(db, &scope, "permission_mode", &mode)
}
