use super::format::grouped;
use super::*;
use crate::state::side_windows::SideKind;
use clerse_protocol::{Agent, AgentStatus};

pub(super) fn tool_row(
    n: &Node,
    index: usize,
    t: &ToolCall,
    pending: &[&PermissionRequest],
    clock: &Clock,
) -> ToolRow {
    let waits = pending
        .iter()
        .any(|r| r.tool_use_id.as_deref() == Some(t.id.as_str()))
        || t.permission
            .as_ref()
            .is_some_and(|p| p.outcome == PermissionOutcome::Pending);
    let running = t.result.is_none() && n.status == NodeStatus::Streaming && !waits;
    let (verb, target) = said(t);
    let stop = t.stop(n.status != NodeStatus::Streaming);
    let time = if let Some(stop) = stop {
        Some(RowTime::Says(stop_word(stop).into()))
    } else if waits && t.result.is_none() {
        Some(RowTime::Says("waiting".into()))
    } else if rejected(t) {
        None
    } else {
        tool_time(t, running, clock)
    };
    ToolRow {
        verb,
        target,
        stat: if let Some(why) = rejection_stat(t) {
            Some(why)
        } else if stop.is_some() {
            stat(&[t])
        } else if failed_edit(t) {
            Some(format!("did not apply \u{b7} {}", reason(t)))
        } else if t.kind == ToolKind::Command
            && let Some(counts) = test_counts(n.id, index, t)
        {
            Some(match time {
                Some(_) => format!("{counts} \u{b7}"),
                None => counts.to_string(),
            })
        } else if t.kind == ToolKind::Command && t.is_error {
            let r = reason(t);
            (!r.is_empty()).then_some(r)
        } else {
            change_words(t)
        },
        time,
        state: match (&t.result, t.is_error) {
            _ if stop.is_some() => ToolState::Stopped,
            (_, true) => ToolState::Failed,
            (Some(_), _) if rejected(t) => ToolState::Failed,
            (Some(_), _) => ToolState::Done,
            (None, _) if waits => ToolState::Waiting,
            (None, _) => ToolState::Running,
        },
        index,
        opens: attach_kind(t.kind).is_some(),
        also: None,
        background: None,
        wraps: false,
    }
}

pub(super) fn in_folder(t: &ToolCall, target: String, folder: &str) -> String {
    if !matches!(t.kind, ToolKind::Edit | ToolKind::Read) {
        return target;
    }
    from_folder(target, folder)
}

pub(super) fn from_folder(path: String, folder: &str) -> String {
    let folder = folder.trim_end_matches('/');
    if folder.is_empty() {
        return path;
    }
    let inside = path.strip_prefix(folder);
    match inside.and_then(|rest| rest.strip_prefix('/')) {
        Some(rest) if !rest.is_empty() => rest.to_string(),
        _ => path,
    }
}

pub(super) fn first_command_line(command: &str) -> &str {
    let lines = || command.lines().map(str::trim).filter(|l| !l.is_empty());
    lines()
        .find(|l| !matches!(*l, "{" | "("))
        .or_else(|| lines().next())
        .unwrap_or("")
}

pub(super) fn said(t: &ToolCall) -> (String, String) {
    match t.kind {
        ToolKind::Command => (
            "$".to_string(),
            shown(first_command_line(&str_of(&t.input, "command"))).into_owned(),
        ),
        ToolKind::Edit if writes_whole_file(t) => ("Write".to_string(), edit_target(t)),
        ToolKind::Edit => ("Edit".to_string(), edit_target(t)),
        ToolKind::Read => ("Read".to_string(), target(&t.input)),
        ToolKind::Search => ("Search".to_string(), str_of(&t.input, "pattern")),
        ToolKind::Question if !asked(&t.input).is_empty() => (ASKED.to_string(), asked(&t.input)),
        ToolKind::Agent => (t.name.clone(), agent_task(t, None)),
        _ => (t.name.clone(), target(&t.input)),
    }
}

pub(super) fn agent_task(t: &ToolCall, a: Option<&Agent>) -> String {
    let known = a.map(|a| a.description.clone()).filter(|d| !d.is_empty());
    plain_line(&known.unwrap_or_else(|| str_of(&t.input, "description")))
}

pub(super) fn show_agent(row: &mut ToolRow, t: &ToolCall, a: &Agent) {
    row.target = agent_task(t, Some(a));
    let goes_on = |end: i64| {
        a.status != AgentStatus::Done || t.finished_at.is_some_and(|at| end - at >= 1000)
    };
    let running = a.status == AgentStatus::Running;
    if t.result.is_none() || t.is_error || !(running || a.ended_at.is_some_and(goes_on)) {
        return;
    }
    let ran = (a.ended_at).map(|to| RowTime::Ran {
        from: a.started_at,
        to,
    });
    row.background = Some(SideKind::Agents);
    (row.state, row.stat, row.time) = match a.status {
        AgentStatus::Running => (ToolState::Running, Some(shells::IN_BACKGROUND.into()), None),
        AgentStatus::Done => (ToolState::Done, None, ran),
        AgentStatus::Failed => (ToolState::Failed, Some("failed \u{b7}".into()), ran),
        AgentStatus::Stopped | AgentStatus::Unknown => {
            (ToolState::Stopped, Some("stopped".into()), None)
        }
    };
}

pub(crate) fn rejected(t: &ToolCall) -> bool {
    rejection_label(t).is_some()
}

pub(super) fn rejection_label(t: &ToolCall) -> Option<&'static str> {
    match t.permission.as_ref().map(|p| p.outcome) {
        Some(PermissionOutcome::Denied) => Some("denied"),
        Some(PermissionOutcome::Deferred) => Some("deferred"),
        Some(PermissionOutcome::TimedOut) => Some("timed out"),
        _ => None,
    }
}

pub(crate) fn rejection_stat(t: &ToolCall) -> Option<String> {
    let label = rejection_label(t)?;
    let wrote = t.permission.as_ref().and_then(|p| p.message.as_deref());
    Some(match wrote {
        Some(m) => format!("{label} with a reply\nyou: \u{201c}{m}\u{201d}"),
        None => label.into(),
    })
}

pub(super) fn stop_word(stop: ToolStop) -> &'static str {
    match stop {
        ToolStop::BeforeRun => "not run",
        ToolStop::DuringRun => "stopped",
    }
}

pub(super) fn failed_edit(t: &ToolCall) -> bool {
    t.kind == ToolKind::Edit && t.is_error && !rejected(t) && t.stop(true).is_none()
}

pub(super) fn reason(t: &ToolCall) -> String {
    let line = t
        .result
        .as_deref()
        .and_then(|r| r.lines().next())
        .unwrap_or("");
    let line = shown(line);
    match line.char_indices().nth(40) {
        Some((i, _)) => format!("{}\u{2026}", &line[..i]),
        None => line.to_string(),
    }
}

pub(super) fn tool_time(t: &ToolCall, running: bool, clock: &Clock) -> Option<RowTime> {
    let start = t
        .permission
        .as_ref()
        .and_then(|p| p.resolved_at)
        .or(t.started_at)?;
    match t.finished_at {
        Some(end) => Some(RowTime::Ran {
            from: start,
            to: end.max(start),
        }),
        None if running => Some(RowTime::Says(format!("running {}", clock.ran(start)))),
        None => None,
    }
}

pub(super) fn tool_group(rows: Vec<ToolRow>, tools: &[&ToolCall]) -> ToolGroup {
    let plural =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let running = rows.iter().find(|r| r.state.busy());
    let editing = rows[0].verb != "Read" && rows[0].verb != "Search";
    let (lead, rest, stat) = if editing {
        let files: BTreeSet<&str> = rows.iter().map(|r| r.target.as_str()).collect();
        let changed: Vec<&ToolCall> = (rows.iter().zip(tools))
            .filter(|(r, t)| {
                !matches!(r.state, ToolState::Failed | ToolState::Stopped) && !rejected(t)
            })
            .map(|(_, t)| *t)
            .collect();
        let (add, del) = counts_of(&changed);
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

pub(crate) const EDITED_PATH: [&str; 2] = ["file_path", "notebook_path"];

pub(crate) fn target(input: &Value) -> String {
    EDITED_PATH
        .iter()
        .chain(&["command", "path", "pattern", "url"])
        .map(|k| str_of(input, k))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

fn line_counts(t: &ToolCall) -> (usize, usize) {
    let size = patch_size(t);
    if size.places == 0 {
        let (old, new) = edit_strings(t);
        return (new.lines().count(), old.lines().count());
    }
    (size.added, size.removed)
}

pub(crate) fn counts_of(edits: &[&ToolCall]) -> (usize, usize) {
    (edits.iter().map(|t| line_counts(t))).fold((0, 0), |(a, d), (x, y)| (a + x, d + y))
}

pub(super) fn stat(uses: &[&ToolCall]) -> Option<String> {
    if uses[0].kind != ToolKind::Edit {
        return None;
    }
    let (a, r) = counts_of(uses);
    Some(if r == 0 {
        format!("+{a}")
    } else {
        format!("+{a} \u{2212}{r}")
    })
}

fn change_words(t: &ToolCall) -> Option<String> {
    let count = |n: usize, one: &str| {
        let s = if n == 1 { "" } else { "s" };
        format!("{} {one}{s}", grouped(n))
    };
    let big = size_of_big(t).map(|(size, kept)| {
        let lines = count(size.added + size.removed, "line");
        let places = count(size.places, "place");
        let rest = if kept {
            "opens whole"
        } else {
            "the rest was not kept"
        };
        format!("{lines} in {places} \u{b7} {rest}")
    });
    let known = big.or_else(|| stat(&[t]))?;
    Some(match t.files.iter().filter(|f| is_unread(f)).count() {
        0 => known,
        n if n == t.files.len() => "the change could not be read".into(),
        _ => format!("{known} \u{b7} a part could not be read"),
    })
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
    fn the_line_of_a_background_agent_says_how_that_stands() {
        use AgentStatus::*;
        let call = ToolCall {
            name: "Agent".into(),
            kind: ToolKind::Agent,
            input: serde_json::json!({"description": "Asked for", "prompt": "Run it"}),
            result: Some("Async agent launched".into()),
            started_at: Some(1_000),
            finished_at: Some(1_400),
            ..Default::default()
        };
        let n = Node {
            status: NodeStatus::Done,
            ..crate::state::tests::node(2, Some(1), Role::Assistant)
        };
        let line = |t: &ToolCall, status, ended_at| {
            let a = Agent {
                description: "Sleep 40 then say ONE".into(),
                started_at: 1_000,
                ended_at,
                ..crate::chat::agents::tests::agent("a", status, 0)
            };
            let mut row = tool_row(&n, 0, t, &[], &Clock::at(90_000));
            assert_eq!(row.target, "Asked for");
            show_agent(&mut row, t, &a);
            assert_eq!(row.target, "Sleep 40 then say ONE");
            (row.note(), row.state, row.background.is_some())
        };
        for (status, ended_at, note, state) in [
            (Running, None, "running in background", ToolState::Running),
            (Done, Some(43_000), "42s", ToolState::Done),
            (
                Failed,
                Some(43_000),
                "failed \u{b7}  42s",
                ToolState::Failed,
            ),
            (Stopped, Some(43_000), "stopped", ToolState::Stopped),
        ] {
            let want = (note.to_string(), state, true);
            assert_eq!(line(&call, status, ended_at), want);
        }
        let waited = ToolCall {
            finished_at: Some(43_003),
            ..call.clone()
        };
        let want = ("42.0s".to_string(), ToolState::Done, false);
        assert_eq!(line(&waited, Done, Some(43_000)), want);
        let runs = ToolCall {
            result: None,
            finished_at: None,
            ..call
        };
        assert!(!line(&runs, Running, None).2);
    }

    #[test]
    fn a_path_inside_the_workspace_is_shown_from_there() {
        let call = |kind| ToolCall {
            kind,
            ..Default::default()
        };
        let shown =
            |kind, target: &str, folder: &str| in_folder(&call(kind), target.to_string(), folder);
        let read = |target: &str, folder: &str| shown(ToolKind::Read, target, folder);
        assert_eq!(read("/w/app/src/a.rs", "/w/app"), "src/a.rs");
        assert_eq!(read("/w/app/src/a.rs", "/w/app/"), "src/a.rs");
        assert_eq!(shown(ToolKind::Edit, "/w/app/a.rs +2", "/w/app"), "a.rs +2");
        for other in ["/w/apple/a.rs", "/w/app", "/w/app/", "/etc/hosts", "a.rs"] {
            assert_eq!(read(other, "/w/app"), other);
        }
        assert_eq!(read("/etc/hosts", ""), "/etc/hosts", "no workspace");
        assert_eq!(read("/etc/hosts", "/"), "/etc/hosts", "the whole disk");
        for kind in [ToolKind::Command, ToolKind::Search, ToolKind::Other] {
            assert_eq!(shown(kind, "/w/app/run", "/w/app"), "/w/app/run");
        }
    }

    #[test]
    fn a_command_row_shows_the_first_line_that_is_not_blank() {
        let t = ToolCall {
            kind: ToolKind::Command,
            input: serde_json::json!({ "command": "\necho first\necho second" }),
            ..Default::default()
        };
        let n = reply(NodeStatus::Done, EndReason::Completed);
        let row = tool_row(&n, 0, &t, &[], &Clock::at(0));
        assert_eq!((&row.verb[..], &row.target[..]), ("$", "echo first"));
    }

    #[test]
    fn a_coloured_output_shows_without_its_codes() {
        let t = ToolCall {
            name: "Bash".into(),
            kind: ToolKind::Command,
            input: serde_json::json!({"command": "echo '\u{1b}[32mhi'"}),
            result: Some("\u{1b}[31merror\u{1b}[0m: no\u{7}\n10%\r90%\nend".into()),
            is_error: true,
            ..Default::default()
        };
        assert_eq!(said(&t).1, "echo 'hi'");
        assert_eq!(reason(&t), "error: no");
        let win = attachment_window(
            0,
            &[&t],
            |_| None,
            Rect {
                x: 0.,
                y: 0.,
                w: 1.,
                h: 1.,
            },
        );
        assert_eq!(win.title, "echo 'hi'");
        let Body::Terminal { lines, .. } = win.body else {
            panic!("{:?}", win.body);
        };
        assert_eq!(lines[..], ["$ echo 'hi'", "error: no", "90%", "end"]);
    }

    #[test]
    fn rejection_label_names_denied_and_timed_out() {
        let make = |outcome| ToolCall {
            files: vec![],
            id: "t".into(),
            name: "Bash".into(),
            kind: crate::fixtures::kind_of("Bash"),
            input: serde_json::json!({}),
            result: None,
            has_more: false,
            is_error: false,
            stopped: None,
            started_at: None,
            finished_at: None,
            permission: Some(ToolPermission {
                outcome,
                requested_at: 0,
                resolved_at: None,
                message: None,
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

    fn reply(status: NodeStatus, end: EndReason) -> Node {
        Node {
            id: 2,
            project_id: 1,
            parent_id: Some(1),
            role: Role::Assistant,
            status,
            content: clerse_protocol::NodeContent {
                end: Some(end),
                ..Default::default()
            },
            account_id: 1,
            claude_session_id: None,
            created_at: 0,
        }
    }

    #[test]
    fn a_stopped_tool_says_whether_it_ran() {
        use PermissionOutcome::{Allowed, Cancelled};
        let n = reply(NodeStatus::Error, EndReason::Cancelled);
        let (before, during) = (Some(ToolStop::BeforeRun), Some(ToolStop::DuringRun));
        let refused = Some("The user doesn't want to proceed with this tool use.");
        for (result, stopped, asked, says) in [
            (refused, None, Some(Cancelled), "not run"),
            (Some(""), during, Some(Cancelled), "not run"),
            (Some(""), before, None, "not run"),
            (None, None, Some(Cancelled), "not run"),
            (Some(""), during, None, "stopped"),
            (Some("12 passed in 0.12s"), during, Some(Allowed), "stopped"),
            (None, None, Some(Allowed), "stopped"),
            (None, None, None, "stopped"),
        ] {
            for (name, input) in [
                (
                    "Write",
                    serde_json::json!({"file_path": "/p/a", "content": "a\n"}),
                ),
                ("Bash", serde_json::json!({"command": "pytest"})),
            ] {
                let t = ToolCall {
                    name: name.into(),
                    kind: crate::fixtures::kind_of(name),
                    input,
                    result: result.map(Into::into),
                    is_error: result.is_some(),
                    stopped,
                    started_at: Some(100),
                    finished_at: result.map(|_| 300),
                    permission: asked.map(|outcome| clerse_protocol::ToolPermission {
                        outcome,
                        requested_at: 100,
                        resolved_at: Some(300),
                        message: None,
                    }),
                    ..Default::default()
                };
                let row = tool_row(&n, 0, &t, &[], &Clock::at(500));
                let case = format!("{name} {result:?} {stopped:?} {asked:?}");
                assert_eq!(row.state, ToolState::Stopped, "{case}");
                assert_eq!(row.time_text().as_deref(), Some(says), "{case}");
                assert_eq!(row.stat, stat(&[&t]), "{case}: no reason of a failure");
            }
        }
    }

    #[test]
    fn a_finished_test_command_says_how_the_tests_went() {
        let n = reply(NodeStatus::Streaming, EndReason::Completed);
        let row = |result: Option<&str>, is_error| {
            let t = ToolCall {
                kind: ToolKind::Command,
                input: serde_json::json!({"command": "cargo test"}),
                result: result.map(Into::into),
                is_error,
                started_at: Some(0),
                finished_at: result.map(|r| 3200 + r.len() as i64 / 1000),
                ..Default::default()
            };
            let row = tool_row(&n, 0, &t, &[], &Clock::at(2000));
            let time = row.time_text().unwrap();
            (row.stat, time)
        };
        let said = |stat: &str, time: &str| (Some(stat.to_string()), time.to_string());
        assert_eq!(row(None, false), (None, "running 2s".into()));
        let ok = "test result: ok. 12 passed; 0 failed; 0 ignored";
        assert_eq!(row(Some(ok), false), said("12 passed \u{b7}", "3.2s"));
        let bad = "Exit code 101\ntest result: FAILED. 10 passed; 2 failed; 0 ignored";
        let counts = "2 failed, 10 passed \u{b7}";
        assert_eq!(row(Some(bad), true), said(counts, "3.2s"));
        let broken = "Exit code 101\nerror: could not compile";
        assert_eq!(row(Some(broken), true), said("Exit code 101", "3.2s"));
    }

    #[test]
    fn a_big_edit_says_its_size_and_whether_it_opens_whole() {
        let n = reply(NodeStatus::Done, EndReason::Completed);
        let hunk = serde_json::json!({"old_start": 1, "new_start": 1, "lines": ["-a", "+b"]});
        let row = |cut: serde_json::Value| {
            let file = serde_json::json!({"path": "/w/a.rs", "hunks": [hunk], "cut": cut});
            let t: ToolCall = serde_json::from_value(serde_json::json!({
                "id": "t", "name": "Edit", "kind": "edit", "result": "ok", "files": [file],
                "input": {"file_path": "/w/a.rs", "old_string": "a", "new_string": "b"},
            }))
            .unwrap();
            let row = tool_row(&n, 0, &t, &[], &Clock::at(0));
            (row.note(), stat(&[&t]).unwrap())
        };
        let part = |added: u32, removed: u32, places: u32, kept: bool| {
            let size = serde_json::json!({"added": added, "removed": removed, "places": places});
            row(serde_json::json!({"kind": "first_part", "size": size, "kept": kept}))
        };
        let said = |note: &str, stat: &str| (note.to_string(), stat.to_string());
        assert_eq!(
            part(3000, 200, 14, true),
            said(
                "3,200 lines in 14 places \u{b7} opens whole",
                "+3000 \u{2212}200"
            )
        );
        assert_eq!(
            part(1_234_567, 0, 1, false),
            said(
                "1,234,567 lines in 1 place \u{b7} the rest was not kept",
                "+1234567"
            )
        );
        let (note, _) = row(serde_json::json!({"kind": "unreadable"}));
        assert_eq!(note, "the change could not be read");
        let (note, _) = row(serde_json::json!({"kind": "of a later version"}));
        assert_eq!(note, "the change could not be read");
        let (note, _) = row(serde_json::Value::Null);
        assert_eq!(note, "+1 \u{2212}1", "a small edit says what it said");
    }

    #[test]
    fn one_edit_of_several_files_is_one_row_and_one_diff() {
        let file = |path: &str, change, lines: &[&str]| clerse_protocol::FilePatch {
            path: path.into(),
            change,
            cut: None,
            hunks: vec![clerse_protocol::PatchHunk {
                old_start: 1,
                new_start: 1,
                lines: lines.iter().map(std::string::ToString::to_string).collect(),
            }],
        };
        let t = ToolCall {
            id: "t".into(),
            name: "apply_patch".into(),
            kind: ToolKind::Edit,
            input: serde_json::json!({}),
            result: Some("ok".into()),
            files: vec![
                file("src/a.rs", FileChange::Edited, &["-a", "+b", "+c"]),
                file("src/new.rs", FileChange::Added, &["+x"]),
            ],
            ..Default::default()
        };
        let n = reply(NodeStatus::Done, EndReason::Completed);
        let row = tool_row(&n, 0, &t, &[], &Clock::at(0));
        assert_eq!(
            (row.verb.as_str(), row.target.as_str(), row.stat.as_deref()),
            ("Edit", "src/a.rs +1", Some("+3 \u{2212}1"))
        );
        assert!(row.opens);
        let at = Rect {
            x: 0.,
            y: 0.,
            w: 0.,
            h: 0.,
        };
        let w = attachment_window(1, &[&t], |_| None, at);
        assert!(w.title.contains("a.rs +1"), "{}", w.title);
        let Body::Unified { rows, new_file, .. } = &w.body else {
            panic!("not a diff");
        };
        assert_eq!((rows.len(), *new_file), (4, false));
    }

    #[test]
    fn an_edit_is_named_by_its_file_not_by_the_title_of_the_cli() {
        let path = "/tmp/clerse-fixture/proj/fruit.txt";
        let t = ToolCall {
            name: "File ../proj/fruit.txt".into(),
            kind: ToolKind::Edit,
            input: serde_json::json!({ "file_path": path, "Content": "PINEAPPLE" }),
            result: Some(String::new()),
            files: vec![clerse_protocol::FilePatch {
                path: path.into(),
                change: FileChange::Added,
                cut: None,
                hunks: vec![clerse_protocol::PatchHunk {
                    old_start: 0,
                    new_start: 1,
                    lines: vec!["+PINEAPPLE".into()],
                }],
            }],
            ..Default::default()
        };
        let n = reply(NodeStatus::Done, EndReason::Completed);
        let row = tool_row(&n, 0, &t, &[], &Clock::at(0));
        assert_eq!((&row.verb[..], &row.target[..]), ("Write", path));
    }

    #[test]
    fn rejection_stat_distinguishes_denied_deferred_timed_out_and_replied() {
        let mk = |outcome, message: Option<&str>| ToolCall {
            files: vec![],
            id: "t1".into(),
            name: "Bash".into(),
            kind: crate::fixtures::kind_of("Bash"),
            input: serde_json::json!({"command": "rm -rf /tmp/x"}),
            result: Some("denied".into()),
            has_more: false,
            is_error: true,
            stopped: None,
            started_at: None,
            finished_at: None,
            permission: Some(clerse_protocol::ToolPermission {
                outcome,
                requested_at: 0,
                resolved_at: Some(10),
                message: message.map(Into::into),
            }),
            text_offset: None,
        };
        assert_eq!(
            rejection_stat(&mk(PermissionOutcome::Denied, None)).as_deref(),
            Some("denied")
        );
        assert_eq!(
            rejection_stat(&mk(PermissionOutcome::TimedOut, None)).as_deref(),
            Some("timed out")
        );
        assert_eq!(
            rejection_stat(&mk(PermissionOutcome::Deferred, None)).as_deref(),
            Some("deferred")
        );
        assert_eq!(
            rejection_stat(&mk(PermissionOutcome::Denied, Some("use rg instead"))).as_deref(),
            Some("denied with a reply\nyou: \u{201c}use rg instead\u{201d}")
        );
    }

    #[test]
    fn a_command_row_skips_empty_lines_and_lone_opening_brackets() {
        let cases = [
            ("{\n  cargo test\n}", "cargo test", "cargo test"),
            ("(\n  cd app && make\n)", "cd app && make", "cd app && make"),
            ("{\n  (\n    ls\n  )\n}", "ls", "ls"),
            ("\n   \n  echo hi", "echo hi", "echo hi"),
            ("{", "{", "{"),
            ("(", "(", "("),
            ("", "", "Command"),
            ("cargo test", "cargo test", "cargo test"),
            ("  (cd app && make", "(cd app && make", "(cd app && make"),
            ("# comment\ncargo test", "# comment", "# comment"),
        ];
        for (command, want_row, want_shell) in cases {
            let call = ToolCall {
                kind: ToolKind::Command,
                input: serde_json::json!({ "command": command }),
                ..Default::default()
            };
            assert_eq!(said(&call), ("$".into(), want_row.into()), "{command:?}");
            let shell = clerse_protocol::Shell {
                command: command.into(),
                ..crate::chat::shells::tests::shell(1, clerse_protocol::ShellStatus::Running)
            };
            assert_eq!(command_line(&shell), want_shell, "{command:?}");
        }
    }
}
