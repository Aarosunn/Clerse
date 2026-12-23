//! Child chats: the agents a reply starts (`agent.list`, `agent.nodes`, `agent_updated`; ADR 0026).
//!
//! A turn owns a [`TurnAgents`]: what its CLI's lines said so far about the agents it started (the
//! `Agent` tool call, `system:task_*` lines, the agent's own tool calls, the summary in the tool's
//! result). Every change is stored (table `agents`), then announced; lists are read from the store.
//! An agent's tool calls never become items of the reply and never touch the chat's `plan.get`: they
//! and its words are written into its own [`Chat`], made of ordinary nodes, as they arrive.

use crate::App;
use crate::control::permissions::PermUpdate;
use crate::data::store::{DbResult, cancel_pending, now_ms};
use crate::drivers::event::{
    AgentLine, Said, SubagentResultLine, SubagentToolResultLine, SubagentToolUseLine,
    TaskNotificationLine, TaskProgressLine, TaskStartedLine, ToolEnd, ToolStart,
};
use crate::errors::{bad_request, internal, not_found};
use crate::execution::reply;
use crate::execution::start::root_of;
use clerse_protocol::{
    Agent, AgentId, AgentStatus, EndReason, Event, Node, NodeContent, NodeId, NodeStatus,
    ProjectId, Role, RpcError, ToolCall, ToolKind, ToolPermission, ToolStop, preorder,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

pub(crate) const MAX_RECENT_TOOLS: usize = 3;
const MAX_LINE_CHARS: usize = 120;

/// The agents a turn started, and those in the background that earlier turns of its session did.
/// It goes with the session: while that is parked, the pool has it.
pub(crate) struct TurnAgents {
    project_id: ProjectId,
    /// The reply being written.
    node_id: NodeId,
    /// By the tool call that started it.
    by_call: HashMap<String, Entry>,
    /// The CLI's id for an agent -> its tool call.
    by_native: HashMap<String, String>,
    /// The agents that are over with their turn, by their calls: later lines about them change nothing.
    over: HashMap<String, AgentId>,
    counted: Counted,
}

/// How many of a process's agents run, as counted in [`App::agents_running`]. Taken out of it when
/// dropped: nobody waits for what no process runs.
#[derive(Default)]
pub(crate) struct Counted {
    all: Arc<AtomicU32>,
    mine: u32,
}

impl Counted {
    pub(crate) fn set(&mut self, all: &Arc<AtomicU32>, n: u32) {
        all.fetch_add(n, Ordering::SeqCst); // first, so that nobody sees too few
        let was = std::mem::replace(
            self,
            Self {
                all: all.clone(),
                mine: n,
            },
        );
        drop(was);
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.all.fetch_sub(self.mine, Ordering::SeqCst);
    }
}

struct Entry {
    agent: Agent,
    native_id: Option<String>,
    seen_tools: HashSet<String>,
    pending_task_tools: HashMap<String, ToolCall>,
    model_resolved: bool,
    /// It works on after its call was answered and after its turn.
    background: bool,
    /// What it was told to do, word for word.
    prompt: Option<String>,
    /// What its failed call says.
    error: Option<String>,
    /// The reply the store has it under.
    filed_under: NodeId,
    /// Its own chat, from when the agent is stored.
    chat: Option<Chat>,
}

impl Entry {
    /// What a line of the CLI says it does and is, where that is not known yet. True: something was new.
    fn fill_in(&mut self, description: Option<&str>, agent_type: Option<&str>) -> bool {
        let said = |s: Option<&str>| Some(s?.trim().to_owned()).filter(|s| !s.is_empty());
        let mut new = false;
        if self.agent.description.is_empty()
            && let Some(d) = said(description)
        {
            self.agent.description = d;
            new = true;
        }
        if self.agent.agent_type.is_none()
            && let Some(t) = said(agent_type)
        {
            self.agent.agent_type = Some(t);
            new = true;
        }
        new
    }

    /// It does something: if it was over, it is not.
    fn revive(&mut self) -> bool {
        let over = self.agent.status != AgentStatus::Running;
        if over {
            self.agent.status = AgentStatus::Running;
            self.agent.ended_at = None;
            self.error = None;
        }
        over
    }
}

/// An agent's own chat: its task, and all it does in one reply.
struct Chat {
    task: Node,
    reply: Node,
}

impl Chat {
    /// Stores the chat of `agent`, which has its id.
    fn open(app: &App, agent: &Agent, task: &str) -> DbResult<Self> {
        // The account of the reply that started it: that is who pays.
        let parent = app.store.get_node(agent.parent_node_id)?;
        let node = |parent_id, role, status, content| {
            let content = NodeContent {
                agent_id: Some(agent.id),
                ..content
            };
            let account = parent.as_ref().map(|p| p.account_id);
            (app.store).insert_node_as(account, agent.project_id, parent_id, role, status, content)
        };
        let text = NodeContent {
            text: task.to_owned(),
            ..Default::default()
        };
        let task = node(None, Role::User, NodeStatus::Done, text)?;
        let model = NodeContent {
            model: agent.model.clone(),
            ..Default::default()
        };
        let reply = node(Some(task.id), Role::Assistant, NodeStatus::Streaming, model)?;
        for node in [&task, &reply] {
            app.emit(agent.project_id, Event::NodeCreated { node: node.clone() });
        }
        Ok(Self { task, reply })
    }

    /// Brings the chat in line with what is known of its agent now.
    fn follow(&mut self, app: &App, agent: &Agent, task: &str, error: Option<&str>) {
        if self.task.content.text != task {
            self.task.content.text = task.to_owned();
            store(app, &self.task);
        }
        let reply = &mut self.reply;
        let mut changed = reply.content.model != agent.model;
        if changed {
            reply.content.model.clone_from(&agent.model);
        }
        let over = reply.status != NodeStatus::Streaming;
        if agent.status == AgentStatus::Running {
            if over {
                reply.status = NodeStatus::Streaming;
                let c = &mut reply.content;
                (c.end, c.error, c.finished_at) = (None, None, None);
                changed = true;
            }
        } else if !over
            // The end of a task is told before what its call says of it.
            || (agent.status == AgentStatus::Failed
                && error.is_some()
                && reply.content.error.as_deref() != error)
        {
            finish(reply, agent.status, error);
            changed = true;
        }
        if changed {
            store(app, reply);
        }
    }
}

fn store(app: &App, node: &Node) {
    reply::save(app, node);
    app.emit(node.project_id, Event::NodeUpdated { node: node.clone() });
}

/// Ends an agent's reply like its agent. `error`: why it failed.
fn finish(reply: &mut Node, status: AgentStatus, error: Option<&str>) {
    reply::thought_over(reply);
    let c = &mut reply.content;
    cancel_pending(c);
    c.finished_at = Some(now_ms().max(reply.created_at));
    let (end, error) = match status {
        AgentStatus::Failed => (
            EndReason::CliError,
            Some(error.unwrap_or("the agent failed").to_owned()),
        ),
        AgentStatus::Stopped => (EndReason::Cancelled, Some("cancelled".to_owned())),
        AgentStatus::Done | AgentStatus::Running | AgentStatus::Unknown => {
            (EndReason::Completed, None)
        }
    };
    reply.status = match error {
        Some(_) => NodeStatus::Error,
        None => NodeStatus::Done,
    };
    (c.end, c.error) = (Some(end), error);
}

impl Entry {
    /// Stores `agent`, the entry's as it is now, and its chat.
    fn write(&mut self, app: &App, mut agent: Agent) -> DbResult<Agent> {
        let said = self.chat.as_ref().map(|chat| &chat.reply.content);
        agent.answer = in_short(agent.status, said, self.error.as_deref());
        if agent.id == 0 {
            self.filed_under = agent.parent_node_id;
        } else if self.filed_under != agent.parent_node_id {
            match app.store.refile_agent(agent.id, agent.parent_node_id) {
                Ok(()) => self.filed_under = agent.parent_node_id,
                Err(e) => eprintln!("clerse-daemon: could not file agent {}: {e}", agent.id),
            }
        }
        let native = self.native_id.as_deref();
        let mut agent = app.store.save_agent(&agent, native)?;
        self.agent.id = agent.id;
        let task = self.prompt.as_deref().unwrap_or(&agent.description);
        if self.chat.is_none() {
            match Chat::open(app, &agent, task) {
                Ok(chat) => {
                    agent.child_node_id = Some(chat.task.id);
                    self.agent.child_node_id = agent.child_node_id;
                    self.chat = Some(chat);
                    agent = app.store.save_agent(&agent, native)?;
                }
                Err(e) => eprintln!("clerse-daemon: agent {} has no chat yet: {e}", agent.id),
            }
        }
        let task = self.prompt.as_deref().unwrap_or(&agent.description);
        if let Some(chat) = &mut self.chat {
            chat.follow(app, &agent, task, self.error.as_deref());
        }
        Ok(agent)
    }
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

/// How a call ended, for the agent it may have started.
pub(crate) enum CallOver {
    Done,
    /// With this error.
    Failed(String),
    Stopped,
}

impl CallOver {
    pub(crate) fn of(is_error: bool, stopped: Option<ToolStop>, output: &str) -> Self {
        match stopped {
            Some(_) => Self::Stopped,
            None if is_error => Self::Failed(output.to_owned()),
            None => Self::Done,
        }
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
    short_line(&raw)
}

/// `s` on one line, cut to [`MAX_LINE_CHARS`].
fn short_line(s: &str) -> String {
    let single_line: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single_line.chars();
    let prefix: String = chars.by_ref().take(MAX_LINE_CHARS).collect();
    if chars.next().is_some() {
        let trimmed: String = prefix
            .chars()
            .take(MAX_LINE_CHARS.saturating_sub(1))
            .collect();
        format!("{}…", trimmed.trim_end())
    } else {
        prefix
    }
}

/// What the record of an agent says of its end: why it failed, when that is known, else the last it
/// said. One line; `None` while it runs.
pub(crate) fn in_short(
    status: AgentStatus,
    said: Option<&NodeContent>,
    error: Option<&str>,
) -> Option<String> {
    let line = |e: &str| {
        let first = e.lines().find(|l| !l.trim().is_empty())?;
        Some(short_line(first))
    };
    match status {
        AgentStatus::Running => None,
        AgentStatus::Failed => error.and_then(line).or_else(|| last_words(said?)),
        _ => last_words(said?),
    }
}

/// The first line of the last an agent said.
fn last_words(reply: &NodeContent) -> Option<String> {
    let line = last_said(reply)?.lines().next()?;
    Some(short_line(line))
}

/// The last an agent said: its words after its last tool call, or those before that call when none
/// came after it.
pub(crate) fn last_said(reply: &NodeContent) -> Option<&str> {
    let mut rest = reply.text.as_str();
    let cuts = (reply.tools.iter().rev()).filter_map(|t| t.text_offset);
    for at in cuts.map(|at| at as usize).chain([0]) {
        let Some((before, said)) = rest.split_at_checked(at) else {
            continue;
        };
        if !said.trim().is_empty() {
            return Some(said.trim());
        }
        rest = before;
    }
    None
}

impl TurnAgents {
    pub(crate) fn new(project_id: ProjectId, node_id: NodeId) -> Self {
        Self {
            project_id,
            node_id,
            by_call: HashMap::new(),
            by_native: HashMap::new(),
            over: HashMap::new(),
            counted: Counted::default(),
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
        if self.by_call.contains_key(tool_use_id) || self.over.contains_key(tool_use_id) {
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
                    parent_agent_id: None, // the store's too
                    tool_call_id: tool_use_id.to_owned(),
                    child_node_id: None,
                    description: String::new(),
                    agent_type: None,
                    model: None,
                    account_id: None,
                    effort: None,
                    status: AgentStatus::Running,
                    stuck: None,
                    asks_folder: false,
                    tool_call_count: 0,
                    recent_tools: Vec::new(),
                    steps: Vec::new(),
                    answer: None, // `Entry::write` reads it from its chat
                    started_at: now_ms,
                    ended_at: None,
                },
                native_id: None,
                seen_tools: HashSet::new(),
                pending_task_tools: HashMap::new(),
                model_resolved: false,
                background: false,
                prompt: None,
                error: None,
                filed_under: self.node_id,
                chat: None,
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
        if e.prompt.is_none()
            && let Some(p) = input["prompt"].as_str().filter(|p| !p.is_empty())
        {
            e.prompt = Some(p.to_owned());
            changed = true;
        }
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

    /// The agent of the call `by` made the call `tool_use_id`, which starts another one.
    fn on_nested_spawn(
        &mut self,
        by: &str,
        tool_use_id: &str,
        input: &Value,
        now_ms: i64,
    ) -> Option<Agent> {
        let under = self.by_call.get(by)?.chat.as_ref()?.reply.id;
        let changed = self.on_spawn(tool_use_id, input, now_ms);
        let e = self.by_call.get_mut(tool_use_id)?;
        if e.agent.parent_node_id == under {
            return changed;
        }
        e.agent.parent_node_id = under;
        Some(e.agent.clone())
    }

    /// Takes in what a CLI says about an agent, or what the agent does itself. `asked`: the request
    /// that came before the call `line` is about.
    pub(crate) fn on_event(
        &mut self,
        app: &App,
        line: AgentLine,
        project_root: &Path,
        asked: Option<ToolPermission>,
    ) {
        let now = now_ms();
        let changed = self.on_line(&line, project_root, now);
        self.publish(app, changed);
        match line {
            AgentLine::ToolUse(l) => self.tool_start(app, *l, asked, now),
            AgentLine::ToolResult(l) => {
                let over = CallOver::of(l.is_error, l.stopped, &l.content);
                let call = l.tool_use_id.clone();
                if let Some(chat) = self.chat(&l.parent_tool_use_id)
                    && (chat.reply.content.tools.iter()).any(|t| t.id == l.tool_use_id)
                {
                    let end = ToolEnd {
                        id: l.tool_use_id,
                        output: l.content,
                        is_error: l.is_error,
                        stopped: l.stopped,
                        files: l.files,
                    };
                    reply::end_tool(app, &mut chat.reply, end);
                }
                self.on_result(app, &call, over);
            }
            AgentLine::Said { call, said } => {
                let Some(Chat { reply, .. }) = self.chat(&call) else {
                    return;
                };
                match said {
                    Said::Prompt(_) => {} // `publish` has written it
                    Said::TextStart => reply::start_text(app, reply),
                    Said::Text(t) => reply::push_text(app, reply, t),
                    Said::Thinking(t) => reply::push_thinking(app, reply, t),
                    Said::BlockEnd => reply::end_block(app, reply),
                    Said::ToolOutput { id, text } => app.emit(
                        reply.project_id,
                        Event::ToolOutput {
                            node_id: reply.id,
                            id,
                            text,
                        },
                    ),
                }
            }
            AgentLine::Started(_)
            | AgentLine::Progress(_)
            | AgentLine::Updated { .. }
            | AgentLine::Notification(_)
            | AgentLine::Result(_) => {}
        }
    }

    fn chat(&mut self, call: &str) -> Option<&mut Chat> {
        self.by_call.get_mut(call)?.chat.as_mut()
    }

    fn tool_start(
        &mut self,
        app: &App,
        l: SubagentToolUseLine,
        asked: Option<ToolPermission>,
        now_ms: i64,
    ) {
        let Some(chat) = self.chat(&l.parent_tool_use_id) else {
            return;
        };
        if l.tool_use_id.is_empty()
            || chat
                .reply
                .content
                .tools
                .iter()
                .any(|t| t.id == l.tool_use_id)
        {
            return;
        }
        let nested = (l.kind == ToolKind::Agent).then(|| (l.tool_use_id.clone(), l.input.clone()));
        let tool = ToolStart {
            id: l.tool_use_id,
            name: l.name,
            kind: l.kind,
            input: l.input,
        };
        reply::start_tool(app, &mut chat.reply, tool, asked);
        if let Some((call, input)) = nested {
            let agent = self.on_nested_spawn(&l.parent_tool_use_id, &call, &input, now_ms);
            self.publish(app, agent);
        }
    }

    /// The call `tool_use_id` ended. If it started an agent, that one is over.
    pub(crate) fn on_result(&mut self, app: &App, tool_use_id: &str, over: CallOver) {
        let mut changed = self.on_spawn_tool_result(tool_use_id, &over, now_ms());
        if let (CallOver::Failed(why), Some(e)) = (over, self.by_call.get_mut(tool_use_id)) {
            e.error = Some(why).filter(|w| !w.is_empty());
            changed = Some(e.agent.clone());
        }
        self.publish(app, changed);
    }

    /// What `line` says, applied. `Some`: the agent it changed, for [`Self::publish`].
    fn on_line(&mut self, line: &AgentLine, project_root: &Path, now_ms: i64) -> Option<Agent> {
        match line {
            AgentLine::Started(l) => self.on_task_started(l, now_ms),
            AgentLine::Progress(l) => self.on_task_progress(l),
            AgentLine::Updated { task_id, status } => {
                self.on_task_updated(task_id, status.as_deref(), now_ms)
            }
            AgentLine::Notification(l) => self.on_task_notification(l, now_ms),
            AgentLine::ToolUse(l) => self.on_subagent_tool_use(l, Some(project_root), now_ms),
            AgentLine::ToolResult(l) => self.on_subagent_tool_result(l),
            AgentLine::Said { call, said } => self.on_said(call, said, now_ms),
            AgentLine::Result(l) => self.on_subagent_result(l, now_ms),
        }
    }

    fn on_said(&mut self, call: &str, said: &Said, now_ms: i64) -> Option<Agent> {
        let own = match said {
            Said::Prompt(_) => false,
            Said::TextStart | Said::Text(_) | Said::Thinking(_) => true,
            Said::BlockEnd | Said::ToolOutput { .. } => return None,
        };
        if call.is_empty() {
            return None;
        }
        let mut changed = self.ensure_entry(call, now_ms);
        let e = self.by_call.get_mut(call)?;
        if own {
            changed |= e.revive();
        }
        if let (Said::Prompt(p), None) = (said, &e.prompt) {
            e.prompt = Some(p.clone());
            changed = true;
        }
        changed.then(|| e.agent.clone())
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
        e.background |= line.background;
        changed |= e.fill_in(line.description.as_deref(), line.subagent_type.as_deref());
        changed.then(|| e.agent.clone())
    }

    fn on_task_progress(&mut self, line: &TaskProgressLine) -> Option<Agent> {
        // Never create a subagent from task_progress alone (guards against non-agent tasks).
        let key = self.resolve_key(line.tool_use_id.as_deref(), line.task_id.as_deref())?;
        let mut changed = self.link_native(&key, line.task_id.as_deref());
        let e = self.by_call.get_mut(&key)?;
        // `task_progress.description` is a transient action label ("Reading a.txt"): only use
        // it if the agent has no task description yet.
        changed |= e.fill_in(line.description.as_deref(), line.subagent_type.as_deref());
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
        changed |= e.fill_in(
            line.task_description.as_deref(),
            line.subagent_type.as_deref(),
        );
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
            e.revive();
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

    fn on_spawn_tool_result(
        &mut self,
        tool_use_id: &str,
        over: &CallOver,
        now_ms: i64,
    ) -> Option<Agent> {
        let e = self.by_call.get_mut(tool_use_id)?;
        // Not known: an agent that is moved to the background later. Should the result of its call come
        // before the line that says so, it is `Done` here too early and stays so. No recording has a
        // moved agent; make one before changing this.
        let next = match over {
            CallOver::Failed(_) => AgentStatus::Failed,
            CallOver::Stopped => AgentStatus::Stopped,
            CallOver::Done if e.agent.status == AgentStatus::Running && !e.background => {
                AgentStatus::Done
            }
            CallOver::Done => return None,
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
    ) -> Option<(AgentId, bool)> {
        let by_tool =
            tool_use_id.and_then(|t| (self.by_call.values()).find(|e| e.seen_tools.contains(t)));
        let e = by_tool.or_else(|| self.by_call.get(self.by_native.get(native_id?)?))?;
        (e.agent.id != 0).then(|| (e.agent.id, self.works_on(e)))
    }

    /// The agent that the CLI calls `native_id`, also one that is over with its turn.
    pub(crate) fn named(&self, native_id: &str) -> Option<AgentId> {
        let call = self.by_native.get(native_id)?;
        let id =
            (self.by_call.get(call).map(|e| e.agent.id)).or_else(|| self.over.get(call).copied());
        id.filter(|id| *id != 0)
    }

    /// `true`: the tool call `tool_use_id` is an agent's, not the reply's own.
    pub(crate) fn made(&self, tool_use_id: &str) -> bool {
        (self.by_call.values()).any(|e| e.seen_tools.contains(tool_use_id))
    }

    /// The calls of all of them, as their own chats have them.
    pub(crate) fn tools(&self) -> impl Iterator<Item = &ToolCall> {
        let chats = self.by_call.values().filter_map(|e| e.chat.as_ref());
        chats.flat_map(|chat| &chat.reply.content.tools)
    }

    /// The user is asked about the call `tool_use_id`. False: no agent made it.
    pub(crate) fn ask_tool(&mut self, app: &App, tool_use_id: &str) -> bool {
        let made = (self.by_call.values_mut()).find(|e| e.seen_tools.contains(tool_use_id));
        if let Some(chat) = made.and_then(|e| e.chat.as_mut()) {
            reply::ask_tool(app, &mut chat.reply, tool_use_id);
            return true;
        }
        self.made(tool_use_id)
    }

    /// The bridge answered a request for a call. False: no agent made it.
    pub(crate) fn answer_tool(&mut self, app: &App, u: &PermUpdate) -> bool {
        (self.by_call.values_mut())
            .filter(|e| e.seen_tools.contains(&u.tool_use_id))
            .filter_map(|e| e.chat.as_mut())
            .any(|chat| reply::answer_tool(app, &mut chat.reply, u))
    }

    /// Stores and announces an agent a line changed, and brings its own chat in line.
    pub(crate) fn publish(&mut self, app: &App, changed: Option<Agent>) {
        let Some(agent) = changed else {
            return;
        };
        let running = (self.by_call.values())
            .filter(|e| e.agent.status == AgentStatus::Running)
            .count();
        self.counted.set(&app.agents_running, running as u32);
        let Some(e) = self.by_call.get_mut(&agent.tool_call_id) else {
            return;
        };
        match e.write(app, agent) {
            Ok(agent) => app.emit(self.project_id, Event::AgentUpdated { agent }),
            Err(err) => eprintln!(
                "clerse-daemon: could not save an agent of node {}: {err}",
                self.node_id
            ),
        }
    }

    /// The session goes on with the reply `node_id`.
    pub(crate) fn go_on(&mut self, node_id: NodeId) {
        self.node_id = node_id;
    }

    /// The turn ended, and its session goes on: an agent it left running is over with it, but for
    /// those in the background and what they started.
    pub(crate) fn turn_over(&mut self, app: &App, status: AgentStatus) {
        let stay = (self.by_call.iter())
            .filter(|(_, e)| self.works_on(e))
            .map(|(call, _)| call.clone())
            .collect();
        self.end(app, status, &stay);
    }

    /// The session is over, and with it every agent.
    pub(crate) fn settle(&mut self, app: &App, status: AgentStatus) {
        self.end(app, status, &HashSet::new());
    }

    /// An agent works, in the background or not.
    pub(crate) fn any_runs(&self) -> bool {
        (self.by_call.values()).any(|e| e.agent.status == AgentStatus::Running)
    }

    /// An agent works on after the turn's end.
    pub(crate) fn any_works(&self) -> bool {
        self.by_call.values().any(|e| self.works_on(e))
    }

    fn works_on(&self, e: &Entry) -> bool {
        let started_it = |o: &&Entry| {
            (o.chat.as_ref()).is_some_and(|chat| chat.reply.id == e.agent.parent_node_id)
        };
        e.agent.status == AgentStatus::Running
            && (e.background
                || (self.by_call.values().find(started_it)).is_some_and(|o| self.works_on(o)))
    }

    fn end(&mut self, app: &App, status: AgentStatus, stay: &HashSet<String>) {
        let calls = self.by_call.keys().filter(|call| !stay.contains(*call));
        for call in calls.cloned().collect::<Vec<_>>() {
            let ended = (self.by_call.get_mut(&call))
                .filter(|e| e.agent.status == AgentStatus::Running)
                .map(|e| {
                    finish_entry(e, status, now_ms());
                    e.agent.clone()
                });
            self.publish(app, ended);
            if let Some(e) = self.by_call.remove(&call) {
                self.over.insert(call, e.agent.id);
            }
        }
    }
}

/// Ends the agents of `node_id`'s turn that still run, and says so: its task died, and what it knew
/// of them.
pub(crate) fn settle(app: &App, node_id: NodeId, status: AgentStatus) {
    match app.store.end_agents(Some(node_id), status, now_ms()) {
        Ok(ended) => {
            for agent in ended {
                match app.store.agent_nodes(agent.id) {
                    Ok(nodes) => {
                        let running = |n: &Node| n.status == NodeStatus::Streaming;
                        for mut reply in nodes.into_iter().filter(running) {
                            finish(&mut reply, status, None);
                            store(app, &reply);
                        }
                    }
                    Err(e) => {
                        eprintln!("clerse-daemon: could not read agent {}: {e}", agent.id);
                    }
                }
                app.emit(agent.project_id, Event::AgentUpdated { agent });
            }
        }
        Err(e) => eprintln!("clerse-daemon: could not end the agents of node {node_id}: {e}"),
    }
}

/// Err for a node of an agent's own chat: it has its one task from the chat that started it, and
/// takes no order from a client, least of all a wider mode (ADR 0031). It can be stopped, and read.
pub(crate) fn refuse_agents_chat(node: &Node) -> Result<(), RpcError> {
    match node.content.agent_id {
        Some(_) => Err(bad_request(
            "this chat belongs to an agent: it cannot be changed",
        )),
        None => Ok(()),
    }
}

/// `agent.list`: every agent of `node_id`'s chat, oldest first.
pub(crate) fn list(app: &App, node_id: NodeId) -> Result<Vec<Agent>, RpcError> {
    let root = root_of(app, node_id)?;
    let chat = app.store.agents_chat(root).map_err(internal)?;
    app.store.agents(chat).map_err(internal)
}

/// `agent.nodes`: the own chat of agent `id`, in tree preorder.
pub(crate) fn nodes(app: &App, id: AgentId) -> Result<Vec<Node>, RpcError> {
    (app.store.agent_parent(id).map_err(internal)?)
        .ok_or_else(|| not_found(format!("no agent {id}")))?;
    let nodes = app.store.agent_nodes(id).map_err(internal)?;
    let order = preorder(&nodes);
    let mut nodes: Vec<_> = nodes.into_iter().map(Some).collect();
    Ok(order.iter().filter_map(|&(i, _)| nodes[i].take()).collect())
}

#[cfg(test)]
mod tests;
