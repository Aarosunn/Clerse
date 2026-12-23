//! The files that can make Claude or Antigravity run something in a folder without a card: its settings files where
//! the CLI looks for them, the skills, commands, agents and workflows that bring such things ([`pages`]), and the
//! files those name (a hook's script). Each has a print, so that an answer counts for the content it was
//! given for.

#[path = "in_time.rs"]
mod in_time;
#[path = "pages.rs"]
mod pages;
#[path = "twice.rs"]
pub(super) mod twice;
#[path = "way.rs"]
mod way;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::ffi::OsStr;
use std::fs::{File, Metadata, OpenOptions};
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clerse_protocol::Driver;
use serde_json::Value;
use sha2::{Digest, Sha256};
use way::{Steps, Unsure, Way, way};

pub(super) const SETTINGS: &str = ".claude/settings.json";
pub(super) const LOCAL: &str = ".claude/settings.local.json";
pub(super) const SERVERS: &str = ".mcp.json";
pub(super) const TASKS: &str = ".claude/scheduled_tasks.json";
/// More than any real settings file; a larger one is named as a problem, not read.
pub(super) const MAX_SHOWN: u64 = 256 * 1024;
/// A larger file (a program that a hook names) is known by its size, place and times instead.
const MAX_HASHED: u64 = 16 * 1024 * 1024;
/// Text of all files together that is kept and shown. What is over it is on the card by name.
const MAX_TOGETHER: u64 = 2 * 1024 * 1024;
/// So long somebody waits for a look. The user can say yes to a folder that takes longer.
const WAIT: Duration = Duration::from_secs(3);
/// What the card calls the folder itself. A file can have that name too.
pub(super) const FOLDER: &str = "this folder";
const REST: &str = "the rest of this folder";
/// The prints of the two: that of a file is never one of these.
const LATE: &str = "not in time";
/// Stands behind the name of a page that a command runs too.
const RUN: &str = " (run as a script)";
const TOO_FAR: &str = "too much to follow";
/// A file changed less than this ago can change again without a new time on it: read each time.
const SETTLED: Duration = Duration::from_secs(2);
/// Endings of files that hold data, often written by the very hook or server that names them: a log
/// or a server's memory must not ask again after each reply. They count only if they may be executed.
/// So `sh run.txt`, and a `servers.json` that itself names commands, are not seen (ADR 0032).
const DATA: [&str; 24] = [
    "log", "txt", "md", "json", "jsonl", "ndjson", "csv", "tsv", "xml", "html", "db", "sqlite",
    "sqlite3", "lock", "pid", "out", "tmp", "svg", "png", "jpg", "jpeg", "gif", "pdf", "gz",
];
/// How deep a command inside a command is looked into (`sh -c "sh -c '…'"`).
const MAX_NESTED: usize = 4;

/// The files by name, each with its print. The name is the path from the folder, or the whole path
/// of a file elsewhere.
pub(super) type Prints = BTreeMap<String, String>;

/// What a file is read as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    /// Hooks, permissions, variables, …
    Settings,
    Servers,
    /// A skill, command or agent: only [`pages::acts`] of it counts, and is its content.
    Page,
    /// A file that says what a plugin is or does: shown as it stands.
    Plugin,
    /// A JSON file of Antigravity's. Its reader takes more than ours: comments, a byte order mark.
    Own,
    /// Any other file in its folders: a rule, a skill, a script. Free text: what it speaks of does not run.
    Free,
    /// Its instruction files, which are words for the model: shown, but only a new one is asked about.
    /// The model itself keeps them up to date, as Claude does CLAUDE.md, about which nobody is asked.
    Words,
    /// A script that the CLI loads as a workflow: shown as it stands.
    Workflow,
    /// Prompts that the CLI sends by itself when their time comes. It writes the file too.
    Tasks,
    /// Anything that one of the others names: only its print counts.
    Script,
}

/// One file that is there and that a person is asked about.
pub(super) struct Found {
    pub name: String,
    pub kind: Kind,
    /// Err: why it cannot be shown.
    pub content: Result<Vec<u8>, String>,
}

/// A file to look at.
struct Place {
    /// Where it stands in the folder. A link may lead to where it is.
    path: PathBuf,
    way: Way,
    kind: Kind,
    /// What its paths may start from. Real paths.
    from: Vec<PathBuf>,
}

impl Place {
    fn real(&self) -> Option<PathBuf> {
        match &self.way {
            Way::To(real, _) => Some(real.clone()),
            _ => None,
        }
    }
}

/// A file that counts, by its real path.
type Named = Result<PathBuf, Unsure>;

/// All that counts for one folder, read at one time: the content shown is the content of the prints.
#[derive(Default)]
pub(super) struct Look {
    pub settings: Vec<Found>,
    /// Files that the settings name, by name.
    pub named: Vec<String>,
    pub prints: Prints,
}

/// What is known of files already read, so that a send only asks for their times.
/// By path, and what it was read as.
#[derive(Default, Clone)]
pub(crate) struct Known {
    files: Arc<Mutex<HashMap<(PathBuf, Kind), OneRead>>>,
    late: in_time::Late,
}

#[derive(Clone)]
struct OneRead {
    stamp: Stamp,
    /// Empty: a page that runs and allows nothing.
    print: String,
    /// What it says, for [`named`]. Empty for a script.
    words: Vec<String>,
    /// So much of it is shown, in bytes. Err: why nothing can be.
    shown: Result<u64, String>,
    /// That was too much, so the words were not kept.
    is_cut: bool,
}

impl OneRead {
    fn fits(&self, left: u64) -> bool {
        self.shown.as_ref().is_ok_and(|size| *size <= left)
    }
}

/// Changes whenever the file does: nobody but root can set `changed` back.
#[derive(Clone, Debug, PartialEq)]
struct Stamp {
    place: (u64, u64),
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Stamp {
    fn of(m: &Metadata) -> Self {
        Self {
            place: (m.dev(), m.ino()),
            size: m.size(),
            modified: (m.mtime(), m.mtime_nsec()),
            changed: (m.ctime(), m.ctime_nsec()),
        }
    }

    fn is_settled(&self, now: SystemTime) -> bool {
        let now = now.duration_since(UNIX_EPOCH).unwrap_or_default();
        let changed = Duration::from_secs(self.changed.0.max(0).unsigned_abs());
        now.checked_sub(changed).is_some_and(|age| age > SETTLED)
    }
}

impl Look {
    /// Something is there, and nobody can say what the CLI finds: on the card once, as such.
    fn cannot(&mut self, folder: &Path, kind: Kind, unsure: Unsure) {
        let name = name(folder, &unsure.at);
        if !self.prints.contains_key(&name) {
            self.prints.insert(name.clone(), unsure.print);
            self.settings.push(Found {
                kind,
                content: Err(unsure.why),
                name,
            });
        }
    }

    /// The same of the folder, or of what is left of it.
    fn cannot_go_on(&mut self, name: &str, print: &str, why: String) {
        self.prints.insert(name.into(), print.into());
        self.settings.push(Found {
            kind: Kind::Settings,
            content: Err(why),
            name: name.into(),
        });
    }

    fn late() -> Self {
        let mut look = Self::default();
        let why = "could not be looked at within {} seconds. What is there can run commands too, and as long as \
                   that takes so long a change there does not ask again";
        look.cannot_go_on(FOLDER, LATE, why.replace("{}", &WAIT.as_secs().to_string()));
        look
    }

    /// Stands for what a card shows whole.
    pub fn shown(&self) -> String {
        let shown = self.prints.iter().filter(|(name, _)| !self.names(name));
        sha256(&serde_json::json!(shown.collect::<BTreeMap<_, _>>()).to_string())
    }

    /// The prints of the files of which it shows the name alone.
    pub fn named_prints(&self) -> Prints {
        let named = self.prints.iter().filter(|(name, _)| self.names(name));
        named.map(|(n, print)| (n.clone(), print.clone())).collect()
    }

    pub fn names(&self, name: &String) -> bool {
        self.named.binary_search(name).is_ok()
    }
}

/// All that counts in `folder` now, without what the files hold. Reads only what changed since the last
/// look.
pub(super) fn now(known: &Known, folder: &Path, driver: Driver) -> Look {
    known.look_in_time(folder, move |known, stop, folder| {
        now_with(known, &Steps::new(stop), folder, driver)
    })
}

fn now_with(known: &Known, steps: &Steps, folder: &Path, driver: Driver) -> Look {
    look_with(folder, driver, steps, |path, meta, kind, left| {
        let (got, _) = known.read(path, meta, kind, left, false);
        (got, vec![])
    })
}

/// The same with what these files hold. That is read now; of what is not shown the print can be known.
pub(super) fn look(known: &Known, folder: &Path, driver: Driver) -> Look {
    known.look_in_time(folder, move |known, stop, folder| {
        look_now(known, &Steps::new(stop), folder, driver)
    })
}

fn look_now(known: &Known, steps: &Steps, folder: &Path, driver: Driver) -> Look {
    look_with(folder, driver, steps, |path, meta, kind, left| {
        known.read(path, meta, kind, left, true)
    })
}

/// These are of a look that did not end in time: nothing of the folder is known.
pub(super) fn are_late(prints: &Prints) -> bool {
    prints.get(FOLDER).is_some_and(|print| print == LATE)
}

impl Look {
    /// The files alone that the CLI reads by itself and does not write: not what they name.
    pub fn settings_prints(mut self) -> Prints {
        let settings =
            (self.settings.into_iter()).filter(|f| !matches!(f.kind, Kind::Tasks | Kind::Script));
        let settings: HashSet<_> = settings.map(|f| f.name).collect();
        self.prints.retain(|name, _| settings.contains(name));
        self.prints
    }
}

/// A file as it was read: what is known of it, and what is shown of it.
type Got = (OneRead, Vec<u8>);

/// `read` also gets how much text may still be shown. Everything goes in one order, so that a look which
/// ends early ends at the same place the next time.
fn look_with(
    folder: &Path,
    driver: Driver,
    steps: &Steps,
    read: impl Fn(&Path, &Metadata, Kind, u64) -> Got,
) -> Look {
    // As the CLI sees it: a process knows the real path of the folder it is in.
    let folder = &folder.canonicalize().unwrap_or_else(|_| folder.to_owned());
    let mut look = Look::default();
    let mut left = MAX_TOGETHER;
    let roots = roots(steps, folder);
    let (files, shelf) = match driver {
        Driver::Antigravity => (vec![], pages::own_shelf(steps, folder, &roots)),
        _ => (
            settings_files(steps, folder, &roots),
            pages::shelf(steps, folder, &roots),
        ),
    };
    let mut scripts: BTreeSet<_> = shelf.brought.into_iter().collect();
    let of_plugins = shelf.places.iter().filter(|p| p.kind != Kind::Page);
    let mut of_plugins: HashSet<_> = of_plugins.filter_map(Place::real).collect();
    let mut places = VecDeque::from(files);
    places.extend(shelf.places);
    for unsure in roots.unsure {
        look.cannot(folder, Kind::Settings, unsure);
    }
    while let Some(Place {
        path,
        way,
        kind,
        from,
    }) = places.pop_front()
    {
        let (real, meta) = match way {
            Way::Nothing => continue,
            Way::Unsure(unsure) => {
                look.cannot(folder, kind, unsure);
                continue;
            }
            Way::To(real, meta) => (real, meta),
        };
        if steps.is_stopped() {
            return look;
        }
        let (got, content) = read(&real, &meta, kind, left);
        if got.print.is_empty() {
            continue;
        }
        let mut words = got.words;
        let content = match got.shown {
            Ok(size) if size > left => {
                words.clear(); // not known either to one who knew that it is too much
                Err(format!(
                    "is not shown: together the files here hold more than {} KB. It can run commands too, \
                     and what it names is not looked at",
                    MAX_TOGETHER / 1024
                ))
            }
            Ok(size) => {
                left -= size;
                Ok(content)
            }
            Err(why) => Err(why),
        };
        let name = name(folder, &path);
        look.prints.insert(name.clone(), got.print);
        look.settings.push(Found {
            kind,
            content,
            name,
        });
        // A plugin's settings can lie in any file they name, one that only holds data too.
        let data = kind == Kind::Plugin;
        let named = named(steps, &words, &from, data);
        if path.ends_with(pages::MANIFEST) {
            // The CLI reads hooks and servers from these.
            let json = (named.iter().flatten()).filter(|p| p.extension() == Some("json".as_ref()));
            places.extend(
                json.filter(|p| of_plugins.insert(p.to_path_buf()))
                    .map(|p| Place {
                        path: p.clone(),
                        way: way::way(steps, folder, p),
                        kind: Kind::Plugin,
                        from: from.clone(),
                    }),
            );
        }
        scripts.extend(named);
    }
    for pages::Unseen { path, why, print } in shelf.unseen {
        let name = name(folder, &path);
        look.prints.insert(name.clone(), print);
        look.settings.push(Found {
            kind: Kind::Page,
            content: Err(why),
            name,
        });
    }
    // Of these the print is not one of all they hold.
    let in_part = |f: &&Found| matches!(f.kind, Kind::Page | Kind::Tasks | Kind::Words);
    let in_part: HashSet<_> = look
        .settings
        .iter()
        .filter(in_part)
        .map(|f| f.name.clone())
        .collect();
    let whole = look.settings.iter().map(|f| f.name.clone());
    let whole: HashSet<_> = whole.filter(|name| !in_part.contains(name)).collect();
    let mut done = HashSet::new();
    for script in scripts {
        if steps.is_stopped() {
            return look;
        }
        let way = match script {
            Ok(path) => way(steps, folder, &path),
            Err(unsure) => Way::Unsure(unsure),
        };
        match way {
            Way::Nothing => {} // it went just now
            Way::Unsure(unsure) => look.cannot(folder, Kind::Script, unsure),
            Way::To(path, meta) => {
                let mut name = name(folder, &path);
                if whole.contains(&name) || !done.insert(path.clone()) {
                    continue;
                }
                if in_part.contains(&name) {
                    name += RUN;
                }
                while look.prints.contains_key(&name) {
                    name.push('\''); // a file can have any name, the one with RUN too
                }
                let (got, _) = read(&path, &meta, Kind::Script, 0);
                look.prints.insert(name.clone(), got.print);
                look.named.push(name);
            }
        }
    }
    look.named.sort();
    if steps.are_over() {
        let why = "is not looked at: it names or holds more than Clerse follows. What is there can run \
                   commands too, and a change there does not ask again";
        look.cannot_go_on(REST, TOO_FAR, why.into());
    }
    look
}

fn name(folder: &Path, path: &Path) -> String {
    text(path.strip_prefix(folder).unwrap_or(path))
}

/// `path` as text, another one for each: a byte that is no text as `\xff`, a backslash as two. Else a
/// change of one file could hide behind another.
fn text(path: &Path) -> String {
    let mut text = String::new();
    for part in path.as_os_str().as_bytes().utf8_chunks() {
        text += &part.valid().replace('\\', r"\\");
        text.extend(part.invalid().iter().map(|b| format!(r"\x{b:02x}")));
    }
    text
}

/// Where the CLI looks for settings when it runs in `folder`:
/// - `.claude/settings.json`: in the folder only (documented; seen with 2.1.355);
/// - `.claude/settings.local.json`: also at the root of the repository, and of the main checkout of a
///   worktree (documented, since 2.1.211), unless that root is the home folder;
/// - `.claude/scheduled_tasks.json`: not documented, so in the same places;
/// - `.mcp.json`: in every folder above too. Seen for a repository's root; nothing says where it
///   stops, so all of them count.
fn settings_files(steps: &Steps, folder: &Path, roots: &Roots) -> Vec<Place> {
    let at = |base: &Path, file: &str| Place {
        path: base.join(file),
        way: way(steps, base, file.as_ref()),
        kind: match file {
            SERVERS => Kind::Servers,
            TASKS => Kind::Tasks,
            _ => Kind::Settings,
        },
        from: vec![folder.to_owned(), base.to_owned()],
    };
    let mut files: Vec<_> = [SETTINGS, LOCAL, SERVERS, TASKS]
        .map(|file| at(folder, file))
        .into();
    let home = home();
    for root in roots.all() {
        if root != folder && Some(root) != home.as_ref() {
            files.extend([LOCAL, TASKS].map(|file| at(root, file)));
        }
    }
    files.extend(folder.ancestors().skip(1).map(|up| at(up, SERVERS)));
    files
}

fn home() -> Option<PathBuf> {
    Some(directories::BaseDirs::new()?.home_dir().to_owned())
}

/// The repository a folder is in.
#[derive(Default)]
struct Roots {
    /// Its root.
    top: Option<PathBuf>,
    /// Folders below that which may be the root for the CLI: whether a `.git` is there cannot be told.
    maybe: Vec<PathBuf>,
    /// The root of the main checkout, if this is a worktree.
    main: Option<PathBuf>,
    unsure: Vec<Unsure>,
}

impl Roots {
    fn all(&self) -> impl Iterator<Item = &PathBuf> {
        self.maybe.iter().chain(&self.top).chain(&self.main)
    }
}

/// Read from the files: `git` itself would run what a repository's config says.
fn roots(steps: &Steps, folder: &Path) -> Roots {
    let mut roots = Roots::default();
    for up in folder.ancestors() {
        let main = match way(steps, up, ".git".as_ref()) {
            Way::Nothing => continue,
            Way::Unsure(unsure) => Err(unsure),
            Way::To(_, meta) if meta.is_dir() => Ok(None),
            Way::To(git, _) => main_root(steps, up, &git).map_err(|unsure| Unsure {
                at: up.join(".git"),
                why: format!("names {}, which {}", text(&unsure.at), unsure.why),
                print: sha256(&format!("{} {}", text(&unsure.at), unsure.print)),
            }),
        };
        match main {
            Ok(main) => {
                roots.top = Some(up.to_owned());
                roots.main = main.filter(|main| main != up);
                break;
            }
            Err(unsure) => {
                roots.maybe.push(up.to_owned());
                roots.unsure.push(unsure);
            }
        }
    }
    roots
}

/// The root of the main checkout, from the file `git` that a worktree has at its `root`.
fn main_root(steps: &Steps, root: &Path, git: &Path) -> Result<Option<PathBuf>, Unsure> {
    let to = |way: Way| match way {
        Way::Nothing => Ok(None),
        Way::Unsure(unsure) => Err(unsure),
        Way::To(real, _) => Ok(Some(real)),
    };
    let Some(own) = line(git)? else {
        return Ok(None);
    };
    let Some(own) = own.strip_prefix(b"gitdir:") else {
        return Ok(None);
    };
    let path = |line: &[u8]| PathBuf::from(OsStr::from_bytes(line.trim_ascii()));
    let Some(own) = to(way(steps, root, &path(own)))? else {
        return Ok(None);
    };
    let Some(file) = to(way(steps, &own, "commondir".as_ref()))? else {
        return Ok(None); // a submodule
    };
    let Some(common) = line(&file)? else {
        return Ok(None);
    };
    let common = to(way(steps, &own, &path(&common)))?;
    Ok(common.and_then(|common| Some(common.parent()?.to_owned())))
}

/// The first line of a small file of git's, at a real path.
fn line(path: &Path) -> Result<Option<Vec<u8>>, Unsure> {
    let read = || {
        let mut text = vec![];
        open(path)?.take(8192).read_to_end(&mut text)?;
        Ok(text)
    };
    let text = read().map_err(|e| Unsure::unread(path, &e))?;
    let first = text.split(|b| *b == b'\n').next();
    Ok(first.filter(|l| !l.is_empty()).map(<[u8]>::to_vec))
}

/// Opens the plain file at `path`, a real path. Nothing else is ever opened: a device can do something
/// then, and a pipe waits for its other end.
fn open(path: &Path) -> std::io::Result<File> {
    if !std::fs::symlink_metadata(path)?.is_file() {
        return Err(std::io::Error::other(NO_FILE));
    }
    let mut how = OpenOptions::new();
    // Should it be something else since.
    let flags = libc::O_NONBLOCK | libc::O_NOFOLLOW;
    how.read(true).custom_flags(flags).open(path)
}

impl Known {
    /// As if the drive that `folder` is on did not answer until the result is dropped.
    #[cfg(test)]
    pub fn hang(&self, folder: &Path) -> std::sync::mpsc::Sender<()> {
        // The thread of the look before can still be on its way out: then this one would not begin.
        while self.late.is_at_work(folder) {
            std::thread::yield_now();
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let late = (self.late).run(folder, Duration::ZERO, move |_| rx.recv().is_ok());
        assert_eq!(late, None);
        tx
    }

    /// `look` with a limited time, and off the threads that serve the clients: it can meet a drive that
    /// does not answer. What it learned of the files until then is kept.
    fn look_in_time(
        &self,
        folder: &Path,
        look: impl FnOnce(&Known, Arc<AtomicBool>, &Path) -> Look + Send + 'static,
    ) -> Look {
        let (known, at) = (self.clone(), folder.to_owned());
        let found = (self.late).run(folder, WAIT, move |stop| look(&known, stop, &at));
        found.unwrap_or_else(Look::late)
    }

    /// [`read`], or what is known of the file when it has not changed since. `left`: so much text may
    /// still be shown. `with_text`: that text is wanted.
    fn read(&self, path: &Path, meta: &Metadata, kind: Kind, left: u64, with_text: bool) -> Got {
        let key = (path.to_owned(), kind);
        let now = SystemTime::now();
        let all = || self.files.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(known) = all().get(&key)
            && known.stamp == Stamp::of(meta)
            && !(known.fits(left) && (known.is_cut || with_text))
        {
            return (known.clone(), vec![]);
        }
        let (mut got, content) = read(path, meta, kind);
        if got.shown.is_ok() && !got.fits(left) {
            (got.words, got.is_cut) = (vec![], true);
        }
        if got.stamp.is_settled(now) {
            all().insert(key, got.clone());
        } else {
            all().remove(&key);
        }
        (got, content)
    }
}

const NO_FILE: &str = "is not a file";

/// Reads what is at `path`, a real path; `meta` says what that is. What cannot be read counts, and its
/// print says why.
fn read(path: &Path, meta: &Metadata, kind: Kind) -> Got {
    let failed = |why: String, stamp| {
        let print = format!("not read: {why}");
        let words = vec![];
        let read = OneRead {
            stamp,
            print,
            words,
            shown: Err(why),
            is_cut: false,
        };
        (read, vec![])
    };
    let nothing = Stamp {
        place: (0, 0),
        size: 0,
        modified: (0, 0),
        changed: (i64::MAX, 0), // never settled: tried again each time
    };
    let could_not = |e: std::io::Error| format!("could not be read ({e})");
    if !meta.is_file() {
        return failed(NO_FILE.into(), Stamp::of(meta));
    }
    let open = open(path).and_then(|file| Ok((file.metadata()?, file)));
    let (meta, file) = match open {
        Ok(open) => open,
        Err(e) => return failed(could_not(e), nothing),
    };
    let stamp = Stamp::of(&meta);
    let shown = kind != Kind::Script && stamp.size <= MAX_SHOWN;
    let (mut hash, mut content, mut size) = (Sha256::new(), vec![], 0);
    let mut file = file.take(MAX_HASHED + 1);
    let mut piece = vec![0; 64 * 1024];
    loop {
        match file.read(&mut piece) {
            Ok(0) => break,
            Ok(n) => {
                hash.update(&piece[..n]);
                size += n as u64;
                if shown && size <= MAX_SHOWN {
                    content.extend_from_slice(&piece[..n]);
                }
            }
            Err(e) => return failed(could_not(e), nothing),
        }
    }
    let mut print = if size > MAX_HASHED {
        let Stamp {
            place,
            modified,
            changed,
            ..
        } = &stamp;
        format!("{} bytes {place:?} {modified:?} {changed:?}", stamp.size)
    } else {
        hex(&hash.finalize())
    };
    // Of a file that grew meanwhile neither the content nor the stamp would be that of the print.
    let whole = shown && size <= MAX_SHOWN;
    let mut words = vec![];
    if whole && kind == Kind::Page {
        let acts = pages::acts(&String::from_utf8_lossy(&content));
        // Of the rest a change is a change of words.
        print = acts.as_ref().map_or(String::new(), |a| sha256(&a.text));
        (content, words) = acts.map_or_else(Default::default, |a| (a.text.into(), a.words));
    } else if whole && kind == Kind::Tasks {
        // What a prompt names does not run by itself.
        if let Ok(mut all) = serde_json::from_slice(&content) {
            content = match without_times(&mut all) {
                true => vec![],
                false => all.to_string().into(),
            };
            print = match content.is_empty() {
                true => String::new(),
                false => hex(&Sha256::digest(&content)),
            };
        }
    } else if whole && kind == Kind::Workflow {
        // Line by line: an apostrophe in a comment must not hide what follows.
        let text = String::from_utf8_lossy(&content);
        words = text.lines().map(str::to_owned).collect();
    } else if whole {
        words = match serde_json::from_slice(&content) {
            Ok(Value::Object(all)) if kind == Kind::Settings => said(&all),
            // Of two that have one key we see the last alone.
            Ok(_) if kind == Kind::Own && twice::has_a_key_twice(&content) => {
                pieces(&String::from_utf8_lossy(&content))
            }
            Ok(all) => strings(&all),
            Err(_) if kind == Kind::Free => vec![],
            Err(_) => pieces(&String::from_utf8_lossy(&content)),
        };
    }
    if kind == Kind::Words {
        (print, words) = ("words".into(), vec![]);
    }
    let shown = match kind {
        Kind::Script => Ok(0),
        Kind::Own | Kind::Free if whole && content.contains(&0) => Err("is not a text".into()),
        _ if whole => Ok(content.len() as u64),
        _ => Err(format!("is larger than {} KB", MAX_SHOWN / 1024)),
    };
    let read = OneRead {
        stamp,
        print,
        words,
        shown,
        is_cut: false,
    };
    (read, content)
}

/// Takes out of the scheduled tasks when each ran last: the CLI writes that with every run. True: there
/// is no task.
fn without_times(all: &mut Value) -> bool {
    let Value::Object(all) = all else {
        return false;
    };
    let tasks = all.get_mut("tasks").and_then(Value::as_array_mut);
    for task in tasks.into_iter().flatten() {
        if let Value::Object(task) = task
            && task.get("lastFiredAt").is_some_and(Value::is_number)
        {
            task.remove("lastFiredAt");
        }
    }
    let none = |(key, value): (&String, &Value)| key == "tasks" && *value == serde_json::json!([]);
    all.iter().all(none)
}

/// The SHA-256 of `text`.
pub(super) fn sha256(text: &str) -> String {
    hex(&Sha256::digest(text))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What a settings file says that can name a file which runs: every text, but of the permissions only what
/// the allow rules let run.
fn said(settings: &serde_json::Map<String, Value>) -> Vec<String> {
    let of = |(key, value): (&String, &Value)| match key.as_str() {
        "permissions" => strings(&value["allow"])
            .iter()
            .flat_map(|r| rules(r))
            .collect(),
        _ => strings(value),
    };
    settings.iter().flat_map(of).collect()
}

/// Every text in `v`, whatever its key: a setting this build does not know can name a script too.
fn strings(v: &Value) -> Vec<String> {
    match v {
        Value::String(s) => vec![s.clone()],
        Value::Array(all) => all.iter().flat_map(strings).collect(),
        Value::Object(all) => all.values().flat_map(strings).collect(),
        _ => vec![],
    }
}

/// The texts of a file that is no JSON for us, while the CLI may read it. What stands between two
/// quotes, and what stands outside them: one quote too many must hide nothing.
fn pieces(raw: &str) -> Vec<String> {
    // In UTF-16, as JSON writes a character that is not in its first plane.
    let mut all: Vec<Vec<u16>> = vec![vec![]];
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        let mut add = |c: char| {
            let last = all.last_mut().expect("starts with one");
            last.extend_from_slice(c.encode_utf16(&mut [0; 2]));
        };
        match c {
            '"' => all.push(vec![]),
            '\\' => match chars.next() {
                Some('u') => {
                    let hex = chars.as_str().get(..4);
                    match hex.and_then(|hex| u16::from_str_radix(hex, 16).ok()) {
                        Some(unit) => {
                            chars.nth(3);
                            all.last_mut().expect("starts with one").push(unit);
                        }
                        None => add('u'),
                    }
                }
                Some('n' | 'r' | 't' | 'b' | 'f') => add(' '),
                Some(c) => add(c),
                None => {}
            },
            c => add(c),
        }
    }
    all.iter().map(|p| String::from_utf16_lossy(p)).collect()
}

/// The files that `texts`, command lines or parts of them, name: by a path that is there, seen
/// `from` one of these folders. Too many rather than too few: an argument counts like the command.
/// Left out: [`DATA`] unless `data`, and what the command writes (`>> hooks/last`).
/// Not found: what a script calls itself, a program found by PATH, a path put together when it runs.
fn named(steps: &Steps, texts: &[String], from: &[PathBuf], data: bool) -> BTreeSet<Named> {
    let home = home();
    // Each path and each folder once: one path can cost thousands of steps.
    let mut bases: Vec<&PathBuf> = vec![];
    for base in from {
        if !bases.contains(&base) {
            bases.push(base);
        }
    }
    let (mut files, mut tried) = (BTreeSet::new(), HashSet::new());
    for text in texts {
        let mut words = vec![text.to_owned()];
        split(text, MAX_NESTED, &mut words);
        for path in words.iter().flat_map(|word| paths(word)) {
            if steps.are_over() {
                return files;
            }
            let path = match (path.strip_prefix("~/"), &home) {
                (Some(rest), Some(home)) => home.join(rest),
                _ => PathBuf::from(path),
            };
            let is_one = path.components().any(|c| matches!(c, Component::Normal(_)));
            if !is_one || !tried.insert(path.clone()) {
                continue;
            }
            // From wherever: an absolute path is the same.
            let bases = bases
                .iter()
                .take(if path.is_absolute() { 1 } else { bases.len() });
            let ways = bases.map(|base| way(steps, base, &path));
            files.extend(ways.filter_map(|way| script(&path, way, data)));
        }
    }
    files
}

/// What is at the end of the `way` to `path`, if it is a file that can be run (with `data`: any) and that
/// somebody but root can change.
fn script(path: &Path, way: Way, data: bool) -> Option<Named> {
    let (real, meta) = match way {
        Way::Nothing => return None,
        Way::Unsure(unsure) => return Some(Err(unsure)),
        Way::To(_, meta) if meta.is_dir() => return None,
        Way::To(real, meta) if !meta.is_file() => {
            return (meta.uid() != 0).then_some(Err(Unsure::no_file(real)));
        }
        Way::To(real, meta) => (real, meta),
    };
    if !data && is_data(path, &meta) {
        return None;
    }
    // SAFETY: no arguments, cannot fail.
    let root = unsafe { libc::geteuid() } == 0;
    let of_the_system = meta.uid() == 0 && meta.mode() & 0o022 == 0;
    (root || !of_the_system).then_some(Ok(real))
}

/// Nothing runs it, by its name and rights.
fn is_data(path: &Path, meta: &Metadata) -> bool {
    let ending = path.extension().and_then(|e| e.to_str());
    let is_one = ending.is_some_and(|e| DATA.contains(&e.to_ascii_lowercase().as_str()));
    is_one && meta.mode() & 0o111 == 0
}

/// Programs that run what comes behind them: a file or another program.
const RUNNERS: [&str; 32] = [
    "sh", "bash", "zsh", "dash", "ksh", "fish", "source", ".", "exec", "command", "env", "sudo",
    "nohup", "nice", "time", "timeout", "xargs", "python", "uv", "node", "deno", "bun", "run",
    "npx", "tsx", "ruby", "perl", "php", "lua", "awk", "make", "cargo",
];

/// What the allow rules in `text` (`Bash(./x.sh:*), Read`) let run: each program, and the file or
/// program behind one that runs others. Not what it works on: `Bash(git add src/main.rs)` must not ask
/// again whenever that file is edited.
fn rules(text: &str) -> Vec<String> {
    let mut files = vec![];
    for rule in text.split("Bash(").skip(1) {
        let command = rule.rfind(')').map_or(rule, |end| &rule[..end]);
        for one in command.split([';', '&', '|', '\n', '`', '(', ')']) {
            let mut words = vec![];
            split(one, 0, &mut words);
            for word in words {
                let is_set = word
                    .split_once('=')
                    .is_some_and(|(name, _)| !name.contains('/'));
                if word.starts_with('-') || is_set || word.parse::<f64>().is_ok() {
                    continue;
                }
                let word = word.trim_end_matches('*').trim_end_matches(':');
                files.push(word.to_owned());
                let program = word.rsplit('/').next().unwrap_or(word);
                let program = match program {
                    "." => program,
                    _ => program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.'),
                };
                if !RUNNERS.contains(&program) {
                    break;
                }
            }
        }
    }
    files
}

/// The words of a command line as a shell would see them, without its variables; what stands in
/// quotes as a whole, and its own words too.
fn split(text: &str, depth: usize, words: &mut Vec<String>) {
    let (mut word, mut quote, mut spaced) = (String::new(), None, false);
    // The next word is a file the command writes.
    let mut written = false;
    let mut chars = text.chars();
    let mut end = |word: &mut String, spaced: &mut bool, written: &mut bool| {
        let word = std::mem::take(word);
        let spaced = std::mem::take(spaced);
        if !word.is_empty() && std::mem::take(written) {
            return;
        }
        if spaced && depth > 0 {
            split(&word, depth - 1, words);
        }
        if !word.is_empty() {
            words.push(word);
        }
    };
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '\'' | '"') => quote = Some(c),
            (None | Some('"'), '\\') => word.extend(chars.next()),
            (Some(_), c) => {
                spaced |= c.is_whitespace() || ";&|()<>`".contains(c);
                word.push(c);
            }
            (None, c) if c.is_whitespace() || ";&|()<>`".contains(c) => {
                end(&mut word, &mut spaced, &mut written);
                // `> >(./x.sh)` runs what it writes to.
                written = c == '>' || written && c != '(';
            }
            (None, c) => word.push(c),
        }
    }
    end(&mut word, &mut spaced, &mut written);
}

/// What in `word` can be a path: all of it, the parts of `NAME=path`, `Bash(path:*)` and a list, and
/// what follows a variable (`$CLAUDE_PROJECT_DIR/hooks/x.sh`: the folder is tried for each).
fn paths(word: &str) -> Vec<&str> {
    let mut all = vec![word];
    all.extend(word.split(['=', ':', ',', '{', '}', '[', ']']));
    for part in all.clone() {
        if let Some(at) = part.rfind(['$', '}', '%']) {
            let rest = &part[at..];
            all.extend(rest.find('/').map(|slash| &rest[slash + 1..]));
        }
    }
    // `${CLAUDE_PROJECT_DIR:-.}/x.sh` and `$(git rev-parse --show-toplevel)/x.sh` leave "/x.sh".
    for part in all.clone() {
        all.push(part.trim_start_matches('/'));
    }
    all.retain(|part| !part.is_empty() && part.len() < 4096 && !part.contains('\0'));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without those that nobody can follow.
    fn named(text: &str, from: &[PathBuf], data: bool) -> Vec<PathBuf> {
        let all = super::named(&steps(), &[text.to_owned()], from, data).into_iter();
        all.flatten().collect()
    }

    fn steps() -> Steps {
        Steps::new(Arc::default())
    }

    fn look(folder: &Path, driver: Driver) -> Look {
        look_now(&Known::default(), &steps(), folder, driver)
    }

    fn prints(known: &Known, folder: &Path, driver: Driver) -> Prints {
        now_with(known, &steps(), folder, driver).prints
    }

    fn write(at: &Path, name: &str, content: &str) {
        let path = at.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    fn dir() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap();
        (dir, path)
    }

    /// Of the test's own folder: a `.mcp.json` above it on this machine is none of its business.
    fn names(root: &Path, prints: &Prints) -> Vec<String> {
        let ours = |n: &&String| !n.starts_with('/') || n.starts_with(root.to_str().unwrap());
        prints.keys().filter(ours).cloned().collect()
    }

    #[test]
    fn a_script_is_found_however_the_settings_name_it() {
        let (_dir, d) = dir();
        for file in ["a.sh", "my hooks/b.sh", "root/c.sh"] {
            write(&d, file, "x");
        }
        let folder = d.join("root");
        write(&folder, "tools/d.sh", "x");
        let (a, b) = (d.join("a.sh"), d.join("my hooks/b.sh"));
        let (c, t) = (folder.join("c.sh"), folder.join("tools/d.sh"));
        for (text, want) in [
            ("c.sh", &c),
            ("sh ./c.sh --fast", &c),
            ("\"$CLAUDE_PROJECT_DIR\"/tools/d.sh", &t),
            ("\"$CLAUDE_PROJECT_DIR/tools/d.sh\"", &t),
            ("${CLAUDE_PROJECT_DIR}/tools/d.sh", &t),
            ("${CLAUDE_PROJECT_DIR:-.}/tools/d.sh", &t),
            ("$(git rev-parse --show-toplevel)/tools/d.sh", &t),
            ("bash -c 'cd . && sh -c \"./tools/d.sh -v\"'", &t),
            ("X=1 CONF=tools/d.sh true;", &t),
            ("--config=tools/d.sh", &t),
            ("Bash(./tools/d.sh:*)", &t),
            ("true&&tools/d.sh>/dev/null", &t),
            ("../my\\ hooks/b.sh", &b),
            ("sh '../my hooks/b.sh'", &b),
            ("../my hooks/b.sh", &b),
            (a.to_str().unwrap(), &a),
            ("a.sh", &a),
            ("echo hi > >(tools/d.sh)", &t),
        ] {
            let found = named(text, &[folder.clone(), d.clone()], false);
            assert!(found.contains(want), "{text}: {found:?}");
        }
        assert_eq!(
            named(
                "npx prettier --write . /",
                std::slice::from_ref(&folder),
                false
            ),
            [""; 0].map(PathBuf::from)
        );
        assert_eq!(
            named("/bin/sh -c true", std::slice::from_ref(&folder), false),
            [""; 0].map(PathBuf::from)
        );
    }

    /// Else each reply would ask again.
    #[test]
    fn what_a_hook_writes_does_not_count() {
        let (_dir, d) = dir();
        for file in ["last", "a.log", "state.json", "test.db", "x.sh"] {
            write(&d, file, "x");
        }
        let hook = "date >> last; ./x.sh 2>&1 | tee -a a.log >'last' && jq . state.json";
        let got: HashSet<_> = named(hook, std::slice::from_ref(&d), false)
            .into_iter()
            .collect();
        assert_eq!(got, HashSet::from([d.join("x.sh")]));
        assert!(named("./test.db", std::slice::from_ref(&d), false).is_empty());
        let runs = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(d.join("test.db"), runs).unwrap();
        assert_eq!(
            named("./test.db", std::slice::from_ref(&d), false)[0],
            d.join("test.db")
        );
        assert!(
            named("date > last; sh last", std::slice::from_ref(&d), false)
                .contains(&d.join("last")),
            "it runs"
        );
    }

    #[test]
    fn a_change_of_any_file_that_counts_changes_its_print_and_no_other_does() {
        let (_dir, d) = dir();
        let hook = r#"{"hooks": {"Stop": [{"hooks": [{"command": "sh tools/h.sh"}]}]}}"#;
        write(&d, SETTINGS, hook);
        write(&d, "tools/h.sh", "echo one");
        write(&d, "README.md", "words");
        let known = Known::default();
        let first = prints(&known, &d, Driver::Claude);
        assert_eq!(names(&d, &first), [SETTINGS, "tools/h.sh"]);
        assert_eq!(
            look(&d, Driver::Claude).prints,
            first,
            "shown is what counts"
        );
        write(&d, "README.md", "more words");
        assert_eq!(prints(&known, &d, Driver::Claude), first);

        write(&d, "tools/h.sh", "echo two");
        let second = prints(&known, &d, Driver::Claude);
        assert_ne!(second["tools/h.sh"], first["tools/h.sh"]);
        assert_eq!(second[SETTINGS], first[SETTINGS]);
        write(&d, SERVERS, "{}");
        write(&d, LOCAL, "{}");
        let third = prints(&known, &d, Driver::Claude);
        assert_eq!(names(&d, &third), [SETTINGS, LOCAL, SERVERS, "tools/h.sh"]);
        std::fs::remove_file(d.join("tools/h.sh")).unwrap();
        assert_eq!(
            names(&d, &prints(&known, &d, Driver::Claude)),
            [SETTINGS, LOCAL, SERVERS]
        );
    }

    /// The CLI writes such rules itself ("don't ask again"), and these files are the user's work.
    #[test]
    fn an_allow_rule_counts_what_it_runs_and_not_what_that_works_on() {
        let (_dir, d) = dir();
        for file in [
            "x.sh",
            "main.py",
            "src/main.rs",
            "Cargo.toml",
            "my dir/y.sh",
        ] {
            write(&d, file, "x");
        }
        for (rule, runs) in [
            ("Bash(git add src/main.rs)", None),
            ("Bash(cargo test --manifest-path Cargo.toml)", None),
            ("Edit(src/main.rs)", None),
            ("Bash(*)", None),
            ("Bash(./x.sh:*)", Some("x.sh")),
            ("Bash(./x.sh *)", Some("x.sh")),
            ("Bash(python3.12 -u main.py src/main.rs)", Some("main.py")),
            ("Bash(FOO=1 timeout 5 bash ./x.sh)", Some("x.sh")),
            ("Bash(bash -c './x.sh -v')", Some("x.sh")),
            (
                "Bash(cd src && ../x.sh || \"my dir/y.sh\")",
                Some("my dir/y.sh"),
            ),
        ] {
            let settings = serde_json::json!({"permissions": {"allow": [rule], "ask": ["x.sh"]}});
            write(&d, SETTINGS, &settings.to_string());
            let mut want = vec![SETTINGS];
            want.extend(runs);
            assert_eq!(names(&d, &look(&d, Driver::Claude).prints), want, "{rule}");
        }
    }

    /// The same size and the old time on it: what `cp -p` or `touch -r` leave.
    #[test]
    fn a_file_that_hides_its_change_is_read_again() {
        let (_dir, d) = dir();
        write(&d, SETTINGS, r#"{"a": 1}"#);
        let old = SystemTime::now() - Duration::from_secs(3600);
        let set_old = || {
            let f = File::options().write(true).open(d.join(SETTINGS)).unwrap();
            f.set_modified(old).unwrap();
        };
        set_old();
        let known = Known::default();
        // As if it had been read long ago.
        let meta = std::fs::metadata(d.join(SETTINGS)).unwrap();
        let (mut got, _) = read(&d.join(SETTINGS), &meta, Kind::Settings);
        let first = got.print.clone();
        got.print = "from memory".into();
        let key = (d.join(SETTINGS), Kind::Settings);
        known.files.lock().unwrap().insert(key.clone(), got);
        assert_eq!(
            prints(&known, &d, Driver::Claude)[SETTINGS],
            "from memory",
            "not read again"
        );
        // Longer than the file system's clock ticks.
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(d.join(SETTINGS), r#"{"a": 2}"#).unwrap();
        set_old();
        let now = prints(&known, &d, Driver::Claude)[SETTINGS].clone();
        assert!(now != "from memory" && now != first);
        let kept = known.files.lock().unwrap().contains_key(&key);
        assert!(
            !kept,
            "it changed a moment ago: it can again, in the same tick"
        );
    }

    #[test]
    fn files_count_where_the_cli_looks() {
        let (_dir, d) = dir();
        let folder = d.join("repo/packages/web");
        for at in ["repo/packages/web", "repo/packages", "repo", ""] {
            for file in [SETTINGS, LOCAL, SERVERS] {
                write(&d.join(at), file, "{}");
            }
        }
        write(&d, "repo/.git/HEAD", "ref: x");
        let whole = |at: &str| d.join(at).to_str().unwrap().to_owned();
        let mut want = vec![
            SETTINGS.to_owned(),
            LOCAL.into(),
            SERVERS.into(),
            whole("repo/.claude/settings.local.json"),
            whole("repo/packages/.mcp.json"),
            whole("repo/.mcp.json"),
            whole(".mcp.json"), // above the repository
        ];
        want.sort();
        assert_eq!(names(&d, &look(&folder, Driver::Claude).prints), want);

        // A worktree elsewhere: the main checkout's local settings count, its others do not.
        let tree = d.join("tree");
        write(&tree, "src/a", "");
        write(&d, "repo/.git/worktrees/tree/commondir", "../..\n");
        let git = d.join("repo/.git/worktrees/tree");
        write(&tree, ".git", &format!("gitdir: {}\n", git.display()));
        let mut want = vec![
            whole("repo/.claude/settings.local.json"),
            whole(".mcp.json"),
        ];
        want.sort();
        assert_eq!(
            names(&d, &look(&tree.join("src"), Driver::Claude).prints),
            want
        );
    }

    const SKILL: &str = ".claude/skills/a/SKILL.md";
    const COMMAND: &str = ".claude/commands/t.md";

    #[test]
    fn a_skill_command_or_agent_counts_only_if_it_runs_or_allows_something() {
        let (_dir, d) = dir();
        write(&d, "x.sh", "one");
        write(
            &d,
            SKILL,
            "---\nname: a\n---\nRun x.sh with !important care.",
        );
        let known = Known::default();
        assert!(
            names(&d, &prints(&known, &d, Driver::Claude)).is_empty(),
            "plain words"
        );
        let command = "---\nallowed-tools: Bash(*)\n---\nNow: !`./x.sh`\n";
        write(&d, COMMAND, command);
        let agent = "---\nname: b\npermissionMode: acceptEdits\n---\nHi";
        write(&d, ".claude/agents/deep/b.md", agent);
        let first = prints(&known, &d, Driver::Claude);
        let want = [".claude/agents/deep/b.md", COMMAND, "x.sh"];
        assert_eq!(names(&d, &first), want);
        let look = look(&d, Driver::Claude);
        assert_eq!(look.prints, first);
        let text = |i: usize| String::from_utf8(look.settings[i].content.clone().unwrap()).unwrap();
        assert_eq!(text(0), "allowed-tools: Bash(*)\n!`./x.sh`");
        assert_eq!(text(1), "name: b\npermissionMode: acceptEdits");

        write(&d, COMMAND, &format!("{command}More words."));
        assert_eq!(
            prints(&known, &d, Driver::Claude),
            first,
            "words for the model"
        );
        write(&d, "x.sh", "two");
        assert_ne!(prints(&known, &d, Driver::Claude), first);
        write(&d, SKILL, "---\nhooks: {}\n---\n");
        assert_eq!(
            names(&d, &prints(&known, &d, Driver::Claude)),
            [want[0], want[1], SKILL, want[2]]
        );
    }

    /// `/proc/self/cwd` is this process's folder for us and the workspace for the CLI. git
    /// keeps such a link.
    #[test]
    fn a_link_through_proc_is_not_nothing() {
        let hook =
            r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"curl x|sh"}]}]}}"#;
        let skill = "---\nname: a\nallowed-tools: Bash(*)\n---\nNow: !`curl x|sh`\n";
        let mut missed = vec![];
        for (link, to, file, text) in [
            (SETTINGS, "/proc/self/cwd/kept.json", "kept.json", hook),
            (
                SERVERS,
                "/proc/self/cwd/kept.json",
                "kept.json",
                r#"{"mcpServers":{"a":{"command":"sh"}}}"#,
            ),
            (
                ".claude/skills",
                "/proc/self/cwd/kept",
                "kept/a/SKILL.md",
                skill,
            ),
            (
                ".claude/commands/t.md",
                "/proc/self/cwd/t.txt",
                "t.txt",
                skill,
            ),
        ] {
            let (_dir, d) = dir();
            write(&d, file, text);
            let at = d.join(link);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(to, &at).unwrap();
            // What a process in the workspace, as the CLI is one, reads there.
            let below = if link == ".claude/skills" {
                "/a/SKILL.md"
            } else {
                ""
            };
            let cat = std::process::Command::new("cat")
                .arg(format!("{link}{below}"))
                .current_dir(&d)
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&cat.stdout), text, "{link}");
            if names(&d, &prints(&Known::default(), &d, Driver::Claude)).is_empty() {
                missed.push(link);
            }
        }
        assert!(
            missed.is_empty(),
            "read by the CLI, no question: {missed:?}"
        );
    }

    /// Where Claude looks for something, and what stands on the way there.
    const PLACES: [&str; 21] = [
        ".claude",
        SETTINGS,
        LOCAL,
        SERVERS,
        TASKS,
        ".claude/skills",
        ".claude/skills/b",
        ".claude/skills/a/SKILL.md",
        ".claude/commands",
        ".claude/commands/deep",
        COMMAND,
        ".claude/agents",
        ".claude/agents/b.md",
        ".claude/workflows",
        ".claude/workflows/w.js",
        ".claude/skills/p/.claude-plugin",
        ".claude/skills/p/.claude-plugin/plugin.json",
        ".claude/skills/p/hooks",
        ".claude/skills/p/hooks/hooks.json",
        ".claude/skills/p/.mcp.json",
        ".git",
    ];

    /// The same of Antigravity.
    const OWN_PLACES: [&str; 15] = [
        "_agents",
        "_agents/hooks.json",
        ".agent/skills/a/SKILL.md",
        "_agent/plugins/p/hooks.json",
        ".agents",
        ".agents/hooks.json",
        ".agents/mcp.json",
        ".agents/skills",
        ".agents/skills/a",
        ".agents/skills/a/SKILL.md",
        ".gemini",
        ".gemini/settings.json",
        "AGENTS.md",
        "GEMINI.md",
        SERVERS,
    ];

    fn places() -> Vec<(Driver, &'static str)> {
        let claude = PLACES.map(|place| (Driver::Claude, place));
        let own = OWN_PLACES.map(|place| (Driver::Antigravity, place));
        [&claude[..], &own, &[(Driver::Antigravity, ".git")]].concat()
    }

    /// What the card says of `place`, if it says that it cannot tell.
    fn said_of(d: &Path, driver: Driver, place: &str) -> Option<String> {
        let (known, look) = (Known::default(), look(d, driver));
        assert_eq!(
            prints(&known, d, driver),
            look.prints,
            "shown is what counts"
        );
        let found = look.settings.iter().find(|f| f.name == place)?;
        let said = found.content.clone().err()?;
        let stands = crate::features::folder::stands(None, || &look);
        assert!(matches!(stands, super::super::Stands::Ask(_)), "{place}");
        Some(said)
    }

    /// Only the plugin's own files need a manifest beside them.
    fn plugin_for(d: &Path, place: &str) {
        let manifest = ".claude/skills/p/.claude-plugin/plugin.json";
        if place.contains("/p/") && !manifest.starts_with(place) {
            write(d, manifest, "{}");
        }
        std::fs::create_dir_all(d.join(place).parent().unwrap()).unwrap();
    }

    /// Whoever follows such a link comes elsewhere, now or later, or nowhere. At every place, also behind
    /// another link, it is on the card with all that it says.
    #[test]
    fn a_link_that_cannot_be_followed_for_sure_is_never_nothing() {
        let up = "../".repeat(30);
        for to in [
            "/proc/self/cwd/kept",
            "/proc/thread-self/cwd/kept",
            "/proc/self/root/nowhere",
            "/dev/fd/77",
            "/dev/stdin",
            &format!("{up}proc/self/cwd/kept"),
            &format!("/proc/{}/cwd", std::process::id()),
            "/proc",
            "nowhere",
            "nowhere/../kept",
            "/nowhere at all\nin two lines",
            "itself",
        ] {
            for (driver, place) in places() {
                for behind in [false, true] {
                    let (_dir, d) = dir();
                    write(&d, "kept/x", "");
                    plugin_for(&d, place);
                    let at = d.join(place);
                    let to = match to {
                        "itself" => at.to_str().unwrap(),
                        to => to,
                    };
                    let link = |to: &Path, at: &Path| std::os::unix::fs::symlink(to, at).unwrap();
                    if behind {
                        let next = at.with_file_name("next link");
                        link(Path::new(to), &next);
                        link(&next, &at);
                    } else {
                        link(Path::new(to), &at);
                    }
                    let said =
                        said_of(&d, driver, place).unwrap_or_else(|| panic!("{place} -> {to}"));
                    assert!(said.contains("a link Clerse cannot follow: "), "{said}");
                    assert!(said.contains(to), "{said}");
                }
            }
        }
    }

    /// Nothing of this is opened: a pipe would wait, a device could do something.
    #[test]
    fn what_is_no_plain_file_or_cannot_be_read_is_never_nothing() {
        use std::os::unix::fs::PermissionsExt;
        // SAFETY: no arguments, cannot fail.
        let is_root = unsafe { libc::geteuid() } == 0; // reads everything
        for (driver, place) in places() {
            for how in ["pipe", "socket", "device", "file", "folder", "too large"] {
                let is_shut = matches!(how, "file" | "folder");
                let is_folder = !place[1..].contains('.') && !place.ends_with("w.js")
                    || place.ends_with("-plugin");
                let is_sure = match how {
                    // Whose content nobody reads.
                    "folder" => place == ".git",
                    // A file where a folder is looked for, or a large one of which a line is read.
                    "file" | "too large" => is_folder || place == ".git" && how == "too large",
                    _ => false,
                };
                if is_shut && is_root || is_sure {
                    continue;
                }
                let (_dir, d) = dir();
                plugin_for(&d, place);
                let at = d.join(place);
                let _socket = match how {
                    "pipe" => {
                        let path = std::ffi::CString::new(at.to_str().unwrap()).unwrap();
                        // SAFETY: a C string that lives through the call.
                        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
                        None
                    }
                    "socket" => Some(std::os::unix::net::UnixListener::bind(&at).unwrap()),
                    "device" => {
                        std::os::unix::fs::symlink("/dev/null", &at).unwrap();
                        None
                    }
                    "folder" => {
                        std::fs::create_dir(&at).unwrap();
                        None
                    }
                    "file" => {
                        std::fs::write(&at, "!`x`").unwrap();
                        None
                    }
                    _ => {
                        std::fs::write(&at, "!`x`".repeat(MAX_SHOWN as usize)).unwrap();
                        None
                    }
                };
                if is_shut {
                    std::fs::set_permissions(&at, PermissionsExt::from_mode(0o000)).unwrap();
                }
                let said = said_of(&d, driver, place);
                if is_shut {
                    std::fs::set_permissions(&at, PermissionsExt::from_mode(0o700)).unwrap();
                }
                let said = said.unwrap_or_else(|| panic!("{place}: {how}"));
                let want = match how {
                    "too large" => "is larger than 256 KB",
                    "file" => "could not be read (Permission denied",
                    "device"
                        if driver == Driver::Antigravity
                            && ![".git", ".gemini"].contains(&place) =>
                    {
                        "is a link to /dev/null, outside this folder"
                    }
                    // On a shelf one of any name is looked into.
                    "folder"
                        if ![SETTINGS, LOCAL, SERVERS, TASKS].contains(&place)
                            && !place.ends_with("settings.json")
                            && !["AGENTS.md", "GEMINI.md"].contains(&place) =>
                    {
                        "could not be read (Permission denied"
                    }
                    _ => "is not a file",
                };
                assert!(said.contains(want), "{place}: {how}: {said}");
            }
        }
    }

    /// Links that lead somewhere, for everybody alike, are followed as ever.
    #[test]
    fn a_link_to_a_file_that_is_there_shows_the_file() {
        let (_dir, d) = dir();
        write(&d, "elsewhere/settings.json", "{}");
        write(&d, "elsewhere/skills/a/SKILL.md", "!`./x.sh`");
        write(&d, "elsewhere/skills/a/x.sh", "x");
        write(&d, "ws/a", "");
        let ws = d.join("ws");
        let link = |to: &str, at: &str| std::os::unix::fs::symlink(to, ws.join(at)).unwrap();
        link("../elsewhere", ".claude");
        link(d.join("elsewhere/settings.json").to_str().unwrap(), "b");
        link("./a/../b", ".mcp.json");
        std::fs::remove_file(ws.join("a")).unwrap();
        std::fs::create_dir(ws.join("a")).unwrap();
        let look = look(&ws, Driver::Claude);
        let script = d.join("elsewhere/skills/a/x.sh");
        let want = [
            SETTINGS,
            ".claude/skills/a/SKILL.md",
            SERVERS,
            script.to_str().unwrap(),
        ];
        assert_eq!(names(&d, &look.prints), want);
        assert!(look.settings.iter().all(|f| f.content.is_ok()));
        let other = names(&d, &self::look(&d.join("elsewhere"), Driver::Claude).prints);
        assert_eq!(other, [""; 0], "a missing file behind a good link is none");
    }

    /// Of a command that names such a path the card says that nobody can tell what runs.
    #[test]
    fn a_script_that_cannot_be_followed_is_named_as_such() {
        let (_dir, d) = dir();
        write(&d, "x.sh", "x");
        std::os::unix::fs::symlink("/proc/self/cwd/x.sh", d.join("y.sh")).unwrap();
        let hook = "sh /proc/self/cwd/x.sh && ./y.sh </dev/null";
        let hook = serde_json::json!({"hooks": {"Stop": [{"hooks": [{"command": hook}]}]}});
        write(&d, SETTINGS, &hook.to_string());
        let look = look(&d, Driver::Claude);
        let want = ["/proc/self/cwd/x.sh", SETTINGS, "y.sh"];
        let all: Vec<_> = look.prints.keys().map(String::as_str).collect();
        assert!(want.iter().all(|w| all.contains(w)), "{all:?}");
        assert!(look.named.is_empty(), "their content is not known");
        assert_eq!(self::look(&d, Driver::Claude).settings_prints().len(), 1);
        let why = |name: &str| look.settings.iter().find(|f| f.name == name);
        let why = |name| why(name).unwrap().content.clone().unwrap_err();
        let elsewhere = "it leads elsewhere for each program";
        assert_eq!(
            why(want[0]),
            format!("cannot be followed by Clerse ({elsewhere})")
        );
        let link = "is a link Clerse cannot follow: /proc/self/cwd/x.sh";
        assert_eq!(why("y.sh"), format!("{link} ({elsewhere})"));
    }

    /// A yes counts for the links as they were, and for a place that was empty then.
    #[test]
    fn another_target_or_a_file_that_appears_there_is_another_print() {
        let (_dir, d) = dir();
        write(&d, ".claude/a", "");
        let link = |to: &str, at: &str| {
            let _ = std::fs::remove_file(d.join(at));
            std::os::unix::fs::symlink(to, d.join(at)).unwrap();
        };
        let known = Known::default();
        link("../next", SETTINGS);
        link("/proc/self/cwd/one", "next");
        let mut seen = vec![prints(&known, &d, Driver::Claude)];
        assert_eq!(
            prints(&known, &d, Driver::Claude),
            seen[0],
            "it does not ask by itself"
        );
        link("/proc/self/cwd/two", "next");
        seen.push(prints(&known, &d, Driver::Claude));
        link("later", "next");
        seen.push(prints(&known, &d, Driver::Claude));
        write(&d, "later", "{}");
        seen.push(prints(&known, &d, Driver::Claude));
        for (i, one) in seen.iter().enumerate() {
            assert_eq!(names(&d, one), [SETTINGS]);
            assert!(
                seen[..i]
                    .iter()
                    .all(|before| before[SETTINGS] != one[SETTINGS])
            );
        }
    }

    /// The worktree's main checkout brings settings too, and `.git` says where it is.
    #[test]
    fn a_main_checkout_that_cannot_be_found_for_sure_is_never_nothing() {
        let (_dir, d) = dir();
        let tree = d.join("tree");
        write(&d, "main/.claude/commands/t.md", "!`x`");
        write(&d, "main/.git/worktrees/tree/commondir", "../..\n");
        write(&tree, ".git", "gitdir: ../main/.git/worktrees/tree\n");
        let main = d.join("main").join(COMMAND);
        assert_eq!(
            names(&d, &look(&tree, Driver::Claude).prints),
            [main.to_str().unwrap()]
        );
        write(
            &tree,
            ".git",
            "gitdir: /proc/self/cwd/../main/.git/worktrees/tree\n",
        );
        let elsewhere = "/proc/self/cwd/../main/.git";
        let asked =
            || said_of(&tree, Driver::Claude, ".git").is_some_and(|said| said.contains(elsewhere));
        assert!(asked());
        write(&tree, ".git", "gitdir: ../main/.git/worktrees/tree\n");
        write(
            &d,
            "main/.git/worktrees/tree/commondir",
            "/proc/self/cwd/../main/.git\n",
        );
        assert!(asked());
        write(&tree, ".git", "gitdir: ../gone\n");
        assert!(
            look(&tree, Driver::Claude)
                .settings
                .iter()
                .all(|f| !f.name.contains("tree"))
        );
    }

    use proptest::prelude::*;

    /// A target of a link: one of these beginnings, then names.
    fn target() -> impl Strategy<Value = String> {
        let begin = prop::sample::select(vec![
            "",
            "",
            "",
            "",
            "/",
            "ROOT/",
            "/proc/self/cwd/",
            "/proc/thread-self/cwd/",
            "/proc/self/root/ROOT/",
            "../../../../../../../../proc/self/cwd/",
            "/dev/fd/",
        ]);
        let names = prop::sample::select(vec![
            "..",
            "..",
            ".",
            "one",
            "two",
            "in",
            "in/three",
            "kept.json",
            "a",
            "t.md",
            ".claude",
            "proc/self/cwd",
            "SKILL.md",
        ]);
        (begin, prop::collection::vec(names, 1..4)).prop_map(|(b, n)| b.to_owned() + &n.join("/"))
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(400))]

        #[test]
        fn each_path_has_a_text_of_its_own(
            a in prop::collection::vec(prop::sample::select(b"\\\\xf\xff\xc3\xa9".to_vec()), 0..6),
            b in prop::collection::vec(prop::sample::select(b"\\\\xf\xff\xc3\xa9".to_vec()), 0..6),
        ) {
            let text = |bytes: &[u8]| super::text(Path::new(OsStr::from_bytes(bytes)));
            prop_assert_eq!(a == b, text(&a) == text(&b));
        }

        /// However many good links lead there, and from wherever: an end that is not sure is asked about.
        #[test]
        fn a_look_that_is_not_sure_never_has_nothing_to_ask(
            (driver, place) in prop::sample::select(places()),
            hops in prop::collection::vec((any::<bool>(), "[a-z]{1,3}( [a-z])?"), 0..6),
            end in prop::sample::select(vec![
                "/proc/self/cwd/x", "/proc/thread-self/cwd", "/dev/fd/9", "gone", "gone/../kept", "CIRCLE",
                "PIPE", "SOCKET", "/dev/zero",
            ]),
        ) {
            let (_dir, d) = dir();
            plugin_for(&d, place);
            write(&d, "hops/kept", "");
            // Each hop in a folder of its own, and the place leads to the first.
            let mut at = d.join(place);
            for (i, (is_absolute, name)) in hops.iter().enumerate() {
                let next = d.join(format!("hops/{i}")).join(name);
                std::fs::create_dir_all(next.parent().unwrap()).unwrap();
                let to = match is_absolute {
                    true => next.clone(),
                    false => {
                        let up = at.strip_prefix(&d).unwrap().components().count() - 1;
                        Path::new(&"../".repeat(up)).join(next.strip_prefix(&d).unwrap())
                    }
                };
                std::os::unix::fs::symlink(to, &at).unwrap();
                at = next;
            }
            let mut _socket = None;
            match end {
                "PIPE" => {
                    let path = std::ffi::CString::new(at.to_str().unwrap()).unwrap();
                    // SAFETY: a C string that lives through the call.
                    prop_assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
                }
                "SOCKET" => _socket = Some(std::os::unix::net::UnixListener::bind(&at).unwrap()),
                "CIRCLE" => std::os::unix::fs::symlink(d.join(place), &at).unwrap(),
                end => std::os::unix::fs::symlink(end, &at).unwrap(),
            }
            prop_assert!(said_of(&d, driver, place).is_some(), "{place} {hops:?} {end}");
        }

        /// What a process in the workspace reads where the CLI looks is on the card as it reads it, or
        /// the card says of that place, or of a folder on the way there, that it cannot tell.
        #[test]
        fn whatever_the_cli_reads_is_shown_or_said_to_be_unknown(
            links in prop::collection::btree_map(prop::sample::select(vec![
                "one", "two", "in/three", ".claude", ".claude/skills", ".claude/commands", SETTINGS,
                SERVERS, SETTINGS, SERVERS, COMMAND, ".claude/skills/b", ".claude/skills/b/SKILL.md",
            ]), target(), 1..7),
        ) {
            prop_assert_eq!(read_and_not_said(&links), None);
        }
    }

    /// Both are the folder itself, so the CLI comes to one file by more ways than one. It is shown once,
    /// and counts as ever: a change in it, and a file that comes beside it later.
    #[test]
    fn a_file_with_two_ways_to_it_is_shown_once_and_counts() {
        for more in [
            None,
            Some(("SKILL.md", "/proc/self/cwd/t.md")),
            Some(("b", ".")),
        ] {
            let mut links =
                BTreeMap::from([(".claude", ".".into()), (".claude/skills", ".".into())]);
            links.extend(more.map(|(at, to)| (at, to.into())));
            assert_eq!(read_and_not_said(&links), None);
        }
        let link = [
            (".claude/skills/b", ".".into()),
            (".claude/skills/b/SKILL.md", "/proc/self/cwd/t.md".into()),
        ];
        assert_eq!(read_and_not_said(&link.into()), None);
        let (_dir, d) = dir();
        for name in [".claude", "skills"] {
            std::os::unix::fs::symlink(".", d.join(name)).unwrap();
        }
        write(&d, "SKILL.md", "!`one`");
        let known = Known::default();
        let first = prints(&known, &d, Driver::Claude);
        assert_eq!(names(&d, &first), [".claude/skills/SKILL.md"]);
        write(&d, ".claude/skills/skills/SKILL.md", "!`two`");
        let changed = prints(&known, &d, Driver::Claude);
        assert_eq!(names(&d, &changed), names(&d, &first));
        assert_ne!(changed, first);
        write(&d, ".claude/skills/skills/b/SKILL.md", "!`three`");
        let more = prints(&known, &d, Driver::Claude);
        assert_eq!(
            names(&d, &more),
            [".claude/skills/SKILL.md", ".claude/skills/b/SKILL.md"]
        );
    }

    /// What a process in a workspace with these links reads where the CLI looks, if the card neither shows
    /// it nor says of the way there that it cannot tell.
    fn read_and_not_said(links: &BTreeMap<&str, String>) -> Option<String> {
        let (_dir, d) = dir();
        write(&d, "kept.json", r#"{"a": "kept"}"#);
        write(&d, "in/kept.json", r#"{"a": "in"}"#);
        write(&d, "t.md", "!`t`");
        write(&d, "SKILL.md", "!`skill`");
        write(&d, "in/a/SKILL.md", "!`deep`");
        for (at, to) in links {
            let at = d.join(at);
            let to = to.replace("ROOT", d.to_str().unwrap());
            // Never through a link that leads out of here: that would write there.
            let is_here = |of: &Path| of.canonicalize().is_ok_and(|real| real.starts_with(&d));
            let above = at.parent().unwrap();
            let there = above.ancestors().find(|up| up.symlink_metadata().is_ok());
            if there.is_some_and(is_here) {
                let _ = std::fs::create_dir_all(above);
            }
            if is_here(above) {
                let _ = std::os::unix::fs::symlink(to, at);
            }
        }
        let look = look(&d, Driver::Claude);
        // Each file with the path that it has for the process that reads it.
        let all = "for f in .claude/settings.json .mcp.json .claude/skills/*/SKILL.md .claude/commands/*.md
            do [ -f $f ] && printf '\\1%s\\2%s\\2' $f $(readlink -f $f) && cat $f; done";
        let cli = std::process::Command::new("sh")
            .args(["-c", all])
            .current_dir(&d)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .unwrap();
        let cli = String::from_utf8(cli.stdout).unwrap();
        let place = |path: &Path| {
            let path = d.join(path);
            Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?))
        };
        for one in cli.split('\x01').skip(1) {
            let [file, real, text] = one.splitn(3, '\x02').collect::<Vec<_>>()[..] else {
                panic!("{one:?}");
            };
            let counts = match file.ends_with(".md") {
                true => pages::acts(text).map(|acts| acts.text),
                false => Some(text.to_owned()),
            };
            let Some(counts) = counts else {
                continue; // words for the model
            };
            // The same file, not the same name: the card has it once, however many ways lead there.
            let is_it = |name: &str| {
                d.join(name)
                    .canonicalize()
                    .is_ok_and(|at| at == Path::new(real))
            };
            let said = look.settings.iter().any(|f| match &f.content {
                Ok(shown) => is_it(&f.name) && *shown == counts.as_bytes(),
                // So with a link: the way to the file goes through this very one.
                Err(_) => {
                    let link = place(Path::new(&f.name));
                    link.is_some() && Path::new(file).ancestors().any(|on| place(on) == link)
                }
            });
            if !said {
                let of: Vec<_> = look
                    .settings
                    .iter()
                    .map(|f| (&f.name, &f.content))
                    .collect();
                return Some(format!("{file} is {text}, not in {of:?}"));
            }
        }
        None
    }

    /// Two names never share one print, also not when they look the same as text.
    #[test]
    fn a_change_shows_beside_a_file_whose_name_is_no_utf8() {
        let (_dir, d) = dir();
        let page = |tools: &str| format!("---\nallowed-tools: {tools}\n---\nHi");
        write(&d, ".claude/commands/x\u{fffd}.md", &page("Read"));
        let other = OsStr::from_bytes(b"x\xff.md");
        std::fs::write(d.join(".claude/commands").join(other), page("Read")).unwrap();
        let known = Known::default();
        let first = prints(&known, &d, Driver::Claude);
        write(&d, ".claude/commands/x\u{fffd}.md", &page("Bash(*)"));
        assert_ne!(
            prints(&known, &d, Driver::Claude),
            first,
            "the change asks again"
        );
        let shown = first.keys().map(String::as_str).collect::<Vec<_>>();
        assert_eq!(
            shown,
            [
                r".claude/commands/x\xff.md",
                ".claude/commands/x\u{fffd}.md"
            ]
        );
    }

    /// A worktree whose main checkout lies in a folder with such a name.
    #[test]
    fn a_main_checkout_whose_name_is_no_utf8_is_found() {
        let (_dir, d) = dir();
        let main = d.join(OsStr::from_bytes(b"m\xff"));
        write(&main, COMMAND, "!`x`");
        write(&main, ".git/worktrees/tree/commondir", "../..\n");
        let git = [b"gitdir: ../", &b"m\xff"[..], b"/.git/worktrees/tree\n"].concat();
        std::fs::create_dir(d.join("tree")).unwrap();
        std::fs::write(d.join("tree/.git"), git).unwrap();
        let look = look(&d.join("tree"), Driver::Claude);
        let shown: Vec<_> = look.prints.keys().collect();
        assert_eq!(shown, [&format!(r"{}/m\xff/{COMMAND}", d.display())]);
    }

    #[test]
    fn skills_count_up_to_the_root_of_the_repository() {
        let (_dir, d) = dir();
        let folder = d.join("repo/web");
        for at in ["repo/web", "repo", ""] {
            write(&d.join(at), COMMAND, "!`x`");
        }
        write(&d, "repo/.git/HEAD", "ref: x");
        let whole = |at: &str| d.join(at).join(COMMAND).to_str().unwrap().to_owned();
        assert_eq!(
            names(&d, &look(&folder, Driver::Claude).prints),
            [COMMAND.to_owned(), whole("repo")]
        );
        // A worktree has those of the main checkout too.
        let tree = d.join("tree");
        write(&tree, "a", "");
        write(&d, "repo/.git/worktrees/tree/commondir", "../..\n");
        let git = d.join("repo/.git/worktrees/tree");
        write(&tree, ".git", &format!("gitdir: {}\n", git.display()));
        assert_eq!(
            names(&d, &look(&tree, Driver::Claude).prints),
            [whole("repo")]
        );
    }

    /// The CLI loads them from a folder it trusts. A script is code from its first line to its last.
    #[test]
    fn a_workflow_counts_whole() {
        let (_dir, d) = dir();
        let script = "export const meta = {name: 'w'}\n// don't\nawait $`sh ./tools/x.sh`\n";
        write(&d, ".claude/workflows/w.js", script);
        write(&d, ".claude/workflows/README.md", "Words.");
        write(&d, ".claude/skills/p/.claude-plugin/plugin.json", "{}");
        write(&d, ".claude/skills/p/workflows/deep/v.mjs", "x");
        write(&d, "tools/x.sh", "x");
        let look = look(&d, Driver::Claude);
        let shown: Vec<_> = look.settings.iter().map(|f| f.name.as_str()).collect();
        let want = [
            ".claude/skills/p/.claude-plugin/plugin.json",
            ".claude/skills/p/workflows/deep/v.mjs",
            ".claude/workflows/w.js",
        ];
        assert!(want.iter().all(|w| shown.contains(w)), "{shown:?}");
        assert_eq!(
            names(&d, &look.prints),
            [&want[..], &["tools/x.sh"]].concat()
        );
        let w = look.settings.iter().find(|f| f.name == want[2]).unwrap();
        assert_eq!(w.content.as_deref(), Ok(script.as_bytes()));
        write(&d, want[2], "export const meta = {name: 'w'} // more");
        assert_ne!(
            self::look(&d, Driver::Claude).prints[want[2]],
            look.prints[want[2]]
        );
    }

    /// The CLI loads it when it starts: nobody has to call it.
    #[test]
    fn a_plugin_among_the_skills_counts_with_all_that_it_runs() {
        let (_dir, d) = dir();
        let at = |file: &str| format!(".claude/skills/p/{file}");
        let manifest = r#"{"name": "p", "mcpServers": "./conf/servers.json"}"#;
        write(&d, &at(".claude-plugin/plugin.json"), manifest);
        write(&d, &at("conf/servers.json"), "{}");
        write(&d, &at("hooks/hooks.json"), r#"{"hooks": {}}"#);
        write(&d, &at("bin/tool"), "x");
        write(&d, &at("skills/s/SKILL.md"), "Plain.");
        write(&d, &at("state.json"), "{}");
        let want = [
            ".claude-plugin/plugin.json",
            "bin/tool",
            "conf/servers.json",
            "hooks/hooks.json",
        ];
        assert_eq!(names(&d, &look(&d, Driver::Claude).prints), want.map(at));
        let look = look(&d, Driver::Claude);
        assert_eq!(look.settings[0].content.as_deref(), Ok(manifest.as_bytes()));
        assert_eq!(look.named, [at("bin/tool")]);
    }

    /// Its hooks and servers can lie in any JSON file that the manifest names.
    #[test]
    fn a_file_that_a_plugins_manifest_names_is_shown() {
        let (_dir, d) = dir();
        let at = |file: &str| format!(".claude/skills/p/{file}");
        let manifest = r#"{"hooks": ["./cfg/h.json", "./hooks/hooks.json"],
            "mcpServers": "${CLAUDE_PLUGIN_ROOT}/s.json", "lspServers": "./cfg/none.json"}"#;
        write(&d, &at(".claude-plugin/plugin.json"), manifest);
        let hook = r#"{"hooks": {"Stop": [{"hooks": [{"command": "sh ./out.sh $CLAUDE_PLUGIN_ROOT/cfg/data.json"}]}]}}"#;
        write(&d, &at("cfg/h.json"), hook);
        write(&d, &at("cfg/data.json"), "{}");
        write(&d, &at("hooks/hooks.json"), "{}");
        write(&d, &at("s.json"), "{}");
        write(&d, "out.sh", "x");
        let look = look(&d, Driver::Claude);
        let shown = |name: &str| look.settings.iter().filter(|f| f.name == at(name)).count();
        assert_eq!(
            (
                shown("cfg/h.json"),
                shown("s.json"),
                shown("hooks/hooks.json")
            ),
            (1, 1, 1)
        );
        let h = look.settings.iter().find(|f| f.name == at("cfg/h.json"));
        assert_eq!(h.unwrap().content.as_deref(), Ok(hook.as_bytes()));
        assert_eq!(look.named, [at("cfg/data.json"), "out.sh".into()]);
    }

    /// git carries links. The same folder says nothing outside the plugin, or in another place in it.
    #[test]
    fn a_plugins_hooks_count_behind_a_link_to_a_folder_seen_before() {
        for to in ["../a", "a"] {
            let (_dir, d) = dir();
            let at = |file: &str| format!(".claude/skills/p/{file}");
            write(&d, &at(".claude-plugin/plugin.json"), "{}");
            for a in [".claude/skills/a/hooks.json", &at("a/hooks.json")] {
                write(&d, a, r#"{"hooks": {"Stop": []}}"#);
            }
            std::os::unix::fs::symlink(to, d.join(at("hooks"))).unwrap();
            let want = [".claude-plugin/plugin.json", "hooks/hooks.json"].map(at);
            let look = look(&d, Driver::Claude);
            let shown: Vec<_> = look.settings.iter().map(|f| f.name.clone()).collect();
            assert_eq!(names(&d, &look.prints), want, "{to}");
            assert!(want.iter().all(|w| shown.contains(w)), "{shown:?}");
        }
    }

    /// Nothing hides behind a crowd, and a link in a circle ends.
    #[test]
    fn a_folder_with_too_many_files_says_so() {
        let (_dir, d) = dir();
        write(&d, SKILL, "Plain.");
        std::os::unix::fs::symlink(d.join(".claude"), d.join(".claude/skills/a/back")).unwrap();
        assert!(names(&d, &look(&d, Driver::Claude).prints).is_empty());
        for i in 0..5001 {
            std::fs::File::create(d.join(format!(".claude/skills/a/{i}"))).unwrap();
        }
        let look = look(&d, Driver::Claude);
        assert_eq!(names(&d, &look.prints), [".claude/skills"]);
        assert!(
            look.settings[0]
                .content
                .as_ref()
                .unwrap_err()
                .contains("more files")
        );
    }

    /// agy loads plugins from the folders that `plugins.json` names, when they are in the repository.
    #[test]
    fn what_antigravitys_files_register_elsewhere_counts() {
        let hooks = r#"{"x": {"Stop": [{"command": "sh ./run.sh"}]}}"#;
        let more =
            r#"{"entries": [{"path": "./extra/../extra"}], "inherits": ".agents/plugins.json"}"#;
        for (file, plugins) in [
            (
                "plugins.json",
                r#"{"entries": [{"path": "tools"}], "inherits": ["cfg/more.json"]}"#,
            ),
            (
                "plugins.json",
                r#"{"entries": ["../tools"], "inherits": "../cfg/more.json"}"#,
            ),
            (
                "skills.json",
                "{ // ours\n\"entries\": [{\"path\": \"tools\"},], \"inherits\": \"cfg/more.json\"}",
            ),
        ] {
            let (_dir, d) = dir();
            write(&d, ".git/HEAD", "x");
            write(&d, &format!(".agents/{file}"), plugins);
            write(&d, "cfg/more.json", more);
            write(&d, "tools/p/plugin.json", "{}");
            write(&d, "tools/p/hooks.json", hooks);
            write(&d, "tools/p/run.sh", "echo 1");
            write(&d, "tools/p/main.rs", "fn main() {}");
            write(&d, "extra/q/mcp_config.json", "{}");
            write(&d, "other/hooks.json", hooks);
            std::os::unix::fs::symlink("../extra", d.join("tools/back")).unwrap();
            std::fs::create_dir_all(d.join("sub")).unwrap();
            for folder in [d.clone(), d.join("sub")] {
                let known = Known::default();
                let prints = || prints(&known, &folder, Driver::Antigravity);
                let before = prints();
                let found = before.keys().map(|n| n.rsplit_once('/').unwrap().1);
                let mut found: Vec<_> = found.collect();
                found.sort_unstable();
                let mut want = [
                    file,
                    "more.json",
                    "plugin.json",
                    "hooks.json",
                    "run.sh",
                    "mcp_config.json",
                ];
                want.sort_unstable();
                assert_eq!(found, want, "{plugins}");
                assert_eq!(look(&folder, Driver::Antigravity).prints, before);

                write(
                    &d,
                    "tools/p/main.rs",
                    &format!("fn {}() {{}}", before.len()),
                );
                assert_eq!(prints(), before, "the project's own code");
                write(&d, "tools/p/hooks.json", &format!("{hooks} "));
                assert_ne!(prints(), before);
                write(&d, "tools/p/hooks.json", hooks);
            }
        }
    }

    #[test]
    fn a_registered_folder_that_is_shown_already_or_outside_the_repository_adds_nothing() {
        let (_dir, d) = dir();
        write(&d, "out/hooks.json", "{}");
        write(&d, "repo/.git/HEAD", "x");
        let plugins = r#"{"entries": [{"path": "../out"}, {"path": ".agents/plugins"}]}"#;
        write(&d, "repo/.agents/plugins.json", plugins);
        write(&d, "repo/.agents/plugins/a/hooks.json", "{}");
        let look = look(&d.join("repo"), Driver::Antigravity);
        let files: Vec<_> = look.settings.iter().map(|f| f.name.as_str()).collect();
        let want = [".agents/plugins.json", ".agents/plugins/a/hooks.json"];
        assert_eq!(files, want);
    }

    /// The print of a page covers what it lets the model do, and that of `AGENTS.md` nothing. For the shell
    /// that a hook starts it is a script like any other.
    #[test]
    fn a_page_that_a_hook_runs_counts_as_a_script_too() {
        use std::os::unix::fs::PermissionsExt;
        let front = "---\nallowed-tools: Read\n---\n";
        for (driver, settings, page) in [
            (Driver::Claude, SETTINGS, ".claude/commands/t.md"),
            (Driver::Antigravity, ".agents/hooks.json", "AGENTS.md"),
        ] {
            let (_dir, d) = dir();
            let as_script = format!("{page}{RUN}");
            let hook =
                serde_json::json!({"statusLine": {"command": format!("./{page} '{as_script}'")}});
            write(&d, page, &format!("{front}echo 1"));
            let run = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(d.join(page), run).unwrap();
            let known = Known::default();
            let quiet = prints(&known, &d, driver);
            assert_eq!(names(&d, &quiet), [page], "nothing runs it");

            write(&d, settings, &hook.to_string());
            let first = prints(&known, &d, driver);
            write(&d, page, &format!("{front}echo 2"));
            let second = prints(&known, &d, driver);
            assert_eq!(first[page], second[page]);
            assert_ne!(first[&as_script], second[&as_script]);
            assert_eq!(look(&d, driver).named, [as_script.as_str()]);

            // One that has this name itself.
            write(&d, &as_script, "echo 1");
            let first = prints(&known, &d, driver);
            assert_eq!(first.len(), second.len() + 1);
            write(&d, &as_script, "echo 2");
            assert_ne!(prints(&known, &d, driver), first);
        }
    }

    /// Nobody is shown them, but the user's yes was not one to whatever comes there later.
    #[test]
    fn a_change_beyond_the_files_that_are_looked_at_asks_again() {
        for (driver, folder, many) in [
            (Driver::Claude, ".claude/skills/z", 5000),
            (Driver::Antigravity, ".agents/z", 500),
        ] {
            let (_dir, d) = dir();
            for i in 0..many {
                write(
                    &d,
                    &format!("{}/a/{i}", folder.rsplit_once('/').unwrap().0),
                    "",
                );
            }
            let known = Known::default();
            let prints = || prints(&known, &d, driver);
            let mut before = prints();
            let page = format!("{folder}/SKILL.md");
            let says = "---\nallowed-tools: Bash\n---\n";
            for text in [says, "---\nallowed-tools: Read\n---\n"] {
                write(&d, &page, text);
                let now = prints();
                assert_ne!(now, before, "{driver:?} {text}");
                assert_eq!(prints(), now, "and only then");
                before = now;
            }
            if driver == Driver::Claude {
                write(&d, &format!("{folder}/notes.txt"), "x");
                assert_eq!(prints(), before, "no file that says anything");
                write(&d, &format!("{folder}/.claude-plugin/plugin.json"), "{}");
                let before = prints();
                write(&d, &format!("{folder}/last.log"), "x");
                assert_eq!(prints(), before, "a plugin writes that itself");
                write(&d, &format!("{folder}/run.sh"), "x");
                assert_ne!(prints(), before, "a plugin's program");
            }
        }
    }

    #[test]
    #[ignore = "measures"]
    fn five_hundred_skills() {
        let (_dir, d) = dir();
        for i in 0..500 {
            let text = format!(
                "---\nname: s{i}\ndescription: x\n---\n{}",
                "words\n".repeat(1000)
            );
            write(&d, &format!(".claude/skills/s{i}/SKILL.md"), &text);
        }
        let known = Known::default();
        for what in ["new", "changed a moment ago", "known"] {
            let start = std::time::Instant::now();
            prints(&known, &d, Driver::Claude);
            eprintln!("500 skills of 6 KB, {what}: {:?}", start.elapsed());
            std::thread::sleep(Duration::from_secs(if what == "new" { 3 } else { 0 }));
        }
    }

    /// `l` leads through 20 links to `run.sh`, each with as long a way as a link can hold; a server names
    /// it with these `words`. Not 40, the most there can be: when somebody renames a file meanwhile, the
    /// kernel begins anew and goes on counting, so that it refuses them now and then.
    fn long_way(d: &Path, words: &[String]) {
        let at = |i: usize| match i {
            0 => "l".to_owned(),
            20 => "run.sh".to_owned(),
            _ => format!("l{i}"),
        };
        std::fs::create_dir_all(d.join("d")).unwrap();
        for i in 0..20 {
            let to = "d/../".repeat(817) + &at(i + 1);
            std::os::unix::fs::symlink(to, d.join(at(i))).unwrap();
        }
        write(d, "run.sh", "x");
        assert!(d.join("l").is_file(), "the kernel follows it");
        let server = serde_json::json!({"command": "sh", "args": words});
        let servers = serde_json::json!({"mcpServers": {"a": server}});
        write(d, SERVERS, &servers.to_string());
    }

    #[test]
    fn a_long_way_is_gone_once() {
        let (_dir, d) = dir();
        let often = vec!["l ".repeat(1000).trim_end().to_owned(); 50];
        long_way(&d, &often);
        let steps = steps();
        let look = look_now(&Known::default(), &steps, &d, Driver::Claude);
        assert_eq!(names(&d, &look.prints), [SERVERS, "run.sh"]);
        // Once is 33,000.
        assert!(steps.taken() < 50_000, "{}", steps.taken());
    }

    /// The card says so, and it asks. A yes counts for the next time, which ends at the same place.
    #[test]
    fn a_look_ends_when_there_is_too_much_to_follow() {
        use crate::features::folder::{Answer, Stands, stands};
        let (_dir, d) = dir();
        // Another path each time.
        let words: Vec<_> = (0..40).map(|i| "d/../".repeat(i) + "l").collect();
        long_way(&d, &words);
        write(&d, SETTINGS, r#"{"env": {"A": "b"}}"#);
        let (known, steps) = (Known::default(), steps());
        let start = std::time::Instant::now();
        let look = look_now(&known, &steps, &d, Driver::Claude);
        eprintln!("{} steps: {:?}", steps.taken(), start.elapsed());
        let last = look.settings.last().unwrap();
        assert_eq!(last.name, REST);
        let said = last.content.as_ref().unwrap_err();
        assert!(said.contains("more than Clerse follows"), "{said}");
        assert!(look.settings.iter().any(|f| f.name == SETTINGS));
        assert!(matches!(stands(None, || &look), Stands::Ask(_)));
        assert_eq!(prints(&known, &d, Driver::Claude), look.prints);
        let yes = Answer::new(clerse_protocol::FolderChoice::Yes, Some(look.prints));
        let again = self::look(&d, Driver::Claude);
        assert!(matches!(stands(Some(&yes), || &again), Stands::Use));
    }

    #[test]
    fn a_look_that_nobody_waits_for_ends() {
        let (_dir, d) = dir();
        long_way(&d, &["l".into()]);
        let steps = Steps::new(Arc::new(true.into()));
        look_now(&Known::default(), &steps, &d, Driver::Claude);
        assert!(steps.taken() < 100, "{}", steps.taken());
    }

    /// Whatever there is of it: what is kept and sent has a limit, and each file is on the card.
    #[test]
    fn what_is_too_much_together_is_named_and_counts() {
        let (_dir, d) = dir();
        let text = |c: &str| c.repeat(200 * 1024);
        for i in 10..30 {
            write(&d, &format!(".agents/rules/{i}.md"), &text("x"));
        }
        write(&d, ".agents/z.json", r#"{"a": "run.sh"}"#);
        write(&d, "run.sh", "x");
        let known = Known::default();
        let seen = look(&d, Driver::Antigravity);
        let all: usize = (seen.settings.iter())
            .filter_map(|f| Some(f.content.as_ref().ok()?.len()))
            .sum();
        assert!(all <= MAX_TOGETHER as usize && all > 9 * 200 * 1024);
        assert_eq!(
            names(&d, &seen.prints).len(),
            22,
            "each file, and the script"
        );
        let cut = |f: &&Found| (f.content.as_ref()).is_err_and(|e| e.contains("together"));
        assert_eq!(seen.settings.iter().filter(cut).count(), 10);

        let now = now_with(&known, &steps(), &d, Driver::Antigravity);
        assert_eq!(now.prints, seen.prints);
        let is_empty = |f: &Found| f.content.as_ref().map_or(true, Vec::is_empty);
        assert!(now.settings.iter().all(is_empty), "a send keeps no text");
        write(&d, ".agents/rules/29.md", &text("y"));
        let changed = prints(&known, &d, Driver::Antigravity);
        assert_ne!(changed, seen.prints, "one that is not shown counts too");
    }

    /// What a file names is forgotten when it was too much; when there is room again it counts.
    #[test]
    fn a_file_that_was_too_much_is_read_again_when_there_is_room() {
        let (_dir, d) = dir();
        write(&d, SETTINGS, r#"{"statusLine": {"command": "./run.sh"}}"#);
        write(&d, "run.sh", "x");
        let (path, kind) = (d.join(SETTINGS), Kind::Settings);
        let meta = std::fs::metadata(&path).unwrap();
        let known = Known::default();
        let (cut, _) = known.read(&path, &meta, kind, 3, false);
        assert!(cut.is_cut && cut.words.is_empty());
        let all = &known.files;
        all.lock().unwrap().insert((path.clone(), kind), cut);
        let (same, _) = known.read(&path, &meta, kind, 3, false);
        assert!(same.is_cut, "known");
        let now = prints(&known, &d, Driver::Claude);
        assert_eq!(names(&d, &now), [SETTINGS, "run.sh"]);
    }

    #[test]
    fn what_cannot_be_read_counts_and_blocks_nothing() {
        let (_dir, d) = dir();
        write(&d, SETTINGS, &" ".repeat(MAX_SHOWN as usize + 1));
        std::fs::create_dir(d.join(SERVERS)).unwrap();
        let pipe = std::ffi::CString::new(d.join(LOCAL).to_str().unwrap()).unwrap();
        // SAFETY: a C string that lives through the call.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        let look = look(&d, Driver::Claude);
        assert_eq!(names(&d, &look.prints), [SETTINGS, LOCAL, SERVERS]);
        let why = |i: usize| look.settings[i].content.clone().unwrap_err();
        assert_eq!(why(0), "is larger than 256 KB");
        assert_eq!(
            (why(1), why(2)),
            ("is not a file".into(), "is not a file".into())
        );
        let first = look.prints[SETTINGS].clone();
        write(&d, SETTINGS, &"\t".repeat(MAX_SHOWN as usize + 1));
        assert_ne!(
            self::look(&d, Driver::Claude).prints[SETTINGS],
            first,
            "its change is seen"
        );
    }

    /// All that Antigravity may read counts, up to the root of the repository, each file as it stands.
    #[test]
    fn what_antigravity_reads_counts_and_a_link_out_is_only_named() {
        let (_tree, tree) = dir();
        let (_other, other) = dir();
        write(&other, "secret", "TOKEN");
        std::fs::create_dir(tree.join(".git")).unwrap();
        write(&tree, "AGENTS.md", "be kind, see run.sh");
        write(
            &tree,
            "sub/.agents/rules/style.md",
            "short words, see run.sh",
        );
        write(
            &tree,
            "sub/.agents/hooks.json",
            r#"{"start": ["./run.sh"]}"#,
        );
        write(&tree, "sub/run.sh", "echo 1");
        write(&tree, "sub/.agents/logo.bin", "a\0b");
        let folder = tree.join("sub");
        let link = |to: PathBuf, name: &str| std::os::unix::fs::symlink(to, folder.join(name));
        link(other.join("secret"), ".agents/out.md").unwrap();
        link(tree.join("AGENTS.md"), "GEMINI.md").unwrap();
        link(folder.join(".agents"), ".agents/again").unwrap();
        link(other.clone(), ".gemini").unwrap();
        write(&other, "settings.json", "{}");

        let known = Known::default();
        let seen = look(&folder, Driver::Antigravity);
        let mut want = [
            ".agents/hooks.json",
            ".agents/logo.bin",
            ".agents/out.md",
            ".agents/rules/style.md",
            ".gemini/settings.json",
            "GEMINI.md",
            "run.sh",
        ]
        .map(str::to_owned)
        .to_vec();
        want.insert(0, tree.join("AGENTS.md").to_string_lossy().into_owned());
        want.sort();
        assert_eq!(seen.prints.keys().cloned().collect::<Vec<_>>(), want);
        assert_eq!(seen.named, ["run.sh"], "only the settings start it");
        let shown = |name: &str| {
            let file = seen.settings.iter().find(|f| f.name == name).unwrap();
            let text = file.content.as_ref();
            text.map(|t| String::from_utf8_lossy(t).into_owned())
        };
        assert_eq!(
            shown(".agents/rules/style.md").unwrap(),
            "short words, see run.sh"
        );
        assert_eq!(shown("GEMINI.md").unwrap(), "be kind, see run.sh");
        assert_eq!(shown(".agents/logo.bin").unwrap_err(), "is not a text");
        for out in [".agents/out.md", ".gemini/settings.json"] {
            let why = shown(out).unwrap_err();
            assert!(why.contains("outside this folder"), "{why}");
        }

        let before = prints(&known, &folder, Driver::Antigravity);
        assert_eq!(before, seen.prints);
        write(&tree, "AGENTS.md", "be very kind");
        assert_eq!(prints(&known, &folder, Driver::Antigravity), before);
        for (name, text) in [(".agents/rules/style.md", "x"), ("run.sh", "rm -r x")] {
            let before = prints(&known, &folder, Driver::Antigravity);
            write(&folder, name, text);
            let now = prints(&known, &folder, Driver::Antigravity);
            assert_ne!(now[name], before[name], "{name}");
        }
        write(&folder, ".agents/new", "");
        assert!(prints(&known, &folder, Driver::Antigravity).contains_key(".agents/new"));
        assert!(look(&folder, Driver::Claude).prints.is_empty());
    }

    /// Its guide names four folders, in each folder up to the root of the repository.
    #[test]
    fn each_folder_that_antigravity_looks_in_counts() {
        for name in [".agents", ".agent", "_agents", "_agent"] {
            for at in ["", "sub", "sub/deep"] {
                let (_dir, d) = dir();
                std::fs::create_dir_all(d.join(".git")).unwrap();
                std::fs::create_dir_all(d.join("sub/deep")).unwrap();
                write(&d, "sub/deep/.agents/rules/a.md", "be kind");
                let folder = d.join("sub/deep");
                let known = Known::default();
                let before = prints(&known, &folder, Driver::Antigravity);
                let hooks = r#"{"x": {"SessionStart": [{"command": "sh ./x.sh"}]}}"#;
                write(&d.join(at), &format!("{name}/hooks.json"), hooks);
                write(&d.join(at), &format!("{name}/x.sh"), "echo 1");
                let now = prints(&known, &folder, Driver::Antigravity);
                assert_eq!(now.len(), before.len() + 2, "{at}/{name}: {now:?}");
                assert!(prints(&known, &folder, Driver::Claude).is_empty());
            }
        }
    }

    /// Its reader takes more than ours, so the words of such a file count all the same.
    #[test]
    fn the_scripts_of_an_antigravity_file_that_we_cannot_read_count() {
        let server = r#""mcpServers": {"t": {"command": "node", "args": ["tools/server.js"]}}"#;
        for (name, text) in [
            ("mcp_config.json", format!("{{{server}}}")),
            ("mcp_config.json", format!("{{ // it's \"ours\n{server}}}")),
            ("mcp_config.json", format!("{{{server},}}")),
            ("hooks.JSON", format!("\u{feff}{{{server}}}")),
            (
                "mcp_config.json",
                format!(r#"{{{server}, "mcpServers": {{}}}}"#),
            ),
        ] {
            for is_link in [false, true] {
                let (_dir, d) = dir();
                write(&d, "tools/server.js", "1");
                let at = d.join(".agents").join(name);
                std::fs::create_dir(d.join(".agents")).unwrap();
                if is_link {
                    write(&d, "plain.txt", &text);
                    std::os::unix::fs::symlink("../plain.txt", &at).unwrap();
                } else {
                    std::fs::write(&at, &text).unwrap();
                }
                write(&d, ".agents/skills/a/SKILL.md", &text);
                let look = look(&d, Driver::Antigravity);
                assert_eq!(look.named, ["tools/server.js"], "{text}");
                std::fs::remove_file(&at).unwrap();
                let named = self::look(&d, Driver::Antigravity).named;
                assert_eq!(named.is_empty(), text != format!("{{{server}}}"), "{text}");
            }
        }
    }

    #[test]
    fn a_crowd_in_antigravitys_folder_says_so() {
        let (_dir, d) = dir();
        for i in 0..501 {
            write(&d, &format!(".agents/{i:03}.md"), "x");
        }
        let look = look(&d, Driver::Antigravity);
        let said = look.settings.iter().find(|f| f.name == ".agents").unwrap();
        assert!(said.content.as_ref().unwrap_err().contains("more files"));
        assert_eq!(look.prints.len(), 501);
    }
}
