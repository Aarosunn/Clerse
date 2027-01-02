use super::schema::{MIGRATIONS, migrate_and, refuse_foreign, refuse_newer, schema_version};
use super::{DbResult, Store, backup, shape};
use rusqlite::{Connection, OpenFlags};
use std::error::Error;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::Duration;

const BUSY_WAIT: Duration = Duration::from_secs(5);

pub(crate) fn run(path: &Path) -> Result<(), Box<dyn Error>> {
    let tried = on_a_copy(path, MIGRATIONS);
    let removed = remove(path);
    tried.and(removed.map_err(Into::into))
}

pub(crate) fn remove(path: &Path) -> io::Result<()> {
    for end in ["", "-wal", "-shm", "-journal"] {
        match std::fs::remove_file(backup::beside(path, &format!(".try{end}"))) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn schema(path: &Path) -> Option<i64> {
    schema_version(&only_to_read(path).ok()?).ok()
}

pub(crate) fn newest_copy(path: &Path) -> Option<PathBuf> {
    backup::newest(path, MIGRATIONS.len())
}

pub(crate) fn was_killed_twice(path: &Path) -> bool {
    let last_two = "SELECT count(*) = 2 AND count(last_n) = 0
                    FROM (SELECT last_n FROM event_runs ORDER BY first_n DESC LIMIT 2)";
    let killed = only_to_read(path).and_then(|db| db.query_row(last_two, [], |r| r.get(0)));
    killed.unwrap_or(false)
}

fn only_to_read(path: &Path) -> DbResult<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(path, flags)?;
    db.busy_timeout(BUSY_WAIT)?;
    Ok(db)
}

fn on_a_copy(path: &Path, migrations: &[&str]) -> Result<(), Box<dyn Error>> {
    let copy = backup::beside(path, ".try");
    backup::write(&only_to_read(path)?, &copy)?;
    let db = Connection::open(&copy)?;
    refuse_foreign(&db, path)?;
    let version = refuse_newer(&db, path, migrations.len())?;
    if version > 0 && !shape::fits(&db, &migrations[..version])? {
        return Err("they were made by a development version".into());
    }
    migrate_and(&db, migrations, |_| Ok(()))?;
    drop(db);
    Store::open_with(&copy, migrations)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORD: &str = "what a chat said";

    fn old_database(dir: &Path, schema: usize) -> PathBuf {
        let path = dir.join("canvas.db");
        drop(Store::open_old(&path, schema).unwrap());
        std::fs::write(dir.join("daemon.log"), WORD).unwrap();
        path
    }

    fn names(dir: &Path) -> Vec<String> {
        let all = std::fs::read_dir(dir).unwrap();
        let all = all.map(|f| f.unwrap().file_name().into_string().unwrap());
        let mut all: Vec<_> = all.filter(|name| !name.ends_with("-shm")).collect();
        all.retain(|name| !name.ends_with("-wal"));
        all.sort();
        all
    }

    #[test]
    fn a_trial_upgrades_a_copy_and_leaves_everything_else() {
        let dir = tempfile::tempdir().unwrap();
        let path = old_database(dir.path(), 5);
        run(&path).unwrap();
        assert_eq!(schema(&path), Some(5));
        assert_eq!(names(dir.path()), ["canvas.db", "daemon.log"]);
        let log = std::fs::read_to_string(dir.path().join("daemon.log"));
        assert_eq!(log.unwrap(), WORD);
    }

    #[test]
    fn a_trial_that_fails_says_why_and_leaves_no_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = old_database(dir.path(), MIGRATIONS.len());
        let all: Vec<_> = (MIGRATIONS.iter().copied())
            .chain(["SELECT * FROM nowhere;"])
            .collect();
        let why = on_a_copy(&path, &all).unwrap_err().to_string();
        assert!(why.contains("nowhere"), "{why}");
        assert!(names(dir.path()).contains(&"canvas.db.try".into()));
        remove(&path).unwrap();
        let newer = format!("PRAGMA user_version = {}", MIGRATIONS.len() + 1);
        Connection::open(&path)
            .unwrap()
            .execute_batch(&newer)
            .unwrap();
        let why = run(&path).unwrap_err().to_string();
        assert!(why.contains("newer Clerse"), "{why}");
        assert_eq!(names(dir.path()), ["canvas.db", "daemon.log"]);
    }

    #[test]
    fn data_of_a_development_version_is_not_put_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = old_database(dir.path(), MIGRATIONS.len());
        let drops = "DROP TABLE event_changes";
        Connection::open(&path)
            .unwrap()
            .execute_batch(drops)
            .unwrap();
        assert!(run(&path).is_err());
        assert_eq!(names(dir.path()), ["canvas.db", "daemon.log"]);
    }
}
