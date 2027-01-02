use super::reach::{Found, NoFile};
use super::rights::Rights;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use clerse_protocol::{FilePiece, FileRead, Piece};
use rustix::fs::{AtFlags, Mode, OFlags, openat, renameat, unlinkat};
use rustix::io::Errno;
use sha2::{Digest, Sha256};
use std::fs::{File, Metadata};
use std::io::{self, Write};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const MAX_READ: u64 = 20 * 1024 * 1024;
pub(super) const MAX_SAVED: u64 = 1024 * 1024;

pub(crate) struct Part {
    pub(crate) from: u64,
    pub(crate) most: u32,
    pub(crate) mark: Option<String>,
    pub(crate) unless: Option<String>,
}

struct State {
    mark: String,
    bytes: u64,
    whole: Option<Vec<u8>>,
}

impl State {
    fn of(file: &File) -> Result<Self, NoFile> {
        let meta = file.metadata()?;
        let bytes = meta.len();
        if bytes > MAX_READ {
            return Err(NoFile::Bad(format!(
                "the file has {bytes} bytes, and at most {MAX_READ} can be read from here"
            )));
        }
        let whole = (bytes <= MAX_SAVED).then(|| bytes_at(file, 0, bytes));
        let whole = whole.transpose()?;
        if stamp(&file.metadata()?) != stamp(&meta) {
            return Err(NoFile::Changed);
        }
        Ok(Self {
            mark: mark(&meta, whole.as_deref()),
            bytes,
            whole,
        })
    }
}

fn stamp(meta: &Metadata) -> [i64; 6] {
    let (id, bytes) = (meta.ino().cast_signed(), meta.len().cast_signed());
    let (written, changed) = (meta.mtime(), meta.ctime());
    [
        id,
        bytes,
        written,
        meta.mtime_nsec(),
        changed,
        meta.ctime_nsec(),
    ]
}

/// A clock of the file system is too coarse to tell two quick changes apart, so what can be saved is
/// known by its content too.
fn mark(meta: &Metadata, whole: Option<&[u8]>) -> String {
    let mut sum = Sha256::new();
    for n in stamp(meta) {
        sum.update(n.to_le_bytes());
    }
    sum.update(whole.unwrap_or_default());
    format!("{:x}", sum.finalize())
}

fn bytes_at(file: &File, from: u64, bytes: u64) -> Result<Vec<u8>, NoFile> {
    let mut read = vec![0; bytes as usize];
    match file.read_exact_at(&mut read, from) {
        Ok(()) => Ok(read),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Err(NoFile::Changed),
        Err(e) => Err(e.into()),
    }
}

pub(super) fn read(found: &Found, part: &Part) -> Result<FileRead, NoFile> {
    let file = found.open(OFlags::RDONLY)?;
    let state = State::of(&file)?;
    if part.unless.as_ref() == Some(&state.mark) {
        return Ok(FileRead::Same { same: true });
    }
    if part.mark.as_ref().is_some_and(|mark| *mark != state.mark) {
        return Err(NoFile::Changed);
    }
    let (from, bytes) = (part.from, state.bytes);
    if from > bytes {
        return Err(NoFile::Bad(format!("from: the file has {bytes} bytes")));
    }
    let until = bytes.min(from + u64::from(part.most));
    let data = match &state.whole {
        Some(whole) => STANDARD.encode(&whole[from as usize..until as usize]),
        None => {
            let read = bytes_at(&file, from, until - from)?;
            if mark(&file.metadata()?, None) != state.mark {
                return Err(NoFile::Changed);
            }
            STANDARD.encode(read)
        }
    };
    Ok(FileRead::Piece(FilePiece {
        path: found.path.to_string_lossy().into_owned(),
        mark: state.mark,
        piece: Piece { bytes, from, data },
    }))
}

struct Beside<'a> {
    folder: &'a File,
    name: String,
    file: File,
}

impl<'a> Beside<'a> {
    fn of(found: &'a Found) -> Result<Self, NoFile> {
        static MADE: AtomicU64 = AtomicU64::new(0);
        let how = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW;
        loop {
            let nth = MADE.fetch_add(1, Ordering::Relaxed);
            let name = format!(".clerse-{}-{nth}", std::process::id());
            let (how, mode) = (how | OFlags::CLOEXEC, Mode::RUSR | Mode::WUSR);
            match openat(&found.folder, &name, how, mode) {
                Ok(file) => {
                    return Ok(Self {
                        folder: &found.folder,
                        name,
                        file: file.into(),
                    });
                }
                Err(Errno::EXIST) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

impl Drop for Beside<'_> {
    fn drop(&mut self) {
        let _ = unlinkat(self.folder, &self.name, AtFlags::empty());
    }
}

pub(super) fn save(
    found: &Found,
    new: &[u8],
    shown: &str,
    is_late: &AtomicBool,
) -> Result<String, NoFile> {
    let rights_if_same = || {
        let file = found.open(OFlags::RDONLY)?;
        let state = State::of(&file)?;
        if state.mark != shown {
            return Err(NoFile::Changed);
        }
        match state.whole {
            Some(_) => Ok(Rights::of(&file)?),
            None => Err(NoFile::Bad(format!(
                "the file has over {MAX_SAVED} bytes, and cannot be saved from here"
            ))),
        }
    };
    let rights = rights_if_same()?;
    found.open(OFlags::WRONLY)?;
    let mut beside = Beside::of(found)?;
    beside.file.write_all(new)?;
    rights.give(&beside.file)?;
    beside.file.sync_all()?;
    if rights_if_same()? != rights {
        return Err(NoFile::Changed);
    }
    if is_late.load(Ordering::Relaxed) {
        return Err(NoFile::Silent);
    }
    renameat(&found.folder, &beside.name, &found.folder, &found.name)?;
    Ok(mark(&beside.file.metadata()?, Some(new)))
}
