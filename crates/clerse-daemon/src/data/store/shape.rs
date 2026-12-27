use super::{DbResult, migrate};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};

type Shape = BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>;

fn shape(db: &Connection) -> DbResult<Shape> {
    let mut stmt = db.prepare(
        "SELECT t.name, 0, concat_ws(' ', c.name, c.type, c.\"notnull\", c.pk, c.dflt_value)
             FROM sqlite_schema t, pragma_table_xinfo(t.name) c WHERE t.type = 'table'
         UNION SELECT t.name, 0, concat_ws(' ', f.\"from\", '->', f.\"table\", f.\"to\")
             FROM sqlite_schema t, pragma_foreign_key_list(t.name) f WHERE t.type = 'table'
         UNION SELECT t.name, 1, concat_ws(' ', i.name, i.\"unique\", i.partial,
                 (SELECT group_concat(ifnull(x.name, '?')) FROM pragma_index_info(i.name) x))
             FROM sqlite_schema t, pragma_index_list(t.name) i WHERE t.type = 'table'",
    )?;
    let mut out = Shape::new();
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let (columns, indexes) = out.entry(r.get(0)?).or_default();
        let is_index: bool = r.get(1)?;
        if is_index { indexes } else { columns }.insert(r.get(2)?);
    }
    Ok(out)
}

pub(super) fn fits(db: &Connection, migrations: &[&str]) -> DbResult<bool> {
    let made = Connection::open_in_memory()?;
    migrate(&made, migrations)?;
    let has = shape(db)?;
    Ok(shape(&made)?.iter().all(|(table, (columns, indexes))| {
        has.get(table)
            .is_some_and(|(c, i)| c == columns && indexes.is_subset(i))
    }))
}

pub(super) fn put_aside(conn: Connection, path: &Path) -> DbResult<PathBuf> {
    let moved = || -> Result<PathBuf, Box<dyn std::error::Error>> {
        let busy: bool = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
        if busy {
            return Err("another program is using it".into());
        }
        conn.close().map_err(|(_, e)| e)?;
        let name = |n: usize| {
            let mut name = path.as_os_str().to_owned();
            name.push(match n {
                1 => ".old".to_owned(),
                n => format!(".old.{n}"),
            });
            PathBuf::from(name)
        };
        let mut n = 1;
        while name(n).try_exists()? {
            n += 1;
        }
        fs::rename(path, name(n))?;
        let mut new = OpenOptions::new();
        new.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o600);
        new.open(path)?;
        if let Some(dir) = path.parent() {
            File::open(dir)?.sync_all()?;
        }
        Ok(name(n))
    };
    moved().map_err(|e| {
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN),
            Some(format!(
                "{} was made by a development version of Clerse 0.2.0 and could not be put aside: \
                 {e}. It was left where it is.",
                path.display()
            )),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::super::{MIGRATIONS, Store};
    use super::*;

    const FIRST: &str = include_str!("old/v0.2.0-dev.sql");

    const RELEASED: [Option<u64>; MIGRATIONS.len()] = [
        Some(0xa502_1ab1_0544_76ae),
        Some(0x7d17_caf0_1286_bdaf),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    ];

    /// FNV-1a: std's hasher may change between releases (std's `DefaultHasher` docs).
    fn checksum(text: &str) -> u64 {
        text.bytes().fold(0xcbf2_9ce4_8422_2325, |sum, b| {
            (sum ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
    }

    #[test]
    fn a_released_migration_never_changes() {
        assert_eq!(checksum("a"), 0xaf63_dc4c_8601_ec8c, "FNV-1a itself");
        for (i, (text, released)) in MIGRATIONS.iter().zip(RELEASED).enumerate() {
            let (n, now) = (i + 1, checksum(text));
            assert!(
                released.is_none_or(|sum| sum == now),
                "migration {n} was released and has changed (it is {now:#x} now): put it back and \
                 add another migration"
            );
        }
    }

    fn files(path: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn workspaces(path: &Path) -> i64 {
        let db = Connection::open(path).unwrap();
        db.query_row("SELECT COUNT(*) FROM projects", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn a_database_of_a_development_build_is_put_aside_whole() {
        let line = |l: &&str| !l.contains("made_from");
        let before_last: Vec<&str> = MIGRATIONS[0].lines().filter(line).collect();
        let before_last = before_last.join("\n");
        assert_ne!(before_last, MIGRATIONS[0]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canvas.db");
        for (old, kept) in [(FIRST, "canvas.db.old"), (&before_last, "canvas.db.old.2")] {
            fs::remove_file(&path).ok();
            let live = dir.path().join("live");
            fs::create_dir(&live).unwrap();
            let db = Connection::open(live.join("db")).unwrap();
            db.pragma_update(None, "journal_mode", "WAL").unwrap();
            migrate(&db, &[old]).unwrap();
            let add = "INSERT INTO projects (path, name, created_at) VALUES ('/a', 'a', 1)";
            db.execute(add, []).unwrap();
            fs::copy(live.join("db"), &path).unwrap();
            fs::copy(live.join("db-wal"), dir.path().join("canvas.db-wal")).unwrap();
            drop(db);
            fs::remove_dir_all(&live).unwrap();

            let store = Store::open(&path).unwrap();
            let kept = dir.path().join(kept);
            assert_eq!(store.put_aside(), Some(kept.clone()));
            assert_eq!(store.put_aside(), None, "told once");
            assert_eq!(store.list_projects().unwrap(), []);
            drop(store);
            assert_eq!(workspaces(&kept), 1);
            assert_eq!(Store::open(&path).unwrap().put_aside(), None);
        }
        assert_eq!(
            files(&path),
            ["canvas.db", "canvas.db.old", "canvas.db.old.2"]
        );
    }

    #[test]
    fn a_good_database_stays_where_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canvas.db");
        fs::write(&path, "").unwrap();
        let store = Store::open(&path).unwrap();
        assert_eq!(store.put_aside(), None);
        store.add_project("/a", "a").unwrap();
        let looked = "CREATE INDEX mine ON nodes(status); CREATE TABLE notes (x); ANALYZE;";
        store.db().execute_batch(looked).unwrap();
        drop(store);
        let words = MIGRATIONS[0]
            .replace("    ", " ")
            .replace(" -- ", " -- so: ");
        assert_ne!(words, MIGRATIONS[0]);
        let next = "ALTER TABLE nodes ADD COLUMN later INTEGER NOT NULL DEFAULT 0;";
        let now: Vec<&str> = [words.as_str()]
            .into_iter()
            .chain(MIGRATIONS[1..].iter().copied())
            .collect();
        let later: Vec<&str> = now.iter().copied().chain([next]).collect();
        for migrations in [&now, &later, &later] {
            let store = Store::open_with(&path, migrations).unwrap();
            assert_eq!(store.put_aside(), None);
            assert_eq!(store.list_projects().unwrap().len(), 1);
        }
    }
}
