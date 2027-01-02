use super::projects::{FOLDER_WAIT, NoFolder, look_at};
use super::uploads::Owner;
use crate::App;
use crate::errors::{bad_request, internal, not_found};
use clerse_protocol::{
    ErrorCode, FileRead, NodeId, Project, ProjectFiles, ProjectId, RpcError, UploadId, folder_names,
};
use ignore::{DirEntry, WalkBuilder};
use std::collections::{HashMap, VecDeque};
use std::ffi::OsStr;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(crate) mod dirs;
mod pieces;
mod reach;
mod rights;
pub(crate) use pieces::Part;
use reach::NoFile;

pub(crate) const DEFAULT_LIMIT: u32 = 50;
pub(crate) const MAX_LIMIT: u32 = 500;
const MAX_WALK_ENTRIES: usize = 20_000;
const MAX_DIR_ENTRIES: usize = 2_000;
const MAX_WALK_DURATION: Duration = Duration::from_millis(2_000);
const ENTRIES_A_TURN: usize = 256;
const SAVE_WAIT: Duration = Duration::from_secs(30);

pub(crate) async fn list(
    app: &Arc<App>,
    project_id: ProjectId,
    node_id: Option<NodeId>,
    query: String,
    limit: Option<u32>,
) -> Result<ProjectFiles, RpcError> {
    let limit = validate_limit(limit)?;
    let project = app
        .store
        .get_project(project_id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no project {project_id}")))?;
    let folders = match node_id {
        Some(node) => folders_of_chat(app, project, node)?,
        None => vec![project.path],
    };
    let roots = those_there(app, Root::all(&folders)).await?;
    tokio::task::spawn_blocking(move || {
        walk_files_bounded(&roots, &query, limit, MAX_WALK_ENTRIES, MAX_WALK_DURATION)
    })
    .await
    .map_err(|e| internal(format!("the files could not be listed: {e}")))
}

fn folders_of_chat(app: &App, project: Project, node: NodeId) -> Result<Vec<String>, RpcError> {
    let message = app.store.get_node(node).map_err(internal)?;
    if message.is_none_or(|message| message.project_id != project.id) {
        let project = project.id;
        return Err(not_found(format!("no node {node} in project {project}")));
    }
    let (_, repos) = app.store.repos(node).map_err(internal)?;
    let is_blank = project.home.as_ref() == Some(&project.path);
    Ok(match repos.is_empty() && is_blank {
        true => vec![project.path],
        false => repos,
    })
}

#[derive(Debug, Clone, PartialEq)]
struct Root {
    folder: String,
    shown_as: Option<String>,
}

impl Root {
    fn all(folders: &[String]) -> Vec<Self> {
        let names = folder_names(&folders.iter().map(String::as_str).collect::<Vec<_>>());
        (folders.iter().zip(names).enumerate())
            .map(|(i, (folder, name))| Self {
                folder: folder.clone(),
                shown_as: (i > 0).then_some(name),
            })
            .collect()
    }
}

async fn those_there(app: &App, roots: Vec<Root>) -> Result<Vec<Root>, RpcError> {
    let looks: Vec<_> = (roots.into_iter())
        .map(|root| {
            let looking = app.looking.clone();
            tokio::task::spawn_blocking(move || match look_at(&looking, &root.folder) {
                Ok(_) => Ok(root),
                Err(no) => Err(not_there(&root.folder, no)),
            })
        })
        .collect();
    let (mut there, mut first_gone) = (vec![], None);
    for look in looks {
        match look.await.map_err(internal)? {
            Ok(root) => there.push(root),
            Err(gone) => _ = first_gone.get_or_insert(gone),
        }
    }
    match first_gone.filter(|_| there.is_empty()) {
        Some(gone) => Err(gone),
        None => Ok(there),
    }
}

fn not_there(folder: &str, no: NoFolder) -> RpcError {
    match no {
        NoFolder::IsAFile => not_found(format!("{folder} is not a directory")),
        NoFolder::Unread(e) if e.kind() == io::ErrorKind::NotFound => {
            not_found(format!("folder not found: {folder}"))
        }
        NoFolder::Unread(e) => internal(format!("cannot read folder {folder}: {e}")),
        NoFolder::Silent => internal(format!("{folder} does not answer: is its drive connected?")),
        NoFolder::NotUtf8 => internal(format!("the path of {folder} is not valid UTF-8")),
    }
}

fn validate_limit(limit: Option<u32>) -> Result<usize, RpcError> {
    let limit = limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(bad_request(format!("limit must be 1-{MAX_LIMIT}")));
    }
    Ok(limit as usize)
}

fn to_proto_path(rel: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => parts.push(seg.to_str()?),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

pub(crate) async fn read(
    app: &Arc<App>,
    project: ProjectId,
    path: &str,
    part: Part,
) -> Result<FileRead, RpcError> {
    let allowed = reach::allowed(app, project, path).await?;
    let (never, looking) = (reach::never(app)?, app.far.looking.clone());
    let read = tokio::task::spawn_blocking(move || {
        let folder = allowed.folder.clone();
        let read = move |_| pieces::read(&allowed.find(&never)?, &part);
        let read = looking.run(&folder, FOLDER_WAIT, read);
        read.unwrap_or(Err(NoFile::Silent))
    });
    Ok(read.await.map_err(internal)??)
}

pub(crate) async fn save(
    app: &Arc<App>,
    project: ProjectId,
    path: &str,
    (by, upload): (Owner, UploadId),
    mark: String,
) -> Result<String, RpcError> {
    let new = (app.uploads).whole(&by, std::slice::from_ref(&upload), pieces::MAX_SAVED);
    if !matches!(&new, Err(e) if e.code == ErrorCode::NoUpload) {
        app.uploads.remove(&by, [upload]);
    }
    let new = new?.concat();
    let allowed = reach::allowed(app, project, path).await?;
    let (never, app) = (reach::never(app)?, app.clone());
    let save = tokio::task::spawn_blocking(move || {
        let folder = allowed.folder.clone();
        let find = move |_| {
            let found = allowed.find(&never)?;
            let at = found.folder.metadata()?;
            Ok((PathBuf::from(format!("{}-{}", at.dev(), at.ino())), found))
        };
        let found = app.far.looking.run(&folder, FOLDER_WAIT, find);
        let (one_at_a_time, found) = found.unwrap_or(Err(NoFile::Silent))?;
        let save = move |is_late: Arc<_>| pieces::save(&found, &new, &mark, &is_late);
        let saved = app.far.saving.run(&one_at_a_time, SAVE_WAIT, save);
        saved.unwrap_or(Err(NoFile::Silent))
    });
    Ok(save.await.map_err(internal)??)
}

struct PreparedQuery {
    lower: String,
    slash_lower: String,
    chars: Vec<char>,
}

impl PreparedQuery {
    fn new(query: &str) -> Self {
        let lower = query.to_lowercase();
        let slash_lower = format!("/{lower}");
        let chars = lower.chars().collect();
        Self {
            lower,
            slash_lower,
            chars,
        }
    }
}

fn rank_prepared(path: &str, q: &PreparedQuery) -> Option<(u8, usize)> {
    if q.lower.is_empty() {
        return Some((0, 0));
    }
    let lower = path.to_lowercase();
    let basename = lower.rsplit('/').next().unwrap_or(&lower);
    if lower == q.lower {
        return Some((0, 0));
    }
    if basename == q.lower {
        return Some((0, 1));
    }
    if basename.starts_with(&q.lower) {
        return Some((1, 0));
    }
    if lower.starts_with(&q.lower) {
        return Some((2, 0));
    }
    if lower.contains(&q.slash_lower) {
        return Some((3, 0));
    }
    if basename.contains(&q.lower) {
        return Some((4, 0));
    }
    if lower.contains(&q.lower) {
        return Some((5, 0));
    }
    if let Some(span) = subsequence_span(basename, &q.chars) {
        return Some((6, span));
    }
    subsequence_span(&lower, &q.chars).map(|span| (7, span))
}

fn subsequence_span(haystack: &str, needle: &[char]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    let mut ni = 0;
    let mut end_byte = None;
    for (byte_idx, ch) in haystack.char_indices() {
        if ch == needle[ni] {
            ni += 1;
            if ni == needle.len() {
                end_byte = Some(byte_idx + ch.len_utf8());
                break;
            }
        }
    }
    let end_byte = end_byte?;
    let mut ni = needle.len();
    for (span, ch) in haystack[..end_byte].chars().rev().enumerate() {
        if ch == needle[ni - 1] {
            ni -= 1;
            if ni == 0 {
                return Some(span);
            }
        }
    }
    unreachable!("forward scan proved needle is a subsequence of haystack[..end_byte]")
}

struct Match {
    rank: (u8, usize),
    shown: String,
    root: usize,
}

#[derive(Default)]
struct DirCap {
    counts: HashMap<PathBuf, usize>,
    truncated: bool,
}

fn walk_files_bounded(
    roots: &[Root],
    query: &str,
    limit: usize,
    max_entries: usize,
    max_duration: Duration,
) -> ProjectFiles {
    let prepared = PreparedQuery::new(query);
    let start = Instant::now();
    let mut visited = 0usize;
    let mut walk_truncated = false;
    let mut matches: Vec<Match> = Vec::new();
    let per_dir_cap = MAX_DIR_ENTRIES.min((max_entries / 2).max(1));
    let dir_cap = Arc::new(Mutex::new(DirCap::default()));

    let walk = |root: usize| (root, entries_of(roots, root, per_dir_cap, dir_cap.clone()));
    let mut turns: VecDeque<_> = (0..roots.len()).map(walk).collect();
    'walk: while let Some((root, mut entries)) = turns.pop_front() {
        for _ in 0..ENTRIES_A_TURN {
            let Some(result) = entries.next() else {
                continue 'walk;
            };
            if visited >= max_entries
                || (visited.is_multiple_of(ENTRIES_A_TURN) && start.elapsed() >= max_duration)
            {
                walk_truncated = true;
                break 'walk;
            }
            visited += 1;
            let entry = result.ok();
            if let Some(shown) = entry.and_then(|entry| shown_file(&roots[root], &entry))
                && let Some(rank) = rank_prepared(&shown, &prepared)
            {
                matches.push(Match { rank, shown, root });
            }
        }
        turns.push_back((root, entries));
    }

    if dir_cap
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .truncated
    {
        walk_truncated = true;
    }

    best(roots, matches, limit, walk_truncated)
}

fn entries_of(
    roots: &[Root],
    root: usize,
    per_dir_cap: usize,
    dir_cap: Arc<Mutex<DirCap>>,
) -> impl Iterator<Item = Result<DirEntry, ignore::Error>> + use<> {
    let others = roots.iter().enumerate().filter(|(i, _)| *i != root);
    let others: Vec<PathBuf> = others
        .map(|(_, other)| PathBuf::from(&other.folder))
        .collect();
    let mut builder = WalkBuilder::new(&roots[root].folder);
    builder
        .hidden(false)
        .follow_links(false)
        .git_ignore(true)
        .git_exclude(true)
        .git_global(true)
        .require_git(false)
        .ignore(false)
        .parents(true)
        .sort_by_file_name(std::cmp::Ord::cmp)
        .filter_entry(move |entry| {
            if entry.depth() == 0 {
                return true;
            }
            if entry.file_name() == OsStr::new(".git") {
                return false;
            }
            let is_dir = entry.file_type().is_some_and(|kind| kind.is_dir());
            if is_dir && others.iter().any(|other| other == entry.path()) {
                return false;
            }
            if let Some(parent) = entry.path().parent() {
                let mut state = dir_cap
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let count = state.counts.entry(parent.to_path_buf()).or_insert(0);
                if *count >= per_dir_cap {
                    state.truncated = true;
                    return false;
                }
                *count += 1;
            }
            true
        });
    let is_itself = |entry: &Result<DirEntry, _>| entry.as_ref().is_ok_and(|e| e.depth() == 0);
    builder.build().filter(move |entry| !is_itself(entry))
}

fn shown_file(root: &Root, entry: &DirEntry) -> Option<String> {
    let kind = entry.file_type()?;
    if kind.is_symlink() || !kind.is_file() {
        return None;
    }
    let path = to_proto_path(entry.path().strip_prefix(&root.folder).ok()?)?;
    Some(match &root.shown_as {
        Some(name) => format!("{name}/{path}"),
        None => path,
    })
}

fn best(
    roots: &[Root],
    mut matches: Vec<Match>,
    limit: usize,
    walk_truncated: bool,
) -> ProjectFiles {
    matches.sort_unstable_by(|a, b| {
        (a.rank.cmp(&b.rank))
            .then_with(|| a.shown.cmp(&b.shown))
            .then(a.root.cmp(&b.root))
    });
    let truncated = walk_truncated || matches.len() > limit;
    matches.truncate(limit);
    let whole = |found: &Match| {
        let root = &roots[found.root];
        let inside = found.shown.strip_prefix(root.shown_as.as_ref()?)?;
        Some(format!("{}{inside}", root.folder.trim_end_matches('/')))
    };
    let paths = (0..).zip(&matches);
    let paths = paths.filter_map(|(i, found)| Some((i, whole(found)?)));
    ProjectFiles {
        paths: paths.collect(),
        files: matches.into_iter().map(|found| found.shown).collect(),
        truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Store;
    use clerse_protocol::ErrorCode;
    use std::fs;

    fn filter_and_sort(paths: Vec<String>, query: &str, limit: usize) -> ProjectFiles {
        let prepared = PreparedQuery::new(query);
        let ranked = (paths.into_iter())
            .filter_map(|shown| {
                let rank = rank_prepared(&shown, &prepared)?;
                Some(Match {
                    rank,
                    shown,
                    root: 0,
                })
            })
            .collect();
        best(&only(Path::new("/w")), ranked, limit, false)
    }

    fn only(root: &Path) -> Vec<Root> {
        Root::all(&[root.to_str().unwrap().to_owned()])
    }

    fn paths(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn to_proto_path_normalises_components_and_rejects_traversal() {
        let nested = Path::new("crates")
            .join("clerse-ui")
            .join("src")
            .join("lib.rs");
        assert_eq!(
            to_proto_path(&nested).as_deref(),
            Some("crates/clerse-ui/src/lib.rs")
        );
        assert_eq!(
            to_proto_path(Path::new("./src/main.rs")).as_deref(),
            Some("src/main.rs")
        );
        assert_eq!(to_proto_path(Path::new("")), None);
        assert_eq!(to_proto_path(Path::new(".")), None);
        assert_eq!(to_proto_path(Path::new("../escape.rs")), None);
        assert_eq!(to_proto_path(Path::new("/abs/path.rs")), None);
    }

    #[test]
    fn empty_query_returns_all_sorted_by_path_and_sets_truncated_on_limit() {
        let input = paths(&["src/z.rs", "README.md", "src/a.rs", "Cargo.toml"]);
        let all = filter_and_sort(input.clone(), "", 10);
        assert_eq!(
            all,
            ProjectFiles {
                files: paths(&["Cargo.toml", "README.md", "src/a.rs", "src/z.rs"]),
                truncated: false,
                ..Default::default()
            }
        );

        let exact = filter_and_sort(input.clone(), "", 4);
        assert!(!exact.truncated);

        let capped = filter_and_sort(input, "", 2);
        assert_eq!(
            capped,
            ProjectFiles {
                files: paths(&["Cargo.toml", "README.md"]),
                truncated: true,
                ..Default::default()
            }
        );
    }

    #[test]
    fn matching_ranks_by_tier_then_span_then_path_case_insensitively() {
        let input = paths(&[
            "docs/my_input_notes/readme.md",
            "crates/ui/src/my_input.rs",
            "crates/input_pkg/src/mod.rs",
            "input_tools/helper.rs",
            "crates/ui/src/input_box.rs",
            "crates/ui/src/Input",
            "input",
            "crates/ui/src/in_x_p_u_t.rs",
            "i_dir/n_dir/p_dir/u_dir/t.rs",
            "crates/ui/src/unrelated.rs",
        ]);

        let out = filter_and_sort(input, "INPUT", 20);
        assert!(!out.truncated);
        assert_eq!(
            out.files,
            paths(&[
                "input",
                "crates/ui/src/Input",
                "crates/ui/src/input_box.rs",
                "input_tools/helper.rs",
                "crates/input_pkg/src/mod.rs",
                "crates/ui/src/my_input.rs",
                "docs/my_input_notes/readme.md",
                "crates/ui/src/in_x_p_u_t.rs",
                "i_dir/n_dir/p_dir/u_dir/t.rs",
            ])
        );
    }

    #[test]
    fn subsequence_matching_prefers_tighter_span_and_handles_unicode() {
        let input = paths(&["src/a_xxxxx_b_c.rs", "src/a_xxx_a_b_c.rs", "src/a_b_c.rs"]);
        let out = filter_and_sort(input, "abc", 10);
        assert_eq!(
            out.files,
            paths(&["src/a_b_c.rs", "src/a_xxx_a_b_c.rs", "src/a_xxxxx_b_c.rs"])
        );

        let uni = filter_and_sort(paths(&["docs/café_notes.md", "docs/other.md"]), "cfn", 10);
        assert_eq!(uni.files, paths(&["docs/café_notes.md"]));
    }

    fn write_file(root: &Path, rel: &str, body: &str) {
        let p = root.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, body).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn walker_respects_gitignore_excludes_git_and_does_not_follow_or_list_symlinks() {
        let workspace = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let root = workspace.path();

        write_file(outside.path(), "secret.txt", "outside secret");
        write_file(outside.path(), "nested/escape.rs", "escaped");

        write_file(root, ".git/HEAD", "ref: refs/heads/main\n");
        write_file(root, ".git/config", "[core]\n");
        write_file(root, ".git/info/exclude", "!*\n*.localonly\n");

        write_file(
            root,
            ".gitignore",
            "*.gen\nignored_dir/\n/rootonly\nweb/dist/\n",
        );
        write_file(root, "sub/.gitignore", "nested_ignored/\n*.skip\n");

        write_file(root, "README.md", "# Demo\n");
        write_file(root, ".github/workflows/ci.yml", "name: ci\n");
        write_file(root, "src/main.rs", "fn main() {}\n");
        write_file(root, "sub/keep.rs", "pub fn ok() {}\n");
        write_file(root, "sub/rootonly", "not at root, keep");
        write_file(root, "other/web/dist/app.js", "not root web/dist, keep");

        write_file(root, "generated.gen", "ignore me");
        write_file(root, "sub/deep/x.gen", "ignore root glob at depth 2");
        write_file(root, "rootonly", "ignore root-anchored file");
        write_file(root, "web/dist/bundle.js", "ignore path-anchored dir");
        write_file(root, "ignored_dir/inside.rs", "ignore dir");
        write_file(root, "sub/nested_ignored/deep.rs", "ignore nested dir");
        write_file(root, "sub/drop.skip", "ignore nested file");
        write_file(root, "private.localonly", "ignored by .git/info/exclude");

        std::os::unix::fs::symlink(
            outside.path().join("secret.txt"),
            root.join("link_file.txt"),
        )
        .unwrap();
        std::os::unix::fs::symlink(outside.path(), root.join("link_dir")).unwrap();

        let db_dir = tempfile::tempdir().unwrap();
        let store = Store::open(&db_dir.path().join("clerse.db")).unwrap();
        let proj = store.add_project(root.to_str().unwrap(), "demo").unwrap();
        let app = App::for_test(store);

        let all = list(&app, proj.id, None, String::new(), None)
            .await
            .unwrap();
        assert!(!all.truncated);
        assert_eq!(
            all.files,
            paths(&[
                ".github/workflows/ci.yml",
                ".gitignore",
                "README.md",
                "other/web/dist/app.js",
                "src/main.rs",
                "sub/.gitignore",
                "sub/keep.rs",
                "sub/rootonly",
            ])
        );

        let limited = list(&app, proj.id, None, ".rs".into(), Some(1))
            .await
            .unwrap();
        assert_eq!(
            limited,
            ProjectFiles {
                files: paths(&["src/main.rs"]),
                truncated: true,
                ..Default::default()
            }
        );

        let capped = walk_files_bounded(&only(root), "", 50, 2, MAX_WALK_DURATION);
        assert!(capped.truncated, "entry cap must mark truncated");
        assert!(capped.files.len() <= 2);

        let timed_out = walk_files_bounded(&only(root), "", 50, MAX_WALK_ENTRIES, Duration::ZERO);
        assert!(timed_out.truncated, "zero time budget must mark truncated");
    }

    #[tokio::test]
    async fn list_returns_typed_errors_for_unknown_project_bad_limit_and_missing_folder() {
        let db_dir = tempfile::tempdir().unwrap();
        let store = Store::open(&db_dir.path().join("clerse.db")).unwrap();
        let gone_dir = tempfile::tempdir().unwrap();
        let gone_path = gone_dir.path().to_path_buf();
        let proj = store
            .add_project(gone_path.to_str().unwrap(), "gone")
            .unwrap();
        drop(gone_dir);

        let app = App::for_test(store);

        let err = list(&app, 9999, None, String::new(), None)
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound);

        let err = list(&app, proj.id, None, String::new(), Some(0))
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest);

        let err = list(&app, proj.id, None, String::new(), Some(MAX_LIMIT + 1))
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest);

        let err = list(&app, proj.id, None, String::new(), None)
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound);
    }

    #[test]
    fn breadth_first_walk_does_not_starve_src_under_entry_cap() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path();

        for i in 0..20 {
            write_file(root, &format!("aaa/sub/deep/f{i:02}.txt"), "x");
        }
        write_file(root, "src/main.rs", "fn main() {}\n");

        let out = walk_files_bounded(&only(root), "main.rs", 50, 12, MAX_WALK_DURATION);
        assert!(out.truncated);
        assert_eq!(out.files, paths(&["src/main.rs"]));
    }

    #[test]
    fn two_repos_share_one_count_and_the_first_goes_first() {
        let workspace = tempfile::tempdir().unwrap();
        let folder = |name: &str| workspace.path().join(name).to_str().unwrap().to_owned();
        let roots = Root::all(&[folder("b"), folder("a")]);
        for name in ["a", "b"] {
            for i in 0..300 {
                let file = format!("{name}/{}/{i:03}", i / 150);
                write_file(workspace.path(), &file, "");
            }
        }
        let walked = |most: usize| {
            let found = walk_files_bounded(&roots, "", 1_000, most, Duration::MAX);
            let of_a = found.paths.len();
            (found.files.len() - of_a, of_a, found.truncated)
        };
        assert_eq!(walked(604), (300, 300, false));
        assert_eq!(walked(400), (254, 143, true), "folders count too");
    }
}
