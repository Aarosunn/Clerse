use super::projects::FOLDER_WAIT;
use crate::App;
use crate::errors::internal;
use crate::in_time::in_place;
use crate::lock::named;
use clerse_protocol::RpcError;
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

const RULES: &str = "CLAUDE.md";
const RULES_FOR_OTHERS: &str = "AGENTS.md";
const UNFINISHED: &str = ".new";
const LONGEST_NAME: usize = 100;

pub(crate) fn are_all_in(app: &App, folder: &str) -> Result<bool, RpcError> {
    let folder = PathBuf::from(folder);
    look(app, move |all| {
        let all = std::path::absolute(all)?;
        let there = all.ancestors().find_map(|a| a.canonicalize().ok());
        Ok(there.is_some_and(|there| there.starts_with(folder)))
    })
}

pub(crate) fn with_folder<T>(
    app: &App,
    project: &str,
    row: impl FnOnce(&str) -> Result<T, RpcError>,
) -> Result<T, RpcError> {
    let all = look(app, |all| {
        crate::create_private_dir(all, 0o700)?;
        let real = all.canonicalize().map_err(|e| named(all, e))?;
        match real.to_str() {
            Some(_) => Ok(real),
            None => Err(named(all, io::Error::other("its path is not valid UTF-8"))),
        }
    })?;
    let projects = app.store.list_projects().map_err(internal)?;
    let of_projects = projects.into_iter().flat_map(|p| [Some(p.path), p.home]);
    let of_projects: Vec<PathBuf> = (of_projects.flatten().map(PathBuf::from))
        .filter(|folder| folder.parent() == Some(&all))
        .collect();
    let name = folder_name(project);
    let make = move || New::make(&all, &name, &of_projects);
    let making = Making::begin(FOLDER_WAIT, make, New::end).map_err(internal)?;
    let folder = (making.folder())
        .ok_or_else(|| no_answer(app))?
        .map_err(internal)?;
    let done = row(&folder.display().to_string());
    making.end(done.is_ok());
    done
}

fn look<T: Send + 'static>(
    app: &App,
    work: impl FnOnce(&Path) -> io::Result<T> + Send + 'static,
) -> Result<T, RpcError> {
    let all = app.clerse_home.clone();
    let looked = (app.looking).run(&app.clerse_home, FOLDER_WAIT, move |_| work(&all));
    looked.ok_or_else(|| no_answer(app))?.map_err(internal)
}

fn no_answer(app: &App) -> RpcError {
    let all = app.clerse_home.display();
    internal(format!("{all} does not answer: is its drive connected?"))
}

fn folder_name(project: &str) -> String {
    let plain = |c: char| match c.is_alphanumeric() || "._-".contains(c) {
        true => c,
        false => '-',
    };
    let mut name: String = project.trim_start_matches('.').chars().map(plain).collect();
    name.truncate(name.floor_char_boundary(LONGEST_NAME));
    match name.is_empty() {
        true => "project".into(),
        false => name,
    }
}

struct Making {
    folder: Receiver<io::Result<PathBuf>>,
    keep: Sender<()>,
    ended: Receiver<()>,
    limit: Duration,
}

impl Making {
    fn begin<T>(
        limit: Duration,
        make: impl FnOnce() -> io::Result<(PathBuf, T)> + Send + 'static,
        end: impl FnOnce(T, bool) + Send + 'static,
    ) -> io::Result<Making> {
        let (tell, folder) = channel();
        let (keep, kept) = channel();
        let (ending, ended) = channel();
        let work = move || {
            let _ending: Sender<()> = ending;
            let (told, made) = match make() {
                Ok((folder, made)) => (tell.send(Ok(folder)), Some(made)),
                Err(e) => (tell.send(Err(e)), None),
            };
            if let Some(made) = made {
                end(made, told.is_ok() && kept.recv().is_ok());
            }
        };
        let thread = std::thread::Builder::new().name("new folder".into());
        thread.spawn(work)?;
        Ok(Making {
            folder,
            keep,
            ended,
            limit,
        })
    }

    fn folder(&self) -> Option<io::Result<PathBuf>> {
        in_place(|| self.folder.recv_timeout(self.limit)).ok()
    }

    fn end(self, is_kept: bool) {
        if is_kept && self.keep.send(()).is_err() {
            eprintln!("clerse-daemon: a new project's folder has no {RULES}");
        }
        drop(self.keep);
        let ended = in_place(|| self.ended.recv_timeout(self.limit));
        if ended == Err(RecvTimeoutError::Timeout) {
            eprintln!("clerse-daemon: a new project's folder waits for its drive");
        }
    }
}

struct New {
    folder: PathBuf,
    unfinished: PathBuf,
}

impl New {
    fn make(all: &Path, name: &str, of_projects: &[PathBuf]) -> io::Result<(PathBuf, New)> {
        let unfinished = claim(all, UNFINISHED, &[])?;
        let folder = fill(&unfinished).and_then(|()| claim(all, name, of_projects));
        match folder {
            Ok(folder) => Ok((folder.clone(), New { folder, unfinished })),
            Err(e) => {
                clear(&unfinished);
                Err(e)
            }
        }
    }

    fn end(self, is_kept: bool) {
        let done = match is_kept {
            true => fs::rename(&self.unfinished, &self.folder),
            false => fs::remove_dir(&self.folder),
        };
        if let Err(e) = &done {
            let folder = self.folder.display();
            eprintln!("clerse-daemon: {folder} was left as it is: {e}");
        }
        if !is_kept || done.is_err() {
            clear(&self.unfinished);
        }
    }
}

fn claim(all: &Path, name: &str, of_projects: &[PathBuf]) -> io::Result<PathBuf> {
    let mut n = 1;
    loop {
        let folder = all.join(match n {
            1 => name.to_owned(),
            _ => format!("{name}-{n}"),
        });
        n += 1;
        match fs::create_dir(&folder) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(named(all, e)),
        }
        let id = |folder: &Path| fs::metadata(folder).map(|is| (is.dev(), is.ino()));
        let made = id(&folder).map_err(|e| named(&folder, e))?;
        if !(of_projects.iter()).any(|other| id(other).is_ok_and(|other| other == made)) {
            return Ok(folder);
        }
        fs::remove_dir(&folder).map_err(|e| named(&folder, e))?;
    }
}

fn fill(unfinished: &Path) -> io::Result<()> {
    let [rules, others] = [RULES, RULES_FOR_OTHERS].map(|file| unfinished.join(file));
    File::create_new(&rules).map_err(|e| named(&rules, e))?;
    symlink(RULES, &others).map_err(|e| named(&others, e))
}

fn clear(unfinished: &Path) {
    let files = [RULES, RULES_FOR_OTHERS].map(|file| fs::remove_file(unfinished.join(file)));
    let failed = files.into_iter().chain([fs::remove_dir(unfinished)]);
    for e in failed.filter_map(Result::err) {
        if e.kind() != io::ErrorKind::NotFound {
            let folder = unfinished.display();
            eprintln!("clerse-daemon: could not remove {folder}: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(60);

    fn names(folder: &Path) -> Vec<String> {
        let all = fs::read_dir(folder).unwrap();
        let mut names: Vec<_> = all
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn what_somebody_wrote_into_a_new_folder_stays_whatever_becomes_of_it() {
        type Write = fn(&Path);
        let writes: [(Write, &[&str]); 4] = [
            (|_| {}, &[]),
            (|f| fs::write(f.join(RULES), "Be kind.").unwrap(), &[RULES]),
            (|f| fs::write(f.join(RULES), "").unwrap(), &[RULES]),
            (|f| fs::create_dir(f.join(".claude")).unwrap(), &[".claude"]),
        ];
        for (write, theirs) in writes {
            for is_kept in [false, true] {
                let dir = tempfile::tempdir().unwrap();
                let (folder, new) = New::make(dir.path(), "x", &[]).unwrap();
                write(&folder);
                new.end(is_kept);
                let case = format!("{theirs:?}, kept: {is_kept}");
                if theirs.is_empty() && !is_kept {
                    assert_eq!(names(dir.path()), [""; 0], "{case}");
                    continue;
                }
                assert_eq!(names(dir.path()), ["x"], "{case}");
                let ours = [RULES_FOR_OTHERS, RULES];
                let want = if theirs.is_empty() { &ours } else { theirs };
                assert_eq!(names(&folder), want, "{case}");
            }
        }
    }

    #[test]
    fn a_folder_that_comes_too_late_is_not_kept() {
        let (go_on, wait) = channel::<()>();
        let (tell, told) = channel();
        let make = move || {
            assert!(wait.recv().is_err());
            Ok((PathBuf::new(), ()))
        };
        let end = move |(), is_kept| tell.send(is_kept).unwrap();
        let making = Making::begin(Duration::from_millis(1), make, end).unwrap();
        assert!(making.folder().is_none());
        drop(making);
        drop(go_on);
        assert_eq!(told.recv_timeout(LONG), Ok(false));
    }

    #[test]
    fn an_end_that_hangs_holds_up_nobody() {
        for is_kept in [false, true] {
            let (go_on, wait) = channel::<()>();
            let (tell, told) = channel();
            let end = move |(), is_kept| {
                assert!(wait.recv().is_err());
                tell.send(is_kept).unwrap();
            };
            let make = || Ok((PathBuf::from("/x"), ()));
            let mut making = Making::begin(LONG, make, end).unwrap();
            assert_eq!(making.folder().unwrap().unwrap(), Path::new("/x"));
            making.limit = Duration::from_millis(1);
            making.end(is_kept);
            assert!(told.try_recv().is_err(), "it still hangs");
            drop(go_on);
            assert_eq!(told.recv_timeout(LONG), Ok(is_kept));
        }
    }
}
