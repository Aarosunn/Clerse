//! What a tool use opens as a window: an edit as diff rows, a command's output, a read's lines.

use super::*;

/// An edit as diff rows: the old lines removed, then the new lines added, each numbered from 1
/// in its own text (the file is not read, so these are relative to the edit, not the file).
pub(crate) fn unified(old: &str, new: &str) -> Vec<DiffLine> {
    let rows = |s: &str, kind| {
        s.lines()
            .enumerate()
            .map(|(i, l)| DiffLine {
                new_number: None,
                number: i as u32 + 1,
                text: l.to_string(),
                kind,
            })
            .collect::<Vec<_>>()
    };
    let mut v = rows(old, DiffKind::Removed);
    v.extend(rows(new, DiffKind::Added));
    v
}

/// An edit's rows from the CLI's patch: each hunk's lines under their numbers in the file, with
/// the unchanged stretch before it counted (UX page `renderDiff`).
pub(super) fn patch_rows(patch: &[clerse_protocol::PatchHunk]) -> Vec<DiffLine> {
    let mut rows = vec![];
    // The first old line not yet shown or counted.
    let mut next = 1;
    for h in patch {
        let gap = h.old_start.saturating_sub(next);
        if gap > 0 {
            let s = if gap > 1 { "s" } else { "" };
            rows.push(DiffLine {
                number: 0,
                new_number: None,
                text: format!("\u{22ef} {gap} unchanged line{s}"),
                kind: DiffKind::Gap,
            });
        }
        let (mut old, mut new) = (h.old_start, h.new_start);
        for line in &h.lines {
            let mut chars = line.chars();
            let mark = chars.next();
            let text = chars.as_str().to_string();
            let (number, new_number, kind) = match mark {
                Some(' ') => (old, Some(new), DiffKind::Context),
                Some('-') => (old, None, DiffKind::Removed),
                Some('+') => (new, None, DiffKind::Added),
                // `\ No newline at end of file`.
                _ => continue,
            };
            old += u32::from(kind != DiffKind::Added);
            new += u32::from(kind != DiffKind::Removed);
            rows.push(DiffLine {
                number,
                new_number,
                text,
                kind,
            });
        }
        next = old;
    }
    rows
}

pub(crate) fn attachment_window(id: WinId, t: &ToolCall, rect: Rect) -> Win {
    let kind = attach_kind(t.kind).unwrap_or(WinKind::File);
    let lines = |s: &str| s.lines().map(str::to_string).collect::<Vec<_>>();
    let (title, body) = match kind {
        WinKind::Diff => {
            let (old, new) = edit_strings(t);
            let path = edit_path(t);
            // The CLI's patch when it gave one, else what the call asked for.
            let patched: usize = t.files.iter().map(|f| f.hunks.len()).sum();
            let hunks = match patched {
                0 => (t.input.get("edits").and_then(Value::as_array)).map_or(1, |e| e.len().max(1)),
                n => n,
            };
            let banner = if rejected(t) {
                Some(DiffBanner {
                    text: "You rejected this edit. Nothing changed.".to_string(),
                    failed: false,
                })
            } else if failed_edit(t) {
                Some(DiffBanner {
                    text: format!(
                        "Edit did not apply: {}. Nothing changed.",
                        reason(t).trim_end_matches('.')
                    ),
                    failed: true,
                })
            } else {
                None
            };
            (
                edit_target_of(&file_name(&path), t.files.len()),
                Body::Unified {
                    rows: if patched == 0 {
                        unified(&old, &new)
                    } else {
                        t.files.iter().flat_map(|f| patch_rows(&f.hunks)).collect()
                    },
                    new_file: patched == 0 && writes_whole_file(t),
                    hunks,
                    path,
                    banner,
                },
            )
        }
        WinKind::Terminal => {
            let cmd = str_of(&t.input, "command");
            let mut out = vec![format!("$ {cmd}")];
            out.extend(t.result.as_deref().map(lines).unwrap_or_default());
            let footer = t
                .result
                .as_ref()
                .map(|_| if t.is_error { "failed" } else { "ok" }.to_string());
            (cmd, Body::Terminal { lines: out, footer })
        }
        _ => {
            let path = str_of(&t.input, "file_path");
            let (first, lines) = read_lines(t.result.as_deref().unwrap_or(""));
            (
                file_name(&path),
                Body::Code {
                    lang: CodeLang::of_path(&path),
                    lines,
                    first,
                    footer: None,
                },
            )
        }
    };
    Win {
        id,
        section: None,
        kind,
        title,
        meta: stat(t),
        status: TabStatus::None,
        turn_time: None,
        mode: None,
        folded: false,
        stack: None,
        dimmed: false,
        clay: false,
        own: false,
        scroll_end: false,
        picked: false,
        linked: false,
        about: None,
        agents: None,
        scale: 1.0,
        branch: None,
        pane: None,
        rect,
        body,
    }
}

/// The lines of a Read's result and the number the first one has. Claude numbers them itself
/// (`cat -n`: a right-aligned number, then a tab or an arrow); that prefix is taken off so the
/// card draws its own gutter.
fn read_lines(result: &str) -> (u32, Vec<String>) {
    let split = |l: &str| -> Option<(u32, String)> {
        let rest = l.trim_start();
        let digits = rest.find(|c: char| !c.is_ascii_digit())?;
        let n = rest[..digits].parse().ok()?;
        let body = rest[digits..].strip_prefix(['\t', '\u{2192}'])?;
        Some((n, body.to_string()))
    };
    let lines: Vec<&str> = result.lines().collect();
    let numbered: Option<Vec<(u32, String)>> = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| split(l))
        .collect();
    match numbered {
        Some(n) if !n.is_empty() => (
            n[0].0,
            lines
                .iter()
                .map(|l| split(l).map_or_else(String::new, |(_, b)| b))
                .collect(),
        ),
        _ => (1, lines.iter().map(|l| l.to_string()).collect()),
    }
}

pub(crate) fn attach_kind(tool: ToolKind) -> Option<WinKind> {
    match tool {
        ToolKind::Edit => Some(WinKind::Diff),
        ToolKind::Command => Some(WinKind::Terminal),
        ToolKind::Read => Some(WinKind::File),
        _ => None,
    }
}

pub(crate) fn str_of(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

/// (old, new) text of an edit tool: see [`edit_pair`].
pub(crate) fn edit_strings(t: &ToolCall) -> (String, String) {
    edit_pair(&t.input)
}

/// What an edit's input says it changes, by the keys it has: a whole file's `content` (all new),
/// a list of `edits` (joined), or one `old_string` and `new_string`.
pub(crate) fn edit_pair(input: &Value) -> (String, String) {
    if input.get("content").is_some() {
        return (String::new(), str_of(input, "content"));
    }
    if let Some(edits) = input.get("edits").and_then(Value::as_array) {
        let join = |k: &str| {
            let parts: Vec<String> = edits.iter().map(|e| str_of(e, k)).collect();
            parts.join("\n")
        };
        return (join("old_string"), join("new_string"));
    }
    (str_of(input, "old_string"), str_of(input, "new_string"))
}

/// The edit made a file, or replaced all of one.
pub(super) fn writes_whole_file(t: &ToolCall) -> bool {
    t.input.get("content").is_some()
        || (t.files.first()).is_some_and(|f| f.change == FileChange::Added)
}

/// The first file an edit names: the one it changed, else the one it asked for.
fn edit_path(t: &ToolCall) -> String {
    (t.files.first()).map_or_else(|| target(&t.input), |f| f.path.clone())
}

pub(super) fn edit_target(t: &ToolCall) -> String {
    edit_target_of(&edit_path(t), t.files.len())
}

/// "a.rs", or "a.rs +2" when the edit changed two more files.
fn edit_target_of(first: &str, files: usize) -> String {
    match files {
        0 | 1 => first.to_string(),
        n => format!("{first} +{}", n - 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_numbers_its_rows_from_the_file_and_counts_what_it_skips() {
        let hunk = |old_start, new_start, lines: &[&str]| clerse_protocol::PatchHunk {
            old_start,
            new_start,
            lines: lines.iter().map(|l| l.to_string()).collect(),
        };
        let rows = patch_rows(&[
            hunk(
                2,
                2,
                &[" a", "-b", "+c", "+d", "\\ No newline at end of file"],
            ),
            hunk(20, 21, &["-e"]),
        ]);
        let got: Vec<_> = (rows.iter())
            .map(|r| (r.number, r.new_number, r.kind, r.text.as_str()))
            .collect();
        use DiffKind::*;
        assert_eq!(
            got,
            [
                (0, None, Gap, "\u{22ef} 1 unchanged line"),
                (2, Some(2), Context, "a"),
                (3, None, Removed, "b"),
                (3, None, Added, "c"),
                (4, None, Added, "d"),
                (0, None, Gap, "\u{22ef} 16 unchanged lines"),
                (20, None, Removed, "e"),
            ]
        );
    }
}
