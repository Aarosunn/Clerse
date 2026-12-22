//! Whether this program was installed again while it runs. The daemon outlives the app, and two
//! builds of one release tell nothing apart by their version: the file does.

use std::path::{Path, PathBuf};

/// The file this program was started from.
pub(crate) struct Program {
    path: PathBuf,
    id: Id,
}

#[cfg(unix)]
type Id = (u64, u64);
#[cfg(not(unix))]
type Id = std::time::SystemTime;

/// Which file is at `path`. A running program keeps its own, so no later one gets the same.
fn id(path: &Path) -> std::io::Result<Id> {
    let file = std::fs::metadata(path)?;
    #[cfg(unix)]
    return Ok({
        use std::os::unix::fs::MetadataExt;
        (file.dev(), file.ino())
    });
    #[cfg(not(unix))]
    file.modified()
}

impl Program {
    /// Asked at the start: later the system may not know the path any more.
    pub(crate) fn this() -> Option<Program> {
        Program::at(std::env::current_exe().ok()?)
    }

    fn at(path: PathBuf) -> Option<Program> {
        let id = id(&path).ok()?;
        Some(Program { path, id })
    }

    /// Another file is at its place. None there: it was removed, so nothing can take over.
    pub(crate) fn replaced(&self) -> bool {
        id(&self.path).is_ok_and(|now| now != self.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_knows_that_another_file_is_in_its_place() {
        let dir = tempfile::tempdir().unwrap();
        let (path, new) = (dir.path().join("daemon"), dir.path().join("new"));
        std::fs::write(&path, "one").unwrap();
        let program = Program::at(path.clone()).unwrap();
        assert!(!program.replaced());
        // The same bytes, renamed into place, as a package manager does.
        std::fs::write(&new, "one").unwrap();
        std::fs::rename(&new, &path).unwrap();
        assert!(program.replaced());
        std::fs::remove_file(&path).unwrap();
        assert!(!program.replaced(), "removed: nothing to go on with");
    }
}
