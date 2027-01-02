use super::changed::git::git;
use super::folder::Folder;
use super::projects::FOLDER_WAIT;
use super::repos;
use crate::App;
use crate::drivers::Folders;
use crate::errors::internal;
use crate::lock::named;
use clerse_protocol::{NodeId, ProjectId, RpcError, RulesGo};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::ops::Range;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const LINK: &str = "CLAUDE.local.md";
const RULES: &str = "CLAUDE.md";
const RULES_IN_FOLDER: &str = ".claude/CLAUDE.md";
const RULES_FOR_OTHERS: &str = "AGENTS.md";
const MARK: &str = "# Clerse: ";
const KEY: &str = "links";
const SCOPE: &str = "project:";

const NO_ANSWER: &str = "the folder, or git in it, did not answer in time";
const NO_REPOSITORY: &str = "git finds no repository here, so the link would show";
const TRACKED: &str = "the repo tracks a CLAUDE.local.md of its own";
const TAKEN: &str = "there is a CLAUDE.local.md already that is not Clerse's";
const SHOWS: &str = "git would show the link: a .gitignore of the repo lets CLAUDE.local.md in";
const HIDES_OTHERS: &str = "the repo has an AGENTS.md and no CLAUDE.md, and Claude reads no AGENTS.md beside a CLAUDE.local.md";

type WhyNot = Option<String>;
type Links = BTreeMap<String, WhyNot>;

pub(crate) fn is_protected_setting(key: &str) -> bool {
    key == KEY
}

pub(crate) fn of(app: &App, project: ProjectId) -> Result<Links, RpcError> {
    let links = app.store.get_setting(&format!("{SCOPE}{project}"), KEY);
    match links.map_err(internal)? {
        Some(links) => serde_json::from_value(links).map_err(internal),
        None => Ok(Links::new()),
    }
}

pub(crate) fn settle(app: &App, project: ProjectId, chat: Option<NodeId>) -> BTreeSet<String> {
    let has_another_reason = |path: &String| {
        settle_one(app, project, path).unwrap_or_else(|e| {
            eprintln!("clerse-daemon: the link in {path}: {}", e.message);
            false
        })
    };
    let paths = to_settle(app, project, chat).unwrap_or_else(|e| {
        let why = e.message;
        eprintln!("clerse-daemon: the links of project {project}: {why}");
        BTreeSet::new()
    });
    paths.into_iter().filter(has_another_reason).collect()
}

pub(crate) fn settle_and_tell(app: &Arc<App>, project: ProjectId, chat: Option<NodeId>) {
    let news = settle(app, project, chat);
    if news.is_empty() {
        return;
    }
    let app_c = app.clone();
    app.spawn(async move {
        if let Err(e) = repos::tell_reasons(&app_c, project, &news, None).await {
            let why = e.message;
            eprintln!("clerse-daemon: nobody hears why a repo has no link: {why}");
        }
    });
}

pub(crate) fn settle_all_at_start(app: &Arc<App>) {
    let app_c = app.clone();
    app.spawn(async move {
        let projects = app_c.store.list_projects().unwrap_or_else(|e| {
            eprintln!("clerse-daemon: the links in repos are not looked at: {e}");
            vec![]
        });
        for project in projects {
            let app = app_c.clone();
            let settle = move || settle_and_tell(&app, project.id, None);
            if tokio::task::spawn_blocking(settle).await.is_err() {
                eprintln!("clerse-daemon: the look at the links in repos broke off: its task died");
            }
        }
    });
}

struct Wish {
    home: PathBuf,
    repos: BTreeSet<String>,
}

fn wish(app: &App, project: ProjectId) -> Result<Option<Wish>, RpcError> {
    let Some(project) = app.store.get_project(project).map_err(internal)? else {
        return Ok(None);
    };
    let chats = match project.rules_go {
        RulesGo::Linked => app.store.repos_in(project.id).map_err(internal)?,
        RulesGo::Clerse | RulesGo::Repo | RulesGo::Unknown => vec![],
    };
    Ok(project.home.map(|home| Wish {
        home: home.into(),
        repos: chats.into_iter().flat_map(|(_, repos)| repos).collect(),
    }))
}

fn to_settle(
    app: &App,
    project: ProjectId,
    chat: Option<NodeId>,
) -> Result<BTreeSet<String>, RpcError> {
    let Some(Wish { repos, .. }) = wish(app, project)? else {
        return Ok(BTreeSet::new());
    };
    let mut paths: BTreeSet<_> = of(app, project)?.into_keys().collect();
    paths.retain(|path| !repos.contains(path));
    match chat {
        Some(chat) => {
            let (_, its) = app.store.repos(chat).map_err(internal)?;
            paths.extend(its.into_iter().filter(|path| repos.contains(path)));
        }
        None => paths.extend(repos),
    }
    Ok(paths)
}

fn settle_one(app: &App, project: ProjectId, path: &str) -> Result<bool, RpcError> {
    let _order = app.link_changes();
    let Some(Wish { home, repos }) = wish(app, project)? else {
        return Ok(false);
    };
    let is_wanted = repos.contains(path);
    let mut links = of(app, project)?;
    let keep = |links: &Links| {
        let kept = (app.store).set_setting(&format!("{SCOPE}{project}"), KEY, &json!(links));
        kept.map_err(internal)
    };
    if !links.contains_key(path) {
        if !is_wanted {
            return Ok(false);
        }
        links.insert(path.into(), None);
        keep(&links)?;
    }
    let link = OurLink {
        repo: path.into(),
        rules: home.join(RULES),
    };
    let others = rules_of_others(app, project)?;
    let left = (app.links).run(Path::new(path), FOLDER_WAIT, move |stop| match is_wanted {
        true => link.make_or_refuse(&others, &stop),
        false => link.leave(&stop),
    });
    let before = links.get(path).cloned().flatten();
    let now = match left {
        Some(Left::MaybeOurs) => None,
        Some(Left::Refused(why)) => Some(why),
        Some(Left::NothingOfOurs) => {
            links.remove(path);
            keep(&links)?;
            return Ok(before.is_some());
        }
        None => is_wanted.then(|| NO_ANSWER.to_owned()),
    };
    let is_another = before != now;
    if is_another {
        links.insert(path.into(), now);
        keep(&links)?;
    }
    Ok(is_another)
}

fn rules_of_others(app: &App, than: ProjectId) -> Result<HashMap<PathBuf, String>, RpcError> {
    let projects = app.store.list_projects().map_err(internal)?.into_iter();
    let others = projects.filter(|project| project.id != than);
    let rules = others.filter_map(|p| Some((Path::new(&p.home?).join(RULES), p.name)));
    Ok(rules.collect())
}

pub(crate) fn that_claude_reads(app: &App, folders: &Folders) -> BTreeSet<String> {
    find_what_claude_reads(app, folders).unwrap_or_else(|e| {
        let why = e.message;
        eprintln!("clerse-daemon: the links Claude is to leave out are not known: {why}");
        BTreeSet::new()
    })
}

fn find_what_claude_reads(app: &App, folders: &Folders) -> Result<BTreeSet<String>, RpcError> {
    let is_read = |repo: &Path| {
        let mut all = folders.all().map(Folder::real);
        all.any(|folder| folder.starts_with(repo) || repo.starts_with(folder))
    };
    let mut found = BTreeSet::new();
    for (scope, links) in app.store.settings_named(KEY).map_err(internal)? {
        let project = scope.strip_prefix(SCOPE).and_then(|id| id.parse().ok());
        let project = project.map(|id| app.store.get_project(id)).transpose();
        let Some(home) = (project.map_err(internal)?.flatten()).and_then(|p| p.home) else {
            continue;
        };
        let links: Links = serde_json::from_value(links).map_err(internal)?;
        for repo in links.into_keys().filter(|repo| is_read(repo.as_ref())) {
            let link = OurLink {
                repo: repo.clone().into(),
                rules: Path::new(&home).join(RULES),
            };
            let file = link.file();
            let is_ours = (app.links).run(repo.as_ref(), FOLDER_WAIT, move |_| link.is_ours());
            if is_ours == Some(true) {
                found.extend(file.to_str().map(str::to_owned));
            }
        }
    }
    Ok(found)
}

enum Left {
    MaybeOurs,
    Refused(String),
    NothingOfOurs,
}

struct OurLink {
    repo: PathBuf,
    rules: PathBuf,
}

impl OurLink {
    fn file(&self) -> PathBuf {
        self.repo.join(LINK)
    }

    fn is_ours(&self) -> bool {
        fs::read_link(self.file()).is_ok_and(|to| to == self.rules)
    }

    fn make_or_refuse(&self, others: &HashMap<PathBuf, String>, stop: &AtomicBool) -> Left {
        if !self.repo.is_dir() {
            return Left::MaybeOurs;
        }
        match self.make(others, stop) {
            Ok(()) => Left::MaybeOurs,
            Err(why) => {
                self.leave(stop);
                Left::Refused(why.to_string())
            }
        }
    }

    fn leave(&self, stop: &AtomicBool) -> Left {
        if !self.repo.is_dir() {
            return Left::MaybeOurs;
        }
        match self.take_back(stop) {
            Ok(()) => Left::NothingOfOurs,
            Err(e) => {
                let repo = self.repo.display();
                eprintln!("clerse-daemon: the link in {repo} is not taken back yet: {e}");
                Left::MaybeOurs
            }
        }
    }

    fn make(&self, others: &HashMap<PathBuf, String>, stop: &AtomicBool) -> io::Result<()> {
        let no = |why: &str| Err(io::Error::other(why));
        let has = |file: &str| self.repo.join(file).exists();
        let Some(exclude) = self.exclude()? else {
            return no(NO_REPOSITORY);
        };
        if self.is_tracked()? {
            return no(TRACKED);
        }
        let is_there = match fs::read_link(self.file()) {
            Ok(to) if to == self.rules => true,
            Ok(to) => {
                return no(&match others.get(&to) {
                    Some(name) => format!("the project \"{name}\" has linked its rules here"),
                    None => TAKEN.into(),
                });
            }
            Err(e) if e.kind() == ErrorKind::NotFound => false,
            Err(e) if e.kind() == ErrorKind::InvalidInput => return no(TAKEN),
            Err(e) => return Err(named(&self.file(), e)),
        };
        if has(RULES_FOR_OTHERS) && !has(RULES) && !has(RULES_IN_FOLDER) {
            return no(HIDES_OTHERS);
        }
        if self.place_in(&read(&exclude)?).is_none() {
            go_on(stop)?;
            self.add_line(&exclude).map_err(|e| named(&exclude, e))?;
        }
        if !self.is_ignored()? {
            return no(SHOWS);
        }
        if is_there {
            return Ok(());
        }
        go_on(stop)?;
        symlink(&self.rules, self.file()).map_err(|e| match e.kind() {
            ErrorKind::AlreadyExists => io::Error::other(TAKEN),
            _ => named(&self.file(), e),
        })
    }

    fn take_back(&self, stop: &AtomicBool) -> io::Result<()> {
        let exclude = self.exclude()?;
        let is_tracked = exclude.is_some() && self.is_tracked()?;
        go_on(stop)?;
        if !is_tracked && self.is_ours() {
            fs::remove_file(self.file()).map_err(|e| named(&self.file(), e))?;
        }
        let Some(exclude) = exclude else {
            return Ok(());
        };
        let text = read(&exclude)?;
        let mut left = text.clone();
        for link in self.those_whose_repo_is_gone(&text).iter().chain([self]) {
            if let Some(ours) = link.place_in(&left) {
                left = without(&left, ours);
            }
        }
        match left == text {
            true => Ok(()),
            false => replace(&exclude, &text, &left, stop),
        }
    }

    fn line(&self) -> Vec<u8> {
        let [repo, rules] = [&self.repo, &self.rules].map(|path| json!(path.to_string_lossy()));
        format!("{MARK}{repo} {rules}\n{LINK}").into_bytes()
    }

    fn those_whose_repo_is_gone(&self, text: &[u8]) -> Vec<OurLink> {
        let rules = format!(" {}", json!(self.rules.to_string_lossy()));
        let named = |line: &[u8]| {
            let repo = line.strip_prefix(MARK.as_bytes())?;
            let repo: String = serde_json::from_slice(repo.strip_suffix(rules.as_bytes())?).ok()?;
            Some(OurLink {
                repo: repo.into(),
                rules: self.rules.clone(),
            })
        };
        let links = text.split(|byte| *byte == b'\n').filter_map(named);
        links.filter(|link| !link.repo.is_dir()).collect()
    }

    fn add_line(&self, exclude: &Path) -> io::Result<()> {
        if let Some(info) = exclude.parent() {
            fs::create_dir_all(info)?;
        }
        let mut file = OpenOptions::new().append(true).create(true).open(exclude)?;
        file.write_all(&[b"\n", &self.line()[..], b"\n"].concat())
    }

    fn place_in(&self, text: &[u8]) -> Option<Range<usize>> {
        let line = self.line();
        let is_whole = |at: usize| {
            let end = at + line.len();
            (at == 0 || text[at - 1] == b'\n') && (end == text.len() || text[end] == b'\n')
        };
        let mut places = text.windows(line.len()).enumerate();
        let (at, _) = places.find(|(at, words)| *words == line && is_whole(*at))?;
        Some(at.saturating_sub(1)..text.len().min(at + line.len() + 1))
    }

    fn git(&self, args: &[&str]) -> io::Result<Output> {
        let output = git(&self.repo).into_std().args(args).output();
        output.map_err(|e| io::Error::new(e.kind(), format!("git cannot be started: {e}")))
    }

    fn unread(&self) -> io::Error {
        let repo = self.repo.display();
        io::Error::other(format!("git cannot read the repository of {repo}"))
    }

    fn exclude(&self) -> io::Result<Option<PathBuf>> {
        let asked = ["rev-parse", "--is-inside-work-tree", "--git-path"];
        let said = self.git(&[&asked[..], &["info/exclude"]].concat())?;
        if !said.status.success() {
            let is_repository = |folder: &Path| folder.join(".git").symlink_metadata().is_ok();
            return match self.repo.ancestors().any(is_repository) {
                true => Err(self.unread()),
                false => Ok(None),
            };
        }
        let path = said.stdout.strip_prefix(b"true\n");
        let Some(path) = path.and_then(|path| path.strip_suffix(b"\n")) else {
            return Ok(None);
        };
        let file = self.repo.join(OsStr::from_bytes(path));
        match file.canonicalize() {
            Err(_) if is_missing(&file) => Ok(Some(file)),
            Err(e) => Err(named(&file, e)),
            Ok(real) => Ok(Some(real)),
        }
    }

    fn is_tracked(&self) -> io::Result<bool> {
        let said = self.git(&["ls-files", "-z", "--", LINK])?;
        match said.status.success() {
            true => Ok(!said.stdout.is_empty()),
            false => Err(self.unread()),
        }
    }

    fn is_ignored(&self) -> io::Result<bool> {
        match self.git(&["check-ignore", "-q", "--", LINK])?.status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(self.unread()),
        }
    }
}

fn go_on(stop: &AtomicBool) -> io::Result<()> {
    match stop.load(Ordering::Relaxed) {
        true => Err(io::Error::other(NO_ANSWER)),
        false => Ok(()),
    }
}

fn is_missing(file: &Path) -> bool {
    (file.symlink_metadata()).is_err_and(|e| e.kind() == ErrorKind::NotFound)
}

fn read(exclude: &Path) -> io::Result<Vec<u8>> {
    if is_missing(exclude) {
        return Ok(vec![]);
    }
    let text = match exclude.is_file() {
        true => fs::read(exclude),
        false => Err(io::Error::other("this is no file")),
    };
    text.map_err(|e| named(exclude, e))
}

fn without(text: &[u8], ours: Range<usize>) -> Vec<u8> {
    let (before, after) = (&text[..ours.start], &text[ours.end..]);
    let is_open = !before.is_empty() && !before.ends_with(b"\n");
    let joins = is_open && !after.is_empty() && !after.starts_with(b"\n");
    let between: &[u8] = if joins { b"\n" } else { b"" };
    [before, between, after].concat()
}

fn replace(file: &Path, was: &[u8], now: &[u8], stop: &AtomicBool) -> io::Result<()> {
    let (new, mut unfinished) = beside(file)?;
    let mut finish = || {
        unfinished.set_permissions(file.metadata()?.permissions())?;
        unfinished.write_all(now)?;
        unfinished.sync_all()?;
        go_on(stop)?;
        match fs::read(file)? == was {
            true => fs::rename(&new, file),
            false => Err(io::Error::other("somebody else has just changed it")),
        }
    };
    finish().map_err(|e| {
        if let Err(left) = fs::remove_file(&new) {
            eprintln!("clerse-daemon: {} was left behind: {left}", new.display());
        }
        named(file, e)
    })
}

fn beside(file: &Path) -> io::Result<(PathBuf, File)> {
    let mut n = 1;
    loop {
        let mut name = file.as_os_str().to_owned();
        name.push(format!(".clerse-{n}"));
        match File::create_new(&name) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => n += 1,
            made => {
                return made
                    .map(|made| (name.into(), made))
                    .map_err(|e| named(file, e));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(repo: &Path) -> OurLink {
        OurLink {
            repo: repo.into(),
            rules: "/c/x/CLAUDE.md".into(),
        }
    }

    fn block(repo: &str) -> String {
        let repo = json!(repo);
        format!("\n# Clerse: {repo} \"/c/x/CLAUDE.md\"\nCLAUDE.local.md\n")
    }

    #[test]
    fn our_line_is_cut_out_and_no_two_others_are_joined() {
        let (ours, beside) = (block("/a"), block("/a/b"));
        let line = ours.trim_start();
        for (text, want) in [
            (ours.clone(), String::new()),
            (format!("x{ours}"), "x".into()),
            (format!("x\n{ours}"), "x\n".into()),
            (format!("x{ours}y"), "x\ny".into()),
            (format!("x\n{ours}y\n"), "x\ny\n".into()),
            (format!("{ours}y\n"), "y\n".into()),
            (line.to_owned(), String::new()),
            (format!("x\n{line}y"), "x\ny".into()),
            (format!("x\n{}", line.trim_end()), "x".into()),
            (format!("x{ours}{beside}"), format!("x{beside}")),
            (format!("x{beside}{ours}"), format!("x{beside}")),
        ] {
            let ours = link("/a".as_ref()).place_in(text.as_bytes());
            let left = without(text.as_bytes(), ours.expect(&text));
            assert_eq!(String::from_utf8(left).unwrap(), want, "{text:?}");
        }
        for not_ours in [
            String::new(),
            beside,
            "x\nCLAUDE.local.md\n".into(),
            format!("x{line}"),
            format!("{}.bak", line.trim_end()),
        ] {
            let found = link("/a".as_ref()).place_in(not_ours.as_bytes());
            assert_eq!(found, None, "{not_ours:?}");
        }
        let odd = link("/a\nb \"é\"".as_ref()).line();
        let odd = String::from_utf8(odd).unwrap();
        assert_eq!(format!("\n{odd}\n"), block("/a\nb \"é\""));
        assert_eq!(odd.lines().count(), 2);
    }

    #[test]
    fn a_file_that_changed_since_it_was_read_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("exclude");
        fs::write(&file, "theirs").unwrap();
        let (go, stop) = (AtomicBool::new(false), AtomicBool::new(true));
        for (was, stop) in [("before", &go), ("theirs", &stop)] {
            assert!(replace(&file, was.as_bytes(), b"ours", stop).is_err());
            assert_eq!(fs::read(&file).unwrap(), b"theirs");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
        let theirs = dir.path().join("exclude.clerse-1");
        fs::write(&theirs, "a file of that name").unwrap();
        replace(&file, b"theirs", b"ours", &go).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"ours");
        assert_eq!(fs::read(&theirs).unwrap(), b"a file of that name");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    fn runs(link: &OurLink, args: &[&str]) {
        let done = link.git(args).unwrap();
        assert!(done.status.success(), "{args:?}: {done:?}");
    }

    #[test]
    fn our_link_stays_once_the_user_has_added_it_to_the_repo() {
        let dir = tempfile::tempdir().unwrap();
        let (link, go) = (link(dir.path()), AtomicBool::new(false));
        runs(&link, &["init", "-q"]);
        link.make(&HashMap::new(), &go).unwrap();
        runs(&link, &["add", "-f", LINK]);
        let left = link.make_or_refuse(&HashMap::new(), &go);
        assert!(matches!(left, Left::Refused(why) if why == TRACKED));
        assert!(link.is_ours(), "git would show that it is gone");
        let exclude = link.exclude().unwrap().unwrap();
        assert_eq!(link.place_in(&read(&exclude).unwrap()), None);
    }

    #[test]
    fn only_a_folder_of_files_that_git_can_read_gets_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let go = AtomicBool::new(false);
        let made = |link: &OurLink| match link.make_or_refuse(&HashMap::new(), &go) {
            Left::Refused(why) => why,
            Left::MaybeOurs | Left::NothingOfOurs => String::new(),
        };
        let [bare, broken, odd] = ["bare", "broken", "odd"].map(|name| {
            let repo = dir.path().join(name);
            fs::create_dir(&repo).unwrap();
            link(&repo)
        });
        runs(&bare, &["init", "-q", "--bare"]);
        assert_eq!(made(&bare), NO_REPOSITORY);
        assert!(matches!(bare.leave(&go), Left::NothingOfOurs));

        runs(&odd, &["init", "-q"]);
        let exclude = odd.exclude().unwrap().unwrap();
        fs::remove_file(&exclude).unwrap();
        fs::create_dir(&exclude).unwrap();
        assert!(made(&odd).contains("this is no file"));

        fs::write(broken.repo.join(".git"), "no pointer").unwrap();
        symlink(&broken.rules, broken.file()).unwrap();
        assert!(made(&broken).contains("git cannot read"));
        assert!(matches!(broken.leave(&go), Left::MaybeOurs), "a later try");
        assert!(broken.is_ours());
        fs::remove_file(broken.repo.join(".git")).unwrap();
        assert!(matches!(broken.leave(&go), Left::NothingOfOurs));
        for link in [bare, broken, odd] {
            assert!(is_missing(&link.file()));
        }
    }

    #[test]
    fn a_look_that_was_given_up_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let link = link(dir.path());
        runs(&link, &["init", "-q"]);
        let exclude = link.exclude().unwrap().unwrap();
        let before = read(&exclude).unwrap();
        let (go, stop) = (AtomicBool::new(false), AtomicBool::new(true));
        assert!(link.make(&HashMap::new(), &stop).is_err());
        assert_eq!(read(&exclude).unwrap(), before);
        link.add_line(&exclude).unwrap();
        assert!(link.make(&HashMap::new(), &stop).is_err());
        assert!(is_missing(&link.file()));
        link.make(&HashMap::new(), &go).unwrap();
        let with = read(&exclude).unwrap();
        assert!(link.take_back(&stop).is_err());
        assert!(link.is_ours());
        assert_eq!(read(&exclude).unwrap(), with);
        link.take_back(&go).unwrap();
        assert!(is_missing(&link.file()));
        assert_eq!(read(&exclude).unwrap(), before);
    }
}
