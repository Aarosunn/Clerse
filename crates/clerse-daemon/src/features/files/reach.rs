//! Which file a window on another machine may have read and saved (REMOTE.md §7).

use rustix::fs::OFlags;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub(crate) enum NoFile {
    Refused,
    Gone,
    Changed,
    Silent,
    Bad(String),
    Failed(io::Error),
}

#[derive(Debug, PartialEq)]
pub(super) struct Allowed {
    pub(super) folder: PathBuf,
    rest: PathBuf,
}

fn below(folders: impl IntoIterator<Item = PathBuf>, full: &Path) -> Option<Allowed> {
    let folder = folders.into_iter().next()?;
    let rest = full.to_owned();
    Some(Allowed { folder, rest })
}

fn keys_in(home: &Path) -> [PathBuf; 2] {
    [".ssh", ".gnupg"].map(|folder| home.join(folder))
}

pub(super) struct Found {
    pub(super) path: PathBuf,
}

impl Allowed {
    pub(super) fn find(&self, _never: &[PathBuf]) -> Result<Found, NoFile> {
        Err(NoFile::Gone)
    }
}

impl Found {
    pub(super) fn open(&self, _how: OFlags) -> Result<File, NoFile> {
        Err(NoFile::Gone)
    }
}

#[cfg(test)]
mod tests;
