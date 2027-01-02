use crate::in_time::{InOrder, LockOrder, in_order};
use clerse_protocol::{AsideId, NodeId, ViewId};
use rusqlite::config::DbConfig::{SQLITE_DBCONFIG_ENABLE_QPSG, SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE};
use rusqlite::{Connection, OpenFlags, Row};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

mod accounts;
mod agents;
mod allow_rules;
mod asides;
mod attachments;
mod attempts;
mod backup;
mod canvas_chats;
mod changes;
mod clear;
mod collections;
mod cost;
mod erased_plans;
mod events;
mod live;
mod messages;
mod nodes;
mod old_words;
mod outputs;
mod path;
mod plans;
mod projects;
mod purge;
mod reports;
mod repos;
mod requests;
mod runs;
mod saved_prompts;
mod schedules;
mod schema;
mod sessions;
mod settings;
mod shape;
mod shells;
mod terminals;
pub(crate) mod trial;
mod views;
mod wipe;
pub(crate) use accounts::{AccountRow, ModelList, ModelsSaid};
use asides::save_aside_on;
pub(crate) use asides::{NewAside, without_words};
pub(crate) use attachments::{NewAttachment, PictureOf};
pub(crate) use attempts::{Along, NewBranch};
pub(crate) use changes::{Change, Kind, Thing, is_the_floor};
pub(crate) use clear::{Replaced, ReplacedSession};
pub(crate) use collections::{Outcome, Refusal};
use live::{Coming, Late, LiveText, Unsaved, overlaid, why_unsaved};
pub(crate) use messages::{About, Count, NewMessage, Runs, Silence, Taken};
use nodes::{
    NODE_SELECT, account_of, agent_of, insert_node_on, is_hidden_db, node_from_row, save_node_on,
};
pub(crate) use nodes::{Starts, cancel_pending, end_thinking};
pub(crate) use old_words::is_the_mark_of_old_words;
pub(crate) use path::Step;
use path::chat_of;
use projects::{PROJECT_COLS, project_from_row};
pub(crate) use purge::{ListedSession, SessionsOfTheChat};
pub(crate) use repos::{FirstRepos, works_in};
use requests::done_on;
pub(crate) use requests::{Asked, Known, Noted, is_kept_by_clerse, still_at, while_at};
pub(crate) use runs::Numbers;
pub(crate) use schedules::{Alarm, Came, Go, NewSchedule, next_after};
#[cfg(test)]
use schema::schema_version;
use schema::{MIGRATIONS, migrate_and, refuse_foreign, refuse_newer};
pub(crate) use sessions::{Added, Opened, OurLabels, SessionEnd};
use settings::mark_head_on;
pub(crate) use shells::ShellEnd;
pub(crate) use terminals::Card;
use tokio::sync::Notify;
pub(crate) use wipe::{CANVAS_LAYOUT, Leaves, MAX_SECTIONS, Moved};

const SCHEMA_WHOSE_LOG_QUOTES_NO_CHAT: usize = 12;

pub(crate) type DbResult<T> = rusqlite::Result<T>;

pub(crate) fn is_full(e: &rusqlite::Error) -> bool {
    e.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull)
}

pub(crate) struct Store {
    path: PathBuf,
    conn: Mutex<Connection>,
    live_text: Mutex<HashMap<NodeId, LiveText>>,
    coming: Mutex<Coming>,
    live_asides: Mutex<HashMap<AsideId, String>>,
    wiped_asides: Mutex<HashSet<AsideId>>,
    erased_nodes: Mutex<HashSet<NodeId>>,
    view_changes: Mutex<HashMap<ViewId, u64>>,
    late: Mutex<Late>,
    text_waits: Notify,
    to_disk: Notify,
    #[cfg(test)]
    pub(crate) synced: Mutex<Vec<bool>>,
    put_aside: Mutex<Option<PathBuf>>,
}

fn empty_log(log: &Path) -> DbResult<()> {
    crate::log::begin_anew(log).map_err(|e| {
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN),
            Some(format!(
                "Clerse could not empty {}, where older versions quoted chats, so your canvases were \
                 not upgraded: {e}. Delete that file, then try again.",
                log.display()
            )),
        )
    })
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl Store {
    pub(crate) fn open(path: &Path) -> DbResult<Store> {
        Self::open_with(path, MIGRATIONS)
    }

    #[cfg(test)]
    pub(crate) fn open_old(path: &Path, version: usize) -> DbResult<Store> {
        Self::open_with(path, &MIGRATIONS[..version])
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
            *store
                .put_aside
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(kept);
            return Ok(store);
        }
        conn.pragma_update(None, "secure_delete", "ON")?;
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
            changes::forget_all_places(&conn)?;
            crate::log::tell_starter("Copying your canvases before an upgrade");
            backup::before_migration(&conn, path, version)?;
            crate::log::tell_starter("Upgrading your canvases");
        }
        migrate_and(&conn, migrations, |made| {
            if version > 0 && made == SCHEMA_WHOSE_LOG_QUOTES_NO_CHAT {
                empty_log(&path.with_file_name("daemon.log"))?;
            }
            Ok(())
        })?;
        old_words::clear_once(&conn, version == 0);
        conn.pragma_update(None, "foreign_keys", "ON")?;
        Ok(Store {
            path: path.to_owned(),
            conn: Mutex::new(conn),
            live_text: Mutex::default(),
            coming: Mutex::default(),
            live_asides: Mutex::default(),
            wiped_asides: Mutex::default(),
            erased_nodes: Mutex::default(),
            view_changes: Mutex::default(),
            late: Mutex::default(),
            text_waits: Notify::default(),
            to_disk: Notify::default(),
            #[cfg(test)]
            synced: Mutex::default(),
            put_aside: Mutex::default(),
        })
    }

    pub(crate) fn put_aside(&self) -> Option<PathBuf> {
        (self.put_aside.lock())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    pub(crate) fn to_disk(&self) -> &Notify {
        &self.to_disk
    }

    /// Where commits go first. SQLite locks the database file and the `-shm`, never this one, so closing
    /// it a second time frees no lock of SQLite's. https://sqlite.org/walformat.html#wal_locks
    pub(crate) fn log_file(&self) -> PathBuf {
        let mut log = self.path.clone().into_os_string();
        log.push("-wal");
        log.into()
    }

    fn db(&self) -> InOrder<MutexGuard<'_, Connection>> {
        in_order(LockOrder::Store, || crate::in_time::lock(&self.conn))
    }

    pub(crate) fn view_changes(&self) -> InOrder<MutexGuard<'_, HashMap<ViewId, u64>>> {
        in_order(LockOrder::Views, || {
            crate::in_time::lock(&self.view_changes)
        })
    }

    pub(crate) fn wiped_asides(&self) -> InOrder<MutexGuard<'_, HashSet<AsideId>>> {
        in_order(LockOrder::Asides, || {
            crate::in_time::lock(&self.wiped_asides)
        })
    }

    fn snapshot(&self) -> DbResult<Snapshot> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let db = Connection::open_with_flags(&self.path, flags)?;
        db.set_db_config(SQLITE_DBCONFIG_ENABLE_QPSG, true)?;
        let _nothing_is_saved = self.db();
        // A transaction sees what was there at its first read: https://sqlite.org/isolation.html
        db.execute_batch("BEGIN; SELECT 1 FROM sqlite_schema LIMIT 1")?;
        let live = self.live().clone();
        let coming = self.coming().clone();
        Ok(Snapshot { db, live, coming })
    }

    pub(crate) fn free_cache(&self) {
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
