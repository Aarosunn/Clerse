//! ADR 0036: what was written and not sent is kept over the end of the app.

use std::collections::HashSet;
use std::fs::{DirBuilder, File, OpenOptions};
use std::hash::Hasher;
use std::io::{self, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::time::{Duration, Instant};

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};

use crate::state::unsent::Unsent;

const LOOK: Duration = Duration::from_secs(5);
const LOOK_AGAIN: Duration = Duration::from_millis(250);
const RETRY: Duration = Duration::from_secs(5);
const LAST_WRITE: Duration = Duration::from_secs(2);

const TEXTS: &str = "unsent.json";
const LOCK: &str = "lock";
const NOTHING: &str = "[]";

pub fn dir() -> PathBuf {
    clerse_protocol::data_dir().join("unsent")
}

enum Job {
    Keep(Vec<Unsent>, usize),
    Done(SyncSender<()>),
}

pub struct Keeper(Sender<Job>);

impl Keeper {
    pub fn start(root: PathBuf) -> (Keeper, UnboundedReceiver<Vec<Unsent>>) {
        let (jobs, todo) = mpsc::channel();
        let (found, batches) = unbounded();
        std::thread::spawn(move || run(Store::new(root), &todo, &found));
        (Keeper(jobs), batches)
    }

    /// `taken`: how many of the batches found are part of `all`. Their old files go once it is
    /// written.
    pub fn keep(&self, all: Vec<Unsent>, taken: usize) {
        self.0.send(Job::Keep(all, taken)).ok();
    }

    pub fn done(&self) {
        let (tx, rx) = mpsc::sync_channel(1);
        if self.0.send(Job::Done(tx)).is_ok() && rx.recv_timeout(LAST_WRITE).is_err() {
            eprintln!("clerse: the unsent text may not be saved: the disk does not answer");
        }
    }
}

fn run(mut store: Store, todo: &Receiver<Job>, found: &UnboundedSender<Vec<Unsent>>) {
    let look_until = Instant::now() + LOOK;
    let mut failed = None;
    loop {
        let looking = Instant::now() < look_until;
        if looking {
            for batch in store.look() {
                found.unbounded_send(batch).ok();
            }
        }
        let job = match (looking, &failed) {
            (true, _) => todo.recv_timeout(LOOK_AGAIN),
            (_, Some(_)) => todo.recv_timeout(RETRY),
            _ => todo.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let was_failing = failed.is_some();
        let (texts, taken) = match job {
            Ok(Job::Keep(all, taken)) => (Texts::of(all), taken),
            Ok(Job::Done(answer)) => {
                store.done();
                answer.send(()).ok();
                continue;
            }
            Err(RecvTimeoutError::Timeout) => match failed.take() {
                Some(again) => again,
                None => continue,
            },
            Err(RecvTimeoutError::Disconnected) => return,
        };
        failed = None;
        if let Err(e) = store.keep(&texts, taken) {
            if !was_failing {
                let root = store.root.display();
                eprintln!("clerse: could not save the unsent text in {root}: {e}");
            }
            failed = Some((texts, taken));
        }
    }
}

struct Texts {
    json: String,
    /// Those files: name and data.
    files: Vec<(String, String)>,
}

impl Texts {
    fn of(mut all: Vec<Unsent>) -> Texts {
        let mut files = vec![];
        for f in (all.iter_mut()).flat_map(|u| u.files_mut().into_iter().flatten()) {
            let name = file_name(&f.data);
            files.push((name.clone(), std::mem::replace(&mut f.data, name)));
        }
        let json = serde_json::to_string(&all).expect("plain data");
        Texts { json, files }
    }

    fn is_empty(&self) -> bool {
        self.json == NOTHING
    }
}

struct Store {
    root: PathBuf,
    own: Option<Own>,
    /// What other apps left, in the order it was handed out, with the locks on it. `None`: gone.
    found: Vec<Option<(PathBuf, File)>>,
    unreadable: HashSet<PathBuf>,
}

struct Own {
    dir: PathBuf,
    _lock: File,
    files: HashSet<String>,
    written: String,
}

impl Store {
    fn new(root: PathBuf) -> Store {
        Store {
            root,
            own: None,
            found: vec![],
            unreadable: HashSet::new(),
        }
    }

    fn alone(&self) -> io::Result<File> {
        let lock = lock_file(&self.root)?;
        lock.lock()?;
        Ok(lock)
    }

    fn look(&mut self) -> Vec<Vec<Unsent>> {
        if !self.root.is_dir() {
            return vec![];
        }
        self.try_look().unwrap_or_else(|e| {
            eprintln!("clerse: could not read {}: {e}", self.root.display());
            vec![]
        })
    }

    fn try_look(&mut self) -> io::Result<Vec<Vec<Unsent>>> {
        let _alone = self.alone()?;
        let mut dirs: Vec<PathBuf> = (std::fs::read_dir(&self.root)?)
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| p.is_dir() && !self.unreadable.contains(p))
            .collect();
        dirs.sort();
        let mut batches = vec![];
        for dir in dirs {
            let left = lock_file(&dir).and_then(|lock| {
                if lock.try_lock().is_err() {
                    return Ok(None);
                }
                let all = read(&dir)?;
                if all.is_empty() {
                    std::fs::remove_dir_all(&dir)?;
                }
                Ok(Some((all, lock)))
            });
            match left {
                Ok(Some((all, lock))) if !all.is_empty() => {
                    self.found.push(Some((dir, lock)));
                    batches.push(all);
                }
                Ok(_) => {}
                Err(e) => {
                    eprintln!("clerse: could not read {}: {e}", dir.display());
                    self.unreadable.insert(dir);
                }
            }
        }
        Ok(batches)
    }

    fn keep(&mut self, texts: &Texts, taken: usize) -> io::Result<()> {
        if self.own.as_ref().is_some_and(|own| !own.dir.is_dir()) {
            self.own = None;
        }
        if self.own.is_none() && !texts.is_empty() {
            self.own = Some(self.make_own()?);
        }
        if let Some(own) = &mut self.own {
            own.write(texts)?;
        }
        if self.found.iter().take(taken).all(Option::is_none) {
            return Ok(());
        }
        let _alone = self.alone()?;
        for found in self.found.iter_mut().take(taken) {
            if let Some((dir, _lock)) = found {
                remove(dir)?;
                *found = None;
            }
        }
        Ok(())
    }

    fn make_own(&self) -> io::Result<Own> {
        make_dir(&self.root)?;
        let _alone = self.alone()?;
        let name = format!(
            "{:013}-{}",
            crate::chat::live::unix_ms(),
            std::process::id()
        );
        let mut dir = self.root.join(&name);
        let mut n = 0;
        while dir.exists() {
            n += 1;
            dir = self.root.join(format!("{name}-{n}"));
        }
        make_dir(&dir)?;
        let lock = lock_file(&dir)?;
        lock.lock()?;
        Ok(Own {
            dir,
            _lock: lock,
            files: HashSet::new(),
            written: String::new(),
        })
    }

    fn done(&mut self) {
        if let Some(own) = self.own.take_if(|own| own.written == NOTHING) {
            let _alone = self.alone();
            std::fs::remove_dir_all(own.dir).ok();
        }
    }
}

impl Own {
    fn write(&mut self, texts: &Texts) -> io::Result<()> {
        if texts.json == self.written {
            return Ok(());
        }
        for (name, data) in &texts.files {
            if !self.files.contains(name) {
                write_whole(&self.dir.join(name), data)?;
                self.files.insert(name.clone());
            }
        }
        let new = self.dir.join("unsent.new");
        write_whole(&new, &texts.json)?;
        std::fs::rename(&new, self.dir.join(TEXTS))?;
        File::open(&self.dir)?.sync_all()?;
        self.written = texts.json.clone();
        let used = |name: &String| texts.files.iter().any(|(n, _)| n == name);
        for name in self.files.extract_if(|name| !used(name)) {
            std::fs::remove_file(self.dir.join(name))?;
        }
        Ok(())
    }
}

fn remove(dir: &Path) -> io::Result<()> {
    let gone = |r: io::Result<()>| match r {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    };
    gone(std::fs::remove_file(dir.join(TEXTS)))?;
    gone(std::fs::remove_dir_all(dir))
}

fn read(dir: &Path) -> io::Result<Vec<Unsent>> {
    let texts = match std::fs::read_to_string(dir.join(TEXTS)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        texts => texts?,
    };
    let mut all: Vec<Unsent> = serde_json::from_str(&texts)?;
    for files in all.iter_mut().flat_map(Unsent::files_mut) {
        files.retain_mut(|f| match std::fs::read_to_string(dir.join(&f.data)) {
            Ok(data) => {
                f.data = data;
                true
            }
            Err(e) => {
                eprintln!("clerse: attachment {} is lost: {e}", f.name);
                false
            }
        });
    }
    Ok(all)
}

fn file_name(data: &str) -> String {
    let mut h = rustc_hash::FxHasher::default();
    h.write(data.as_bytes());
    format!("{:016x}-{}", h.finish(), data.len())
}

fn write_whole(path: &Path, text: &str) -> io::Result<()> {
    let mut f = File::create(path)?;
    f.write_all(text.as_bytes())?;
    f.sync_data()
}

fn make_dir(dir: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

fn lock_file(dir: &Path) -> io::Result<File> {
    (OpenOptions::new().write(true).create(true).truncate(false)).open(dir.join(LOCK))
}

#[cfg(test)]
mod tests;
