//! Item helpers: plan steps, diffs, permission cards, tool rows and groups, attachment
//! windows, edit strings, file names, titles.

use super::*;

/// The daemon's plan (`PlanTask`s, built from Claude's Task tools) as card rows.
pub(crate) fn plan_steps(tasks: &[PlanTask]) -> Vec<PlanStep> {
    tasks
        .iter()
        .map(|t| PlanStep {
            text: t.subject.clone(),
            state: match t.status {
                TaskStatus::Completed => PlanState::Done,
                TaskStatus::InProgress => PlanState::Doing,
                TaskStatus::Pending | TaskStatus::Unknown => PlanState::Todo,
            },
        })
        .collect()
}

/// Rows of an edit's diff a permission card shows (M35: first 9 lines, then "... N more lines").
pub(super) const PREVIEW_ROWS: usize = 9;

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
fn patch_rows(patch: &[clerse_protocol::PatchHunk]) -> Vec<DiffLine> {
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

/// `turn.cancel` ends the turn as an error whose typed end reason is `cancelled`.
pub(crate) fn was_cancelled(n: &Node) -> bool {
    n.status == NodeStatus::Error && n.content.end == Some(EndReason::Cancelled)
}

/// How long a finished turn took (daemon clock), when the daemon recorded its end.
pub(crate) fn turn_ms(n: &Node) -> Option<i64> {
    n.content.finished_at.map(|f| (f - n.created_at).max(0))
}

/// The failed row's text: the typed end reason picks the wording; the CLI's own text is the detail.
pub(super) fn failure_text(n: &Node) -> String {
    let detail = n.content.error.as_deref().unwrap_or("turn failed");
    let detail = detail.lines().next().unwrap_or(detail);
    let label = match n.content.end {
        Some(EndReason::Overloaded) => "Overloaded",
        Some(EndReason::RateLimited) => "Rate limited",
        Some(EndReason::Auth) => "Not signed in",
        Some(EndReason::ApiError) => "API error",
        Some(EndReason::SpawnFailed) => "Could not start claude",
        Some(EndReason::Crashed) => "claude exited early",
        Some(EndReason::DaemonRestarted) => "Daemon restarted",
        Some(EndReason::Internal) => "Internal error",
        // cli_error, unknown, completed, cancelled and rows with no reason: the text alone.
        _ => return detail.to_string(),
    };
    format!("{label} \u{b7} {detail}")
}

pub(super) fn card(
    model: &Model,
    req: &PermissionRequest,
    front: bool,
    now_ms: i64,
) -> PermissionCard {
    let opt = |key: &str, label: &str, primary| PermOption {
        key: key.into(),
        label: label.into(),
        primary,
    };
    let seconds_left = ((req.deadline_ms - now_ms).max(0) as u64).div_ceil(1000) as u32;
    if is_question(req) {
        // The model answers one question at a time; only the front request has a cursor.
        let qs = questions(req);
        let q = &qs[if front { model.question_index() } else { 0 }.min(qs.len() - 1)];
        let mut options: Vec<PermOption> = q
            .options
            .iter()
            .enumerate()
            .map(|(i, (label, _))| {
                opt(
                    &(i + 1).to_string(),
                    label,
                    front && i == model.option_cursor,
                )
            })
            .collect();
        options.push(opt("n", "decline", false));
        return PermissionCard {
            title: q.question.clone(),
            command: q.header.clone(),
            seconds_left,
            options,
            preview: vec![],
            preview_more: 0,
        };
    }
    let (title, command) = match req.kind {
        ToolKind::Command => ("Claude wants to run".into(), str_of(&req.input, "command")),
        ToolKind::Edit => ("Claude wants to edit".into(), target(&req.input)),
        _ => (
            format!("Claude wants to use {}", req.tool_name),
            String::new(),
        ),
    };
    let command = if command.is_empty() {
        serde_json::to_string(&req.input).unwrap_or_default()
    } else {
        command
    };
    // An edit shows what it would change.
    let mut preview = if req.kind == ToolKind::Edit {
        let (old, new) = edit_pair(&req.input);
        unified(&old, &new)
    } else {
        vec![]
    };
    let preview_more = preview.len().saturating_sub(PREVIEW_ROWS);
    preview.truncate(PREVIEW_ROWS);
    // The page's lower-case wording (UX page `.tperm-keys`): an edit is "always allow edits"
    // and "reject", a command "always allow Bash", "deny" and "deny and tell Claude why".
    let always = format!("always allow {}", req.tool_name);
    let options = match req.kind {
        ToolKind::Command => vec![
            opt("y", "allow once", true),
            opt("a", &always, false),
            opt("n", "deny", false),
            opt("d", "defer", false),
            opt("r", "deny and tell Claude why", false),
        ],
        ToolKind::Edit => vec![
            opt("y", "allow once", true),
            opt("a", "always allow edits", false),
            opt("n", "reject", false),
            opt("d", "defer", false),
        ],
        _ => vec![
            opt("y", "allow once", true),
            opt("a", &always, false),
            opt("n", "deny", false),
            opt("d", "defer", false),
        ],
    };
    PermissionCard {
        title,
        command,
        seconds_left,
        preview,
        preview_more,
        options,
    }
}

/// What a reply says, cut where its tool calls fell: each piece and the index in `content.tools`
/// of the call it stands before (`tools.len()`: after the last). Never empty: a reply with no
/// words yet has one empty piece where its next words will land. A call that does not say where it
/// fell (a row older than `ToolCall::text_offset`) comes after the text.
///
/// `instead` is one text shown for the whole reply (your edit of it, the editor, a hidden
/// reply's line): it stands where the reply's last piece does.
pub(super) fn reply_pieces<'a>(
    c: &'a clerse_protocol::NodeContent,
    instead: Option<&'a str>,
) -> Vec<(usize, &'a str)> {
    let (text, tools) = (c.text.as_str(), &c.tools);
    let mut pieces: Vec<(usize, &str)> = vec![];
    let mut from = 0;
    let ends = (tools.iter())
        .map(|t| {
            t.text_offset
                .map_or(text.len(), |o| text.floor_char_boundary(o as usize))
        })
        .chain([text.len()]);
    for (i, to) in ends.enumerate() {
        let to = to.max(from);
        let piece = text[from..to].trim_matches('\n');
        if !piece.trim().is_empty() {
            pieces.push((i, piece));
        }
        from = to;
    }
    if pieces.is_empty() {
        let placed = tools.iter().all(|t| t.text_offset.is_some());
        pieces.push((if placed { tools.len() } else { 0 }, ""));
    }
    match (instead, pieces.last()) {
        (Some(whole), Some(&(at, _))) => vec![(at, whole)],
        _ => pieces,
    }
}

/// A reply as thread items, in the order it happened: `said` (its text, from [`reply_pieces`],
/// each with the index of the tool call it stands before) among its tool uses. Reads and searches that follow each other
/// fold into one summary line, and so do file edits (a lone one stays a plain line); every
/// other tool is its own line.
#[allow(clippy::too_many_arguments)]
pub(super) fn reply_items(
    n: &Node,
    said: Vec<(usize, Item)>,
    ui: &UiState,
    plan: Option<&[PlanStep]>,
    plan_pinned: bool,
    pending: &[&PermissionRequest],
    permission_reasons: &HashMap<String, String>,
    question_answers: &HashMap<String, String>,
    now_ms: i64,
) -> Vec<Item> {
    // 1: reads and searches, 2: file edits.
    let class = |kind: ToolKind| match kind {
        ToolKind::Read | ToolKind::Search => 1,
        ToolKind::Edit => 2,
        _ => 0,
    };
    let mut items = vec![];
    let mut run: Vec<(ToolRow, &ToolCall)> = vec![];
    let flush = |run: &mut Vec<(ToolRow, &ToolCall)>, items: &mut Vec<Item>| match run.len() {
        0 => {}
        1 => items.push(Item::Tool(run.remove(0).0)),
        _ => {
            let (rows, tools): (Vec<_>, Vec<_>) = std::mem::take(run).into_iter().unzip();
            let mut g = tool_group(rows, &tools);
            g.open = g.state.busy();
            items.push(Item::ToolGroup(g));
        }
    };
    let last_task = n.content.tools.iter().rposition(|t| is_task_tool(&t.name));
    let mut said = said.into_iter().peekable();
    for (i, t) in n.content.tools.iter().enumerate() {
        while let Some((_, it)) = said.next_if(|(at, _)| *at <= i) {
            flush(&mut run, &mut items);
            items.push(it);
        }
        if is_task_tool(&t.name) {
            // The card takes the place of the reply's last Task tool line; the others draw nothing.
            if let Some(steps) = plan
                && Some(i) == last_task
            {
                flush(&mut run, &mut items);
                if plan_pinned || ui.plan_hidden.contains(&n.id) {
                    let done = steps.iter().filter(|s| s.state == PlanState::Done).count();
                    plan_note(&mut items, (done, steps.len()));
                } else {
                    items.push(Item::Plan(steps.to_vec()));
                }
            }
            continue;
        }
        // M38: a pending question is shown as its inline card; once answered it becomes "You chose: X".
        if t.kind == ToolKind::Question {
            let is_pending = pending
                .iter()
                .any(|r| r.tool_use_id.as_deref() == Some(t.id.as_str()));
            if is_pending {
                continue;
            }
            if let Some(chosen) = question_answers
                .get(&t.id)
                .cloned()
                .or_else(|| answer_from_input(&t.input))
            {
                flush(&mut run, &mut items);
                items.push(Item::Tool(ToolRow {
                    verb: "You chose:".into(),
                    target: chosen,
                    stat: None,
                    time: None,
                    state: ToolState::Done,
                    index: i,
                    opens: false,
                    also: None,
                }));
                continue;
            }
        }
        let row = tool_row(
            n,
            i,
            t,
            pending,
            permission_reasons.get(&t.id).map(String::as_str),
            now_ms,
        );
        let c = class(t.kind);
        if c == 0 || run.first().is_some_and(|(_, f)| class(f.kind) != c) {
            flush(&mut run, &mut items);
        }
        if c == 0 {
            items.push(Item::Tool(row));
        } else {
            run.push((row, t));
        }
    }
    flush(&mut run, &mut items);
    items.extend(said.map(|(_, it)| it));
    if ui.tools_min { minimise(items) } else { items }
}

/// The quiet Progress note (`done`, `total`) at the end of `items`: after the sentence before it
/// when there is one (UX page `planNote`: `.tplan-in`), else a line of its own.
fn plan_note(items: &mut Vec<Item>, (done, total): (usize, usize)) {
    match items.last_mut() {
        Some(Item::Assistant { blocks, after, .. }) if !blocks.is_empty() => {
            after.plan = Some((done, total))
        }
        _ => items.push(Item::PlanNote { done, total }),
    }
}

/// A reply's items with its finished tool lines minimised (UX page `setMin`): each becomes a
/// wrench after the sentence before it, or, with no sentence there (a tool line still running,
/// a card, the reply's start, a reply with no words), on a line of wrenches of its own that the
/// next ones join. What
/// still runs stays a line.
pub(crate) fn minimise(items: Vec<Item>) -> Vec<Item> {
    let finished = |it: &Item| match it {
        Item::Tool(r) => !r.state.busy() && r.verb != "You chose:",
        Item::ToolGroup(g) => !g.state.busy(),
        _ => false,
    };
    let mut out: Vec<Item> = Vec::with_capacity(items.len());
    for it in items {
        if !finished(&it) {
            out.push(it);
            continue;
        }
        match out.last_mut() {
            Some(Item::Assistant { blocks, after, .. }) if !blocks.is_empty() => {
                after.tools.push(it)
            }
            Some(Item::ToolsFolded(v)) => v.push(it),
            _ => out.push(Item::ToolsFolded(vec![it])),
        }
    }
    out
}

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
    let (verb, target) = match t.kind {
        // One line only: a heredoc would make the row several lines tall.
        ToolKind::Command => (
            "$".to_string(),
            str_of(&t.input, "command")
                .lines()
                .next()
                .unwrap_or("")
                .to_string(),
        ),
        ToolKind::Edit if writes_whole_file(t) => ("Write".to_string(), edit_target(t)),
        ToolKind::Edit => ("Edit".to_string(), edit_target(t)),
        ToolKind::Read => ("Read".to_string(), target(&t.input)),
        ToolKind::Search => ("Search".to_string(), str_of(&t.input, "pattern")),
        _ => (t.name.clone(), target(&t.input)),
    };
    ToolRow {
        verb,
        target,
        // A denied, deferred, timed-out, or replied-denied tool says so where its counts were (M37).
        stat: if let Some(why) = rejection_stat(t, deny_reason) {
            Some(why)
        } else if failed_edit(t) {
            Some(format!("did not apply \u{b7} {}", reason(t)))
        } else if t.kind == ToolKind::Command && t.is_error {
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
        opens: attach_kind(t.kind).is_some(),
        also: None,
    }
}

/// Extract an answered AskUserQuestion choice from its `input.answers` object (M38 fallback).
fn answer_from_input(input: &Value) -> Option<String> {
    let map = input.get("answers")?.as_object()?;
    let vals: Vec<&str> = map.values().filter_map(Value::as_str).collect();
    (!vals.is_empty()).then(|| vals.join(", "))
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
    t.kind == ToolKind::Edit && t.is_error && !rejected(t)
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
        scroll_end: false,
        picked: false,
        linked: false,
        about: None,
        agents: None,
        scale: 1.0,
        branch: None,
        chat: false,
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
fn writes_whole_file(t: &ToolCall) -> bool {
    t.input.get("content").is_some()
        || (t.files.first()).is_some_and(|f| f.change == FileChange::Added)
}

/// The first file an edit names: the one it changed, else the one it asked for.
fn edit_path(t: &ToolCall) -> String {
    (t.files.first()).map_or_else(|| target(&t.input), |f| f.path.clone())
}

fn edit_target(t: &ToolCall) -> String {
    edit_target_of(&edit_path(t), t.files.len())
}

/// "a.rs", or "a.rs +2" when the edit changed two more files.
fn edit_target_of(first: &str, files: usize) -> String {
    match files {
        0 | 1 => first.to_string(),
        n => format!("{first} +{}", n - 1),
    }
}

pub(crate) fn target(input: &Value) -> String {
    [
        "file_path",
        "notebook_path",
        "command",
        "path",
        "pattern",
        "url",
    ]
    .iter()
    .map(|k| str_of(input, k))
    .find(|s| !s.is_empty())
    .unwrap_or_default()
}

/// Lines an edit adds and removes.
pub(super) fn line_counts(t: &ToolCall) -> (usize, usize) {
    let (old, new) = edit_strings(t);
    if old.is_empty() && new.is_empty() {
        let lines = || (t.files.iter()).flat_map(|f| f.hunks.iter().flat_map(|h| &h.lines));
        let of = |sign: char| lines().filter(|l| l.starts_with(sign)).count();
        return (of('+'), of('-'));
    }
    (new.lines().count(), old.lines().count())
}

/// "+3 \u{2212}2" for an edit tool. Failure is the row's state, not a stat.
pub(super) fn stat(t: &ToolCall) -> Option<String> {
    if t.kind != ToolKind::Edit {
        return None;
    }
    let (a, r) = line_counts(t);
    Some(if r == 0 {
        format!("+{a}")
    } else {
        format!("+{a} \u{2212}{r}")
    })
}

pub(crate) fn file_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map_or_else(|| path.to_string(), |f| f.to_string_lossy().into_owned())
}

/// Maximum number of parsed Markdown pieces kept in [`PARSED`].
const PARSED_MAX_ENTRIES: usize = 512;
/// Maximum total source bytes cached in [`PARSED`] (evicts LRU entries past this budget).
const PARSED_MAX_BYTES: usize = 8 * 1024 * 1024;

type ParseKey = (NodeId, usize);

struct ParseEntry {
    streaming: bool,
    text: String,
    blocks: Blocks,
    seq: u64,
}

#[derive(Default)]
struct ParseCache {
    entries: HashMap<ParseKey, ParseEntry>,
    visited: std::collections::HashSet<ParseKey>,
    total_bytes: usize,
    seq: u64,
}

impl ParseCache {
    fn get_or_parse(
        &mut self,
        id: NodeId,
        piece: usize,
        text: &str,
        streaming: bool,
        max_entries: usize,
        max_bytes: usize,
    ) -> Blocks {
        let key = (id, piece);
        self.visited.insert(key);
        self.seq = self.seq.wrapping_add(1);
        let seq = self.seq;
        if let Some(e) = self.entries.get_mut(&key) {
            if e.streaming == streaming
                && e.text == text
                && (!e.blocks.is_empty() || text.is_empty())
            {
                e.seq = seq;
                return e.blocks.clone();
            }
            self.total_bytes = self.total_bytes.saturating_sub(e.text.len());
            e.streaming = streaming;
            e.text = text.to_string();
            e.blocks = Blocks::from(markdown::parse(text, streaming));
            e.seq = seq;
            self.total_bytes = self.total_bytes.saturating_add(e.text.len());
            let out = e.blocks.clone();
            self.evict(max_entries, max_bytes, key);
            return out;
        }
        let blocks = Blocks::from(markdown::parse(text, streaming));
        let len = text.len();
        self.entries.insert(
            key,
            ParseEntry {
                streaming,
                text: text.to_string(),
                blocks: blocks.clone(),
                seq,
            },
        );
        self.total_bytes = self.total_bytes.saturating_add(len);
        self.evict(max_entries, max_bytes, key);
        blocks
    }

    fn evict(&mut self, max_entries: usize, max_bytes: usize, keep: ParseKey) {
        while self.entries.len() > 1
            && (self.entries.len() > max_entries || self.total_bytes > max_bytes)
        {
            let victim = self
                .entries
                .iter()
                .filter(|&(&k, _)| k != keep)
                .min_by_key(|(_, e)| e.seq)
                .map(|(&k, _)| k);
            let Some(k) = victim else {
                break;
            };
            if let Some(old) = self.entries.remove(&k) {
                self.total_bytes = self.total_bytes.saturating_sub(old.text.len());
            }
        }
    }

    /// Drop every entry not visited since the last sweep (cleared epochs, closed chats, deleted
    /// nodes, switched projects).
    fn sweep(&mut self) {
        let visited = std::mem::take(&mut self.visited);
        let mut bytes = 0usize;
        self.entries.retain(|k, e| {
            let keep = visited.contains(k);
            if keep {
                bytes += e.text.len();
            }
            keep
        });
        self.total_bytes = bytes;
        if self.entries.is_empty() {
            self.entries.shrink_to_fit();
        }
    }
}

thread_local! {
    static PARSED: std::cell::RefCell<ParseCache> = Default::default();
}

/// `markdown::parse`, remembered per node and piece (`reply_pieces`; 0 for a message of yours)
/// while its text and streaming flag are unchanged: a streaming reply re-parses only its last
/// piece on each delta and overwrites its streaming entry in place when finished. Swept at the
/// end of each [`derive`] so cleared/closed/deleted messages are dropped immediately, and LRU
/// capped by entries and source bytes.
pub(super) fn parsed(id: NodeId, piece: usize, text: &str, streaming: bool) -> Blocks {
    PARSED.with(|c| {
        c.borrow_mut().get_or_parse(
            id,
            piece,
            text,
            streaming,
            PARSED_MAX_ENTRIES,
            PARSED_MAX_BYTES,
        )
    })
}

/// Drop cached parses that were not used in the latest `derive()` pass.
pub(super) fn sweep_parsed() {
    PARSED.with(|c| c.borrow_mut().sweep());
}

pub(crate) fn title_of(prompt: &str) -> String {
    let line = prompt.trim().lines().next().unwrap_or("").trim();
    if line.chars().count() > 40 {
        let cut: String = line.chars().take(39).collect();
        format!("{}…", cut.trim_end())
    } else {
        line.to_string()
    }
}

/// The first other window that edited `path`.
fn also_edited_by(
    edits_by_win: &[(WinId, String, BTreeSet<String>)],
    win: WinId,
    path: &str,
) -> Option<AlsoEdited> {
    let other = edits_by_win
        .iter()
        .find(|(w, _, paths)| *w != win && paths.contains(path))?;
    Some(AlsoEdited {
        win: other.0,
        name: other.1.clone(),
    })
}

/// The chip's tooltip on a branch window's tab (UX `.bw-turn` title).
pub const BRANCH_POINT_TIP: &str = "Show the message this branch forks";

/// The message a branch window forks, by the branch line drawn to it: (window, item) and the
/// chip's tooltip. `None` for a window nothing branches from.
pub fn branch_point(windows: &[Win], links: &[Link], win: WinId) -> Option<(WinId, usize, String)> {
    let link = links
        .iter()
        .find(|l| l.kind == LinkKind::Branch && l.to_win == win)?;
    let from = windows.iter().find(|w| w.id == link.from_win)?;
    let Body::Thread { .. } = &from.body else {
        return None;
    };
    Some((link.from_win, link.from_item, BRANCH_POINT_TIP.to_string()))
}

/// A row that edits the file it names.
fn edits_file(r: &ToolRow) -> bool {
    matches!(r.verb.as_str(), "Edit" | "Write")
}

/// M55: mark every edit row whose file another thread window also edited with that window's name,
/// and the group holding it with a warning. Reads the rows already built, so it sees what each
/// window shows (a branch holds its own edits only; the chat holds the ones before the fork too).
/// A warning only: nothing is blocked.
pub(super) fn mark_shared_edits(windows: &mut [Win]) {
    let edits: Vec<(WinId, String, BTreeSet<String>)> = windows
        .iter()
        .filter_map(|w| match &w.body {
            Body::Thread { items, .. } => {
                let mut paths = BTreeSet::new();
                for it in items {
                    match it {
                        Item::Tool(r) if edits_file(r) => {
                            paths.insert(r.target.clone());
                        }
                        Item::ToolGroup(g) => paths.extend(
                            g.rows
                                .iter()
                                .filter(|r| edits_file(r))
                                .map(|r| r.target.clone()),
                        ),
                        _ => {}
                    }
                }
                (!paths.is_empty()).then(|| (w.id, w.title.clone(), paths))
            }
            _ => None,
        })
        .collect();
    if edits.len() < 2 {
        return;
    }
    for w in windows {
        let id = w.id;
        let Body::Thread { items, .. } = &mut w.body else {
            continue;
        };
        let mark = |r: &mut ToolRow| {
            if edits_file(r) {
                r.also = also_edited_by(&edits, id, &r.target);
            }
        };
        for it in items {
            match it {
                Item::Tool(r) => mark(r),
                Item::ToolGroup(g) => {
                    g.rows.iter_mut().for_each(mark);
                    g.warn = g.rows.iter().find_map(|r| {
                        r.also
                            .as_ref()
                            .map(|a| format!("{}: also edited in {}", file_name(&r.target), a.name))
                    });
                }
                _ => {}
            }
        }
    }
}

/// Branch name from a title: lowercase words joined by dashes, at most three words.
pub(super) fn slug(title: &str) -> String {
    let words: Vec<String> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(3)
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() {
        return "branch".into();
    }
    // Capped so the crumb and the composer tab stay short.
    let s = words.join("-");
    match s.char_indices().nth(SLUG_MAX) {
        Some((cut, _)) => s[..cut].trim_end_matches('-').to_string(),
        None => s,
    }
}

pub(super) const SLUG_MAX: usize = 24;

#[cfg(test)]
mod group2_tests {
    use super::*;
    use clerse_protocol::ToolPermission;

    #[test]
    fn minimised_lines_join_the_sentence_before_them_or_a_line_of_their_own() {
        let read = |state| {
            Item::Tool(ToolRow {
                verb: "Read".into(),
                target: "a.rs".into(),
                stat: None,
                time: None,
                state,
                index: 0,
                opens: true,
                also: None,
            })
        };
        let words = || {
            Item::reply(
                vec![crate::canvas::scene::Block::Paragraph(vec![])],
                vec![],
                false,
            )
        };
        let silent = || Item::reply(Vec::<crate::canvas::scene::Block>::new(), vec![], false);
        let done = read(ToolState::Done);
        let running = read(ToolState::Running);
        let after = |tools: Vec<Item>| {
            let Item::Assistant { blocks, .. } = words() else {
                unreachable!()
            };
            Item::Assistant {
                blocks,
                attachments: vec![],
                streaming: false,
                after: crate::canvas::scene::After { plan: None, tools },
            }
        };
        // After a sentence: its wrench; a running line stays, and the next finished one after
        // it starts a line of wrenches the one after joins.
        assert_eq!(
            minimise(vec![
                words(),
                done.clone(),
                running.clone(),
                done.clone(),
                done.clone()
            ]),
            vec![
                after(vec![done.clone()]),
                running,
                Item::ToolsFolded(vec![done.clone(), done.clone()])
            ]
        );
        // A reply with no words hosts nothing: its wrench goes on a line of its own.
        assert_eq!(
            minimise(vec![silent(), done.clone()]),
            vec![silent(), Item::ToolsFolded(vec![done])]
        );
        // The Progress note follows the sentence the same way.
        let mut items = vec![words()];
        plan_note(&mut items, (1, 3));
        assert_eq!(items[0].plan_note(), Some((1, 3)));
        let mut items = vec![silent()];
        plan_note(&mut items, (1, 3));
        assert_eq!(items[1], Item::PlanNote { done: 1, total: 3 });
    }

    #[test]
    fn preview_is_capped_at_nine_lines() {
        assert_eq!(PREVIEW_ROWS, 9);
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
            x: 0.,
            y: 0.,
            created_at: 0,
        }
    }

    #[test]
    fn stopped_tool_without_result_says_not_run() {
        let n = reply(NodeStatus::Error, EndReason::Cancelled);
        let t = ToolCall {
            files: vec![],
            id: "t1".into(),
            name: "Bash".into(),
            kind: crate::fixtures::kind_of("Bash"),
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

    fn bare_thread(id: WinId, title: &str, items: Vec<Item>) -> Win {
        Win {
            about: None,
            agents: None,
            id,
            section: None,
            kind: WinKind::Thread,
            title: title.into(),
            meta: None,
            status: TabStatus::None,
            turn_time: None,
            mode: None,
            folded: false,
            stack: None,
            dimmed: false,
            clay: false,
            scroll_end: false,
            picked: false,
            linked: false,
            scale: 1.0,
            branch: None,
            chat: false,
            rect: ZERO,
            body: Body::Thread {
                items,
                composer: Composer::Compact {
                    placeholder: String::new(),
                },
            },
        }
    }

    #[test]
    fn a_branch_points_at_the_message_it_forks_and_says_which_turn() {
        let user = || Item::User {
            blocks: Blocks::default(),
            attempts: None,
        };
        let windows = vec![
            bare_thread(1, "main", vec![user(), Item::ToolsFolded(vec![]), user()]),
            bare_thread(5, "Per-tool timeouts", vec![]),
        ];
        let links = vec![Link {
            kind: LinkKind::Branch,
            from_win: 1,
            from_item: 2,
            from_attachment: None,
            to_win: 5,
        }];
        assert_eq!(
            branch_point(&windows, &links, 5),
            Some((1, 2, "Show the message this branch forks".to_string()))
        );
        assert_eq!(
            branch_point(&windows, &links, 1),
            None,
            "a chat forks nothing"
        );
    }

    #[test]
    fn marking_shared_edits_names_the_other_window_on_the_row_and_warns_on_its_group() {
        let edit = |path: &str, index| ToolRow {
            verb: "Edit".into(),
            target: path.into(),
            stat: None,
            time: None,
            state: ToolState::Done,
            index,
            opens: true,
            also: None,
        };
        let group = |rows: Vec<ToolRow>| {
            Item::ToolGroup(ToolGroup {
                lead: "Edited".into(),
                rest: String::new(),
                stat: None,
                state: ToolState::Done,
                rows,
                open: false,
                warn: None,
            })
        };
        let thread = |id: WinId, title: &str, items| bare_thread(id, title, items);
        let mut wins = vec![
            thread(
                1,
                "Permission timeouts",
                vec![group(vec![edit("a.rs", 0), edit("b.rs", 1)])],
            ),
            thread(5, "Per-tool timeouts", vec![Item::Tool(edit("b.rs", 0))]),
        ];
        mark_shared_edits(&mut wins);
        let Body::Thread { items, .. } = &wins[0].body else {
            panic!()
        };
        let Item::ToolGroup(g) = &items[0] else {
            panic!()
        };
        assert_eq!(g.rows[0].also, None, "a.rs is only here");
        let also = g.rows[1].also.as_ref().expect("b.rs is in both");
        assert_eq!((also.win, also.name.as_str()), (5, "Per-tool timeouts"));
        assert_eq!(
            g.warn.as_deref(),
            Some("b.rs: also edited in Per-tool timeouts")
        );
        let Body::Thread { items, .. } = &wins[1].body else {
            panic!()
        };
        let Item::Tool(r) = &items[0] else { panic!() };
        assert_eq!(
            r.also.as_ref().map(|a| a.win),
            Some(1),
            "and the other way round"
        );
    }

    /// An edit is read by its kind and its files, whatever the CLI calls the tool: one patch of
    /// two files is one row, and its window has both.
    #[test]
    fn one_edit_of_several_files_is_one_row_and_one_diff() {
        let file = |path: &str, change, lines: &[&str]| clerse_protocol::FilePatch {
            path: path.into(),
            change,
            hunks: vec![clerse_protocol::PatchHunk {
                old_start: 1,
                new_start: 1,
                lines: lines.iter().map(|l| l.to_string()).collect(),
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
        let row = tool_row(&n, 0, &t, &[], None, 0);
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
        let w = attachment_window(1, &t, at);
        assert!(w.title.contains("a.rs +1"), "{}", w.title);
        let Body::Unified { rows, new_file, .. } = &w.body else {
            panic!("not a diff");
        };
        assert_eq!((rows.len(), *new_file), (4, false));
    }

    #[test]
    fn rejection_stat_distinguishes_denied_deferred_timed_out_and_replied() {
        let mk = |outcome| ToolCall {
            files: vec![],
            id: "t1".into(),
            name: "Bash".into(),
            kind: crate::fixtures::kind_of("Bash"),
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

    #[test]
    fn a_reply_is_cut_where_its_tool_calls_fell() {
        let reply = |text: &str, offsets: &[Option<u32>]| clerse_protocol::NodeContent {
            text: text.into(),
            tools: (offsets.iter())
                .map(|&text_offset| ToolCall {
                    text_offset,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let cut = |text: &str, offsets: &[Option<u32>]| {
            (reply_pieces(&reply(text, offsets), None).into_iter())
                .map(|(at, t)| (at, t.to_string()))
                .collect::<Vec<_>>()
        };
        let s = String::from;
        // Text, tool, text; and a tool first.
        assert_eq!(
            cut("Hello\n\nWorld", &[Some(5)]),
            [(0, s("Hello")), (1, s("World"))]
        );
        assert_eq!(cut("Done.", &[Some(0), Some(0)]), [(2, s("Done."))]);
        // Rows older than the field: the text, then every tool.
        assert_eq!(cut("Done.", &[None, None]), [(0, s("Done."))]);
        // No words yet: they will land after the calls that say where they fell.
        assert_eq!(cut("", &[]), [(0, s(""))]);
        assert_eq!(cut("", &[Some(0)]), [(1, s(""))]);
        assert_eq!(cut("", &[None]), [(0, s(""))]);
        // Offsets no daemon sends (past the end, inside a character, going down) never panic and
        // lose no text.
        assert_eq!(cut("ab", &[Some(99)]), [(0, s("ab"))]);
        assert_eq!(
            cut("a\u{e9}b", &[Some(2)]),
            [(0, s("a")), (1, s("\u{e9}b"))]
        );
        assert_eq!(
            cut("abcd", &[Some(3), Some(1)]),
            [(0, s("abc")), (2, s("d"))]
        );
        // One text for the whole reply stands where its last words do.
        let r = reply("Hello\n\nWorld", &[Some(5)]);
        assert_eq!(reply_pieces(&r, Some("Mine")), [(1, "Mine")]);
    }

    #[test]
    fn answered_question_becomes_you_chose_row() {
        let n = Node {
            id: 2,
            project_id: 1,
            parent_id: Some(1),
            role: Role::Assistant,
            status: NodeStatus::Done,
            content: clerse_protocol::NodeContent {
                tools: vec![ToolCall {
                    files: vec![],
                    id: "q1".into(),
                    name: "AskUserQuestion".into(),
                    kind: crate::fixtures::kind_of("AskUserQuestion"),
                    input: serde_json::json!({"questions": []}),
                    result: Some("ok".into()),
                    is_error: false,
                    started_at: None,
                    finished_at: None,
                    permission: None,
                    text_offset: None,
                }],
                ..Default::default()
            },
            account_id: 1,
            claude_session_id: None,
            x: 0.,
            y: 0.,
            created_at: 0,
        };
        let mut answers = HashMap::new();
        answers.insert("q1".to_string(), "Update the test".to_string());
        let items = reply_items(
            &n,
            vec![],
            &UiState::default(),
            None,
            false,
            &[],
            &HashMap::new(),
            &answers,
            0,
        );
        assert_eq!(items.len(), 1);
        match &items[0] {
            Item::Tool(r) => {
                assert_eq!(r.verb, "You chose:");
                assert_eq!(r.target, "Update the test");
                assert_eq!(r.state, ToolState::Done);
            }
            other => panic!("expected Tool row, got {other:?}"),
        }
    }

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

    #[test]
    fn parse_cache_replaces_streaming_entry_sweeps_unvisited_and_bounds_by_entries_and_bytes() {
        let mut c = ParseCache::default();
        // Streaming -> done replaces the same (node, piece) entry in place rather than keeping both.
        let a = c.get_or_parse(1, 0, "hello **world", true, 16, 1024);
        assert_eq!(c.entries.len(), 1);
        let b = c.get_or_parse(1, 0, "hello **world", false, 16, 1024);
        assert_eq!(c.entries.len(), 1);
        assert_ne!(
            a, b,
            "streaming=true auto-closes **, streaming=false keeps literal"
        );
        // Same key & text returns an O(1) Arc clone of the exact same allocation.
        let b2 = c.get_or_parse(1, 0, "hello **world", false, 16, 1024);
        assert!(std::sync::Arc::ptr_eq(&b.0, &b2.0));

        // Sweep drops entries that were not visited in the latest pass (cleared / closed chats).
        c.get_or_parse(2, 0, "second reply", false, 16, 1024);
        c.sweep();
        assert_eq!(c.entries.len(), 2);
        c.get_or_parse(2, 0, "second reply", false, 16, 1024);
        c.sweep();
        assert_eq!(c.entries.len(), 1);
        assert!(c.entries.contains_key(&(2, 0)));
        assert_eq!(c.total_bytes, "second reply".len());
        // Full sweep (e.g. after /clear) empties the cache completely.
        c.sweep();
        assert!(c.entries.is_empty());
        assert_eq!(c.total_bytes, 0);

        // Entry cap evicts least-recently-used entries.
        for id in 1..=5 {
            c.get_or_parse(id, 0, "short", false, 3, 1024);
        }
        assert_eq!(c.entries.len(), 3);
        assert!(!c.entries.contains_key(&(1, 0)) && !c.entries.contains_key(&(2, 0)));
        assert!(c.entries.contains_key(&(5, 0)));

        // Byte cap evicts older entries when total cached source bytes exceed the budget.
        let mut by_bytes = ParseCache::default();
        let chunk = "x".repeat(60);
        for id in 1..=4 {
            by_bytes.get_or_parse(id, 0, &chunk, false, 100, 120);
        }
        assert!(by_bytes.total_bytes <= 120);
        assert_eq!(by_bytes.entries.len(), 2);
        assert!(by_bytes.entries.contains_key(&(4, 0)));
    }
}
