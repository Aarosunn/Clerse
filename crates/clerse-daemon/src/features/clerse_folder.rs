use super::projects::FOLDER_WAIT;
use crate::App;
use crate::errors::internal;
use crate::lock::named;
use clerse_protocol::RpcError;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::symlink;
use std::path::Path;

const RULES: &str = "CLAUDE.md";
const RULES_FOR_OTHERS: &str = "AGENTS.md";
const LONGEST_NAME: usize = 100;

pub(crate) fn with_folder<T>(
    app: &App,
    project: &str,
    row: impl FnOnce(&str) -> Result<T, RpcError>,
) -> Result<T, RpcError> {
    let projects = app.store.list_projects().map_err(internal)?;
    let taken = projects.into_iter().flat_map(|p| [Some(p.path), p.home]);
    let taken: HashSet<String> = taken.flatten().collect();
    let (all, name) = (app.clerse_home.clone(), folder_name(project));
    let work = move |_| Made::new(&all, &name, &taken);
    let mut made = (app.looking.run(&app.clerse_home, FOLDER_WAIT, work))
        .ok_or_else(|| {
            let all = app.clerse_home.display();
            internal(format!("{all} does not answer: is its drive connected?"))
        })?
        .map_err(internal)?;
    let done = row(&made.folder);
    made.is_kept = done.is_ok();
    if !made.is_kept {
        let undo = move |_| drop(made);
        app.looking.run(&app.clerse_home, FOLDER_WAIT, undo);
    }
    done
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

struct Made {
    folder: String,
    is_kept: bool,
}

impl Made {
    fn new(all: &Path, name: &str, taken: &HashSet<String>) -> io::Result<Made> {
        crate::create_private_dir(all, 0o700)?;
        let real = all.canonicalize().map_err(|e| named(all, e))?;
        let no_text = || named(all, io::Error::other("its path is not valid UTF-8"));
        let real = real.to_str().ok_or_else(no_text)?;
        let mut n = 1;
        let folder = loop {
            let folder = Path::new(real).join(match n {
                1 => name.to_owned(),
                _ => format!("{name}-{n}"),
            });
            n += 1;
            let folder = folder.display().to_string();
            if taken.contains(&folder) {
                continue;
            }
            match fs::create_dir(&folder) {
                Ok(()) => break folder,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(named(real.as_ref(), e)),
            }
        };
        let [rules, others] = [RULES, RULES_FOR_OTHERS].map(|f| Path::new(&folder).join(f));
        let made = Made {
            folder,
            is_kept: false,
        };
        File::create_new(&rules).map_err(|e| named(&rules, e))?;
        symlink(RULES, &others).map_err(|e| named(&others, e))?;
        Ok(made)
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        if !self.is_kept
            && let Err(e) = remove_if_as_made(Path::new(&self.folder))
        {
            eprintln!("clerse-daemon: could not remove {}: {e}", self.folder);
        }
    }
}

fn remove_if_as_made(folder: &Path) -> io::Result<()> {
    let mut ours = vec![];
    for file in fs::read_dir(folder)? {
        let file = file?;
        let (path, is) = (file.path(), file.metadata()?);
        let is_ours = match file.file_name().to_str() {
            Some(RULES) => is.is_file() && is.len() == 0,
            Some(RULES_FOR_OTHERS) => is.is_symlink() && fs::read_link(&path)? == Path::new(RULES),
            _ => false,
        };
        if !is_ours {
            return Ok(());
        }
        ours.push(path);
    }
    for file in ours {
        fs::remove_file(file)?;
    }
    fs::remove_dir(folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::in_time::Late;
    use std::path::PathBuf;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn a_folder_goes_again_only_as_it_was_made() {
        let dir = tempfile::tempdir().unwrap();
        type Change = fn(&Path);
        let changes: [(Change, bool); 6] = [
            (|_| {}, false),
            (
                |f| fs::remove_file(f.join(RULES_FOR_OTHERS)).unwrap(),
                false,
            ),
            (|f| fs::write(f.join(RULES), "Be kind.").unwrap(), true),
            (|f| fs::write(f.join("notes.md"), "").unwrap(), true),
            (|f| fs::create_dir(f.join(".claude")).unwrap(), true),
            (
                |f| {
                    fs::remove_file(f.join(RULES_FOR_OTHERS)).unwrap();
                    symlink("mine.md", f.join(RULES_FOR_OTHERS)).unwrap();
                },
                true,
            ),
        ];
        for (at, (change, stays)) in changes.into_iter().enumerate() {
            let made = Made::new(dir.path(), "x", &HashSet::new()).unwrap();
            let folder = PathBuf::from(&made.folder);
            change(&folder);
            let files = |f: &Path| fs::read_dir(f).map(Iterator::count).ok();
            let before = files(&folder);
            drop(made);
            assert_eq!(files(&folder), before.filter(|_| stays), "change {at}");
        }
    }
    #[test]
    fn a_folder_that_comes_too_late_goes_again() {
        let dir = tempfile::tempdir().unwrap();
        let all = dir.path().to_owned();
        let late = Late::default();
        let (go_on, wait) = channel::<()>();
        let work = move |_| {
            assert!(wait.recv().is_err());
            Made::new(&all, "x", &HashSet::new())
        };
        let made = late.run(dir.path(), Duration::from_millis(1), work);
        assert!(made.is_none());
        drop(go_on);
        while late.is_at_work(dir.path()) {
            std::thread::yield_now();
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
