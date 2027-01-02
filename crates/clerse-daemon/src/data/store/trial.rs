#![cfg(test)]
use super::Store;
use super::schema::MIGRATIONS;
use rusqlite::Connection;
use std::error::Error;
use std::io;
use std::path::{Path, PathBuf};

fn run(_path: &Path) -> Result<(), Box<dyn Error>> {
    Err("not built".into())
}

fn remove(_path: &Path) -> io::Result<()> {
    Ok(())
}

fn schema(_path: &Path) -> Option<i64> {
    None
}

fn on_a_copy(_path: &Path, _migrations: &[&str]) -> Result<(), Box<dyn Error>> {
    Err("not built".into())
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
