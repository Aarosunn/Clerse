use super::changed::{self, git};
use super::projects::FOLDER_WAIT;
use crate::App;
use crate::data::store::{DbResult, now_ms};
use crate::drivers::acp::COMMAND_FOLDER;
use crate::drivers::process::AbortOnDrop;
use crate::errors::{internal, not_found};
use clerse_protocol::{
    CopyChat, CopyDoing, CopyFile, CopyFiles, Event, FolderCopy, NodeId, NodeStatus,
    PermissionOutcome, Project, ProjectCopies, ProjectId, RpcError, ToolCall, ToolStop,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsStr;
use std::fmt::Display;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::process::Output;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::{JoinError, JoinHandle, spawn_blocking};
use tokio::time::{Instant, timeout_at};

mod merge;
pub(crate) use merge::{diff, merge};

const GIT_LIMIT: Duration = Duration::from_secs(3);
const COPIES_AT_ONCE: usize = 4;
const MOST_FILES: usize = 200;

type Dirs = BTreeSet<PathBuf>;

#[derive(Debug)]
enum NotKnown {
    Died(JoinError),
    Failed(RpcError),
}

impl NotKnown {
    fn for_log(&self) -> &str {
        match self {
            Self::Died(_) => "the task that looks who worked there died",
            Self::Failed(e) => &e.message,
        }
    }
}

impl From<JoinError> for NotKnown {
    fn from(e: JoinError) -> Self {
        Self::Died(e)
    }
}

impl From<RpcError> for NotKnown {
    fn from(e: RpcError) -> Self {
        Self::Failed(e)
    }
}

impl From<NotKnown> for RpcError {
    fn from(e: NotKnown) -> Self {
        match e {
            NotKnown::Died(e) => internal(e),
            NotKnown::Failed(e) => e,
        }
    }
}

pub(crate) async fn list(app: &Arc<App>, project: ProjectId) -> Result<ProjectCopies, RpcError> {
    Ok(read(app, project, &mut *app.copies_read.lock().await).await?)
}

pub(crate) async fn after_reply(app: &Arc<App>, own: ProjectId, folder: &Path, worked_in: Dirs) {
    if worked_in.is_empty() {
        return;
    }
    let projects = match concerned(app, own, folder, worked_in).await {
        Ok(projects) => projects,
        Err(e) => {
            eprintln!("clerse-daemon: nobody is told of the copies: {}", e.message);
            return;
        }
    };
    tell(app, projects).await;
}

async fn tell(app: &Arc<App>, projects: Vec<ProjectId>) {
    for project in projects {
        let mut last = app.copies_read.lock().await;
        let copies = read(app, project, &mut last).await;
        tell_one(app, project, copies);
    }
}

fn tell_one(app: &App, project: ProjectId, copies: Result<ProjectCopies, NotKnown>) {
    match copies {
        Ok(copies) => app.emit_to_all(Event::CopiesUpdated(copies)),
        Err(e) => {
            let why = e.for_log();
            eprintln!("clerse-daemon: the copies of project {project} are not told: {why}");
        }
    }
}

async fn concerned(
    app: &Arc<App>,
    own: ProjectId,
    folder: &Path,
    worked_in: Dirs,
) -> Result<Vec<ProjectId>, RpcError> {
    let look = look_at(app, folder, move |_| {
        let (mut copied, mut is_one_gone) = (Dirs::new(), false);
        for dir in worked_in.iter().map(|dir| real(dir)) {
            let mut repos = dir.ancestors().filter_map(Repo::at);
            match repos.find(|repo| repo.is_copy) {
                Some(copy) => _ = copied.insert(copy.common),
                None => is_one_gone |= !dir.exists(),
            }
        }
        (copied, is_one_gone)
    });
    let silent = || internal(format!("{} does not answer", folder.display()));
    let (copied, is_one_gone) = answered(look).await.ok_or_else(silent)?;
    if copied.is_empty() && !is_one_gone {
        return Ok(vec![]);
    }
    projects_on(app, |project, common| {
        copied.contains(common) || is_one_gone && project == own
    })
    .await
}

async fn projects_on(
    app: &App,
    is_concerned: impl Fn(ProjectId, &PathBuf) -> bool,
) -> Result<Vec<ProjectId>, RpcError> {
    let mut concerned = vec![];
    for project in app.store.list_projects().map_err(internal)? {
        let repos = repos_of(app, &project).await?;
        if repos.keys().any(|common| is_concerned(project.id, common)) {
            concerned.push(project.id);
        }
    }
    Ok(concerned)
}

pub(crate) fn worked_in<'a>(tools: impl Iterator<Item = &'a ToolCall>, folder: &Path) -> Dirs {
    let mut dirs = Dirs::new();
    for tool in tools {
        for file in changed::edited(std::iter::once(tool), folder) {
            dirs.extend(file.parent().map(Path::to_path_buf));
        }
        if let Some(command) = tool.input["command"].as_str().filter(|_| ran(tool)) {
            let mut names = COMMAND_FOLDER.iter();
            let cwd = names.find_map(|name| tool.input[*name].as_str());
            let from = cwd.map_or_else(|| folder.to_owned(), |cwd| folder.join(cwd));
            dirs.extend(runs_in(command, from));
        }
    }
    dirs
}

fn ran(tool: &ToolCall) -> bool {
    let outcome = tool.permission.as_ref().map(|p| p.outcome);
    let not_refused = matches!(
        outcome,
        None | Some(PermissionOutcome::Allowed | PermissionOutcome::Unknown)
    );
    not_refused && tool.stop(true) != Some(ToolStop::BeforeRun)
}

fn runs_in(command: &str, from: PathBuf) -> Dirs {
    const BEFORE_A_COMMAND: [&str; 7] = ["!", "{", "do", "else", "if", "then", "time"];
    const TAKE_A_FOLDER: [&str; 5] = ["cargo", "git", "make", "ninja", "tar"];
    let (mut at, mut dirs) = (Some(from), Dirs::new());
    for words in simple_commands(command) {
        let mut words = words.iter().map(String::as_str).skip_while(|word| {
            BEFORE_A_COMMAND.contains(word) || word.contains('=') && !word.starts_with('-')
        });
        let Some(program) = words.next() else {
            continue;
        };
        let mut dir = at.clone();
        if program == "cd" {
            let to = words.find(|word| *word == "-" || !word.starts_with('-'));
            at = gone_to(at, to.unwrap_or("~"));
            dir.clone_from(&at);
        } else if TAKE_A_FOLDER.contains(&program) {
            let is_git = program == "git";
            let mut subcommand = None;
            while let Some(word) = words.next() {
                match word {
                    "-C" => dir = words.next().and_then(|to| gone_to(dir, to)),
                    "-c" if is_git => _ = words.next(),
                    _ if is_git && !word.starts_with('-') => {
                        subcommand = Some((word, words.next()));
                        break;
                    }
                    _ => {}
                }
            }
            if subcommand == Some(("worktree", Some("add"))) {
                continue;
            }
        }
        dirs.extend(dir);
    }
    dirs
}

fn simple_commands(line: &str) -> Vec<Vec<String>> {
    let (mut quote, mut is_escaped) = (None, false);
    let ends_one = |c: char| {
        if std::mem::take(&mut is_escaped) {
            return false;
        }
        match (quote, c) {
            (None | Some('"'), '\\') => is_escaped = true,
            (None, '\'' | '"') => quote = Some(c),
            (Some(open), _) if open == c => quote = None,
            (None, ';' | '&' | '|' | '(' | ')' | '\n') => return true,
            _ => {}
        }
        false
    };
    let commands = line.split(ends_one);
    commands
        .map(|one| shlex::Shlex::new(one).collect())
        .collect()
}

fn gone_to(at: Option<PathBuf>, to: &str) -> Option<PathBuf> {
    if to == "-" || to.contains(['$', '`', '*', '?']) {
        return None;
    }
    if let Some(in_home) = to.strip_prefix('~') {
        let home = directories::BaseDirs::new()?.home_dir().to_owned();
        let in_home = match in_home.strip_prefix('/') {
            Some(in_home) => in_home,
            None if in_home.is_empty() => "",
            None => return None,
        };
        return Some(home.join(in_home));
    }
    match Path::new(to) {
        to if to.is_absolute() => Some(to.to_owned()),
        to => Some(at?.join(to)),
    }
}

fn look_at<T: Send + 'static>(
    app: &App,
    folder: &Path,
    look: impl FnOnce(&Path) -> T + Send + 'static,
) -> JoinHandle<Option<T>> {
    let (looking, folder) = (app.looking.clone(), folder.to_owned());
    let at = folder.clone();
    spawn_blocking(move || looking.run(&folder, FOLDER_WAIT, move |_| look(&at)))
}

async fn answered<T>(look: JoinHandle<Option<T>>) -> Option<T> {
    look.await.ok().flatten()
}

fn real(path: &Path) -> PathBuf {
    let mut above = path.ancestors();
    let Some((there, mut real)) = above.find_map(|at| Some((at, at.canonicalize().ok()?))) else {
        return path.to_owned();
    };
    for part in path
        .strip_prefix(there)
        .into_iter()
        .flat_map(Path::components)
    {
        match part {
            Component::ParentDir => _ = real.pop(),
            part => real.push(part),
        }
    }
    real
}

struct Repo {
    root: PathBuf,
    git_dir: PathBuf,
    common: PathBuf,
    is_copy: bool,
}

impl Repo {
    fn at(root: &Path) -> Option<Repo> {
        let dot_git = root.join(".git");
        let git_dir = match dot_git.is_dir() {
            true => dot_git,
            false => {
                let leads_to = std::fs::read_to_string(dot_git).ok()?;
                root.join(leads_to.strip_prefix("gitdir:")?.trim())
            }
        };
        let only_a_worktree_has_it = std::fs::read_to_string(git_dir.join("commondir")).ok();
        let is_copy = only_a_worktree_has_it.is_some();
        let common = only_a_worktree_has_it.map(|leads_to| git_dir.join(leads_to.trim()));
        let common = common.unwrap_or_else(|| git_dir.clone());
        Some(Repo {
            root: root.to_owned(),
            common: common.canonicalize().ok()?,
            git_dir,
            is_copy,
        })
    }

    fn doing(&self) -> Option<CopyDoing> {
        let has = |name: &str| self.git_dir.join(name).exists();
        if has("rebase-merge") || has("rebase-apply") && !has("rebase-apply/applying") {
            return Some(CopyDoing::Rebase);
        }
        has("MERGE_HEAD").then_some(CopyDoing::Merge)
    }
}

async fn repos_of(app: &App, project: &Project) -> Result<BTreeMap<PathBuf, PathBuf>, RpcError> {
    let of_chats = app.store.repos_in(project.id).map_err(internal)?;
    let of_chats = of_chats.into_iter().flat_map(|(_, repos)| repos);
    let folders: BTreeSet<String> = of_chats.chain([project.path.clone()]).collect();
    let looks: Vec<_> = (folders.iter())
        .map(|folder| look_at(app, folder.as_ref(), |at| at.ancestors().find_map(Repo::at)))
        .collect();
    let mut repos = BTreeMap::new();
    for look in looks {
        if let Some(repo) = answered(look).await.flatten() {
            repos.entry(repo.common).or_insert(repo.root);
        }
    }
    Ok(repos)
}

#[derive(Debug, Default, Clone, PartialEq)]
struct Tree {
    path: PathBuf,
    head: Option<String>,
    branch: Option<String>,
    is_bare: bool,
    is_locked: bool,
}

fn trees(listed: &[u8]) -> Vec<Tree> {
    let mut trees: Vec<Tree> = vec![];
    for line in listed.split(|b| *b == b'\n') {
        if let Some(path) = line.strip_prefix(b"worktree ") {
            trees.push(Tree {
                path: OsStr::from_bytes(path).into(),
                ..Default::default()
            });
            continue;
        }
        let Some(tree) = trees.last_mut() else {
            continue;
        };
        let line = String::from_utf8_lossy(line);
        match line.split_once(' ').unwrap_or((&line, "")) {
            ("HEAD", at) if at.contains(|c| c != '0') => tree.head = Some(at.to_owned()),
            ("branch", name) => {
                let short = name.strip_prefix("refs/heads/").unwrap_or(name);
                tree.branch = Some(short.to_owned());
            }
            ("bare", _) => tree.is_bare = true,
            ("locked", _) => tree.is_locked = true,
            _ => {}
        }
    }
    trees
}

struct Git {
    root: PathBuf,
    until: Instant,
}

impl Git {
    fn at(root: &Path) -> Git {
        Git {
            root: root.to_owned(),
            until: Instant::now() + GIT_LIMIT,
        }
    }

    async fn output(&self, args: &[&str]) -> Result<Output, RpcError> {
        let said = git::git(&self.root).args(args).output();
        match timeout_at(self.until, said).await {
            Ok(said) => said.map_err(|e| git_failed(args[0], &e)),
            Err(_) => Err(git_failed(args[0], &"no answer in time")),
        }
    }

    async fn answer(&self, args: &[&str]) -> Result<Vec<u8>, RpcError> {
        let said = self.output(args).await?;
        match said.status.success() {
            true => Ok(said.stdout),
            false => Err(git_failed(args[0], &git::why(&said))),
        }
    }

    async fn word(&self, args: &[&str]) -> Result<String, RpcError> {
        let said = String::from_utf8(self.answer(args).await?);
        let said = said.map_err(|e| git_failed(args[0], &e))?;
        Ok(said.trim().to_owned())
    }

    async fn has(&self, line: &str, commit: &str) -> Result<bool, RpcError> {
        let args = ["merge-base", "--is-ancestor", commit, line];
        let said = self.output(&args).await?;
        match said.status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(git_failed(args[0], &git::why(&said))),
        }
    }

    async fn trees(&self) -> Result<Vec<Tree>, RpcError> {
        let list = ["worktree", "list", "--porcelain"];
        let said = git::git(&self.root).args(list).output();
        let why = match timeout_at(self.until, said).await {
            Ok(Ok(said)) if said.status.success() => return Ok(trees(&said.stdout)),
            Ok(Ok(said)) => said.status.to_string(),
            Ok(Err(e)) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
            Ok(Err(e)) => e.to_string(),
            Err(_) => "no answer in time".into(),
        };
        let root = self.root.display();
        Err(internal(format!(
            "git did not list the copies of {root}: {why}"
        )))
    }

    async fn not_committed(&self) -> Option<Vec<u8>> {
        let status = git::status(&self.root);
        timeout_at(self.until, status).await.ok().flatten()
    }

    async fn differs(&self, from: &str, to: &str) -> Option<BTreeSet<String>> {
        let names = ["diff-tree", "-r", "-z", "--name-only", "--no-renames"];
        let no_programs = ["--no-ext-diff", "--no-textconv", from, to];
        let said = self.answer(&[&names[..], &no_programs].concat()).await;
        let said = said.ok()?;
        Some(names_in(said.split(|b| *b == 0)))
    }
}

fn git_failed(command: &str, why: &dyn Display) -> RpcError {
    internal(format!("git {command}: {why}"))
}

fn names_in<'a>(names: impl Iterator<Item = &'a [u8]>) -> BTreeSet<String> {
    let is_a_file = |name: &&[u8]| !name.is_empty() && !name.ends_with(b"/");
    let names = names.filter(is_a_file);
    names
        .map(|name| String::from_utf8_lossy(name).into_owned())
        .collect()
}

fn files_in(status: &[u8]) -> BTreeSet<String> {
    names_in(status.split(|b| *b == 0).filter_map(|entry| entry.get(3..)))
}

struct OnDisk {
    real: PathBuf,
    is_gone: bool,
    doing: Option<CopyDoing>,
}

impl OnDisk {
    fn of(path: &Path, common: &Path) -> Option<OnDisk> {
        let is_closed = |e: std::io::Error| e.kind() == ErrorKind::PermissionDenied;
        if std::fs::read(path.join(".git")).is_err_and(is_closed) {
            return None;
        }
        let repo = Repo::at(path).filter(|repo| repo.is_copy && repo.common == common);
        Some(OnDisk {
            real: real(path),
            is_gone: repo.is_none(),
            doing: repo.and_then(|repo| repo.doing()),
        })
    }
}

struct Copy {
    tree: Tree,
    on_disk: Option<OnDisk>,
    chats: BTreeMap<NodeId, CopyChat>,
}

#[derive(Default)]
struct Seen {
    ahead: Option<u32>,
    uncommitted: Option<bool>,
    changes: Option<Changes>,
}

struct Changes {
    own: BTreeSet<String>,
    mains_since: BTreeSet<String>,
}

struct Listed {
    common: PathBuf,
    root: PathBuf,
    main: Tree,
    copies: Vec<Copy>,
}

async fn listed(app: &App, common: PathBuf, root: PathBuf) -> Result<Option<Listed>, RpcError> {
    let look = look_at(app, &root, {
        let copies = common.join("worktrees");
        move |_| copies.is_dir()
    });
    if answered(look).await != Some(true) {
        return Ok(None);
    }
    let mut trees = Git::at(&root).trees().await?.into_iter();
    let Some(main) = trees.next() else {
        return Ok(None);
    };
    let looks: Vec<_> = trees
        .map(|tree| {
            let common = common.clone();
            let look = look_at(app, &tree.path, move |path| OnDisk::of(path, &common));
            (tree, look)
        })
        .collect();
    let mut copies = vec![];
    for (tree, look) in looks {
        copies.push(Copy {
            tree,
            on_disk: answered(look).await.flatten(),
            chats: BTreeMap::new(),
        });
    }
    Ok(Some(Listed {
        common,
        root,
        main,
        copies,
    }))
}

struct Known {
    repos: Vec<Listed>,
    first_failed: Option<RpcError>,
}

async fn known(app: &Arc<App>, project_id: ProjectId) -> Result<Known, NotKnown> {
    let project = app.store.get_project(project_id).map_err(internal)?;
    let project = project.ok_or_else(|| not_found(format!("no project {project_id}")))?;
    let (mut all, mut first_failed) = (vec![], None);
    for (common, root) in repos_of(app, &project).await? {
        match listed(app, common, root).await {
            Ok(repo) => all.extend(repo),
            Err(e) => {
                eprintln!("clerse-daemon: {}", e.message);
                first_failed.get_or_insert(e);
            }
        }
    }
    let silent = add_chats(app, &mut all, work).await?;
    Ok(Known {
        repos: all,
        first_failed: first_failed.or(silent),
    })
}

pub(crate) async fn folders(app: &Arc<App>, project: ProjectId) -> Result<Vec<PathBuf>, RpcError> {
    let copies = (known(app, project).await?.repos.into_iter()).flat_map(|repo| repo.copies);
    let is_there = |copy: &Copy| copy.on_disk.as_ref().is_some_and(|at| !at.is_gone);
    let worked_in = copies.filter(|copy| !copy.chats.is_empty() && is_there(copy));
    Ok(worked_in.map(|copy| copy.tree.path).collect())
}

async fn read(
    app: &Arc<App>,
    project_id: ProjectId,
    last: &mut i64,
) -> Result<ProjectCopies, NotKnown> {
    *last = now_ms().max(*last + 1);
    let read_at = *last;
    let known = known(app, project_id).await?;
    if let Some(failed) = known.first_failed.filter(|_| known.repos.is_empty()) {
        return Err(failed.into());
    }
    let mut copies = vec![];
    for repo in known.repos {
        copies.extend(with_files(repo).await);
    }
    Ok(ProjectCopies {
        project_id,
        read_at,
        copies,
    })
}

struct Work {
    chat: CopyChat,
    folder: PathBuf,
    dirs: Dirs,
}

fn work(app: &App, names: &[String]) -> DbResult<Vec<Work>> {
    let mut all = vec![];
    app.store
        .each_reply_that_names(names, |chat, reply, folder| {
            let dirs = worked_in(reply.content.tools.iter(), &folder);
            if !dirs.is_empty() {
                let chat = CopyChat {
                    node_id: chat,
                    project_id: reply.project_id,
                    works_now: reply.status == NodeStatus::Streaming,
                };
                all.push(Work { chat, folder, dirs });
            }
        })?;
    Ok(all)
}

async fn add_chats(
    app: &Arc<App>,
    repos: &mut [Listed],
    work: fn(&App, &[String]) -> DbResult<Vec<Work>>,
) -> Result<Option<RpcError>, NotKnown> {
    let copies = repos.iter().flat_map(|repo| &repo.copies);
    let name = |copy: &Copy| Some(copy.tree.path.file_name()?.to_string_lossy().into_owned());
    let names: Vec<String> = copies.filter_map(name).collect();
    if names.is_empty() {
        return Ok(None);
    }
    let app_c = app.clone();
    let work = spawn_blocking(move || work(&app_c, &names)).await;
    let mut in_folder: HashMap<PathBuf, Vec<(CopyChat, Dirs)>> = HashMap::new();
    for Work { chat, folder, dirs } in work?.map_err(internal)? {
        in_folder.entry(folder).or_default().push((chat, dirs));
    }
    let looks: Vec<_> = (in_folder.into_iter())
        .map(|(folder, mut work)| {
            let look = look_at(app, &folder, move |_| {
                for (_, dirs) in &mut work {
                    *dirs = dirs.iter().map(|dir| real(dir)).collect();
                }
                work
            });
            (folder, look)
        })
        .collect();
    let mut first_silent = None;
    for (folder, look) in looks {
        let Some(work) = answered(look).await else {
            let folder = folder.display();
            let why = format!("{folder} does not answer: who worked there is left out");
            eprintln!("clerse-daemon: {why}");
            first_silent.get_or_insert_with(|| internal(why));
            continue;
        };
        for (chat, dirs) in work {
            for dir in dirs {
                if let Some(copy) = copy_with(repos, &dir) {
                    let known = copy
                        .chats
                        .entry(chat.node_id)
                        .or_insert_with(|| chat.clone());
                    known.works_now |= chat.works_now;
                }
            }
        }
    }
    Ok(first_silent)
}

fn copy_with<'a>(repos: &'a mut [Listed], dir: &Path) -> Option<&'a mut Copy> {
    let length = |root: &Path| dir.starts_with(root).then(|| root.components().count());
    let mains = repos.iter().filter_map(|repo| length(&repo.main.path));
    let of_main = mains.max().unwrap_or(0);
    let copies = repos.iter_mut().flat_map(|repo| &mut repo.copies);
    let holding = copies.filter_map(|copy| {
        let root = copy.on_disk.as_ref().map_or(&copy.tree.path, |at| &at.real);
        Some((length(root)?, copy))
    });
    let (length, copy) = holding.max_by_key(|(length, _)| *length)?;
    (length > of_main).then_some(copy)
}

async fn seen(root: PathBuf, base: Option<String>, tree: Tree, is_there: bool) -> Seen {
    let git = Git::at(&root);
    let in_copy = Git {
        root: tree.path,
        until: git.until,
    };
    let commits = base.zip(tree.head);
    let mut seen = Seen::default();
    if let Some((base, head)) = &commits {
        let count = ["rev-list", "--count", &format!("{base}..{head}")];
        seen.ahead = git.word(&count).await.ok().and_then(|n| n.parse().ok());
    }
    if !is_there {
        return seen;
    }
    let status = in_copy.not_committed().await;
    seen.uncommitted = status.as_ref().map(|status| !status.is_empty());
    if let (Some(status), Some((base, head))) = (status, commits) {
        seen.changes = changes(&git, &base, &head, &status).await;
    }
    seen
}

async fn changes(git: &Git, base: &str, head: &str, status: &[u8]) -> Option<Changes> {
    let fork = git.word(&["merge-base", base, head]).await.ok()?;
    let mut own = git.differs(&fork, head).await?;
    own.extend(files_in(status));
    Some(Changes {
        own,
        mains_since: git.differs(&fork, base).await?,
    })
}

async fn with_files(repo: Listed) -> Vec<FolderCopy> {
    let Listed {
        root, main, copies, ..
    } = repo;
    let is_worked_in = |copy: &Copy| !copy.chats.is_empty();
    let copies: Vec<Copy> = copies.into_iter().filter(is_worked_in).collect();
    if copies.is_empty() {
        return vec![];
    }
    let in_main = match main.is_bare {
        true => Some(BTreeSet::new()),
        false => (Git::at(&main.path).not_committed().await).map(|status| files_in(&status)),
    };
    let mut all_seen = vec![];
    for few in copies.chunks(COPIES_AT_ONCE) {
        let look = |copy: &Copy| {
            let is_there = copy.on_disk.as_ref().is_some_and(|at| !at.is_gone);
            let (base, tree) = (main.head.clone(), copy.tree.clone());
            AbortOnDrop(tokio::spawn(seen(root.clone(), base, tree, is_there)))
        };
        let looks: Vec<_> = few.iter().map(look).collect();
        for mut look in looks {
            all_seen.push((&mut look.0).await.unwrap_or_default());
        }
    }
    let changed: Vec<_> = (copies.iter().zip(&all_seen))
        .map(|(copy, seen)| (shown(&copy.tree.path), seen.changes.as_ref()))
        .collect();
    let files = |at: usize| {
        let (changes, in_main) = (changed[at].1?, in_main.as_ref()?);
        let also_in = |file: &String| -> Vec<String> {
            let mains = [in_main, &changes.mains_since];
            let main = mains
                .iter()
                .any(|m| m.contains(file))
                .then(|| shown(&main.path));
            let others = (changed.iter().enumerate())
                .filter(|(other, (_, of))| *other != at && of.is_some_and(|c| c.own.contains(file)))
                .map(|(_, (path, _))| path.clone());
            main.into_iter().chain(others).collect()
        };
        let files = changes.own.iter().map(|file| CopyFile {
            path: file.clone(),
            also_in: also_in(file),
        });
        let (shared, alone): (Vec<_>, Vec<_>) = files.partition(|file| !file.also_in.is_empty());
        Some(CopyFiles {
            count: changes.own.len() as u32,
            listed: shared.into_iter().chain(alone).take(MOST_FILES).collect(),
        })
    };
    let files: Vec<_> = (0..copies.len()).map(files).collect();
    (copies.into_iter().zip(all_seen).zip(files))
        .map(|((copy, seen), files)| {
            let (is_gone, doing) = copy
                .on_disk
                .map_or((false, None), |at| (at.is_gone, at.doing));
            FolderCopy {
                path: shown(&copy.tree.path),
                branch: copy.tree.branch,
                head: copy.tree.head,
                chats: copy.chats.into_values().collect(),
                ahead: seen.ahead,
                uncommitted: seen.uncommitted,
                files,
                gone: is_gone,
                locked: copy.tree.is_locked,
                doing,
            }
        })
        .collect()
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn dirs(of: &[&str]) -> Dirs {
        of.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn a_command_works_where_cd_and_a_folder_for_the_program_lead() {
        let home = directories::BaseDirs::new().unwrap();
        let in_home = home.home_dir().join("x").display().to_string();
        for (command, want) in [
            ("make", &["/p"][..]),
            ("", &[]),
            ("cd /one", &["/one"]),
            ("cd /one&&make", &["/one"]),
            ("cd /one; make", &["/one"]),
            ("cd -P /one\nmake", &["/one"]),
            ("cd one && cd two && make", &["/p/one", "/p/one/two"]),
            ("ls && cd /one && ls", &["/p", "/one"]),
            ("(cd /one && make) | tail", &["/one"]),
            ("if cd /one; then make; fi", &["/one"]),
            ("cd '/a & b' && make", &["/a & b"]),
            (r#"cd "/a;\"b" && make"#, &["/a;\"b"]),
            (r"cd /a\ b && make", &["/a b"]),
            ("cd ~/x && make", &[&in_home]),
            ("cd $DIR && make", &[]),
            ("cd - && make", &[]),
            ("cd $DIR && cd /one", &["/one"]),
            ("echo 'cd /one' && ls /one", &["/p"]),
            ("echo it's && cd /one", &["/p"]),
            ("CI=1 cd /one", &["/one"]),
            ("CI=1 make -C one all", &["/p/one"]),
            ("grep -C 3 word", &["/p"]),
            ("git -c a=b -C /one -C two status", &["/one/two"]),
            ("git commit -C HEAD", &["/p"]),
            ("git worktree add /one", &[]),
            ("git -C /one worktree add /two && make", &["/p"]),
            ("git worktree list", &["/p"]),
        ] {
            assert_eq!(runs_in(command, "/p".into()), dirs(want), "{command}");
        }
    }

    #[test]
    fn what_was_refused_failed_or_never_began_did_not_work_there() {
        let edit = |more: serde_json::Value| (json!({"file_path": "one/a.rs"}), "edit", more);
        let run = |more: serde_json::Value| (json!({"command": "make"}), "command", more);
        let allowed = json!({"request_id": "r", "requested_at": 1, "outcome": "allowed"});
        let ask = |outcome: &str| {
            let mut asked = allowed.clone();
            asked["outcome"] = json!(outcome);
            asked
        };
        for ((input, kind, more), want) in [
            (edit(json!({"result": "ok"})), &["/p/one"][..]),
            (edit(json!({"result": "no", "is_error": true})), &[]),
            (edit(json!({})), &[]),
            (run(json!({"result": "ok"})), &["/p"]),
            (run(json!({"result": "no", "is_error": true})), &["/p"]),
            (run(json!({})), &["/p"]),
            (run(json!({"permission": ask("allowed")})), &["/p"]),
            (run(json!({"permission": ask("unknown")})), &["/p"]),
            (
                run(json!({"result": "ok", "permission": ask("unknown")})),
                &["/p"],
            ),
            (run(json!({"permission": ask("pending")})), &[]),
            (run(json!({"permission": ask("cancelled")})), &[]),
            (
                run(json!({"result": "no", "permission": ask("denied")})),
                &[],
            ),
            (
                run(json!({"result": "no", "permission": ask("deferred")})),
                &[],
            ),
            (
                run(json!({"result": "no", "permission": ask("timed_out")})),
                &[],
            ),
        ] {
            let mut call = json!({"id": "t", "name": "T", "kind": kind, "input": input});
            let more = more.as_object().unwrap().clone();
            call.as_object_mut().unwrap().extend(more);
            let tool: ToolCall = serde_json::from_value(call.clone()).unwrap();
            let got = worked_in([&tool].into_iter(), "/p".as_ref());
            assert_eq!(got, dirs(want), "{call}");
        }
        for name in ["cwd", "Cwd", "working_directory"] {
            let input = json!({"command": "cd one && make", name: "/two"});
            let call = json!({"id": "t", "name": "T", "input": input, "result": "ok"});
            let tool: ToolCall = serde_json::from_value(call).unwrap();
            let got = worked_in([&tool].into_iter(), "/p".as_ref());
            assert_eq!(got, dirs(&["/two/one"]), "{name}");
        }
    }

    #[test]
    fn a_path_is_real_as_far_as_it_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("there")).unwrap();
        std::os::unix::fs::symlink(root.join("there"), root.join("link")).unwrap();
        for (path, want) in [
            ("link", "there"),
            ("link/gone/deep", "there/gone/deep"),
            ("link/../gone", "gone"),
            ("there/gone/../more", "there/more"),
        ] {
            assert_eq!(real(&root.join(path)), root.join(want), "{path}");
        }
    }

    #[test]
    fn a_copy_that_may_not_be_read_is_not_called_gone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("copy");
        let is_gone = || OnDisk::of(&copy, dir.path()).map(|at| at.is_gone);
        assert_eq!(is_gone(), Some(true));
        std::fs::create_dir(&copy).unwrap();
        let set = |mode| std::fs::set_permissions(&copy, PermissionsExt::from_mode(mode)).unwrap();
        set(0o000);
        let closed = is_gone();
        set(0o755);
        assert_eq!(closed, None);
    }

    #[test]
    fn what_git_lists_is_read_line_by_line() {
        let listed = b"worktree /bare\nbare\n\n\
            worktree /a b\nHEAD c0ffee\nbranch refs/heads/fix/it\nlocked\n\n\
            worktree /c\nHEAD c0ffee\ndetached\nlocked its \"drive\"\nprunable gone\n\n\
            worktree /new\nHEAD 0000000000000000\nbranch refs/heads/new\nfuture word\n\n";
        let tree = |path: &str, head: Option<&str>, branch: Option<&str>| Tree {
            path: path.into(),
            head: head.map(str::to_owned),
            branch: branch.map(str::to_owned),
            ..Default::default()
        };
        let want = [
            Tree {
                is_bare: true,
                ..tree("/bare", None, None)
            },
            Tree {
                is_locked: true,
                ..tree("/a b", Some("c0ffee"), Some("fix/it"))
            },
            Tree {
                is_locked: true,
                ..tree("/c", Some("c0ffee"), None)
            },
            tree("/new", None, Some("new")),
        ];
        assert_eq!(trees(listed), want);
    }

    #[tokio::test]
    async fn without_the_program_git_there_are_no_copies() {
        const NOWHERE: &str = "/nowhere";
        if std::env::var_os("PATH").is_none_or(|path| path != NOWHERE) {
            let (_crate, module) = module_path!().split_once("::").unwrap();
            let test = format!("{module}::without_the_program_git_there_are_no_copies");
            let mut again = std::process::Command::new(std::env::current_exe().unwrap());
            let output = again.args(["--exact", &test]).env("PATH", NOWHERE).output();
            let said = String::from_utf8(output.unwrap().stdout).unwrap();
            assert!(said.contains("1 passed"), "{said}");
            return;
        }
        assert_eq!(Git::at("/".as_ref()).trees().await.unwrap(), []);
    }

    #[tokio::test]
    async fn a_read_is_always_newer_than_the_one_before() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("a.db")).unwrap();
        let project = store.add_project("/p", "p").unwrap().id;
        let app = App::for_test(store);
        let ahead = now_ms() + 1_000_000;
        *app.copies_read.lock().await = ahead;
        for later in 1..3 {
            assert_eq!(list(&app, project).await.unwrap().read_at, ahead + later);
        }
    }

    #[tokio::test]
    async fn the_log_of_a_look_who_worked_in_a_copy_that_died_has_no_words() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("a.db")).unwrap();
        let app = App::for_test(store);
        let at = |path: &str| Tree {
            path: path.into(),
            ..Default::default()
        };
        let died = async || {
            let copy = Copy {
                tree: at("/p/copy"),
                on_disk: None,
                chats: BTreeMap::new(),
            };
            let mut repos = [Listed {
                common: "/p/main/.git".into(),
                root: "/p/main".into(),
                main: at("/p/main"),
                copies: vec![copy],
            }];
            let added = add_chats(&app, &mut repos, |_, _| panic!("cut inside quokka"));
            added.await.unwrap_err()
        };
        crate::log::take_said();
        tell_one(&app, 7, Err(died().await));
        let line = "clerse-daemon: the copies of project 7 are not told: the task that looks who \
                    worked there died";
        assert_eq!(crate::log::take_said(), [line]);
        let shown = RpcError::from(died().await).message;
        let why = " panicked with message \"cut inside quokka\"";
        assert!(shown.ends_with(why), "{shown}");
    }
}
