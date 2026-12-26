//! The transcripts that `/clear` leaves behind: how long they stay, and what is checked before one is
//! deleted (ADR 0015).

use crate::App;
use crate::data::store::{ReplacedSession, Store, now_ms};
use clerse_protocol::Driver;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const TRANSCRIPTS_DIR_ENV: &str = "CLERSE_TRANSCRIPTS_DIR";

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

/// The folder of a project in Claude's transcripts. Recorded: `cwd` and `memory_paths` in
/// `dev/fixtures/claude/session_clear.ndjson`.
pub(crate) fn cwd_key(cwd: &str) -> String {
    cwd.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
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
    /// Gone already, or a CLI that shortens long keys with a hash (ADR 0015).
    ParentMissing,
    Refused(&'static str),
}

pub(crate) enum NoProjectDir {
    RootMissing,
    ParentMissing,
    Refused { code: &'static str, why: String },
}

pub(crate) fn validated_project_dir(root: &Path, key: &str) -> Result<PathBuf, NoProjectDir> {
    let refused = |code, why| Err(NoProjectDir::Refused { code, why });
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
            return refused(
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
            return refused(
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
            return refused(
                "canonicalize_failed",
                format!("could not canonicalize root {}: {e}", root.display()),
            );
        }
    };
    let canon_parent = match std::fs::canonicalize(&parent) {
        Ok(p) => p,
        Err(e) => {
            return refused(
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

pub(crate) fn delete_transcript_in(root: &Path, key: &str, session_id: &str) -> DeleteOutcome {
    let Some(canonical_uuid) = parse_canonical_uuid(session_id) else {
        eprintln!(
            "clerse-daemon: transcript sweep refused {session_id:?}: not a canonical UUID; kept"
        );
        return DeleteOutcome::Refused("invalid_uuid");
    };
    let expected_name = format!("{canonical_uuid}.jsonl");

    let parent = match validated_project_dir(root, key) {
        Ok(p) => p,
        Err(NoProjectDir::RootMissing) => return DeleteOutcome::AlreadyGone,
        Err(NoProjectDir::ParentMissing) => {
            eprintln!(
                "clerse-daemon: transcript sweep parent dir missing for {canonical_uuid}: {} \
                 (already gone or cwd_key mismatch/shortened hash suffix); dropping row",
                root.join(key).display()
            );
            return DeleteOutcome::ParentMissing;
        }
        Err(NoProjectDir::Refused { code, why }) => {
            eprintln!("clerse-daemon: transcript sweep of {canonical_uuid} {why}; kept");
            return DeleteOutcome::Refused(code);
        }
    };

    let candidate = parent.join(&expected_name);
    if candidate.file_name().and_then(OsStr::to_str) != Some(expected_name.as_str()) {
        eprintln!(
            "clerse-daemon: transcript sweep refused mismatched file name {}; kept",
            candidate.display()
        );
        return DeleteOutcome::Refused("wrong_file_name");
    }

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

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct SweepReport {
    pub deleted: usize,
    pub already_gone: usize,
    pub skipped_retention: usize,
    pub protected_current: usize,
    pub refused: usize,
}

pub(crate) fn sweep_replaced_sessions(store: &Store, root: &Path, now: i64) -> SweepReport {
    let report = SweepReport::default();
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
    sweep_rows(store, root, now, rows, &current)
}

fn sweep_rows(
    store: &Store,
    root: &Path,
    now: i64,
    rows: Vec<ReplacedSession>,
    current: &HashSet<String>,
) -> SweepReport {
    let mut report = SweepReport::default();
    for row in rows {
        if row.replaced_at.saturating_add(RETENTION_MS) > now {
            report.skipped_retention += 1;
            continue;
        }
        if row.driver != Driver::Claude {
            if let Err(e) = store.remove_replaced_session(row.id) {
                eprintln!(
                    "clerse-daemon: transcript sweep could not remove the row {} of another CLI: {e}",
                    row.id
                );
            }
            continue;
        }
        let key = cwd_key(&row.cwd);
        let own = (row.config_dir.as_ref()).map(|d| Path::new(d).join("projects"));
        let delete = || delete_transcript_in(own.as_deref().unwrap_or(root), &key, &row.session_id);
        let looked = if current.contains(&row.session_id) {
            Ok(None)
        } else {
            store.unless_current(&row.session_id, delete)
        };
        let outcome = match looked {
            Ok(Some(outcome)) => outcome,
            Ok(None) => {
                eprintln!(
                    "clerse-daemon: transcript sweep kept current window session {}",
                    row.session_id
                );
                report.protected_current += 1;
                continue;
            }
            Err(e) => {
                eprintln!(
                    "clerse-daemon: transcript sweep kept {}: {e}",
                    row.session_id
                );
                report.refused += 1;
                continue;
            }
        };
        match outcome {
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

pub(crate) fn sweep_now(app: &App) -> SweepReport {
    sweep_replaced_sessions(&app.store, &app.transcripts_dir, now_ms())
}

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
pub(super) mod tests;
