//! Codex's per-file diffs as our [`PatchHunk`]s.

use super::wire::{ChangeKind, FileChange, Shown};
use clerse_protocol::{self as protocol, FilePatch, PatchHunk};

/// Above this, one tool call's hunks are not kept (the same limit as the Claude driver's).
const MAX_PATCH_BYTES: usize = 64 * 1024;

/// What an ask wants to do to one file. Not the protocol's [`FilePatch`]: that one cannot tell "no
/// change" from a change we cannot show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskedPatch {
    pub path: String,
    pub kind: ChangeKind,
    /// `None`: the diff could not be read, so it must not be shown as "no change".
    pub hunks: Option<Vec<PatchHunk>>,
}

/// The files an edit has changed. Without hunks where we have none to show.
pub(super) fn file_patches(changes: &[FileChange]) -> Vec<FilePatch> {
    (patches_within(MAX_PATCH_BYTES, changes).into_iter())
        .map(|patch| FilePatch {
            path: patch.path,
            change: match patch.kind {
                ChangeKind::Add => protocol::FileChange::Added,
                ChangeKind::Delete => protocol::FileChange::Deleted,
                ChangeKind::Update { .. } => protocol::FileChange::Edited,
                ChangeKind::Unknown => protocol::FileChange::Unknown,
            },
            hunks: patch.hunks.unwrap_or_default(),
        })
        .collect()
}

/// Whatever their size: the user decides on them.
pub(super) fn asked_patches(changes: &[FileChange]) -> Vec<AskedPatch> {
    patches_within(usize::MAX, changes)
}

fn patches_within(mut left: usize, changes: &[FileChange]) -> Vec<AskedPatch> {
    (changes.iter())
        .map(|change| {
            let size = match &change.diff {
                Shown::Is(diff) => diff.len(),
                Shown::Absent | Shown::Unreadable => 0,
            };
            let fits = size <= left;
            if fits {
                left -= size;
            }
            AskedPatch {
                path: change.path.clone(),
                kind: change.kind.clone(),
                hunks: fits.then(|| hunks(change)).flatten(),
            }
        })
        .collect()
}

/// An update carries a unified diff; an added or deleted file its whole text.
fn hunks(change: &FileChange) -> Option<Vec<PatchHunk>> {
    let Shown::Is(diff) = &change.diff else {
        return None;
    };
    match &change.kind {
        ChangeKind::Add => Some(whole_file(diff, '+')),
        ChangeKind::Delete => Some(whole_file(diff, '-')),
        ChangeKind::Update { move_path } => unified(diff, move_path.as_deref()),
        ChangeKind::Unknown => None,
    }
}

fn whole_file(text: &str, sign: char) -> Vec<PatchHunk> {
    if text.is_empty() {
        return Vec::new();
    }
    let text = text.strip_suffix('\n').unwrap_or(text);
    vec![PatchHunk {
        old_start: 1,
        new_start: 1,
        lines: text.split('\n').map(|l| format!("{sign}{l}")).collect(),
    }]
}

/// The hunks of a one-file unified diff. The counts in each `@@` line say where a hunk ends, so a
/// removed line `-- x` is never taken for a file header. Outside the hunks only what we know is left
/// out: the file header, and Codex's "Moved to: ..." if it names the target `moved`. All hunks or
/// none: half a patch would hide a change. Without a hunk, only a move is a change.
fn unified(diff: &str, moved: Option<&str>) -> Option<Vec<PatchHunk>> {
    let mut hunks = Vec::new();
    let mut lines = diff.split('\n');
    while let Some(line) = lines.next() {
        if !line.starts_with("@@") {
            let file = hunks.is_empty() && (line.starts_with("--- ") || line.starts_with("+++ "));
            let target = line.strip_prefix("Moved to: ");
            let known = file
                || line.trim().is_empty()
                || line.starts_with('\\') // "\ No newline at end of file"
                || (target.is_some() && target == moved);
            if !known {
                return None;
            }
            continue;
        }
        let ((old_start, mut old), (new_start, mut new)) = header(line)?;
        let mut kept = Vec::new();
        while old > 0 || new > 0 {
            let line = lines.next()?;
            match line.as_bytes().first() {
                Some(b' ') | None => {
                    old = old.checked_sub(1)?;
                    new = new.checked_sub(1)?;
                }
                Some(b'-') => old = old.checked_sub(1)?,
                Some(b'+') => new = new.checked_sub(1)?,
                Some(b'\\') => continue, // "\ No newline at end of file"
                _ => return None,
            }
            // An empty context line that lost its leading space.
            kept.push(if line.is_empty() { " " } else { line }.to_owned());
        }
        hunks.push(PatchHunk {
            old_start,
            new_start,
            lines: kept,
        });
    }
    (!hunks.is_empty() || moved.is_some()).then_some(hunks)
}

type Range = (u32, u32);

/// `@@ -1,3 +1,4 @@ context` → start and line count of both sides (a missing count is 1).
fn header(line: &str) -> Option<(Range, Range)> {
    let mut words = line.strip_prefix("@@ ")?.split(' ');
    let mut range = |sign: char| {
        let word = words.next()?.strip_prefix(sign)?;
        let (start, count) = word.split_once(',').unwrap_or((word, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    Some((range('-')?, range('+')?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(kind: ChangeKind, diff: &str) -> FileChange {
        FileChange {
            path: "a.txt".into(),
            kind,
            diff: Shown::Is(diff.into()),
        }
    }
    const UPDATE: ChangeKind = ChangeKind::Update { move_path: None };

    fn starts(hunks: &[PatchHunk]) -> Vec<(u32, u32, usize)> {
        (hunks.iter())
            .map(|h| (h.old_start, h.new_start, h.lines.len()))
            .collect()
    }

    #[test]
    fn a_unified_diff_becomes_hunks() {
        let diff = "--- a\n+++ b\n@@ -1,2 +1,2 @@ fn x\n a\n--- b\n+++ c\n@@ -9 +9,2 @@\n x\n+y\n\
                    \\ No newline at end of file\n\n\nMoved to: b.txt";
        let hunks = unified(diff, Some("b.txt")).unwrap();
        assert_eq!(starts(&hunks), [(1, 1, 3), (9, 9, 2)]);
        // Lines that look like file headers are content here.
        assert_eq!(hunks[0].lines, [" a", "--- b", "+++ c"]);
        let only_moved = "\n\nMoved to: b.txt";
        assert_eq!(unified(only_moved, Some("b.txt")), Some(vec![]));
        assert_eq!(unified("", Some("b.txt")), Some(vec![]));
    }

    #[test]
    fn a_diff_we_cannot_read_is_not_shown_as_no_change() {
        for bad in [
            "@@\n-a\n+b\n",
            "@@ -1,3 +1,3 @@\n a\n",
            "@@ -1 +1 @@\n?\n",
            "@@ -1,0 +1,1 @@\n-a\n",
            "@@ -99999999999 +1 @@\n",
            "text",
            "",
            "\n",
            // More than the hunk's counts say.
            "@@ -1 +1 @@\n-a\n+b\n+c",
            "@@ -1 +1 @@\n-a\n+b\n--- c",
            // A move that the change itself does not name.
            "@@ -1 +1 @@\n-a\n+b\n\n\nMoved to: b.txt",
        ] {
            assert_eq!(unified(bad, None), None, "{bad:?}");
        }
        assert_eq!(unified("Moved to: other", Some("b.txt")), None);
        assert_eq!(hunks(&change(ChangeKind::Unknown, "x")), None);
        for kind in [UPDATE, ChangeKind::Add, ChangeKind::Delete] {
            for diff in [Shown::Absent, Shown::Unreadable] {
                let mut change = change(kind.clone(), "");
                change.diff = diff;
                assert_eq!(hunks(&change), None, "{change:?}");
            }
        }
    }

    #[test]
    fn added_and_deleted_files_show_their_whole_text() {
        let add = hunks(&change(ChangeKind::Add, "@@ x\n\nb\n")).unwrap();
        assert_eq!(add[0].lines, ["+@@ x", "+", "+b"]);
        let gone = hunks(&change(ChangeKind::Delete, "a")).unwrap();
        assert_eq!(gone[0].lines, ["-a"]);
        assert_eq!(hunks(&change(ChangeKind::Add, "")), Some(vec![]));
    }

    #[test]
    fn a_large_file_does_not_hide_the_small_ones() {
        let big = change(ChangeKind::Add, &"x".repeat(MAX_PATCH_BYTES + 1));
        let small = change(UPDATE, "@@ -1 +1 @@\n-a\n+b\n");
        let patches = file_patches(&[big, small]);
        assert_eq!(patches[0].hunks, []);
        assert_eq!(patches[0].change, protocol::FileChange::Added);
        assert_eq!(patches[1].hunks.len(), 1);
    }
}
