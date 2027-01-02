mod running;
mod start;
mod teller;

use self::running::Running;
use self::start::Start;
use self::teller::Teller;
use crate::data::store::trial;
use crate::{DB_FILE, bridge};
use clerse_protocol::{InstallLine, Installing, Work, release};
use std::cmp::Ordering;
use std::ffi::OsStr;
use std::fs::{self, DirEntry, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

pub(crate) const PROGRAM: &str = "clerse-daemon";
const RELEASE: &str = env!("CARGO_PKG_VERSION");
const LONGEST_SOCKET_PATH: usize = 107;
const A_DAY: Duration = Duration::from_secs(24 * 60 * 60);
const KILLED_TWICE: &str = "Clerse there ended twice without being told to. If that system ends all \
                            programs when you log out, run `loginctl enable-linger` there.";

enum No {
    Busy(Work),
    Newer(String),
    Failed(String),
}

impl From<String> for No {
    fn from(why: String) -> No {
        No::Failed(why)
    }
}

impl No {
    fn line(self) -> InstallLine {
        match self {
            No::Busy(work) => InstallLine {
                work: Some(work),
                ..InstallLine::new(Installing::Busy)
            },
            No::Newer(release) => InstallLine {
                release: Some(release),
                ..InstallLine::new(Installing::Newer)
            },
            No::Failed(why) => InstallLine {
                why: Some(why),
                ..InstallLine::new(Installing::Failed)
            },
        }
    }
}

fn done(release: String, why: Option<String>) -> InstallLine {
    InstallLine {
        release: Some(release),
        why,
        ..InstallLine::new(Installing::Done)
    }
}

pub fn install(force: bool) -> ExitCode {
    let tell = Teller::start(io::stdout());
    let place = Place::of_this_program().map_err(No::Failed);
    let end = place.and_then(|place| place.install(force, &tell));
    tell.end(end.unwrap_or_else(No::line));
    ExitCode::SUCCESS
}

struct Place {
    root: PathBuf,
    build: String,
}

struct Old {
    program: PathBuf,
    socket: PathBuf,
}

fn failed(what: &str) -> impl Fn(io::Error) -> String {
    move |e| format!("Clerse can't {what}: {e}")
}

impl Place {
    fn of_this_program() -> Result<Place, String> {
        let program = std::env::current_exe().map_err(failed("find its own program"))?;
        let root = program.ancestors().nth(2);
        match (root, bridge::build()) {
            (Some(root), Some(build)) => Ok(Place {
                root: root.to_owned(),
                build,
            }),
            _ => Err(format!(
                "{} does not lie in a folder that Clerse installed.",
                program.display()
            )),
        }
    }

    fn install(&self, force: bool, tell: &Teller) -> Result<InstallLine, No> {
        let is_current = self.current().as_deref() == Some(self.build.as_str());
        let _lock = self.lock(tell)?;
        let data = self.data_folder()?;
        let db = data.join(DB_FILE);
        trial::remove(&db).map_err(failed("remove an old trial copy"))?;
        let running = Running::find(&db)?;
        let age = running.as_ref().map(Running::against_ours);
        match (running, age) {
            (Some(daemon), Some(Ordering::Greater)) => Err(No::Newer(daemon.version.version)),
            (Some(daemon), Some(Ordering::Equal)) if is_current => {
                Ok(done(daemon.version.version, None))
            }
            (None, _) if is_current => Ok(self.start_current(&data, tell)?),
            (running, _) => match self.release_of_current() {
                Some(there) if release(&there) > release(RELEASE) => Err(No::Newer(there)),
                _ => self.replace(running, force, &data, tell),
            },
        }
    }

    fn lock(&self, tell: &Teller) -> Result<File, String> {
        let no = failed("lock its folder there");
        let mut open = OpenOptions::new();
        let open = open.create(true).append(true).mode(0o600);
        let lock = open.open(self.root.join("install.lock")).map_err(&no)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                tell.doing("Clerse is being installed there already");
                lock.lock().map_err(&no)?;
            }
            Err(TryLockError::Error(e)) => return Err(no(e)),
        }
        Ok(lock)
    }

    fn data_folder(&self) -> Result<PathBuf, String> {
        let no = failed("use its data folder there");
        let link = self.root.join("data");
        if !link.is_symlink() {
            let data = std::path::absolute(clerse_protocol::data_dir()).map_err(&no)?;
            symlink(data, &link).map_err(&no)?;
        }
        let data = self.root.join(fs::read_link(&link).map_err(&no)?);
        let longest = crate::communication::agent_socket::beside(&socket_in(&data));
        if longest.as_os_str().as_bytes().len() > LONGEST_SOCKET_PATH {
            return Err(format!(
                "Clerse can't run there: the path of its data folder is too long for a socket ({}).",
                data.display()
            ));
        }
        crate::create_private_dir(&data, 0o700).map_err(&no)?;
        Ok(data)
    }

    fn program(&self, build: &str) -> PathBuf {
        self.root.join(build).join(PROGRAM)
    }

    fn current(&self) -> Option<String> {
        let build = fs::read_link(self.root.join("current")).ok()?;
        let build = build.to_str()?;
        bridge::is_build(build).then(|| build.to_owned())
    }

    fn release_of_current(&self) -> Option<String> {
        let mut program = std::process::Command::new(self.program(&self.current()?));
        let said = program.arg("--version").output().ok()?.stdout;
        let said = String::from_utf8(said).ok()?;
        Some(said.strip_prefix(PROGRAM)?.trim().to_owned())
    }

    fn start_current(&self, data: &Path, tell: &Teller) -> Result<InstallLine, String> {
        let hint = trial::was_killed_twice(&data.join(DB_FILE)).then(|| KILLED_TWICE.to_owned());
        let build = self.current().unwrap_or_else(|| self.build.clone());
        let started = Start {
            program: &self.program(&build),
            data,
            socket: &socket_in(data),
        };
        Ok(done(started.run(tell)?.version, hint))
    }

    fn replace(
        &self,
        running: Option<Running>,
        force: bool,
        data: &Path,
        tell: &Teller,
    ) -> Result<InstallLine, No> {
        if let Some(daemon) = &running
            && daemon.version.work.any()
            && !force
        {
            return Err(No::Busy(daemon.version.work));
        }
        let db = data.join(DB_FILE);
        if db.exists() {
            tell.doing("Trying the new version on a copy of your canvases");
            trial::run(&db).map_err(|e| {
                format!("The new version can't use your canvases there, so nothing changed: {e}")
            })?;
        }
        self.to_disk()
            .map_err(failed("write its programs to the disk there"))?;
        let before = self.current();
        let old = (running.as_ref().and_then(Running::old)).or_else(|| {
            let program = self.program(before.as_deref()?);
            let socket = socket_in(data);
            Some(Old { program, socket })
        });
        if running.is_some() && old.is_none() {
            let why = "Clerse can't tell which program runs there, so it could not bring it back. \
                       End clerse-daemon there by hand, then try again.";
            return Err(why.to_owned().into());
        }
        let schema = trial::schema(&db);
        if let Some(daemon) = running {
            tell.doing("Ending the old version");
            daemon.stop(force)?;
        }
        match self.switch_and_start(data, tell) {
            Ok(release) => {
                self.remove_old_builds(before.as_deref());
                Ok(done(release, None))
            }
            Err(why) if schema.is_some() && trial::schema(&db) > schema => {
                Err(No::Failed(upgraded_already(&db, &why)))
            }
            Err(why) => Err(No::Failed(self.put_back(before, old, data, &why, tell))),
        }
    }

    fn switch_and_start(&self, data: &Path, tell: &Teller) -> Result<String, String> {
        self.name_current(&self.build)
            .map_err(failed("switch to the new version"))?;
        let new = Start {
            program: &self.program(&self.build),
            data,
            socket: &socket_in(data),
        };
        Ok(new.run(tell)?.version)
    }

    fn put_back(
        &self,
        before: Option<String>,
        old: Option<Old>,
        data: &Path,
        why: &str,
        tell: &Teller,
    ) -> String {
        let named = match before {
            Some(build) => self.name_current(&build),
            None => fs::remove_file(self.root.join("current")),
        };
        let started = old.map(|old| {
            let start = Start {
                program: &old.program,
                data,
                socket: &old.socket,
            };
            start.run(tell)
        });
        let old = match (named, started) {
            (Err(e), _) => format!("The old version can't be put back: {e}"),
            (_, Some(Ok(_))) => "The old version runs again.".into(),
            (_, Some(Err(e))) => format!("The old version does not start either: {e}"),
            (_, None) => "Nothing of Clerse runs there.".into(),
        };
        format!("The new version does not start there: {why}. {old}")
    }

    fn name_current(&self, build: &str) -> io::Result<()> {
        let new = self.root.join("current.new");
        remove_if_there(&new)?;
        symlink(build, &new)?;
        fs::rename(&new, self.root.join("current"))?;
        File::open(&self.root)?.sync_all()
    }

    fn to_disk(&self) -> io::Result<()> {
        let folder = self.root.join(&self.build);
        for file in fs::read_dir(&folder)? {
            File::open(file?.path())?.sync_all()?;
        }
        File::open(folder)?.sync_all()
    }

    fn remove_old_builds(&self, last: Option<&str>) {
        let is_old = |folder: &DirEntry| {
            let name = folder.file_name();
            let name = name.to_str().unwrap_or_default();
            let (build, rest) = name.split_at_checked(bridge::BUILD_LEN).unwrap_or_default();
            bridge::is_build(build)
                && match rest {
                    "" => build != self.build && Some(build) != last,
                    _ => rest.starts_with(".part-") && is_older_than_a_day(folder),
                }
        };
        let folders = fs::read_dir(&self.root).into_iter().flatten().flatten();
        for folder in folders.filter(|f| f.file_type().is_ok_and(|t| t.is_dir()) && is_old(f)) {
            if let Err(e) = fs::remove_dir_all(folder.path()) {
                eprintln!("clerse-daemon: an old version is not removed: {e}");
            }
        }
    }
}

fn is_older_than_a_day(folder: &DirEntry) -> bool {
    let changed = folder.metadata().and_then(|about| about.modified());
    changed.is_ok_and(|at| at.elapsed().is_ok_and(|age| age > A_DAY))
}

fn socket_in(data: &Path) -> PathBuf {
    data.join("clerse.sock")
}

fn remove_if_there(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn upgraded_already(db: &Path, why: &str) -> String {
    let copy = trial::newest_copy(db);
    let copy = copy.as_deref().and_then(Path::file_name);
    let copy = copy.map_or_else(String::new, |copy: &OsStr| {
        let folder = db.parent().unwrap_or(db).display();
        format!(" The copy from before is {} in {folder}.", copy.display())
    });
    format!(
        "The new version does not start there: {why}. Your canvases are upgraded already, so the old \
         version can't read them.{copy}"
    )
}
