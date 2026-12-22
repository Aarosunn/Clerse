//! `/clear` transcript retention sweep and deletion safety (C21d, ADR 0015).
//!
//! When a chat or branch window is cleared, its replaced CLI session(s) are recorded in the
//! `replaced_sessions` table and kept on disk for a **7-day retention window**
//! so branches or side questions from pre-clear nodes can still `--resume` the old session.
//!
//! At daemon startup and hourly thereafter, [`sweep_replaced_sessions`] unlinks transcripts whose
//! retention window has elapsed — ONLY when every deletion safety check passes:
//! 1. Root is `$CLERSE_TRANSCRIPTS_DIR`, else Claude Code's own projects directory
//!    (`<home>/.claude/projects`, resolved via `directories::BaseDirs`, never a hard-coded
//!    separator).
//! 2. The file name is strictly `<uuid>.jsonl` where `<uuid>` parses as a 128-bit RFC 4122 UUID
//!    and re-formats identically to the recorded `session_id` (no globbing, no path separators).
//! 3. The `cwd` key is a single normal path component matching Claude Code CLI's project key rule
//!    (see [`cwd_key`]), and `canonicalize(<root>/<key>) == canonicalize(<root>).join(<key>)`.
//! 4. Neither `<root>`, `<root>/<key>`, nor `<root>/<key>/<uuid>.jsonl` is a symlink
//!    (`symlink_metadata`); the target is a regular file (never a directory).
//! 5. Retention has elapsed (`replaced_at + 7 days <= now`).
//! 6. The session id is NOT the current session of any visible window in the store.
//!
//! Anything that fails any check is logged to stderr and kept untouched. Rows whose file was
//! deleted or is already gone are removed from `replaced_sessions`.

use crate::App;
use crate::data::store::{ReplacedSession, Store, now_ms};
use crate::errors::{internal, not_found};
use crate::execution::start::not_hidden;
use crate::features::agents::refuse_agents_chat;
use crate::features::mode;
use clerse_protocol::{ChatCleared, Driver, ErrorCode, Event, Node, NodeId, NodeStatus, RpcError};
use std::collections::HashSet;
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Environment override for the Claude transcripts root (default: `<home>/.claude/projects`).
/// Every `/clear` and sweep test sets this to a temporary directory.
pub const TRANSCRIPTS_DIR_ENV: &str = "CLERSE_TRANSCRIPTS_DIR";

/// 7-day retention window before a replaced session's CLI JSONL transcript is unlinked.
pub const RETENTION_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// Interval between background sweeps after the initial startup sweep.
pub(crate) const SWEEP_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// Resolve the Claude Code transcripts root: `$CLERSE_TRANSCRIPTS_DIR` when set and non-empty,
/// otherwise `<home>/.claude/projects` via the `directories` crate (no hard-coded separators).
pub fn transcripts_dir() -> PathBuf {
    if let Some(p) = std::env::var_os(TRANSCRIPTS_DIR_ENV)
        && !p.is_empty()
    {
        return PathBuf::from(p);
    }
    directories::BaseDirs::new()
        .map(|d| d.home_dir().join(".claude").join("projects"))
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(|h| PathBuf::from(h).join(".claude").join("projects"))
                .unwrap_or_else(|| PathBuf::from(".claude").join("projects"))
        })
}

/// Convert a project working directory path into Claude Code CLI's project directory key under
/// `~/.claude/projects/<key>/`.
///
/// Rule: every character that is not ASCII alphanumeric (`[A-Za-z0-9]`) is replaced with `'-'`.
///
/// Source: verified against recorded real CLI 2.1.339 fixtures (`dev/fixtures/claude/session_clear.ndjson`
/// and `dev/fixtures/claude/session_fresh.ndjson`: `"cwd": "/tmp/clerse-fixture-proj"` ->
/// `"memory_paths": {"auto": "/home/user/.claude/projects/-tmp-clerse-fixture-proj/memory/"}`),
/// `dev/fixtures/claude/README.md`, and `crates/clerse-daemon/tests/real/captures.rs::transcripts`.
pub(crate) fn cwd_key(cwd: &str) -> String {
    cwd.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// Parse `s` strictly as a canonical lowercase RFC 4122 hyphenated UUID (`8-4-4-4-12` hex
/// digits), decode it into 16 bytes, re-format it, and return it ONLY if the re-formatted string
/// matches `s` byte-for-byte. Rejects globs, path separators, suffixes, uppercase, and arbitrary
/// strings.
pub(crate) fn parse_canonical_uuid(s: &str) -> Option<String> {
    let b = s.as_bytes();
    if b.len() != 36 {
        return None;
    }
    if b[8] != b'-' || b[13] != b'-' || b[18] != b'-' || b[23] != b'-' {
        return None;
    }
    let hex_val = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            _ => None,
        }
    };
    let mut bytes = [0u8; 16];
    let mut out_idx = 0usize;
    let mut i = 0usize;
    while i < 36 {
        if matches!(i, 8 | 13 | 18 | 23) {
            i += 1;
            continue;
        }
        let hi = hex_val(b[i])?;
        let lo = hex_val(b[i + 1])?;
        bytes[out_idx] = (hi << 4) | lo;
        out_idx += 1;
        i += 2;
    }
    let formatted = format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    );
    (formatted == s).then_some(formatted)
}

/// Outcome of attempting to unlink one transcript file under `root`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DeleteOutcome {
    Deleted,
    AlreadyGone,
    /// `<root>/<key>` directory does not exist (either never created/already cleaned, or newer
    /// CLI shortened a long cwd key with a hash suffix). Logged distinctly; row is still dropped.
    ParentMissing,
    Refused(&'static str),
}

/// Unlink `<root>/<key>/<session_id>.jsonl` ONLY when every path, UUID, canonical-parent,
/// symlink, and regular-file invariant holds. Anything else is logged and kept untouched.
pub(crate) fn delete_transcript_in(root: &Path, key: &str, session_id: &str) -> DeleteOutcome {
    let Some(canonical_uuid) = parse_canonical_uuid(session_id) else {
        eprintln!(
            "clerse-daemon: transcript sweep refused {session_id:?}: not a canonical UUID; kept"
        );
        return DeleteOutcome::Refused("invalid_uuid");
    };
    let expected_name = format!("{canonical_uuid}.jsonl");

    // `key` must be a single normal path component (never empty, `.`, `..`, or containing `/`/`\`).
    if key.is_empty() || key.contains(['/', '\\', '\0']) {
        eprintln!(
            "clerse-daemon: transcript sweep refused key {key:?} for {canonical_uuid}: invalid cwd key; kept"
        );
        return DeleteOutcome::Refused("invalid_cwd_key");
    }
    let key_components: Vec<Component<'_>> = Path::new(key).components().collect();
    if key_components.as_slice() != [Component::Normal(OsStr::new(key))] {
        eprintln!(
            "clerse-daemon: transcript sweep refused key {key:?} for {canonical_uuid}: non-normal cwd key; kept"
        );
        return DeleteOutcome::Refused("invalid_cwd_key");
    }

    // Root must exist and must not itself be a symlink.
    let root_meta = match std::fs::symlink_metadata(root) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return DeleteOutcome::AlreadyGone,
        Err(e) => {
            eprintln!(
                "clerse-daemon: transcript sweep could not stat root {}: {e}; kept",
                root.display()
            );
            return DeleteOutcome::Refused("root_stat_failed");
        }
    };
    if root_meta.file_type().is_symlink() || !root_meta.file_type().is_dir() {
        eprintln!(
            "clerse-daemon: transcript sweep refused root {}: not a regular directory; kept",
            root.display()
        );
        return DeleteOutcome::Refused("root_not_dir");
    }

    let parent = root.join(key);
    let parent_meta = match std::fs::symlink_metadata(&parent) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            // Newer CLIs shorten long cwd keys with a hash suffix; log distinctly so a cwd_key
            // mismatch is visible in logs rather than silently identical to a missing `.jsonl`.
            eprintln!(
                "clerse-daemon: transcript sweep parent dir missing for {canonical_uuid}: {} \
                 (already gone or cwd_key mismatch/shortened hash suffix); dropping row",
                parent.display()
            );
            return DeleteOutcome::ParentMissing;
        }
        Err(e) => {
            eprintln!(
                "clerse-daemon: transcript sweep could not stat parent {}: {e}; kept",
                parent.display()
            );
            return DeleteOutcome::Refused("parent_stat_failed");
        }
    };
    if parent_meta.file_type().is_symlink() {
        eprintln!(
            "clerse-daemon: transcript sweep refused symlinked parent dir {}; kept",
            parent.display()
        );
        return DeleteOutcome::Refused("symlinked_parent");
    }
    if !parent_meta.file_type().is_dir() {
        eprintln!(
            "clerse-daemon: transcript sweep refused non-directory parent {}; kept",
            parent.display()
        );
        return DeleteOutcome::Refused("parent_not_dir");
    }

    // Canonical parent dir must equal canonical `<root>/<key>` directly under canonical `<root>`.
    let canon_root = match std::fs::canonicalize(root) {
        Ok(p) => p,
        Err(e) => {
            eprintln!(
                "clerse-daemon: transcript sweep could not canonicalize root {}: {e}; kept",
                root.display()
            );
            return DeleteOutcome::Refused("canonicalize_failed");
        }
    };
    let canon_parent = match std::fs::canonicalize(&parent) {
        Ok(p) => p,
        Err(e) => {
            eprintln!(
                "clerse-daemon: transcript sweep could not canonicalize parent {}: {e}; kept",
                parent.display()
            );
            return DeleteOutcome::Refused("canonicalize_failed");
        }
    };
    let expected_parent = canon_root.join(key);
    if canon_parent != expected_parent || canon_parent.parent() != Some(canon_root.as_path()) {
        eprintln!(
            "clerse-daemon: transcript sweep refused mismatched canonical parent {} (expected {}); kept",
            canon_parent.display(),
            expected_parent.display()
        );
        return DeleteOutcome::Refused("wrong_parent");
    }

    let candidate = parent.join(&expected_name);
    if candidate.file_name().and_then(OsStr::to_str) != Some(expected_name.as_str()) {
        eprintln!(
            "clerse-daemon: transcript sweep refused mismatched file name {}; kept",
            candidate.display()
        );
        return DeleteOutcome::Refused("wrong_file_name");
    }

    // Never follow symlinks and never delete directories.
    let file_meta = match std::fs::symlink_metadata(&candidate) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return DeleteOutcome::AlreadyGone,
        Err(e) => {
            eprintln!(
                "clerse-daemon: transcript sweep could not stat {}: {e}; kept",
                candidate.display()
            );
            return DeleteOutcome::Refused("file_stat_failed");
        }
    };
    if file_meta.file_type().is_symlink() {
        eprintln!(
            "clerse-daemon: transcript sweep refused symlinked file {}; kept",
            candidate.display()
        );
        return DeleteOutcome::Refused("symlinked_file");
    }
    if !file_meta.file_type().is_file() {
        eprintln!(
            "clerse-daemon: transcript sweep refused non-regular file {}; kept",
            candidate.display()
        );
        return DeleteOutcome::Refused("not_regular_file");
    }

    match std::fs::remove_file(&candidate) {
        Ok(()) => DeleteOutcome::Deleted,
        Err(e) if e.kind() == ErrorKind::NotFound => DeleteOutcome::AlreadyGone,
        Err(e) => {
            eprintln!(
                "clerse-daemon: transcript sweep failed to remove {}: {e}; kept",
                candidate.display()
            );
            DeleteOutcome::Refused("unlink_failed")
        }
    }
}

/// Summary of one transcript retention sweep.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct SweepReport {
    pub deleted: usize,
    pub already_gone: usize,
    pub skipped_retention: usize,
    pub protected_current: usize,
    pub refused: usize,
}

/// Run one retention sweep over `replaced_sessions` at `now` (unix ms UTC). `root` is the
/// transcripts root of the CLI's default folder; the session of an account with its own folder is in
/// the `projects` of the one it had at the `/clear`. Sessions of other CLIs than Claude are left
/// alone: their files are theirs, and elsewhere. Removes rows whose transcript was deleted or was
/// already gone; keeps everything else.
pub(crate) fn sweep_replaced_sessions(store: &Store, root: &Path, now: i64) -> SweepReport {
    let mut report = SweepReport::default();
    let rows: Vec<ReplacedSession> = match store.list_replaced_sessions() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("clerse-daemon: transcript sweep could not list replaced_sessions: {e}");
            return report;
        }
    };
    if rows.is_empty() {
        return report;
    }
    let current = match store.current_window_sessions() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("clerse-daemon: transcript sweep could not read active window sessions: {e}");
            return report;
        }
    };
    for row in rows {
        if row.driver != Driver::Claude {
            continue;
        }
        if row.replaced_at.saturating_add(RETENTION_MS) > now {
            report.skipped_retention += 1;
            continue;
        }
        if current.contains(&row.session_id) {
            eprintln!(
                "clerse-daemon: transcript sweep kept current window session {}",
                row.session_id
            );
            report.protected_current += 1;
            continue;
        }
        let key = cwd_key(&row.cwd);
        let own = (row.config_dir.as_ref()).map(|d| Path::new(d).join("projects"));
        match delete_transcript_in(own.as_deref().unwrap_or(root), &key, &row.session_id) {
            DeleteOutcome::Deleted => {
                if let Err(e) = store.remove_replaced_session(row.id) {
                    eprintln!(
                        "clerse-daemon: transcript sweep could not remove handled row {}: {e}",
                        row.id
                    );
                }
                report.deleted += 1;
            }
            DeleteOutcome::AlreadyGone | DeleteOutcome::ParentMissing => {
                if let Err(e) = store.remove_replaced_session(row.id) {
                    eprintln!(
                        "clerse-daemon: transcript sweep could not remove gone row {}: {e}",
                        row.id
                    );
                }
                report.already_gone += 1;
            }
            DeleteOutcome::Refused(_) => {
                report.refused += 1;
            }
        }
    }
    report
}

/// Run a sweep immediately against `app`'s store and configured `transcripts_dir`.
pub(crate) fn sweep_now(app: &App) -> SweepReport {
    sweep_replaced_sessions(&app.store, &app.transcripts_dir, now_ms())
}

/// Keep only the contiguous tail of `chain` made in `epoch` (after the latest `/clear` boundary).
/// Ensures a cleared window (and any branch, fork, retry, btw, or resume-miss fallback made after
/// the clear) never resumes or re-injects pre-clear messages.
pub(crate) fn epoch_suffix(chain: &[Node], epoch: u32) -> Vec<Node> {
    let start = chain
        .iter()
        .rposition(|n| n.content.session_epoch != epoch)
        .map_or(0, |i| i + 1);
    chain[start..].to_vec()
}

/// `chat.clear` (ADR 0015): evict any idle live process for `node_id`'s window, bump its
/// `session_epoch`, record replaced sessions for the 7-day retention sweep, and emit
/// `Event::ChatCleared`. Refused with `busy` while a turn runs in that window. Idempotent no-op
/// (no epoch increment, no event) when the current epoch has no non-draft messages yet.
pub(crate) fn clear_window(app: &Arc<App>, node_id: NodeId) -> Result<ChatCleared, RpcError> {
    let node = app
        .store
        .get_node(node_id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no node {node_id}")))?;
    not_hidden(app, node_id)?;
    refuse_agents_chat(&node)?;
    let project = app
        .store
        .get_project(node.project_id)
        .map_err(internal)?
        .ok_or_else(|| internal("node's project is missing"))?;

    let _order = app.clear_changes();
    let head = mode::window_head(&app.store, node_id)?;
    if app.is_window_busy(head) {
        return Err(RpcError::new(
            ErrorCode::Busy,
            "cannot clear while a turn is running in this window",
        ));
    }
    // Replaced attempts too: they are cleared with the rest, and their sessions go.
    let nodes = app.store.window_nodes(head).map_err(internal)?;
    if nodes.iter().any(|n| n.status == NodeStatus::Streaming) {
        return Err(RpcError::new(
            ErrorCode::Busy,
            "cannot clear while a turn is running in this window",
        ));
    }

    // Evict any idle live process parked for this window (ADR 0009 / 0015). Snapshot first so the
    // pool mutex and store mutex are never nested.
    for (id, tip, _) in app.live.list() {
        if mode::window_head(&app.store, tip).ok() == Some(head) {
            app.live.expire(id);
        }
    }

    let current_epoch = app.store.window_epoch(head).map_err(internal)?;
    let epoch_nodes: Vec<&Node> = nodes
        .iter()
        .filter(|n| n.content.session_epoch == current_epoch && n.status != NodeStatus::Draft)
        .collect();
    if epoch_nodes.is_empty() {
        return Ok(ChatCleared {
            node_id: head,
            session_epoch: current_epoch,
        });
    }

    let new_epoch = current_epoch + 1;
    let mut seen = HashSet::new();
    let mut replaced_sids = Vec::new();
    for n in &epoch_nodes {
        if let Some(sid) = n.claude_session_id.as_ref()
            && seen.insert((n.account_id, sid.clone()))
        {
            replaced_sids.push((n.account_id, sid.clone()));
        }
    }
    app.store
        .clear_window(head, new_epoch, &project.path, &replaced_sids, now_ms())
        .map_err(internal)?;

    // P15: detach visible branches hanging off this window's cleared messages as their own root
    // chats that name it in `detached_from` (sub-branches stay under their branch). One made
    // at the first message of the chat, or after an earlier `/clear`, has no parent among them.
    let window_ids: HashSet<NodeId> = nodes.iter().map(|n| n.id).collect();
    let epoch_ids: HashSet<NodeId> = epoch_nodes.iter().map(|n| n.id).collect();
    let visible = app
        .store
        .list_visible_nodes(node.project_id)
        .map_err(internal)?;
    let branch_heads: Vec<NodeId> = visible
        .iter()
        .filter(|n| {
            let made_at = n.content.branch_of.filter(|_| n.is_branch());
            (n.parent_id.into_iter().chain(made_at)).any(|id| epoch_ids.contains(&id))
                && !window_ids.contains(&n.id)
                && n.content.resend_of.is_none()
        })
        .map(|n| n.id)
        .collect();
    for bid in branch_heads {
        for detached in (app.store.detach_branch_to_root(bid, head)).map_err(internal)? {
            app.emit(node.project_id, Event::NodeUpdated { node: detached });
        }
    }

    // P15: reset title and description on the cleared window head so it returns to "New chat"
    // and auto-title can fire again on the next message. Views stay untouched.
    let mut head_meta_changed = false;
    if let Some(res) = app
        .store
        .patch_visible_node(head, |n| {
            let before = (
                n.content.title.clone(),
                n.content.title_by,
                n.content.tab_named,
                n.content.description.clone(),
                n.content.described_by,
            );
            n.content.title = None;
            n.content.title_by = None;
            n.content.tab_named = false;
            n.content.description = None;
            n.content.described_by = None;
            head_meta_changed = (
                n.content.title.clone(),
                n.content.title_by,
                n.content.tab_named,
                n.content.description.clone(),
                n.content.described_by,
            ) != before;
            Ok::<(), RpcError>(())
        })
        .map_err(internal)?
    {
        let updated_head = res?;
        if head_meta_changed {
            app.emit(node.project_id, Event::NodeUpdated { node: updated_head });
        }
    }

    app.emit(
        node.project_id,
        Event::ChatCleared {
            node_id: head,
            session_epoch: new_epoch,
        },
    );
    Ok(ChatCleared {
        node_id: head,
        session_epoch: new_epoch,
    })
}

/// Spawn the hourly background sweep task on `app`'s task set (stopped automatically on shutdown).
pub(crate) fn spawn_hourly_sweep(app: &Arc<App>) {
    let app_c = app.clone();
    app.spawn(async move {
        let start = tokio::time::Instant::now() + SWEEP_INTERVAL;
        let mut tick = tokio::time::interval_at(start, SWEEP_INTERVAL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            sweep_now(&app_c);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::{NodeContent, NodeStatus, Role};
    use std::ffi::OsString;
    use std::sync::{Mutex, MutexGuard};

    /// Serializes tests in this module that mutate `CLERSE_TRANSCRIPTS_DIR`.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    /// Verifies `CLERSE_TRANSCRIPTS_DIR` is set to a directory inside `std::env::temp_dir()` and
    /// never points into `~/.claude`. Every `/clear` and sweep test refuses to run without this.
    fn require_temp_transcripts_dir() -> Result<PathBuf, String> {
        let raw = std::env::var_os(TRANSCRIPTS_DIR_ENV)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| {
                format!("refusing to run /clear or sweep test: {TRANSCRIPTS_DIR_ENV} is not set")
            })?;
        let path = PathBuf::from(raw);
        let canon_tmp = std::fs::canonicalize(std::env::temp_dir())
            .map_err(|e| format!("cannot canonicalize temp_dir: {e}"))?;
        let canon_path = std::fs::canonicalize(&path).map_err(|e| {
            format!(
                "refusing to run test: {TRANSCRIPTS_DIR_ENV} ({}) does not exist: {e}",
                path.display()
            )
        })?;
        if !canon_path.starts_with(&canon_tmp) {
            return Err(format!(
                "refusing to run test: {TRANSCRIPTS_DIR_ENV} ({}) is outside temp dir ({})",
                canon_path.display(),
                canon_tmp.display()
            ));
        }
        if canon_path
            .components()
            .any(|c| c == Component::Normal(OsStr::new(".claude")))
        {
            return Err(format!(
                "refusing to run test: {TRANSCRIPTS_DIR_ENV} ({}) points into .claude",
                canon_path.display()
            ));
        }
        Ok(canon_path)
    }

    struct TranscriptsEnvGuard {
        _lock: MutexGuard<'static, ()>,
        prev: Option<OsString>,
        dir: tempfile::TempDir,
    }

    impl TranscriptsEnvGuard {
        fn new() -> Self {
            let lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let prev = std::env::var_os(TRANSCRIPTS_DIR_ENV);
            let dir = tempfile::tempdir().unwrap();
            // SAFETY: serialized by `ENV_LOCK` for the lifetime of this guard.
            unsafe { std::env::set_var(TRANSCRIPTS_DIR_ENV, dir.path()) };
            require_temp_transcripts_dir().expect("guard must produce a verified temp dir");
            Self {
                _lock: lock,
                prev,
                dir,
            }
        }

        fn root(&self) -> PathBuf {
            require_temp_transcripts_dir().expect("CLERSE_TRANSCRIPTS_DIR must stay valid")
        }

        fn temp_path(&self) -> &Path {
            self.dir.path()
        }
    }

    impl Drop for TranscriptsEnvGuard {
        fn drop(&mut self) {
            // SAFETY: serialized by `ENV_LOCK`.
            unsafe {
                match &self.prev {
                    Some(v) => std::env::set_var(TRANSCRIPTS_DIR_ENV, v),
                    None => std::env::remove_var(TRANSCRIPTS_DIR_ENV),
                }
            }
        }
    }

    const UUID_A: &str = "517bc130-eb58-4bfa-9d11-feafcda18516";
    const UUID_B: &str = "f656ea8c-2507-4500-b371-98df6017b6f2";

    fn test_store(dir: &Path) -> Store {
        Store::open(&dir.join("sweep.db")).unwrap()
    }

    fn write_transcript(root: &Path, cwd: &str, sid: &str) -> PathBuf {
        let pdir = root.join(cwd_key(cwd));
        std::fs::create_dir_all(&pdir).unwrap();
        let file = pdir.join(format!("{sid}.jsonl"));
        std::fs::write(&file, "{}\n").unwrap();
        file
    }

    #[test]
    fn test_helper_refuses_missing_or_non_temp_transcripts_dir() {
        let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var_os(TRANSCRIPTS_DIR_ENV);

        // Unset -> refused.
        unsafe { std::env::remove_var(TRANSCRIPTS_DIR_ENV) };
        assert!(require_temp_transcripts_dir().is_err());

        // Empty -> refused.
        unsafe { std::env::set_var(TRANSCRIPTS_DIR_ENV, "") };
        assert!(require_temp_transcripts_dir().is_err());

        // Outside temp dir (e.g. repo root) -> refused.
        unsafe { std::env::set_var(TRANSCRIPTS_DIR_ENV, env!("CARGO_MANIFEST_DIR")) };
        assert!(require_temp_transcripts_dir().is_err());

        // Path containing `.claude` even inside temp dir -> refused.
        let tmp = tempfile::tempdir().unwrap();
        let dot_claude = tmp.path().join(".claude").join("projects");
        std::fs::create_dir_all(&dot_claude).unwrap();
        unsafe { std::env::set_var(TRANSCRIPTS_DIR_ENV, &dot_claude) };
        assert!(require_temp_transcripts_dir().is_err());

        // Valid temp dir -> accepted and matches `transcripts_dir()`.
        let ok_dir = tmp.path().join("ok");
        std::fs::create_dir_all(&ok_dir).unwrap();
        unsafe { std::env::set_var(TRANSCRIPTS_DIR_ENV, &ok_dir) };
        assert!(require_temp_transcripts_dir().is_ok());
        assert_eq!(transcripts_dir(), ok_dir);

        unsafe {
            match prev {
                Some(v) => std::env::set_var(TRANSCRIPTS_DIR_ENV, v),
                None => std::env::remove_var(TRANSCRIPTS_DIR_ENV),
            }
        }
    }

    #[test]
    fn cwd_key_matches_recorded_fixture_rule() {
        // Matches dev/fixtures/claude/session_clear.ndjson & session_fresh.ndjson line 1:
        // cwd "/tmp/clerse-fixture-proj" -> memory_paths.auto ".../-tmp-clerse-fixture-proj/memory/".
        assert_eq!(
            cwd_key("/tmp/clerse-fixture-proj"),
            "-tmp-clerse-fixture-proj"
        );
        assert_eq!(
            cwd_key("/home/user/my_proj.v2/sub dir"),
            "-home-user-my-proj-v2-sub-dir"
        );
    }

    #[test]
    fn sweep_deletes_expired_regular_transcript_and_removes_row() {
        let guard = TranscriptsEnvGuard::new();
        let root = guard.root();
        let store_dir = tempfile::tempdir().unwrap();
        let store = test_store(store_dir.path());
        let cwd = "/tmp/clerse-fixture-proj";
        let file = write_transcript(&root, cwd, UUID_A);
        let replaced_at = 1_000_000;
        store
            .record_replaced_session(1, UUID_A, cwd, replaced_at)
            .unwrap();

        let report = sweep_replaced_sessions(&store, &root, replaced_at + RETENTION_MS);
        assert_eq!(report.deleted, 1);
        assert!(!file.exists(), "expired transcript must be unlinked");
        assert!(
            store.list_replaced_sessions().unwrap().is_empty(),
            "handled row must be removed"
        );
    }

    #[test]
    fn deletion_refuses_wrong_file_name() {
        let guard = TranscriptsEnvGuard::new();
        let root = guard.root();
        let key = cwd_key("/tmp/clerse-fixture-proj");
        let pdir = root.join(&key);
        std::fs::create_dir_all(&pdir).unwrap();
        let decoy = pdir.join(format!("{UUID_A}.jsonl"));
        std::fs::write(&decoy, "keep").unwrap();

        for bad_sid in [
            "not-a-uuid",
            "*",
            "*.jsonl",
            &format!("{UUID_A}.jsonl"),
            &UUID_A.to_ascii_uppercase(),
            &format!("../{UUID_A}"),
            &format!("{UUID_A}/extra"),
            "fake-123-456",
        ] {
            let decoy_named = pdir.join(format!("{bad_sid}.jsonl"));
            let _ = std::fs::write(&decoy_named, "keep");
            let out = delete_transcript_in(&root, &key, bad_sid);
            assert_eq!(
                out,
                DeleteOutcome::Refused("invalid_uuid"),
                "must refuse {bad_sid:?}"
            );
        }
        assert!(decoy.exists(), "valid file must remain untouched");
    }

    #[test]
    fn deletion_refuses_wrong_parent_traversal() {
        let guard = TranscriptsEnvGuard::new();
        let root = guard.root();
        // Place a real target file outside `root` (sibling dir `escape`) so `../escape` would reach it!
        let outer = tempfile::tempdir().unwrap();
        let sub_root = outer.path().join("transcripts");
        let escape = outer.path().join("escape");
        std::fs::create_dir_all(&sub_root).unwrap();
        std::fs::create_dir_all(&escape).unwrap();
        let victim = escape.join(format!("{UUID_A}.jsonl"));
        std::fs::write(&victim, "precious").unwrap();

        for bad_key in [
            "../escape",
            "..",
            ".",
            "",
            "a/b",
            &format!("../{}", escape.file_name().unwrap().to_string_lossy()),
        ] {
            let out = delete_transcript_in(&sub_root, bad_key, UUID_A);
            assert_eq!(
                out,
                DeleteOutcome::Refused("invalid_cwd_key"),
                "must refuse traversal key {bad_key:?}"
            );
        }
        assert!(
            victim.exists(),
            "file outside transcripts root must survive"
        );
        let _ = root;
    }

    #[cfg(unix)]
    #[test]
    fn deletion_refuses_symlinked_file() {
        let guard = TranscriptsEnvGuard::new();
        let root = guard.root();
        let key = cwd_key("/tmp/clerse-fixture-proj");
        let pdir = root.join(&key);
        std::fs::create_dir_all(&pdir).unwrap();

        let outside = tempfile::tempdir().unwrap();
        let real_target = outside.path().join("secret.jsonl");
        std::fs::write(&real_target, "do not delete").unwrap();

        let link = pdir.join(format!("{UUID_A}.jsonl"));
        std::os::unix::fs::symlink(&real_target, &link).unwrap();

        let out = delete_transcript_in(&root, &key, UUID_A);
        assert_eq!(out, DeleteOutcome::Refused("symlinked_file"));
        assert!(
            std::fs::symlink_metadata(&link).is_ok(),
            "symlink itself must be kept"
        );
        assert!(real_target.exists(), "symlink target must be kept");
    }

    #[cfg(unix)]
    #[test]
    fn deletion_refuses_symlinked_parent_dir() {
        let guard = TranscriptsEnvGuard::new();
        let root = guard.root();
        let key = cwd_key("/tmp/clerse-fixture-proj");

        let outside = tempfile::tempdir().unwrap();
        let victim = outside.path().join(format!("{UUID_A}.jsonl"));
        std::fs::write(&victim, "do not delete").unwrap();

        let link_dir = root.join(&key);
        std::os::unix::fs::symlink(outside.path(), &link_dir).unwrap();

        let out = delete_transcript_in(&root, &key, UUID_A);
        assert_eq!(out, DeleteOutcome::Refused("symlinked_parent"));
        assert!(victim.exists(), "file inside symlinked parent must be kept");
    }

    #[test]
    fn deletion_refuses_directory_named_like_transcript() {
        let guard = TranscriptsEnvGuard::new();
        let root = guard.root();
        let key = cwd_key("/tmp/clerse-fixture-proj");
        let dir_target = root.join(&key).join(format!("{UUID_A}.jsonl"));
        std::fs::create_dir_all(&dir_target).unwrap();

        let out = delete_transcript_in(&root, &key, UUID_A);
        assert_eq!(out, DeleteOutcome::Refused("not_regular_file"));
        assert!(dir_target.is_dir(), "directory must never be deleted");
    }

    #[test]
    fn sweep_keeps_transcript_when_retention_not_elapsed() {
        let guard = TranscriptsEnvGuard::new();
        let root = guard.root();
        let store = test_store(guard.temp_path());
        let cwd = "/tmp/clerse-fixture-proj";
        let file = write_transcript(&root, cwd, UUID_A);
        let replaced_at = 10_000_000;
        store
            .record_replaced_session(1, UUID_A, cwd, replaced_at)
            .unwrap();

        // 1 millisecond before 7 days elapse -> must be kept.
        let report = sweep_replaced_sessions(&store, &root, replaced_at + RETENTION_MS - 1);
        assert_eq!(report.skipped_retention, 1);
        assert_eq!(report.deleted, 0);
        assert!(file.exists(), "transcript within 7-day retention must stay");
        assert_eq!(store.list_replaced_sessions().unwrap().len(), 1);
    }

    #[test]
    fn sweep_protects_current_session_of_any_window() {
        let guard = TranscriptsEnvGuard::new();
        let root = guard.root();
        let store = test_store(guard.temp_path());
        let cwd = "/tmp/clerse-fixture-proj";
        let p = store.add_project(cwd, "proj").unwrap();

        // Active window R currently at session UUID_A.
        let r = store
            .insert_node(
                p.id,
                None,
                Role::User,
                NodeStatus::Done,
                NodeContent::default(),
            )
            .unwrap();
        let mut a1 = store
            .insert_node(
                p.id,
                Some(r.id),
                Role::Assistant,
                NodeStatus::Done,
                NodeContent::default(),
            )
            .unwrap();
        a1.claude_session_id = Some(UUID_A.into());
        store.save_node(&a1).unwrap();

        let file_a = write_transcript(&root, cwd, UUID_A);
        let replaced_at = 1_000;
        store
            .record_replaced_session(1, UUID_A, cwd, replaced_at)
            .unwrap();

        // Even past 7 days, UUID_A is still the current session of R -> must NOT be deleted.
        let report = sweep_replaced_sessions(&store, &root, replaced_at + RETENTION_MS + 1000);
        assert_eq!(report.protected_current, 1);
        assert_eq!(report.deleted, 0);
        assert!(
            file_a.exists(),
            "current window session must never be deleted"
        );

        // Now clear R, AND create an unsent draft branch from A1 -> UUID_A is STILL protected by
        // the draft branch; meanwhile another replaced session UUID_B (not current anywhere) IS deleted.
        store
            .clear_window(r.id, 1, cwd, &[(1, UUID_A.into())], replaced_at)
            .unwrap();
        let draft = store
            .insert_node(
                p.id,
                Some(a1.id),
                Role::User,
                NodeStatus::Draft,
                NodeContent::default(),
            )
            .unwrap();
        store
            .set_setting(
                &format!("window:{}", draft.id),
                "permission_mode",
                &serde_json::json!("auto"),
            )
            .unwrap();
        let file_b = write_transcript(&root, cwd, UUID_B);
        store
            .record_replaced_session(1, UUID_B, cwd, replaced_at)
            .unwrap();

        let report2 = sweep_replaced_sessions(&store, &root, replaced_at + RETENTION_MS + 1000);
        assert_eq!(report2.protected_current, 1);
        assert_eq!(report2.deleted, 1);
        assert!(
            file_a.exists(),
            "draft branch's pending resume session must stay"
        );
        assert!(
            !file_b.exists(),
            "unprotected expired session must be deleted"
        );
    }

    #[test]
    fn sweep_looks_in_the_folder_the_account_had_when_the_session_was_replaced() {
        let guard = TranscriptsEnvGuard::new();
        let store = test_store(guard.temp_path());
        let own = guard.temp_path().join("second");
        let second = store
            .add_account(&crate::data::store::AccountRow {
                id: 0,
                driver: clerse_protocol::Driver::Claude,
                name: "Second".into(),
                bin: None,
                config_dir: Some(own.to_string_lossy().into_owned()),
            })
            .unwrap();
        let cwd = "/tmp/proj";
        let first_file = write_transcript(&guard.root(), cwd, UUID_A);
        let second_file = write_transcript(&own.join("projects"), cwd, UUID_A);
        store
            .record_replaced_session(second, UUID_A, cwd, 1_000)
            .unwrap();
        // The account has another folder since then: the transcript is still in the first one.
        let moved = guard.temp_path().join("moved");
        std::fs::create_dir_all(moved.join("projects").join(cwd_key(cwd))).unwrap();
        let mut account = store.account(second).unwrap().unwrap();
        account.config_dir = Some(moved.to_string_lossy().into_owned());
        store.save_account(&account).unwrap();
        let report = sweep_replaced_sessions(&store, &guard.root(), 1_000 + RETENTION_MS);
        assert_eq!(report.deleted, 1);
        assert!(!second_file.exists(), "the second account's transcript");
        assert!(first_file.exists(), "not the first account's");
    }

    #[test]
    fn the_sweep_ignores_codex_sessions() {
        let guard = TranscriptsEnvGuard::new();
        let store = test_store(guard.temp_path());
        let own = guard.temp_path().join("codex");
        let add = |config_dir| {
            let row = crate::data::store::AccountRow {
                id: 0,
                driver: Driver::Codex,
                name: "Codex".into(),
                bin: None,
                config_dir,
            };
            store.add_account(&row).unwrap()
        };
        let cwd = "/tmp/proj";
        // The same ids as files where a Claude session would be.
        let files = [
            write_transcript(&guard.root(), cwd, UUID_A),
            write_transcript(&own.join("projects"), cwd, UUID_B),
        ];
        let with_folder = Some(own.to_string_lossy().into_owned());
        for (account, id) in [(add(None), UUID_A), (add(with_folder), UUID_B)] {
            (store.record_replaced_session(account, id, cwd, 1_000)).unwrap();
        }
        let report = sweep_replaced_sessions(&store, &guard.root(), 1_000 + RETENTION_MS);
        assert_eq!((report.deleted, report.already_gone), (0, 0));
        assert!(files.iter().all(|f| f.exists()));
        assert_eq!(store.list_replaced_sessions().unwrap().len(), 2);
    }

    #[test]
    fn sweep_removes_row_without_error_when_file_already_gone() {
        let guard = TranscriptsEnvGuard::new();
        let root = guard.root();
        let store = test_store(guard.temp_path());
        let cwd = "/tmp/clerse-fixture-proj";
        let replaced_at = 1_000;
        // Case 1: project dir exists, file missing.
        std::fs::create_dir_all(root.join(cwd_key(cwd))).unwrap();
        store
            .record_replaced_session(1, UUID_A, cwd, replaced_at)
            .unwrap();
        // Case 2: project dir itself missing.
        store
            .record_replaced_session(1, UUID_B, "/tmp/never-created", replaced_at)
            .unwrap();

        let report = sweep_replaced_sessions(&store, &root, replaced_at + RETENTION_MS);
        assert_eq!(report.already_gone, 2);
        assert_eq!(report.deleted, 0);
        assert_eq!(report.refused, 0);
        assert!(
            store.list_replaced_sessions().unwrap().is_empty(),
            "already-gone rows must be cleaned up with no error"
        );
    }

    #[test]
    fn delete_transcript_distinguishes_missing_parent_dir_from_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();

        // Parent dir missing (e.g. shortened hash-suffix cwd_key mismatch) -> ParentMissing.
        assert_eq!(
            delete_transcript_in(root, "-tmp-shortened-hash-mismatch", UUID_A),
            DeleteOutcome::ParentMissing
        );

        // Parent dir exists, transcript file missing -> AlreadyGone.
        std::fs::create_dir_all(root.join("-tmp-existing-dir")).unwrap();
        assert_eq!(
            delete_transcript_in(root, "-tmp-existing-dir", UUID_A),
            DeleteOutcome::AlreadyGone
        );
    }

    #[test]
    fn epoch_suffix_drops_everything_at_or_before_the_last_clear_boundary() {
        let mk = |id: NodeId, epoch: u32| Node {
            id,
            project_id: 1,
            parent_id: (id > 1).then_some(id - 1),
            role: if id % 2 == 1 {
                Role::User
            } else {
                Role::Assistant
            },
            status: NodeStatus::Done,
            content: NodeContent {
                session_epoch: epoch,
                ..Default::default()
            },
            account_id: 1,
            claude_session_id: None,
            x: 0.0,
            y: 0.0,
            created_at: id,
        };
        let chain = vec![mk(1, 0), mk(2, 0), mk(3, 1), mk(4, 1)];
        let ids = |v: Vec<Node>| v.into_iter().map(|n| n.id).collect::<Vec<_>>();
        assert_eq!(ids(epoch_suffix(&chain[..2], 0)), vec![1, 2]);
        assert_eq!(ids(epoch_suffix(&chain[..2], 1)), Vec::<NodeId>::new());
        assert_eq!(ids(epoch_suffix(&chain, 1)), vec![3, 4]);
        assert_eq!(ids(epoch_suffix(&chain, 2)), Vec::<NodeId>::new());
    }
}
