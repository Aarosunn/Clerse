//! What is checked before a transcript is touched, and the sweep after `/clear` (ADR 0015).

use super::open_sessions::others_with_session_open;
use super::session_files::{FileStamp, Written, stamp, who_wrote};
use super::{missed, wipe};
use crate::App;
use crate::data::store::{ReplacedSession, Store, now_ms};
use clerse_protocol::Driver;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fmt::Display;
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const TRANSCRIPTS_DIR_ENV: &str = "CLERSE_TRANSCRIPTS_DIR";

const LONGEST_WHOLE_KEY: usize = 200;

pub(crate) const RETENTION_MS: i64 = 7 * 24 * 60 * 60 * 1000;

pub(crate) const SWEEP_INTERVAL: Duration = Duration::from_secs(60 * 60);

pub fn transcripts_dir() -> PathBuf {
    transcripts_dir_from(std::env::var_os(TRANSCRIPTS_DIR_ENV))
}

fn transcripts_dir_from(variable: Option<std::ffi::OsString>) -> PathBuf {
    if let Some(p) = variable
        && !p.is_empty()
    {
        return PathBuf::from(p);
    }
    directories::BaseDirs::new()
        .map_or_else(PathBuf::new, |d| d.home_dir().to_owned())
        .join(".claude/projects")
}

pub(crate) fn projects_dir(default: &Path, config_dir: Option<impl AsRef<Path>>) -> PathBuf {
    config_dir.map_or_else(|| default.to_owned(), |d| d.as_ref().join("projects"))
}

pub(crate) fn login_folder(projects: &Path) -> &Path {
    projects.parent().unwrap_or(projects)
}

/// The folder of a project in Claude's transcripts. Recorded: `cwd` and `memory_paths` in
/// `dev/fixtures/claude/session_clear.ndjson`; a long path in `docs/spec/DRIVERS.md`, 4.5.
pub(crate) fn cwd_key(cwd: &str) -> String {
    let key: String = cwd
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    match key.get(..LONGEST_WHOLE_KEY) {
        Some(start) if start != key => format!("{start}-{}", path_hash(cwd)),
        _ => key,
    }
}

fn path_hash(path: &str) -> String {
    let add = |hash: i32, unit: u16| hash.wrapping_mul(31).wrapping_add(i32::from(unit));
    in_base_36(path.encode_utf16().fold(0, add).unsigned_abs())
}

fn in_base_36(number: u32) -> String {
    let digit = char::from_digit(number % 36, 36).expect("less than 36");
    let mut digits = match number / 36 {
        0 => String::new(),
        rest => in_base_36(rest),
    };
    digits.push(digit);
    digits
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DeleteOutcome {
    Deleted,
    AlreadyGone,
    ParentMissing,
    Needed,
    InUse,
    WrittenByAnotherProgram,
    Refused(&'static str),
}

pub(crate) enum NoProjectDir {
    RootMissing,
    ParentMissing,
    Unreadable { code: &'static str, why: String },
    Refused { code: &'static str, why: String },
}

pub(crate) fn project_dir_to_read(root: &Path, key: &str) -> Result<PathBuf, NoProjectDir> {
    match std::fs::canonicalize(root) {
        Ok(real_root) => project_dir_to_remove_from(&real_root, key),
        Err(e) if e.kind() == ErrorKind::NotFound && !root.is_symlink() => {
            Err(NoProjectDir::RootMissing)
        }
        Err(e) => Err(NoProjectDir::Unreadable {
            code: "canonicalize_failed",
            why: format!("could not follow {}: {e}", root.display()),
        }),
    }
}

fn project_dir_to_remove_from(root: &Path, key: &str) -> Result<PathBuf, NoProjectDir> {
    let refused = |code, why| Err(NoProjectDir::Refused { code, why });
    let unreadable = |code, why| Err(NoProjectDir::Unreadable { code, why });
    if key.is_empty() || key.contains(['/', '\\', '\0']) {
        return refused(
            "invalid_cwd_key",
            format!("refused key {key:?}: invalid cwd key"),
        );
    }
    let key_components: Vec<Component<'_>> = Path::new(key).components().collect();
    if key_components.as_slice() != [Component::Normal(OsStr::new(key))] {
        return refused(
            "invalid_cwd_key",
            format!("refused key {key:?}: non-normal cwd key"),
        );
    }

    let root_meta = match std::fs::symlink_metadata(root) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(NoProjectDir::RootMissing),
        Err(e) => {
            return unreadable(
                "root_stat_failed",
                format!("could not stat root {}: {e}", root.display()),
            );
        }
    };
    if root_meta.file_type().is_symlink() || !root_meta.file_type().is_dir() {
        return refused(
            "root_not_dir",
            format!("refused root {}: not a regular directory", root.display()),
        );
    }

    let parent = root.join(key);
    let parent_meta = match std::fs::symlink_metadata(&parent) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(NoProjectDir::ParentMissing),
        Err(e) => {
            return unreadable(
                "parent_stat_failed",
                format!("could not stat parent {}: {e}", parent.display()),
            );
        }
    };
    if parent_meta.file_type().is_symlink() {
        return refused(
            "symlinked_parent",
            format!("refused symlinked parent dir {}", parent.display()),
        );
    }
    if !parent_meta.file_type().is_dir() {
        return refused(
            "parent_not_dir",
            format!("refused non-directory parent {}", parent.display()),
        );
    }

    let canon_root = match std::fs::canonicalize(root) {
        Ok(p) => p,
        Err(e) => {
            return unreadable(
                "canonicalize_failed",
                format!("could not canonicalize root {}: {e}", root.display()),
            );
        }
    };
    let canon_parent = match std::fs::canonicalize(&parent) {
        Ok(p) => p,
        Err(e) => {
            return unreadable(
                "canonicalize_failed",
                format!("could not canonicalize parent {}: {e}", parent.display()),
            );
        }
    };
    let expected_parent = canon_root.join(key);
    if canon_parent != expected_parent || canon_parent.parent() != Some(canon_root.as_path()) {
        return refused(
            "wrong_parent",
            format!(
                "refused mismatched canonical parent {} (expected {})",
                canon_parent.display(),
                expected_parent.display()
            ),
        );
    }
    Ok(canon_parent)
}

#[derive(Clone, Copy)]
pub(crate) enum SessionPart {
    File,
    Folder,
}

impl SessionPart {
    pub(crate) fn name(self, session_id: &str) -> String {
        match self {
            Self::File => format!("{session_id}.jsonl"),
            Self::Folder => session_id.to_owned(),
        }
    }
}

pub(crate) enum NoSessionPath {
    Gone,
    RootMissing,
    ParentMissing,
    Needed,
    InUse,
    Unreadable { code: &'static str, why: String },
    Refused { code: &'static str, why: String },
}

pub(crate) fn unused_session_path(
    root: &Path,
    key: &str,
    session_id: &str,
    part: SessionPart,
    needed: &HashSet<String>,
) -> Result<PathBuf, NoSessionPath> {
    let path = checked_session_path(root, key, session_id, part, needed)?;
    match others_with_session_open(login_folder(root), session_id, &[]) {
        Ok(others) if others.is_empty() => Ok(path),
        Ok(_) => Err(NoSessionPath::InUse),
        Err(e) => Err(NoSessionPath::Unreadable {
            code: "open_check_failed",
            why: format!("could not see whether it is open: {e}"),
        }),
    }
}

fn checked_session_path(
    root: &Path,
    key: &str,
    session_id: &str,
    part: SessionPart,
    needed: &HashSet<String>,
) -> Result<PathBuf, NoSessionPath> {
    let refused = |code, why| Err(NoSessionPath::Refused { code, why });
    let unreadable = |code, why| Err(NoSessionPath::Unreadable { code, why });
    if needed.contains(session_id) {
        return Err(NoSessionPath::Needed);
    }
    let Some(canonical_uuid) = parse_canonical_uuid(session_id) else {
        return refused("invalid_uuid", "refused: not a canonical UUID".into());
    };
    let expected_name = part.name(&canonical_uuid);

    let parent = match project_dir_to_remove_from(root, key) {
        Ok(p) => p,
        Err(NoProjectDir::RootMissing) => return Err(NoSessionPath::RootMissing),
        Err(NoProjectDir::ParentMissing) => return Err(NoSessionPath::ParentMissing),
        Err(NoProjectDir::Unreadable { code, why }) => return unreadable(code, why),
        Err(NoProjectDir::Refused { code, why }) => return refused(code, why),
    };

    let candidate = parent.join(&expected_name);
    if candidate.file_name().and_then(OsStr::to_str) != Some(expected_name.as_str()) {
        return refused(
            "wrong_file_name",
            format!("refused mismatched file name {}", candidate.display()),
        );
    }

    let meta = match std::fs::symlink_metadata(&candidate) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(NoSessionPath::Gone),
        Err(e) => {
            return unreadable(
                "file_stat_failed",
                format!("could not stat {}: {e}", candidate.display()),
            );
        }
    };
    let kind = meta.file_type();
    let (code, what) = match part {
        SessionPart::File if kind.is_symlink() => ("symlinked_file", "symlinked file"),
        SessionPart::File if !kind.is_file() => ("not_regular_file", "non-regular file"),
        SessionPart::Folder if kind.is_symlink() => ("symlinked_folder", "symlinked folder"),
        SessionPart::Folder if !kind.is_dir() => ("not_a_folder", "non-folder"),
        SessionPart::File | SessionPart::Folder => return Ok(candidate),
    };
    refused(code, format!("refused {what} {}", candidate.display()))
}

fn kept(session_id: &str, code: &'static str, why: impl Display) -> DeleteOutcome {
    eprintln!("clerse-daemon: transcript sweep of {session_id:?} {why}; kept");
    DeleteOutcome::Refused(code)
}

fn unused_transcript(
    root: &Path,
    key: &str,
    session_id: &str,
    needed: &HashSet<String>,
) -> Result<PathBuf, DeleteOutcome> {
    let transcript = unused_session_path(root, key, session_id, SessionPart::File, needed);
    transcript.map_err(|no_path| match no_path {
        NoSessionPath::Gone | NoSessionPath::RootMissing => DeleteOutcome::AlreadyGone,
        NoSessionPath::ParentMissing => {
            eprintln!(
                "clerse-daemon: transcript sweep parent dir missing for {session_id}: {} \
                 (already gone or cwd_key mismatch); dropping row",
                root.join(key).display()
            );
            DeleteOutcome::ParentMissing
        }
        NoSessionPath::Needed => {
            eprintln!("clerse-daemon: transcript sweep kept current window session {session_id}");
            DeleteOutcome::Needed
        }
        NoSessionPath::InUse => DeleteOutcome::InUse,
        NoSessionPath::Unreadable { code, why } | NoSessionPath::Refused { code, why } => {
            kept(session_id, code, why)
        }
    })
}

fn only_our_transcript(
    root: &Path,
    key: &str,
    session_id: &str,
    needed: &HashSet<String>,
) -> Result<FileStamp, DeleteOutcome> {
    let transcript = unused_transcript(root, key, session_id, needed)?;
    match who_wrote(&transcript, None) {
        Ok(Written::OnlyByUs(seen)) => Ok(seen),
        Ok(Written::ByAnotherProgram) => Err(DeleteOutcome::WrittenByAnotherProgram),
        Err(e) => {
            let why = format!("could not read {}: {e}", transcript.display());
            Err(kept(session_id, "unreadable", why))
        }
    }
}

fn delete_unchanged_transcript(
    root: &Path,
    key: &str,
    session_id: &str,
    needed: &HashSet<String>,
    seen: FileStamp,
) -> DeleteOutcome {
    let transcript = match unused_transcript(root, key, session_id, needed) {
        Ok(path) => path,
        Err(outcome) => return outcome,
    };
    match remove_unless_changed(&transcript, seen) {
        Ok(true) => DeleteOutcome::Deleted,
        Ok(false) => DeleteOutcome::InUse,
        Err(e) if e.kind() == ErrorKind::NotFound => DeleteOutcome::AlreadyGone,
        Err(e) => {
            let why = format!("failed to remove {}: {e}", transcript.display());
            kept(session_id, "unlink_failed", why)
        }
    }
}

fn remove_unless_changed(path: &Path, seen: FileStamp) -> io::Result<bool> {
    let aside = path.with_extension("jsonl.swept");
    std::fs::rename(path, &aside)?;
    if stamp(&std::fs::symlink_metadata(&aside)?)? == seen {
        std::fs::remove_file(&aside)?;
        return Ok(true);
    }
    put_back(&aside, path)?;
    Ok(false)
}

fn put_back(aside: &Path, path: &Path) -> io::Result<()> {
    std::fs::hard_link(aside, path).map_err(|e| {
        io::Error::other(format!("it changed and stays as {}: {e}", aside.display()))
    })?;
    std::fs::remove_file(aside)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct SweepReport {
    pub deleted: usize,
    pub already_gone: usize,
    pub skipped_retention: usize,
    pub protected_current: usize,
    pub in_use: usize,
    pub written_by_another_program: usize,
    pub refused: usize,
}

pub(crate) fn sweep_replaced_sessions(store: &Store, root: &Path, now: i64) -> SweepReport {
    let mut report = SweepReport::default();
    let rows: Vec<ReplacedSession> = match store.list_replaced_sessions() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("clerse-daemon: transcript sweep could not list replaced_sessions: {e}");
            return report;
        }
    };
    let remove = |row: &ReplacedSession| {
        if let Err(e) = store.remove_replaced_session(row.id) {
            eprintln!(
                "clerse-daemon: transcript sweep could not remove row {}: {e}",
                row.id
            );
        }
    };
    let mut expired = vec![];
    for row in rows {
        if row.replaced_at.saturating_add(RETENTION_MS) > now {
            report.skipped_retention += 1;
        } else if row.driver == Driver::Claude {
            expired.push(row);
        } else {
            remove(&row);
        }
    }
    if expired.is_empty() {
        return report;
    }
    let place = |row: &ReplacedSession| {
        let root = projects_dir(root, row.config_dir.as_deref());
        (root, cwd_key(&row.cwd))
    };
    let swept = store.current_window_sessions().and_then(|current| {
        let look = |row: &ReplacedSession| {
            let (root, key) = place(row);
            only_our_transcript(&root, &key, &row.session_id, &current)
        };
        let looked_at: Vec<_> = expired.iter().map(look).collect();
        store.while_current_sessions_stay(|current| {
            let delete = |(row, looked_at): (&ReplacedSession, Result<_, _>)| {
                let (root, key) = place(row);
                looked_at.map_or_else(
                    |outcome| outcome,
                    |seen| delete_unchanged_transcript(&root, &key, &row.session_id, current, seen),
                )
            };
            (expired.iter().zip(looked_at).map(delete)).collect::<Vec<_>>()
        })
    });
    let swept = match swept {
        Ok(swept) => swept,
        Err(e) => {
            eprintln!("clerse-daemon: transcript sweep could not read active window sessions: {e}");
            return report;
        }
    };
    for (row, outcome) in expired.iter().zip(swept) {
        match outcome {
            DeleteOutcome::Needed => report.protected_current += 1,
            DeleteOutcome::InUse => report.in_use += 1,
            DeleteOutcome::WrittenByAnotherProgram => {
                remove(row);
                report.written_by_another_program += 1;
            }
            DeleteOutcome::Deleted => {
                remove(row);
                report.deleted += 1;
            }
            DeleteOutcome::AlreadyGone | DeleteOutcome::ParentMissing => {
                remove(row);
                report.already_gone += 1;
            }
            DeleteOutcome::Refused(_) => report.refused += 1,
        }
    }
    report
}

pub(crate) fn clean_up(app: &App, now: i64) -> SweepReport {
    wipe::erase_due(app, now);
    wipe::trash_erased(app, now);
    missed::drop_long_gone(app, now);
    sweep_replaced_sessions(&app.store, &app.transcripts_dir, now)
}

pub(crate) async fn sweep(app: Arc<App>) {
    let swept = tokio::task::spawn_blocking(move || clean_up(&app, now_ms())).await;
    if swept.is_err() {
        eprintln!("clerse-daemon: the transcript sweep broke off: its task died");
    }
}

pub(crate) fn spawn_hourly_sweep(app: &Arc<App>) {
    let app_c = app.clone();
    app.spawn(async move {
        let start = tokio::time::Instant::now() + SWEEP_INTERVAL;
        let mut tick = tokio::time::interval_at(start, SWEEP_INTERVAL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            sweep(app_c.clone()).await;
        }
    });
}

#[cfg(test)]
pub(super) mod tests;
