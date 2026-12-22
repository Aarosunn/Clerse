//! Hunks from an old and a new text, which is how ACP sends an edit. Pure and deterministic.

use super::wire::Diff;
use crate::drivers::rpc::event::{AskedPatch, ChangeKind, MAX_PATCH_BYTES};
use clerse_protocol::{FileChange, FilePatch, PatchHunk};
use std::collections::HashMap;

/// Unchanged lines around a change.
const CONTEXT: usize = 3;
/// With more changed lines than this, the changed part is shown as removed and added whole: the
/// search for the shortest patch costs the square of it in memory.
const MAX_CHANGES: usize = 500;

/// The files an edit has changed: one entry per file, in the order of the first diff of each, since
/// an edit in several places comes as several diffs. Without hunks over the limit.
pub(super) fn file_patches(diffs: &[Diff]) -> Vec<FilePatch> {
    (patches_within(MAX_PATCH_BYTES, diffs).into_iter())
        .map(file_patch)
        .collect()
}

/// `patch` for a client, which has no word for "we cannot show the change".
pub(super) fn file_patch(patch: AskedPatch) -> FilePatch {
    FilePatch {
        path: patch.path,
        change: match patch.kind {
            ChangeKind::Add => FileChange::Added,
            _ => FileChange::Edited,
        },
        hunks: patch.hunks.unwrap_or_default(),
    }
}

/// Whatever their size: the user decides on them.
pub(super) fn asked_patches(diffs: &[Diff]) -> Vec<AskedPatch> {
    patches_within(usize::MAX, diffs)
}

fn patches_within(mut left: usize, diffs: &[Diff]) -> Vec<AskedPatch> {
    let mut patches: Vec<AskedPatch> = Vec::new();
    for diff in diffs {
        let old = diff.old_text.as_deref();
        let found = hunks(old.unwrap_or_default(), &diff.new_text);
        let bytes: usize = found.iter().flat_map(|h| &h.lines).map(String::len).sum();
        let fits = bytes <= left;
        if fits {
            left -= bytes;
        }
        let found = fits.then_some(found);
        match patches.iter_mut().find(|p| p.path == diff.path) {
            // All hunks of a file or none: half a patch would look like the whole.
            Some(patch) => {
                patch.hunks = patch.hunks.take().zip(found).map(|(mut all, more)| {
                    all.extend(more);
                    all
                });
            }
            None => patches.push(AskedPatch {
                path: diff.path.clone(),
                kind: match old {
                    None => ChangeKind::Add,
                    Some(_) => ChangeKind::Update { move_path: None },
                },
                hunks: found,
            }),
        }
    }
    patches
}

fn hunks(old: &str, new: &str) -> Vec<PatchHunk> {
    // With their line ends, so that a missing last one is a change too.
    let old: Vec<&str> = old.split_inclusive('\n').collect();
    let new: Vec<&str> = new.split_inclusive('\n').collect();
    let start = (old.iter().zip(&new)).take_while(|(a, b)| a == b).count();
    let end = (old[start..].iter().rev())
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (old_mid, new_mid) = (&old[start..old.len() - end], &new[start..new.len() - end]);
    let mut lines = vec![b' '; start];
    lines.extend(changes(old_mid, new_mid));
    lines.extend(std::iter::repeat_n(b' ', end));

    let mut hunks: Vec<PatchHunk> = Vec::new();
    let (mut i, mut j) = (0, 0);
    // Where the last hunk ends if nothing more changes, as an index into `lines`.
    let mut until = 0;
    let mut next_change = next_changes(&lines);
    for (at, sign) in lines.iter().enumerate() {
        let change = next_change.next().expect("one per line");
        // One that would begin right after the last one goes on with it.
        if change <= at + CONTEXT && (hunks.is_empty() || at > until) {
            hunks.push(PatchHunk {
                old_start: i as u32 + 1,
                new_start: j as u32 + 1,
                lines: Vec::new(),
            });
        }
        if change <= at + CONTEXT {
            until = until.max(change + 1 + CONTEXT);
        }
        let text = if *sign == b'+' { new[j] } else { old[i] };
        if at < until {
            let text = text.strip_suffix('\n').unwrap_or(text);
            let hunk = hunks.last_mut().expect("begun above");
            hunk.lines.push(format!("{}{text}", *sign as char));
        }
        i += usize::from(*sign != b'+');
        j += usize::from(*sign != b'-');
    }
    hunks
}

/// For each line, the index of the first changed line from there on (`usize::MAX / 2`: none).
fn next_changes(lines: &[u8]) -> impl Iterator<Item = usize> {
    let mut next = usize::MAX / 2;
    let mut all: Vec<usize> = (lines.iter().enumerate().rev())
        .map(|(at, sign)| {
            if *sign != b' ' {
                next = at;
            }
            next
        })
        .collect();
    all.reverse();
    all.into_iter()
}

/// The sign of each line of the patch from `old` to `new` (Myers' shortest edit).
fn changes(old: &[&str], new: &[&str]) -> Vec<u8> {
    // Numbers compare faster than lines.
    let mut numbers = HashMap::new();
    let mut number = |line| {
        let next = numbers.len();
        *numbers.entry(line).or_insert(next)
    };
    let a: Vec<usize> = old.iter().copied().map(&mut number).collect();
    let b: Vec<usize> = new.iter().copied().map(&mut number).collect();
    let (n, m) = (a.len() as isize, b.len() as isize);
    let whole = || {
        let mut signs = vec![b'-'; a.len()];
        signs.resize(a.len() + b.len(), b'+');
        signs
    };
    if n == 0 || m == 0 {
        return whole();
    }

    // reach[k]: how far into `a` the best path on diagonal `k` (= x - y) gets with `d` changes.
    let max = MAX_CHANGES.min(a.len() + b.len()) as isize;
    let at = |k: isize| (k + max + 1) as usize;
    let mut reach = vec![0isize; 2 * max as usize + 3];
    let mut steps: Vec<Vec<isize>> = Vec::new();
    let down = |reach: &[isize], k: isize, d: isize| {
        k == -d || (k != d && reach[at(k - 1)] < reach[at(k + 1)])
    };
    let found = (0..=max).any(|d| {
        steps.push(reach[at(-d - 1)..=at(d + 1)].to_vec());
        (-d..=d).step_by(2).any(|k| {
            let mut x = match down(&reach, k, d) {
                true => reach[at(k + 1)],
                false => reach[at(k - 1)] + 1,
            };
            while x < n && x - k < m && a[x as usize] == b[(x - k) as usize] {
                x += 1;
            }
            reach[at(k)] = x;
            x >= n && x - k >= m
        })
    });
    if !found {
        return whole();
    }

    // Back from the end, one change per step.
    let mut signs = Vec::new();
    let (mut x, mut y) = (n, m);
    for (d, step) in steps.iter().enumerate().rev() {
        let d = d as isize;
        let k = x - y;
        let of = |k: isize| step[(k + d + 1) as usize];
        let down = k == -d || (k != d && of(k - 1) < of(k + 1));
        let from = if down { k + 1 } else { k - 1 };
        let (from_x, from_y) = match d {
            0 => (0, 0),
            _ => (of(from), of(from) - from),
        };
        while x > from_x && y > from_y {
            signs.push(b' ');
            (x, y) = (x - 1, y - 1);
        }
        if d > 0 {
            signs.push(if down { b'+' } else { b'-' });
            (x, y) = (from_x, from_y);
        }
    }
    signs.reverse();
    signs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diff(path: &str, old: Option<&str>, new: &str) -> Diff {
        Diff {
            path: path.into(),
            old_text: old.map(str::to_owned),
            new_text: new.into(),
        }
    }

    /// `old` with the hunks applied, checking every line they name.
    fn apply(old: &str, hunks: &[PatchHunk]) -> String {
        let old: Vec<&str> = old.lines().collect();
        let mut new: Vec<&str> = Vec::new();
        let mut at = 0;
        for hunk in hunks {
            while at + 1 < hunk.old_start as usize {
                new.push(old[at]);
                at += 1;
            }
            assert_eq!(new.len() + 1, hunk.new_start as usize);
            for line in &hunk.lines {
                let (sign, text) = line.split_at(1);
                if sign != "+" {
                    assert_eq!(old[at], text);
                    at += 1;
                }
                if sign != "-" {
                    new.push(text);
                }
            }
        }
        new.extend(&old[at..]);
        new.join("\n")
    }

    #[test]
    fn a_change_is_shown_with_three_lines_around_it() {
        let old: String = (1..=30).map(|n| format!("{n}\n")).collect();
        let new = old.replace("\n10\n", "\nten\n").replace("\n25\n", "\n");
        let hunks = hunks(&old, &new);
        assert_eq!(hunks.len(), 2);
        assert_eq!((hunks[0].old_start, hunks[0].new_start), (7, 7));
        assert_eq!(
            hunks[0].lines,
            [" 7", " 8", " 9", "-10", "+ten", " 11", " 12", " 13"]
        );
        assert_eq!((hunks[1].old_start, hunks[1].new_start), (22, 22));
        assert_eq!(
            hunks[1].lines,
            [" 22", " 23", " 24", "-25", " 26", " 27", " 28"]
        );
    }

    #[test]
    fn close_changes_share_a_hunk() {
        let old: String = (1..=20).map(|n| format!("{n}\n")).collect();
        let near = old.replace("\n5\n", "\na\n").replace("\n12\n", "\nb\n");
        assert_eq!(hunks(&old, &near).len(), 1);
        let apart = old.replace("\n5\n", "\na\n").replace("\n13\n", "\nb\n");
        assert_eq!(hunks(&old, &apart).len(), 2);
    }

    #[test]
    fn patches_lead_from_the_old_text_to_the_new_one() {
        // xorshift: the same texts in every run.
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut random = move |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        for _ in 0..500 {
            let mut text = |lines: u64| -> String {
                (0..random(lines))
                    .map(|_| format!("{}\n", random(6)))
                    .collect()
            };
            let (old, new) = (text(40), text(40));
            let hunks = hunks(&old, &new);
            assert_eq!(apply(&old, &hunks), new.trim_end_matches('\n'), "{old:?}");
        }
    }

    #[test]
    fn a_patch_is_the_shortest() {
        let signs = |old: &str, new: &str| {
            let split = |s: &'static str| s.split("").filter(|c| !c.is_empty()).collect::<Vec<_>>();
            let leak = |s: &str| -> &'static str { s.to_owned().leak() };
            let signs = changes(&split(leak(old)), &split(leak(new)));
            signs.iter().filter(|s| **s != b' ').count()
        };
        assert_eq!(signs("ABCABBA", "CBABAC"), 5);
        assert_eq!(signs("abcdef", "abxdef"), 2);
        assert_eq!(signs("xaxbxc", "abc"), 3);
    }

    #[test]
    fn too_many_changes_are_shown_as_one_block() {
        let old: String = (0..2000).map(|n| format!("a{n}\n")).collect();
        let new: String = (0..2000).map(|n| format!("b{n}\n")).collect();
        let hunks = hunks(&old, &new);
        assert_eq!((hunks.len(), hunks[0].lines.len()), (1, 4000));
        assert_eq!(apply(&old, &hunks), new.trim_end());
    }

    #[test]
    fn new_files_line_ends_and_no_change() {
        let add = file_patches(&[diff("/n", None, "a\nb\n")]);
        assert_eq!(add[0].change, FileChange::Added);
        let added = &add[0].hunks;
        assert_eq!((added[0].old_start, added[0].new_start), (1, 1));
        assert_eq!(added[0].lines, ["+a", "+b"]);
        assert_eq!(hunks("a", "a\n")[0].lines, ["-a", "+a"]);
        assert_eq!(hunks("a\n", "")[0].lines, ["-a"]);
        assert_eq!(hunks("a\n", "a\n"), []);
    }

    #[test]
    fn several_diffs_of_a_file_are_one_patch_and_a_large_one_hides_only_itself() {
        let big = "x\n".repeat(MAX_PATCH_BYTES);
        let diffs = [
            diff("/a", Some("1\n"), "2\n"),
            diff("/b", None, &big),
            diff("/a", Some("3\n"), "4\n"),
        ];
        let patches = file_patches(&diffs);
        assert_eq!(patches.len(), 2);
        assert_eq!(patches[0].hunks.len(), 2);
        assert_eq!(patches[1].hunks, []);
        let asked = asked_patches(&diffs);
        assert_eq!(
            asked[1].hunks.as_ref().unwrap()[0].lines.len(),
            MAX_PATCH_BYTES
        );
    }
}
