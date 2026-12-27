use super::transcripts::{NoTranscript, checked_transcript};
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

#[derive(Debug, PartialEq, Eq)]
pub enum Trashed {
    Moved,
    WasGone,
    Stays(String),
}

pub fn trash_session_file(
    trash: Option<&Trash>,
    transcripts_dir: &Path,
    cwd_key: &str,
    session_id: &str,
    needed: &HashSet<String>,
    now: &Zoned,
) -> Trashed {
    let file = match checked_transcript(transcripts_dir, cwd_key, session_id, needed) {
        Ok(file) => file,
        Err(NoTranscript::Gone | NoTranscript::ParentMissing) => return Trashed::WasGone,
        Err(NoTranscript::Needed) => {
            return Trashed::Stays("a chat or a branch still needs it".into());
        }
        Err(NoTranscript::Refused { why, .. }) => return Trashed::Stays(why),
    };
    match trash {
        Some(trash) => trash.take(&file, session_id, now, |from, to| fs::rename(from, to)),
        None => Trashed::Stays("this system has no trash".into()),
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
        file: &Path,
        session_id: &str,
        now: &Zoned,
        rename: impl Fn(&Path, &Path) -> io::Result<()>,
    ) -> Trashed {
        self.move_in(file, session_id, now, rename)
            .unwrap_or_else(|e| {
                let (Self::Freedesktop(trash) | Self::MacOs(trash)) = self;
                let (file, trash) = (file.display(), trash.display());
                Trashed::Stays(format!("could not move {file} to the trash {trash}: {e}"))
            })
    }

    fn move_in(
        &self,
        file: &Path,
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
        let mut name = format!("{session_id}.jsonl");
        let mut others = 1;
        let (info, place) = loop {
            match self.reserve(&name, file, now) {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                    others += 1;
                    name = format!("{session_id}.{others}.jsonl");
                }
                reserved => break reserved?,
            }
        };
        let Err(e) = rename(file, &place.path) else {
            return Ok(Trashed::Moved);
        };
        let place_is_free = place.take_back();
        if place_is_free && let Some(info) = info {
            info.take_back();
        }
        match (is_gone(file), place_is_free) {
            (false, _) => Err(e),
            (true, true) => Ok(Trashed::WasGone),
            (true, false) => Ok(Trashed::Moved),
        }
    }

    fn reserve(
        &self,
        name: &str,
        file: &Path,
        now: &Zoned,
    ) -> io::Result<(Option<NewFile>, NewFile)> {
        match self {
            Self::Freedesktop(trash) => {
                let info = trash.join("info").join(format!("{name}.trashinfo"));
                let info = NewFile::create(info, &trash_info(file, now))?;
                match NewFile::create(trash.join("files").join(name), "") {
                    Ok(place) => Ok((Some(info), place)),
                    Err(e) => {
                        info.take_back();
                        Err(e)
                    }
                }
            }
            Self::MacOs(trash) => Ok((None, NewFile::create(trash.join(name), "")?)),
        }
    }
}

struct NewFile {
    path: PathBuf,
    created: Metadata,
    text_len: usize,
}

impl NewFile {
    fn create(path: PathBuf, text: &str) -> io::Result<Self> {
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

    /// A failed rename may be done (rename(2), BUGS); NFS asks its server on open (nfs(5)).
    fn take_back(&self) -> bool {
        let removed = match File::open(&self.path).and_then(|there| there.metadata()) {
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
            && there.len() <= self.text_len as u64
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
    use std::os::unix::fs::PermissionsExt;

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

        fn at(&self, name: &str) -> PathBuf {
            self.dir.path().canonicalize().unwrap().join(name)
        }

        fn trash_from(&self, transcripts: &str) -> Trashed {
            let (root, needed) = (self.at(transcripts), HashSet::new());
            let trash = Some(&self.trash);
            trash_session_file(trash, &root, "-tmp-demo", SESSION, &needed, &now())
        }

        fn take(&self, file: &Path, rename: fn(&Path, &Path) -> io::Result<()>) -> Trashed {
            self.trash.take(file, SESSION, &now(), rename)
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

    fn now() -> Zoned {
        let five_hours_behind = jiff::tz::TimeZone::fixed(jiff::tz::offset(-5));
        let utc: jiff::Timestamp = "2026-12-28T03:04:05.678Z".parse().unwrap();
        utc.to_zoned(five_hours_behind)
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn a_trashed_session_file_can_be_put_back_where_its_info_says_as_it_was() {
        let place = Place::new(Trash::Freedesktop);
        let file = place.session_file("My déjà 100%", SAID);
        let results = file.with_extension("").join("tool-results");
        fs::create_dir_all(&results).unwrap();

        assert_eq!(place.trash_from("My déjà 100%"), Trashed::Moved);
        assert!(!file.exists() && results.is_dir());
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
        let says = |trashed| match trashed {
            Trashed::Stays(why) => why,
            other => panic!("{other:?}"),
        };
        assert!(says(place.trash_from("projects")).contains("No such file"));
        let (root, needed) = (place.at("projects"), HashSet::new());
        let none = trash_session_file(None, &root, "-tmp-demo", SESSION, &needed, &now());
        assert_eq!(says(none), "this system has no trash");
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
                "could not move {} to the trash {}: Permission denied (os error 13)",
                file.display(),
                place.dir.path().join("Trash").display()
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
