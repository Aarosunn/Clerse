use crate::App;
use crate::errors::{bad_request, internal};
use crate::features::projects::{FOLDER_WAIT, folder_at};
use clerse_protocol::{Dir, DirEntry, RpcError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_ENTRIES: usize = 2_000;
const MAX_TIME: Duration = Duration::from_secs(2);

pub(crate) async fn list(
    app: &Arc<App>,
    path: Option<String>,
    hidden: bool,
) -> Result<Dir, RpcError> {
    let path = match path {
        Some(path) if Path::new(&path).is_absolute() => path,
        Some(_) => return Err(bad_request("path must be absolute")),
        None => {
            let dirs = directories::BaseDirs::new();
            let home = dirs.and_then(|dirs| Some(dirs.home_dir().to_str()?.to_owned()));
            home.ok_or_else(|| bad_request("this user has no home folder"))?
        }
    };
    let looking = app.far.looking.clone();
    let look = move || {
        let (real, _) = folder_at(&looking, &path)?;
        let at = PathBuf::from(&real);
        let read = looking.run(Path::new(&real), FOLDER_WAIT, move |_| {
            entries(&at, hidden, MAX_TIME)
        });
        let read = read
            .ok_or_else(|| bad_request(format!("{path} does not answer: is its drive connected?")));
        let (entries, truncated) = read?.map_err(|e| bad_request(format!("{path}: {e}")))?;
        let parent = Path::new(&real).parent().and_then(Path::to_str);
        Ok(Dir {
            parent: parent.map(str::to_owned),
            path: real,
            entries,
            truncated,
        })
    };
    tokio::task::spawn_blocking(look).await.map_err(internal)?
}

fn entries(at: &Path, hidden: bool, most: Duration) -> io::Result<(Vec<DirEntry>, bool)> {
    let end = Instant::now() + most;
    let (mut found, mut truncated) = (vec![], false);
    for entry in std::fs::read_dir(at)? {
        if Instant::now() >= end {
            truncated = true;
            break;
        }
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            truncated = true;
            continue;
        };
        if !hidden && name.starts_with('.') {
            continue;
        }
        let is_link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
        let is_dir = match is_link {
            true => std::fs::metadata(entry.path()).is_ok_and(|to| to.is_dir()),
            false => entry.file_type().is_ok_and(|kind| kind.is_dir()),
        };
        found.push(DirEntry {
            name,
            is_dir,
            is_link,
        });
        if found.len() == 2 * MAX_ENTRIES {
            truncated = true;
            keep_first(&mut found);
        }
    }
    truncated |= found.len() > MAX_ENTRIES;
    keep_first(&mut found);
    Ok((found, truncated))
}

fn keep_first(found: &mut Vec<DirEntry>) {
    found.sort_unstable_by(|a, b| (!a.is_dir, &a.name).cmp(&(!b.is_dir, &b.name)));
    found.truncate(MAX_ENTRIES);
}
