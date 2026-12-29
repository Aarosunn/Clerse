use super::DbResult;
use super::erased_plans::empty_log;
use super::settings::set_setting_on;
use rusqlite::Connection;
use serde_json::json;

const MARK: &str = "old_words_gone";

pub(crate) fn is_the_mark_of_old_words(key: &str) -> bool {
    key == MARK
}

pub(super) fn are_gone(db: &Connection) -> DbResult<bool> {
    let marked = "SELECT EXISTS (SELECT 1 FROM settings WHERE scope = 'global' AND key = ?1)";
    db.query_row(marked, [MARK], |r| r.get(0))
}

pub(super) fn clear_once(db: &Connection, is_new: bool) {
    if let Err(e) = clear_unless_gone(db, is_new) {
        eprintln!(
            "clerse-daemon: words of deleted chats may still be in the database, the next start \
             tries again: {e}"
        );
    }
}

fn clear_unless_gone(db: &Connection, is_new: bool) -> DbResult<()> {
    if are_gone(db)? {
        return Ok(());
    }
    if !is_new {
        crate::log::tell_starter("Cleaning up your canvases once");
    }
    let rewritten = db.execute_batch("VACUUM");
    let log_emptied = empty_log(db);
    rewritten.and(log_emptied)?;
    set_setting_on(db, "global", MARK, &json!(true))
}

#[cfg(test)]
mod tests {
    use super::super::Store;
    use super::super::schema::{MIGRATIONS, migrate};
    use super::*;
    use rusqlite::types::Value;
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    const WORD: &str = "Quittenbaum";
    const WRITE_MARK: &str = "INSERT INTO settings VALUES ('global', 'old_words_gone', 'true')";

    fn migrated(path: &Path) -> Connection {
        let db = Connection::open(path).unwrap();
        db.pragma_update(None, "secure_delete", "OFF").unwrap();
        db.pragma_update(None, "journal_mode", "WAL").unwrap();
        migrate(&db, MIGRATIONS).unwrap();
        db
    }

    fn database_of_v0_2_1_with_a_deleted_chat(dir: &Path) -> PathBuf {
        let path = dir.join("canvas.db");
        let db = Connection::open(&path).unwrap();
        db.pragma_update(None, "secure_delete", "OFF").unwrap();
        db.pragma_update(None, "journal_mode", "WAL").unwrap();
        migrate(&db, &MIGRATIONS[..3]).unwrap();
        db.execute_batch(include_str!("old/v0.2.1.sql")).unwrap();
        let add = "INSERT INTO nodes (id, project_id, parent_id, role, status, content_json,
                                      created_at, updated_at)
                   VALUES (?1, 2, ?2, 'user', 'done', ?3, 1, 1)";
        let text = json!({"text": WORD.repeat(200_000)}).to_string();
        db.execute(add, (9001, None::<i64>, &text)).unwrap();
        db.execute(add, (9002, 9001, &text)).unwrap();
        db.execute("DELETE FROM nodes WHERE id > 9000", []).unwrap();
        db.close().unwrap();
        assert!(has_the_word(&path));
        path
    }

    fn has_the_word(file: &Path) -> bool {
        let bytes = std::fs::read(file).unwrap();
        bytes.windows(WORD.len()).any(|at| at == WORD.as_bytes())
    }

    fn one(db: &Connection, sql: &str) -> i64 {
        db.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn marks(db: &Connection) -> i64 {
        one(
            db,
            "SELECT COUNT(*) FROM settings WHERE key = 'old_words_gone'",
        )
    }

    fn every_row(db: &Connection) -> BTreeMap<String, Vec<String>> {
        let tables = "SELECT name FROM sqlite_schema WHERE type = 'table'";
        let mut stmt = db.prepare(tables).unwrap();
        let tables = stmt.query_map([], |r| r.get(0)).unwrap();
        let rows_of = |table: String| {
            let mut stmt = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
            let columns = stmt.column_count();
            let row = |r: &rusqlite::Row| {
                let values = (0..columns).map(|i| r.get::<_, Value>(i));
                Ok(format!("{:?}", values.collect::<DbResult<Vec<_>>>()?))
            };
            let rows = stmt.query_map([], row).unwrap();
            let mut rows: Vec<String> = rows.map(Result::unwrap).collect();
            rows.sort();
            (table, rows)
        };
        tables.map(|table| rows_of(table.unwrap())).collect()
    }

    #[test]
    fn no_word_deleted_by_an_old_version_stays_and_every_row_does() {
        let dir = tempfile::tempdir().unwrap();
        let path = database_of_v0_2_1_with_a_deleted_chat(dir.path());
        let only_migrated = dir.path().join("only_migrated.db");
        std::fs::copy(&path, &only_migrated).unwrap();
        let only_migrated = migrated(&only_migrated);
        only_migrated.execute(WRITE_MARK, []).unwrap();

        let store = Store::open(&path).unwrap();
        assert!(!has_the_word(&path));
        assert!(!has_the_word(&store.log_file()));
        assert_eq!(every_row(&store.db()), every_row(&only_migrated));
        let dangling = "SELECT COUNT(*) FROM pragma_foreign_key_check";
        assert_eq!(one(&store.db(), dangling), 0);
    }

    #[test]
    fn a_second_start_does_not_clean_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = database_of_v0_2_1_with_a_deleted_chat(dir.path());
        let free_pages = |store: &Store| one(&store.db(), "PRAGMA freelist_count");
        let first = Store::open(&path).unwrap();
        assert_eq!(free_pages(&first), 0, "the first start cleaned");
        let long = json!("x".repeat(1_000_000));
        first.set_setting("global", "long", &long).unwrap();
        first.set_setting("global", "long", &json!("")).unwrap();
        let free = free_pages(&first);
        assert!(free > 200, "{free}");
        drop(first);
        assert_eq!(free_pages(&Store::open(&path).unwrap()), free);
    }

    #[test]
    fn a_start_while_another_program_reads_works_and_the_next_one_cleans() {
        let dir = tempfile::tempdir().unwrap();
        let path = database_of_v0_2_1_with_a_deleted_chat(dir.path());
        migrated(&path).close().unwrap();
        let reader = Connection::open(&path).unwrap();
        reader.execute_batch("BEGIN").unwrap();
        let projects = one(&reader, "SELECT COUNT(*) FROM projects");
        crate::log::take_said();

        let store = Store::open(&path).unwrap();
        assert_eq!(
            crate::log::take_said(),
            [
                "clerse-daemon: words of deleted chats may still be in the database, the next start \
              tries again: what was erased may still be in the database's log file: another program \
              is reading the database"
            ]
        );
        assert_eq!(marks(&store.db()), 0);
        assert_eq!(store.list_projects().unwrap().len() as i64, projects);
        drop(store);
        drop(reader);

        let store = Store::open(&path).unwrap();
        assert_eq!(crate::log::take_said(), [""; 0]);
        assert_eq!(marks(&store.db()), 1);
        assert!(!has_the_word(&path));
        assert!(!has_the_word(&store.log_file()));
    }

    #[test]
    fn the_words_count_as_gone_only_after_a_cleaning_that_worked() {
        let dir = tempfile::tempdir().unwrap();
        let path = database_of_v0_2_1_with_a_deleted_chat(dir.path());
        let db = migrated(&path);
        let mut log = path.into_os_string();
        log.push("-wal");
        let log_size = || std::fs::metadata(&log).unwrap().len();
        assert!(log_size() > 0);
        crate::log::take_said();

        let mut busy = db.prepare("SELECT 1 UNION ALL SELECT 2").unwrap();
        let mut rows = busy.query([]).unwrap();
        rows.next().unwrap();
        clear_once(&db, false);
        let said = crate::log::take_said();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("cannot VACUUM"), "{said:?}");
        assert!(!are_gone(&db).unwrap());
        assert_eq!(log_size(), 0, "the log is emptied all the same");
        drop(rows);

        clear_once(&db, false);
        assert_eq!(crate::log::take_said(), [""; 0]);
        assert!(are_gone(&db).unwrap());
    }
}
