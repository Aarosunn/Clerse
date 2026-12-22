//! The files that can make Claude run something in a folder without a card: its settings files where
//! the CLI looks for them, and the files those name (a hook's script). Each has a print, so that an
//! answer counts for the content it was given for.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{File, Metadata, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use sha2::{Digest, Sha256};

pub(super) const SETTINGS: &str = ".claude/settings.json";
pub(super) const LOCAL: &str = ".claude/settings.local.json";
pub(super) const SERVERS: &str = ".mcp.json";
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

/// One settings file that is there.
pub(super) struct Found {
    pub name: String,
    pub servers: bool,
    /// Err: why it cannot be shown.
    pub content: Result<Vec<u8>, String>,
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
/// By path, and whether it was read as a settings file: only then are its words known.
#[derive(Default)]
pub(crate) struct Known(Mutex<HashMap<(PathBuf, bool), OneRead>>);

#[derive(Clone)]
struct OneRead {
    stamp: Stamp,
    print: String,
    /// What a settings file says, for [`named`]. Empty for any other file.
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

/// The prints of all that counts in `folder` now. Reads only what changed since the last look.
pub(super) fn prints(known: &Known, folder: &Path) -> Prints {
    look_with(folder, |path, settings| known.read(path, settings)).prints
}

/// Of those, the settings files alone.
pub(super) fn settings_prints(known: &Known, folder: &Path) -> Prints {
    let mut look = look_with(folder, |path, settings| known.read(path, settings));
    let settings: HashSet<_> = look.settings.into_iter().map(|f| f.name).collect();
    look.prints.retain(|name, _| settings.contains(name));
    look.prints
}

/// The same with what the settings files hold, read now.
pub(super) fn look(folder: &Path) -> Look {
    look_with(folder, read)
}

/// A file as it was read: what is known of it, and its content if that is to be shown.
type Got = (OneRead, Option<Result<Vec<u8>, String>>);

fn look_with(folder: &Path, read: impl Fn(&Path, bool) -> Option<Got>) -> Look {
    // As the CLI sees it: a process knows the real path of the folder it is in.
    let folder = &folder.canonicalize().unwrap_or_else(|_| folder.to_owned());
    let mut look = Look::default();
    let mut scripts = HashSet::new();
    for (path, base) in settings_files(folder) {
        let Some((got, content)) = read(&path, true) else {
            continue;
        };
        let name = name(folder, &path);
        look.prints.insert(name.clone(), got.print);
        look.settings.push(Found {
            servers: path.ends_with(SERVERS),
            content: content.unwrap_or(Ok(vec![])),
            name,
        });
        let from = [folder.as_path(), base.as_path()];
        scripts.extend(got.words.iter().flat_map(|w| named(w, &from)));
    }
    for path in scripts {
        let name = name(folder, &path);
        if look.prints.contains_key(&name) {
            continue; // a settings file itself
        }
        if let Some((got, _)) = read(&path, false) {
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

/// Where the CLI looks for settings when it runs in `folder`, each with the folder it is for:
/// - `.claude/settings.json`: in the folder only (documented; seen with 2.1.355);
/// - `.claude/settings.local.json`: also at the root of the repository, and of the main checkout of a
///   worktree (documented, since 2.1.211), unless that root is the home folder;
/// - `.mcp.json`: in every folder above too. Seen for a repository's root; nothing says where it
///   stops, so all of them count.
fn settings_files(folder: &Path) -> Vec<(PathBuf, PathBuf)> {
    let at = |base: &Path, file: &str| (base.join(file), base.to_owned());
    let mut files = vec![at(folder, SETTINGS), at(folder, LOCAL), at(folder, SERVERS)];
    let home = home();
    for root in roots(folder) {
        if root != folder && Some(&root) != home.as_ref() {
            files.push(at(&root, LOCAL));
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
    fn read(&self, path: &Path, settings: bool) -> Option<Got> {
        let key = (path.to_owned(), settings);
        let now = SystemTime::now();
        let stamp = std::fs::metadata(path).ok().map(|m| Stamp::of(&m));
        let all = || self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(stamp) = &stamp
            && let Some(known) = all().get(&key)
            && known.stamp == *stamp
        {
            return Some((known.clone(), None));
        }
        let (got, content) = read(path, settings)?;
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
fn read(path: &Path, settings: bool) -> Option<Got> {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    let failed = |why: String, stamp| {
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
    let shown = settings && stamp.size <= MAX_SHOWN;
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
    let print = if size > MAX_HASHED {
        let Stamp {
            place,
            modified,
            changed,
            ..
        } = &stamp;
        format!("{} bytes {place:?} {modified:?} {changed:?}", stamp.size)
    } else {
        hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
    };
    // Of a file that grew meanwhile neither the content nor the stamp would be that of the print.
    let whole = shown && size <= MAX_SHOWN;
    let words = match whole {
        true => match serde_json::from_slice(&content) {
            Ok(all) => strings(&all),
            Err(_) => pieces(&String::from_utf8_lossy(&content)),
        },
        false => vec![],
    };
    let content = match settings {
        false => None,
        true if whole => Some(Ok(content)),
        true => Some(Err(format!("is larger than {} KB", MAX_SHOWN / 1024))),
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
/// Left out: [`DATA`], and what the command writes (`>> hooks/last`).
/// Not found: what a script calls itself, a program found by PATH, a path put together when it runs.
fn named(text: &str, from: &[&Path]) -> Vec<PathBuf> {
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
                files.extend(from.iter().filter_map(|base| script(&base.join(&path))));
            }
        }
    }
    files
}

/// The real path of `path` if it is a file that can be run and that somebody but root can change.
fn script(path: &Path) -> Option<PathBuf> {
    let meta = std::fs::metadata(path).ok().filter(Metadata::is_file)?;
    let ending = path.extension().and_then(|e| e.to_str());
    let is_data = ending.is_some_and(|e| DATA.contains(&e.to_ascii_lowercase().as_str()));
    if is_data && meta.mode() & 0o111 == 0 {
        return None;
    }
    // SAFETY: no arguments, cannot fail.
    let root = unsafe { libc::geteuid() } == 0;
    let of_the_system = meta.uid() == 0 && meta.mode() & 0o022 == 0;
    (root || !of_the_system).then(|| path.canonicalize().ok())?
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
            let found = named(text, &[&folder, &d]);
            assert!(found.contains(want), "{text}: {found:?}");
        }
        assert_eq!(
            named("npx prettier --write . /", &[&folder]),
            [""; 0].map(PathBuf::from)
        );
        assert_eq!(
            named("/bin/sh -c true", &[&folder]),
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
        let got: HashSet<_> = named(hook, &[&d]).into_iter().collect();
        assert_eq!(got, HashSet::from([d.join("x.sh")]));
        assert!(named("./test.db", &[&d]).is_empty());
        let runs = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(d.join("test.db"), runs).unwrap();
        assert_eq!(named("./test.db", &[&d])[0], d.join("test.db"));
        assert!(
            named("date > last; sh last", &[&d]).contains(&d.join("last")),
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
        let first = prints(&known, &d);
        assert_eq!(names(&d, &first), [SETTINGS, "tools/h.sh"]);
        assert_eq!(look(&d).prints, first, "shown is what counts");
        write(&d, "README.md", "more words");
        assert_eq!(prints(&known, &d), first);

        write(&d, "tools/h.sh", "echo two");
        let second = prints(&known, &d);
        assert_ne!(second["tools/h.sh"], first["tools/h.sh"]);
        assert_eq!(second[SETTINGS], first[SETTINGS]);
        write(&d, SERVERS, "{}");
        write(&d, LOCAL, "{}");
        let third = prints(&known, &d);
        assert_eq!(names(&d, &third), [SETTINGS, LOCAL, SERVERS, "tools/h.sh"]);
        std::fs::remove_file(d.join("tools/h.sh")).unwrap();
        assert_eq!(names(&d, &prints(&known, &d)), [SETTINGS, LOCAL, SERVERS]);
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
        let (mut got, _) = read(&d.join(SETTINGS), true).unwrap();
        let first = got.print.clone();
        got.print = "from memory".into();
        let key = (d.join(SETTINGS), true);
        known.0.lock().unwrap().insert(key.clone(), got);
        assert_eq!(
            prints(&known, &d)[SETTINGS],
            "from memory",
            "not read again"
        );
        // Longer than the file system's clock ticks.
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(d.join(SETTINGS), r#"{"a": 2}"#).unwrap();
        set_old();
        let now = prints(&known, &d)[SETTINGS].clone();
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
        assert_eq!(names(&d, &look(&folder).prints), want);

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
        assert_eq!(names(&d, &look(&tree.join("src")).prints), want);
    }

    #[test]
    fn what_cannot_be_read_counts_and_blocks_nothing() {
        let (_dir, d) = dir();
        write(&d, SETTINGS, &" ".repeat(MAX_SHOWN as usize + 1));
        std::fs::create_dir(d.join(SERVERS)).unwrap();
        let pipe = std::ffi::CString::new(d.join(LOCAL).to_str().unwrap()).unwrap();
        // SAFETY: a C string that lives through the call.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        let look = look(&d);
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
            super::look(&d).prints[SETTINGS],
            first,
            "its change is seen"
        );
    }
}
