use super::session_files::{FileStamp, Written, stamp, who_wrote};
use super::transcripts::{NoSessionPath, SessionPart, unused_session_path};
use jiff::Zoned;
use std::collections::HashSet;
use std::fs::{DirBuilder, File, Metadata};
use std::io::{ErrorKind, Write as _};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::{fs, io};

pub enum Trash {
    Freedesktop(PathBuf),
    MacOs(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Trashed {
    Moved,
    WasGone,
    ProjectsNotFound(PathBuf),
    ProjectFolderNotFound(PathBuf),
    Stays(String),
    StaysForGood,
    Refused(String),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct TrashedSession {
    pub file: Trashed,
    pub folder: Trashed,
}

pub(crate) struct WipedSession<'a> {
    pub transcripts_dir: &'a Path,
    pub cwd_key: &'a str,
    pub session_id: &'a str,
    pub wiped_at: i64,
}

pub(crate) struct SeenSession<'a> {
    session: WipedSession<'a>,
    file: Result<FileStamp, Trashed>,
}

pub(crate) fn look_at_session<'a>(
    session: WipedSession<'a>,
    needed: &HashSet<String>,
) -> SeenSession<'a> {
    let read = |path: PathBuf| match who_wrote(&path, Some(session.wiped_at)) {
        Ok(Written::OnlyByUs(stamp)) => Ok(stamp),
        Ok(Written::ByAnotherProgram) => Err(Trashed::StaysForGood),
        Err(e) => {
            let why = format!("could not read {}: {e}", path.display());
            Err(Trashed::Stays(why))
        }
    };
    let file = (session.unused_path(SessionPart::File, needed)).and_then(read);
    SeenSession { session, file }
}

/// Call it inside `Store::while_current_sessions_stay` with its set, after the look (ADR 0015).
pub(crate) fn trash_session(
    seen: SeenSession<'_>,
    trash: Option<&Trash>,
    needed: &HashSet<String>,
    now: &Zoned,
) -> TrashedSession {
    let SeenSession { session, file } = seen;
    let move_part = |part, rename: &dyn Fn(&Path, &Path) -> io::Result<()>| {
        let path = match session.unused_path(part, needed) {
            Ok(path) => path,
            Err(no_path) => return no_path,
        };
        match trash {
            Some(trash) => trash.take(&path, part, session.session_id, now, rename),
            None => Trashed::Stays("this system has no trash".into()),
        }
    };
    let move_unchanged = |seen: Option<FileStamp>| {
        move_part(SessionPart::File, &|from, to| {
            if Some(stamp(&fs::symlink_metadata(from)?)?) != seen {
                return Err(io::Error::other("it changed after it was looked at"));
            }
            fs::rename(from, to)
        })
    };
    let file = match file {
        Ok(seen) => move_unchanged(Some(seen)),
        Err(Trashed::WasGone) => move_unchanged(None),
        Err(stays) => stays,
    };
    let folder = match &file {
        Trashed::Moved | Trashed::WasGone => {
            move_part(SessionPart::Folder, &|from, to| fs::rename(from, to))
        }
        stays => stays.clone(),
    };
    TrashedSession { file, folder }
}

impl WipedSession<'_> {
    fn unused_path(&self, part: SessionPart, needed: &HashSet<String>) -> Result<PathBuf, Trashed> {
        let (root, key) = (self.transcripts_dir, self.cwd_key);
        let path = unused_session_path(root, key, self.session_id, part, needed);
        path.map_err(|no_path| match no_path {
            NoSessionPath::Gone => Trashed::WasGone,
            NoSessionPath::RootMissing => Trashed::ProjectsNotFound(root.to_owned()),
            NoSessionPath::ParentMissing => Trashed::ProjectFolderNotFound(root.join(key)),
            NoSessionPath::Needed => Trashed::Stays("a chat or a branch still needs it".into()),
            NoSessionPath::InUse => Trashed::Stays("another program has it open".into()),
            NoSessionPath::Unreadable { why, .. } => Trashed::Stays(why),
            NoSessionPath::Refused { why, .. } => Trashed::Refused(why),
        })
    }
}

impl Trash {
    pub fn of_this_system() -> Option<Self> {
        let dirs = directories::BaseDirs::new()?;
        Some(if cfg!(target_os = "macos") {
            Self::MacOs(dirs.home_dir().join(".Trash"))
        } else {
            Self::Freedesktop(dirs.data_dir().join("Trash"))
        })
    }

    fn take(
        &self,
        old_place: &Path,
        part: SessionPart,
        session_id: &str,
        now: &Zoned,
        rename: impl Fn(&Path, &Path) -> io::Result<()>,
    ) -> Trashed {
        self.move_in(old_place, part, session_id, now, rename)
            .unwrap_or_else(|e| {
                let old_place = old_place.display();
                if e.kind() == ErrorKind::CrossesDevices {
                    let why = format!("the trash is on another file system than {old_place}");
                    return Trashed::Refused(why);
                }
                Trashed::Stays(format!("could not move {old_place} to the trash: {e}"))
            })
    }

    fn move_in(
        &self,
        old_place: &Path,
        part: SessionPart,
        session_id: &str,
        now: &Zoned,
        rename: impl Fn(&Path, &Path) -> io::Result<()>,
    ) -> io::Result<Trashed> {
        if let Self::Freedesktop(trash) = self {
            for folder in ["files", "info"] {
                let mut only_the_users = DirBuilder::new();
                only_the_users.recursive(true).mode(0o700);
                only_the_users.create(trash.join(folder))?;
            }
        }
        let mut name = part.name(session_id);
        let mut others = 1;
        let (info, place) = loop {
            match self.reserve(&name, old_place, part, now) {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                    others += 1;
                    name = part.name(&format!("{session_id}.{others}"));
                }
                reserved => break reserved?,
            }
        };
        let Err(e) = rename(old_place, &place.path) else {
            return Ok(Trashed::Moved);
        };
        let place_is_free = place.take_back();
        if place_is_free && let Some(info) = info {
            info.take_back();
        }
        match (is_gone(old_place), place_is_free) {
            (false, _) => Err(e),
            (true, true) => Ok(Trashed::WasGone),
            (true, false) => Ok(Trashed::Moved),
        }
    }

    fn reserve(
        &self,
        name: &str,
        old_place: &Path,
        part: SessionPart,
        now: &Zoned,
    ) -> io::Result<(Option<NewEntry>, NewEntry)> {
        let hold = |path| match part {
            SessionPart::File => NewEntry::file(path, ""),
            SessionPart::Folder => NewEntry::folder(path),
        };
        match self {
            Self::Freedesktop(trash) => {
                let info = trash.join("info").join(format!("{name}.trashinfo"));
                let info = NewEntry::file(info, &trash_info(old_place, now))?;
                match hold(trash.join("files").join(name)) {
                    Ok(place) => Ok((Some(info), place)),
                    Err(e) => {
                        info.take_back();
                        Err(e)
                    }
                }
            }
            Self::MacOs(trash) => Ok((None, hold(trash.join(name))?)),
        }
    }
}

struct NewEntry {
    path: PathBuf,
    created: Metadata,
    text_len: usize,
}

impl NewEntry {
    fn file(path: PathBuf, text: &str) -> io::Result<Self> {
        let mut file = File::create_new(&path)?;
        let new = Self {
            path,
            created: file.metadata()?,
            text_len: text.len(),
        };
        if let Err(e) = file.write_all(text.as_bytes()) {
            new.take_back();
            return Err(e);
        }
        Ok(new)
    }

    fn folder(path: PathBuf) -> io::Result<Self> {
        fs::create_dir(&path)?;
        let created = fs::symlink_metadata(&path)?;
        Ok(Self {
            path,
            created,
            text_len: 0,
        })
    }

    /// A failed rename may be done (rename(2), BUGS); NFS asks its server on open (nfs(5)).
    fn take_back(&self) -> bool {
        let removed = match File::open(&self.path).and_then(|there| there.metadata()) {
            Ok(there) if self.is(&there) && there.is_dir() => fs::remove_dir(&self.path),
            Ok(there) if self.is(&there) => fs::remove_file(&self.path),
            Ok(_) => Err(io::Error::other("it holds something else now")),
            Err(e) => Err(e),
        };
        match removed {
            Ok(()) => true,
            Err(e) if e.kind() == ErrorKind::NotFound => true,
            Err(e) => {
                eprintln!("clerse-daemon: kept {}: {e}", self.path.display());
                false
            }
        }
    }

    fn is(&self, there: &Metadata) -> bool {
        (there.dev(), there.ino()) == (self.created.dev(), self.created.ino())
            && (there.is_dir() || there.len() <= self.text_len as u64)
    }
}

fn is_gone(file: &Path) -> bool {
    fs::symlink_metadata(file).is_err_and(|e| e.kind() == ErrorKind::NotFound)
}

fn trash_info(old_place: &Path, now: &Zoned) -> String {
    let path = percent_encoded(old_place);
    let date = now.strftime("%Y-%m-%dT%H:%M:%S");
    format!("[Trash Info]\nPath={path}\nDeletionDate={date}\n")
}

fn percent_encoded(path: &Path) -> String {
    let encoded = |&byte: &u8| match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
            char::from(byte).to_string()
        }
        _ => format!("%{byte:02X}"),
    };
    path.as_os_str().as_bytes().iter().map(encoded).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::transcripts::tests::{all_in, lines, said_by, with};
    use std::os::unix::fs::{PermissionsExt, symlink};

    const SESSION: &str = "517bc130-eb58-4bfa-9d11-feafcda18516";
    const NAME: &str = "517bc130-eb58-4bfa-9d11-feafcda18516.jsonl";
    const SAID: &[u8] = b"{\"said\":\"h\xc3\xa9\"}\r\n\0\xff no end of line";

    struct Place {
        dir: tempfile::TempDir,
        trash: Trash,
    }

    impl Place {
        fn new(trash: fn(PathBuf) -> Trash) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let trash = trash(dir.path().join("Trash"));
            Self { dir, trash }
        }

        fn session_file(&self, transcripts: &str, holds: &[u8]) -> PathBuf {
            let folder = self.at(transcripts).join("-tmp-demo");
            fs::create_dir_all(&folder).unwrap();
            let file = folder.join(NAME);
            fs::write(&file, holds).unwrap();
            file
        }

        fn session_folder(&self, transcripts: &str, holds: &[u8]) -> PathBuf {
            let folder = self.at(transcripts).join("-tmp-demo").join(SESSION);
            fs::create_dir_all(folder.join("tool-results")).unwrap();
            fs::write(folder.join("tool-results/b1.txt"), holds).unwrap();
            folder
        }

        fn at(&self, name: &str) -> PathBuf {
            self.dir.path().canonicalize().unwrap().join(name)
        }

        fn trash_from(&self, transcripts: &str) -> Trashed {
            let TrashedSession { file, folder } = self.trash_both_from(transcripts);
            let no_folder = match &file {
                Trashed::Moved | Trashed::WasGone => Trashed::WasGone,
                stays => stays.clone(),
            };
            assert_eq!(folder, no_folder);
            file
        }

        fn trash_both_from(&self, transcripts: &str) -> TrashedSession {
            self.trash_after_a_look(transcripts, Some(&self.trash), HashSet::new)
        }

        fn trash_after_a_look(
            &self,
            transcripts: &str,
            trash: Option<&Trash>,
            meanwhile: impl FnOnce() -> HashSet<String>,
        ) -> TrashedSession {
            let session = WipedSession {
                transcripts_dir: &self.at(transcripts),
                cwd_key: "-tmp-demo",
                session_id: SESSION,
                wiped_at: at("2026-12-27T03:00:00Z").as_millisecond(),
            };
            let seen = look_at_session(session, &HashSet::new());
            trash_session(seen, trash, &meanwhile(), &now())
        }

        fn take(&self, file: &Path, rename: fn(&Path, &Path) -> io::Result<()>) -> Trashed {
            (self.trash).take(file, SessionPart::File, SESSION, &now(), rename)
        }

        fn take_folder(&self, rename: fn(&Path, &Path) -> io::Result<()>) -> Trashed {
            let folder = self.at("projects").join("-tmp-demo").join(SESSION);
            (self.trash).take(&folder, SessionPart::Folder, SESSION, &now(), rename)
        }

        fn in_trash(&self, folder: &str) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(self.at("Trash").join(folder))
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    fn at(utc: &str) -> jiff::Timestamp {
        utc.parse().unwrap()
    }

    fn now() -> Zoned {
        let five_hours_behind = jiff::tz::TimeZone::fixed(jiff::tz::offset(-5));
        at("2026-12-28T03:04:05.678Z").to_zoned(five_hours_behind)
    }

    fn set_last_change(file: &Path, utc: &str) {
        let file = File::options().append(true).open(file).unwrap();
        file.set_modified(at(utc).into()).unwrap();
    }

    fn both(trashed: Trashed) -> TrashedSession {
        let (file, folder) = (trashed.clone(), trashed);
        TrashedSession { file, folder }
    }

    fn why_it_stays(trashed: Trashed) -> String {
        match trashed {
            Trashed::Stays(why) => why,
            other => panic!("{other:?}"),
        }
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn a_trashed_session_file_can_be_put_back_where_its_info_says_as_it_was() {
        let place = Place::new(Trash::Freedesktop);
        let file = place.session_file("My déjà 100%", SAID);

        assert_eq!(place.trash_from("My déjà 100%"), Trashed::Moved);
        assert!(!file.exists());
        assert_eq!(place.in_trash("files"), [NAME]);
        assert_eq!(place.in_trash("info"), [format!("{NAME}.trashinfo")]);
        let info = place.at("Trash/info").join(format!("{NAME}.trashinfo"));
        let old_place = place.at("My%20d%C3%A9j%C3%A0%20100%25/-tmp-demo");
        let says = format!(
            "[Trash Info]\nPath={}/{NAME}\nDeletionDate=2026-12-27T22:04:05\n",
            old_place.display()
        );
        assert_eq!(fs::read_to_string(info).unwrap(), says);

        fs::rename(place.at("Trash/files").join(NAME), &file).unwrap();
        assert_eq!(fs::read(file).unwrap(), SAID);
    }

    #[test]
    fn a_trash_made_for_the_first_file_is_open_to_the_user_only() {
        let place = Place::new(Trash::Freedesktop);
        place.session_file("projects", SAID);
        assert_eq!(place.trash_from("projects"), Trashed::Moved);
        for folder in ["Trash", "Trash/files", "Trash/info"] {
            let mode = fs::metadata(place.at(folder)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "{folder}");
        }
    }

    #[test]
    fn files_with_one_name_are_all_kept_each_with_its_old_place() {
        let place = Place::new(Trash::Freedesktop);
        let names = [
            NAME.to_owned(),
            format!("{SESSION}.2.jsonl"),
            format!("{SESSION}.3.jsonl"),
        ];
        for account in ["first", "second", "third"] {
            place.session_file(account, account.as_bytes());
            assert_eq!(place.trash_from(account), Trashed::Moved);
        }
        assert_eq!(place.in_trash("files").len(), 3);
        for (account, name) in ["first", "second", "third"].iter().zip(names) {
            let kept = fs::read_to_string(place.at("Trash/files").join(&name)).unwrap();
            let info = place.at("Trash/info").join(format!("{name}.trashinfo"));
            let old_place = format!("/{account}/-tmp-demo/{NAME}\n");
            assert_eq!(kept, *account);
            assert!(fs::read_to_string(info).unwrap().contains(&old_place));
        }
    }

    #[test]
    fn a_name_taken_by_only_a_file_or_only_an_info_file_is_left_alone() {
        for (folder, taken) in [
            ("files", NAME.to_owned()),
            ("info", format!("{NAME}.trashinfo")),
        ] {
            let place = Place::new(Trash::Freedesktop);
            fs::create_dir_all(place.at("Trash").join(folder)).unwrap();
            let other = place.at("Trash").join(folder).join(&taken);
            fs::write(&other, "of somebody else").unwrap();
            place.session_file("projects", SAID);

            assert_eq!(place.trash_from("projects"), Trashed::Moved);
            assert_eq!(fs::read_to_string(other).unwrap(), "of somebody else");
            let ours = format!("{SESSION}.2.jsonl");
            let mut files = vec![ours.clone()];
            let mut infos = vec![format!("{ours}.trashinfo")];
            let list = if folder == "files" {
                &mut files
            } else {
                &mut infos
            };
            list.push(taken);
            assert_eq!(place.in_trash("files"), files);
            assert_eq!(place.in_trash("info"), infos);
            assert_eq!(fs::read(place.at("Trash/files").join(ours)).unwrap(), SAID);
        }
    }

    #[test]
    fn the_trash_of_macos_gets_the_file_without_an_info_file() {
        let place = Place::new(Trash::MacOs);
        fs::create_dir(place.at("Trash")).unwrap();
        for account in ["first", "second"] {
            place.session_file(account, account.as_bytes());
            assert_eq!(place.trash_from(account), Trashed::Moved);
        }
        let second = format!("{SESSION}.2.jsonl");
        assert_eq!(place.in_trash(""), [second.clone(), NAME.to_owned()]);
        let holds = |name: &str| fs::read_to_string(place.at("Trash").join(name)).unwrap();
        assert_eq!([holds(NAME), holds(&second)], ["first", "second"]);
    }

    #[test]
    fn without_a_trash_the_session_file_stays() {
        let place = Place::new(Trash::MacOs);
        let file = place.session_file("projects", SAID);
        assert!(why_it_stays(place.trash_from("projects")).contains("No such file"));
        let none = place.trash_after_a_look("projects", None, HashSet::new);
        assert_eq!(why_it_stays(none.file), "this system has no trash");
        assert_eq!(fs::read(file).unwrap(), SAID);
        assert!(!place.at("Trash").exists());
    }

    #[test]
    fn when_a_step_fails_the_session_file_stays_and_the_trash_is_as_before() {
        for shut in ["Trash/info", "Trash/files", "projects/-tmp-demo"] {
            let place = Place::new(Trash::Freedesktop);
            let file = place.session_file("projects", SAID);
            for folder in ["Trash/files", "Trash/info"] {
                fs::create_dir_all(place.at(folder)).unwrap();
            }
            set_mode(&place.at(shut), 0o500);
            let trashed = place.trash_from("projects");
            set_mode(&place.at(shut), 0o700);

            let why = format!(
                "could not move {} to the trash: Permission denied (os error 13)",
                file.display()
            );
            assert_eq!(trashed, Trashed::Stays(why), "{shut}");
            assert_eq!(fs::read(file).unwrap(), SAID, "{shut}");
            assert!(place.in_trash("files").is_empty(), "{shut}");
            assert!(place.in_trash("info").is_empty(), "{shut}");
        }
    }

    #[test]
    fn a_trash_whose_folder_is_a_file_takes_nothing() {
        let place = Place::new(Trash::Freedesktop);
        let file = place.session_file("projects", SAID);
        fs::create_dir(place.at("Trash")).unwrap();
        fs::write(place.at("Trash/files"), "no folder").unwrap();
        assert!(matches!(place.trash_from("projects"), Trashed::Stays(_)));
        assert_eq!(fs::read(file).unwrap(), SAID);
        assert_eq!(place.in_trash(""), ["files"]);
    }

    #[test]
    fn a_session_file_that_goes_after_the_checks_was_gone_and_leaves_nothing_in_the_trash() {
        let place = Place::new(Trash::Freedesktop);
        let gone = place.at(NAME);
        assert_eq!(
            place.take(&gone, |from, to| fs::rename(from, to)),
            Trashed::WasGone
        );
        assert!(place.in_trash("files").is_empty() && place.in_trash("info").is_empty());
    }

    #[test]
    fn a_move_that_was_done_but_reported_as_failed_keeps_the_file_and_its_info() {
        for holds in [SAID, b""] {
            for (trash, files) in [
                (Trash::Freedesktop as fn(PathBuf) -> Trash, "Trash/files"),
                (Trash::MacOs, "Trash"),
            ] {
                let place = Place::new(trash);
                fs::create_dir(place.at("Trash")).unwrap();
                let file = place.session_file("projects", holds);
                let trashed = place.take(&file, |from, to| {
                    fs::rename(from, to)?;
                    Err(ErrorKind::NotFound.into())
                });
                assert_eq!(trashed, Trashed::Moved, "{files}");
                assert_eq!(fs::read(place.at(files).join(NAME)).unwrap(), holds);
                if files == "Trash/files" {
                    assert_eq!(place.in_trash("info"), [format!("{NAME}.trashinfo")]);
                }
            }
        }
    }

    #[test]
    fn a_file_on_another_file_system_than_the_trash_is_refused_and_leaves_nothing_there() {
        let place = Place::new(Trash::Freedesktop);
        let file = place.session_file("projects", SAID);
        let trashed = place.take(&file, |_, _| Err(ErrorKind::CrossesDevices.into()));
        let why = "the trash is on another file system than";
        let why = format!("{why} {}", file.display());
        assert_eq!(trashed, Trashed::Refused(why));
        assert_eq!(fs::read(file).unwrap(), SAID);
        assert!(place.in_trash("files").is_empty() && place.in_trash("info").is_empty());
    }

    #[test]
    fn a_session_begun_anew_after_such_a_move_stays_beside_the_one_in_the_trash() {
        let place = Place::new(Trash::Freedesktop);
        let file = place.session_file("projects", SAID);
        let trashed = place.take(&file, |from, to| {
            fs::rename(from, to)?;
            fs::write(from, "anew")?;
            Err(ErrorKind::TimedOut.into())
        });
        assert!(matches!(trashed, Trashed::Stays(_)), "{trashed:?}");
        assert_eq!(fs::read(file).unwrap(), b"anew");
        assert_eq!(fs::read(place.at("Trash/files").join(NAME)).unwrap(), SAID);
        assert_eq!(place.in_trash("info"), [format!("{NAME}.trashinfo")]);
    }

    #[test]
    fn after_a_failed_move_only_our_own_empty_file_is_removed_from_the_trash() {
        let place = Place::new(Trash::Freedesktop);
        let file = place.session_file("projects", SAID);
        let trashed = place.take(&file, |_, to| {
            fs::write(to, "of somebody else")?;
            Err(ErrorKind::TimedOut.into())
        });
        assert!(matches!(trashed, Trashed::Stays(_)), "{trashed:?}");
        let kept = fs::read_to_string(place.at("Trash/files").join(NAME)).unwrap();
        assert_eq!(kept, "of somebody else");
        assert_eq!(fs::read(file).unwrap(), SAID);
    }

    #[test]
    fn a_trash_emptied_during_a_failed_move_keeps_no_info_file() {
        let place = Place::new(Trash::Freedesktop);
        let file = place.session_file("projects", SAID);
        let trashed = place.take(&file, |_, to| {
            fs::remove_file(to)?;
            Err(ErrorKind::TimedOut.into())
        });
        assert!(matches!(trashed, Trashed::Stays(_)), "{trashed:?}");
        assert_eq!(fs::read(file).unwrap(), SAID);
        assert!(place.in_trash("files").is_empty() && place.in_trash("info").is_empty());
    }

    const BOTH_MOVED: TrashedSession = TrashedSession {
        file: Trashed::Moved,
        folder: Trashed::Moved,
    };
    const FOLDER_MOVED: TrashedSession = TrashedSession {
        file: Trashed::WasGone,
        folder: Trashed::Moved,
    };

    #[test]
    fn a_session_and_its_folder_can_be_put_back_where_their_infos_say_as_they_were() {
        let place = Place::new(Trash::Freedesktop);
        let file = place.session_file("My déjà 100%", SAID);
        let folder = place.session_folder("My déjà 100%", SAID);
        fs::create_dir(folder.join("subagents")).unwrap();
        let other = file.with_file_name("f656ea8c-2507-4500-b371-98df6017b6f2");
        fs::create_dir(&other).unwrap();
        let before = all_in(&place.at("My déjà 100%"));

        assert_eq!(place.trash_both_from("My déjà 100%"), BOTH_MOVED);
        let left: Vec<_> = all_in(file.parent().unwrap()).into_keys().collect();
        assert_eq!(left, [other]);
        assert_eq!(place.in_trash("files"), [SESSION, NAME]);
        let infos = [SESSION, NAME].map(|name| format!("{name}.trashinfo"));
        let mut names = infos.to_vec();
        names.sort();
        assert_eq!(place.in_trash("info"), names);
        for (info, old_place) in infos.iter().zip([&folder, &file]) {
            let says = fs::read_to_string(place.at("Trash/info").join(info)).unwrap();
            let path = place.at("My%20d%C3%A9j%C3%A0%20100%25/-tmp-demo");
            let path = path.join(old_place.file_name().unwrap());
            let path = path.display();
            assert_eq!(
                says,
                format!("[Trash Info]\nPath={path}\nDeletionDate=2026-12-27T22:04:05\n")
            );
        }

        fs::rename(place.at("Trash/files").join(SESSION), &folder).unwrap();
        fs::rename(place.at("Trash/files").join(NAME), &file).unwrap();
        assert_eq!(all_in(&place.at("My déjà 100%")), before);
    }

    #[test]
    fn a_folder_with_links_inside_is_moved_and_what_they_point_to_is_not_touched() {
        let place = Place::new(Trash::Freedesktop);
        let folder = place.session_folder("projects", SAID);
        let outside = place.at("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("precious"), SAID).unwrap();
        symlink(&outside, folder.join("to a folder")).unwrap();
        symlink(outside.join("precious"), folder.join("to a file")).unwrap();
        let before = all_in(&outside);

        assert_eq!(place.trash_both_from("projects").folder, Trashed::Moved);
        assert_eq!(all_in(&outside), before);
        let moved = place.at("Trash/files").join(SESSION);
        assert_eq!(fs::read_link(moved.join("to a folder")).unwrap(), outside);
        assert_eq!(
            fs::read_link(moved.join("to a file")).unwrap(),
            outside.join("precious")
        );
    }

    #[test]
    fn a_link_or_a_file_in_the_place_of_the_folder_stays_and_the_session_file_goes() {
        for (link_to, reason) in [
            (Some("elsewhere/-tmp-demo"), "refused symlinked folder"),
            (Some("nothing"), "refused symlinked folder"),
            (None, "refused non-folder"),
        ] {
            let place = Place::new(Trash::Freedesktop);
            let file = place.session_file("projects", SAID);
            let at = file.with_extension("");
            place.session_folder("elsewhere", SAID);
            match link_to {
                Some(target) => symlink(place.at(target), &at).unwrap(),
                None => fs::write(&at, "keep").unwrap(),
            }
            let mut expected = all_in(place.dir.path());
            expected.remove(&place.dir.path().join("projects/-tmp-demo").join(NAME));

            let trashed = place.trash_both_from("projects");
            assert_eq!(trashed.file, Trashed::Moved, "{reason}");
            let why = format!("{reason} {}", at.display());
            assert_eq!(trashed.folder, Trashed::Refused(why));
            assert_eq!(place.in_trash("files"), [NAME]);
            assert_eq!(place.in_trash("info"), [format!("{NAME}.trashinfo")]);
            fs::remove_dir_all(place.at("Trash")).unwrap();
            assert_eq!(all_in(place.dir.path()), expected, "{reason}");
        }
    }

    #[test]
    fn a_folder_that_cannot_be_moved_stays_and_the_session_file_goes() {
        let place = Place::new(Trash::Freedesktop);
        place.session_file("projects", SAID);
        let folder = place.session_folder("projects", SAID);
        let before = all_in(&folder);
        set_mode(&folder, 0o500);
        let trashed = place.trash_both_from("projects");
        set_mode(&folder, 0o700);

        assert_eq!(trashed.file, Trashed::Moved);
        let why = format!(
            "could not move {} to the trash: Permission denied (os error 13)",
            folder.display()
        );
        assert_eq!(why_it_stays(trashed.folder), why);
        assert_eq!(all_in(&folder), before);
        assert_eq!(place.in_trash("files"), [NAME]);
        assert_eq!(place.in_trash("info"), [format!("{NAME}.trashinfo")]);
    }

    #[test]
    fn a_folder_goes_to_the_trash_when_the_session_file_is_gone_or_stays() {
        let place = Place::new(Trash::Freedesktop);
        place.session_folder("projects", SAID);
        let trashed = place.trash_both_from("projects");
        assert_eq!(trashed, FOLDER_MOVED);
        assert_eq!(place.in_trash("files"), [SESSION]);

        let place = Place::new(Trash::Freedesktop);
        let folder = place.session_folder("projects", SAID);
        let no_file = folder.with_extension("jsonl");
        fs::create_dir(&no_file).unwrap();
        let before = all_in(place.dir.path());
        let trashed = place.trash_both_from("projects");
        let why = format!("refused non-regular file {}", no_file.display());
        assert_eq!(trashed, both(Trashed::Refused(why)));
        assert_eq!(all_in(place.dir.path()), before);
    }

    #[test]
    fn a_folder_stays_when_the_session_file_cannot_be_read() {
        let place = Place::new(Trash::Freedesktop);
        let file = place.session_file("projects", SAID);
        place.session_folder("projects", SAID);
        let before = all_in(place.dir.path());
        set_mode(&file, 0o200);
        let trashed = place.trash_both_from("projects");
        set_mode(&file, 0o600);
        let why = format!(
            "could not read {}: Permission denied (os error 13)",
            file.display()
        );
        assert_eq!(trashed, both(Trashed::Stays(why)));
        assert_eq!(all_in(place.dir.path()), before);
    }

    #[test]
    fn a_project_folder_that_is_not_found_is_named_until_it_is_there() {
        let place = Place::new(Trash::Freedesktop);
        let projects = place.at("projects");
        fs::create_dir(&projects).unwrap();
        let missing = Trashed::ProjectFolderNotFound(projects.join("-tmp-demo"));
        assert_eq!(place.trash_both_from("projects"), both(missing));
        assert_eq!(all_in(place.dir.path()).len(), 1);

        place.session_file("projects", SAID);
        place.session_folder("projects", SAID);
        assert_eq!(place.trash_both_from("projects"), BOTH_MOVED);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_session_open_in_another_program_stays_until_that_program_ends() {
        use crate::features::transcripts::tests::OtherProgram;

        for (has_file, opens_after_the_look) in [(true, false), (true, true), (false, false)] {
            let case = format!("file: {has_file}, after the look: {opens_after_the_look}");
            let place = Place::new(Trash::Freedesktop);
            if has_file {
                place.session_file("projects", SAID);
            }
            place.session_folder("projects", SAID);
            let before = all_in(&place.at("projects"));
            let mut program = OtherProgram::start();
            let open = || program.opens(place.dir.path(), SESSION);
            if !opens_after_the_look {
                open();
            }
            let trashed = place.trash_after_a_look("projects", Some(&place.trash), || {
                if opens_after_the_look {
                    open();
                }
                HashSet::new()
            });
            let stays = Trashed::Stays("another program has it open".into());
            let (stay, gone) = if has_file {
                (both(stays), BOTH_MOVED)
            } else {
                let file = Trashed::WasGone;
                let folder = stays;
                (TrashedSession { file, folder }, FOLDER_MOVED)
            };
            assert_eq!(trashed, stay, "{case}");
            assert_eq!(all_in(&place.at("projects")), before, "{case}");
            assert!(!place.at("Trash").exists(), "{case}");

            program.end();
            assert_eq!(place.trash_both_from("projects"), gone, "{case}");
        }
    }

    #[test]
    fn a_session_stays_for_good_only_when_another_program_wrote_to_it_after_the_wipe() {
        let (before, wiped) = ("2026-12-27T02:59:59.999Z", "2026-12-27T03:00:00.000Z");
        let after = "2026-12-27T03:00:00.001Z";
        let dated =
            |program, utc: &str| with(said_by(program, "user", "u"), "timestamp", utc.into());
        let undated = || said_by("cli", "user", "u");
        let cut = |utc: &str| {
            let row = r#"{"type":"user","entrypoint":"cli","timestamp":"#;
            format!(r#"{row}"{utc}","message":{{"content":"Typ"#)
        };
        for (case, text, last_change, stays) in [
            ("ours", lines(&[dated("clerse", after)]), after, false),
            ("before", lines(&[dated("cli", before)]), after, false),
            ("at the wipe", lines(&[dated("cli", wiped)]), after, false),
            ("after", lines(&[dated("cli", after)]), after, true),
            (
                "after, between others",
                lines(&[
                    dated("cli", before),
                    dated("sdk-cli", after),
                    dated("clerse", after),
                ]),
                after,
                true,
            ),
            ("cut, before", cut(before), after, false),
            ("cut, after", cut(after), after, true),
            ("no time, old file", lines(&[undated()]), wiped, false),
            ("no time, new file", lines(&[undated()]), after, true),
        ] {
            let place = Place::new(Trash::Freedesktop);
            let file = place.session_file("projects", text.as_bytes());
            place.session_folder("projects", SAID);
            set_last_change(&file, last_change);
            let all = all_in(place.dir.path());
            let trashed = place.trash_both_from("projects");
            if stays {
                assert_eq!(trashed, both(Trashed::StaysForGood), "{case}");
                assert_eq!(all_in(place.dir.path()), all, "{case}");
            } else {
                assert_eq!(trashed, BOTH_MOVED, "{case}");
            }
        }
    }

    #[test]
    fn a_session_that_changes_after_the_look_stays_whole_under_its_name() {
        fn write_more(file: &Path) {
            let mut file = File::options().append(true).open(file).unwrap();
            file.write_all(SAID).unwrap();
        }
        let cases: [(_, _, fn(&Path)); 3] = [
            ("it grows", true, |file| {
                write_more(file);
                set_last_change(file, "2026-12-26T00:00:00Z");
            }),
            ("only its time is new", true, |file| {
                set_last_change(file, "2026-12-26T00:00:01Z");
            }),
            ("it was gone and is there again", false, |file| {
                fs::write(file, SAID).unwrap();
            }),
        ];
        for (case, was_there, change) in cases {
            let place = Place::new(Trash::Freedesktop);
            let file = place.session_file("projects", SAID);
            set_last_change(&file, "2026-12-26T00:00:00Z");
            place.session_folder("projects", SAID);
            if !was_there {
                fs::remove_file(&file).unwrap();
            }
            let mut changed = None;
            let trashed = place.trash_after_a_look("projects", Some(&place.trash), || {
                change(&file);
                changed = Some(all_in(&place.at("projects")));
                HashSet::new()
            });
            let why = format!(
                "could not move {} to the trash: it changed after it was looked at",
                file.display()
            );
            assert_eq!(trashed, both(Trashed::Stays(why)), "{case}");
            assert_eq!(Some(all_in(&place.at("projects"))), changed, "{case}");
            assert!(place.in_trash("files").is_empty(), "{case}");
            assert!(place.in_trash("info").is_empty(), "{case}");
            assert_eq!(place.trash_both_from("projects"), BOTH_MOVED, "{case}");
        }
    }

    #[test]
    fn a_session_that_a_chat_takes_up_after_the_look_stays() {
        let place = Place::new(Trash::Freedesktop);
        place.session_file("projects", SAID);
        place.session_folder("projects", SAID);
        let before = all_in(place.dir.path());
        let taken_up = || HashSet::from([SESSION.to_owned()]);
        let trashed = place.trash_after_a_look("projects", Some(&place.trash), taken_up);
        let why = "a chat or a branch still needs it";
        assert_eq!(trashed, both(Trashed::Stays(why.into())));
        assert_eq!(all_in(place.dir.path()), before);
    }

    #[test]
    fn a_session_file_that_goes_after_the_look_was_gone_and_its_folder_goes() {
        let place = Place::new(Trash::Freedesktop);
        let file = place.session_file("projects", SAID);
        place.session_folder("projects", SAID);
        let trashed = place.trash_after_a_look("projects", Some(&place.trash), || {
            fs::remove_file(&file).unwrap();
            HashSet::new()
        });
        assert_eq!(trashed, FOLDER_MOVED);
        assert_eq!(place.in_trash("files"), [SESSION]);
    }

    #[test]
    fn a_folder_gets_another_name_when_its_own_is_taken_in_the_trash() {
        let second = format!("{SESSION}.2");
        let put_a_file: fn(&Path) = |at| fs::write(at, "of somebody else").unwrap();
        let cases: [(_, _, fn(&Path)); 3] = [
            ("files", SESSION.to_owned(), |at| {
                fs::create_dir(at).unwrap();
            }),
            ("files", SESSION.to_owned(), put_a_file),
            ("info", format!("{SESSION}.trashinfo"), put_a_file),
        ];
        for (list, taken, put) in cases {
            let place = Place::new(Trash::Freedesktop);
            for made in ["files", "info"] {
                fs::create_dir_all(place.at("Trash").join(made)).unwrap();
            }
            put(&place.at("Trash").join(list).join(taken));
            let before = all_in(&place.at("Trash"));
            let folder = place.session_folder("projects", SAID);

            assert_eq!(place.trash_both_from("projects").folder, Trashed::Moved);
            let moved = place.at("Trash/files").join(&second);
            let info = place.at("Trash/info").join(format!("{second}.trashinfo"));
            assert_eq!(fs::read(moved.join("tool-results/b1.txt")).unwrap(), SAID);
            let old_place = format!("Path={}\n", folder.display());
            assert!(fs::read_to_string(&info).unwrap().contains(&old_place));
            fs::remove_dir_all(moved).unwrap();
            fs::remove_file(info).unwrap();
            assert_eq!(all_in(&place.at("Trash")), before, "{list}");
        }
    }

    #[test]
    fn the_trash_of_macos_gets_the_folder_without_an_info_file() {
        let place = Place::new(Trash::MacOs);
        fs::create_dir(place.at("Trash")).unwrap();
        for account in ["first", "second"] {
            place.session_file(account, SAID);
            place.session_folder(account, account.as_bytes());
            assert_eq!(place.trash_both_from(account), BOTH_MOVED);
        }
        let [second, second_file] = ["", ".jsonl"].map(|end| format!("{SESSION}.2{end}"));
        let all = [SESSION, &second, &second_file, NAME];
        assert_eq!(place.in_trash(""), all);
        for (name, holds) in [(SESSION, "first"), (&second, "second")] {
            let output = place.at("Trash").join(name).join("tool-results/b1.txt");
            assert_eq!(fs::read_to_string(output).unwrap(), holds);
        }
    }

    #[test]
    fn without_a_trash_the_folder_stays() {
        let place = Place::new(Trash::MacOs);
        let folder = place.session_folder("projects", SAID);
        let none = place.trash_after_a_look("projects", None, HashSet::new);
        assert_eq!(why_it_stays(none.folder), "this system has no trash");
        assert!(folder.join("tool-results/b1.txt").exists());
    }

    #[test]
    fn a_folder_moved_but_reported_as_failed_is_kept_with_its_info() {
        for is_empty in [false, true] {
            let place = Place::new(Trash::Freedesktop);
            let folder = place.session_folder("projects", SAID);
            if is_empty {
                fs::remove_dir_all(folder.join("tool-results")).unwrap();
            }
            let trashed = place.take_folder(|from, to| {
                fs::rename(from, to)?;
                Err(ErrorKind::NotFound.into())
            });
            assert_eq!(trashed, Trashed::Moved, "empty: {is_empty}");
            let output = place.at("Trash/files").join(SESSION).join("tool-results");
            assert_eq!(output.exists(), !is_empty);
            assert_eq!(place.in_trash("files"), [SESSION]);
            assert_eq!(place.in_trash("info"), [format!("{SESSION}.trashinfo")]);
        }
    }

    #[test]
    fn after_a_failed_move_of_the_folder_only_our_own_empty_one_leaves_the_trash() {
        let place = Place::new(Trash::Freedesktop);
        let folder = place.session_folder("projects", SAID);
        let trashed = place.take_folder(|_, to| {
            fs::write(to.join("of somebody else"), SAID)?;
            Err(ErrorKind::TimedOut.into())
        });
        assert!(matches!(trashed, Trashed::Stays(_)), "{trashed:?}");
        let other = place
            .at("Trash/files")
            .join(SESSION)
            .join("of somebody else");
        assert_eq!(fs::read(other).unwrap(), SAID);
        assert!(folder.join("tool-results/b1.txt").exists());
    }

    #[test]
    fn a_folder_that_goes_after_the_checks_was_gone_and_leaves_nothing_in_the_trash() {
        let place = Place::new(Trash::Freedesktop);
        let trashed = place.take_folder(|from, to| fs::rename(from, to));
        assert_eq!(trashed, Trashed::WasGone);
        assert!(place.in_trash("files").is_empty() && place.in_trash("info").is_empty());
    }

    #[test]
    fn the_trash_of_this_system_is_where_other_programs_look_for_it() {
        let dirs = directories::BaseDirs::new().unwrap();
        let expected = if cfg!(target_os = "macos") {
            ("without info files", dirs.home_dir().join(".Trash"))
        } else {
            ("with info files", dirs.data_dir().join("Trash"))
        };
        let found = match Trash::of_this_system().unwrap() {
            Trash::Freedesktop(trash) => ("with info files", trash),
            Trash::MacOs(trash) => ("without info files", trash),
        };
        assert_eq!(found, expected);
    }
}
