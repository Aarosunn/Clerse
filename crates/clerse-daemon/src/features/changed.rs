use crate::App;
use crate::drivers::Folders;
use crate::drivers::process::AbortOnDrop;
use crate::execution::reply;
use crate::features::folder::Folder;
use clerse_protocol::{ChangedFiles, NodeId, ToolCall, ToolKind};
use std::collections::{BTreeSet, HashMap};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use tokio::task::JoinHandle;

pub(in crate::features) mod git;

const GIT_LIMIT: Duration = Duration::from_secs(3);
const MOST_PATHS: usize = 5000;
const CLOCK_TICK: Duration = Duration::from_millis(20);

type Seen = Option<(u64, SystemTime)>;
type Snapshot = HashMap<PathBuf, Seen>;

#[derive(Default)]
pub(crate) struct Running(Mutex<Vec<(PathBuf, Arc<AtomicBool>)>>);

struct Entry {
    app: Arc<App>,
    root: PathBuf,
    shared: Arc<AtomicBool>,
}

impl Entry {
    fn join(app: &Arc<App>, root: PathBuf) -> Entry {
        let shared = Arc::new(AtomicBool::new(false));
        let mut running = app
            .changing
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (_, other) in running.iter().filter(|(r, _)| *r == root) {
            other.store(true, Ordering::Relaxed);
            shared.store(true, Ordering::Relaxed);
        }
        running.push((root.clone(), shared.clone()));
        drop(running);
        Entry {
            app: app.clone(),
            root,
            shared,
        }
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        let mut running = self
            .app
            .changing
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        running.retain(|(_, flag)| !Arc::ptr_eq(flag, &self.shared));
    }
}

pub(crate) struct Watch(Vec<Look>);

struct Look {
    entry: Entry,
    since: SystemTime,
    start: AbortOnDrop<Option<Snapshot>>,
}

pub(crate) type Found = JoinHandle<Option<ChangedFiles>>;

impl Watch {
    pub(crate) fn begin(app: &Arc<App>, folders: &Folders) -> Option<Watch> {
        let repos = [&folders.works_in].into_iter().chain(&folders.others);
        let roots: BTreeSet<&Path> = (repos.map(Folder::named))
            .filter_map(|repo| repo.ancestors().find(|d| d.join(".git").exists()))
            .collect();
        let looks: Vec<_> = roots.iter().map(|root| Look::begin(app, root)).collect();
        (!looks.is_empty()).then_some(Watch(looks))
    }

    pub(crate) fn end(self, edited: BTreeSet<PathBuf>) -> Found {
        let edited = Arc::new(edited);
        let roots: Vec<_> = self.0.iter().map(|look| look.entry.root.clone()).collect();
        let looks: Vec<_> = (self.0.into_iter())
            .map(|look| look.end(edited.clone(), &roots))
            .collect();
        tokio::spawn(async move {
            let mut all: Option<ChangedFiles> = None;
            for look in looks {
                let Ok(Some(found)) = look.await else {
                    continue;
                };
                let all = all.get_or_insert_default();
                all.paths.extend(found.paths);
                all.shared |= found.shared;
            }
            if let Some(all) = &mut all {
                all.paths.sort();
            }
            all
        })
    }
}

impl Look {
    fn begin(app: &Arc<App>, root: &Path) -> Look {
        let since = SystemTime::now();
        let entry = Entry::join(app, root.to_path_buf());
        let start = AbortOnDrop(tokio::spawn(snapshot(entry.root.clone(), vec![])));
        Look {
            entry,
            since,
            start,
        }
    }

    fn end(self, edited: Arc<BTreeSet<PathBuf>>, roots: &[PathBuf]) -> Found {
        let Look {
            entry,
            since,
            mut start,
        } = self;
        let root = entry.root.clone();
        let is_inside = |other: &&PathBuf| **other != root && other.starts_with(&root);
        let inner: Vec<_> = roots.iter().filter(is_inside).cloned().collect();
        let shared = entry.shared.load(Ordering::Relaxed);
        drop(entry);
        tokio::spawn(async move {
            let before = (&mut start.0).await.ok().flatten();
            let also = before.iter().flat_map(|b| b.keys().cloned()).collect();
            let mut after = snapshot(root, also).await?;
            after.retain(|path, _| !inner.iter().any(|repo| path.starts_with(repo)));
            let paths = changed(before.as_ref(), &after, since, &edited);
            (!paths.is_empty()).then_some(ChangedFiles { paths, shared })
        })
    }
}

pub(crate) fn may_write_unnamed(tool: &ToolCall) -> bool {
    let is_command = tool.input.get("command").is_some();
    is_command
        || matches!(
            tool.kind,
            ToolKind::Command | ToolKind::Agent | ToolKind::Other
        )
}

pub(crate) fn edited<'a>(
    tools: impl Iterator<Item = &'a ToolCall>,
    cwd: &Path,
) -> BTreeSet<PathBuf> {
    let mut paths = BTreeSet::new();
    for t in tools.filter(|t| t.kind == ToolKind::Edit && t.applied()) {
        let named = ["file_path", "notebook_path"].map(|k| t.input.get(k).and_then(|v| v.as_str()));
        let patched = t.files.iter().map(|f| Some(f.path.as_str()));
        paths.extend(
            named
                .into_iter()
                .chain(patched)
                .flatten()
                .map(|p| cwd.join(p)),
        );
    }
    paths
}

pub(crate) async fn tell(app: &App, node: NodeId, found: Option<Found>) -> Option<ChangedFiles> {
    let Ok(Some(files)) = found?.await else {
        return None;
    };
    reply::change_late(app, node, |n| {
        n.content.changed_files = Some(files.clone());
        true
    });
    Some(files)
}

async fn snapshot(root: PathBuf, also: Vec<PathBuf>) -> Option<Snapshot> {
    let status = tokio::time::timeout(GIT_LIMIT, git::status(&root));
    let out = status.await.ok()??;
    let stat = move || {
        let listed: Vec<&[u8]> = (out.split(|b| *b == 0))
            .filter_map(|entry| entry.get(3..).filter(|p| !p.is_empty()))
            .collect();
        if listed.len() > MOST_PATHS {
            return None;
        }
        let listed = listed.into_iter().map(|p| root.join(OsStr::from_bytes(p)));
        let paths: BTreeSet<PathBuf> = listed.chain(also).collect();
        let seen = paths.into_iter().map(|p| {
            let now = seen(&p);
            (p, now)
        });
        Some(seen.collect())
    };
    tokio::task::spawn_blocking(stat).await.ok()?
}

fn seen(path: &Path) -> Seen {
    let m = std::fs::symlink_metadata(path).ok()?;
    Some((m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH)))
}

fn changed(
    before: Option<&Snapshot>,
    after: &Snapshot,
    since: SystemTime,
    edited: &BTreeSet<PathBuf>,
) -> Vec<String> {
    let since = match before {
        Some(_) => since,
        None => since.checked_sub(CLOCK_TICK).unwrap_or(since),
    };
    let written = |now: &Seen| now.is_some_and(|(_, at)| at >= since);
    let mut paths: Vec<String> = (after.iter())
        .filter(|&(path, now)| {
            let differs = before.is_some_and(|b| b.get(path) != Some(now));
            written(now) || differs
        })
        .filter(|&(path, _)| !edited.contains(path))
        .map(|(path, _)| path.to_string_lossy().into_owned())
        .collect();
    paths.sort();
    paths
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::same_folder;
    use clerse_protocol::{NodeStatus, Role};

    const START: SystemTime = SystemTime::UNIX_EPOCH;

    #[expect(
        clippy::unnecessary_wraps,
        reason = "a `Seen` beside the `None` of a gone file"
    )]
    fn at(secs: u64) -> Seen {
        Some((1, START + Duration::from_secs(secs)))
    }

    fn snap(entries: &[(&str, Seen)]) -> Snapshot {
        (entries.iter())
            .map(|(p, s)| (PathBuf::from(p), *s))
            .collect()
    }

    #[test]
    fn written_since_the_start_or_not_as_it_was_counts_and_an_edit_rows_file_does_not() {
        let since = START + Duration::from_secs(100);
        let before = snap(&[("/w/old", at(5)), ("/w/gone", at(5)), ("/w/kept", at(5))]);
        let after = snap(&[
            ("/w/old", at(5)),
            ("/w/gone", None),
            ("/w/kept", at(5)),
            ("/w/new", at(101)),
            ("/w/edited", at(101)),
            ("/w/clean before", at(6)),
        ]);
        let edited = BTreeSet::from([PathBuf::from("/w/edited")]);
        let found = changed(Some(&before), &after, since, &edited);
        assert_eq!(found, ["/w/clean before", "/w/gone", "/w/new"]);
    }

    #[test]
    fn without_a_start_only_what_was_written_since_counts() {
        let since = START + Duration::from_secs(100);
        let after = snap(&[("/w/old", at(5)), ("/w/gone", None), ("/w/new", at(100))]);
        let found = changed(None, &after, since, &BTreeSet::new());
        assert_eq!(found, ["/w/new"]);
    }

    #[test]
    fn a_write_a_tick_before_the_clock_we_read_counts_unless_the_start_saw_it() {
        let since = START + Duration::from_secs(100);
        let after = snap(&[("/w/a", Some((1, since - Duration::from_millis(5))))]);
        assert_eq!(changed(None, &after, since, &BTreeSet::new()), ["/w/a"]);
        let before = after.clone();
        let found = changed(Some(&before), &after, since, &BTreeSet::new());
        assert!(
            found.is_empty(),
            "the start saw it so: it was written before"
        );
    }

    #[cfg(target_os = "linux")]
    fn git_status_in(root: &Path) -> Option<PathBuf> {
        let runs = |process: &PathBuf| {
            let line = std::fs::read(process.join("cmdline")).unwrap_or_default();
            let args: Vec<&[u8]> = line.split(|b| *b == 0).collect();
            args.contains(&b"status".as_slice()) && args.contains(&root.as_os_str().as_bytes())
        };
        let all = std::fs::read_dir("/proc").unwrap().flatten();
        all.map(|e| e.path()).find(runs)
    }

    #[cfg(target_os = "linux")]
    async fn while_the_clock_stands(what: &str, is: impl Fn() -> bool) {
        let since = std::time::Instant::now();
        while !is() {
            assert!(since.elapsed() < Duration::from_secs(10), "{what}");
            tokio::task::yield_now().await;
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(start_paused = true)]
    async fn a_look_nobody_needs_ends_its_git() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        let index = root.join(".git/index");
        let run = |program: &str, args: &[&str], path: &Path| {
            let mut run = std::process::Command::new(program);
            assert!(run.args(args).arg(path).status().unwrap().success());
        };
        run("git", &["init", "-q"], &root);
        run("mkfifo", &[], &index);
        let app = App::for_test(crate::data::store::Store::open(&dir.path().join("m.db")).unwrap());

        let watch = Watch::begin(&app, &Folders::unread(&root)).unwrap();
        while_the_clock_stands("git waits for its index", || git_status_in(&root).is_some()).await;
        drop(watch);
        while_the_clock_stands("git ended with the reply", || {
            git_status_in(&root).is_none()
        })
        .await;
    }

    fn init(root: &Path) {
        let mut git = std::process::Command::new("git");
        let made = git.args(["init", "-q"]).arg(root).status();
        assert!(made.unwrap().success());
    }

    async fn begun(app: &Arc<App>, folders: &Folders) -> Watch {
        let watch = Watch::begin(app, folders).unwrap();
        while !watch.0.iter().all(|look| look.start.0.is_finished()) {
            tokio::task::yield_now().await;
        }
        watch
    }

    #[tokio::test]
    async fn only_another_turn_where_files_changed_makes_them_shared() {
        let dir = tempfile::tempdir().unwrap();
        let [one, two] = ["one", "two"].map(|name| dir.path().join(name));
        [&one, &two].into_iter().for_each(|root| init(root));
        let app = App::for_test(crate::data::store::Store::open(&dir.path().join("m.db")).unwrap());
        let both = Folders {
            others: vec![Folder::unread(&two)],
            ..Folders::unread(&one)
        };
        for (writes, shared) in [(vec![&one], false), (vec![&one, &two], true)] {
            let watch = begun(&app, &both).await;
            let _beside = Watch::begin(&app, &Folders::unread(&two)).unwrap();
            let files: Vec<_> = (writes.into_iter())
                .map(|root| root.join(format!("{shared}")))
                .collect();
            for file in &files {
                std::fs::write(file, "").unwrap();
            }
            let paths = files.iter().map(|file| file.display().to_string());
            let want = ChangedFiles {
                paths: paths.collect(),
                shared,
            };
            assert_eq!(watch.end(BTreeSet::new()).await.unwrap(), Some(want));
        }
    }

    #[tokio::test]
    async fn a_repo_that_git_cannot_read_leaves_the_others_their_list() {
        let dir = tempfile::tempdir().unwrap();
        let [good, broken] = ["good", "broken"].map(|name| dir.path().join(name));
        init(&good);
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(broken.join(".git"), "gitdir: nowhere").unwrap();
        let app = App::for_test(crate::data::store::Store::open(&dir.path().join("m.db")).unwrap());
        let both = Folders {
            others: vec![Folder::unread(&good)],
            ..Folders::unread(&broken)
        };
        let watch = begun(&app, &both).await;
        for root in [&good, &broken] {
            std::fs::write(root.join("a"), "").unwrap();
        }
        let found = watch.end(BTreeSet::new()).await.unwrap().unwrap();
        assert_eq!(found.paths, [good.join("a").display().to_string()]);
    }

    fn git(folder: &Path, args: &[&str]) {
        let mut git = std::process::Command::new("git");
        git.arg("-C").arg(folder);
        git.args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"]);
        assert!(git.args(args).status().unwrap().success());
    }

    #[tokio::test]
    async fn a_copy_that_a_command_makes_inside_the_repo_is_no_change_of_the_repo() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        init(&repo);
        git(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);
        let app = App::for_test(crate::data::store::Store::open(&dir.path().join("m.db")).unwrap());
        let project = app.store.add_project("/p", "p").unwrap().id;
        let chats = [(); 2].map(|()| {
            let (role, done) = (Role::User, NodeStatus::Done);
            let node = (app.store).insert_node(project, None, role, done, Default::default());
            node.unwrap().id
        });
        let told = || chats.map(|chat| app.store.waiting_notes(chat).unwrap().len());
        let copies = [".copies/a", ".copies/b"];
        let add = copies.map(|copy| vec!["worktree", "add", "-q", copy]);
        let remove = copies.map(|copy| vec!["worktree", "remove", copy]);
        for commands in [add, remove] {
            for (chat, command) in chats.into_iter().zip(commands) {
                let watch = begun(&app, &Folders::unread(&repo)).await;
                git(&repo, &command);
                let found = watch.end(BTreeSet::new()).await.unwrap().unwrap();
                same_folder::edited(&app, chat, &repo, found.paths.iter().map(Path::new));
                assert_eq!(told(), [0, 0], "{command:?}: {:?}", found.paths);
            }
        }
        let submodule = repo.join("sub");
        init(&submodule);
        for chat in chats {
            same_folder::edited(&app, chat, &repo, [submodule.as_path()].into_iter());
        }
        assert_eq!(told(), [0, 0], "git names a submodule without a slash");
        for (chat, file) in chats.into_iter().zip(["one", "two"]) {
            same_folder::edited(&app, chat, &repo, [repo.join(file).as_path()].into_iter());
        }
        assert_eq!(told(), [1, 1], "a file of the repo counts");
    }

    #[test]
    fn edits_name_their_files_from_the_folder() {
        let edit = |input: serde_json::Value, files: &[&str]| ToolCall {
            kind: ToolKind::Edit,
            input,
            files: (files.iter())
                .map(|p| clerse_protocol::FilePatch {
                    path: (*p).into(),
                    ..Default::default()
                })
                .collect(),
            result: Some("ok".into()),
            ..Default::default()
        };
        let command = ToolCall {
            kind: ToolKind::Command,
            input: serde_json::json!({"file_path": "x"}),
            ..Default::default()
        };
        let tools = [
            edit(serde_json::json!({"file_path": "/w/a.rs"}), &[]),
            edit(serde_json::json!({}), &["b.rs", "/elsewhere/c.rs"]),
            command,
        ];
        let found = edited(tools.iter(), Path::new("/w"));
        let want = ["/elsewhere/c.rs", "/w/a.rs", "/w/b.rs"].map(PathBuf::from);
        assert_eq!(found, BTreeSet::from(want));
    }
}
