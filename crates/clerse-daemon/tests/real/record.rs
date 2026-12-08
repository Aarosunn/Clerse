//! Fixture files: where they live, where raw captures are kept, and writing a sanitized one
//! (CLAUDE.md: fixtures are recorded, never hand-edited).

use crate::fixture::{Personal, findings, sanitize};
use std::path::{Path, PathBuf};

/// `fixtures/claude/`.
pub fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/claude")
}

/// Raw captures, before sanitizing: in the build dir (never committed), so a fixture can be
/// re-sanitized after a rule change without spending again (`sanitize_committed_fixtures`).
pub fn raw_dir() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("fixture-raw")
}

/// The sanitized `raw` as `fixtures/claude/<name>.ndjson`, unless it still has findings.
pub fn write_fixture(name: &str, raw: &str, project: &Path) -> Result<String, String> {
    let me = Personal::of_this_machine();
    let text = sanitize(raw, &me, Some(project));
    let found = findings(&text, &me);
    if !found.is_empty() {
        return Err(format!(
            "{name}: not written, the sanitized capture still has:\n{}",
            found.join("\n")
        ));
    }
    let to = fixtures_dir().join(format!("{name}.ndjson"));
    std::fs::write(&to, &text).map_err(|e| format!("cannot write {}: {e}", to.display()))?;
    eprintln!("real tier: wrote {}", to.display());
    Ok(text)
}
