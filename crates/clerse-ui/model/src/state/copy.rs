use std::collections::{BTreeMap, BTreeSet};
use std::fs::{DirBuilder, File, OpenOptions, Permissions, TryLockError};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use clerse_protocol::{
    Aside, CanvasChat, CanvasLayout, ChatNodes, Collection, MachineId, NodeId, Place, Project,
    ProjectId, RunId, View,
};
use rustix::fs::OFlags;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const FORM: u32 = 1;
const MOST_BYTES: u64 = 500_000_000;

const INDEX: &str = "index.json";
const NEW: &str = ".new-";
const WINDOW: &str = ".window-";

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct At<T> {
    pub at: Place,
    pub is: T,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Common {
    pub projects: Vec<Project>,
    pub collections: Vec<Collection>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Canvas {
    pub chats: Vec<CanvasChat>,
    pub layout: CanvasLayout,
    pub cards: Vec<View>,
    pub asides: Vec<Aside>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chat {
    pub project_id: ProjectId,
    pub nodes: At<ChatNodes>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Update {
    pub common: Option<At<Common>>,
    pub canvases: BTreeMap<ProjectId, At<Canvas>>,
    pub chats: Vec<Chat>,
    pub open: BTreeSet<NodeId>,
}

pub type NotTaken = Vec<NodeId>;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Kept {
    pub project_id: ProjectId,
    pub at: Place,
    pub bytes: u64,
    pub read_at: i64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Lists {
    pub common: Option<At<Common>>,
    pub canvases: BTreeMap<ProjectId, At<Canvas>>,
    pub chats: BTreeMap<NodeId, Kept>,
}

#[derive(Serialize, Deserialize, Default)]
struct Index {
    common: Option<At<Common>>,
    canvases: BTreeMap<ProjectId, At<Option<Canvas>>>,
    chats: BTreeMap<NodeId, Kept>,
    removed: BTreeMap<NodeId, Place>,
    thrown_away: Vec<RunId>,
    open: BTreeMap<String, BTreeSet<NodeId>>,
}

impl Index {
    fn may_replace(&self, old: Option<&Place>, new: &Place) -> bool {
        !self.thrown_away.contains(&new.run) && old.is_none_or(|old| old.n <= new.n)
    }

    fn takes_chat(&self, chat: &Chat) -> bool {
        let (id, new) = (chat.nodes.is.chat_id, &chat.nodes.at);
        let canvas = self.canvases.get(&chat.project_id).map(|c| &c.at);
        self.may_replace(canvas, new)
            && self.may_replace(self.chats.get(&id).map(|c| &c.at), new)
            && self.removed.get(&id).is_none_or(|gone| gone.n < new.n)
    }

    fn take_canvas(&mut self, project: ProjectId, new: At<Option<Canvas>>) {
        if self.may_replace(self.canvases.get(&project).map(|c| &c.at), &new.at) {
            self.canvases.insert(project, new);
        }
    }

    fn unread_for_longest(&self) -> Option<NodeId> {
        let is_open = |id| self.open.values().any(|open| open.contains(id));
        let closed = self.chats.iter().filter(|(id, _)| !is_open(id));
        closed
            .min_by_key(|(_, chat)| chat.read_at)
            .map(|(id, _)| *id)
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(tag = "what", rename_all = "snake_case")]
enum What {
    Index,
    Chat { id: NodeId, at: Place },
}

#[derive(Serialize, Deserialize, PartialEq)]
struct FirstLine {
    clerse_copy: u32,
    release: String,
    machine: MachineId,
    #[serde(flatten)]
    what: What,
    bytes: usize,
    sha256: String,
}

pub struct MachineCopy {
    machine: MachineId,
    release: String,
    most_bytes: u64,
    lock: PathBuf,
    dir: PathBuf,
    opened: File,
    window: String,
    _is_running: File,
}

impl MachineCopy {
    pub fn open(machine: MachineId) -> io::Result<MachineCopy> {
        let far = clerse_protocol::data_dir().join("far");
        MachineCopy::open_in(&far, machine, env!("CARGO_PKG_VERSION"), MOST_BYTES)
    }

    pub(super) fn open_in(
        far: &Path,
        machine: MachineId,
        release: &str,
        most_bytes: u64,
    ) -> io::Result<MachineCopy> {
        static WINDOWS: AtomicU64 = AtomicU64::new(0);
        let id = String::from(machine.0.clone());
        let n = WINDOWS.fetch_add(1, Ordering::Relaxed);
        let window = format!("{}-{n}", std::process::id());
        let (lock, dir) = (far.join(format!("{id}.lock")), far.join(id));
        make_dir(far)?;
        let alone = locked(&lock)?;
        make_dir(&dir)?;
        let opened = open_dir(&dir)?;
        opened.set_permissions(Permissions::from_mode(0o700))?;
        let is_running = locked(&dir.join(format!("{WINDOW}{window}")))?;
        drop(alone);
        let copy = MachineCopy {
            machine,
            release: release.into(),
            most_bytes,
            lock,
            dir,
            opened,
            window,
            _is_running: is_running,
        };
        copy.enter()?;
        Ok(copy)
    }

    pub fn lists(&self) -> io::Result<Lists> {
        let (_alone, index) = self.enter()?;
        let canvases = index.canvases.into_iter();
        Ok(Lists {
            common: index.common,
            canvases: canvases
                .filter_map(|(id, At { at, is })| Some((id, At { at, is: is? })))
                .collect(),
            chats: index.chats,
        })
    }

    pub fn chat(&self, id: NodeId) -> io::Result<Option<At<ChatNodes>>> {
        let (_alone, index) = self.enter()?;
        let Some(listed) = index.chats.get(&id) else {
            return Ok(None);
        };
        let chat = match self.read(&chat_file(id))? {
            Some((What::Chat { id: its, at }, is)) if its == id && at.n >= listed.at.n => {
                Some(At { at, is })
            }
            _ => None,
        };
        if chat.is_none() {
            self.delete(&chat_file(id))?;
        }
        Ok(chat)
    }

    pub fn put(&self, update: Update, now: i64) -> io::Result<NotTaken> {
        let (_alone, mut index) = self.enter()?;
        index.open.remove(&self.window);
        if !update.open.is_empty() {
            index.open.insert(self.window.clone(), update.open.clone());
        }
        if let Some(new) = update.common
            && index.may_replace(index.common.as_ref().map(|c| &c.at), &new.at)
        {
            index.common = Some(new);
        }
        for (project, At { at, is }) in update.canvases {
            let is = Some(without_pictures(is));
            index.take_canvas(project, At { at, is });
        }
        let (mut files, mut not_taken) = (BTreeMap::new(), vec![]);
        for chat in update.chats {
            let id = chat.nodes.is.chat_id;
            if !index.takes_chat(&chat) {
                not_taken.push(id);
                continue;
            }
            let At { at, is } = chat.nodes;
            let file = self.whole_file(What::Chat { id, at: at.clone() }, &json(&is));
            let kept = Kept {
                project_id: chat.project_id,
                at,
                bytes: file.len() as u64,
                read_at: index.chats.get(&id).map_or(now, |old| old.read_at),
            };
            index.chats.insert(id, kept);
            files.insert(id, file);
        }
        for id in &update.open {
            if let Some(chat) = index.chats.get_mut(id) {
                chat.read_at = now;
            }
        }
        for id in self.make_room(&mut index) {
            files.remove(&id);
            self.delete(&chat_file(id))?;
        }
        for (id, file) in files {
            self.write(&chat_file(id), &file)?;
        }
        self.write_index(&index)?;
        Ok(not_taken)
    }

    pub fn remove(&self, project: ProjectId, chats: &[NodeId], at: &Place) -> io::Result<()> {
        let (_alone, mut index) = self.enter()?;
        let (mut gone, mut canvases) = (vec![], BTreeSet::from([project]));
        for &id in chats {
            let kept = index.chats.get(&id);
            if !index.may_replace(kept.map(|chat| &chat.at), at) {
                continue;
            }
            canvases.extend(kept.map(|chat| chat.project_id));
            index.chats.remove(&id);
            gone.push(id);
            if index.may_replace(index.removed.get(&id), at) {
                index.removed.insert(id, at.clone());
            }
        }
        for canvas in canvases {
            let at = at.clone();
            index.take_canvas(canvas, At { at, is: None });
        }
        self.delete_then_write(gone, &index)
    }

    pub fn throw_away(&self, other: &RunId) -> io::Result<()> {
        let (_alone, mut old) = self.enter()?;
        if old.thrown_away.contains(other) {
            return Ok(());
        }
        old.thrown_away.push(other.clone());
        let index = Index {
            thrown_away: old.thrown_away,
            open: old.open,
            ..Index::default()
        };
        self.delete_then_write(old.chats.into_keys(), &index)
    }

    pub fn forget(self) -> io::Result<()> {
        let _alone = locked(&self.lock)?;
        if self.is_the_opened_one()? {
            std::fs::remove_dir_all(&self.dir)?;
        }
        Ok(())
    }

    fn enter(&self) -> io::Result<(File, Index)> {
        let alone = locked(&self.lock)?;
        if !self.is_the_opened_one()? {
            let why = "This machine was forgotten in another window of Clerse.";
            return Err(io::Error::new(ErrorKind::NotFound, why));
        }
        let mut index = match self.read(INDEX)? {
            Some((What::Index, index)) => index,
            _ => {
                self.delete(INDEX)?;
                Index::default()
            }
        };
        self.clean(&mut index)?;
        Ok((alone, index))
    }

    fn is_the_opened_one(&self) -> io::Result<bool> {
        let there = match std::fs::symlink_metadata(&self.dir) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            there => there?,
        };
        let opened = self.opened.metadata()?;
        Ok((there.dev(), there.ino()) == (opened.dev(), opened.ino()))
    }

    fn clean(&self, index: &mut Index) -> io::Result<()> {
        let (mut chats, mut windows) = (BTreeSet::new(), BTreeSet::new());
        for entry in std::fs::read_dir(&self.dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str().filter(|_| !entry.path().is_dir()) else {
                continue;
            };
            let is_left = if let Some(window) = name.strip_prefix(WINDOW) {
                let runs = is_locked(&entry.path())?;
                windows.extend(runs.then(|| window.to_owned()));
                !runs
            } else if let Some(id) = chat_of(name) {
                chats.insert(id);
                !index.chats.contains_key(&id)
            } else {
                name.starts_with(NEW)
            };
            if is_left {
                self.delete(name)?;
            }
        }
        index.chats.retain(|id, _| chats.contains(id));
        index.open.retain(|window, _| windows.contains(window));
        Ok(())
    }

    fn make_room(&self, index: &mut Index) -> Vec<NodeId> {
        let of_index = self.whole_file(What::Index, &json(index)).len() as u64;
        let mut used = of_index + index.chats.values().map(|chat| chat.bytes).sum::<u64>();
        let mut gone = vec![];
        while used > self.most_bytes
            && let Some(id) = index.unread_for_longest()
        {
            used -= index.chats.remove(&id).map_or(0, |chat| chat.bytes);
            gone.push(id);
        }
        gone
    }

    fn delete_then_write(
        &self,
        chats: impl IntoIterator<Item = NodeId>,
        index: &Index,
    ) -> io::Result<()> {
        self.delete(INDEX)?;
        for id in chats {
            self.delete(&chat_file(id))?;
        }
        self.write_index(index)
    }

    fn write_index(&self, index: &Index) -> io::Result<()> {
        self.write(INDEX, &self.whole_file(What::Index, &json(index)))?;
        self.opened.sync_all()
    }

    fn write(&self, name: &str, whole: &[u8]) -> io::Result<()> {
        let new = format!("{NEW}{}", self.window);
        let path = self.dir.join(&new);
        let mut options = OpenOptions::new();
        let file = options.write(true).create_new(true).mode(0o600).open(&path);
        let written = file.and_then(|mut file| {
            file.write_all(whole)?;
            file.sync_all()?;
            std::fs::rename(&path, self.dir.join(name))
        });
        if written.is_err() {
            self.delete(&new)?;
        }
        written
    }

    fn delete(&self, name: &str) -> io::Result<()> {
        match std::fs::remove_file(self.dir.join(name)) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            done => done,
        }
    }

    fn read<T: DeserializeOwned>(&self, name: &str) -> io::Result<Option<(What, T)>> {
        let whole = match std::fs::read(self.dir.join(name)) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            whole => whole?,
        };
        Ok(self.undamaged(&whole))
    }

    fn undamaged<T: DeserializeOwned>(&self, whole: &[u8]) -> Option<(What, T)> {
        let end = whole.iter().position(|&byte| byte == b'\n')?;
        let (line, json) = (&whole[..end], &whole[end + 1..]);
        let line: FirstLine = serde_json::from_slice(line).ok()?;
        if line != self.first_line(line.what.clone(), json) {
            return None;
        }
        Some((line.what, serde_json::from_slice(json).ok()?))
    }

    fn whole_file(&self, what: What, content: &[u8]) -> Vec<u8> {
        let mut whole = json(&self.first_line(what, content));
        whole.push(b'\n');
        whole.extend_from_slice(content);
        whole
    }

    fn first_line(&self, what: What, content: &[u8]) -> FirstLine {
        let mut line = FirstLine {
            clerse_copy: FORM,
            release: self.release.clone(),
            machine: self.machine.clone(),
            what,
            bytes: content.len(),
            sha256: String::new(),
        };
        let sum = Sha256::new().chain_update(json(&line));
        line.sha256 = format!("{:x}", sum.chain_update(content).finalize());
        line
    }
}

fn without_pictures(mut canvas: Canvas) -> Canvas {
    for card in &mut canvas.cards {
        if let Some(base64) = card.item.data.take() {
            let size = base64.trim_end_matches('=').len() * 3 / 4;
            card.item.data_bytes = Some(size as u32);
        }
    }
    canvas
}

fn json(what: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(what).expect("plain data")
}

fn chat_file(id: NodeId) -> String {
    format!("chat-{id}.json")
}

fn chat_of(name: &str) -> Option<NodeId> {
    let id = name.strip_prefix("chat-")?.strip_suffix(".json")?;
    id.parse().ok().filter(|&id| chat_file(id) == name)
}

fn make_dir(dir: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

fn open_dir(dir: &Path) -> io::Result<File> {
    let no_link = OFlags::DIRECTORY | OFlags::NOFOLLOW;
    let mut options = OpenOptions::new();
    options
        .read(true)
        .custom_flags(no_link.bits() as i32)
        .open(dir)
}

fn locked(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    let file = options.create(true).append(true).mode(0o600).open(path)?;
    file.lock()?;
    Ok(file)
}

fn is_locked(path: &Path) -> io::Result<bool> {
    match File::open(path)?.try_lock() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(e)) => Err(e),
    }
}
