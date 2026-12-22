//! The database file: which files are opened, and the migrations that bring one up to date.

use super::{DbResult, backup};
use rusqlite::Connection;
use std::path::Path;

/// Applied in order; `PRAGMA user_version` records how many have run. Append only once released.
pub(super) const MIGRATIONS: &[&str] = &[include_str!("../../../migrations/0001_v0.2.0.sql")];

/// `PRAGMA application_id` of a Clerse database since v0.2.0 (set by migration 0001).
const APPLICATION_ID: i64 = 0x436C_7273;

/// Refuse, untouched, a file that holds a database Clerse v0.2.0 did not make: a v0.1.0 one (its
/// data is not read, ADR 0027) or another program's. A new, empty file is fine.
pub(super) fn refuse_foreign(conn: &Connection, path: &Path) -> DbResult<()> {
    let id: i64 = conn.pragma_query_value(None, "application_id", |r| r.get(0))?;
    let empty: bool =
        conn.query_row("SELECT NOT EXISTS (SELECT 1 FROM sqlite_schema)", [], |r| {
            r.get(0)
        })?;
    if empty || id == APPLICATION_ID {
        return Ok(());
    }
    Err(rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_NOTADB),
        Some(format!(
            "{} is not a Clerse v0.2.0 database (v0.1.0 data is not read); it was left as it is",
            path.display()
        )),
    ))
}

pub(super) fn schema_version(conn: &Connection) -> DbResult<i64> {
    conn.pragma_query_value(None, "user_version", |r| r.get(0))
}

/// Refuse, untouched, a database that has run migrations this build does not have: its queries
/// could fail on the newer schema or write rows the newer version misreads. Else its version.
pub(super) fn refuse_newer(conn: &Connection, path: &Path, known: usize) -> DbResult<usize> {
    let version = schema_version(conn)?;
    if let Ok(v) = usize::try_from(version)
        && v <= known
    {
        return Ok(v);
    }
    let part = |p: &Path| p.file_name().unwrap_or_default().display().to_string();
    let back = backup::newest(path, known).map_or_else(String::new, |copy| {
        format!(
            " Or go back to the copy made before the upgrade: move {db}, {db}-wal and {db}-shm out \
             of {}, then copy {} to {db}.",
            path.parent().unwrap_or(path).display(),
            part(&copy),
            db = part(path),
        )
    });
    Err(rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_SCHEMA),
        Some(format!(
            "{} was upgraded by a newer Clerse (schema {version}, this version knows {known}). \
             Install that version again.{back}",
            path.display()
        )),
    ))
}

/// Run the migrations `user_version` says are pending, each in its own transaction. The caller
/// has refused a version newer than `migrations` ([`refuse_newer`]).
///
/// Foreign keys are OFF while they run (the pragma is a no-op inside a transaction, so the caller
/// turns them on again after the loop): SQLite refuses some schema changes while they are on, such
/// as adding a `NOT NULL REFERENCES` column with a default. So each migration checks the
/// keys itself before it commits, and is refused if it left a dangling key that was not there
/// before it ran (one already there, from before foreign keys were checked, is not its doing).
/// "Not there" compares the dangling rows themselves (table, rowid, parent, key), not their
/// number: a migration that mends one and breaks another is refused too. A migration that gave
/// an old dangling row a new rowid would be refused as well, which errs on the safe side.
pub(super) fn migrate(conn: &Connection, migrations: &[&str]) -> DbResult<()> {
    /// One `PRAGMA foreign_key_check` row: table, rowid (none for a WITHOUT ROWID table), parent
    /// table, foreign key index.
    type Dangling = std::collections::BTreeSet<(String, Option<i64>, String, i64)>;
    fn dangling(db: &Connection) -> DbResult<Dangling> {
        let mut stmt = db.prepare("PRAGMA foreign_key_check")?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect()
    }
    conn.pragma_update(None, "foreign_keys", "OFF")?;
    let version = schema_version(conn)?;
    for (i, sql) in migrations.iter().enumerate().skip(version as usize) {
        let tx = conn.unchecked_transaction()?;
        let before = dangling(&tx)?;
        tx.execute_batch(sql)?;
        let after = dangling(&tx)?;
        if let Some((table, rowid, parent, _)) = after.difference(&before).next() {
            let row = rowid.map_or_else(|| "?".to_owned(), |r| r.to_string());
            return Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY),
                Some(format!(
                    "migration {} left a dangling foreign key: {table} row {row} -> {parent}",
                    i + 1
                )),
            ));
        }
        tx.pragma_update(None, "user_version", i as i64 + 1)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::Store;
    use super::*;
    use clerse_protocol::{NodeContent, NodeStatus, Role};

    #[test]
    fn migrations_run_once_and_nodes_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        let s = Store::open(&path).unwrap();
        let p = s.add_project("/x", "x").unwrap();
        assert_eq!(s.add_project("/x", "x").unwrap(), p);
        let root = s
            .insert_node(
                p.id,
                None,
                Role::User,
                NodeStatus::Done,
                NodeContent::default(),
            )
            .unwrap();
        let mut a = s
            .insert_node(
                p.id,
                Some(root.id),
                Role::Assistant,
                NodeStatus::Streaming,
                NodeContent::default(),
            )
            .unwrap();
        a.content.text = "hi".into();
        s.save_node(&a).unwrap();
        drop(s);

        let s = Store::open(&path).unwrap(); // re-open: migrations must not re-run
        assert_eq!(s.fail_streaming_nodes().unwrap(), 1);
        let a2 = s.get_node(a.id).unwrap().unwrap();
        assert_eq!(a2.status, NodeStatus::Error);
        assert_eq!(a2.content.text, "hi");
        let path = s.path(a.id).unwrap();
        assert_eq!(
            path.iter().map(|s| s.id).collect::<Vec<_>>(),
            [root.id, a.id]
        );
        assert_eq!(path[1].status, NodeStatus::Error);
        assert!(s.path(99).unwrap().is_empty());
    }

    #[test]
    fn every_migration_file_is_applied() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
        let files = std::fs::read_dir(dir).unwrap().count();
        assert_eq!(files, MIGRATIONS.len());
    }

    #[test]
    fn a_v010_database_is_refused_and_left_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clerse.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE projects (id INTEGER PRIMARY KEY); INSERT INTO projects VALUES (7);
             PRAGMA user_version = 28;",
        )
        .unwrap();
        drop(conn);
        let before = std::fs::read(&path).unwrap();
        let Err(err) = Store::open(&path) else {
            panic!("a v0.1.0 database must not open");
        };
        assert!(err.to_string().contains("v0.1.0 data is not read"), "{err}");
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    /// A database whose schema a newer Clerse upgraded, with that upgrade still in the `-wal` (its
    /// daemon was killed): refused, and neither file changes.
    #[test]
    fn a_newer_database_is_refused_and_left_as_it_is() {
        for version in [MIGRATIONS.len() as i64 + 1, -1] {
            let dir = tempfile::tempdir().unwrap();
            let live = dir.path().join("live.db");
            let newer = Store::open(&live).unwrap();
            newer
                .db()
                .pragma_update(None, "user_version", version)
                .unwrap();
            // Copied while open: closing it would empty the `-wal`.
            let files = ["", "-wal"].map(|end| dir.path().join(format!("canvas.db{end}")));
            std::fs::copy(&live, &files[0]).unwrap();
            std::fs::copy(dir.path().join("live.db-wal"), &files[1]).unwrap();
            let bytes = || files.each_ref().map(|f| std::fs::read(f).unwrap());
            let before = bytes();
            assert!(!before[1].is_empty(), "the upgrade is in the -wal");

            let Err(err) = Store::open(&files[0]) else {
                panic!("schema {version} must not open");
            };
            let said = format!("newer Clerse (schema {version}, this version knows 1)");
            assert!(err.to_string().contains(&said), "{err}");
            assert!(bytes() == before, "the files changed");
        }
    }

    #[test]
    fn a_migration_that_leaves_a_dangling_key_is_refused_and_not_recorded() {
        // Migrations run with foreign keys off; each checks them before it commits.
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("m.db")).unwrap();
        let bad =
            "INSERT INTO nodes (project_id, role, status, content_json, created_at, updated_at)
                   VALUES (42, 'user', 'done', '{}', 1, 1);";
        let err = migrate(&conn, &[MIGRATIONS[0], bad]).unwrap_err();
        assert!(err.to_string().contains("nodes"), "{err}");
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, 1, "the bad migration rolled back");
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM nodes", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
        // A dangling key that was there before a migration is not that migration's fault.
        conn.execute_batch(bad).unwrap();
        migrate(&conn, &[MIGRATIONS[0], "SELECT 1;"]).unwrap();
        // Review fix 6+7: the same number of dangling keys, but not the same ones (one mended,
        // one made) is still refused, and the error names the new one.
        let swap = "DELETE FROM nodes WHERE project_id = 42;
             INSERT INTO nodes (id, project_id, role, status, content_json, created_at, updated_at)
                    VALUES (7, 43, 'user', 'done', '{}', 1, 1);";
        let err = migrate(&conn, &[MIGRATIONS[0], "SELECT 1;", swap]).unwrap_err();
        assert!(err.to_string().contains("nodes row 7 -> projects"), "{err}");
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, 2, "the swap rolled back");
        // `Store::open` turns foreign keys back on once the migrations ran.
        let s = Store::open(&dir.path().join("fresh.db")).unwrap();
        let fk: i64 = s
            .db()
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1);
    }
}
