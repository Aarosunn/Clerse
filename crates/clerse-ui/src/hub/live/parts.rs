//! Small builders shared by the screens.

use super::*;

pub(super) fn s(x: &str) -> String {
    x.to_string()
}

pub(super) fn t(x: &str) -> Span {
    Span::plain(x)
}

pub(super) fn btn(key: &str, label: &str, style: BtnStyle) -> Btn {
    Btn {
        key: s(key),
        label: s(label),
        style,
    }
}

pub(super) fn hint(keys: &str, label: &str) -> Hint {
    Hint {
        keys: s(keys),
        label: s(label),
    }
}

pub(super) fn head(label: &str, count: usize) -> Head {
    Head {
        label: s(label),
        count: Some(count as u32),
        unit: None,
    }
}

pub(super) fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

/// "4 min", "1 h", "now", "Nov 25": `relative_time` without "ago".
pub(super) fn short(at: i64, now: i64) -> String {
    match relative_time(at, now).as_str() {
        "just now" => "now".into(),
        r => r.strip_suffix(" ago").unwrap_or(r).to_string(),
    }
}

pub(super) fn secs_left(r: &PermissionRequest, now: i64) -> u64 {
    secs_until(r.deadline_ms, now)
}

/// Whole seconds left until `deadline_ms`, rounded up (1 ms left reads 1 s), never below 0:
/// every countdown in the Hub (the inbox, the list's waiting pill) reads this.
pub(super) fn secs_until(deadline_ms: i64, now: i64) -> u64 {
    ((deadline_ms - now).max(0) as u64).div_ceil(1000)
}

/// How a request reads: card title, command, inbox row text, kind word and glyph.
pub(super) struct Ask {
    pub(super) title: String,
    pub(super) command: String,
    pub(super) row: String,
    pub(super) kind: &'static str,
    pub(super) glyph: Glyph,
}

pub(super) fn ask(r: &PermissionRequest) -> Ask {
    let tool = r.tool_name.as_str();
    let tgt = target(&r.input);
    let (title, kind, glyph) = match tool {
        "Bash" => (
            "Allow Claude to run this command?".into(),
            "Command",
            Glyph::Terminal,
        ),
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => (
            "Allow Claude to edit this file?".into(),
            "Edit",
            Glyph::Diff,
        ),
        "WebFetch" | "WebSearch" => (
            format!("Allow Claude to use {tool}?"),
            "Network",
            Glyph::Search,
        ),
        _ if is_question(r) => (
            questions(r)
                .first()
                .map_or_else(|| "Claude has a question".into(), |q| q.question.clone()),
            "Question",
            Glyph::Message,
        ),
        _ => (format!("Allow Claude to use {tool}?"), "Other", Glyph::Info),
    };
    let command = if is_question(r) {
        questions(r)
            .first()
            .map(|q| q.header.clone())
            .unwrap_or_default()
    } else if tgt.is_empty() {
        serde_json::to_string(&r.input).unwrap_or_default()
    } else {
        tgt.clone()
    };
    let row = match tool {
        "Bash" => command.clone(),
        _ if is_question(r) => title.clone(),
        _ => format!("{tool} {tgt}").trim().to_string(),
    };
    Ask {
        title,
        command,
        row,
        kind,
        glyph,
    }
}

pub(super) fn glyph_of(tool: &ToolCall) -> Glyph {
    match attach_kind(&tool.name) {
        Some(WinKind::Diff) => Glyph::Diff,
        Some(WinKind::Terminal) => Glyph::Terminal,
        _ => Glyph::FileText,
    }
}

/// Lines added and removed by an edit tool.
pub(super) fn delta(tool: &ToolCall) -> (u32, u32) {
    let (old, new) = edit_strings(tool);
    (new.lines().count() as u32, old.lines().count() as u32)
}

/// "ok", "failed", "running", "+3 −1", "12 lines".
pub(super) fn tool_meta(tool: &ToolCall) -> String {
    if tool.is_error {
        return "failed".into();
    }
    match (attach_kind(&tool.name), &tool.result) {
        (Some(WinKind::Diff), _) => {
            let (a, r) = delta(tool);
            if r == 0 {
                format!("+{a}")
            } else {
                format!("+{a} \u{2212}{r}")
            }
        }
        (_, None) => "running".into(),
        (Some(WinKind::Terminal), Some(_)) => "ok".into(),
        (_, Some(out)) => plural(out.lines().count(), "line"),
    }
}

pub(super) fn file_row(tool: &ToolCall) -> FileRow {
    let kind = attach_kind(&tool.name);
    let path = str_of(&tool.input, "file_path");
    let (name, hint) = match kind {
        Some(WinKind::Terminal) => (str_of(&tool.input, "command"), None),
        _ => (
            file_name(&path),
            std::path::Path::new(&path)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .filter(|p| !p.is_empty()),
        ),
    };
    let meta = match kind {
        Some(WinKind::Diff) if !tool.is_error => {
            let (a, r) = delta(tool);
            RowMeta::Delta(a, r)
        }
        _ => RowMeta::Text(tool_meta(tool)),
    };
    FileRow {
        glyph: glyph_of(tool),
        name,
        hint,
        meta,
    }
}
