//! The files a turn changed that none of its edits names, whatever changed them: `git status` of
//! the chat's repository at the turn's start and at its end (PROTOCOL.md, `changed_files`).

use crate::App;
use crate::execution::reply;
use clerse_protocol::{ChangedFiles, NodeId, ToolCall, ToolKind};
use std::collections::{BTreeSet, HashMap};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use tokio::task::JoinHandle;

const GIT_LIMIT: Duration = Duration::from_secs(3);
const MOST_PATHS: usize = 5000;
/// Linux stamps a write with its coarse clock, up to one tick (at most 10 ms) behind the one we read.
const CLOCK_TICK: Duration = Duration::from_millis(20);

/// Size and mtime; `None`: the path is not there.
type Seen = Option<(u64, SystemTime)>;
/// Every path `git status` lists, by its absolute path.
type Snapshot = HashMap<PathBuf, Seen>;

/// The turns that run now, by their repository; each one's flag: another one ran beside it.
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
        let mut running = app.changing.0.lock().unwrap_or_else(|e| e.into_inner());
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
            .unwrap_or_else(|e| e.into_inner());
        running.retain(|(_, flag)| !Arc::ptr_eq(flag, &self.shared));
    }
}

/// One turn, from its start on.
pub(crate) struct Watch {
    entry: Entry,
    since: SystemTime,
    start: JoinHandle<Option<Snapshot>>,
}

/// What [`Watch::end`] finds: `None` when nothing, or when it cannot tell.
pub(crate) type Found = JoinHandle<Option<ChangedFiles>>;

impl Watch {
    /// `None` outside a git repository.
    pub(crate) fn begin(app: &Arc<App>, cwd: &Path) -> Option<Watch> {
        let root = cwd.ancestors().find(|d| d.join(".git").exists())?;
        let since = SystemTime::now();
        let entry = Entry::join(app, root.to_path_buf());
        let start = tokio::spawn(snapshot(entry.root.clone(), vec![]));
        Some(Watch {
            entry,
            since,
            start,
        })
    }

    /// At the turn's end, so a turn that starts next is not counted as one beside it.
    pub(crate) fn end(self, edited: BTreeSet<PathBuf>) -> Found {
        let Watch {
            entry,
            since,
            start,
        } = self;
        let root = entry.root.clone();
        let shared = entry.shared.load(Ordering::Relaxed);
        drop(entry);
        tokio::spawn(async move {
            let before = start.await.ok().flatten();
            let also = before.iter().flat_map(|b| b.keys().cloned()).collect();
            let after = snapshot(root, also).await?;
            let paths = changed(before.as_ref(), &after, since, &edited);
            (!paths.is_empty()).then_some(ChangedFiles { paths, shared })
        })
    }
}

/// The files the edits of `tools` name, from `cwd` where a CLI gives them relative.
pub(crate) fn edited<'a>(
    tools: impl Iterator<Item = &'a ToolCall>,
    cwd: &Path,
) -> BTreeSet<PathBuf> {
    let mut paths = BTreeSet::new();
    for t in tools.filter(|t| t.kind == ToolKind::Edit) {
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

/// Puts what `found` has on the reply, once the turn is over and nothing else writes it.
pub(crate) async fn tell(app: &App, node: NodeId, found: Option<Found>) {
    let Some(found) = found else { return };
    let Ok(Some(files)) = found.await else {
        return;
    };
    reply::change_late(app, node, |n| {
        n.content.changed_files = Some(files);
        true
    });
}

/// `also`: paths to look at even if git does not list them (any more).
async fn snapshot(root: PathBuf, also: Vec<PathBuf>) -> Option<Snapshot> {
    let mut git = tokio::process::Command::new("git");
    git.arg("-C").arg(&root);
    git.args([
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--no-renames",
    ]);
    // So the agent's own git commands never find the index locked by ours.
    git.env("GIT_OPTIONAL_LOCKS", "0");
    git.stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let out = tokio::time::timeout(GIT_LIMIT, git.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let stat = move || {
        let listed: Vec<&[u8]> = (out.stdout.split(|b| *b == 0))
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

/// A path is changed when it was written since the turn began, or is not as it was at the start.
/// Without a start, only the first counts, from a tick earlier on.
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

    const START: SystemTime = SystemTime::UNIX_EPOCH;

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
