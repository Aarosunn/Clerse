//! Tool rows and their one-line groups: what a row says, how it stands, how long it ran.

use super::*;

pub(super) fn tool_row(
    n: &Node,
    index: usize,
    t: &ToolCall,
    pending: &[&PermissionRequest],
    deny_reason: Option<&str>,
    now_ms: i64,
) -> ToolRow {
    // It waits while an approval card names this tool use, or the node says it is still asking.
    let waits = pending
        .iter()
        .any(|r| r.tool_use_id.as_deref() == Some(t.id.as_str()))
        || t.permission
            .as_ref()
            .is_some_and(|p| p.outcome == PermissionOutcome::Pending);
    let running = t.result.is_none() && n.status == NodeStatus::Streaming && !waits;
    let (verb, target) = match t.name.as_str() {
        // One line only: a heredoc would make the row several lines tall.
        "Bash" => (
            "$".to_string(),
            str_of(&t.input, "command")
                .lines()
                .next()
                .unwrap_or("")
                .to_string(),
        ),
        "MultiEdit" => ("Edit".to_string(), str_of(&t.input, "file_path")),
        "Grep" | "Glob" => ("Search".to_string(), str_of(&t.input, "pattern")),
        name => (name.to_string(), target(&t.input)),
    };
    ToolRow {
        verb,
        target,
        // A denied, deferred, timed-out, or replied-denied tool says so where its counts were (M37).
        stat: if let Some(why) = rejection_stat(t, deny_reason) {
            Some(why)
        } else if failed_edit(t) {
            Some(format!("did not apply \u{b7} {}", reason(t)))
        } else if t.name == "Bash" && t.is_error {
            let r = reason(t);
            (!r.is_empty()).then_some(r)
        } else {
            stat(t)
        },
        time: if t.result.is_none() && n.status != NodeStatus::Streaming {
            Some("not run".into())
        } else {
            tool_time(t, running, now_ms)
        },
        state: match (&t.result, t.is_error) {
            (_, true) => ToolState::Failed,
            (Some(_), _) => ToolState::Done,
            (None, _) if n.status == NodeStatus::Streaming && waits => ToolState::Waiting,
            (None, _) if n.status == NodeStatus::Streaming => ToolState::Running,
            (None, _) => ToolState::Stopped,
        },
        index,
        opens: attach_kind(&t.name).is_some(),
        also: None,
    }
}

/// The user denied the tool, or the approval timed out (the daemon's typed outcome).
pub(crate) fn rejected(t: &ToolCall) -> bool {
    rejection_label(t).is_some()
}

/// Quiet label for a denied or timed-out tool call (M37).
pub(super) fn rejection_label(t: &ToolCall) -> Option<&'static str> {
    match t.permission.as_ref().map(|p| p.outcome) {
        Some(PermissionOutcome::Denied) => Some("denied"),
        Some(PermissionOutcome::TimedOut) => Some("timed out"),
        _ => None,
    }
}

/// Format M37 rejection label plus optional `you: “text”` subline from `permission_resolved.reason`.
pub(crate) fn rejection_stat(t: &ToolCall, reason: Option<&str>) -> Option<String> {
    match t.permission.as_ref().map(|p| p.outcome)? {
        PermissionOutcome::TimedOut => Some("timed out".into()),
        PermissionOutcome::Denied => {
            let r = reason.map(str::trim).unwrap_or("");
            if r.to_ascii_lowercase().starts_with("deferred") {
                Some("deferred".into())
            } else if !r.is_empty()
                && !matches!(
                    r,
                    "denied"
                        | "denied by user"
                        | "User denied in Clerse"
                        | "timed out"
                        | "turn cancelled"
                        | "turn ended"
                )
            {
                Some(format!("denied with a reply\nyou: \u{201c}{r}\u{201d}"))
            } else {
                Some("denied".into())
            }
        }
        _ => None,
    }
}

/// An edit tool that errored for a reason other than the user's denial: it changed nothing.
pub(super) fn failed_edit(t: &ToolCall) -> bool {
    attach_kind(&t.name) == Some(WinKind::Diff) && t.is_error && !rejected(t)
}

/// The first line of a failed tool's result, cut to fit a row.
pub(super) fn reason(t: &ToolCall) -> String {
    let line = t
        .result
        .as_deref()
        .and_then(|r| r.lines().next())
        .unwrap_or("");
    match line.char_indices().nth(40) {
        Some((i, _)) => format!("{}\u{2026}", &line[..i]),
        None => line.to_string(),
    }
}

/// A tool's time as its row shows it: "1.2s" once it ended, "running 12s" while it runs. Run time
/// starts when the owner answered the approval (waiting is not running), else at `tool_use`.
pub(super) fn tool_time(t: &ToolCall, running: bool, now_ms: i64) -> Option<String> {
    let start = t
        .permission
        .as_ref()
        .and_then(|p| p.resolved_at)
        .or(t.started_at)?;
    match t.finished_at {
        Some(end) => Some(format!("{:.1}s", (end - start).max(0) as f64 / 1000.)),
        // UNVERIFIED against the real CLI: the system:task_started / task_notification lines that
        // might report subagent progress are in no recorded fixture; this is the daemon's own clock.
        None if running => Some(format!("running {}", format_duration(now_ms - start))),
        None => None,
    }
}

pub(super) fn tool_group(rows: Vec<ToolRow>, tools: &[&ToolCall]) -> ToolGroup {
    let plural =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let running = rows.iter().find(|r| r.state.busy());
    let editing = rows[0].verb != "Read" && rows[0].verb != "Search";
    let (lead, rest, stat) = if editing {
        // Repeat edits of one file are one file.
        let files: BTreeSet<&str> = rows.iter().map(|r| r.target.as_str()).collect();
        let (add, del) = tools.iter().fold((0, 0), |(a, d), t| {
            let (x, y) = line_counts(t);
            (a + x, d + y)
        });
        let stat = Some(format!("+{add} \u{2212}{del}"));
        match running {
            Some(r) => ("Editing".to_string(), file_name(&r.target), stat),
            None => (
                format!("Edited {}", plural(files.len(), "file", "files")),
                String::new(),
                stat,
            ),
        }
    } else {
        let files = rows.iter().filter(|r| r.verb == "Read").count();
        let searches = rows.len() - files;
        let (lead, rest) = match running {
            Some(r) if r.verb == "Read" => ("Reading".to_string(), file_name(&r.target)),
            Some(r) => ("Searching".to_string(), r.target.clone()),
            None if files == 0 => (plural(searches, "search", "searches"), String::new()),
            None if searches == 0 => (
                format!("Read {}", plural(files, "file", "files")),
                String::new(),
            ),
            None => (
                format!("Read {}", plural(files, "file", "files")),
                format!("\u{b7} {}", plural(searches, "search", "searches")),
            ),
        };
        (lead, rest, None)
    };
    let has = |s: ToolState| rows.iter().any(|r| r.state == s);
    let state = if let Some(r) = running {
        r.state
    } else if has(ToolState::Failed) {
        ToolState::Failed
    } else if has(ToolState::Stopped) {
        ToolState::Stopped
    } else {
        ToolState::Done
    };
    ToolGroup {
        lead,
        rest,
        stat,
        state,
        rows,
        open: false,
        warn: None,
    }
}

pub(crate) fn target(input: &Value) -> String {
    ["file_path", "command", "path", "pattern", "url"]
        .iter()
        .map(|k| str_of(input, k))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

/// Lines an edit adds and removes.
pub(crate) fn line_counts(t: &ToolCall) -> (usize, usize) {
    let (old, new) = edit_strings(t);
    (new.lines().count(), old.lines().count())
}

/// "+3 \u{2212}2" for an edit tool. Failure is the row's state, not a stat.
pub(super) fn stat(t: &ToolCall) -> Option<String> {
    match t.name.as_str() {
        "Edit" | "Write" | "MultiEdit" => {
            let (a, r) = line_counts(t);
            Some(if r == 0 {
                format!("+{a}")
            } else {
                format!("+{a} \u{2212}{r}")
            })
        }
        _ => None,
    }
}

pub(crate) fn file_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map_or_else(|| path.to_string(), |f| f.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::ToolPermission;

    #[test]
    fn rejection_label_names_denied_and_timed_out() {
        let make = |outcome| ToolCall {
            patch: vec![],
            id: "t".into(),
            name: "Bash".into(),
            input: serde_json::json!({}),
            result: None,
            is_error: false,
            started_at: None,
            finished_at: None,
            permission: Some(ToolPermission {
                outcome,
                requested_at: 0,
                resolved_at: None,
            }),
            text_offset: None,
        };
        assert_eq!(
            rejection_label(&make(PermissionOutcome::Denied)),
            Some("denied")
        );
        assert_eq!(
            rejection_label(&make(PermissionOutcome::TimedOut)),
            Some("timed out")
        );
        assert_eq!(rejection_label(&make(PermissionOutcome::Allowed)), None);
    }

    #[test]
    fn stopped_tool_without_result_says_not_run() {
        let n = Node {
            id: 2,
            project_id: 1,
            parent_id: Some(1),
            role: Role::Assistant,
            status: NodeStatus::Error,
            content: clerse_protocol::NodeContent {
                end: Some(EndReason::Cancelled),
                ..Default::default()
            },
            claude_session_id: None,
            x: 0.,
            y: 0.,
            created_at: 0,
        };
        let t = ToolCall {
            patch: vec![],
            id: "t1".into(),
            name: "Bash".into(),
            input: serde_json::json!({"command": "sleep 5"}),
            result: None,
            is_error: false,
            started_at: Some(100),
            finished_at: None,
            permission: None,
            text_offset: None,
        };
        let row = tool_row(&n, 0, &t, &[], None, 500);
        assert_eq!(row.state, ToolState::Stopped);
        assert_eq!(row.time.as_deref(), Some("not run"));
    }

    #[test]
    fn rejection_stat_distinguishes_denied_deferred_timed_out_and_replied() {
        let mk = |outcome| ToolCall {
            patch: vec![],
            id: "t1".into(),
            name: "Bash".into(),
            input: serde_json::json!({"command": "rm -rf /tmp/x"}),
            result: Some("denied".into()),
            is_error: true,
            started_at: None,
            finished_at: None,
            permission: Some(clerse_protocol::ToolPermission {
                outcome,
                requested_at: 0,
                resolved_at: Some(10),
            }),
            text_offset: None,
        };
        assert_eq!(
            rejection_stat(&mk(PermissionOutcome::Denied), None).as_deref(),
            Some("denied")
        );
        assert_eq!(
            rejection_stat(&mk(PermissionOutcome::TimedOut), Some("timed out")).as_deref(),
            Some("timed out")
        );
        assert_eq!(
            rejection_stat(
                &mk(PermissionOutcome::Denied),
                Some("deferred by user (v0: treated as deny)")
            )
            .as_deref(),
            Some("deferred")
        );
        assert_eq!(
            rejection_stat(&mk(PermissionOutcome::Denied), Some("use rg instead")).as_deref(),
            Some("denied with a reply\nyou: \u{201c}use rg instead\u{201d}")
        );
    }
}
