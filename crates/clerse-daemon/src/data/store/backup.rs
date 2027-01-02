use super::DbResult;
use rusqlite::Connection;
use rusqlite::backup::{Backup, StepResult};
use std::error::Error;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};

pub(super) fn before_migration(conn: &Connection, path: &Path, version: usize) -> DbResult<()> {
    let tmp = beside(path, &format!(".v{version}.bak.tmp"));
    write(conn, &tmp)
        .and_then(|()| keep(&tmp, path, version))
        .map_err(|e| {
            let _ = fs::remove_file(&tmp);
            rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN),
                Some(format!(
                    "Clerse could not copy {} before upgrading it, so it was not upgraded: {e}. If \
                     the disk is full, make room, then try again.",
                    path.display()
                )),
            )
        })
}

pub(super) fn beside(path: &Path, end: &str) -> PathBuf {
    let mut p = path.to_owned().into_os_string();
    p.push(end);
    p.into()
}

pub(super) fn write(conn: &Connection, tmp: &Path) -> Result<(), Box<dyn Error>> {
    match fs::remove_file(tmp) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let mut new = OpenOptions::new();
    new.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o600);
    let file = new.open(tmp)?;
    let mut copy = Connection::open(tmp)?;
    if Backup::new(conn, &mut copy)?.step(-1)? != StepResult::Done {
        return Err("another program is using it".into());
    }
    copy.close().map_err(|(_, e)| e)?;
    file.sync_all()?;
    Ok(())
}

pub(super) fn newest(path: &Path, known: usize) -> Option<PathBuf> {
    let of = |v| {
        let copies = (1..).map(move |n| named(path, v, n));
        copies.take_while(|c| c.exists()).last()
    };
    (1..=known).rev().find_map(of)
}

fn named(path: &Path, version: usize, n: usize) -> PathBuf {
    let n = match n {
        1 => String::new(),
        n => format!(".{n}"),
    };
    beside(path, &format!(".v{version}{n}.bak"))
}

fn keep(tmp: &Path, path: &Path, version: usize) -> Result<(), Box<dyn Error>> {
    let mut last: Option<PathBuf> = None;
    let mut n = 1;
    let name = loop {
        let name = named(path, version, n);
        if !name.try_exists()? {
            break name;
        }
        last = Some(name);
        n += 1;
    };
    if let Some(last) = last
        && same_bytes(tmp, &last)?
    {
        fs::remove_file(tmp)?;
        return Ok(());
    }
    fs::rename(tmp, &name)?;
    if let Some(dir) = path.parent() {
        File::open(dir)?.sync_all()?;
    }
    Ok(())
}

fn same_bytes(a: &Path, b: &Path) -> io::Result<bool> {
    if fs::metadata(a)?.len() != fs::metadata(b)?.len() {
        return Ok(false);
    }
    let (mut a, mut b) = (
        BufReader::new(File::open(a)?),
        BufReader::new(File::open(b)?),
    );
    loop {
        let (x, y) = (a.fill_buf()?, b.fill_buf()?);
        let n = x.len().min(y.len());
        if x[..n] != y[..n] {
            return Ok(false);
        }
        if n == 0 {
            return Ok(true);
        }
        a.consume(n);
        b.consume(n);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{MIGRATIONS, Store, schema_version};
    use super::*;

    const NEXT: &str = "CREATE TABLE later (x);";
    const BROKEN: &str = "CREATE TABLE later (x); SELECT * FROM nowhere;";
    const NOW: usize = MIGRATIONS.len();

    fn and(next: &'static str) -> Vec<&'static str> {
        MIGRATIONS.iter().copied().chain([next]).collect()
    }

    fn copy(name: &str) -> String {
        format!("canvas.db.v{NOW}{name}.bak")
    }

    fn copies(dir: &Path) -> Vec<(String, i64, i64)> {
        let mut out: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .filter(|f| f.contains(".v"))
            .map(|f| {
                let db = Connection::open(dir.join(&f)).unwrap();
                let projects = db
                    .query_row("SELECT COUNT(*) FROM projects", [], |r| r.get(0))
                    .unwrap();
                (f, schema_version(&db).unwrap(), projects)
            })
            .collect();
        out.sort();
        out
    }

    fn version_of(path: &Path) -> i64 {
        schema_version(&Connection::open(path).unwrap()).unwrap()
    }

    #[test]
    fn a_migration_copies_the_database_first_with_what_is_only_in_the_wal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canvas.db");
        let old = Store::open(&path).unwrap();
        old.add_project("/p", "p").unwrap();
        let wal = fs::metadata(beside(&path, "-wal")).unwrap().len();
        assert!(wal > 0, "the project is in the -wal");

        let s = Store::open_with(&path, &and(NEXT)).unwrap();
        assert_eq!(schema_version(&s.db()).unwrap(), NOW as i64 + 1);
        assert_eq!(copies(dir.path()), [(copy(""), NOW as i64, 1)]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let bak = fs::metadata(dir.path().join(copy(""))).unwrap();
            assert_eq!(bak.permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn a_new_or_up_to_date_database_is_not_copied() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canvas.db");
        for _ in ["new", "up to date"] {
            Store::open_with(&path, &and(NEXT)).unwrap();
            assert_eq!(copies(dir.path()), []);
        }
    }

    #[test]
    fn a_later_copy_never_replaces_the_first_and_a_retry_adds_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canvas.db");
        let add = |name: &str| {
            let s = Store::open(&path).unwrap();
            s.add_project(&format!("/{name}"), name).unwrap();
        };
        add("a");
        for _ in ["first try", "the same again"] {
            assert!(Store::open_with(&path, &and(BROKEN)).is_err());
            assert_eq!(version_of(&path), NOW as i64);
            assert_eq!(copies(dir.path()), [(copy(""), NOW as i64, 1)]);
        }
        add("b");
        Store::open_with(&path, &and(NEXT)).unwrap();
        assert_eq!(
            copies(dir.path()),
            [(copy(".2"), NOW as i64, 2), (copy(""), NOW as i64, 1)]
        );
    }

    #[test]
    fn the_older_version_names_the_last_copy_it_can_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canvas.db");
        drop(Store::open_with(&path, &and(NEXT)).unwrap());
        let refused = || match Store::open(&path) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("newer data was opened"),
        };
        assert!(!refused().contains(".bak"), "{}", refused());
        let newer = format!("canvas.db.v{}.bak", NOW + 1);
        for name in [copy(""), copy(".2"), newer] {
            fs::write(dir.path().join(name), "").unwrap();
        }
        let said = refused();
        let last = format!("copy {} to canvas.db.", copy(".2"));
        assert!(said.contains(&last), "{said}");
        assert!(said.contains(dir.path().to_str().unwrap()), "{said}");
    }

    #[test]
    fn a_copy_that_fails_stops_the_migration() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canvas.db");
        drop(Store::open(&path).unwrap());
        fs::create_dir(dir.path().join(format!("{}.tmp", copy("")))).unwrap();
        let Err(err) = Store::open_with(&path, &and(NEXT)) else {
            panic!("must not migrate without a copy");
        };
        assert!(err.to_string().contains("it was not upgraded"), "{err}");
        assert_eq!(version_of(&path), NOW as i64);
    }
}
