use crate::derive::command::as_read_by_the_shell;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

pub(super) type Folder = Option<Rc<Path>>;

const NOT_ON_A_DISK: [&str; 5] = [
    "/dev/null",
    "/dev/stdout",
    "/dev/stderr",
    "/dev/tty",
    "/dev/fd",
];

#[derive(Debug, Default)]
pub(in crate::derive) struct Place {
    ran_in: Folder,
    project: Vec<Rc<Path>>,
    home: Folder,
}

impl Place {
    pub(in crate::derive) fn new(
        ran_in: Option<&Path>,
        project: &[String],
        home: Option<&Path>,
    ) -> Self {
        let ran_in = ran_in.map(normal);
        let folders = project.iter().map(|folder| normal(Path::new(folder)));
        Place {
            project: folders.chain(ran_in.clone()).collect(),
            ran_in,
            home: home.map(normal),
        }
    }

    pub(super) fn folder(&self) -> Folder {
        self.ran_in.clone()
    }

    pub(super) fn home(&self) -> Folder {
        self.home.clone()
    }

    pub(super) fn is_outside(&self, folder: &Folder, word: &str) -> bool {
        let Some(path) = self.path(folder, word) else {
            return false;
        };
        let is_in = |folder: &Rc<Path>| path.starts_with(folder);
        !self.project.is_empty()
            && !self.project.iter().any(is_in)
            && !NOT_ON_A_DISK.iter().any(|device| path.starts_with(device))
    }

    pub(super) fn path(&self, folder: &Folder, word: &str) -> Folder {
        let (from, path) = match below_home(word) {
            Some(below) => (&self.home, as_read_by_the_shell(&below)?),
            None if word.starts_with('~') => return None,
            None => (
                folder,
                as_read_by_the_shell(word).filter(|path| !path.is_empty())?,
            ),
        };
        if Path::new(&path).is_absolute() {
            return Some(normal(Path::new(&path)));
        }
        Some(normal(&from.as_deref()?.join(path)))
    }
}

fn below_home(word: &str) -> Option<String> {
    let (quote, inside) = match word.strip_prefix('"') {
        Some(inside) => ("\"", inside),
        None => ("", word),
    };
    let variable = ["$HOME", "${HOME}"]
        .into_iter()
        .find_map(|home| inside.strip_prefix(home));
    let below = variable.or_else(|| word.strip_prefix('~'))?;
    let end = below.find('/').unwrap_or(below.len());
    let (joined, path) = below.split_at(end);
    let path = path.trim_start_matches('/');
    matches!(joined, "" | "\"").then(|| format!("{quote}{joined}{path}"))
}

fn normal(path: &Path) -> Rc<Path> {
    let mut normal = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                normal.pop();
            }
            part => normal.push(part),
        }
    }
    normal.into()
}
