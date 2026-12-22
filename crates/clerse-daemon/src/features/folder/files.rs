//! The files that can make Claude or Antigravity run something in a folder without a card: its settings files where
//! the CLI looks for them, the skills, commands, agents and workflows that bring such things ([`pages`]), and the
//! files those name (a hook's script). Each has a print, so that an answer counts for the content it was
//! given for.

#[path = "pages.rs"]
mod pages;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs::{File, Metadata, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clerse_protocol::Driver;
use serde_json::Value;
use sha2::{Digest, Sha256};

pub(super) const SETTINGS: &str = ".claude/settings.json";
pub(super) const LOCAL: &str = ".claude/settings.local.json";
pub(super) const SERVERS: &str = ".mcp.json";
pub(super) const TASKS: &str = ".claude/scheduled_tasks.json";
/// More than any real settings file; a larger one is named as a problem, not read.
pub(super) const MAX_SHOWN: u64 = 256 * 1024;
/// A larger file (a program that a hook names) is known by its size, place and times instead.
const MAX_HASHED: u64 = 16 * 1024 * 1024;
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
    /// Antigravity's: what it does with one is not known, so each is shown as it stands.
    Own,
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
    path: PathBuf,
    kind: Kind,
    /// What its paths may start from.
    from: Vec<PathBuf>,
}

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
#[derive(Default)]
pub(crate) struct Known(Mutex<HashMap<(PathBuf, Kind), OneRead>>);

#[derive(Clone)]
struct OneRead {
    stamp: Stamp,
    /// Empty: a page that runs and allows nothing.
    print: String,
    /// What it says, for [`named`]. Empty for a script.
    words: Vec<String>,
}

/// Changes whenever the file does: nobody but root can set `changed` back.
#[derive(Clone, PartialEq)]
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
    look_with(folder, driver, |path, kind| known.read(path, kind))
}

/// Of those, the files alone that the CLI reads by itself and does not write: not what they name.
pub(super) fn settings_prints(known: &Known, folder: &Path, driver: Driver) -> Prints {
    let mut look = now(known, folder, driver);
    let settings = look.settings.into_iter().filter(|f| f.kind != Kind::Tasks);
    let settings: HashSet<_> = settings.map(|f| f.name).collect();
    look.prints.retain(|name, _| settings.contains(name));
    look.prints
}

/// The same with what these files hold, read now.
pub(super) fn look(folder: &Path, driver: Driver) -> Look {
    look_with(folder, driver, read)
}

/// A file as it was read: what is known of it, and its content if that is to be shown.
type Got = (OneRead, Option<Result<Vec<u8>, String>>);

fn look_with(folder: &Path, driver: Driver, read: impl Fn(&Path, Kind) -> Option<Got>) -> Look {
    // As the CLI sees it: a process knows the real path of the folder it is in.
    let folder = &folder.canonicalize().unwrap_or_else(|_| folder.to_owned());
    let mut look = Look::default();
    let (files, shelf) = match driver {
        Driver::Antigravity => (vec![], pages::own_shelf(folder)),
        _ => (settings_files(folder), pages::shelf(folder)),
    };
    let mut scripts: HashSet<_> = shelf.brought.into_iter().collect();
    let of_plugins = shelf.places.iter().filter(|p| p.kind != Kind::Page);
    let mut of_plugins: HashSet<_> = of_plugins
        .filter_map(|p| p.path.canonicalize().ok())
        .collect();
    let mut places = VecDeque::from(files);
    places.extend(shelf.places);
    while let Some(Place { path, kind, from }) = places.pop_front() {
        let Some((got, content)) = read(&path, kind).filter(|(got, _)| !got.print.is_empty())
        else {
            continue;
        };
        let name = name(folder, &path);
        look.prints.insert(name.clone(), got.print);
        look.settings.push(Found {
            kind,
            content: content.unwrap_or(Ok(vec![])),
            name,
        });
        // A plugin's settings can lie in any file they name, one that only holds data too.
        let data = kind == Kind::Plugin;
        let named: HashSet<_> = (got.words.iter())
            .flat_map(|w| named(w, &from, data))
            .collect();
        if path.ends_with(pages::MANIFEST) {
            // The CLI reads hooks and servers from these.
            let json = named
                .iter()
                .filter(|p| p.extension() == Some("json".as_ref()));
            places.extend(
                json.filter(|p| of_plugins.insert(p.to_path_buf()))
                    .map(|p| {
                        let (path, kind, from) = (p.clone(), Kind::Plugin, from.clone());
                        Place { path, kind, from }
                    }),
            );
        }
        scripts.extend(named);
    }
    for (path, why) in shelf.unseen {
        let name = name(folder, &path);
        look.prints.insert(name.clone(), why.clone());
        look.settings.push(Found {
            kind: Kind::Page,
            content: Err(why),
            name,
        });
    }
    for path in scripts {
        let name = name(folder, &path);
        if look.prints.contains_key(&name) {
            continue; // a settings file itself
        }
        if let Some((got, _)) = read(&path, Kind::Script) {
            look.prints.insert(name.clone(), got.print);
            look.named.push(name);
        }
    }
    look.named.sort();
    look
}

fn name(folder: &Path, path: &Path) -> String {
    let inside = path.strip_prefix(folder).unwrap_or(path);
    inside.to_string_lossy().into_owned()
}

/// Where the CLI looks for settings when it runs in `folder`:
/// - `.claude/settings.json`: in the folder only (documented; seen with 2.1.355);
/// - `.claude/settings.local.json`: also at the root of the repository, and of the main checkout of a
///   worktree (documented, since 2.1.211), unless that root is the home folder;
/// - `.claude/scheduled_tasks.json`: not documented, so in the same places;
/// - `.mcp.json`: in every folder above too. Seen for a repository's root; nothing says where it
///   stops, so all of them count.
fn settings_files(folder: &Path) -> Vec<Place> {
    let at = |base: &Path, file: &str| Place {
        path: base.join(file),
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
    for root in roots(folder) {
        if root != folder && Some(&root) != home.as_ref() {
            files.extend([LOCAL, TASKS].map(|file| at(&root, file)));
        }
    }
    files.extend(folder.ancestors().skip(1).map(|up| at(up, SERVERS)));
    files
}

fn home() -> Option<PathBuf> {
    Some(directories::BaseDirs::new()?.home_dir().to_owned())
}

/// The root of the repository `folder` is in, and that of the main checkout if it is a worktree. Read
/// from the files: `git` itself would run what a repository's config says.
fn roots(folder: &Path) -> Vec<PathBuf> {
    let Some(root) = folder.ancestors().find(|up| up.join(".git").exists()) else {
        return vec![];
    };
    let main = || {
        let git = root.join(".git");
        if git.is_dir() {
            return None;
        }
        let own = line(&git)?;
        let own = root.join(own.strip_prefix("gitdir:")?.trim());
        let common = own.join(line(&own.join("commondir"))?.trim());
        Some(common.canonicalize().ok()?.parent()?.to_owned())
    };
    let mut roots = vec![root.to_owned()];
    roots.extend(main().filter(|m| m != root));
    roots
}

/// The first line of a small file of git's.
fn line(path: &Path) -> Option<String> {
    let mut text = String::new();
    let file = open(path).ok()?;
    file.metadata().ok().filter(Metadata::is_file)?;
    file.take(8192).read_to_string(&mut text).ok()?;
    Some(text.lines().next()?.to_owned())
}

/// Opening a pipe must not wait for its other end.
fn open(path: &Path) -> std::io::Result<File> {
    let mut how = OpenOptions::new();
    how.read(true).custom_flags(libc::O_NONBLOCK).open(path)
}

impl Known {
    /// [`read`], or what is known of the file when it has not changed since.
    fn read(&self, path: &Path, kind: Kind) -> Option<Got> {
        let key = (path.to_owned(), kind);
        let now = SystemTime::now();
        let stamp = std::fs::metadata(path).ok().map(|m| Stamp::of(&m));
        let all = || self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(stamp) = &stamp
            && let Some(known) = all().get(&key)
            && known.stamp == *stamp
        {
            return Some((known.clone(), None));
        }
        let (got, content) = read(path, kind)?;
        if got.stamp.is_settled(now) {
            all().insert(key, got.clone());
        } else {
            all().remove(&key);
        }
        Some((got, content))
    }
}

/// Reads one file. `None`: there is none, for sure. One that is there and cannot be read counts, and
/// its print says why.
/// A page that cannot be read is none: the CLI is the same user.
fn read(path: &Path, kind: Kind) -> Option<Got> {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    let failed = |why: String, stamp| {
        if kind == Kind::Page {
            return None;
        }
        let print = format!("not read: {why}");
        let words = vec![];
        Some((
            OneRead {
                stamp,
                print,
                words,
            },
            Some(Err(why)),
        ))
    };
    let nothing = Stamp {
        place: (0, 0),
        size: 0,
        modified: (0, 0),
        changed: (i64::MAX, 0), // never settled: tried again each time
    };
    let could_not = |e: std::io::Error| format!("could not be read ({e})");
    let file = match open(path) {
        Ok(file) => file,
        Err(e) if matches!(e.kind(), NotFound | NotADirectory) => return None,
        Err(e) => return failed(could_not(e), nothing),
    };
    let meta = match file.metadata() {
        Ok(meta) => meta,
        Err(e) => return failed(could_not(e), nothing),
    };
    let stamp = Stamp::of(&meta);
    if !meta.is_file() {
        return failed("is not a file".into(), stamp);
    }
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
            Ok(all) => strings(&all),
            // A skill or a rule is free text: the files it speaks of are not run by it.
            Err(_) if kind == Kind::Own => vec![],
            Err(_) => pieces(&String::from_utf8_lossy(&content)),
        };
    }
    if kind == Kind::Words {
        (print, words) = ("words".into(), vec![]);
    }
    let content = match kind {
        Kind::Script => None,
        Kind::Own if whole && content.contains(&0) => Some(Err("is not a text".into())),
        _ if whole => Some(Ok(content)),
        _ => Some(Err(format!("is larger than {} KB", MAX_SHOWN / 1024))),
    };
    Some((
        OneRead {
            stamp,
            print,
            words,
        },
        content,
    ))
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

/// The files that `text`, a command line or a part of one, names: by a path that is there, seen
/// `from` one of these folders. Too many rather than too few: an argument counts like the command.
/// Left out: [`DATA`] unless `data`, and what the command writes (`>> hooks/last`).
/// Not found: what a script calls itself, a program found by PATH, a path put together when it runs.
fn named(text: &str, from: &[PathBuf], data: bool) -> Vec<PathBuf> {
    let mut words = vec![text.to_owned()];
    split(text, MAX_NESTED, &mut words);
    let home = home();
    let mut files = vec![];
    for word in &words {
        for path in paths(word) {
            let path = match (path.strip_prefix("~/"), &home) {
                (Some(rest), Some(home)) => home.join(rest),
                _ => PathBuf::from(path),
            };
            if path.components().any(|c| matches!(c, Component::Normal(_))) {
                files.extend(
                    from.iter()
                        .filter_map(|base| script(&base.join(&path), data)),
                );
            }
        }
    }
    files
}

/// The real path of `path` if it is a file that can be run (with `data`: any) and that somebody but root
/// can change.
fn script(path: &Path, data: bool) -> Option<PathBuf> {
    let meta = std::fs::metadata(path).ok().filter(Metadata::is_file)?;
    let ending = path.extension().and_then(|e| e.to_str());
    let is_data = ending.is_some_and(|e| DATA.contains(&e.to_ascii_lowercase().as_str()));
    if is_data && !data && meta.mode() & 0o111 == 0 {
        return None;
    }
    // SAFETY: no arguments, cannot fail.
    let root = unsafe { libc::geteuid() } == 0;
    let of_the_system = meta.uid() == 0 && meta.mode() & 0o022 == 0;
    (root || !of_the_system).then(|| path.canonicalize().ok())?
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

    fn prints(known: &Known, folder: &Path, driver: Driver) -> Prints {
        now(known, folder, driver).prints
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
        let (mut got, _) = read(&d.join(SETTINGS), Kind::Settings).unwrap();
        let first = got.print.clone();
        got.print = "from memory".into();
        let key = (d.join(SETTINGS), Kind::Settings);
        known.0.lock().unwrap().insert(key.clone(), got);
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
        let kept = known.0.lock().unwrap().contains_key(&key);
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
            super::look(&d, Driver::Claude).prints[want[2]],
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
            super::look(&d, Driver::Claude).prints[SETTINGS],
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

    #[test]
    fn a_crowd_in_antigravitys_folder_says_so() {
        let (_dir, d) = dir();
        for i in 0..501 {
            write(&d, &format!(".agents/{i:03}.md"), "x");
        }
        let look = look(&d, Driver::Antigravity);
        assert!(look.prints[".agents"].contains("more files"));
        assert_eq!(look.prints.len(), 501);
    }
}
