use std::collections::{BTreeSet, HashMap};
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::Path;
use std::process::{Output, Stdio};
use tokio::process::Command;

const NAMES_PROGRAMS: &str = r"^((filter|lfs\.extension|hook)\.|merge\..*\.driver$)";
const MOST_OF_A_REASON: usize = 1000;
const NAMES_ANOTHER_REPOSITORY: [&str; 4] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
];

pub(in crate::features) async fn folder_programs_off(root: &Path) -> Option<Vec<OsString>> {
    let config = git(root)
        .args(["config", "--show-scope", "-z", "--get-regexp"])
        .arg(NAMES_PROGRAMS)
        .output()
        .await
        .ok()?;
    if !matches!(config.status.code(), Some(0 | 1)) {
        return None;
    }
    programs_off(&config.stdout)
}

pub(in crate::features) async fn status(root: &Path) -> Option<Vec<u8>> {
    let out = git(root)
        .args(folder_programs_off(root).await?)
        .args(["status", "--porcelain=v1", "-z"])
        .args(["--untracked-files=all", "--no-renames"])
        .arg("--ignore-submodules=dirty")
        .output()
        .await
        .ok()?;
    out.status.success().then_some(out.stdout)
}

pub(in crate::features) fn git(root: &Path) -> Command {
    let mut git = Command::new("git");
    git.arg("-C").arg(root);
    git.args(["--no-optional-locks", "-c", "core.fsmonitor=false"]);
    git.env("GIT_NO_LAZY_FETCH", "1");
    for elsewhere in NAMES_ANOTHER_REPOSITORY {
        git.env_remove(elsewhere);
    }
    git.stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    git
}

pub(in crate::features) fn writing_git(root: &Path, programs_off: &[OsString]) -> Command {
    let mut git = git(root);
    git.args(programs_off);
    git.args(["-c", "core.hooksPath=/dev/null"]);
    git.args(["-c", "maintenance.auto=false"]);
    git.args(["-c", "submodule.recurse=false"]);
    git.kill_on_drop(false);
    git
}

pub(in crate::features) fn why(output: &Output) -> String {
    let said = String::from_utf8_lossy(&output.stderr);
    match said.trim() {
        "" => output.status.to_string(),
        said => said.chars().take(MOST_OF_A_REASON).collect(),
    }
}

pub(in crate::features) fn filters_off(programs_off: &[OsString]) -> BTreeSet<String> {
    let name = |set: &OsString| {
        let set = set.to_string_lossy();
        let set = set.strip_prefix("filter.")?;
        let name = set.strip_suffix(".smudge=");
        Some(name.or_else(|| set.strip_suffix(".process="))?.to_owned())
    };
    programs_off.iter().filter_map(name).collect()
}

fn programs_off(config: &[u8]) -> Option<Vec<OsString>> {
    let mut users: HashMap<&[u8], &[u8]> = HashMap::new();
    let mut folders: BTreeSet<&[u8]> = BTreeSet::new();
    let mut fields = config.split(|b| *b == 0);
    while let (Some(scope), Some(entry)) = (fields.next(), fields.next()) {
        let end = entry.iter().position(|b| *b == b'\n');
        let (key, value) = entry.split_at(end.unwrap_or(entry.len()));
        if matches!(scope, b"system" | b"global" | b"command") {
            users.insert(key, value);
        } else if key.starts_with(b"lfs.") || key.contains(&b'=') {
            return None;
        } else {
            folders.insert(key);
        }
    }
    let off = |key: &[u8]| {
        if key.starts_with(b"hook.") {
            let name = key.iter().rposition(|b| *b == b'.').unwrap_or(key.len());
            return [&key[..name], b".enabled=false"].concat();
        }
        let value = match users.get(key) {
            Some([_, value @ ..]) => [b"=", value].concat(),
            Some([]) => vec![],
            None if key.starts_with(b"merge.") => b"=false".to_vec(),
            None => b"=".to_vec(),
        };
        [key, &value].concat()
    };
    let off: BTreeSet<_> = folders.into_iter().map(off).collect();
    let set = off.into_iter();
    Some(
        set.flat_map(|set| ["-c".into(), OsString::from_vec(set)])
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};
    use tempfile::TempDir;

    const IN_A_CHILD: &str = "CLERSE_TEST_WITHOUT_USER_SETTINGS";

    fn passes_without_the_users_settings(test: &str) {
        passes_with(test, &[]);
    }

    fn passes_with(test: &str, more: &[(&str, &str)]) {
        let (_crate, test) = test.split_once("::").unwrap();
        let mut again = std::process::Command::new(std::env::current_exe().unwrap());
        again.args(["--exact", test]).env_clear();
        let kept = ["PATH", "TMPDIR"].into_iter();
        again.envs(kept.filter_map(|name| Some((name, std::env::var_os(name)?))));
        again.envs(["GIT_CONFIG_NOSYSTEM", "GIT_ATTR_NOSYSTEM", IN_A_CHILD].map(|k| (k, "1")));
        again.envs(more.iter().copied());
        let output = again.output().unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        let passed = output.status.success() && said.contains("1 passed");
        assert!(passed, "{said}");
    }

    macro_rules! without_the_users_settings {
        ($(#[tokio::test] async fn $name:ident() $test:block)*) => {$(
            #[tokio::test]
            async fn $name() {
                if std::env::var_os(IN_A_CHILD).is_none() {
                    let name = concat!(module_path!(), "::", stringify!($name));
                    return passes_without_the_users_settings(name);
                }
                $test
            }
        )*};
    }

    struct Repo {
        _dir: TempDir,
        root: PathBuf,
        mark: PathBuf,
    }

    impl Repo {
        fn new() -> Repo {
            let dir = tempfile::tempdir().unwrap();
            let (root, mark) = (dir.path().join("repo"), dir.path().join("mark"));
            let repo = Repo {
                _dir: dir,
                root,
                mark,
            };
            repo.init(&repo.root);
            repo
        }

        fn init(&self, at: &Path) {
            std::fs::create_dir(at).unwrap();
            self.git(at, &["init", "-q"]);
            std::fs::write(at.join(".gitattributes"), "* filter=x\n").unwrap();
            std::fs::write(at.join("kept"), "kept\n").unwrap();
            self.commit(at);
        }

        fn commit(&self, at: &Path) {
            self.git(at, &["add", "."]);
            let who = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
            self.git(at, &[&who[..], &["commit", "-qm", "a"]].concat());
        }

        fn git(&self, at: &Path, args: &[&str]) -> String {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(at)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}: {out:?}");
            String::from_utf8(out.stdout).unwrap()
        }

        fn marks(&self) -> String {
            format!("touch '{}'; cat", self.mark.display())
        }

        fn age(&self, file: &str, secs: u64) {
            let file = std::fs::File::options()
                .write(true)
                .open(self.root.join(file));
            let at = SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
            file.unwrap().set_modified(at).unwrap();
        }

        async fn runs_only_with_plain_git(&self, file: &str) -> Option<Vec<u8>> {
            self.age(file, 1000);
            let plain = std::process::Command::new("git")
                .arg("-C")
                .arg(&self.root)
                .arg("status")
                .stdin(Stdio::null())
                .output();
            plain.unwrap();
            assert!(self.mark.exists(), "the trap does not work");
            std::fs::remove_file(&self.mark).unwrap();
            self.age(file, 2000);
            let listed = status(&self.root).await;
            assert!(!self.mark.exists(), "the folder's program ran");
            listed
        }
    }

    without_the_users_settings! {
        #[tokio::test]
        async fn a_filter_of_the_folder_does_not_run_and_the_list_is_still_there() {
            for (key, included) in [("clean", false), ("process", false), ("clean", true)] {
                let repo = Repo::new();
                let key = format!("filter.x.{key}");
                if included {
                    repo.git(&repo.root, &["config", "include.path", "more"]);
                    let set = ["config", "-f", ".git/more", &key, &repo.marks()];
                    repo.git(&repo.root, &set);
                } else {
                    repo.git(&repo.root, &["config", &key, &repo.marks()]);
                }
                repo.git(&repo.root, &["config", "filter.x.required", "true"]);
                std::fs::write(repo.root.join("new"), "new").unwrap();
                let listed = repo.runs_only_with_plain_git("kept").await;
                assert_eq!(listed.unwrap(), b"?? new\0", "{key} {included}");
            }
        }

        #[tokio::test]
        async fn a_filter_of_a_worktree_does_not_run() {
            let repo = Repo::new();
            let on = ["config", "extensions.worktreeConfig", "true"];
            repo.git(&repo.root, &on);
            let set = ["config", "--worktree", "filter.x.clean", &repo.marks()];
            repo.git(&repo.root, &set);
            let listed = repo.runs_only_with_plain_git("kept").await;
            assert_eq!(listed.unwrap(), b"");
        }

        #[tokio::test]
        async fn a_filter_of_a_submodule_does_not_run() {
            let repo = Repo::new();
            let sub = repo.root.join("sub");
            repo.init(&sub);
            repo.commit(&repo.root);
            repo.git(&sub, &["config", "filter.x.clean", &repo.marks()]);
            let listed = repo.runs_only_with_plain_git("sub/kept").await;
            assert_eq!(listed.unwrap(), b"");
        }

        #[tokio::test]
        async fn a_hook_of_the_folder_does_not_run() {
            let repo = Repo::new();
            let hook = repo.root.join(".git/hooks/post-index-change");
            std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
            std::fs::write(&hook, format!("#!/bin/sh\n{}\n", repo.marks())).unwrap();
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
            let listed = repo.runs_only_with_plain_git("kept").await;
            assert_eq!(listed.unwrap(), b"");
        }

        #[tokio::test]
        async fn a_missing_object_is_not_fetched_with_a_program_of_the_folder() {
            let repo = Repo::new();
            let tree = repo.git(&repo.root, &["rev-parse", "HEAD^{tree}"]);
            let (dir, name) = tree.trim().split_at(2);
            let object = repo.root.join(".git/objects").join(dir).join(name);
            std::fs::remove_file(object).unwrap();
            for (key, value) in [
                ("url", "/"),
                ("promisor", "true"),
                ("uploadpack", &repo.marks()),
            ] {
                let key = format!("remote.origin.{key}");
                repo.git(&repo.root, &["config", &key, value]);
            }
            assert_eq!(repo.runs_only_with_plain_git("kept").await, None);
        }

        #[tokio::test]
        async fn a_filter_whose_name_cannot_be_switched_off_means_no_list() {
            let repo = Repo::new();
            std::fs::write(repo.root.join(".gitattributes"), "* filter=a=b\n").unwrap();
            repo.git(&repo.root, &["config", "filter.a=b.clean", &repo.marks()]);
            assert_eq!(repo.runs_only_with_plain_git("kept").await, None);
        }

        #[tokio::test]
        async fn changed_new_and_deleted_files_are_listed() {
            let repo = Repo::new();
            std::fs::write(repo.root.join("gone"), "gone").unwrap();
            repo.commit(&repo.root);
            std::fs::remove_file(repo.root.join("gone")).unwrap();
            std::fs::write(repo.root.join("kept"), "changed").unwrap();
            std::fs::create_dir(repo.root.join("dir")).unwrap();
            std::fs::write(repo.root.join("dir/new"), "new").unwrap();
            let listed = status(&repo.root).await.unwrap();
            assert_eq!(listed, b" D gone\0 M kept\0?? dir/new\0");
        }
    }

    #[tokio::test]
    async fn a_repository_that_the_environment_names_is_not_the_one_looked_at() {
        if std::env::var_os(IN_A_CHILD).is_none() {
            let name = "a_repository_that_the_environment_names_is_not_the_one_looked_at";
            let named = NAMES_ANOTHER_REPOSITORY.map(|name| (name, "/nowhere"));
            return passes_with(&format!("{}::{name}", module_path!()), &named);
        }
        let repo = tempfile::tempdir().unwrap();
        for args in [&["init", "-q"][..], &["add", "."]] {
            let done = git(repo.path()).args(args).status().await;
            assert!(done.unwrap().success(), "{args:?}");
        }
        std::fs::write(repo.path().join("new"), "new").unwrap();
        assert_eq!(status(repo.path()).await.unwrap(), b"?? new\0");
    }

    #[test]
    fn the_users_own_filters_stay_also_where_the_folder_names_the_same_one() {
        let off = |config: &str| programs_off(config.as_bytes());
        let users = "global\0filter.lfs.clean\ngit-lfs clean -- %f\0\
             system\0filter.lfs.required\0global\0lfs.extension.a.clean\nmine\0";
        assert_eq!(off(users).unwrap(), Vec::<OsString>::new());
        let folders = "local\0filter.lfs.clean\nother\0local\0filter.lfs.required\nfalse\0\
             worktree\0filter.it's \"x\".process\nother\0";
        let want = [
            "-c",
            "filter.it's \"x\".process=",
            "-c",
            "filter.lfs.clean=git-lfs clean -- %f",
            "-c",
            "filter.lfs.required",
        ];
        assert_eq!(off(&format!("{users}{folders}")).unwrap(), want);
    }

    #[test]
    fn a_program_the_folder_names_for_git_lfs_means_no_list() {
        let config = b"local\0lfs.extension.a.clean\nother\0";
        assert_eq!(programs_off(config), None);
    }

    #[test]
    fn a_merge_program_fails_and_a_hook_is_off_where_only_the_folder_names_it() {
        let config = "global\0merge.mine.driver\nown %A\0local\0merge.mine.driver\nother\0\
             local\0merge.x.driver\nother\0local\0hook.a b.command\nother\0\
             worktree\0hook.a b.event\npost-merge\0";
        let want = [
            "-c",
            "hook.a b.enabled=false",
            "-c",
            "merge.mine.driver=own %A",
            "-c",
            "merge.x.driver=false",
        ];
        assert_eq!(programs_off(config.as_bytes()).unwrap(), want);
    }

    #[test]
    fn a_filter_is_off_where_the_user_does_not_name_the_same_one() {
        let config = "global\0filter.lfs.process\ngit-lfs\0local\0filter.lfs.process\nother\0\
             local\0filter.lfs.required\ntrue\0local\0filter.a.b.smudge\nother\0\
             local\0filter.c.process\nother\0local\0filter.d.clean\nother\0";
        let off = filters_off(&programs_off(config.as_bytes()).unwrap());
        assert_eq!(off, ["a.b", "c"].map(str::to_owned).into());
    }
}
