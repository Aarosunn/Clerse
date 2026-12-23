//! Keeps what the user wrote and did not send over the end of the app, however it ends:
//! `<data dir>/unsent/<app>/unsent.json`, with the data of each attachment in a file beside it.
//!
//! Files of the app and not the daemon's database: they also have to be written while no daemon
//! answers. Each running app has a folder of its own and holds a lock on it, which the system
//! lets go of when the process is gone. So two apps never write over each other, and what an app
//! left behind goes to exactly one of those that start later (ADR 0036).
//!
//! A thread does the reading and writing. The daemon never looks in here.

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

/// How long after its start an app looks for what another left: one that is just closing still
/// holds its lock.
const LOOK: Duration = Duration::from_secs(5);
const LOOK_AGAIN: Duration = Duration::from_millis(250);
/// When to try again after a failed write (a full disk).
const RETRY: Duration = Duration::from_secs(5);
/// The longest the app's end waits for the last write.
const LAST_WRITE: Duration = Duration::from_secs(2);

const TEXTS: &str = "unsent.json";
const LOCK: &str = "lock";
/// The JSON of no texts.
const NOTHING: &str = "[]";

/// Where they live.
pub fn dir() -> PathBuf {
    clerse_protocol::data_dir().join("unsent")
}

enum Job {
    Keep(Vec<Unsent>, usize),
    Done(SyncSender<Result<(), String>>),
}

/// What the thread has to say.
#[derive(Debug, PartialEq)]
pub enum Said {
    /// What an app that is gone left.
    Found(Vec<Unsent>),
    /// What is typed here is not on disk, for this reason. It is tried again until [`Said::Saved`].
    NotSaved(String),
    Saved,
    /// Something that an app left cannot be brought back.
    NotRead(String),
}

pub struct Keeper(Sender<Job>);

impl Keeper {
    /// Start the thread for folder `root`. What other apps left comes one batch per app.
    pub fn start(root: PathBuf) -> (Keeper, UnboundedReceiver<Said>) {
        let (jobs, todo) = mpsc::channel();
        let (say, said) = unbounded();
        std::thread::spawn(move || run(Store::new(root), &todo, &say));
        (Keeper(jobs), said)
    }

    /// This is all there is now. `taken`: how many of the batches found are part of it; their old
    /// files go once it is written.
    pub fn keep(&self, all: Vec<Unsent>, taken: usize) {
        self.0.send(Job::Keep(all, taken)).ok(); // the thread ends with the app
    }

    /// The app ends: returns when everything is written, or why it is not.
    pub fn done(&self) -> Result<(), String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.0.send(Job::Done(tx)).map_err(|e| e.to_string())?;
        rx.recv_timeout(LAST_WRITE)
            .unwrap_or_else(|_| Err("the disk does not answer".into()))
    }
}

fn run(mut store: Store, todo: &Receiver<Job>, say: &UnboundedSender<Said>) {
    // No window hears it: what was found stays where it is.
    let say = |said| drop(say.unbounded_send(said));
    let look_until = Instant::now() + LOOK;
    let mut failed: Option<(Texts, usize)> = None;
    loop {
        let looking = Instant::now() < look_until;
        if looking {
            store
                .look()
                .into_iter()
                .for_each(|batch| say(Said::Found(batch)));
            store
                .unread
                .drain(..)
                .for_each(|why| say(Said::NotRead(why)));
        }
        let job = match (looking, &failed) {
            (true, _) => todo.recv_timeout(LOOK_AGAIN),
            (_, Some(_)) => todo.recv_timeout(RETRY),
            _ => todo.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let was_failing = failed.is_some();
        let (texts, answer) = match job {
            Ok(Job::Keep(all, taken)) => (Some((Texts::of(all), taken)), None),
            Ok(Job::Done(answer)) => (failed.take(), Some(answer)),
            Err(RecvTimeoutError::Timeout) => (failed.take(), None),
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let mut written = Ok(());
        if let Some((texts, taken)) = texts {
            written =
                (store.keep(&texts, taken)).map_err(|e| format!("{e} ({})", store.root.display()));
            failed = written.is_err().then_some((texts, taken));
            match &written {
                Err(why) => say(Said::NotSaved(why.clone())),
                Ok(()) if was_failing => say(Said::Saved),
                Ok(()) => {}
            }
        }
        if let Some(answer) = answer {
            store.done();
            answer.send(written).ok(); // it waited long enough
        }
    }
}

/// All there is, as it is written.
struct Texts {
    /// What [`TEXTS`] says. Each attachment has the name of its file in place of its data.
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
    /// None until there is something to keep.
    own: Option<Own>,
    /// What other apps left, in the order it was handed out, with the locks on it. `None`: gone.
    found: Vec<Option<(PathBuf, File)>>,
    /// Left alone: a file this version cannot read.
    unreadable: HashSet<PathBuf>,
    /// What to tell the user about those, and about what is gone.
    unread: Vec<String>,
}

/// The folder of this app.
struct Own {
    dir: PathBuf,
    _lock: File,
    /// The attachments in it.
    files: HashSet<String>,
    /// What [`TEXTS`] says.
    written: String,
}

impl Store {
    fn new(root: PathBuf) -> Store {
        Store {
            root,
            own: None,
            found: vec![],
            unreadable: HashSet::new(),
            unread: vec![],
        }
    }

    /// Nobody else makes or takes a folder while this is held.
    fn alone(&self) -> io::Result<File> {
        let lock = lock_file(&self.root)?;
        lock.lock()?;
        Ok(lock)
    }

    /// Takes over what apps that are gone left, oldest first.
    fn look(&mut self) -> Vec<Vec<Unsent>> {
        if !self.root.is_dir() || self.unreadable.contains(&self.root) {
            return vec![];
        }
        self.try_look().unwrap_or_else(|e| {
            self.leave(self.root.clone(), &e);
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
            // What is wrong with one folder does not keep the others back: they are in `found`.
            let left = lock_file(&dir).and_then(|lock| {
                if lock.try_lock().is_err() {
                    return Ok(None); // its app runs (or it is this one)
                }
                let (all, gone) = read(&dir)?;
                if all.is_empty() {
                    std::fs::remove_dir_all(&dir)?;
                }
                Ok(Some((all, gone, lock)))
            });
            match left {
                Ok(Some((all, gone, lock))) if !all.is_empty() => {
                    self.unread.extend(gone);
                    self.found.push(Some((dir, lock)));
                    batches.push(all);
                }
                Ok(_) => {}
                Err(e) => self.leave(dir, &e),
            }
        }
        Ok(batches)
    }

    /// `dir` stays as it is.
    fn leave(&mut self, dir: PathBuf, why: &io::Error) {
        self.unread.push(format!(
            "unsent text of an earlier Clerse is still in {}, which cannot be read: {why}",
            dir.display()
        ));
        self.unreadable.insert(dir);
    }

    /// Writes `texts` if they are not what is there, and then lets go of the first `taken` batches
    /// found.
    fn keep(&mut self, texts: &Texts, taken: usize) -> io::Result<()> {
        if self.own.as_ref().is_some_and(|own| !own.dir.is_dir()) {
            self.own = None; // somebody removed it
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
        let _alone = self.alone()?; // or another app could take one that is half gone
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
        // By age, for `look`.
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

    /// The app ends. An empty folder is not left behind.
    fn done(&mut self) {
        if let Some(own) = self.own.take_if(|own| own.written == NOTHING) {
            let _alone = self.alone();
            std::fs::remove_dir_all(own.dir).ok(); // the next app does it
        }
    }
}

impl Own {
    /// The texts are replaced in one step, after the attachments they name are there: whenever the
    /// machine stops, the old or the new ones are whole.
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

/// Its texts go first: whatever is left of it then holds nothing.
fn remove(dir: &Path) -> io::Result<()> {
    let gone = |r: io::Result<()>| match r {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    };
    gone(std::fs::remove_file(dir.join(TEXTS)))?;
    gone(std::fs::remove_dir_all(dir))
}

/// What the app of folder `dir` left, and what of it is lost: an attachment whose file is gone is left
/// out, its text stays.
fn read(dir: &Path) -> io::Result<(Vec<Unsent>, Vec<String>)> {
    let mut gone = vec![];
    let texts = match std::fs::read_to_string(dir.join(TEXTS)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((vec![], gone)),
        texts => texts?,
    };
    let mut all: Vec<Unsent> = serde_json::from_str(&texts)?;
    for files in all.iter_mut().flat_map(Unsent::files_mut) {
        for mut f in std::mem::take(files) {
            match std::fs::read_to_string(dir.join(&f.data)) {
                Ok(data) => {
                    f.data = data;
                    files.push(f);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => gone.push(format!(
                    "{} is no longer attached to your unsent message: its copy is gone, attach it again",
                    f.name
                )),
                // The folder would go with the file in it.
                Err(e) => return Err(e),
            }
        }
    }
    Ok((all, gone))
}

/// The same data has the same name, so it is written once.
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

/// Only the user can look into it.
fn make_dir(dir: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

fn lock_file(dir: &Path) -> io::Result<File> {
    (OpenOptions::new().write(true).create(true).truncate(false)).open(dir.join(LOCK))
}

#[cfg(test)]
mod tests;
