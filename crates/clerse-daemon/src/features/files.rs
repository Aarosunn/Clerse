//! Workspace file listing for composer `@file` completion (`project.files`).
//!
//! Walks a project's folder off the socket's async task (`spawn_blocking`) using ripgrep's
//! `ignore` walker so `.gitignore`, `.git/info/exclude`, and global gitignore rules are honored
//! while `.git/` is never entered and symlinks are never followed or listed. Walks are bounded
//! by both entry count and wall-clock time so large directories cannot stall the daemon.

use crate::App;
use crate::drivers::claude::{bad_request, internal, not_found};
use clerse_protocol::{ProjectFiles, ProjectId, RpcError};
use ignore::WalkBuilder;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Default number of matching paths returned when the client omits `limit`.
pub(crate) const DEFAULT_LIMIT: u32 = 50;
/// Maximum accepted `limit` (keeps responses bounded for completion popups).
pub(crate) const MAX_LIMIT: u32 = 500;
/// Maximum filesystem entries inspected in a single walk before marking `truncated: true`.
const MAX_WALK_ENTRIES: usize = 20_000;
/// Maximum entries inspected inside any single directory so one huge unignored directory cannot
/// exhaust `MAX_WALK_ENTRIES` before sibling directories like `src/` are reached.
const MAX_DIR_ENTRIES: usize = 2_000;
/// Wall-clock budget for a single walk before marking `truncated: true`.
const MAX_WALK_DURATION: Duration = Duration::from_millis(2_000);
/// Check the wall clock every N entries to avoid syscall overhead on every entry.
const TIME_CHECK_INTERVAL: usize = 256;

/// `project.files`: list workspace file paths matching `query`, sorted by match quality then
/// path. Runs the directory walk on Tokio's blocking pool so the socket task stays responsive.
pub(crate) async fn list(
    app: &Arc<App>,
    project_id: ProjectId,
    query: String,
    limit: Option<u32>,
) -> Result<ProjectFiles, RpcError> {
    let limit = validate_limit(limit)?;
    let project = app
        .store
        .get_project(project_id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no project {project_id}")))?;
    let root = PathBuf::from(project.path);
    tokio::task::spawn_blocking(move || {
        walk_files_bounded(&root, &query, limit, MAX_WALK_ENTRIES, MAX_WALK_DURATION)
    })
    .await
    .map_err(|e| internal(format!("project.files worker failed: {e}")))?
}

fn validate_limit(limit: Option<u32>) -> Result<usize, RpcError> {
    let limit = limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(bad_request(format!("limit must be 1-{MAX_LIMIT}")));
    }
    Ok(limit as usize)
}

/// Convert a relative OS path to a `/`-separated protocol path, rejecting any non-normal
/// components (`..`, root, prefix) or non-UTF-8 segments.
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

/// Precomputed lowercase forms of a query so per-file ranking avoids repeated allocations.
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

/// Deterministic match quality: lower `(tier, span)` ranks higher; ties break by path ascending.
///
/// Tiers (all case-insensitive):
/// - `0`: exact full path (`span = 0`) or exact basename (`span = 1`)
/// - `1`: basename prefix (`basename.starts_with(q)`)
/// - `2`: full path prefix (`path.starts_with(q)`)
/// - `3`: path segment prefix (`path` contains `/{q}`)
/// - `4`: basename substring (`basename.contains(q)`)
/// - `5`: full path substring (`path.contains(q)`)
/// - `6`: basename fuzzy subsequence (chars of `q` in order; `span` = tightest char span)
/// - `7`: full path fuzzy subsequence (chars of `q` in order; `span` = tightest char span)
///
/// An empty query matches every path with `(0, 0)`, sorting purely by path ascending.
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

/// If every char in `needle` appears in `haystack` in order, returns the char span
/// (`end_char_idx - start_char_idx`) of the tightest window ending at the earliest full match.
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

/// Filter, rank, sort, and truncate an in-memory list of `/`-separated paths.
#[cfg(test)]
pub(crate) fn filter_and_sort(
    paths: impl IntoIterator<Item = String>,
    query: &str,
    limit: usize,
) -> ProjectFiles {
    let prepared = PreparedQuery::new(query);
    let mut ranked: Vec<((u8, usize), String)> = paths
        .into_iter()
        .filter_map(|p| rank_prepared(&p, &prepared).map(|r| (r, p)))
        .collect();
    ranked.sort_unstable_by(|(ra, pa), (rb, pb)| ra.cmp(rb).then_with(|| pa.cmp(pb)));
    let truncated = ranked.len() > limit;
    ranked.truncate(limit);
    ProjectFiles {
        files: ranked.into_iter().map(|(_, p)| p).collect(),
        truncated,
    }
}

fn walk_files_bounded(
    root: &Path,
    query: &str,
    limit: usize,
    max_entries: usize,
    max_duration: Duration,
) -> Result<ProjectFiles, RpcError> {
    match std::fs::metadata(root) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Err(not_found(format!(
                "project folder is not a directory: {}",
                root.display()
            )));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(not_found(format!(
                "project folder not found: {}",
                root.display()
            )));
        }
        Err(e) => {
            return Err(internal(format!(
                "cannot read project folder {}: {e}",
                root.display()
            )));
        }
    }

    let prepared = PreparedQuery::new(query);
    let start = Instant::now();
    let mut visited = 0usize;
    let mut walk_truncated = false;
    let mut matches: Vec<((u8, usize), String)> = Vec::new();
    let per_dir_cap = MAX_DIR_ENTRIES.min((max_entries / 2).max(1));

    // One WalkBuilder for the whole tree so global git config/excludes and ancestor .gitignore
    // files are parsed once. A per-directory entry cap keeps a single oversized directory from
    // exhausting `max_entries` before sibling directories like `src/` are reached.
    struct DirCap {
        counts: HashMap<PathBuf, usize>,
        truncated: bool,
    }
    let dir_cap = Arc::new(Mutex::new(DirCap {
        counts: HashMap::new(),
        truncated: false,
    }));
    let dir_cap_filter = dir_cap.clone();

    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(false)
        .follow_links(false)
        .git_ignore(true)
        .git_exclude(true)
        .git_global(true)
        .require_git(false)
        .ignore(false)
        .parents(true)
        .sort_by_file_name(|a, b| a.cmp(b))
        .filter_entry(move |entry| {
            if entry.depth() == 0 {
                return true;
            }
            if entry.file_name() == OsStr::new(".git") {
                return false;
            }
            if let Some(parent) = entry.path().parent() {
                let mut state = dir_cap_filter.lock().unwrap_or_else(|e| e.into_inner());
                let count = state.counts.entry(parent.to_path_buf()).or_insert(0);
                if *count >= per_dir_cap {
                    state.truncated = true;
                    return false;
                }
                *count += 1;
            }
            true
        });

    for result in builder.build() {
        if let Ok(ref entry) = result
            && entry.depth() == 0
        {
            continue;
        }
        if visited >= max_entries
            || max_duration.is_zero()
            || (visited > 0
                && visited.is_multiple_of(TIME_CHECK_INTERVAL)
                && start.elapsed() >= max_duration)
        {
            walk_truncated = true;
            break;
        }
        visited += 1;

        let Ok(entry) = result else {
            continue;
        };
        let Some(ft) = entry.file_type() else {
            continue;
        };
        // Regular files only; never follow or list symlinks.
        if ft.is_symlink() || !ft.is_file() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else {
            continue;
        };
        let Some(path) = to_proto_path(rel) else {
            continue;
        };
        if let Some(rank) = rank_prepared(&path, &prepared) {
            matches.push((rank, path));
        }
    }

    if dir_cap.lock().unwrap_or_else(|e| e.into_inner()).truncated {
        walk_truncated = true;
    }

    matches.sort_unstable_by(|(ra, pa), (rb, pb)| ra.cmp(rb).then_with(|| pa.cmp(pb)));
    let truncated = walk_truncated || matches.len() > limit;
    matches.truncate(limit);
    Ok(ProjectFiles {
        files: matches.into_iter().map(|(_, p)| p).collect(),
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Store;
    use clerse_protocol::ErrorCode;
    use std::fs;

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
            }
        );
    }

    #[test]
    fn matching_ranks_by_tier_then_span_then_path_case_insensitively() {
        let input = paths(&[
            "docs/my_input_notes/readme.md", // tier 5: path substring
            "crates/ui/src/my_input.rs",     // tier 4: basename substring
            "crates/input_pkg/src/mod.rs",   // tier 3: segment prefix (`/input`)
            "input_tools/helper.rs",         // tier 2: path prefix
            "crates/ui/src/input_box.rs",    // tier 1: basename prefix
            "crates/ui/src/Input",           // tier 0 (exact basename, case-insensitive)
            "input",                         // tier 0 (exact full path)
            "crates/ui/src/in_x_p_u_t.rs",   // tier 6: basename subsequence
            "i_dir/n_dir/p_dir/u_dir/t.rs",  // tier 7: path subsequence
            "crates/ui/src/unrelated.rs",    // non-match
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
        let input = paths(&[
            "src/a_xxxxx_b_c.rs", // span 10 (a..c)
            "src/a_xxx_a_b_c.rs", // tightened span 4 (second a..c)
            "src/a_b_c.rs", // span 4; tie breaks by path ("src/a_b_c.rs" < "src/a_xxx_a_b_c.rs")
        ]);
        let out = filter_and_sort(input, "abc", 10);
        assert_eq!(
            out.files,
            paths(&["src/a_b_c.rs", "src/a_xxx_a_b_c.rs", "src/a_xxxxx_b_c.rs"])
        );

        // Unicode-safe matching (multi-byte chars).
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

        // Outside files that symlinks point to (must never appear).
        write_file(outside.path(), "secret.txt", "outside secret");
        write_file(outside.path(), "nested/escape.rs", "escaped");

        // .git directory with HEAD, config, and .git/info/exclude.
        write_file(root, ".git/HEAD", "ref: refs/heads/main\n");
        write_file(root, ".git/config", "[core]\n");
        write_file(root, ".git/info/exclude", "*.localonly\n");

        // Root and nested .gitignore (including root-anchored `/rootonly`, path-anchored
        // `web/dist/`, and root glob `*.gen` matched at depth >= 2).
        write_file(
            root,
            ".gitignore",
            "*.gen\nignored_dir/\n/rootonly\nweb/dist/\n",
        );
        write_file(root, "sub/.gitignore", "nested_ignored/\n*.skip\n");

        // Normal files (including dotfiles outside .git, and non-matching paths for root-anchored
        // rules: `sub/rootonly` and `other/web/dist/app.js` must stay visible).
        write_file(root, "README.md", "# Demo\n");
        write_file(root, ".github/workflows/ci.yml", "name: ci\n");
        write_file(root, "src/main.rs", "fn main() {}\n");
        write_file(root, "sub/keep.rs", "pub fn ok() {}\n");
        write_file(root, "sub/rootonly", "not at root, keep");
        write_file(root, "other/web/dist/app.js", "not root web/dist, keep");

        // Ignored files & directories.
        write_file(root, "generated.gen", "ignore me");
        write_file(root, "sub/deep/x.gen", "ignore root glob at depth 2");
        write_file(root, "rootonly", "ignore root-anchored file");
        write_file(root, "web/dist/bundle.js", "ignore path-anchored dir");
        write_file(root, "ignored_dir/inside.rs", "ignore dir");
        write_file(root, "sub/nested_ignored/deep.rs", "ignore nested dir");
        write_file(root, "sub/drop.skip", "ignore nested file");
        write_file(root, "private.localonly", "ignored by .git/info/exclude");

        // Symlinks pointing outside (both file and directory).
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

        let all = list(&app, proj.id, String::new(), None).await.unwrap();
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

        // Filtered query + limit/truncated.
        let limited = list(&app, proj.id, ".rs".into(), Some(1)).await.unwrap();
        assert_eq!(
            limited,
            ProjectFiles {
                files: paths(&["src/main.rs"]),
                truncated: true,
            }
        );

        // Walk entry cap triggers truncated: true.
        let capped = walk_files_bounded(root, "", 50, 2, MAX_WALK_DURATION).unwrap();
        assert!(capped.truncated, "entry cap must mark truncated");
        assert!(capped.files.len() <= 2);

        // Time budget exhaustion triggers truncated: true.
        let timed_out = walk_files_bounded(root, "", 50, MAX_WALK_ENTRIES, Duration::ZERO).unwrap();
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
        // Drop the TempDir so the project folder no longer exists on disk.
        drop(gone_dir);

        let app = App::for_test(store);

        let err = list(&app, 9999, String::new(), None).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound);

        let err = list(&app, proj.id, String::new(), Some(0))
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest);

        let err = list(&app, proj.id, String::new(), Some(MAX_LIMIT + 1))
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest);

        let err = list(&app, proj.id, String::new(), None).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound);
    }

    #[test]
    fn breadth_first_walk_does_not_starve_src_under_entry_cap() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path();

        // Alphabetically early deep subtree `aaa/` has more entries than the walk cap.
        for i in 0..20 {
            write_file(root, &format!("aaa/sub/deep/f{i:02}.txt"), "x");
        }
        write_file(root, "src/main.rs", "fn main() {}\n");

        // With an uncapped depth-first walk, `aaa/sub/deep/` consumes all 12 entries and starves
        // `src/main.rs`. The per-directory entry cap bounds `aaa/sub/deep/` so the single walker
        // still reaches `src/main.rs` before the overall cap hits.
        let out = walk_files_bounded(root, "main.rs", 50, 12, MAX_WALK_DURATION).unwrap();
        assert!(out.truncated);
        assert_eq!(out.files, paths(&["src/main.rs"]));
    }
}
