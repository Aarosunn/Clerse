use super::{
    Copy, Git, Listed, OnDisk, Repo, answered, files_in, git_failed, known, look_at, projects_on,
    real, tell, worked_in,
};
use crate::App;
use crate::drivers::codex::diff::hunk;
use crate::errors::{bad_request, internal, not_found};
use crate::execution::first_part::{first_part, rest_is_lost};
use crate::features::changed::git;
use clerse_protocol::{
    CopyDiff, CopyDoing, CopyMerged, ErrorCode, FileChange, FilePatch, PatchCut, PatchHunk,
    ProjectId, RpcError,
};
use rustix::fs::{Access, access};
use std::collections::{BTreeSet, HashSet};
use std::ffi::OsString;
use std::fs::Metadata;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::task::spawn_blocking;
use tokio::time::{Instant, timeout_at};

const READ_LIMIT: Duration = Duration::from_secs(30);
const MOST_FILES: usize = 200;
const MOST_IGNORED: usize = 200;
const MOST_BYTES: usize = 8 * 1024 * 1024;
const MOST_NAMED: usize = 10;
const PATHS_AT_ONCE: usize = 200;
const OLDEST_GIT: (u32, u32) = (2, 40);
const NOTHING: &str = "CLERSE_NOTHING";
const TREE_DIFF: [&str; 6] = [
    "diff-tree",
    "-r",
    "--no-renames",
    "--no-ext-diff",
    "--no-textconv",
    "--ignore-submodules=none",
];

struct Found {
    repo: Listed,
    copy: Copy,
}

async fn find(app: &Arc<App>, project: ProjectId, path: &str) -> Result<Found, RpcError> {
    let known = known(app, project).await?;
    let asked = Path::new(path);
    for mut repo in known.repos {
        if repo.main.path == asked {
            return Err(bad_request(format!("{path} is the folder itself, no copy")));
        }
        let is_it = |copy: &Copy| copy.tree.path == asked && !copy.chats.is_empty();
        if let Some(at) = repo.copies.iter().position(is_it) {
            let copy = repo.copies.swap_remove(at);
            return Ok(Found { repo, copy });
        }
    }
    let none = || not_found(format!("no copy that a chat worked in is at {path}"));
    Err(known.first_failed.unwrap_or_else(none))
}

fn on_disk(copy: &Copy) -> Result<&OnDisk, RpcError> {
    match &copy.on_disk {
        None => Err(silent(&copy.tree.path)),
        Some(at) if at.is_gone => {
            let path = copy.tree.path.display();
            Err(bad_request(format!("{path} is not there any more")))
        }
        Some(at) => Ok(at),
    }
}

fn silent(folder: &Path) -> RpcError {
    internal(format!("{} does not answer", folder.display()))
}

fn reads(root: &Path) -> Git {
    Git {
        root: root.to_owned(),
        until: Instant::now() + READ_LIMIT,
    }
}

pub(crate) async fn diff(
    app: &Arc<App>,
    project: ProjectId,
    path: &str,
) -> Result<CopyDiff, RpcError> {
    let Found { repo, copy } = find(app, project, path).await?;
    on_disk(&copy)?;
    let (Some(base), Some(head)) = (repo.main.head, copy.tree.head) else {
        let why = format!("{path} or the folder it was made from has no commit yet");
        return Err(bad_request(why));
    };
    let git = reads(&copy.tree.path);
    let fork = git.word(&["merge-base", &base, &head]).await?;
    let from_to = [fork.as_str(), head.as_str()];
    let names = [&TREE_DIFF[..], &["-z", "--name-status"], &from_to].concat();
    let changed = statuses(&git.answer(&names).await?);
    let patch = [&TREE_DIFF[..], &["-p"], &from_to].concat();
    let patch = first_bytes(&git, &patch).await?;
    let ignored = ["ls-files", "-z", "--others", "--ignored"];
    let as_folders = ["--exclude-standard", "--directory"];
    let ignored = git.answer(&[&ignored[..], &as_folders].concat()).await?;
    let status = git.not_committed().await;
    let mut files = first_part(patches(&changed, &patch)).sent;
    rest_is_lost(&mut files);
    Ok(CopyDiff {
        head,
        files,
        count: changed.len() as u32,
        uncommitted: status.map(|status| !status.is_empty()),
        ignored: fields(&ignored).take(MOST_IGNORED).collect(),
    })
}

fn fields(said: &[u8]) -> impl Iterator<Item = String> {
    let fields = said.split(|b| *b == 0).filter(|field| !field.is_empty());
    fields.map(|field| String::from_utf8_lossy(field).into_owned())
}

fn statuses(said: &[u8]) -> Vec<(String, String)> {
    let mut fields = fields(said);
    std::iter::from_fn(|| Some((fields.next()?, fields.next()?))).collect()
}

struct Patch {
    text: String,
    is_all: bool,
}

async fn first_bytes(git: &Git, args: &[&str]) -> Result<Patch, RpcError> {
    let read = async {
        let mut git = git::git(&git.root);
        let mut child = git.args(args).stdout(Stdio::piped()).spawn()?;
        let out = child.stdout.take().expect("it is piped");
        let mut said = vec![];
        let mut first = out.take(MOST_BYTES as u64 + 1);
        first.read_to_end(&mut said).await?;
        let is_all = said.len() <= MOST_BYTES;
        if is_all {
            let ended = child.wait().await?;
            if !ended.success() {
                return Err(std::io::Error::other(ended.to_string()));
            }
        }
        let text = String::from_utf8_lossy(&said).into_owned();
        Ok(Patch { text, is_all })
    };
    match timeout_at(git.until, read).await {
        Ok(read) => read.map_err(|e| git_failed(args[0], &e)),
        Err(_) => Err(git_failed(args[0], &"no answer in time")),
    }
}

fn patches(changed: &[(String, String)], patch: &Patch) -> Vec<FilePatch> {
    let mut sections = sections(patch).into_iter();
    let mut next = || sections.next().flatten();
    let patch = |(status, path): &(String, String)| {
        let hunks = match status.as_str() {
            "T" => {
                let (old, new) = (next(), next());
                old.zip(new).map(|(old, new)| [old, new].concat())
            }
            _ => next(),
        };
        FilePatch {
            path: path.clone(),
            change: match status.as_str() {
                "A" => FileChange::Added,
                "D" => FileChange::Deleted,
                _ => FileChange::Edited,
            },
            cut: hunks.is_none().then_some(PatchCut::Unreadable),
            hunks: hunks.unwrap_or_default(),
        }
    };
    changed.iter().take(MOST_FILES).map(patch).collect()
}

fn sections(patch: &Patch) -> Vec<Option<Vec<PatchHunk>>> {
    let mut sections: Vec<Option<Vec<PatchHunk>>> = vec![];
    let mut lines = patch.text.split('\n');
    while let Some(line) = lines.next() {
        if line.starts_with("diff --git ") {
            sections.push(Some(vec![]));
        }
        let Some(section) = sections.last_mut() else {
            continue;
        };
        if line.starts_with("Binary files ") {
            *section = None;
        } else if line.starts_with("@@ ") {
            let hunk = hunk(line, &mut lines);
            match (section.as_mut(), hunk) {
                (Some(hunks), Some(hunk)) => hunks.push(hunk),
                _ => *section = None,
            }
        }
    }
    if let Some(cut_off) = sections.last_mut().filter(|_| !patch.is_all) {
        *cut_off = None;
    }
    sections
}

pub(crate) async fn merge(
    app: &Arc<App>,
    project: ProjectId,
    path: &str,
    head: &str,
) -> Result<CopyMerged, RpcError> {
    let one_at_a_time = app.copies_merging.lock().await;
    let found = find(app, project, path).await?;
    may_go(app, &found, head).await?;
    let concerned = projects_on(app, |_, repo| *repo == found.repo.common).await?;
    let merged = into_main(app, &found, head).await?;
    let kept = delete(app, project, path, head, &merged.branch).await.err();
    drop(one_at_a_time);
    tell(app, concerned).await;
    Ok(CopyMerged {
        commit: merged.commit,
        kept: kept.map(|why| why.message),
    })
}

async fn may_go(app: &Arc<App>, found: &Found, head: &str) -> Result<(), RpcError> {
    let Found { repo, copy } = found;
    let (tree, path) = (&copy.tree, copy.tree.path.display());
    let at = on_disk(copy)?;
    if tree.is_locked {
        return Err(bad_request(format!("{path} is locked (git worktree lock)")));
    }
    branch_of(tree, at.doing)?;
    let others = repo.copies.iter().map(|copy| &copy.tree);
    let mut others = others.chain([&repo.main]);
    if let Some(inner) = others.find(|other| other.path.starts_with(&tree.path)) {
        let inner = inner.path.display();
        return Err(bad_request(format!("another copy stands in it: {inner}")));
    }
    nobody_works_in(app, copy, &at.real).await?;
    let git = reads(&tree.path);
    let status = uncommitted(&git).await?;
    if !status.is_empty() {
        let files = fields(&status).filter_map(|entry| Some(entry.get(3..)?.to_owned()));
        let files = named(files);
        return Err(bad_request(format!(
            "{path} has changes that are not committed: {files}"
        )));
    }
    let unseen = unseen(app, &git).await?;
    if !unseen.is_empty() {
        let files = named(unseen.into_iter());
        let why = format!("in {path} git is told not to look at {files}");
        return Err(bad_request(why));
    }
    if git.word(&["rev-parse", "HEAD"]).await? != head {
        let why = format!("{path} has a newer commit than the one shown: look at its diff again");
        return Err(RpcError::new(ErrorCode::Conflict, why));
    }
    Ok(())
}

fn branch_of(tree: &super::Tree, doing: Option<CopyDoing>) -> Result<&str, RpcError> {
    let folder = tree.path.display();
    let begun = |what| {
        let why = format!("a {what} has begun in {folder} and is not over");
        Err(bad_request(why))
    };
    match doing {
        Some(CopyDoing::Merge) => begun("merge"),
        Some(CopyDoing::Rebase | CopyDoing::Unknown) => begun("rebase"),
        None => {
            let none = || bad_request(format!("no branch is checked out in {folder}"));
            tree.branch.as_deref().ok_or_else(none)
        }
    }
}

async fn uncommitted(git: &Git) -> Result<Vec<u8>, RpcError> {
    let unknown = || {
        let folder = git.root.display();
        internal(format!("git did not say what is changed in {folder}"))
    };
    git.not_committed().await.ok_or_else(unknown)
}

fn named(mut files: impl Iterator<Item = String>) -> String {
    let first: Vec<String> = files.by_ref().take(MOST_NAMED).collect();
    let first = first.join(", ");
    match files.count() {
        0 => first,
        more => format!("{first} and {more} more"),
    }
}

async fn nobody_works_in(app: &Arc<App>, copy: &Copy, at: &Path) -> Result<(), RpcError> {
    let app_c = app.clone();
    let at_work = spawn_blocking(move || {
        let mut at_work = vec![];
        let each = app_c.store.each_reply_at_work(|chat, reply, folder| {
            let mut dirs = worked_in(reply.content.tools.iter(), &folder);
            dirs.insert(folder.clone());
            at_work.push((chat, folder, dirs));
        });
        each.map(|()| at_work)
    });
    let path = copy.tree.path.display();
    let mut is_one_of_its_chats = false;
    for (chat, folder, dirs) in at_work.await.map_err(internal)?.map_err(internal)? {
        is_one_of_its_chats |= chat.is_some_and(|chat| copy.chats.contains_key(&chat));
        let of = at.to_owned();
        let is_in = move |_: &Path| dirs.iter().any(|dir| real(dir).starts_with(&of));
        let look = look_at(app, &folder, is_in);
        if answered(look).await.ok_or_else(|| silent(&folder))? {
            let why = format!("a reply, a command or an agent of a chat still works in {path}");
            return Err(RpcError::new(ErrorCode::Busy, why));
        }
    }
    if is_one_of_its_chats {
        let why = format!(
            "a chat that worked in {path} has a reply, a command or an agent still at work"
        );
        return Err(RpcError::new(ErrorCode::Busy, why));
    }
    Ok(())
}

async fn unseen(app: &App, copy: &Git) -> Result<Vec<String>, RpcError> {
    let listed = copy.answer(&["ls-files", "-v", "-z"]).await?;
    let is_looked_at = |tag: char| tag.is_ascii_uppercase() && tag != 'S';
    let unseen = fields(&listed).filter(|entry| !entry.starts_with(is_looked_at));
    let unseen = unseen.filter_map(|entry| Some(entry.get(2..)?.to_owned()));
    there(app, &copy.root, unseen.collect()).await
}

async fn there(app: &App, root: &Path, files: Vec<String>) -> Result<Vec<String>, RpcError> {
    let look = look_at(app, root, move |root| {
        let is_there = |file: &String| root.join(file).symlink_metadata().is_ok();
        files.into_iter().filter(is_there).collect()
    });
    answered(look).await.ok_or_else(|| silent(root))
}

struct Merged {
    commit: String,
    branch: String,
}

async fn into_main(app: &Arc<App>, found: &Found, head: &str) -> Result<Merged, RpcError> {
    let (main, copy) = (&found.repo.main, &found.copy.tree);
    let folder = main.path.display();
    let look = look_at(app, &main.path, |at| Repo::at(at).map(|repo| repo.doing()));
    let looked = answered(look).await.ok_or_else(|| silent(&main.path))?;
    let no_files = || bad_request(format!("{folder} has no files checked out"));
    let branch = branch_of(main, looked.ok_or_else(no_files)?)?;
    let no_commit = || bad_request(format!("{folder} has no commit yet"));
    let base = main.head.as_deref().ok_or_else(no_commit)?;
    let merged = |commit: &str| Merged {
        commit: commit.to_owned(),
        branch: branch.to_owned(),
    };
    let git = reads(&main.path);
    if git.has(base, head).await? {
        return Ok(merged(base));
    }
    let off = programs_off(&[&main.path, &copy.path]).await?;
    can_merge(&git).await?;
    let write = |args: &[&str]| {
        let mut write = git::writing_git(&main.path, &off);
        write.args(args);
        write
    };

    let in_objects = ["merge-tree", "--write-tree", "--name-only", "-z"];
    let sides = ["--no-messages", base, head];
    let tried = ended(
        "merge-tree",
        &mut write(&[&in_objects[..], &sides].concat()),
    )
    .await?;
    let mut said = fields(&tried.stdout);
    let tree = match (tried.status.code(), said.next()) {
        (Some(0), Some(tree)) => tree,
        (Some(1), Some(_)) => {
            let files = named(said);
            let why = format!("nothing is merged: both sides changed {files}");
            return Err(bad_request(why));
        }
        _ => return Err(refused("merge-tree", &tried)),
    };
    let git = reads(&main.path);
    let touched = names(&git, &[base, &tree]).await?;
    nothing_in_the_way(app, &git, &touched, &[base, &tree]).await?;
    none_filtered(&git, &tree, &touched, &off).await?;
    let says = format!("Merge branch '{}'", branch_of(copy, None)?);
    let commit = ["commit-tree", &tree, "-p", base, "-p", head, "-m", &says];
    let commit = done("commit-tree", &mut write(&commit)).await?;
    let commit = String::from_utf8_lossy(&commit.stdout).trim().to_owned();

    let now = ["rev-parse", "HEAD", "--symbolic-full-name", "HEAD"];
    if git.word(&now).await? != format!("{base}\nrefs/heads/{branch}") {
        let why = format!("{folder} has another commit or branch since: try again");
        return Err(RpcError::new(ErrorCode::Conflict, why));
    }
    let mut forward = write(&[]);
    forward.env(NOTHING, "");
    forward.arg(format!(
        "--config-env=branch.{branch}.mergeOptions={NOTHING}"
    ));
    forward.args(["-c", "merge.verifySignatures=false"]);
    forward.args(["merge", "--ff-only", "--quiet", "--no-stat"]);
    forward.args(["--no-autostash", "--no-overwrite-ignore", &commit]);
    done("merge", &mut forward).await?;
    Ok(merged(&commit))
}

async fn can_merge(git: &Git) -> Result<(), RpcError> {
    let said = git.answer(&["version"]).await?;
    match too_old(&String::from_utf8_lossy(&said)) {
        None => Ok(()),
        Some(version) => {
            let (major, minor) = OLDEST_GIT;
            Err(bad_request(format!(
                "merging needs git {major}.{minor} or newer, and this computer has git {version}"
            )))
        }
    }
}

fn too_old(said: &str) -> Option<&str> {
    let version = said
        .strip_prefix("git version ")?
        .split_whitespace()
        .next()?;
    let mut numbers = version.split('.').map(|number| number.parse().ok());
    let is_old = (numbers.next()??, numbers.next()??) < OLDEST_GIT;
    is_old.then_some(version)
}

async fn names(git: &Git, args: &[&str]) -> Result<BTreeSet<String>, RpcError> {
    let names = [&TREE_DIFF[..], &["-z", "--name-only"], args].concat();
    Ok(fields(&git.answer(&names).await?).collect())
}

async fn nothing_in_the_way(
    app: &App,
    main: &Git,
    touched: &BTreeSet<String>,
    from_to: &[&str; 2],
) -> Result<(), RpcError> {
    let own = files_in(&uncommitted(main).await?);
    let holding = |files: &BTreeSet<String>, file: &str| {
        let mut above = Path::new(file).ancestors().filter_map(Path::to_str);
        above.find_map(|at| files.get(at).cloned())
    };
    let above = touched.iter().filter_map(|file| holding(&own, file));
    let below = own.iter().filter(|file| holding(touched, file).is_some());
    let mut in_the_way: BTreeSet<String> = above.chain(below.cloned()).collect();
    let added = names(main, &["--diff-filter=A", from_to[0], from_to[1]]).await?;
    let deleted = names(main, &["--diff-filter=D", from_to[0], from_to[1]]).await?;
    let look = look_at(app, &main.root, move |root| {
        not_of_git(root, &added, &deleted)
    });
    in_the_way.extend(answered(look).await.ok_or_else(|| silent(&main.root))?);
    if in_the_way.is_empty() {
        return Ok(());
    }
    let (files, folder) = (named(in_the_way.into_iter()), main.root.display());
    let why = format!("the merge would overwrite {files}, not committed in {folder}");
    Err(bad_request(why))
}

fn not_of_git(root: &Path, added: &BTreeSet<String>, deleted: &BTreeSet<String>) -> Vec<String> {
    let look = |file: &Path| root.join(file).symlink_metadata().ok();
    let id = |at: &Metadata| (at.dev(), at.ino());
    let deleted = deleted.iter().filter_map(|file| look(file.as_ref()));
    let deleted: HashSet<(u64, u64)> = deleted.map(|at| id(&at)).collect();
    let stands_at = |file: &String| {
        let mut above: Vec<&Path> = Path::new(file).ancestors().collect();
        while let Some(at) = above.pop() {
            let there = look(at)?;
            if !there.is_dir() {
                return (!deleted.contains(&id(&there))).then(|| at.to_owned());
            }
        }
        let mut folders = vec![PathBuf::from(file)];
        while let Some(folder) = folders.pop() {
            let Ok(entries) = root.join(&folder).read_dir() else {
                return Some(folder);
            };
            for entry in entries.flatten() {
                let at = folder.join(entry.file_name());
                match look(&at) {
                    Some(there) if there.is_dir() => folders.push(at),
                    Some(there) if !deleted.contains(&id(&there)) => return Some(at),
                    _ => {}
                }
            }
        }
        None
    };
    let found = added.iter().filter_map(stands_at);
    found.map(|at| at.to_string_lossy().into_owned()).collect()
}

async fn none_filtered(
    main: &Git,
    tree: &str,
    touched: &BTreeSet<String>,
    off: &[OsString],
) -> Result<(), RpcError> {
    let off = git::filters_off(off);
    if off.is_empty() {
        return Ok(());
    }
    let source = format!("--source={tree}");
    let touched: Vec<&str> = touched.iter().map(String::as_str).collect();
    for some in touched.chunks(PATHS_AT_ONCE) {
        let ask = ["check-attr", "-z", &source, "filter", "--"];
        let said = main.answer(&[&ask[..], some].concat()).await?;
        let said: Vec<String> = fields(&said).collect();
        let (answers, _) = said.as_chunks::<3>();
        let is_off = |[_, _, filter]: &&[String; 3]| off.contains(filter);
        if let Some([file, _, filter]) = answers.iter().find(is_off) {
            let why = format!(
                "{file} needs the filter {filter}, a program that only this folder names and \
                 Clerse does not run: merge it with git yourself"
            );
            return Err(bad_request(why));
        }
    }
    Ok(())
}

async fn delete(
    app: &Arc<App>,
    project: ProjectId,
    path: &str,
    head: &str,
    branch: &str,
) -> Result<(), RpcError> {
    let found = find(app, project, path).await?;
    may_go(app, &found, head).await?;
    let main = &found.repo.main.path;
    let off = programs_off(&[main, &found.copy.tree.path]).await?;
    if !reads(main)
        .has(&format!("refs/heads/{branch}"), head)
        .await?
    {
        return Err(internal(format!("{branch} does not have its commits")));
    }
    let (looking, copy) = (app.looking.clone(), found.copy.tree.path.clone());
    let at = copy.clone();
    let look = spawn_blocking(move || {
        looking.run(&at.clone(), READ_LIMIT, move |stop| {
            not_to_empty(&at, &stop)
        })
    });
    let stuck = answered(look).await.ok_or_else(|| silent(&copy))?;
    if !stuck.is_empty() {
        let folders = named(stuck.into_iter());
        let why = format!("cannot read or empty {folders}: look at their permissions");
        return Err(bad_request(why));
    }
    remove(main, path, &off).await
}

fn not_to_empty(copy: &Path, stop: &AtomicBool) -> Vec<String> {
    let is_closed = |folder: &Path| access(folder, Access::WRITE_OK | Access::EXEC_OK).is_err();
    let mut stuck: Vec<PathBuf> = vec![];
    stuck.extend(copy.parent().filter(|at| is_closed(at)).map(Path::to_owned));
    let mut folders = vec![copy.to_owned()];
    while let Some(folder) = folders.pop() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let entries = match folder.read_dir() {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(_) => {
                stuck.push(folder);
                continue;
            }
        };
        let mut is_empty = true;
        for entry in entries.flatten() {
            is_empty = false;
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push(entry.path());
            }
        }
        if !is_empty && is_closed(&folder) {
            stuck.push(folder);
        }
    }
    let shown = stuck.iter().map(|at| at.display().to_string());
    shown.collect()
}

async fn remove(main: &Path, path: &str, off: &[OsString]) -> Result<(), RpcError> {
    let mut remove = git::writing_git(main, off);
    remove.args(["-c", "status.showUntrackedFiles=all"]);
    remove.args(["worktree", "remove", path]);
    let Err(failed) = done("worktree remove", &mut remove).await else {
        return Ok(());
    };
    let why = failed.message;
    Err(match reads(main).trees().await {
        Ok(listed) if listed.iter().any(|tree| tree.path == Path::new(path)) => bad_request(why),
        Ok(_) => internal(format!(
            "git has given up {path} but could not delete all of it: delete by hand what is \
             left of that folder ({why})"
        )),
        Err(unknown) => internal(format!("{why}; {}", unknown.message)),
    })
}

async fn programs_off(folders: &[&Path]) -> Result<Vec<OsString>, RpcError> {
    let mut off = vec![];
    for folder in folders {
        let read = git::folder_programs_off(folder);
        let read = timeout_at(Instant::now() + READ_LIMIT, read).await;
        let unknown = || {
            let folder = folder.display();
            bad_request(format!(
                "the programs that {folder} names for git cannot be switched off"
            ))
        };
        off.extend(read.ok().flatten().ok_or_else(unknown)?);
    }
    Ok(off)
}

async fn ended(what: &str, git: &mut Command) -> Result<Output, RpcError> {
    git.output().await.map_err(|e| git_failed(what, &e))
}

async fn done(what: &str, git: &mut Command) -> Result<Output, RpcError> {
    let output = ended(what, git).await?;
    match output.status.success() {
        true => Ok(output),
        false => Err(refused(what, &output)),
    }
}

fn refused(what: &str, output: &Output) -> RpcError {
    bad_request(git_failed(what, &git::why(output)).message)
}

#[cfg(test)]
mod tests;
