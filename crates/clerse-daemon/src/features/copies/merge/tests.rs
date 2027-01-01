use super::{not_of_git, reads, remove};
use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

fn git(folder: &Path, args: &[&str]) {
    let mut git = std::process::Command::new("git");
    git.args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"]);
    let ran = git.arg("-C").arg(folder).args(args).output().unwrap();
    assert!(ran.status.success(), "{args:?}: {ran:?}");
}

#[tokio::test]
async fn a_rest_that_git_leaves_is_told_as_a_rest() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().canonicalize().unwrap().join("main");
    let copy = main.with_file_name("copy");
    std::fs::create_dir(&main).unwrap();
    git(&main, &["init", "-q", "-b", "main"]);
    git(&main, &["commit", "-q", "--allow-empty", "-m", "one"]);
    std::fs::write(main.join(".git/info/exclude"), "cache/\n").unwrap();
    let path = copy.to_str().unwrap();
    git(&main, &["worktree", "add", "-q", path]);
    let closed = copy.join("cache");
    std::fs::create_dir(&closed).unwrap();
    std::fs::write(closed.join("a"), "a").unwrap();
    let mode = |mode| std::fs::Permissions::from_mode(mode);
    std::fs::set_permissions(&closed, mode(0o555)).unwrap();
    let failed = remove(&main, path, &[]).await.unwrap_err();
    std::fs::set_permissions(&closed, mode(0o755)).unwrap();
    assert!(closed.join("a").exists());
    assert_eq!(reads(&main).trees().await.unwrap().len(), 1);
    let says = format!("git has given up {path} but could not delete all of it");
    assert!(failed.message.starts_with(&says), "{}", failed.message);
}

#[tokio::test]
async fn a_copy_that_git_does_not_begin_to_delete_is_told_with_gits_reason() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().canonicalize().unwrap().join("main");
    let copy = main.with_file_name("copy");
    std::fs::create_dir(&main).unwrap();
    git(&main, &["init", "-q", "-b", "main"]);
    git(&main, &["commit", "-q", "--allow-empty", "-m", "one"]);
    let path = copy.to_str().unwrap();
    git(&main, &["worktree", "add", "-q", path]);
    std::fs::write(copy.join("new"), "new").unwrap();
    let failed = remove(&main, path, &[]).await.unwrap_err();
    assert!(
        failed.message.starts_with("git worktree remove"),
        "{}",
        failed.message
    );
    assert!(copy.join("new").exists());
}

#[test]
fn a_file_whose_name_only_changes_its_case_is_not_in_its_own_way() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("README.md"), "one").unwrap();
    std::fs::hard_link(root.join("README.md"), root.join("Readme.md")).unwrap();
    std::fs::write(root.join("own"), "own").unwrap();
    let set = |files: &[&str]| -> BTreeSet<String> { files.iter().map(|f| (*f).into()).collect() };
    let in_the_way = not_of_git(
        root,
        &set(&["Readme.md", "new", "own"]),
        &set(&["README.md"]),
    );
    assert_eq!(in_the_way, ["own"]);
}
