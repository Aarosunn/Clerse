//! Child chats: the agents a reply starts (`agent.list`, `agent_updated`; ADR 0026).
//!
//! A turn owns a [`TurnAgents`]: what its CLI's lines said so far about the agents it started (the
//! `Agent` tool call, `system:task_*` lines, the agent's own tool calls, the summary in the tool's
//! result). Every change is stored (table `agents`), then announced; lists are read from the store.
//! An agent's tool calls never become items of the reply and never touch the chat's `plan.get`.

use crate::App;
use crate::data::store::now_ms;
use crate::drivers::event::{
    AgentLine, SubagentResultLine, SubagentToolResultLine, SubagentToolUseLine,
    TaskNotificationLine, TaskProgressLine, TaskStartedLine,
};
use crate::errors::internal;
use crate::execution::start::root_of;
use clerse_protocol::{Agent, AgentId, AgentStatus, Event, NodeId, ProjectId, RpcError, ToolCall};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;

const MAX_RECENT_TOOLS: usize = 3;
const MAX_TOOL_LABEL_CHARS: usize = 120;

/// The agents one turn started.
pub(crate) struct TurnAgents {
    project_id: ProjectId,
    /// The reply being written.
    node_id: NodeId,
    /// By the tool call that started it.
    by_call: HashMap<String, Entry>,
    /// The CLI's id for an agent -> its tool call.
    by_native: HashMap<String, String>,
    /// The turn is over and its agents are settled: later lines change nothing.
    settled: bool,
}

struct Entry {
    agent: Agent,
    native_id: Option<String>,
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

fn parse_status(s: &str) -> Option<AgentStatus> {
    match s.to_ascii_lowercase().as_str() {
        "completed" | "done" | "success" => Some(AgentStatus::Done),
        "failed" | "error" => Some(AgentStatus::Failed),
        "killed" | "cancelled" | "canceled" | "stopped" => Some(AgentStatus::Stopped),
        "running" | "in_progress" | "pending" => Some(AgentStatus::Running),
        _ => None,
    }
}

fn finish_entry(entry: &mut Entry, status: AgentStatus, at_ms: i64) -> bool {
    let before = (entry.agent.status, entry.agent.ended_at);
    entry.agent.status = status;
    if status != AgentStatus::Running && entry.agent.ended_at.is_none() {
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

impl TurnAgents {
    pub(crate) fn new(project_id: ProjectId, node_id: NodeId) -> Self {
        Self {
            project_id,
            node_id,
            by_call: HashMap::new(),
            by_native: HashMap::new(),
            settled: false,
        }
    }

    fn resolve_key(&self, tool_use_id: Option<&str>, task_id: Option<&str>) -> Option<String> {
        if let Some(tid) = tool_use_id
            && self.by_call.contains_key(tid)
        {
            return Some(tid.to_owned());
        }
        if let Some(task) = task_id
            && let Some(tid) = self.by_native.get(task)
            && self.by_call.contains_key(tid)
        {
            return Some(tid.clone());
        }
        None
    }

    fn link_native(&mut self, tool_use_id: &str, task_id: Option<&str>) -> bool {
        let Some(task) = task_id.filter(|s| !s.is_empty()) else {
            return false;
        };
        self.by_native
            .insert(task.to_owned(), tool_use_id.to_owned());
        if let Some(e) = self.by_call.get_mut(tool_use_id)
            && e.native_id.as_deref() != Some(task)
        {
            e.native_id = Some(task.to_owned());
            return true;
        }
        false
    }

    fn ensure_entry(&mut self, tool_use_id: &str, now_ms: i64) -> bool {
        if self.by_call.contains_key(tool_use_id) {
            return false;
        }
        self.by_call.insert(
            tool_use_id.to_owned(),
            Entry {
                agent: Agent {
                    id: 0, // the store gives it, and the chat
                    project_id: self.project_id,
                    chat_id: 0,
                    parent_node_id: self.node_id,
                    tool_call_id: tool_use_id.to_owned(),
                    child_node_id: None,
                    description: String::new(),
                    agent_type: None,
                    model: None,
                    status: AgentStatus::Running,
                    stuck: None,
                    tool_call_count: 0,
                    recent_tools: Vec::new(),
                    steps: Vec::new(),
                    started_at: now_ms,
                    ended_at: None,
                },
                native_id: None,
                seen_tools: HashSet::new(),
                pending_task_tools: HashMap::new(),
                model_resolved: false,
            },
        );
        true
    }

    pub(crate) fn on_spawn(
        &mut self,
        tool_use_id: &str,
        input: &Value,
        now_ms: i64,
    ) -> Option<Agent> {
        if tool_use_id.is_empty() {
            return None;
        }
        let mut changed = self.ensure_entry(tool_use_id, now_ms);
        let e = self.by_call.get_mut(tool_use_id)?;
        if e.agent.description.is_empty()
            && let Some(d) = str_field(input, "description")
        {
            e.agent.description = d.to_owned();
            changed = true;
        }
        if e.agent.agent_type.is_none()
            && let Some(st) = str_field(input, "subagent_type")
        {
            e.agent.agent_type = Some(st.to_owned());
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

    /// What `line` says, applied. `Some`: the agent it changed, for [`Self::publish`].
    pub(crate) fn on_line(
        &mut self,
        line: &AgentLine,
        project_root: &Path,
        now_ms: i64,
    ) -> Option<Agent> {
        match line {
            AgentLine::Started(l) => self.on_task_started(l, now_ms),
            AgentLine::Progress(l) => self.on_task_progress(l),
            AgentLine::Updated { task_id, status } => {
                self.on_task_updated(task_id, status.as_deref(), now_ms)
            }
            AgentLine::Notification(l) => self.on_task_notification(l, now_ms),
            AgentLine::ToolUse(l) => self.on_subagent_tool_use(l, Some(project_root), now_ms),
            AgentLine::ToolResult(l) => self.on_subagent_tool_result(l),
            AgentLine::Result(l) => self.on_subagent_result(l, now_ms),
        }
    }

    fn on_task_started(&mut self, line: &TaskStartedLine, now_ms: i64) -> Option<Agent> {
        let key = line
            .tool_use_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| line.task_id.as_deref().filter(|s| !s.is_empty()))?;
        if !self.by_call.contains_key(key) && !is_agent_task(line) {
            return None;
        }
        let mut changed = self.ensure_entry(key, now_ms);
        changed |= self.link_native(key, line.task_id.as_deref());
        let e = self.by_call.get_mut(key)?;
        if e.agent.description.is_empty()
            && let Some(d) = line.description.as_deref().filter(|s| !s.trim().is_empty())
        {
            e.agent.description = d.trim().to_owned();
            changed = true;
        }
        if e.agent.agent_type.is_none()
            && let Some(st) = line
                .subagent_type
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        {
            e.agent.agent_type = Some(st.trim().to_owned());
            changed = true;
        }
        changed.then(|| e.agent.clone())
    }

    fn on_task_progress(&mut self, line: &TaskProgressLine) -> Option<Agent> {
        // Never create a subagent from task_progress alone (guards against non-agent tasks).
        let key = self.resolve_key(line.tool_use_id.as_deref(), line.task_id.as_deref())?;
        let mut changed = self.link_native(&key, line.task_id.as_deref());
        let e = self.by_call.get_mut(&key)?;
        // `task_progress.description` is a transient action label ("Reading a.txt"): only use
        // it if the agent has no task description yet.
        if e.agent.description.is_empty()
            && let Some(d) = line.description.as_deref().filter(|s| !s.trim().is_empty())
        {
            e.agent.description = d.trim().to_owned();
            changed = true;
        }
        if e.agent.agent_type.is_none()
            && let Some(st) = line
                .subagent_type
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        {
            e.agent.agent_type = Some(st.trim().to_owned());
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
        project_root: Option<&Path>,
        now_ms: i64,
    ) -> Option<Agent> {
        let key = line.parent_tool_use_id.as_str();
        if key.is_empty() {
            return None;
        }
        let mut changed = self.ensure_entry(key, now_ms);
        changed |= self.link_native(key, line.agent_id.as_deref());
        let e = self.by_call.get_mut(key)?;
        if e.agent.description.is_empty()
            && let Some(d) = line
                .task_description
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        {
            e.agent.description = d.trim().to_owned();
            changed = true;
        }
        if e.agent.agent_type.is_none()
            && let Some(st) = line
                .subagent_type
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        {
            e.agent.agent_type = Some(st.trim().to_owned());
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

    fn on_subagent_tool_result(&mut self, line: &SubagentToolResultLine) -> Option<Agent> {
        let e = self.by_call.get_mut(&line.parent_tool_use_id)?;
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
    ) -> Option<Agent> {
        let key = self.resolve_key(None, Some(task_id))?;
        let status = status.and_then(parse_status)?;
        let e = self.by_call.get_mut(&key)?;
        finish_entry(e, status, now_ms).then(|| e.agent.clone())
    }

    fn on_task_notification(&mut self, line: &TaskNotificationLine, now_ms: i64) -> Option<Agent> {
        // Only updates tracked subagents (ignores background shell notifications like bg_idle).
        let key = self.resolve_key(line.tool_use_id.as_deref(), line.task_id.as_deref())?;
        let mut changed = self.link_native(&key, line.task_id.as_deref());
        let e = self.by_call.get_mut(&key)?;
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

    pub(crate) fn on_spawn_tool_result(
        &mut self,
        tool_use_id: &str,
        is_error: bool,
        now_ms: i64,
    ) -> Option<Agent> {
        let e = self.by_call.get_mut(tool_use_id)?;
        let next = if is_error {
            AgentStatus::Failed
        } else if e.agent.status == AgentStatus::Running {
            AgentStatus::Done
        } else {
            return None;
        };
        finish_entry(e, next, now_ms).then(|| e.agent.clone())
    }

    fn on_subagent_result(&mut self, line: &SubagentResultLine, now_ms: i64) -> Option<Agent> {
        let key = self.resolve_key(Some(&line.tool_use_id), line.agent_id.as_deref())?;
        let mut changed = self.link_native(&key, line.agent_id.as_deref());
        let e = self.by_call.get_mut(&key)?;
        if e.agent.agent_type.is_none()
            && let Some(st) = line.agent_type.as_deref().filter(|s| !s.is_empty())
        {
            e.agent.agent_type = Some(st.to_owned());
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

    /// The agent that made the tool call `tool_use_id`, or that the CLI calls `native_id`.
    pub(crate) fn asking(
        &self,
        tool_use_id: Option<&str>,
        native_id: Option<&str>,
    ) -> Option<AgentId> {
        let by_tool =
            tool_use_id.and_then(|t| (self.by_call.values()).find(|e| e.seen_tools.contains(t)));
        let e = by_tool.or_else(|| self.by_call.get(self.by_native.get(native_id?)?))?;
        (e.agent.id != 0).then_some(e.agent.id)
    }

    /// `true`: the tool call `tool_use_id` is an agent's, not the reply's own.
    pub(crate) fn made(&self, tool_use_id: &str) -> bool {
        (self.by_call.values()).any(|e| e.seen_tools.contains(tool_use_id))
    }

    /// Stores and announces an agent a line changed.
    pub(crate) fn publish(&mut self, app: &App, changed: Option<Agent>) {
        let Some(agent) = changed.filter(|_| !self.settled) else {
            return;
        };
        let Some(e) = self.by_call.get_mut(&agent.tool_call_id) else {
            return;
        };
        match app.store.save_agent(&agent, e.native_id.as_deref()) {
            Ok(agent) => {
                e.agent.id = agent.id;
                app.emit(self.project_id, Event::AgentUpdated { agent });
            }
            Err(err) => eprintln!(
                "clerse-daemon: could not save an agent of node {}: {err}",
                self.node_id
            ),
        }
    }

    /// The turn ended: an agent it left running is over with it.
    pub(crate) fn settle(&mut self, app: &App, status: AgentStatus) {
        self.settled = true;
        settle(app, self.node_id, status);
    }
}

/// Ends the agents of `node_id`'s turn that still run, and says so.
pub(crate) fn settle(app: &App, node_id: NodeId, status: AgentStatus) {
    match app.store.end_agents(Some(node_id), status, now_ms()) {
        Ok(ended) => {
            for agent in ended {
                app.emit(agent.project_id, Event::AgentUpdated { agent });
            }
        }
        Err(e) => eprintln!("clerse-daemon: could not end the agents of node {node_id}: {e}"),
    }
}

/// `agent.list`: every agent of `node_id`'s chat, oldest first.
pub(crate) fn list(app: &App, node_id: NodeId) -> Result<Vec<Agent>, RpcError> {
    let chat = root_of(app, node_id)?;
    app.store.agents(chat).map_err(internal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Store;
    use clerse_protocol::{NodeStatus, Role, TaskStatus};
    use serde_json::json;

    fn turn() -> TurnAgents {
        TurnAgents::new(1, 20)
    }

    #[test]
    fn an_agents_lines_give_its_model_tools_steps_and_end() {
        let mut c = turn();
        let proj = Path::new("/tmp/proj");

        // 1. Spawn from Agent tool_use.
        let a = c
            .on_spawn(
                "toolu_1",
                &json!({
                    "description": "Read files and report first lines",
                    "subagent_type": "general-purpose",
                    "model": "haiku"
                }),
                1000,
            )
            .unwrap();
        assert_eq!(a.status, AgentStatus::Running);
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
                1010,
            )
            .unwrap();
        assert_eq!(a.tool_call_id, "toolu_1");
        assert_eq!(c.by_call["toolu_1"].native_id.as_deref(), Some("a9c"));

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
        assert_eq!(a.status, AgentStatus::Done);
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
        assert_eq!(c.by_call.len(), 1);
        let a = &c.by_call["toolu_1"].agent;
        assert_eq!((a.tool_call_count, a.ended_at), (6, Some(5000)));

        // An ask names its agent by the tool call or by the CLI's id, once it is stored.
        assert_eq!(c.asking(Some("t2"), None), None, "not stored yet");
        c.by_call.get_mut("toolu_1").unwrap().agent.id = 7;
        assert_eq!(c.asking(Some("t2"), None), Some(7));
        assert_eq!(c.asking(Some("new"), Some("a9c")), Some(7));
        assert_eq!(c.asking(Some("toolu_1"), None), None, "the reply's own");
        assert!(c.made("t2") && !c.made("toolu_1"));
    }

    #[test]
    fn a_background_shell_is_no_agent() {
        let mut c = turn();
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
        assert!(c.by_call.is_empty());
    }

    /// The list is the store's: it outlives the turn and the daemon, and nothing runs for ever.
    #[test]
    fn agents_are_stored_and_end_with_their_turn_or_the_daemon() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("clerse.db");
        let app = App::for_test(Store::open(&db).unwrap());
        let p = app.store.add_project("/tmp/agents", "demo").unwrap().id;
        let node = |parent, role| {
            let status = NodeStatus::Done;
            (app.store
                .insert_node(p, parent, role, status, Default::default()))
            .unwrap()
            .id
        };
        let chat = node(None, Role::User);
        let (one, two) = (
            node(Some(chat), Role::Assistant),
            node(Some(chat), Role::Assistant),
        );
        let spawn = |reply, call: &str| {
            let mut c = TurnAgents::new(p, reply);
            let input = json!({"description": call, "model": "haiku"});
            let a = c.on_spawn(call, &input, 1000);
            c.publish(&app, a);
            c
        };
        let (mut a, mut b) = (spawn(one, "a"), spawn(two, "b"));
        let done = b.on_spawn_tool_result("b", false, 1500);
        b.publish(&app, done);

        a.settle(&app, AgentStatus::Failed);
        let late = a.on_spawn_tool_result("a", false, 1600);
        a.publish(&app, late);
        let _running = spawn(two, "c");

        let got = |list: Vec<Agent>| -> Vec<_> {
            (list.into_iter())
                .map(|a| {
                    (
                        a.tool_call_id,
                        a.parent_node_id,
                        a.status,
                        a.ended_at.is_some(),
                    )
                })
                .collect()
        };
        let mut want = vec![
            ("a".to_owned(), one, AgentStatus::Failed, true),
            ("b".to_owned(), two, AgentStatus::Done, true),
            ("c".to_owned(), two, AgentStatus::Running, false),
        ];
        let listed = list(&app, two).unwrap();
        assert_eq!(listed[0].model.as_deref(), Some("haiku"));
        assert_eq!(got(listed), want);

        // The next daemon: what still ran died with this one.
        let next = Store::open(&db).unwrap();
        next.end_agents(None, AgentStatus::Stopped, 2000).unwrap();
        (want[2].2, want[2].3) = (AgentStatus::Stopped, true);
        assert_eq!(got(next.agents(chat).unwrap()), want);
    }

    /// `/clear` on a chat makes the branch this turn runs in a chat of its own.
    #[test]
    fn agents_follow_a_branch_that_becomes_a_chat_while_its_turn_runs() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::for_test(Store::open(&dir.path().join("clerse.db")).unwrap());
        let p = app.store.add_project("/tmp/detach", "demo").unwrap().id;
        let node = |parent, role| {
            let status = NodeStatus::Done;
            (app.store
                .insert_node(p, parent, role, status, Default::default()))
            .unwrap()
            .id
        };
        let chat = node(None, Role::User);
        let head = node(Some(node(Some(chat), Role::Assistant)), Role::User);
        let reply = node(Some(head), Role::Assistant);
        let mut c = TurnAgents::new(p, reply);
        let before = c.on_spawn("before", &json!({}), 1000);
        c.publish(&app, before);

        app.store.detach_branch_to_root(head, chat).unwrap();
        let mut told = app.events.subscribe();
        let after = c.on_spawn("after", &json!({}), 1100);
        c.publish(&app, after);
        let done = c.on_spawn_tool_result("before", false, 1500);
        c.publish(&app, done);

        for call in ["after", "before"] {
            let Event::AgentUpdated { agent } = &*told.try_recv().unwrap().1 else {
                panic!("no agent event")
            };
            assert_eq!((agent.tool_call_id.as_str(), agent.chat_id), (call, head));
        }
        let listed: Vec<_> = (list(&app, reply).unwrap().into_iter())
            .map(|a| a.tool_call_id)
            .collect();
        assert_eq!(listed, ["before", "after"]);
        assert!(app.store.agents(chat).unwrap().is_empty());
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
