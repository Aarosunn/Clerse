use super::super::listed;
use super::{Found, Merged, into_main, not_of_git, reads, remove, too_old};
use crate::App;
use crate::data::store::Store;
use clerse_protocol::{ErrorCode, RpcError};
use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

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

const GIT_2_39: &str = r#"#!/bin/sh
PATH=${PATH#*:}
case " $* " in
    *" version "*) echo "git version 2.39.5" ;;
    *" merge-tree "* | *" --source="*) echo "usage: git" >&2; exit 129 ;;
    *) exec git "$@" ;;
esac
"#;

fn runs_with_git_2_39(test: &str) -> bool {
    const IN_A_CHILD: &str = "CLERSE_TEST_WITH_GIT_2_39";
    if std::env::var_os(IN_A_CHILD).is_some() {
        return true;
    }
    let bin = tempfile::tempdir().unwrap();
    let old = bin.path().join("git");
    std::fs::write(&old, GIT_2_39).unwrap();
    std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        bin.path().display(),
        std::env::var("PATH").unwrap()
    );
    let (_crate, module) = module_path!().split_once("::").unwrap();
    let mut again = std::process::Command::new(std::env::current_exe().unwrap());
    again.args(["--exact", &format!("{module}::{test}")]);
    let output = again.env("PATH", path).env(IN_A_CHILD, "1").output();
    let said = String::from_utf8(output.unwrap().stdout).unwrap();
    assert!(said.contains("1 passed"), "{said}");
    false
}

struct Repo {
    dir: tempfile::TempDir,
    main: PathBuf,
    copy: PathBuf,
}

impl Repo {
    fn with_a_copy() -> Repo {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().canonicalize().unwrap().join("main");
        let copy = main.with_file_name("copy");
        std::fs::create_dir(&main).unwrap();
        git(&main, &["init", "-q", "-b", "main"]);
        git(&main, &["commit", "-q", "--allow-empty", "-m", "one"]);
        git(&main, &["worktree", "add", "-q", copy.to_str().unwrap()]);
        std::fs::write(copy.join("new"), "new").unwrap();
        git(&copy, &["add", "."]);
        git(&copy, &["commit", "-q", "-m", "two"]);
        Repo { dir, main, copy }
    }

    async fn state(&self) -> Vec<String> {
        let mut state = vec![];
        for folder in [&self.main, &self.copy] {
            for asked in [
                &["for-each-ref"][..],
                &["rev-parse", "HEAD"],
                &["status", "--porcelain"],
                &["ls-files", "-s"],
                &["count-objects", "-v"],
            ] {
                state.push(reads(folder).word(asked).await.unwrap());
            }
        }
        state
    }

    async fn merge(&self) -> Result<Merged, RpcError> {
        let app = App::for_test(Store::open(&self.dir.path().join("a.db")).unwrap());
        let listed = listed(&app, self.main.join(".git"), self.main.clone()).await;
        let mut repo = listed.unwrap().unwrap();
        let copy = repo.copies.pop().unwrap();
        let head = copy.tree.head.clone().unwrap();
        into_main(&app, &Found { repo, copy }, &head).await
    }
}

#[tokio::test]
async fn a_git_that_is_too_old_to_merge_is_told_and_nothing_changes() {
    if !runs_with_git_2_39("a_git_that_is_too_old_to_merge_is_told_and_nothing_changes") {
        return;
    }
    let repo = Repo::with_a_copy();
    let before = repo.state().await;
    let refused = repo.merge().await.err().unwrap();
    assert_eq!(refused.code, ErrorCode::BadRequest);
    assert_eq!(
        refused.message,
        "merging needs git 2.40 or newer, and this computer has git 2.39.5"
    );
    assert_eq!(repo.state().await, before);
}

#[tokio::test]
async fn a_branch_that_has_the_commits_needs_no_new_git() {
    if !runs_with_git_2_39("a_branch_that_has_the_commits_needs_no_new_git") {
        return;
    }
    let repo = Repo::with_a_copy();
    git(&repo.main, &["merge", "-q", "copy"]);
    let before = repo.state().await;
    let merged = repo.merge().await.ok().unwrap();
    assert_eq!(merged.branch, "main");
    let head = reads(&repo.copy).word(&["rev-parse", "HEAD"]).await;
    assert_eq!(merged.commit, head.unwrap());
    assert_eq!(repo.state().await, before);
}

#[test]
fn only_a_version_that_can_be_read_and_is_below_2_40_is_too_old() {
    for (said, old) in [
        ("git version 2.39.5\n", Some("2.39.5")),
        ("git version 2.39.5 (Apple Git-154)\n", Some("2.39.5")),
        ("git version 2.34.1\n", Some("2.34.1")),
        ("git version 1.99.0\n", Some("1.99.0")),
        ("git version 2.40.0\n", None),
        ("git version 2.45.0.windows.1\n", None),
        ("git version 2.53.0-rc1\n", None),
        ("git version 3.0.0\n", None),
        ("git version unknown\n", None),
        ("git version 2\n", None),
        ("git version \n", None),
        ("", None),
    ] {
        assert_eq!(too_old(said), old, "{said:?}");
    }
}
