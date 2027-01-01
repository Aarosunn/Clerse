use super::format::grouped;
use super::*;
use crate::canvas::changes::ChangedFile;
use crate::canvas::scene::Hunks;
use clerse_protocol::{FilePatch, PatchCut, PatchHunk, PatchSize, ToolOutput};

fn unnumbered(text: &str, kind: DiffKind) -> impl Iterator<Item = DiffLine> {
    text.lines().map(move |l| DiffLine {
        number: None,
        new_number: None,
        text: l.to_string(),
        kind,
    })
}

pub(crate) fn unified(old: &str, new: &str) -> Vec<DiffLine> {
    unnumbered(old, DiffKind::Removed)
        .chain(unnumbered(new, DiffKind::Added))
        .collect()
}

fn whole_file(text: &str) -> Vec<DiffLine> {
    let mut rows: Vec<_> = unnumbered(text, DiffKind::Added).collect();
    for (row, n) in rows.iter_mut().zip(1..) {
        row.number = Some(n);
    }
    rows
}

pub(super) fn patch_rows(patch: &[PatchHunk], next: &mut Option<u32>) -> Vec<DiffLine> {
    let mut rows = vec![];
    add_patch(patch, next, &mut rows, &mut vec![]);
    rows
}

fn gap(says: &str) -> DiffLine {
    DiffLine {
        number: None,
        new_number: None,
        text: format!("\u{2026} {says}"),
        kind: DiffKind::Gap,
    }
}

fn add_place(lines: Vec<DiffLine>, rows: &mut Vec<DiffLine>, places: &mut Vec<usize>) {
    if !lines.is_empty() {
        places.push(rows.len());
        rows.extend(lines);
    }
}

fn add_patch(
    patch: &[PatchHunk],
    next: &mut Option<u32>,
    rows: &mut Vec<DiffLine>,
    places: &mut Vec<usize>,
) {
    for (i, h) in patch.iter().enumerate() {
        let unchanged = next.map_or(0, |n| h.old_start.saturating_sub(n));
        if unchanged > 0 {
            let s = if unchanged > 1 { "s" } else { "" };
            rows.push(gap(&format!("{unchanged} unchanged line{s}")));
        }
        let mut lines = Vec::with_capacity(h.lines.len());
        let (mut old, mut new) = (h.old_start, h.new_start);
        for line in &h.lines {
            let mut chars = line.chars();
            let mark = chars.next();
            let text = chars.as_str().to_string();
            let (number, new_number, kind) = match mark {
                Some(' ') => (old, Some(new), DiffKind::Context),
                Some('-') => (old, None, DiffKind::Removed),
                Some('+') => (new, None, DiffKind::Added),
                _ => continue,
            };
            old += u32::from(kind != DiffKind::Added);
            new += u32::from(kind != DiffKind::Removed);
            lines.push(DiffLine {
                number: Some(number),
                new_number,
                text,
                kind,
            });
        }
        add_place(lines, rows, places);
        *next = Some(if i + 1 < patch.len() { old } else { new });
    }
}

pub(crate) fn changed_files(files: &[FilePatch]) -> std::sync::Arc<[ChangedFile]> {
    let file = |f: &FilePatch| {
        let size = f.whole_size();
        let mut rows = patch_rows(&f.hunks, &mut Some(1));
        rows.extend(rest(f));
        ChangedFile {
            path: f.path.clone().into(),
            new_file: f.change == FileChange::Added,
            added: size.added,
            removed: size.removed,
            rows: rows.into(),
        }
    };
    files.iter().map(file).collect()
}

fn rest(f: &FilePatch) -> Option<DiffLine> {
    let (size, kept) = match f.cut? {
        PatchCut::FirstPart { size, kept } => (size, kept),
        PatchCut::Unreadable => return Some(gap("the change of this file could not be read")),
    };
    let lines = f.hunks.iter().flat_map(|h| &h.lines);
    let shown = lines.filter(|l| l.starts_with(['+', '-'])).count();
    let more = (size.added + size.removed).saturating_sub(shown);
    let (s, were) = if more == 1 {
        ("", "was")
    } else {
        ("s", "were")
    };
    let lost = if kept {
        String::new()
    } else {
        format!(" {were} not kept")
    };
    let says = format!("{} more changed line{s}{lost}", grouped(more));
    (more > 0).then(|| gap(&says))
}

fn diff_body<'a>(
    edits: &[&'a ToolCall],
    whole: impl Fn(&ToolCall) -> Option<&'a ToolOutput>,
) -> Body {
    let first = edits[0];
    let mut next = Some(1);
    let (mut rows, mut places) = (vec![], vec![]);
    for t in edits {
        if patched(t) == 0 {
            next = None;
            let (old, new) = edit_strings(t);
            let lines = match writes_whole_file(t) {
                true => whole_file(&new),
                false => unified(&old, &new),
            };
            add_place(lines, &mut rows, &mut places);
            continue;
        }
        let whole = whole(t).filter(|w| !w.files.is_empty());
        let files = whole.map_or(&t.files, |w| &w.files);
        for f in files {
            if files.len() > 1 {
                next = Some(1);
            }
            add_patch(&f.hunks, &mut next, &mut rows, &mut places);
            if let Some(rest) = rest(f) {
                rows.push(rest);
                next = None;
            }
        }
    }
    let count = |t: &&ToolCall| match patched(t) {
        0 => (t.input.get("edits").and_then(Value::as_array)).map_or(1, |e| e.len().max(1)),
        n => n,
    };
    let count = edits.iter().map(count).sum();
    let (added, removed) = counts_of(edits);
    let rest_is_coming =
        |t: &&ToolCall| size_of_big(t).is_some_and(|(_, kept)| kept) && whole(t).is_none();
    let is_big = |t: &&ToolCall| size_of_big(t).is_some();
    let is_whole = !edits.iter().any(rest_is_coming);
    let hunks = if is_whole && edits.iter().any(is_big) && !places.is_empty() {
        Hunks::Jumps(places.into())
    } else {
        Hunks::Count(count)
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
    } else if (edits.iter()).any(|t| patched(t) == 0 && t.files.iter().any(is_unread)) {
        let asked = match rows.is_empty() {
            true => "",
            false => " This is what was asked for.",
        };
        Some(DiffBanner {
            text: format!("This change could not be read.{asked}"),
            failed: false,
        })
    } else {
        None
    };
    Body::Unified {
        path: edit_path(first),
        rows: rows.into(),
        added,
        removed,
        new_file: patched(first) == 0 && writes_whole_file(first),
        hunks,
        banner,
    }
}

pub(crate) fn attachment_window<'a>(
    id: WinId,
    uses: &[&'a ToolCall],
    whole: impl Fn(&ToolCall) -> Option<&'a ToolOutput>,
    rect: Rect,
) -> Win {
    let t = uses[0];
    let result = whole(t).map(|w| w.text.as_str()).or(t.result.as_deref());
    let kind = attach_kind(t.kind).unwrap_or(WinKind::File);
    let lines = |s: &str| shown(s).lines().map(str::to_string).collect::<Vec<_>>();
    let (title, body) = match kind {
        WinKind::Diff => (
            edit_target_of(&file_name(&edit_path(t)), t.files.len()),
            diff_body(uses, whole),
        ),
        WinKind::Terminal => {
            let cmd = shown(&str_of(&t.input, "command")).into_owned();
            let raw = str_of(&t.input, "raw");
            let ran = if raw.is_empty() {
                cmd.clone()
            } else {
                shown(&raw).into_owned()
            };
            let mut out = vec![format!("$ {ran}")];
            out.extend(result.map_or_default(lines));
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
            let (first, lines) = read_lines(&shown(result.unwrap_or("")));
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

/// The lines of a Read's result and the number the first one has. Claude numbers them itself (a
/// number, then a tab: `dev/fixtures/claude`); a line without one stays as it is.
fn read_lines(result: &str) -> (u32, Vec<String>) {
    let first = result.lines().find(|l| !l.trim().is_empty());
    let Some((first, _)) = first.and_then(numbered_line) else {
        return (1, result.lines().map(str::to_string).collect());
    };
    let body = |l: &str| numbered_line(l).map_or(l, |(_, b)| b).to_string();
    (first, result.lines().map(body).collect())
}

fn numbered_line(line: &str) -> Option<(u32, &str)> {
    let rest = line.trim_start();
    let digits = rest.find(|c: char| !c.is_ascii_digit())?;
    let n = rest[..digits].parse().ok()?;
    Some((n, rest[digits..].strip_prefix('\t')?))
}

pub(crate) fn is_whole_file(read: &str, text: &str) -> bool {
    let without_number = |(n, line)| {
        let (number, line) = numbered_line(line)?;
        (number == n).then_some(line)
    };
    let numbered: Option<Vec<&str>> = (1..).zip(read.lines()).map(without_number).collect();
    let is_numbered_text = |mut lines: Vec<&str>| {
        lines.pop_if(|after_the_last_break| after_the_last_break.is_empty());
        lines.into_iter().eq(text.lines())
    };
    read.lines().eq(text.lines()) || numbered.is_some_and(is_numbered_text)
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

pub(super) fn patched(t: &ToolCall) -> usize {
    patch_size(t).places
}

pub(super) fn patch_size(t: &ToolCall) -> PatchSize {
    t.files.iter().map(FilePatch::whole_size).sum()
}

pub(super) fn size_of_big(t: &ToolCall) -> Option<(PatchSize, bool)> {
    let kept = |f: &FilePatch| match f.cut {
        Some(PatchCut::FirstPart { kept, .. }) => Some(kept),
        _ => None,
    };
    let kept = t.files.iter().filter_map(kept).reduce(|a, b| a && b)?;
    Some((patch_size(t), kept))
}

pub(super) fn is_unread(f: &FilePatch) -> bool {
    f.cut == Some(PatchCut::Unreadable)
}

pub(crate) fn edit_strings(t: &ToolCall) -> (String, String) {
    edit_pair(&t.input)
}

pub(crate) fn edit_pair(input: &Value) -> (String, String) {
    let (old, new): (Vec<_>, Vec<_>) = edit_pairs(input).0.into_iter().unzip();
    (old.join("\n"), new.join("\n"))
}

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

pub(super) fn writes_whole_file(t: &ToolCall) -> bool {
    t.input.get("content").is_some()
        || (t.files.first()).is_some_and(|f| f.change == FileChange::Added)
}

pub(super) fn edit_path(t: &ToolCall) -> String {
    (t.files.first()).map_or_else(|| target(&t.input), |f| f.path.clone())
}

pub(super) fn edit_target(t: &ToolCall) -> String {
    edit_target_of(&edit_path(t), t.files.len())
}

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
            lines: lines.iter().map(std::string::ToString::to_string).collect(),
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
                (None, None, Gap, "\u{2026} 1 unchanged line"),
                (Some(2), Some(2), Context, "a"),
                (Some(3), None, Removed, "b"),
                (Some(3), None, Added, "c"),
                (Some(4), None, Added, "d"),
                (None, None, Gap, "\u{2026} 16 unchanged lines"),
                (Some(20), None, Removed, "e"),
            ]
        );
        assert_eq!(next, Some(21), "the next edit counts in the new file");
    }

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
                    lines: lines.iter().map(std::string::ToString::to_string).collect(),
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let edits = [edit(1, 1, &["-a", "+b", "+c"]), edit(5, 5, &["-d", "+e"])];
        let w = attachment_window(0, &edits.each_ref(), |_| None, ZERO);
        assert_eq!(w.meta.as_deref(), Some("+3 \u{2212}2"));
        let Body::Unified { rows, hunks, .. } = w.body else {
            panic!("a diff")
        };
        let text: Vec<_> = rows.iter().map(|r| (r.number, r.text.as_str())).collect();
        assert_eq!(
            text,
            [
                (Some(1), "a"),
                (Some(1), "b"),
                (Some(2), "c"),
                (None, "\u{2026} 2 unchanged lines"),
                (Some(5), "d"),
                (Some(5), "e"),
            ]
        );
        assert_eq!(hunks, Hunks::Count(2));
    }

    #[test]
    fn only_lines_whose_place_in_the_file_is_known_have_a_number() {
        let edit = |input: Value, hunks| ToolCall {
            name: "Edit".into(),
            kind: ToolKind::Edit,
            input,
            files: vec![clerse_protocol::FilePatch {
                path: "/w/a.rs".into(),
                hunks,
                ..Default::default()
            }],
            ..Default::default()
        };
        let replaced = serde_json::json!({"old_string": "a", "new_string": "b\nc"});
        let cell = serde_json::json!({"notebook_path": "/w/a.ipynb", "new_source": "b"});
        let whole = serde_json::json!({"file_path": "/w/a.rs", "content": "a\nb"});
        let hunk = clerse_protocol::PatchHunk {
            old_start: 1,
            new_start: 1,
            lines: vec!["-a".into(), "+b".into()],
        };
        let numbers = |edits: &[&ToolCall]| -> Vec<Option<u32>> {
            let Body::Unified { rows, .. } = attachment_window(0, edits, |_| None, ZERO).body
            else {
                panic!("a diff")
            };
            rows.iter().map(|r| r.number).collect()
        };
        let known = edit(replaced.clone(), vec![hunk]);
        let unknown = edit(replaced, vec![]);
        assert_eq!(numbers(&[&known]), [Some(1), Some(1)]);
        assert_eq!(numbers(&[&unknown]), [None; 3]);
        assert_eq!(
            numbers(&[&known, &unknown]),
            [Some(1), Some(1), None, None, None]
        );
        assert_eq!(numbers(&[&edit(cell, vec![])]), [None]);
        assert_eq!(
            numbers(&[&edit(whole, vec![])]),
            [Some(1), Some(2)],
            "the text of a whole file starts at its first line"
        );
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
        let plain = "File is empty\n1\tx";
        assert_eq!(
            read_lines(plain),
            (1, vec!["File is empty".into(), "1\tx".into()])
        );
    }

    #[test]
    fn only_a_read_of_all_its_lines_gave_the_whole_file() {
        for read in ["1\ta\n2\tb\n3\t", "1\ta\n2\tb", "a\nb\n"] {
            assert!(is_whole_file(read, "a\nb\n"), "{read:?}");
            assert!(is_whole_file(read, "a\nb"), "{read:?}");
            assert!(!is_whole_file(read, "a\nb\n\n"), "{read:?}");
            assert!(!is_whole_file(read, "a"), "{read:?}");
        }
        assert!(!is_whole_file("2\tb", "b"), "from its second line on");
        assert!(!is_whole_file("1\ta\n3\tc", "a\nc"));
    }

    #[test]
    fn a_command_card_shows_the_raw_invocation_when_given() {
        let wrapped = ToolCall {
            name: "shell".into(),
            kind: ToolKind::Command,
            input: serde_json::json!({
                "command": "cat a && cat b",
                "raw": "/usr/bin/zsh -lc 'cat a && cat b'",
                "cwd": "/p",
            }),
            result: Some("hello\n".into()),
            ..Default::default()
        };
        let win = attachment_window(0, &[&wrapped], |_| None, ZERO);
        assert_eq!(win.title, "cat a && cat b");
        let Body::Terminal { lines, .. } = win.body else {
            panic!("{:?}", win.body);
        };
        assert_eq!(lines[..], ["$ /usr/bin/zsh -lc 'cat a && cat b'", "hello"]);

        let plain = ToolCall {
            name: "Bash".into(),
            kind: ToolKind::Command,
            input: serde_json::json!({ "command": "ls" }),
            result: Some("a\n".into()),
            ..Default::default()
        };
        let win = attachment_window(0, &[&plain], |_| None, ZERO);
        assert_eq!(win.title, "ls");
        let Body::Terminal { lines, .. } = win.body else {
            panic!("{:?}", win.body);
        };
        assert_eq!(lines[..], ["$ ls", "a"]);
    }
}
