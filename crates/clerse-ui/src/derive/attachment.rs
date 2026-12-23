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
/// the unchanged stretch before it counted (UX page `renderDiff`). `next`: the first line of the
/// file not yet shown or counted (`None`: not known), before this edit and then after it.
pub(super) fn patch_rows(
    patch: &[clerse_protocol::PatchHunk],
    next: &mut Option<u32>,
) -> Vec<DiffLine> {
    let mut rows = vec![];
    for (i, h) in patch.iter().enumerate() {
        let gap = next.map_or(0, |n| h.old_start.saturating_sub(n));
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
        // The next hunk counts in the same old file; the next edit in the file this one made.
        *next = Some(if i + 1 < patch.len() { old } else { new });
    }
    rows
}

/// One file's `edits` as one diff, in the order they were made (artifact `editLines`). One that
/// did not apply comes alone, under a banner that says why.
fn diff_body(edits: &[&ToolCall]) -> Body {
    let first = edits[0];
    let mut next = Some(1);
    let rows = |t: &&ToolCall| {
        if patched(t) == 0 {
            // Numbered from 1 in its own text: where it stands in the file is not known.
            next = None;
            let (old, new) = edit_strings(t);
            return unified(&old, &new);
        }
        let mut rows = vec![];
        for f in &t.files {
            // An edit of several files comes alone: each is counted from its own first line.
            if t.files.len() > 1 {
                next = Some(1);
            }
            rows.extend(patch_rows(&f.hunks, &mut next));
        }
        rows
    };
    // The CLI's patch when it gave one, else what the call asked for.
    let hunks = |t: &&ToolCall| match patched(t) {
        0 => (t.input.get("edits").and_then(Value::as_array)).map_or(1, |e| e.len().max(1)),
        n => n,
    };
    let banner = if rejected(first) {
        Some(DiffBanner {
            text: "You rejected this edit. Nothing changed.".to_string(),
            failed: false,
        })
    } else if failed_edit(first) {
        Some(DiffBanner {
            text: format!(
                "Edit did not apply: {}. Nothing changed.",
                reason(first).trim_end_matches('.')
            ),
            failed: true,
        })
    } else {
        None
    };
    Body::Unified {
        path: edit_path(first),
        rows: edits.iter().flat_map(rows).collect(),
        new_file: patched(first) == 0 && writes_whole_file(first),
        hunks: edits.iter().map(hunks).sum(),
        banner,
    }
}

/// What `uses` open as: one tool use, or the edits of one file that show as one diff
/// (`NodeContent::diff_of`). Never empty.
pub(crate) fn attachment_window(id: WinId, uses: &[&ToolCall], rect: Rect) -> Win {
    let t = uses[0];
    let kind = attach_kind(t.kind).unwrap_or(WinKind::File);
    let lines = |s: &str| shown(s).lines().map(str::to_string).collect::<Vec<_>>();
    let (title, body) = match kind {
        WinKind::Diff => (
            edit_target_of(&file_name(&edit_path(t)), t.files.len()),
            diff_body(uses),
        ),
        WinKind::Terminal => {
            let cmd = shown(&str_of(&t.input, "command")).into_owned();
            let mut out = vec![format!("$ {cmd}")];
            out.extend(t.result.as_deref().map(lines).unwrap_or_default());
            let footer = t
                .result
                .as_ref()
                .map(|_| match t.stop(false) {
                    Some(stop) => stop_word(stop),
                    None if t.is_error => "failed",
                    None => "ok",
                })
                .map(str::to_string);
            (
                cmd,
                Body::Terminal {
                    lines: out.into(),
                    footer,
                },
            )
        }
        _ => {
            let path = str_of(&t.input, "file_path");
            let (first, lines) = read_lines(&shown(t.result.as_deref().unwrap_or("")));
            (
                file_name(&path),
                Body::Code {
                    lang: CodeLang::of_path(&path),
                    lines: lines.into(),
                    first,
                    footer: None,
                },
            )
        }
    };
    Win {
        meta: stat(uses),
        ..Win::new(id, kind, title, rect, body)
    }
}

/// The lines of a Read's result and the number the first one has. Claude numbers them itself
/// (`cat -n`: a right-aligned number, then a tab or an arrow); that prefix is taken off so the
/// card draws its own gutter. A line without one stays as it is: the mark where the daemon cut a long
/// result, a note of the CLI at the end.
fn read_lines(result: &str) -> (u32, Vec<String>) {
    let split = |l: &str| -> Option<(u32, String)> {
        let rest = l.trim_start();
        let digits = rest.find(|c: char| !c.is_ascii_digit())?;
        let n = rest[..digits].parse().ok()?;
        let body = rest[digits..].strip_prefix(['\t', '\u{2192}'])?;
        Some((n, body.to_string()))
    };
    let first = result.lines().find(|l| !l.trim().is_empty());
    let Some((first, _)) = first.and_then(split) else {
        return (1, result.lines().map(str::to_string).collect());
    };
    let body = |l: &str| split(l).map_or_else(|| l.to_string(), |(_, b)| b);
    (first, result.lines().map(body).collect())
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

/// How many hunks the CLI gave for edit `t`: 0 when it gave no patch.
pub(super) fn patched(t: &ToolCall) -> usize {
    t.files.iter().map(|f| f.hunks.len()).sum()
}

/// (old, new) text of an edit tool: see [`edit_pair`].
pub(crate) fn edit_strings(t: &ToolCall) -> (String, String) {
    edit_pair(&t.input)
}

/// (old, new) text of an edit's input: its [`edit_pairs`], joined.
pub(crate) fn edit_pair(input: &Value) -> (String, String) {
    let (old, new): (Vec<_>, Vec<_>) = edit_pairs(input).0.into_iter().unzip();
    (old.join("\n"), new.join("\n"))
}

/// The texts an edit's input takes out and puts in, in order, and the keys it says them by: a whole
/// file's `content` (all new), a notebook cell's `new_source` (all new: what it replaces is not
/// said), a list of `edits`, or one `old_string` and `new_string`.
pub(crate) fn edit_pairs(input: &Value) -> (Vec<(&str, &str)>, &'static [&'static str]) {
    fn pair(edit: &Value) -> (&str, &str) {
        let text = |key| edit.get(key).and_then(Value::as_str).unwrap_or("");
        (text("old_string"), text("new_string"))
    }
    for key in [&["content"], &["new_source"]] {
        if let Some(new) = input.get(key[0]).and_then(Value::as_str) {
            return (vec![("", new)], key);
        }
    }
    match input.get("edits").and_then(Value::as_array) {
        Some(edits) => (edits.iter().map(pair).collect(), &["edits"]),
        None => (vec![pair(input)], &["old_string", "new_string"]),
    }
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
        let mut next = Some(1);
        let patch = [
            hunk(
                2,
                2,
                &[" a", "-b", "+c", "+d", "\\ No newline at end of file"],
            ),
            hunk(20, 21, &["-e"]),
        ];
        let rows = patch_rows(&patch, &mut next);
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
        assert_eq!(next, Some(21), "the next edit counts in the new file");
    }

    /// A file edited twice is one diff: the second edit's unchanged stretch is counted from where
    /// the first one ended, in the file the first one made.
    #[test]
    fn two_edits_of_a_file_are_one_diff() {
        let edit = |old_start, new_start, lines: &[&str]| ToolCall {
            name: "Edit".into(),
            kind: ToolKind::Edit,
            input: serde_json::json!({"file_path": "/w/a.rs"}),
            result: Some("ok".into()),
            files: vec![clerse_protocol::FilePatch {
                path: "/w/a.rs".into(),
                hunks: vec![clerse_protocol::PatchHunk {
                    old_start,
                    new_start,
                    lines: lines.iter().map(|l| l.to_string()).collect(),
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let edits = [edit(1, 1, &["-a", "+b", "+c"]), edit(5, 5, &["-d", "+e"])];
        let w = attachment_window(0, &edits.each_ref(), ZERO);
        assert_eq!(w.meta.as_deref(), Some("+3 \u{2212}2"));
        let Body::Unified { rows, hunks, .. } = w.body else {
            panic!("a diff")
        };
        let text: Vec<_> = rows.iter().map(|r| (r.number, r.text.as_str())).collect();
        assert_eq!(
            text,
            [
                (1, "a"),
                (1, "b"),
                (2, "c"),
                (0, "\u{22ef} 2 unchanged lines"),
                (5, "d"),
                (5, "e"),
            ]
        );
        assert_eq!(hunks, 2);
    }

    #[test]
    fn a_long_read_cut_by_the_daemon_keeps_its_line_numbers() {
        let cut = format!(
            "     7\tfn a() {{\n     8\t\n     9\t}}\n{}",
            clerse_protocol::CUT_MARK.trim()
        );
        let (first, lines) = read_lines(&cut);
        assert_eq!(first, 7);
        assert_eq!(
            lines,
            ["fn a() {", "", "}", clerse_protocol::CUT_MARK.trim()]
        );
        // No numbers at its start: the text as it is.
        let plain = "File is empty\n1\tx";
        assert_eq!(
            read_lines(plain),
            (1, vec!["File is empty".into(), "1\tx".into()])
        );
    }
}
