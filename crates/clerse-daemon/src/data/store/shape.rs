use super::DbResult;
use super::schema::migrate;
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
    use rusqlite::types::Value;

    const FIRST: &str = include_str!("old/v0.2.0-dev.sql");
    const ROWS_OF_V0_2_1: &str = include_str!("old/v0.2.1.sql");

    const LOCKED_FOR: &str = "0.2.6";
    const RELEASED: [Option<u64>; MIGRATIONS.len()] = [
        Some(0xa502_1ab1_0544_76ae),
        Some(0x7d17_caf0_1286_bdaf),
        Some(0xaac4_078c_9818_08b4),
        Some(0x216d_8a68_9f5f_ab00),
        Some(0x43b9_7268_585e_8250),
        Some(0x43a5_df17_1a8a_cbb9),
        Some(0x116d_2ca6_189b_7eb5),
        Some(0x865d_fb65_6d8a_35ff),
        Some(0x2cf3_6d5b_4c61_86f1),
        Some(0x9a8d_332d_aab1_7701),
        Some(0x23c2_2e15_b590_be0f),
        Some(0x5968_7b1c_32ed_23c2),
        Some(0x0a36_d65c_1248_804d),
        Some(0xd643_8341_58ff_d75e),
        Some(0x32fe_b508_3fb8_fd94),
        Some(0xa9c1_45fd_6c99_3794),
        Some(0xb557_dcb6_146b_b1f2),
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

    #[test]
    fn a_new_version_locks_its_migrations() {
        assert_eq!(
            LOCKED_FOR,
            env!("CARGO_PKG_VERSION"),
            "the version is another one now: run dev/packaging/freeze.py"
        );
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

    fn keys(db: &Connection) -> BTreeMap<String, String> {
        let sql = "SELECT t.name, group_concat(c.name) FROM sqlite_schema t, pragma_table_info(t.name) c
                   WHERE t.type = 'table' AND t.name NOT LIKE 'sqlite_%' AND c.pk > 0 GROUP BY t.name";
        let mut stmt = db.prepare(sql).unwrap();
        let all = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        all.map(Result::unwrap).collect()
    }

    type Cells = BTreeMap<(String, String, String), Value>;

    fn cells(db: &Connection, keys: &BTreeMap<String, String>) -> Cells {
        let mut all = Cells::new();
        for (table, key) in keys {
            let sql = format!("SELECT json_array({key}), * FROM {table}");
            let mut stmt = db.prepare(&sql).unwrap();
            let names: Vec<String> = stmt.column_names().map(Into::into).collect();
            let mut rows = stmt.query([]).unwrap();
            while let Some(r) = rows.next().unwrap() {
                let row: String = r.get(0).unwrap();
                for (i, column) in names.iter().enumerate().skip(1) {
                    let at = (table.clone(), column.clone(), row.clone());
                    all.insert(at, r.get(i).unwrap());
                }
            }
        }
        all
    }

    fn assert_a_lost_or_swapped_column_would_show(db: &Connection, cells: &Cells) {
        let mut columns: BTreeMap<(&str, &str), Vec<&Value>> = BTreeMap::new();
        for ((table, column, _), value) in cells {
            columns.entry((table, column)).or_default().push(value);
        }
        let tables: BTreeSet<&str> = columns.keys().map(|(table, _)| *table).collect();
        assert_eq!(tables.len(), 17, "tables with a row: {tables:?}");
        for ((table, column), values) in &columns {
            let sql =
                "SELECT ifnull(dflt_value, 'NULL') FROM pragma_table_info(?1) WHERE name = ?2";
            let unset: String = db.query_row(sql, [table, column], |r| r.get(0)).unwrap();
            let sql =
                format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE {column} IS NOT ({unset}))");
            let is_set: bool = db.query_row(&sql, [], |r| r.get(0)).unwrap();
            assert!(is_set, "{table}.{column} is {unset} in every row");
            let twin = (columns.iter())
                .find(|((t, c), v)| t == table && c != column && *v == values)
                .map(|((_, c), _)| c);
            assert_eq!(twin, None, "{table}.{column} has the same values");
        }
    }

    #[test]
    fn a_database_of_v0_2_1_keeps_every_value() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canvas.db");
        let db = Connection::open(&path).unwrap();
        migrate(&db, &MIGRATIONS[..3]).unwrap();
        db.pragma_update(None, "foreign_keys", "ON").unwrap();
        db.execute_batch(&format!(
            "BEGIN; PRAGMA defer_foreign_keys = ON; {ROWS_OF_V0_2_1} COMMIT;"
        ))
        .unwrap();
        let keys = keys(&db);
        let mut before = cells(&db, &keys);
        assert_a_lost_or_swapped_column_would_show(&db, &before);
        let moved = r#"["project:2","folder_claude"]"#;
        let mut old =
            |column: &str| before.remove(&("settings".into(), column.into(), moved.into()));
        let [scope, key, answer] = ["scope", "key", "value_json"].map(&mut old);
        assert_eq!(scope, Some(Value::Text("project:2".into())));
        assert_eq!(key, Some(Value::Text("folder_claude".into())));
        drop(db);

        let store = Store::open(&path).unwrap();
        assert_eq!(store.put_aside(), None);
        let after = cells(&store.db(), &keys);
        let lost: Vec<String> = (before.iter())
            .filter(|(at, was)| after.get(at) != Some(was))
            .map(|(at, was)| {
                let (table, column, row) = at;
                let now = after.get(at).map_or("gone".into(), |v| format!("{v:?}"));
                format!("{table}.{column}, row {row}: was {was:?}, is {now}")
            })
            .collect();
        assert!(
            lost.is_empty(),
            "a migration loses what a user of v0.2.1 has. Keep it; if it moved, take it out of \
             `before` and check it at its new place:\n{}",
            lost.join("\n")
        );
        let answers = "SELECT path, driver, answer_json FROM folder_answers";
        let row = |r: &rusqlite::Row| Ok((r.get(0)?, r.get(1)?, r.get(2)?));
        let there: (String, String, Value) = store.db().query_row(answers, [], row).unwrap();
        let (path, driver, now) = there;
        assert_eq!((&*path, &*driver), ("/work/one", "claude"));
        assert_eq!(Some(now), answer, "to the byte");
    }
}
