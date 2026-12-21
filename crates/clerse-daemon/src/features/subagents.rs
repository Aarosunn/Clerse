//! Per-chat subagent tracking (`subagent.list`, `subagent_updated`).
//!
//! Tracks `Agent` spawns, `system:task_*` lifecycle lines, subagent-scoped `assistant`/`user`
//! tool calls (carried by `parent_tool_use_id`), and the spawn's `tool_use_result` summary.
//! Kept in daemon memory per daemon lifetime (reconnect-safe, no DB migration); subagent tool
//! calls never become top-level chat items and never pollute the main chat's `plan.get`.

use crate::App;
use crate::data::store::now_ms;
use crate::drivers::claude::{
    SubagentResultLine, SubagentToolResultLine, SubagentToolUseLine, TaskNotificationLine,
    TaskProgressLine, TaskStartedLine, root_of,
};
use clerse_protocol::{Event, NodeId, ProjectId, RpcError, Subagent, SubagentStatus, ToolCall};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

const MAX_RECENT_TOOLS: usize = 3;
const MAX_TOOL_LABEL_CHARS: usize = 120;

/// Daemon-wide in-memory registry of subagents, keyed by chat root [`NodeId`].
#[derive(Default)]
pub(crate) struct Subagents {
    chats: Mutex<HashMap<NodeId, ChatSubagents>>,
}

#[derive(Default)]
struct ChatSubagents {
    order: Vec<String>,
    by_tool: HashMap<String, Entry>,
    by_task_id: HashMap<String, String>,
}

struct Entry {
    agent: Subagent,
    seen_tools: HashSet<String>,
    pending_task_tools: HashMap<String, ToolCall>,
    model_resolved: bool,
}

fn is_agent_task(line: &TaskStartedLine) -> bool {
    if line.subagent_type.is_some() {
        return true;
    }
    line.task_type
        .as_deref()
        .is_some_and(|t| t.to_ascii_lowercase().contains("agent"))
}

fn parse_status(s: &str) -> Option<SubagentStatus> {
    match s.to_ascii_lowercase().as_str() {
        "completed" | "done" | "success" => Some(SubagentStatus::Done),
        "failed" | "error" | "killed" | "cancelled" | "canceled" | "stopped" => {
            Some(SubagentStatus::Failed)
        }
        "running" | "in_progress" | "pending" => Some(SubagentStatus::Running),
        _ => None,
    }
}

fn finish_entry(entry: &mut Entry, status: SubagentStatus, at_ms: i64) -> bool {
    let before = (entry.agent.status, entry.agent.ended_at);
    entry.agent.status = status;
    if matches!(status, SubagentStatus::Done | SubagentStatus::Failed)
        && entry.agent.ended_at.is_none()
    {
        entry.agent.ended_at = Some(at_ms.max(entry.agent.started_at));
    }
    (entry.agent.status, entry.agent.ended_at) != before
}

fn str_field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn rel_path(raw: &str, project_root: Option<&Path>) -> String {
    if let Some(root) = project_root
        && let Ok(rel) = Path::new(raw).strip_prefix(root)
    {
        let s = rel.to_string_lossy();
        if !s.is_empty() {
            return s.into_owned();
        }
    }
    raw.to_owned()
}

/// Concise one-line label for a subagent's tool call (e.g. `"Read a.txt"`, `"Glob *"`).
pub(crate) fn format_tool_label(name: &str, input: &Value, project_root: Option<&Path>) -> String {
    let arg = match name {
        "Read" | "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => str_field(input, "file_path")
            .or_else(|| str_field(input, "notebook_path"))
            .map(|p| rel_path(p, project_root)),
        "Bash" => str_field(input, "command")
            .and_then(|c| c.lines().map(str::trim).find(|l| !l.is_empty()))
            .map(str::to_owned),
        "Glob" => str_field(input, "pattern").map(str::to_owned),
        "Grep" => str_field(input, "pattern").map(|pat| {
            if let Some(p) = str_field(input, "path") {
                format!("\"{pat}\" in {}", rel_path(p, project_root))
            } else {
                format!("\"{pat}\"")
            }
        }),
        "ToolSearch" | "WebSearch" => str_field(input, "query").map(str::to_owned),
        "WebFetch" => str_field(input, "url").map(str::to_owned),
        "TaskCreate" => str_field(input, "subject").map(str::to_owned),
        "TaskUpdate" => {
            let id = input.get("taskId").and_then(|v| match v {
                Value::String(s) => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            });
            let st = str_field(input, "status");
            match (id, st) {
                (Some(id), Some(st)) => Some(format!("#{id} {st}")),
                (Some(id), None) => Some(format!("#{id}")),
                (None, Some(st)) => Some(st.to_owned()),
                (None, None) => None,
            }
        }
        _ => [
            "file_path",
            "command",
            "path",
            "pattern",
            "query",
            "url",
            "subject",
            "description",
        ]
        .iter()
        .find_map(|k| str_field(input, k))
        .map(|s| rel_path(s, project_root)),
    };
    let raw = match arg {
        Some(a) if !a.is_empty() => format!("{name} {a}"),
        _ => name.to_owned(),
    };
    let single_line: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single_line.chars();
    let prefix: String = chars.by_ref().take(MAX_TOOL_LABEL_CHARS).collect();
    if chars.next().is_some() {
        let trimmed: String = prefix
            .chars()
            .take(MAX_TOOL_LABEL_CHARS.saturating_sub(1))
            .collect();
        format!("{}…", trimmed.trim_end())
    } else {
        prefix
    }
}

impl ChatSubagents {
    fn list(&self) -> Vec<Subagent> {
        self.order
            .iter()
            .filter_map(|id| self.by_tool.get(id).map(|e| e.agent.clone()))
            .collect()
    }

    fn resolve_key(&self, tool_use_id: Option<&str>, task_id: Option<&str>) -> Option<String> {
        if let Some(tid) = tool_use_id
            && self.by_tool.contains_key(tid)
        {
            return Some(tid.to_owned());
        }
        if let Some(task) = task_id
            && let Some(tid) = self.by_task_id.get(task)
            && self.by_tool.contains_key(tid)
        {
            return Some(tid.clone());
        }
        None
    }

    fn link_task_id(&mut self, tool_use_id: &str, task_id: Option<&str>) -> bool {
        let Some(task) = task_id.filter(|s| !s.is_empty()) else {
            return false;
        };
        self.by_task_id
            .insert(task.to_owned(), tool_use_id.to_owned());
        if let Some(e) = self.by_tool.get_mut(tool_use_id)
            && e.agent.task_id.as_deref() != Some(task)
        {
            e.agent.task_id = Some(task.to_owned());
            return true;
        }
        false
    }

    fn ensure_entry(&mut self, tool_use_id: &str, node_id: Option<NodeId>, now_ms: i64) -> bool {
        if self.by_tool.contains_key(tool_use_id) {
            return false;
        }
        self.order.push(tool_use_id.to_owned());
        self.by_tool.insert(
            tool_use_id.to_owned(),
            Entry {
                agent: Subagent {
                    tool_use_id: tool_use_id.to_owned(),
                    task_id: None,
                    node_id,
                    description: String::new(),
                    subagent_type: None,
                    model: None,
                    status: SubagentStatus::Running,
                    tool_call_count: 0,
                    recent_tools: Vec::new(),
                    steps: Vec::new(),
                    started_at: now_ms,
                    ended_at: None,
                },
                seen_tools: HashSet::new(),
                pending_task_tools: HashMap::new(),
                model_resolved: false,
            },
        );
        true
    }

    fn on_spawn(
        &mut self,
        tool_use_id: &str,
        node_id: Option<NodeId>,
        input: &Value,
        now_ms: i64,
    ) -> Option<Subagent> {
        if tool_use_id.is_empty() {
            return None;
        }
        let mut changed = self.ensure_entry(tool_use_id, node_id, now_ms);
        let e = self.by_tool.get_mut(tool_use_id)?;
        if e.agent.node_id.is_none() && node_id.is_some() {
            e.agent.node_id = node_id;
            changed = true;
        }
        if e.agent.description.is_empty()
            && let Some(d) = str_field(input, "description")
        {
            e.agent.description = d.to_owned();
            changed = true;
        }
        if e.agent.subagent_type.is_none()
            && let Some(st) = str_field(input, "subagent_type")
        {
            e.agent.subagent_type = Some(st.to_owned());
            changed = true;
        }
        if !e.model_resolved
            && e.agent.model.is_none()
            && let Some(m) = str_field(input, "model")
        {
            e.agent.model = Some(m.to_owned());
            changed = true;
        }
        changed.then(|| e.agent.clone())
    }

    fn on_task_started(
        &mut self,
        line: &TaskStartedLine,
        node_id: Option<NodeId>,
        now_ms: i64,
    ) -> Option<Subagent> {
        let key = line
            .tool_use_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| line.task_id.as_deref().filter(|s| !s.is_empty()))?;
        if !self.by_tool.contains_key(key) && !is_agent_task(line) {
            return None;
        }
        let mut changed = self.ensure_entry(key, node_id, now_ms);
        changed |= self.link_task_id(key, line.task_id.as_deref());
        let e = self.by_tool.get_mut(key)?;
        if e.agent.description.is_empty()
            && let Some(d) = line.description.as_deref().filter(|s| !s.trim().is_empty())
        {
            e.agent.description = d.trim().to_owned();
            changed = true;
        }
        if e.agent.subagent_type.is_none()
            && let Some(st) = line
                .subagent_type
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        {
            e.agent.subagent_type = Some(st.trim().to_owned());
            changed = true;
        }
        changed.then(|| e.agent.clone())
    }

    fn on_task_progress(&mut self, line: &TaskProgressLine) -> Option<Subagent> {
        // Never create a subagent from task_progress alone (guards against non-agent tasks).
        let key = self.resolve_key(line.tool_use_id.as_deref(), line.task_id.as_deref())?;
        let mut changed = self.link_task_id(&key, line.task_id.as_deref());
        let e = self.by_tool.get_mut(&key)?;
        // `task_progress.description` is a transient action label ("Reading a.txt"): only use
        // it if the agent has no task description yet.
        if e.agent.description.is_empty()
            && let Some(d) = line.description.as_deref().filter(|s| !s.trim().is_empty())
        {
            e.agent.description = d.trim().to_owned();
            changed = true;
        }
        if e.agent.subagent_type.is_none()
            && let Some(st) = line
                .subagent_type
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        {
            e.agent.subagent_type = Some(st.trim().to_owned());
            changed = true;
        }
        if let Some(n) = line.tool_uses
            && n > e.agent.tool_call_count
        {
            e.agent.tool_call_count = n;
            changed = true;
        }
        changed.then(|| e.agent.clone())
    }

    fn on_subagent_tool_use(
        &mut self,
        line: &SubagentToolUseLine,
        node_id: Option<NodeId>,
        project_root: Option<&Path>,
        now_ms: i64,
    ) -> Option<Subagent> {
        let key = line.parent_tool_use_id.as_str();
        if key.is_empty() {
            return None;
        }
        let mut changed = self.ensure_entry(key, node_id, now_ms);
        changed |= self.link_task_id(key, line.agent_id.as_deref());
        let e = self.by_tool.get_mut(key)?;
        if e.agent.description.is_empty()
            && let Some(d) = line
                .task_description
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        {
            e.agent.description = d.trim().to_owned();
            changed = true;
        }
        if e.agent.subagent_type.is_none()
            && let Some(st) = line
                .subagent_type
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        {
            e.agent.subagent_type = Some(st.trim().to_owned());
            changed = true;
        }
        if let Some(m) = line.model.as_deref().filter(|s| !s.is_empty()) {
            e.model_resolved = true;
            if e.agent.model.as_deref() != Some(m) {
                e.agent.model = Some(m.to_owned());
                changed = true;
            }
        }
        let is_new = if line.tool_use_id.is_empty() {
            true
        } else {
            e.seen_tools.insert(line.tool_use_id.clone())
        };
        if is_new {
            let count = if line.tool_use_id.is_empty() {
                e.agent.tool_call_count.saturating_add(1)
            } else {
                e.agent
                    .tool_call_count
                    .max(e.seen_tools.len().try_into().unwrap_or(u32::MAX))
            };
            e.agent.tool_call_count = count;
            if !line.name.is_empty() {
                let label = format_tool_label(&line.name, &line.input, project_root);
                e.agent.recent_tools.insert(0, label);
                e.agent.recent_tools.truncate(MAX_RECENT_TOOLS);
            }
            if matches!(line.name.as_str(), "TaskCreate" | "TaskUpdate")
                && !line.tool_use_id.is_empty()
            {
                e.pending_task_tools.insert(
                    line.tool_use_id.clone(),
                    ToolCall {
                        id: line.tool_use_id.clone(),
                        name: line.name.clone(),
                        input: line.input.clone(),
                        ..Default::default()
                    },
                );
            }
            changed = true;
        }
        changed.then(|| e.agent.clone())
    }

    fn on_subagent_tool_result(&mut self, line: &SubagentToolResultLine) -> Option<Subagent> {
        let e = self.by_tool.get_mut(&line.parent_tool_use_id)?;
        let mut tc = e.pending_task_tools.remove(&line.tool_use_id)?;
        tc.result = Some(line.content.clone());
        tc.is_error = line.is_error;
        if crate::features::plan::apply(&mut e.agent.steps, &tc) {
            Some(e.agent.clone())
        } else {
            None
        }
    }

    fn on_task_updated(
        &mut self,
        task_id: &str,
        status: Option<&str>,
        now_ms: i64,
    ) -> Option<Subagent> {
        let key = self.resolve_key(None, Some(task_id))?;
        let status = status.and_then(parse_status)?;
        let e = self.by_tool.get_mut(&key)?;
        finish_entry(e, status, now_ms).then(|| e.agent.clone())
    }

    fn on_task_notification(
        &mut self,
        line: &TaskNotificationLine,
        now_ms: i64,
    ) -> Option<Subagent> {
        // Only updates tracked subagents (ignores background shell notifications like bg_idle).
        let key = self.resolve_key(line.tool_use_id.as_deref(), line.task_id.as_deref())?;
        let mut changed = self.link_task_id(&key, line.task_id.as_deref());
        let e = self.by_tool.get_mut(&key)?;
        if let Some(n) = line.tool_uses
            && n > e.agent.tool_call_count
        {
            e.agent.tool_call_count = n;
            changed = true;
        }
        if let Some(st) = line.status.as_deref().and_then(parse_status) {
            changed |= finish_entry(e, st, now_ms);
        }
        changed.then(|| e.agent.clone())
    }

    fn on_spawn_tool_result(
        &mut self,
        tool_use_id: &str,
        is_error: bool,
        now_ms: i64,
    ) -> Option<Subagent> {
        let e = self.by_tool.get_mut(tool_use_id)?;
        let next = if is_error {
            SubagentStatus::Failed
        } else if e.agent.status == SubagentStatus::Running {
            SubagentStatus::Done
        } else {
            return None;
        };
        finish_entry(e, next, now_ms).then(|| e.agent.clone())
    }

    fn on_subagent_result(&mut self, line: &SubagentResultLine, now_ms: i64) -> Option<Subagent> {
        let key = self.resolve_key(Some(&line.tool_use_id), line.agent_id.as_deref())?;
        let mut changed = self.link_task_id(&key, line.agent_id.as_deref());
        let e = self.by_tool.get_mut(&key)?;
        if e.agent.subagent_type.is_none()
            && let Some(st) = line.agent_type.as_deref().filter(|s| !s.is_empty())
        {
            e.agent.subagent_type = Some(st.to_owned());
            changed = true;
        }
        if let Some(m) = line.resolved_model.as_deref().filter(|s| !s.is_empty()) {
            e.model_resolved = true;
            if e.agent.model.as_deref() != Some(m) {
                e.agent.model = Some(m.to_owned());
                changed = true;
            }
        }
        if let Some(n) = line.total_tool_use_count
            && n > e.agent.tool_call_count
        {
            e.agent.tool_call_count = n;
            changed = true;
        }
        if let Some(st) = line.status.as_deref().and_then(parse_status) {
            changed |= finish_entry(e, st, now_ms);
        }
        changed.then(|| e.agent.clone())
    }

    fn settle_turn(&mut self, node_id: NodeId, failed: bool, now_ms: i64) -> Vec<Subagent> {
        let next = if failed {
            SubagentStatus::Failed
        } else {
            SubagentStatus::Done
        };
        let mut updated = Vec::new();
        for id in &self.order {
            if let Some(e) = self.by_tool.get_mut(id)
                && e.agent.node_id == Some(node_id)
                && e.agent.status == SubagentStatus::Running
                && finish_entry(e, next, now_ms)
            {
                updated.push(e.agent.clone());
            }
        }
        updated
    }
}

fn emit_update(app: &App, project_id: ProjectId, chat_root: NodeId, agent: Subagent) {
    let node_id = agent.node_id;
    app.emit(
        project_id,
        Event::SubagentUpdated {
            chat_root,
            node_id,
            agent,
        },
    );
}

fn mutate(
    app: &App,
    project_id: ProjectId,
    chat_root: NodeId,
    f: impl FnOnce(&mut ChatSubagents) -> Option<Subagent>,
) {
    let updated = {
        let mut chats = app
            .subagents
            .chats
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        f(chats.entry(chat_root).or_default())
    };
    if let Some(agent) = updated {
        emit_update(app, project_id, chat_root, agent);
    }
}

pub(crate) fn on_spawn(
    app: &App,
    project_id: ProjectId,
    chat_root: NodeId,
    node_id: NodeId,
    tool_use_id: &str,
    input: &Value,
) {
    let now = now_ms();
    mutate(app, project_id, chat_root, |c| {
        c.on_spawn(tool_use_id, Some(node_id), input, now)
    });
}

pub(crate) fn on_task_started(
    app: &App,
    project_id: ProjectId,
    chat_root: NodeId,
    node_id: NodeId,
    line: &TaskStartedLine,
) {
    let now = now_ms();
    mutate(app, project_id, chat_root, |c| {
        c.on_task_started(line, Some(node_id), now)
    });
}

pub(crate) fn on_task_progress(
    app: &App,
    project_id: ProjectId,
    chat_root: NodeId,
    line: &TaskProgressLine,
) {
    mutate(app, project_id, chat_root, |c| c.on_task_progress(line));
}

pub(crate) fn on_subagent_tool_use(
    app: &App,
    project_id: ProjectId,
    chat_root: NodeId,
    node_id: NodeId,
    project_root: &Path,
    line: &SubagentToolUseLine,
) {
    let now = now_ms();
    mutate(app, project_id, chat_root, |c| {
        c.on_subagent_tool_use(line, Some(node_id), Some(project_root), now)
    });
}

pub(crate) fn on_subagent_tool_result(
    app: &App,
    project_id: ProjectId,
    chat_root: NodeId,
    line: &SubagentToolResultLine,
) {
    mutate(app, project_id, chat_root, |c| {
        c.on_subagent_tool_result(line)
    });
}

pub(crate) fn on_task_updated(
    app: &App,
    project_id: ProjectId,
    chat_root: NodeId,
    task_id: &str,
    status: Option<&str>,
) {
    let now = now_ms();
    mutate(app, project_id, chat_root, |c| {
        c.on_task_updated(task_id, status, now)
    });
}

pub(crate) fn on_task_notification(
    app: &App,
    project_id: ProjectId,
    chat_root: NodeId,
    line: &TaskNotificationLine,
) {
    let now = now_ms();
    mutate(app, project_id, chat_root, |c| {
        c.on_task_notification(line, now)
    });
}

pub(crate) fn on_spawn_tool_result(
    app: &App,
    project_id: ProjectId,
    chat_root: NodeId,
    tool_use_id: &str,
    is_error: bool,
) {
    let now = now_ms();
    mutate(app, project_id, chat_root, |c| {
        c.on_spawn_tool_result(tool_use_id, is_error, now)
    });
}

pub(crate) fn on_subagent_result(
    app: &App,
    project_id: ProjectId,
    chat_root: NodeId,
    line: &SubagentResultLine,
) {
    let now = now_ms();
    mutate(app, project_id, chat_root, |c| {
        c.on_subagent_result(line, now)
    });
}

/// Settle any subagents of `node_id`'s turn that are still `Running` when the turn ends.
pub(crate) fn settle_turn(
    app: &App,
    project_id: ProjectId,
    chat_root: NodeId,
    node_id: NodeId,
    failed: bool,
) {
    let now = now_ms();
    let updated = {
        let mut chats = app
            .subagents
            .chats
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        chats
            .get_mut(&chat_root)
            .map(|c| c.settle_turn(node_id, failed, now))
            .unwrap_or_default()
    };
    for agent in updated {
        emit_update(app, project_id, chat_root, agent);
    }
}

/// `subagent.list`: return all subagents tracked for `node_id`'s chat, oldest first.
pub(crate) fn list(app: &App, node_id: NodeId) -> Result<Vec<Subagent>, RpcError> {
    let root = root_of(app, node_id)?;
    let chats = app
        .subagents
        .chats
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    Ok(chats
        .get(&root)
        .map(ChatSubagents::list)
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::TaskStatus;
    use serde_json::json;

    #[test]
    fn subagent_lifecycle_tracks_model_tools_steps_and_completion() {
        let mut c = ChatSubagents::default();
        let proj = Path::new("/tmp/proj");

        // 1. Spawn from Agent tool_use.
        let a = c
            .on_spawn(
                "toolu_1",
                Some(20),
                &json!({
                    "description": "Read files and report first lines",
                    "subagent_type": "general-purpose",
                    "model": "haiku"
                }),
                1000,
            )
            .unwrap();
        assert_eq!(a.status, SubagentStatus::Running);
        assert_eq!(a.description, "Read files and report first lines");
        assert_eq!(a.model.as_deref(), Some("haiku"));
        assert_eq!(a.started_at, 1000);
        assert_eq!(a.ended_at, None);

        // 2. task_started links task_id.
        let a = c
            .on_task_started(
                &TaskStartedLine {
                    task_id: Some("a9c".into()),
                    tool_use_id: Some("toolu_1".into()),
                    description: Some("Read files and report first lines".into()),
                    subagent_type: Some("general-purpose".into()),
                    task_type: Some("local_agent".into()),
                },
                Some(20),
                1010,
            )
            .unwrap();
        assert_eq!(a.task_id.as_deref(), Some("a9c"));

        // 3. task_progress increments tool_call_count without overwriting task description.
        let a = c
            .on_task_progress(&TaskProgressLine {
                task_id: Some("a9c".into()),
                tool_use_id: Some("toolu_1".into()),
                description: Some("Reading a.txt".into()),
                subagent_type: Some("general-purpose".into()),
                tool_uses: Some(1),
                last_tool_name: Some("Glob".into()),
            })
            .unwrap();
        assert_eq!(a.description, "Read files and report first lines");
        assert_eq!(a.tool_call_count, 1);

        // 4. Four subagent tool calls: resolved model upgrades alias, recent_tools caps at 3
        // newest first, tool_call_count does not double-count with task_progress.
        for (i, (tid, name, input)) in [
            ("t1", "Glob", json!({"pattern": "*"})),
            ("t2", "Read", json!({"file_path": "/tmp/proj/a.txt"})),
            ("t3", "Read", json!({"file_path": "/tmp/proj/b.txt"})),
            (
                "t4",
                "TaskCreate",
                json!({"subject": "read files", "description": "Read a and b"}),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let a = c
                .on_subagent_tool_use(
                    &SubagentToolUseLine {
                        parent_tool_use_id: "toolu_1".into(),
                        tool_use_id: tid.into(),
                        name: name.into(),
                        input,
                        model: Some("claude-haiku-5-5".into()),
                        agent_id: Some("a9c".into()),
                        subagent_type: Some("general-purpose".into()),
                        task_description: Some("Read files and report first lines".into()),
                    },
                    Some(20),
                    Some(proj),
                    1100 + i as i64 * 100,
                )
                .unwrap();
            assert_eq!(a.model.as_deref(), Some("claude-haiku-5-5"));
            assert_eq!(a.tool_call_count, (i + 1) as u32);
        }

        // Subagent TaskCreate result populates steps on the subagent itself.
        let a = c
            .on_subagent_tool_result(&SubagentToolResultLine {
                parent_tool_use_id: "toolu_1".into(),
                tool_use_id: "t4".into(),
                content: "Task #1 created successfully: read files".into(),
                is_error: false,
            })
            .unwrap();
        assert_eq!(a.steps.len(), 1);
        assert_eq!(a.steps[0].subject, "read files");
        assert_eq!(a.steps[0].status, TaskStatus::Pending);
        assert_eq!(
            a.recent_tools,
            vec!["TaskCreate read files", "Read b.txt", "Read a.txt"]
        );

        // 5. task_updated correlates by task_id alone and finishes the agent.
        let a = c.on_task_updated("a9c", Some("completed"), 5000).unwrap();
        assert_eq!(a.status, SubagentStatus::Done);
        assert_eq!(a.ended_at, Some(5000));

        // 6. task_notification and SubagentResult reconcile final counts without reverting status.
        assert!(
            c.on_task_notification(
                &TaskNotificationLine {
                    task_id: Some("a9c".into()),
                    tool_use_id: Some("toolu_1".into()),
                    status: Some("completed".into()),
                    tool_uses: Some(6),
                },
                5010,
            )
            .is_some()
        );
        let list = c.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].tool_call_count, 6);
        assert_eq!(list[0].ended_at, Some(5000));
    }

    #[test]
    fn background_shell_task_notifications_do_not_create_subagents() {
        let mut c = ChatSubagents::default();
        // Background shell task_started with non-agent task_type is ignored.
        assert!(
            c.on_task_started(
                &TaskStartedLine {
                    task_id: Some("b5se2fl1m".into()),
                    tool_use_id: Some("toolu_bash".into()),
                    description: Some("sleep 8".into()),
                    subagent_type: None,
                    task_type: Some("local_bash".into()),
                },
                Some(10),
                1000,
            )
            .is_none()
        );
        // Orphan task_notification (like dev/fixtures/claude/bg_idle.ndjson) is ignored.
        assert!(
            c.on_task_notification(
                &TaskNotificationLine {
                    task_id: Some("b5se2fl1m".into()),
                    tool_use_id: Some("toolu_bash".into()),
                    status: Some("completed".into()),
                    tool_uses: None,
                },
                2000,
            )
            .is_none()
        );
        assert!(c.list().is_empty());
    }

    #[test]
    fn settle_turn_marks_still_running_subagents_failed_on_cancel_or_error() {
        let mut c = ChatSubagents::default();
        c.on_spawn("toolu_a", Some(10), &json!({"description": "A"}), 1000);
        c.on_spawn("toolu_b", Some(11), &json!({"description": "B"}), 1050);

        let settled = c.settle_turn(10, true, 2000);
        assert_eq!(settled.len(), 1);
        assert_eq!(settled[0].tool_use_id, "toolu_a");
        assert_eq!(settled[0].status, SubagentStatus::Failed);
        assert_eq!(settled[0].ended_at, Some(2000));

        // Turn 11's subagent is untouched.
        let list = c.list();
        assert_eq!(list[1].tool_use_id, "toolu_b");
        assert_eq!(list[1].status, SubagentStatus::Running);
    }

    #[test]
    fn format_tool_label_formats_paths_grep_and_bash_concisely() {
        let root = Path::new("/tmp/proj");
        assert_eq!(
            format_tool_label(
                "Read",
                &json!({"file_path": "/tmp/proj/src/a.rs"}),
                Some(root)
            ),
            "Read src/a.rs"
        );
        assert_eq!(
            format_tool_label(
                "Grep",
                &json!({"pattern": "pending", "path": "/tmp/proj/crates"}),
                Some(root)
            ),
            "Grep \"pending\" in crates"
        );
        assert_eq!(
            format_tool_label(
                "Bash",
                &json!({"command": "cargo test\necho done"}),
                Some(root)
            ),
            "Bash cargo test"
        );
        assert_eq!(
            format_tool_label(
                "TaskUpdate",
                &json!({"taskId": "1", "status": "completed"}),
                Some(root)
            ),
            "TaskUpdate #1 completed"
        );
    }
}
