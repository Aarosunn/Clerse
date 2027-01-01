use std::fs::read_to_string;
use std::path::{Path, PathBuf};

fn named_in(file: &Path, label: &str) -> Option<PathBuf> {
    let text = read_to_string(file).ok()?;
    let to = text.trim_end().strip_prefix(label)?;
    Some(file.parent()?.join(to))
}

pub(crate) fn branch_of_main_folder(copy: &Path) -> Option<Option<String>> {
    let of_copy = named_in(&copy.join(".git"), "gitdir: ")?;
    let of_main = named_in(&of_copy.join("commondir"), "")?;
    let head = read_to_string(of_main.join("HEAD")).ok()?;
    let branch = head.trim_end().strip_prefix("ref: refs/heads/");
    Some(branch.map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{create_dir_all, write};

    #[test]
    fn the_branch_of_the_main_folder_is_found_from_its_copy() {
        let dir = tempfile::tempdir().unwrap();
        let (main, copy) = (dir.path().join("w/.git"), dir.path().join("copy"));
        let of_copy = main.join("worktrees/copy");
        create_dir_all(&of_copy).unwrap();
        create_dir_all(&copy).unwrap();
        write(
            copy.join(".git"),
            format!("gitdir: {}\n", of_copy.display()),
        )
        .unwrap();
        write(of_copy.join("commondir"), "../..\n").unwrap();
        write(of_copy.join("HEAD"), "ref: refs/heads/fix\n").unwrap();
        write(main.join("HEAD"), "ref: refs/heads/release/2\n").unwrap();
        let found = || branch_of_main_folder(&copy);
        assert_eq!(found(), Some(Some("release/2".into())));
        write(main.join("HEAD"), "c0ffee\n").unwrap();
        assert_eq!(found(), Some(None), "no branch is checked out");
        std::fs::remove_file(copy.join(".git")).unwrap();
        assert_eq!(found(), None, "the copy is gone");
    }
}
