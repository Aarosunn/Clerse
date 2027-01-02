use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read as _, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use clerse_protocol::{View, ViewKind};

use super::lines;
use super::rights::Rights;
use crate::canvas::scene::CodeLang;
use crate::chat::attach::io_error_words;
use crate::markdown::{Parsed, parse_file};
use crate::state::Model;

const MAX_BYTES: u64 = 1024 * 1024;
const TOO_LARGE: &str = "the file is larger than 1 MiB";
const WOULD_BE_TOO_LARGE: &str = "the file would be larger than 1 MiB";
const NEVER_AT_REST: &str = "something else writes the file all the time";
const TRIES: usize = 5;

pub fn live_file(model: &Model, v: &View) -> Option<PathBuf> {
    let path = v.item.path.as_deref()?;
    if v.item.kind != ViewKind::File || CodeLang::of_path(path) != CodeLang::Markdown {
        return None;
    }
    let project = model.projects.iter().find(|p| p.id == v.project_id);
    let folder = project.map_or("", |p| &p.path);
    let path = Path::new(folder).join(path);
    model
        .on_this_disk(&path)
        .ok()
        .filter(|path| path.is_absolute())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stamp {
    len: u64,
    modified: SystemTime,
}

#[derive(Debug)]
pub struct Read<T> {
    pub stamp_if_read: Option<Stamp>,
    pub shows: Result<T, String>,
}

pub type Page = Read<Parsed>;

impl Stamp {
    fn of(meta: &Metadata) -> io::Result<Stamp> {
        Ok(Stamp {
            len: meta.len(),
            modified: meta.modified()?,
        })
    }
}

#[derive(Debug, PartialEq)]
struct Found {
    stamp: Stamp,
    rights: Rights,
}

impl Found {
    fn of(file: &Path, meta: &Metadata) -> io::Result<Found> {
        Ok(Found {
            stamp: Stamp::of(meta)?,
            rights: Rights::of(file, meta)?,
        })
    }
}

pub fn page_if_changed(path: &Path, seen: Option<Stamp>) -> Option<Page> {
    let text = text_if_changed(path, seen)?;
    Some(Page {
        stamp_if_read: text.stamp_if_read,
        shows: text.shows.map(|text| Parsed::of(text, parse_file)),
    })
}

pub fn text_if_changed(path: &Path, seen: Option<Stamp>) -> Option<Read<String>> {
    read_if_new(path, seen).unwrap_or_else(|e| {
        let why = match e.kind() {
            ErrorKind::NotFound => why(&e),
            _ => format!("the file could not be read: {}", io_error_words(&e)),
        };
        Some(Read {
            stamp_if_read: None,
            shows: Err(why),
        })
    })
}

fn why(e: &io::Error) -> String {
    match e.kind() {
        ErrorKind::NotFound => "the file is gone".into(),
        _ => io_error_words(e),
    }
}

fn read_if_new(path: &Path, seen: Option<Stamp>) -> io::Result<Option<Read<String>>> {
    let meta = std::fs::metadata(path)?;
    let stamp = Stamp::of(&meta)?;
    if seen == Some(stamp) {
        return Ok(None);
    }
    let raw = read(path, &meta)?;
    Ok(Some(Read {
        stamp_if_read: Some(stamp),
        shows: raw.map(|raw| lines::without_returns(&raw)),
    }))
}

fn read(path: &Path, meta: &Metadata) -> io::Result<Result<String, String>> {
    if !meta.is_file() {
        return Ok(Err("it is not a file".into()));
    }
    let mut bytes = vec![];
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Ok(Err(TOO_LARGE.into()));
    }
    Ok(String::from_utf8(bytes).map_err(|_| "the file is not text".into()))
}

#[derive(Debug)]
pub struct Saved {
    pub stamp: Stamp,
    pub text: Parsed,
    pub is_typed_in_it: bool,
}

pub fn save(path: &Path, base: &str, typed: &str) -> Result<Saved, String> {
    try_save(path, base, typed).unwrap_or_else(|e| Err(why(&e)))
}

fn try_save(path: &Path, base: &str, typed: &str) -> io::Result<Result<Saved, String>> {
    let file = path.canonicalize()?;
    for _ in 0..TRIES {
        let meta = std::fs::metadata(&file)?;
        let was = Found::of(&file, &meta)?;
        let raw = match read(&file, &meta)? {
            Ok(raw) => raw,
            Err(why) => return Ok(Err(why)),
        };
        let theirs = lines::without_returns(&raw);
        let saved = |stamp, text, is_typed_in_it| Saved {
            stamp,
            text: Parsed::of(text, parse_file),
            is_typed_in_it,
        };
        let Some(both) = lines::merge(base, typed, &theirs) else {
            return Ok(Ok(saved(was.stamp, theirs, false)));
        };
        if both == theirs {
            return Ok(Ok(saved(was.stamp, both, true)));
        }
        let new = lines::with_line_ends_of(&raw, &both);
        if new.len() as u64 > MAX_BYTES {
            return Ok(Err(WOULD_BE_TOO_LARGE.into()));
        }
        if let Some(stamp) = replace(&file, &new, &was)? {
            return Ok(Ok(saved(stamp, both, true)));
        }
    }
    Ok(Err(NEVER_AT_REST.into()))
}

struct Beside(PathBuf);

impl Beside {
    fn of(file: &Path) -> Beside {
        static MADE: AtomicU64 = AtomicU64::new(0);
        let nth = MADE.fetch_add(1, Ordering::Relaxed);
        let name = format!(".clerse-{}-{nth}", std::process::id());
        Beside(file.with_file_name(name))
    }
}

impl Drop for Beside {
    fn drop(&mut self) {
        drop(std::fs::remove_file(&self.0));
    }
}

fn replace(file: &Path, new: &str, was: &Found) -> io::Result<Option<Stamp>> {
    OpenOptions::new().write(true).open(file)?;
    let beside = Beside::of(file);
    let mut made = (OpenOptions::new().write(true).create_new(true))
        .mode(0o600)
        .open(&beside.0)?;
    made.write_all(new.as_bytes())?;
    was.rights.give(&made)?;
    made.sync_all()?;
    let stamp = Stamp::of(&made.metadata()?)?;
    if Found::of(file, &std::fs::metadata(file)?)? != *was {
        return Ok(None);
    }
    std::fs::rename(&beside.0, file)?;
    Ok(Some(stamp))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_file(text: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        std::fs::write(&path, text).unwrap();
        (dir, path)
    }

    fn files_in(dir: &tempfile::TempDir) -> usize {
        std::fs::read_dir(dir.path()).unwrap().count()
    }

    fn found(path: &Path) -> Found {
        Found::of(path, &std::fs::metadata(path).unwrap()).unwrap()
    }

    #[test]
    fn a_file_that_changed_after_it_was_read_is_not_replaced() {
        let (dir, path) = a_file("one");
        let was = found(&path);
        std::fs::write(&path, "by another").unwrap();
        assert_eq!(replace(&path, "typed", &was).unwrap(), None);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "by another");
        assert_eq!(files_in(&dir), 1);
    }

    #[test]
    fn a_text_the_card_could_not_read_again_is_not_saved() {
        let most = usize::try_from(MAX_BYTES).unwrap();
        for (raw, room) in [("\n", 0), ("\r\n", 1)] {
            let (dir, path) = a_file(raw);
            let fits = format!("{}\n", "a".repeat(most - 1 - room));
            let saved = save(&path, "\n", &format!("a{fits}"));
            assert_eq!(saved.unwrap_err(), WOULD_BE_TOO_LARGE);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
            assert!(save(&path, "\n", &fits).unwrap().is_typed_in_it);
            assert_eq!(std::fs::metadata(&path).unwrap().len(), MAX_BYTES);
            assert_eq!(files_in(&dir), 1);
        }
    }

    #[test]
    fn what_is_not_a_text_file_is_not_written() {
        let (dir, path) = a_file("");
        std::fs::write(&path, b"\xff\n").unwrap();
        assert_eq!(save(&path, "", "a").unwrap_err(), "the file is not text");
        assert_eq!(std::fs::read(&path).unwrap(), b"\xff\n");
        assert_eq!(save(dir.path(), "", "a").unwrap_err(), "it is not a file");
    }
    const ACL: &str = "system.posix_acl_access";
    const ACL_OF_NEW_FILES: &str = "system.posix_acl_default";

    fn only_owner_and(user: u32) -> Vec<u8> {
        const NOBODY: u32 = u32::MAX;
        const VERSION: u32 = 2;
        let [owner, named, group, mask, other] = [1u16, 2, 4, 16, 32];
        let entries = [
            (owner, 6u16, NOBODY),
            (named, 6, user),
            (group, 0, NOBODY),
            (mask, 6, NOBODY),
            (other, 0, NOBODY),
        ];
        let mut acl = VERSION.to_le_bytes().to_vec();
        for (tag, may, id) in entries {
            acl.extend(tag.to_le_bytes());
            acl.extend(may.to_le_bytes());
            acl.extend(id.to_le_bytes());
        }
        acl
    }

    #[test]
    fn rights_taken_away_while_a_file_is_saved_are_not_given_back() {
        use std::os::unix::fs::PermissionsExt;
        let by_mode: fn(&Path) = |path| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
        };
        let by_acl: fn(&Path) = |path| set_acl(path, ACL, &only_owner_and(77));
        for take_away in [by_mode, by_acl] {
            let (dir, path) = a_file("one");
            set_acl(&path, ACL, &only_owner_and(1234));
            let was = found(&path);
            take_away(&path);
            let now = mode_and_acl(&path);
            assert_eq!(replace(&path, "typed", &was).unwrap(), None);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "one");
            assert_eq!(files_in(&dir), 1);
            assert!(save(&path, "one", "typed").unwrap().is_typed_in_it);
            assert_eq!(mode_and_acl(&path), now);
        }
    }

    fn set_acl(path: &Path, name: &str, acl: &[u8]) {
        rustix::fs::setxattr(path, name, acl, rustix::fs::XattrFlags::empty()).unwrap();
    }

    fn mode_and_acl(path: &Path) -> (u32, Option<Vec<u8>>) {
        use std::os::unix::fs::MetadataExt;
        let mut acl = vec![0; 1024];
        let acl = match rustix::fs::getxattr(path, ACL, &mut acl[..]) {
            Ok(len) => Some(acl[..len].to_vec()),
            Err(rustix::io::Errno::NODATA) => None,
            Err(e) => panic!("{e}"),
        };
        (std::fs::metadata(path).unwrap().mode() & 0o7777, acl)
    }

    #[test]
    fn a_saved_file_is_open_to_the_same_users_as_before() {
        use std::os::unix::fs::PermissionsExt;
        for (named, named_by_folder) in [(true, false), (false, true), (true, true)] {
            let (dir, path) = a_file("one");
            let mode = std::fs::Permissions::from_mode(0o660);
            std::fs::set_permissions(&path, mode).unwrap();
            let acl = named.then(|| only_owner_and(1234));
            if let Some(acl) = &acl {
                set_acl(&path, ACL, acl);
            }
            if named_by_folder {
                set_acl(dir.path(), ACL_OF_NEW_FILES, &only_owner_and(77));
            }
            assert_eq!(mode_and_acl(&path), (0o660, acl.clone()));
            assert!(save(&path, "one", "two").unwrap().is_typed_in_it);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "two");
            assert_eq!(mode_and_acl(&path), (0o660, acl), "{named_by_folder}");
        }
    }
}
