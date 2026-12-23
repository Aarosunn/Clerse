use clerse_protocol::{AsideId, NodeId};
use rusqlite::config::DbConfig::{SQLITE_DBCONFIG_ENABLE_QPSG, SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE};
use rusqlite::{Connection, OpenFlags, Row};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

mod accounts;
mod agents;
mod allow_rules;
mod asides;
mod attachments;
mod attempts;
mod backup;
mod clear;
mod collections;
mod cost;
mod events;
mod live;
mod nodes;
mod path;
mod plans;
mod projects;
#[cfg(test)]
mod purge;
mod reports;
mod schema;
mod settings;
mod shape;
mod shells;
mod views;
pub use accounts::{AccountRow, ModelList, ModelsSaid};
use asides::save_aside_on;
pub use attempts::{Along, NewBranch};
pub use clear::ReplacedSession;
pub use collections::{Outcome, Refusal};
use live::{Coming, Late, LiveText, Unsaved, overlaid, why_unsaved};
use nodes::{NODE_SELECT, account_of, insert_node_on, is_hidden_db, node_from_row, save_node_on};
pub use nodes::{cancel_pending, end_thinking};
pub use path::Step;
use path::chat_of;
use projects::{PROJECT_COLS, project_from_row};
#[cfg(test)]
use schema::schema_version;
use schema::{MIGRATIONS, migrate, refuse_foreign, refuse_newer};
use settings::mark_head_on;
pub use shells::ShellEnd;
use tokio::sync::Notify;

pub type DbResult<T> = rusqlite::Result<T>;

pub(crate) fn is_full(e: &rusqlite::Error) -> bool {
    e.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull)
}

/// One connection, for what is short: every turn saves through it. What reads much has one of its own
/// ([`Store::snapshot`]).
pub struct Store {
    path: PathBuf,
    conn: Mutex<Connection>,
    /// What of a node is newer than its row; node reads overlay it, `save_node` drops it. Both hold `conn`
    /// around that: else a read can see a row older than a dropped entry.
    live_text: Mutex<HashMap<NodeId, LiveText>>,
    /// The call each running reply still writes ([`Store::set_coming`]).
    coming: Mutex<Coming>,
    live_asides: Mutex<HashMap<AsideId, String>>,
    late: Mutex<Late>,
    /// See [`Store::text_waits`].
    text_waits: Notify,
    /// See [`Store::to_disk`].
    to_disk: Notify,
    /// How each sync of the log went.
    #[cfg(test)]
    pub(crate) synced: Mutex<Vec<bool>>,
    put_aside: Mutex<Option<PathBuf>>,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl Store {
    pub fn open(path: &Path) -> DbResult<Store> {
        Self::open_with(path, MIGRATIONS)
    }

    fn open_with(path: &Path, migrations: &[&str]) -> DbResult<Store> {
        let conn = Connection::open(path)?;
        // SQLite moves a leftover `-wal` into the file when it is closed; a refused file keeps its bytes.
        // https://sqlite.org/c3ref/c_dbconfig_defensive.html (NO_CKPT_ON_CLOSE)
        conn.set_db_config(SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        refuse_foreign(&conn, path)?;
        let version = refuse_newer(&conn, path, migrations.len())?;
        conn.set_db_config(SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false)?;
        if version > 0 && !shape::fits(&conn, &migrations[..version])? {
            let kept = shape::put_aside(conn, path)?;
            eprintln!(
                "clerse-daemon: {} was made by a development version of Clerse 0.2.0, which this \
                 one can't read: kept as {}, starting with an empty one",
                path.display(),
                kept.display()
            );
            let store = Self::open_with(path, migrations)?;
            *store.put_aside.lock().unwrap_or_else(|e| e.into_inner()) = Some(kept);
            return Ok(store);
        }
        conn.pragma_update(None, "journal_mode", "WAL")?;
        // A crash of the daemon loses no commit, a power cut those since the last sync of the log
        // ([`Store::to_disk`]); the file stays whole. FULL waits for the disk at each: 8 ms, and a send
        // makes four (measured 2026-12-23, btrfs, NVMe).
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        // Else SQLite prepares a kept statement again when a bound value could change its plan.
        // https://sqlite.org/queryplanner-ng.html#qpsg
        conn.set_db_config(SQLITE_DBCONFIG_ENABLE_QPSG, true)?;
        if (1..migrations.len()).contains(&version) {
            crate::log::tell_starter("Copying your canvases before an upgrade");
            backup::before_migration(&conn, path, version)?;
            crate::log::tell_starter("Upgrading your canvases");
        }
        migrate(&conn, migrations)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        Ok(Store {
            path: path.to_owned(),
            conn: Mutex::new(conn),
            live_text: Mutex::default(),
            coming: Mutex::default(),
            live_asides: Mutex::default(),
            late: Mutex::default(),
            text_waits: Notify::default(),
            to_disk: Notify::default(),
            #[cfg(test)]
            synced: Mutex::default(),
            put_aside: Mutex::default(),
        })
    }

    /// Where [`Self::open`] moved an unreadable database to; `None` once it was told.
    pub fn put_aside(&self) -> Option<PathBuf> {
        (self.put_aside.lock())
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    /// Rings when a send was stored or a reply or side question has ended: the log is to be synced, so that a power cut
    /// does not take them (ADR 0021).
    pub fn to_disk(&self) -> &Notify {
        &self.to_disk
    }

    /// Where commits go first. SQLite locks the database file and the `-shm`, never this one, so closing
    /// it a second time frees no lock of SQLite's. https://sqlite.org/walformat.html#wal_locks
    pub fn log_file(&self) -> PathBuf {
        let mut log = self.path.clone().into_os_string();
        log.push("-wal");
        log.into()
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        crate::in_time::lock(&self.conn)
    }

    /// The store as it is now, for a read that takes long: nobody waits for it.
    fn snapshot(&self) -> DbResult<Snapshot> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let db = Connection::open_with_flags(&self.path, flags)?;
        db.set_db_config(SQLITE_DBCONFIG_ENABLE_QPSG, true)?;
        let _nothing_is_saved = self.db();
        // A transaction sees what was there at its first read.
        db.execute_batch("BEGIN; SELECT 1 FROM sqlite_schema LIMIT 1")?;
        let live = self.live().clone();
        let coming = self.coming().clone();
        Ok(Snapshot { db, live, coming })
    }

    pub fn free_cache(&self) {
        let _ = self.db().release_memory();
    }

    #[cfg(test)]
    pub(crate) fn cached_bytes(&self) -> usize {
        let (mut now, mut most) = (0, 0);
        let used = rusqlite::ffi::SQLITE_DBSTATUS_CACHE_USED;
        // SAFETY: the handle is open for as long as the lock is held, and both numbers are ours.
        unsafe {
            rusqlite::ffi::sqlite3_db_status(self.db().handle(), used, &mut now, &mut most, 0)
        };
        now as usize
    }
}

/// See [`Store::snapshot`].
struct Snapshot {
    db: Connection,
    live: HashMap<NodeId, LiveText>,
    coming: Coming,
}

fn enum_from_row<T: serde::de::DeserializeOwned>(r: &Row, i: usize) -> DbResult<T> {
    use serde::de::IntoDeserializer;
    let name: serde::de::value::StrDeserializer<'_, serde::de::value::Error> =
        r.get_ref(i)?.as_str()?.into_deserializer();
    T::deserialize(name).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e))
    })
}

fn enum_str<T: serde::Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(Value::String(s)) => s,
        _ => unreachable!("unit enums serialize to strings"),
    }
}

fn to_json<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_string(v).expect("protocol types always serialize")
}
