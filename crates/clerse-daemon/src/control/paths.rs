//! What is on disk where an edit would write. The CLI only names a path: that can lead somewhere
//! else, or to a file whose text would be lost.

use clerse_protocol::FileChange;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Links and missing names we follow in one path: as many links as Linux does.
const MAX_STEPS: usize = 40;

/// What a user who allows `change` at `path` has to know beside the path, a line each; as it is now.
/// `folder`: where the chat works. `Added`: the file is written whole, there or not.
pub(crate) fn facts(path: &str, folder: &Path, change: FileChange) -> Vec<String> {
    let named = folder.join(path);
    let real = match (change, named.parent(), named.file_name()) {
        // A CLI may read this as the home folder, or not.
        _ if path.starts_with('~') => None,
        // Deleting a link leaves what it leads to.
        (FileChange::Deleted, Some(parent), Some(name)) => real(parent).map(|p| p.join(name)),
        _ => real(&named),
    };
    let Some(real) = real else {
        return vec!["Clerse could not see where this path leads".into()];
    };
    let mut facts = vec![];
    // That the chat's folder itself is behind a link is no news.
    let inside = (named.strip_prefix(folder).ok())
        .and_then(|rest| Some(std::fs::canonicalize(folder).ok()?.join(rest)));
    if real != named && Some(&real) != inside.as_ref() {
        facts.push(format!("this path is really {}", real.display()));
    }
    if change == FileChange::Added
        && let Ok(now) = std::fs::metadata(&real)
        && now.is_file()
    {
        facts.push(format!(
            "replaces the whole file: {} bytes are in it now",
            now.len()
        ));
    }
    facts
}

/// Where a write to `path` ends, also if nothing is there yet: every link and `..` followed. `None`:
/// that cannot be told.
fn real(path: &Path) -> Option<PathBuf> {
    let mut at = path.to_owned();
    let mut missing = vec![]; // the last name first
    for _ in 0..MAX_STEPS {
        match std::fs::canonicalize(&at) {
            Ok(real) => return Some(missing.iter().rev().fold(real, |p, name| p.join(name))),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) => return None,
        }
        match std::fs::read_link(&at) {
            // A link to what is not there: a write makes that.
            Ok(to) => at = at.parent()?.join(to),
            Err(_) => {
                missing.push(at.file_name()?.to_owned());
                at.pop();
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn a_path_that_leads_elsewhere_says_where() {
        let root = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(root.path()).unwrap();
        let (folder, out) = (root.join("p"), root.join("out"));
        for dir in [&folder.join("src"), &out] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(out.join("keys"), "k").unwrap();
        symlink(out.join("keys"), folder.join("notes.txt")).unwrap();
        symlink("../out/later", folder.join("later.txt")).unwrap();
        symlink(&out, folder.join("dir")).unwrap();
        symlink("loop", folder.join("loop")).unwrap();
        let said = |path: &str, change| facts(path, &folder, change);
        let really = |name: &str| vec![format!("this path is really {}/{name}", root.display())];
        let edited = FileChange::Edited;

        assert_eq!(said("notes.txt", edited), really("out/keys"));
        let whole = format!("{}/notes.txt", folder.display());
        assert_eq!(said(&whole, edited), really("out/keys"));
        assert_eq!(said("later.txt", FileChange::Added), really("out/later"));
        assert_eq!(said("dir/new/x", FileChange::Added), really("out/new/x"));
        assert_eq!(said("src/../../out/new", edited), really("out/new"));
        // The link goes, not the file behind it.
        assert_eq!(said("notes.txt", FileChange::Deleted), [""; 0]);
        assert_eq!(said("dir/keys", FileChange::Deleted), really("out/keys"));

        assert_eq!(said("src/new", FileChange::Added), [""; 0]);
        let unseen = ["Clerse could not see where this path leads"];
        for path in ["loop", "no/../x", "~/x", "notes.txt/x"] {
            assert_eq!(said(path, edited), unseen, "{path}");
        }
        // The folder of the chat behind a link: its own files are where they seem.
        symlink(&folder, root.join("link")).unwrap();
        let linked = |path| facts(path, &root.join("link"), edited);
        assert_eq!(linked("src/x"), [""; 0]);
        assert_eq!(linked("notes.txt"), really("out/keys"));
    }

    #[test]
    fn a_whole_file_over_one_that_is_there_says_so() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a"), "12345").unwrap();
        let said = |path, change| facts(path, folder.path(), change);
        assert_eq!(
            said("a", FileChange::Added),
            ["replaces the whole file: 5 bytes are in it now"]
        );
        assert_eq!(said("a", FileChange::Edited), [""; 0]);
        assert_eq!(said("b", FileChange::Added), [""; 0]);
    }
}
