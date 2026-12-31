use crate::App;
use crate::data::store::{About, NewMessage};
use crate::errors::internal;
use crate::features::{inbox, mode, spawned};
use clerse_protocol::{MessageId, NodeId, RpcError};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

const HOW_LONG: Duration = Duration::from_secs(60 * 60);
const MOST_OF_A_TITLE: usize = 80;

type Chats = HashMap<NodeId, Instant>;

#[derive(Default)]
pub(crate) struct Edits(Mutex<HashMap<PathBuf, Chats>>);

impl Edits {
    fn add(&self, folder: &Path, chat: NodeId, now: Instant) -> Vec<NodeId> {
        let mut folders = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        folders.retain(|_, chats| {
            chats.retain(|_, at| now.duration_since(*at) <= HOW_LONG);
            !chats.is_empty()
        });
        let chats = folders.entry(folder.to_path_buf()).or_default();
        let others = chats.keys().copied().filter(|&other| other != chat);
        let others = others.collect();
        chats.insert(chat, now);
        others
    }
}

pub(crate) fn edited<'a>(
    app: &App,
    reply: NodeId,
    chats_folder: &Path,
    files: impl Iterator<Item = &'a Path>,
) {
    let dirs: BTreeSet<&Path> = files.filter_map(Path::parent).collect();
    let folders: BTreeSet<PathBuf> = (dirs.into_iter())
        .filter_map(|dir| folder_of(dir, chats_folder))
        .collect();
    if folders.is_empty() {
        return;
    }
    if let Err(e) = tell(app, reply, &folders) {
        let why = e.message;
        eprintln!("clerse-daemon: no chat is told who else changes the folder of {reply}: {why}");
    }
}

fn folder_of(dir: &Path, chats_folder: &Path) -> Option<PathBuf> {
    let dir = dir.ancestors().find_map(|d| d.canonicalize().ok())?;
    if let Some(repo) = dir.ancestors().find(|d| d.join(".git").exists()) {
        return Some(repo.to_path_buf());
    }
    let chats_folder = chats_folder.canonicalize().ok()?;
    dir.starts_with(&chats_folder).then_some(chats_folder)
}

fn tell(app: &App, reply: NodeId, folders: &BTreeSet<PathBuf>) -> Result<(), RpcError> {
    let _order = app.clear_changes();
    let chat = mode::window_head(&app.store, reply)?;
    if !is_there(app, chat)? {
        return Ok(());
    }
    for folder in folders {
        for other in app.folder_edits.add(folder, chat, Instant::now()) {
            if is_there(app, other)? {
                note(app, chat, other, folder)?;
                note(app, other, chat, folder)?;
            }
        }
    }
    Ok(())
}

fn note(app: &App, to: NodeId, other: NodeId, folder: &Path) -> Result<(), RpcError> {
    let head = app.store.get_node(other).map_err(internal)?;
    let title = head.and_then(|head| head.content.title).unwrap_or_default();
    let title = spawned::in_quotes(&title, MOST_OF_A_TITLE);
    let text = format!(
        "Another chat, number {other}{title}, also changes files in {folder:?}. A copy of your own \
         (git worktree) keeps the two of you from overwriting each other."
    );
    let about = About::SameFolder(other, folder.to_string_lossy().into_owned());
    let note = NewMessage::note(to, about, &text);
    app.store.add_message(&note).map_err(internal)?;
    inbox::has_note(app, to);
    Ok(())
}

fn is_there(app: &App, chat: NodeId) -> Result<bool, RpcError> {
    let known = app.store.get_node(chat).map_err(internal)?.is_some();
    Ok(known && !app.store.is_hidden(chat).map_err(internal)?)
}

pub(crate) fn notes(app: &App, head: NodeId) -> Result<Vec<(MessageId, String)>, RpcError> {
    let mut owed = vec![];
    for (id, about) in app.store.waiting_notes(head).map_err(internal)? {
        let About::SameFolder(other, _) = about else {
            continue;
        };
        if is_there(app, other)?
            && let Some((note, _)) = app.store.message(id).map_err(internal)?
        {
            owed.push((id, note.text));
        }
    }
    Ok(owed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: [NodeId; 0] = [];

    #[test]
    fn a_change_more_than_an_hour_old_counts_no_more() {
        let edits = Edits::default();
        let (folder, start) = (Path::new("/w"), Instant::now());
        let at = |secs| start + Duration::from_secs(secs);
        assert_eq!(edits.add(folder, 1, at(0)), NONE);
        assert_eq!(edits.add(folder, 2, at(3600)), [1], "an hour is still in");
        assert_eq!(edits.add(folder, 3, at(3601)), [2]);
        assert_eq!(edits.add(folder, 4, at(3 * 3600)), NONE);
    }

    #[test]
    fn a_folder_counts_only_for_itself() {
        let edits = Edits::default();
        let now = Instant::now();
        assert_eq!(edits.add(Path::new("/w"), 1, now), NONE);
        assert_eq!(edits.add(Path::new("/v"), 2, now), NONE);
    }
}
