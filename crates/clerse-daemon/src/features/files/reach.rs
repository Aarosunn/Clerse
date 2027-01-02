//! Which file a window on another machine may have read and saved (REMOTE.md §7). Each folder on the way
//! is opened from the one before and no link is followed unseen, so what was looked at is what is used.

use crate::App;
use crate::errors::{bad_request, internal, not_found};
use crate::features::{accounts, copies};
use clerse_protocol::{ErrorCode, ProjectId, RpcError};
use rustix::fs::{AtFlags, FileType, Mode, OFlags, openat, readlinkat, statat};
use rustix::io::Errno;
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const COPIES_HOLD: Duration = Duration::from_secs(10);
/// Linux follows as many links in one path: path_resolution(7).
const MAX_LINKS: usize = 40;

#[cfg(target_os = "linux")]
const ENTER: OFlags = OFlags::PATH;
#[cfg(not(target_os = "linux"))]
const ENTER: OFlags = OFlags::RDONLY;

#[derive(Debug)]
pub(crate) enum NoFile {
    Refused,
    Gone,
    Changed,
    Silent,
    Bad(String),
    Failed(io::Error),
}

impl From<io::Error> for NoFile {
    fn from(e: io::Error) -> Self {
        match e.raw_os_error().map(Errno::from_raw_os_error) {
            Some(Errno::NOENT) => Self::Gone,
            Some(Errno::LOOP | Errno::NOTDIR) => Self::Refused,
            _ => Self::Failed(e),
        }
    }
}

impl From<Errno> for NoFile {
    fn from(e: Errno) -> Self {
        io::Error::from(e).into()
    }
}

impl From<NoFile> for RpcError {
    fn from(no: NoFile) -> Self {
        match no {
            NoFile::Refused => RpcError::new(
                ErrorCode::NotAllowed,
                "Clerse may not open that file from here.",
            ),
            NoFile::Gone => not_found("the file is gone"),
            NoFile::Changed => RpcError::new(
                ErrorCode::Conflict,
                "the file changed since it was shown: read it again",
            ),
            NoFile::Silent => {
                internal("the file's folder does not answer: is its drive connected?")
            }
            NoFile::Bad(why) => bad_request(why),
            NoFile::Failed(e) => internal(format!("the file could not be opened or saved: {e}")),
        }
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Allowed {
    pub(super) folder: PathBuf,
    rest: PathBuf,
    only_this_file: bool,
}

pub(super) async fn allowed(
    app: &Arc<App>,
    project_id: ProjectId,
    path: &str,
) -> Result<Allowed, RpcError> {
    if path.is_empty() || path.contains('\0') {
        return Err(bad_request("path: a file's path is needed"));
    }
    let project = (app.store.get_project(project_id).map_err(internal)?)
        .ok_or_else(|| not_found(format!("no project {project_id}")))?;
    let own = PathBuf::from(project.path);
    let full = own.join(path);
    let repos = app.store.repos_in(project_id).map_err(internal)?;
    let repos = repos.into_iter().flat_map(|(_, repos)| repos);
    let folders = repos.map(PathBuf::from).chain([own.clone()]);
    if let Some(allowed) = below(folders, &full) {
        return Ok(allowed);
    }
    let cards = app.store.paths_on_cards(project_id).map_err(internal)?;
    if cards.iter().any(|card| own.join(card) == full)
        && let (Some(folder), Some(name)) = (full.parent(), full.file_name())
    {
        return Ok(Allowed {
            folder: folder.to_owned(),
            rest: name.into(),
            only_this_file: true,
        });
    }
    let copies = copies_of(app, project_id, &full).await?;
    below(copies, &full).ok_or_else(|| NoFile::Refused.into())
}

fn below(folders: impl IntoIterator<Item = PathBuf>, full: &Path) -> Option<Allowed> {
    let holding = folders.into_iter().filter_map(|folder| {
        let rest = full.strip_prefix(&folder).ok()?.to_owned();
        Some(Allowed {
            folder,
            rest,
            only_this_file: false,
        })
    });
    holding.min_by_key(|allowed| allowed.folder.components().count())
}

async fn copies_of(
    app: &Arc<App>,
    project: ProjectId,
    full: &Path,
) -> Result<Vec<PathBuf>, RpcError> {
    let known = || crate::in_time::lock(&app.far.copies);
    if let Some((read, copies)) = known().get(&project)
        && read.elapsed() < COPIES_HOLD
        && copies.iter().any(|copy| full.starts_with(copy))
    {
        return Ok(copies.clone());
    }
    let read = Instant::now();
    let copies = copies::folders(app, project).await?;
    known().insert(project, (read, copies.clone()));
    Ok(copies)
}

pub(super) fn never(app: &App) -> Result<Vec<PathBuf>, RpcError> {
    let mut never = accounts::login_folders(app)?;
    never.push(app.data_dir.clone());
    if let Some(dirs) = directories::BaseDirs::new() {
        never.extend(keys_in(dirs.home_dir()));
    }
    Ok(never)
}

fn keys_in(home: &Path) -> [PathBuf; 2] {
    [".ssh", ".gnupg"].map(|folder| home.join(folder))
}

type Identity = (u64, u64);

struct Walk {
    never: HashSet<Identity>,
}

enum Step {
    Up,
    Into(OsString),
}

pub(super) struct Found {
    pub(super) folder: File,
    pub(super) name: OsString,
    pub(super) path: PathBuf,
}

impl Allowed {
    pub(super) fn find(&self, never: &[PathBuf]) -> Result<Found, NoFile> {
        let walk = Walk::around(never)?;
        let mut folders = vec![walk.folder(&self.folder)?];
        let mut names: Vec<OsString> = vec![];
        let mut way = steps(&self.rest)?;
        let mut links = 0;
        while let (Some(step), Some(here)) = (way.pop(), folders.last()) {
            let Step::Into(name) = step else {
                names.pop().ok_or(NoFile::Refused)?;
                folders.pop();
                continue;
            };
            let there = statat(here, &name, AtFlags::SYMLINK_NOFOLLOW)?;
            match FileType::from_raw_mode(there.st_mode) {
                FileType::Directory => {
                    folders.push(walk.enter(here, &name)?);
                    names.push(name);
                }
                FileType::Symlink if !self.only_this_file && links < MAX_LINKS => {
                    links += 1;
                    let to = readlinkat(here, &name, vec![]).map_err(|e| match e {
                        Errno::INVAL => NoFile::Refused,
                        e => e.into(),
                    })?;
                    way.extend(steps(OsString::from_vec(to.into_bytes()).as_ref())?);
                }
                FileType::RegularFile if way.is_empty() => {
                    let inside: PathBuf = names.iter().chain([&name]).collect();
                    return Ok(Found {
                        folder: folders.pop().ok_or(NoFile::Refused)?,
                        name,
                        path: self.folder.join(inside),
                    });
                }
                FileType::RegularFile => return Err(NoFile::Gone),
                _ => return Err(NoFile::Refused),
            }
        }
        Err(NoFile::Refused)
    }
}

fn steps(path: &Path) -> Result<Vec<Step>, NoFile> {
    let step = |part: Component| match part {
        Component::CurDir => None,
        Component::ParentDir => Some(Ok(Step::Up)),
        Component::Normal(name) => Some(Ok(Step::Into(name.to_owned()))),
        Component::RootDir | Component::Prefix(_) => Some(Err(NoFile::Refused)),
    };
    path.components().rev().filter_map(step).collect()
}

impl Walk {
    fn around(never: &[PathBuf]) -> Result<Self, NoFile> {
        let identity = |path: &PathBuf| match std::fs::metadata(path) {
            Ok(there) => Some(Ok((there.dev(), there.ino()))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => Some(Err(NoFile::Failed(e))),
        };
        let never = never
            .iter()
            .filter_map(identity)
            .collect::<Result<_, _>>()?;
        Ok(Self { never })
    }

    fn folder(&self, path: &Path) -> Result<File, NoFile> {
        let top = ENTER | OFlags::DIRECTORY | OFlags::CLOEXEC;
        let mut at = File::from(rustix::fs::open("/", top, Mode::empty())?);
        for part in path.components() {
            match part {
                Component::RootDir => {}
                Component::Normal(name) => at = self.enter(&at, name)?,
                _ => return Err(NoFile::Refused),
            }
        }
        Ok(at)
    }

    fn enter(&self, from: &File, name: &OsStr) -> Result<File, NoFile> {
        let how = ENTER | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let folder = File::from(openat(from, name, how, Mode::empty())?);
        let there = folder.metadata()?;
        match self.never.contains(&(there.dev(), there.ino())) {
            true => Err(NoFile::Refused),
            false => Ok(folder),
        }
    }
}

impl Found {
    pub(super) fn open(&self, how: OFlags) -> Result<File, NoFile> {
        let how = how | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC;
        let file = File::from(openat(&self.folder, &self.name, how, Mode::empty())?);
        match file.metadata()?.is_file() {
            true => Ok(file),
            false => Err(NoFile::Refused),
        }
    }
}

#[cfg(test)]
mod tests;
