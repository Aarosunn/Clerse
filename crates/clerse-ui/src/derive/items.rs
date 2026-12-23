//! A thread's rows: a reply cut into its pieces among its tool uses, the plan and permission
//! cards, minimised tool lines, shared-edit marks and titles.

use super::*;
use crate::state::sentence;
use clerse_protocol::{Agent, Shell};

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

/// `turn.cancel` ends the turn as an error whose typed end reason is `cancelled`.
pub(crate) fn was_cancelled(n: &Node) -> bool {
    n.status == NodeStatus::Error && n.content.end == Some(EndReason::Cancelled)
}

/// How long a finished turn took (daemon clock), when the daemon recorded its end.
pub(crate) fn turn_ms(n: &Node) -> Option<i64> {
    n.content.finished_at.map(|f| (f - n.created_at).max(0))
}

/// The failed row of `n`. Out of its limit it says until when, whatever words its CLI has for that,
/// and the words are its tip; else see [`failure_text`].
pub(super) fn failed_item(n: &Node, driver: Driver, tz: &jiff::tz::TimeZone) -> Item {
    let said = n.content.error.as_deref().unwrap_or_default().trim();
    let limited = match n.content.end {
        Some(EndReason::RateLimited) => true,
        // agy says it in words only.
        Some(EndReason::CliError) => {
            let lower = said.to_lowercase();
            lower.contains("limit") || lower.contains("quota")
        }
        _ => false,
    };
    let at = n.content.finished_at.unwrap_or(n.created_at);
    let until = limited.then(|| limit::until(said, at, tz)).flatten();
    let more = last_words(said);
    match until {
        Some(until) => Item::Failed {
            why: format!("Rate limited until {until}"),
            more: more.or_else(|| Some(tip_line(said))),
        },
        None => Item::Failed {
            why: failure_text(n, driver),
            more,
        },
    }
}

/// The failed row's text: the typed end reason picks the wording; the CLI's own text is the detail.
fn failure_text(n: &Node, driver: Driver) -> String {
    let detail = n.content.error.as_deref().unwrap_or("turn failed");
    let detail = shown(detail.trim().lines().next().unwrap_or(detail));
    let detail = plain_line(&detail);
    let agent = agent_name(driver);
    let label = match n.content.end {
        Some(EndReason::Overloaded) => "Overloaded",
        Some(EndReason::RateLimited) => "Rate limited",
        Some(EndReason::Auth) => "Not signed in",
        Some(EndReason::ApiError) => "API error",
        Some(EndReason::SpawnFailed) => &format!("Could not start {agent}"),
        Some(EndReason::Crashed) => &format!("{agent} exited early"),
        Some(EndReason::DaemonRestarted) => "Daemon restarted",
        Some(EndReason::Internal) => "Internal error",
        // cli_error, unknown, completed, cancelled and rows with no reason: the text alone.
        _ => return detail,
    };
    // "daemon restarted mid-turn" says it all.
    if detail.to_lowercase().starts_with(&label.to_lowercase()) {
        return sentence(&detail);
    }
    format!("{label} \u{b7} {detail}")
}

/// How much of a CLI's last words a tip shows: lines, and characters of each.
const TIP_LINES: usize = 12;
const TIP_LINE_CHARS: usize = 300;

/// The last lines of what a CLI said, when it is more than the one line that shows: the real cause
/// often stands last.
pub(super) fn last_words(said: &str) -> Option<String> {
    let lines: Vec<&str> = (said.lines().map(str::trim_end))
        .filter(|l| !l.is_empty())
        .collect();
    let from = lines.len().saturating_sub(TIP_LINES);
    let last: Vec<String> = lines[from..].iter().map(|l| tip_line(l)).collect();
    (lines.len() > 1).then(|| last.join("\n"))
}

fn tip_line(line: &str) -> String {
    plain_text(&shown(line).chars().take(TIP_LINE_CHARS).collect::<String>())
}

/// What the user calls the agent of a chat.
pub(crate) fn agent_name(driver: Driver) -> &'static str {
    match driver {
        Driver::Claude => "Claude",
        Driver::Codex => "Codex",
        Driver::Antigravity => "Antigravity",
        Driver::Unknown => "Agent",
    }
}

/// Text of a request that a model or a server wrote, for a line the user decides by: characters
/// that draw nothing, turn the line around or look like a plain space and are none (control, bidi,
/// zero-width and tag ones, fillers, variation selectors, the other spaces) are made visible.
pub(crate) fn plain_line(s: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{a0}' | '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}'
                | '\u{1680}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}'
                | '\u{2000}'..='\u{200f}' | '\u{2028}'..='\u{202f}' | '\u{205f}'..='\u{206f}'
                | '\u{2800}' | '\u{3000}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
    };
    // One for one: what tells two of them apart counts on it (`derive/ask.rs`, `hidden_change`).
    s.chars()
        .map(|c| if hidden(c) { '\u{fffd}' } else { c })
        .collect()
}

/// [`plain_line`] of a text with lines, which stay lines. A tab is drawn as four spaces.
pub(crate) fn plain_text(s: &str) -> String {
    let lines: Vec<_> = s
        .split('\n')
        .map(|l| plain_line(&l.replace('\t', "    ")))
        .collect();
    lines.join("\n")
}

/// Who asks when it is not the chat itself but one of its agents, by its `name` if that is known.
pub(crate) fn by_agent(name: Option<&str>) -> String {
    match name {
        Some(name) => plain_line(&format!("asked by its agent \u{201c}{name}\u{201d}")),
        None => "asked by an agent it started".into(),
    }
}

/// All of a request that has no layout of its own: what asks, and the input as it came.
pub(crate) fn other_ask(req: &PermissionRequest) -> String {
    let input = serde_json::to_string_pretty(&req.input).unwrap_or_default();
    plain_text(&format!("{}\n{input}", req.tool_name))
}

/// What an "always" on `req` covers, the tool by the name that its rule has and how far that reaches;
/// and the same without the reach, where the tool's name alone is no less clear.
pub(crate) fn always_label(req: &PermissionRequest) -> (String, Option<String>) {
    let tool = plain_line(&req.tool_name);
    match req.driver {
        Driver::Claude => {
            let short = format!("always allow {tool}");
            (format!("{short} in this project"), Some(short))
        }
        // Another CLI's rule is named by what it covers, which can name a place itself (ADR 0029).
        _ => (format!("always, in this project: {tool}"), None),
    }
}

/// How far the "always" of a request of Claude's reaches beside what its button says: the rule is for the
/// whole tool, whatever this request is about. Another CLI's says it in its details (ADR 0029).
pub(crate) fn always_covers(req: &PermissionRequest) -> Option<String> {
    let has_one = req.allow.takes(clerse_protocol::Decision::AllowAlways);
    if req.driver != Driver::Claude || !has_one {
        return None;
    }
    let what = match req.kind {
        ToolKind::Command => "any command, also outside its folder",
        ToolKind::Edit | ToolKind::Read | ToolKind::Search => "any file, also outside its folder",
        ToolKind::Web => "any page or search",
        ToolKind::Agent => "any agent",
        ToolKind::Question | ToolKind::Other => "whatever it is asked",
    };
    Some(format!(
        "{}: {what}, in all its chats and by their agents, until removed in the Hub",
        always_label(req).0
    ))
}

/// An option of a question with what picking it means, if that is said.
pub(crate) fn option_text((label, means): &(String, String)) -> String {
    match means.trim() {
        "" => plain_line(label),
        means => plain_line(&format!("{label}: {means}")),
    }
}

/// "1 file", "3 files".
pub(crate) fn file_count(n: usize) -> String {
    format!("{n} {}", if n == 1 { "file" } else { "files" })
}

/// The card of request `req`. `front`: the keys answer this one; `open`: it shows all of its change.
pub(super) fn card(
    model: &Model,
    req: &PermissionRequest,
    front: bool,
    open: bool,
    clock: &Clock,
) -> PermissionCard {
    let opt = |key: &str, label: &str, primary| PermOption {
        key: key.into(),
        label: label.into(),
        short: None,
        tip: None,
        primary,
        picked: None,
    };
    let seconds_left = req.deadline_ms.map(|at| clock.seconds_to(at));
    let who = match req.driver {
        Driver::Unknown => model.agent_of(req.node_id),
        known => agent_name(known),
    };
    let mut details = ask_details(req);
    let asker = req.agent_id.map(|id| {
        let agent = model.agent(id).map(|a| a.description.trim());
        by_agent(agent.filter(|name| !name.is_empty()))
    });
    details.splice(..0, asker);
    let covers = always_covers(req);
    details.extend(covers.clone());
    if (req.driver, req.kind) == (Driver::Claude, ToolKind::Command) {
        let words = str_of(&req.input, "description");
        details.extend((!words.is_empty()).then(|| plain_line(&format!("{who} says: {words}"))));
    }
    if is_question(req) {
        // One question at a time, each card at its own; only the one with the keys has a cursor.
        let qs = questions(req);
        let (cursor, answers, ticks) = model.half_given(&req.request_id);
        let q = &qs[answers.len().min(qs.len() - 1)];
        let decline = opt("n", "decline", false);
        if q.options.is_empty() && !q.typed || !req.allow.takes(clerse_protocol::Decision::Allow) {
            // Nothing to pick: the whole of it, with the reason, only to be declined.
            let texts: Vec<_> = qs.iter().map(|q| plain_text(&q.question)).collect();
            return PermissionCard {
                request_id: req.request_id.clone(),
                question: answers.len(),
                title: format!("{who} asks"),
                command: texts.join("\n"),
                active: front,
                whole: true,
                seconds_left,
                options: vec![decline],
                files: Default::default(),
                open,
                details,
            };
        }
        let mut options: Vec<PermOption> = q
            .options
            .iter()
            .enumerate()
            .map(|(i, option)| {
                opt(
                    &(i + 1).to_string(),
                    &option_text(option),
                    front && i == cursor,
                )
            })
            .collect();
        let other = q.options.len();
        let words = ticks.words.as_deref();
        options.extend(q.typed.then(|| {
            let at_cursor = front && other == cursor;
            let label = words.map_or("Other\u{2026}".into(), plain_text);
            opt(&(other + 1).to_string(), &label, at_cursor)
        }));
        if q.several {
            // "leave it empty" is no answer among others.
            let ticked = |i: usize| ticks.options.contains(&i);
            for (i, o) in options.iter_mut().enumerate() {
                o.picked = match i {
                    i if i == other => Some(words.is_some()),
                    i if q.optional && i + 1 == other => None,
                    i => Some(ticked(i)),
                };
            }
            let at_cursor = front && options.len() == cursor;
            let done = match ticks.none {
                true => "done: nothing is picked yet",
                false => "done",
            };
            options.push(opt("enter", done, at_cursor));
        }
        options.push(decline);
        return PermissionCard {
            request_id: req.request_id.clone(),
            question: answers.len(),
            title: plain_text(&q.question),
            command: plain_line(&q.header),
            active: front,
            whole: false,
            seconds_left,
            options,
            files: Default::default(),
            open,
            details,
        };
    }
    let named = !req.files.is_empty();
    // What Claude asks is its input, beside the title. Another CLI's sandbox is what the answer
    // opens, so that request has rows of its own.
    let whole = req.driver != Driver::Claude && !named;
    let (title, command) = match req.kind {
        ToolKind::Command => (format!("{who} wants to run"), str_of(&req.input, "command")),
        ToolKind::Edit if whole => (format!("{who} wants to edit"), target(&req.input)),
        ToolKind::Web if whole => (format!("{who} wants to reach"), target(&req.input)),
        _ if whole => (format!("{who} wants to use"), other_ask(req)),
        // The files are named one by one below.
        ToolKind::Edit if named => (format!("{who} wants to edit"), file_count(req.files.len())),
        ToolKind::Edit => (format!("{who} wants to edit"), target(&req.input)),
        _ => (
            format!("{who} wants to use {}", req.tool_name),
            String::new(),
        ),
    };
    let command = if command.is_empty() && whole && req.kind == ToolKind::Edit {
        "files it did not name".into()
    } else if command.is_empty() {
        serde_json::to_string(&req.input).unwrap_or_default()
    } else {
        command
    };
    let command = plain_text(&command);
    // The page's lower-case wording (UX page `.tperm-keys`): an edit is "reject", a command "deny" and
    // "deny and tell Claude why".
    let (always, short) = always_label(req);
    let always = PermOption {
        short,
        tip: covers,
        ..opt("a", &always, false)
    };
    let deny_why = format!("deny and tell {who} why");
    let mut options = match req.kind {
        ToolKind::Command => vec![
            opt("y", "allow once", front),
            always,
            opt("n", "deny", false),
            opt("d", "defer", false),
            opt("r", &deny_why, false),
        ],
        ToolKind::Edit => vec![
            opt("y", "allow once", front),
            always,
            opt("n", "reject", false),
            opt("d", "defer", false),
        ],
        _ => vec![
            opt("y", "allow once", front),
            always,
            opt("n", "deny", false),
            opt("d", "defer", false),
        ],
    };
    options.retain(|o| match o.key.as_ref() {
        "y" => req.allow.takes(clerse_protocol::Decision::Allow),
        "a" => req.allow.takes(clerse_protocol::Decision::AllowAlways),
        _ => true,
    });
    PermissionCard {
        request_id: req.request_id.clone(),
        question: 0,
        title,
        command,
        active: front,
        whole,
        seconds_left,
        files: ask_files(req),
        open,
        details,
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
/// each with the index of the tool call it stands before) among its tool uses, their files as seen
/// from `folder`, the workspace's. Reads and searches that follow each other
/// fold into one summary line, and so do file edits (a lone one stays a plain line); every
/// other tool is its own line.
#[allow(clippy::too_many_arguments)]
pub(super) fn reply_items<'a>(
    n: &Node,
    folder: &str,
    said: Vec<(usize, Item)>,
    ui: &UiState,
    plan: Option<&[PlanStep]>,
    plan_pinned: bool,
    pending: &[&PermissionRequest],
    question_answers: &HashMap<String, String>,
    agent_of: impl Fn(&ToolCall) -> Option<&'a Agent>,
    left: &Left,
    shells: &[&Shell],
    clock: &Clock,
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
    let show_plan = |steps: &[PlanStep], items: &mut Vec<Item>| {
        let hidden = plan_pinned || ui.plan_hidden.contains(&n.id);
        plan_note(items, steps, (!hidden).then(|| steps.to_vec()));
    };
    let about_question = |i: usize, verb: &str, target: String| {
        Item::Tool(ToolRow {
            verb: verb.into(),
            target,
            stat: None,
            time: None,
            state: ToolState::Done,
            index: i,
            opens: false,
            also: None,
            background: None,
        })
    };
    let first_left = n.content.tools.iter().position(leaves_question);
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
                show_plan(steps, &mut items);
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
                items.push(about_question(i, "You chose:", chosen));
                continue;
            }
            // One nobody waits for: its card stands under the reply, then one row says what was
            // picked, for all the reply left.
            if leaves_question(t) && (*left != Left::Nothing || t.result.is_some()) {
                let row = match left {
                    Left::Chose(c) if Some(i) == first_left => ("You chose:", c.clone()),
                    Left::Words | Left::Nothing => (ASKED, asked(&t.input)),
                    _ => continue,
                };
                flush(&mut run, &mut items);
                items.push(about_question(i, row.0, row.1));
                continue;
            }
        }
        let mut row = tool_row(n, i, t, pending, clock);
        row.target = in_folder(t, row.target, folder);
        if let Some(a) = agent_of(t) {
            row.opens = true;
            show_agent(&mut row, t, a);
        }
        if let Some(s) = shells.iter().find(|s| s.tool_call_id == t.id) {
            shells::show_on(&mut row, s);
        }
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
    if let Some(steps) = plan.filter(|_| last_task.is_none()) {
        show_plan(steps, &mut items);
    }
    if ui.tools_min { minimise(items) } else { items }
}

/// The quiet Progress note of `steps` at the end of `items`: after the sentence before it when
/// there is one (UX page `planNote`: `.tplan-in`), else a line of its own. `card`: the steps, when
/// their card floats over the chat.
fn plan_note(items: &mut Vec<Item>, steps: &[PlanStep], card: Option<Vec<PlanStep>>) {
    let done = steps.iter().filter(|s| s.state == PlanState::Done).count();
    let total = steps.len();
    match (items.last_mut(), card) {
        (Some(Item::Assistant { blocks, after, .. }), card) if !blocks.is_empty() => {
            (after.plan, after.card) = (Some((done, total)), card);
        }
        (_, Some(steps)) => items.push(Item::Plan(steps)),
        (_, None) => items.push(Item::PlanNote { done, total }),
    }
}

/// A reply's items with its finished tool lines minimised (UX page `setMin`): each becomes a
/// wrench after the sentence before it, or, with no sentence there (a tool line still running,
/// a card, the reply's start, a reply with no words), on a line of wrenches of its own that the
/// next ones join. What
/// still runs stays a line.
pub(crate) fn minimise(items: Vec<Item>) -> Vec<Item> {
    let finished = |it: &Item| match it {
        Item::Tool(r) => r.over() && r.verb != "You chose:",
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

/// What the row of a question without an answer begins with.
pub(super) use clerse_theme::components::ASKED;

/// The questions of a `question` call, one after the other.
pub(super) fn asked(input: &Value) -> String {
    let all = input.get("questions").and_then(Value::as_array);
    let all = all.into_iter().flatten();
    let words = all
        .filter_map(|q| q.get("question")?.as_str())
        .flat_map(str::split_whitespace);
    plain_line(&words.collect::<Vec<_>>().join(" "))
}

/// Extract an answered AskUserQuestion choice from its `input.answers` object (M38 fallback).
fn answer_from_input(input: &Value) -> Option<String> {
    let map = input.get("answers")?.as_object()?;
    let said = chosen(map, &questions_in(input));
    (!said.is_empty()).then_some(said)
}

pub(crate) fn title_of(prompt: &str) -> String {
    let line = shown(prompt.trim().lines().next().unwrap_or("").trim());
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

/// The tooltip of the label that stands there once that message was cleared (UX `detachBranches`).
pub const CUT_TIP: &str =
    "The message this branch forked from was cleared. The branch keeps its own session.";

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
        for it in items.iter_mut() {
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
mod tests {
    use super::*;

    #[test]
    fn a_failed_reply_says_its_reason_once() {
        let text = |end: &str, error: &str| {
            let n = serde_json::json!({
                "id": 2, "project_id": 1, "parent_id": 1, "role": "assistant", "status": "error",
                "content": {"text": "", "end": end, "error": error}, "account_id": 1,
                "claude_session_id": null, "x": 0.0, "y": 0.0, "created_at": 0
            });
            failure_text(&serde_json::from_value(n).unwrap(), Driver::Claude)
        };
        let restarted = text("daemon_restarted", "daemon restarted mid-turn");
        assert_eq!(restarted, "Daemon restarted mid-turn");
        let overloaded = text("overloaded", "try again later");
        assert_eq!(overloaded, "Overloaded \u{b7} try again later");
    }

    #[test]
    fn a_reply_out_of_its_limit_says_until_when_and_its_tip_the_rest() {
        use jiff::tz::{Offset, TimeZone};
        let berlin = TimeZone::fixed(Offset::constant(1));
        // 2026-12-22 19:00 there.
        let at = "2026-12-22T18:00:00Z".parse::<jiff::Timestamp>().unwrap();
        let row = |end: &str, error: &str| {
            let n = serde_json::json!({
                "id": 2, "project_id": 1, "parent_id": 1, "role": "assistant", "status": "error",
                "content": {"text": "", "end": end, "error": error,
                    "finished_at": at.as_millisecond()}, "account_id": 1,
                "claude_session_id": null, "x": 0.0, "y": 0.0, "created_at": 0
            });
            match failed_item(&serde_json::from_value(n).unwrap(), Driver::Codex, &berlin) {
                Item::Failed { why, more } => (why, more),
                it => panic!("{it:?}"),
            }
        };
        let until = |s: &str| format!("Rate limited until {s}");
        let codex = "You\u{2019}ve hit your usage limit. Upgrade to Pro \
                     (https://chatgpt.com/explore/pro) or try again at 11:41 PM.";
        let claude = "You've hit your session limit \u{b7} resets 3am (Europe/Berlin)";
        let agy = "Individual quota reached. Please upgrade. Resets in 80h23m11s.";
        for (end, said, says) in [
            ("rate_limited", codex, "23:41"),
            ("rate_limited", claude, "Dec 23, 3:00"),
            ("cli_error", agy, "Dec 26, 3:23"),
        ] {
            assert_eq!(row(end, said), (until(says), Some(said.into())));
        }
        // No time in it, or no limit: the words themselves.
        for (end, said, says) in [
            ("rate_limited", "slow down", "Rate limited \u{b7} slow down"),
            (
                "cli_error",
                "try again at 11:41 PM",
                "try again at 11:41 PM",
            ),
        ] {
            assert_eq!(row(end, said), (says.into(), None));
        }
    }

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
                background: None,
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
                after: crate::canvas::scene::After {
                    tools,
                    ..Default::default()
                },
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
        let steps = [PlanState::Done, PlanState::Doing, PlanState::Todo].map(|state| PlanStep {
            text: "step".into(),
            state,
        });
        let mut items = vec![words()];
        plan_note(&mut items, &steps, None);
        assert_eq!(items[0].plan_note(), Some((1, 3)));
        assert_eq!(items[0].plan_card(), None);
        // While its card shows too.
        plan_note(&mut items, &steps, Some(steps.to_vec()));
        assert_eq!((items.len(), items[0].plan_note()), (1, Some((1, 3))));
        assert_eq!(items[0].plan_card(), Some(&steps[..]));
        let mut items = vec![silent()];
        plan_note(&mut items, &steps, None);
        assert_eq!(items[1], Item::PlanNote { done: 1, total: 3 });
    }

    /// The user decides by these words, so none is left out and none of them hides.
    #[test]
    fn another_clis_request_is_shown_whole_with_what_would_hide() {
        let ask = |driver, kind, input| PermissionRequest {
            driver,
            request_id: "r".into(),
            project_id: 1,
            node_id: 2,
            agent_id: None,
            allow: clerse_protocol::Allow::Always,
            tool_name: "mail\u{202e}".into(),
            kind,
            input,
            files: vec![],
            details: vec!["a\u{200b}b".into()],
            tool_use_id: None,
            description: None,
            decision_reason: None,
            ask_rule: None,
            requested_at: None,
            deadline_ms: Some(0),
            counts_from: None,
            mode: Default::default(),
        };
        let shown = |driver, kind, input| {
            let card = card(
                &Model::new("/p"),
                &ask(driver, kind, input),
                true,
                false,
                &Clock::at(0),
            );
            (card.title, card.command, card.whole)
        };
        for hides in [
            '\u{a0}',
            '\u{1680}',
            '\u{2000}',
            '\u{200a}',
            '\u{202f}',
            '\u{205f}',
            '\u{3000}',
            '\u{fe00}',
            '\u{fe0f}',
            '\u{e0100}',
        ] {
            let line = plain_line(&format!("rm{hides}x"));
            assert_eq!(line, "rm\u{fffd}x", "{hides:?}");
        }
        let hides = "ls\n\trm \u{202e}fr-\u{061c}\u{3164}";
        let command = serde_json::json!({ "command": hides, "cwd": "/p" });
        assert_eq!(
            shown(Driver::Codex, ToolKind::Command, command.clone()),
            (
                "Codex wants to run".into(),
                "ls\n    rm \u{fffd}fr-\u{fffd}\u{fffd}".into(),
                true
            )
        );
        assert_eq!(
            shown(Driver::Claude, ToolKind::Command, command),
            (
                "Claude wants to run".into(),
                "ls\n    rm \u{fffd}fr-\u{fffd}\u{fffd}".into(),
                false
            )
        );
        let said = serde_json::json!({ "command": "ls", "description": "List \u{202e}all" });
        let request = ask(Driver::Claude, ToolKind::Command, said);
        assert_eq!(
            card(&Model::new("/p"), &request, true, false, &Clock::at(0)).details,
            [
                "a\u{fffd}b".into(),
                always_covers(&request).unwrap(),
                "Claude says: List \u{fffd}all".into()
            ]
        );
        let options = serde_json::json!([
            { "label": "A", "description": "keeps\u{202e} it" }, { "label": "B" }]);
        let question = serde_json::json!({ "questions": [
            { "question": "Which?", "header": "H", "options": options }] });
        let request = ask(Driver::Claude, ToolKind::Question, question);
        let options = card(&Model::new("/p"), &request, true, false, &Clock::at(0)).options;
        let labels: Vec<_> = options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(
            labels,
            ["A: keeps\u{fffd} it", "B", "Other\u{2026}", "decline"]
        );
        let host = serde_json::json!({ "url": "https://a.example" });
        assert_eq!(
            shown(Driver::Codex, ToolKind::Web, host),
            (
                "Codex wants to reach".into(),
                "https://a.example".into(),
                true
            )
        );
        let other = serde_json::json!({ "message": "Send?" });
        assert_eq!(
            shown(Driver::Codex, ToolKind::Other, other),
            (
                "Codex wants to use".into(),
                "mail\u{fffd}\n{\n  \"message\": \"Send?\"\n}".into(),
                true
            )
        );
        let unnamed = serde_json::json!({ "file_path": null });
        let (_, files, _) = shown(Driver::Codex, ToolKind::Edit, unnamed);
        assert_eq!(files, "files it did not name");
        let line = "+\tx \u{202e}y".to_owned();
        let patch = FilePatch {
            hunks: vec![clerse_protocol::PatchHunk {
                old_start: 1,
                new_start: 1,
                lines: vec![line],
            }],
            ..Default::default()
        };
        let edit = PermissionRequest {
            files: vec![patch],
            ..ask(Driver::Codex, ToolKind::Edit, Value::Null)
        };
        assert_eq!(ask_files(&edit)[0].rows[0].text, "    x \u{fffd}y");

        // Another CLI's rule says how far it reaches; one of an agent says whose it is.
        let by_agent = PermissionRequest {
            agent_id: Some(7),
            ..edit
        };
        let card = card(&Model::new("/p"), &by_agent, true, false, &Clock::at(0));
        assert_eq!(card.details[0], "asked by an agent it started");
        let always = card.options.iter().find(|o| o.key == "a").unwrap();
        assert_eq!(always.label, "always, in this project: mail\u{fffd}");
    }

    fn bare_thread(id: WinId, title: &str, items: Vec<Item>) -> Win {
        Win {
            pane: Some(pane::WindowKind::Branch),
            ..Win::new(
                id,
                WinKind::Thread,
                title,
                ZERO,
                Body::Thread {
                    items: items.into(),
                    composer: Composer::Compact {
                        placeholder: String::new(),
                    },
                },
            )
        }
    }

    #[test]
    fn a_branch_points_at_the_message_it_forks_and_says_which_turn() {
        let user = || Item::User {
            blocks: Blocks::default(),
            files: vec![],
            attempts: vec![],
            unsent: false,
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
            background: None,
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
                    stopped: None,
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
            "",
            vec![],
            &UiState::default(),
            None,
            false,
            &[],
            &answers,
            |_| None,
            &Left::Nothing,
            &[],
            &Clock::at(0),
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
}
