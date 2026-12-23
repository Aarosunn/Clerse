//! One thread's messages as neutral events. Pure. Every [`Event::ToolStart`] gets exactly one
//! [`Event::ToolEnd`], before the turn's [`Event::TurnEnd`]. A subagent is one call of kind
//! `agent`, whose id is the subagent's thread; what it does itself comes wrapped in
//! [`Event::Child`].

use super::asks;
use super::connection::{AskNumber, Message, Routed};
use super::diff::{asked_patches, file_patches};
use super::wire::{
    AgentActivity, Answer, AsyncQuestion, CommandAction, CommandAskKind, FileChange, Item,
    RateLimits, ServerRequest, Shown, ThreadEvent, TokenUsage, Turn, TurnError, same_turn,
};
use crate::drivers::claude::{kept_output, truncate};
use crate::drivers::rpc::event::MAX_OUTPUT_BYTES;
use clerse_protocol::{Driver, UsageWindow};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};

pub use crate::drivers::rpc::event::{
    Ask, AskKind, Event, Failure, FailureKind, InputQuestion, Status, Tokens, ToolEnd, ToolOutcome,
    ToolStart, TurnEnd, usage,
};
pub use clerse_protocol::ToolKind;

#[derive(Debug, Clone, PartialEq)]
pub struct LimitWindow {
    /// An account can have several.
    pub limit_id: String,
    pub name: Option<String>,
    pub minutes: Option<u32>,
    /// 0 to 1.
    pub used: f64,
    /// Unix ms.
    pub resets_at: Option<i64>,
}

pub(super) const DEFAULT_LIMIT: &str = "codex";
/// Of what a command writes while its turn runs.
const MAX_KEPT: usize = 64 * 1024;

pub fn limit_windows(limits: &RateLimits) -> impl Iterator<Item = LimitWindow> + '_ {
    [&limits.primary, &limits.secondary]
        .into_iter()
        .flatten()
        .map(|w| LimitWindow {
            limit_id: (limits.limit_id.as_deref())
                .unwrap_or(DEFAULT_LIMIT)
                .to_owned(),
            name: limits.limit_name.clone(),
            minutes: w.window_duration_mins,
            used: w.used_percent / 100.0,
            resets_at: w.resets_at.map(|s| s.saturating_mul(1000)),
        })
}

/// By its length, in the words of Claude's two.
pub(super) fn usage_window(w: LimitWindow) -> UsageWindow {
    let length = |minutes: u32| match minutes {
        300 => "Current session".to_owned(),
        10_080 => "This week".to_owned(),
        m if m % 1440 == 0 => format!("{} days", m / 1440),
        m if m % 60 == 0 => format!("{} hours", m / 60),
        m => format!("{m} minutes"),
    };
    UsageWindow {
        id: match w.minutes {
            Some(m) => format!("{}-{m}", w.limit_id),
            None => w.limit_id.clone(),
        },
        label: w.minutes.map_or_else(|| "Limit".to_owned(), length),
        group: (w.limit_id != DEFAULT_LIMIT).then(|| w.name.unwrap_or(w.limit_id)),
        used: w.used,
        resets_at: w.resets_at,
    }
}

pub struct Translator {
    root: String,
    threads: HashMap<String, Thread>,
    /// The next turn of `root` is ours.
    sent: bool,
}

impl Translator {
    pub fn new(thread_id: impl Into<String>) -> Self {
        Self {
            root: thread_id.into(),
            threads: HashMap::new(),
            sent: false,
        }
    }

    pub(super) fn sent(&mut self, sent: bool) {
        self.sent = sent;
    }

    pub fn push(&mut self, routed: Routed, out: &mut VecDeque<Event>) {
        let Routed { thread_id, message } = routed;
        let from = out.len();
        if !self.threads.contains_key(&thread_id) {
            self.threads.insert(thread_id.clone(), Thread::default());
        }
        let thread = self.threads.get_mut(&thread_id).expect("just inserted");
        match message {
            Message::Ask(ask, request) => thread.ask(ask, request, out),
            Message::Answered(ask, answer) => thread.answered(ask, &answer, out),
            Message::AskGone(ask) => thread.ask_gone(ask, out),
            Message::StillRunning(ids) => thread.still_running(ids, out),
            Message::OthersEnded(n) => out.push_back(Event::OthersEnded(n)),
            Message::Event(event) => thread.event(event, out),
        }
        // A subagent's result is what it said last.
        for event in out.range_mut(from..) {
            if let Event::ToolEnd(end) = event
                && let Some(child) = self.threads.get_mut(&end.id)
            {
                end.output = std::mem::take(&mut child.said);
            }
        }
        if thread_id == self.root {
            // A subagent's turns are its parent's doing.
            for event in out.range_mut(from..) {
                if matches!(event, Event::TurnStart { .. }) && !std::mem::take(&mut self.sent) {
                    *event = Event::SelfTurn;
                }
            }
        } else {
            for event in out.range_mut(from..) {
                let inner = std::mem::replace(event, Event::TextStart);
                *event = Event::Child {
                    child_id: thread_id.clone(),
                    event: Box::new(inner),
                };
            }
        }
    }

    /// `None`: it is not open.
    pub(super) fn can_allow(&self, ask: AskNumber) -> Option<bool> {
        let mut asks = self.threads.values().flat_map(|t| &t.asks);
        asks.find(|a| a.number == ask).map(|a| a.can_allow)
    }
}

struct WaitingAsk {
    number: AskNumber,
    tool_id: Option<String>,
    can_allow: bool,
    /// Of an ask that has its own call in the reply.
    questions: Vec<InputQuestion>,
}

struct OpenTool {
    id: String,
    /// If it is a command: that can outlive the turn.
    command: Option<String>,
    /// The end of what the command wrote so far.
    output: String,
    /// Codex's ask for an edit does not repeat its files.
    changes: Vec<FileChange>,
}

impl OpenTool {
    fn wrote(&mut self, text: &str) {
        if self.command.is_none() {
            return;
        }
        self.output.push_str(text);
        // By half: not each piece moves all that is kept.
        if self.output.len() > 2 * MAX_KEPT {
            let from = self.output.ceil_char_boundary(self.output.len() - MAX_KEPT);
            self.output.drain(..from);
        }
    }
}

#[derive(Default)]
struct Thread {
    turn: Option<String>,
    open: Vec<OpenTool>,
    /// Tools closed at a turn's end whose own end may still come; it is not reported again.
    closed: Vec<OpenTool>,
    left: Vec<String>,
    /// One that its parent writes to again gets no second call.
    agents: HashSet<String>,
    said: String,
    /// Messages and thoughts of which a part was already sent.
    streamed: Vec<String>,
    /// Its item, whether it is the summary, its paragraph.
    thought: Option<(String, bool, i64)>,
    asks: Vec<WaitingAsk>,
    /// Of the thread: when the turn began, and now.
    base: Option<Tokens>,
    total: Option<Tokens>,
}

impl Thread {
    fn event(&mut self, event: ThreadEvent, out: &mut VecDeque<Event>) {
        match event {
            ThreadEvent::TurnStarted { turn_id } => self.turn_start(turn_id, out),
            ThreadEvent::TurnCompleted(turn) => self.turn_end(turn, out),
            ThreadEvent::ItemStarted(item) => self.item_started(item, out),
            ThreadEvent::ItemCompleted(item) => self.item_completed(item, out),
            ThreadEvent::TextDelta(delta) => {
                if self.first_part(&delta.item_id) {
                    out.push_back(Event::TextStart);
                }
                out.push_back(Event::Text(delta.text));
            }
            ThreadEvent::ThinkingSummary(d) => self.thinking(d.item_id, true, d.index, d.text, out),
            ThreadEvent::ThinkingRaw(d) => self.thinking(d.item_id, false, d.index, d.text, out),
            ThreadEvent::OutputDelta(delta) => {
                let (id, text) = (delta.item_id, delta.text);
                if let Some(tool) = self.open.iter_mut().find(|t| t.id == id) {
                    tool.wrote(&text);
                    out.push_back(Event::ToolOutput { id, text });
                } else if self.left.contains(&id) {
                    out.push_back(Event::LeftOutput { id, text });
                }
            }
            ThreadEvent::PatchUpdated { item_id, changes } => self.changed(&item_id, &changes),
            ThreadEvent::Plan(steps) => out.push_back(Event::Plan(steps)),
            ThreadEvent::Usage { turn_id, usage } => self.usage(&turn_id, usage, out),
            // The last one comes again inside `turn/completed`.
            ThreadEvent::Error { error, will_retry } => {
                if will_retry {
                    out.push_back(Event::Retrying(failure(error)));
                }
            }
            // The connection knows which ask it was, and sends `Message::AskGone`.
            ThreadEvent::RequestResolved(_) | ThreadEvent::Settings(_) => {}
            ThreadEvent::Warning(message) => out.push_back(Event::Warning(message)),
            ThreadEvent::ModelRerouted { to } => out.push_back(Event::Model(to)),
        }
    }

    /// Kept in step with `State::note` of the connection.
    fn turn_start(&mut self, turn_id: String, out: &mut VecDeque<Event>) {
        match &self.turn {
            Some(now) if same_turn(now, &turn_id) => {
                if !turn_id.is_empty() {
                    self.turn = Some(turn_id);
                }
                return;
            }
            // The end of the turn before was lost.
            Some(_) => self.close(false, out),
            // What came just before belongs to it.
            None => {}
        }
        self.base = self.total;
        self.turn = Some(turn_id.clone());
        out.push_back(Event::TurnStart { turn_id });
    }

    fn changed(&mut self, item_id: &str, changes: &[FileChange]) {
        if let Some(tool) = self.open.iter_mut().find(|t| t.id == item_id) {
            tool.changes = changes.to_vec();
        }
    }

    fn turn_end(&mut self, turn: Turn, out: &mut VecDeque<Event>) {
        if self.turn.as_ref().is_some_and(|now| !turn.ends(now)) {
            return;
        }
        self.turn = None;
        self.close(turn.status == Status::Interrupted, out);

        let end = match (turn.status, turn.error) {
            (Status::Interrupted, _) => TurnEnd::Interrupted,
            (Status::Completed, _) | (_, None) if turn.status != Status::Failed => {
                TurnEnd::Completed
            }
            (_, error) => TurnEnd::Failed(failure(error.unwrap_or_default())),
        };
        if !matches!(end, TurnEnd::Failed(_)) && !turn.id.is_empty() {
            out.push_back(Event::ResumeAt(turn.id));
        }
        let base = self.base.take();
        out.push_back(Event::TurnEnd {
            end,
            tokens: base.and_then(|b| Some(self.total?.since(b))),
            duration_ms: turn.duration_ms,
        });
    }

    fn close(&mut self, interrupted: bool, out: &mut VecDeque<Event>) {
        for tool in std::mem::take(&mut self.open) {
            // One that still waits for the user has not begun.
            let waits = (self.asks.iter()).any(|a| a.tool_id.as_ref() == Some(&tool.id));
            let running = tool.command.is_some() && !waits && !interrupted;
            out.push_back(Event::ToolEnd(ToolEnd {
                id: tool.id.clone(),
                outcome: if running {
                    ToolOutcome::Background
                } else {
                    ToolOutcome::Stopped
                },
                // Its own end comes too late for the reply.
                output: match running {
                    true => String::new(),
                    false => kept_output(tool.output.clone(), tool.command.is_some()),
                },
                exit_code: None,
                files: Vec::new(),
            }));
            match running {
                true => self.leave(tool, out),
                false => self.closed.push(tool),
            }
        }
        let gone = self.asks.drain(..);
        out.extend(gone.map(|ask| Event::AskGone(ask.number)));
        self.streamed.clear();
        self.thought = None;
    }

    fn leave(&mut self, tool: OpenTool, out: &mut VecDeque<Event>) {
        self.left.push(tool.id.clone());
        out.push_back(Event::LeftRunning {
            id: tool.id,
            command: tool.command.unwrap_or_default(),
            output: tool.output,
        });
    }

    fn still_running(&mut self, ids: Vec<String>, out: &mut VecDeque<Event>) {
        let left: Vec<_> = (self.closed)
            .extract_if(.., |t| t.command.is_some() && ids.contains(&t.id))
            .collect();
        out.push_back(Event::StillRunning { ids });
        for tool in left {
            self.leave(tool, out);
        }
    }

    fn usage(&mut self, turn_id: &str, usage: TokenUsage, out: &mut VecDeque<Event>) {
        // First count of a thread we did not see from its start (a fork): what it had before.
        if self.base.is_none() && self.turn.as_deref() == Some(turn_id) {
            self.base = Some(usage.total.since(usage.last));
        }
        self.total = Some(usage.total);
        out.push_back(Event::Context {
            used: usage.last.total,
            max: usage.model_context_window,
        });
    }

    fn first_part(&mut self, item: &str) -> bool {
        let first = !self.streamed.iter().any(|i| i == item);
        if first {
            self.streamed.push(item.to_owned());
        }
        first
    }

    /// Codex can send a thought twice, as a summary and in full: the first kind seen is used.
    fn thinking(
        &mut self,
        item: String,
        summary: bool,
        index: i64,
        text: String,
        out: &mut VecDeque<Event>,
    ) {
        match &mut self.thought {
            Some((now, kind, at)) if *now == item => {
                if *kind != summary {
                    return;
                }
                if *at != index {
                    *at = index;
                    out.push_back(Event::Thinking("\n\n".into()));
                }
            }
            thought => {
                let again = thought.is_some();
                *thought = Some((item.clone(), summary, index));
                self.first_part(&item);
                if again {
                    out.push_back(Event::Thinking("\n\n".into()));
                }
            }
        }
        out.push_back(Event::Thinking(text));
    }

    fn item_started(&mut self, item: Item, out: &mut VecDeque<Event>) {
        let Some((start, open)) = tool_start(&item) else {
            return;
        };
        if self.open.iter().any(|t| t.id == open.id) {
            self.changed(&open.id, &open.changes);
        } else {
            self.open.push(open);
            out.push_back(Event::ToolStart(start));
        }
    }

    fn item_completed(&mut self, item: Item, out: &mut VecDeque<Event>) {
        match item {
            Item::AgentMessage {
                id,
                text,
                questions,
            } => {
                if !questions.is_empty() {
                    out.extend(message_question(id, questions));
                    return;
                }
                if !text.is_empty() {
                    self.said = truncate(text.clone(), MAX_OUTPUT_BYTES);
                }
                let streamed = self.streamed.contains(&id);
                self.streamed.retain(|i| *i != id);
                if !streamed && !text.is_empty() {
                    out.push_back(Event::TextStart);
                    out.push_back(Event::Text(text.clone()));
                }
                if streamed || !text.is_empty() {
                    out.push_back(Event::BlockEnd);
                }
            }
            Item::Reasoning {
                id,
                summary,
                content,
            } => {
                let streamed = self.streamed.contains(&id);
                self.streamed.retain(|i| *i != id);
                let parts = if summary.is_empty() { content } else { summary };
                if !streamed && !parts.is_empty() {
                    if self.thought.is_some() {
                        out.push_back(Event::Thinking("\n\n".into()));
                    }
                    out.push_back(Event::Thinking(parts.join("\n\n")));
                }
                if streamed || !parts.is_empty() {
                    self.thought = None;
                    out.push_back(Event::BlockEnd);
                }
            }
            Item::SubAgentActivity {
                kind,
                agent_thread_id: child_id,
                agent_path,
                model,
            } => match kind {
                AgentActivity::Started | AgentActivity::Interacted => {
                    let name = agent_path.rsplit('/').next().unwrap_or("");
                    self.agent_start(child_id, name, model, out);
                }
                AgentActivity::Completed => self.agent_end(&child_id, ToolOutcome::Done, out),
                AgentActivity::Interrupted => self.agent_end(&child_id, ToolOutcome::Stopped, out),
                AgentActivity::Other => {}
            },
            item => self.tool_completed(item, out),
        }
    }

    /// Codex sends no call for a subagent, only that it works (recorded).
    fn agent_start(
        &mut self,
        id: String,
        name: &str,
        model: Option<String>,
        out: &mut VecDeque<Event>,
    ) {
        if !self.agents.insert(id.clone()) {
            return;
        }
        self.open.push(OpenTool {
            id: id.clone(),
            command: None,
            output: String::new(),
            changes: Vec::new(),
        });
        let input = json!({ "description": name, "subagent_type": null, "model": model });
        out.push_back(Event::ToolStart(ToolStart {
            id,
            kind: ToolKind::Agent,
            name: "agent".into(),
            input,
        }));
    }

    fn agent_end(&mut self, id: &str, outcome: ToolOutcome, out: &mut VecDeque<Event>) {
        if let Some(at) = self.open.iter().position(|t| t.id == id) {
            self.open.remove(at);
            out.push_back(Event::ToolEnd(ToolEnd {
                id: id.to_owned(),
                outcome,
                output: String::new(),
                exit_code: None,
                files: Vec::new(),
            }));
        }
    }

    fn tool_completed(&mut self, item: Item, out: &mut VecDeque<Event>) {
        let Some((start, open)) = tool_start(&item) else {
            return;
        };
        if let Some(at) = self.closed.iter().position(|t| t.id == open.id) {
            self.closed.swap_remove(at);
            return;
        }
        if let Some(at) = self.left.iter().position(|id| *id == open.id) {
            self.left.swap_remove(at);
            let output = match &item {
                Item::CommandExecution {
                    aggregated_output, ..
                } => aggregated_output.clone().unwrap_or_default(),
                _ => String::new(),
            };
            let end = tool_end(open, item, start.kind);
            out.push_back(Event::LeftEnded {
                id: end.id,
                outcome: end.outcome,
                exit_code: end.exit_code,
                output,
            });
            return;
        }
        let kind = start.kind;
        match self.open.iter().position(|t| t.id == open.id) {
            Some(at) => drop(self.open.remove(at)),
            None => out.push_back(Event::ToolStart(start)),
        }
        out.push_back(Event::ToolEnd(tool_end(open, item, kind)));
    }

    /// Codex sends no call for a question that it waits for, only the request (recorded: `question`).
    fn question_start(&mut self, id: &str, questions: &[InputQuestion], out: &mut VecDeque<Event>) {
        self.open.push(open_tool(id, &[]));
        out.push_back(Event::ToolStart(ToolStart {
            id: id.to_owned(),
            kind: ToolKind::Question,
            name: "question".into(),
            input: asks::questions_shown(questions, Driver::Codex).1,
        }));
    }

    fn question_end(
        &mut self,
        id: &str,
        (outcome, output): (ToolOutcome, String),
        out: &mut VecDeque<Event>,
    ) {
        if let Some(at) = self.open.iter().position(|t| t.id == id) {
            self.open.remove(at);
            out.push_back(Event::ToolEnd(ToolEnd {
                id: id.to_owned(),
                outcome,
                output,
                exit_code: None,
                files: Vec::new(),
            }));
        }
    }

    fn answered(&mut self, ask: AskNumber, answer: &Answer, out: &mut VecDeque<Event>) {
        let ask = self.asks.iter().find(|a| a.number == ask);
        if let Some(ask) = ask.filter(|a| !a.questions.is_empty())
            && let Some(id) = ask.tool_id.clone()
        {
            let result = asks::result(&ask.questions, answer);
            self.question_end(&id, result, out);
        }
    }

    fn ask_gone(&mut self, ask: AskNumber, out: &mut VecDeque<Event>) {
        out.push_back(Event::AskGone(ask));
        let Some(at) = self.asks.iter().position(|a| a.number == ask) else {
            return;
        };
        let ask = self.asks.remove(at);
        if let Some(id) = ask.tool_id.filter(|_| !ask.questions.is_empty()) {
            self.question_end(&id, (ToolOutcome::Stopped, String::new()), out);
        }
    }

    fn ask(&mut self, ask: AskNumber, request: ServerRequest, out: &mut VecDeque<Event>) {
        let mut can_allow = request.can_allow();
        let mut unknown = request.unknown();
        let mut questions = Vec::new();
        let (tool_id, what) = match request {
            ServerRequest::Command(a) => (
                Some(a.item_id),
                AskKind::Command {
                    input: a.kind == Shown::Is(CommandAskKind::WriteStdin),
                    command: a.command.get(),
                    cwd: a.cwd.get(),
                    reason: a.reason.get(),
                    network: (a.network_approval_context.get())
                        .map(|n| format!("{}://{}", n.protocol, n.host)),
                    permissions: a.additional_permissions,
                },
            ),
            ServerRequest::FileChange(a) => {
                let changes = (self.open.iter())
                    .find(|t| t.id == a.item_id)
                    .map_or(&[][..], |t| &t.changes);
                let files = asked_patches(changes);
                for change in changes {
                    let rest = change.rest.iter().filter(|(_, value)| !value.is_null());
                    let named = |(key, value): (&String, &Value)| {
                        (format!("{}: {key}", change.path), value.clone())
                    };
                    unknown.extend(rest.map(named));
                }
                can_allow &= !files.is_empty()
                    && files
                        .iter()
                        .all(|f| f.hunks.is_some() && !f.path.is_empty());
                (
                    Some(a.item_id),
                    AskKind::Edit {
                        files,
                        reason: a.reason.get(),
                        grant_root: a.grant_root.get(),
                    },
                )
            }
            ServerRequest::Permissions(a) => (
                Some(a.item_id),
                AskKind::Permissions {
                    permissions: Value::Object(a.permissions),
                    cwd: a.cwd.get(),
                    reason: a.reason.get(),
                },
            ),
            ServerRequest::UserInput(a) => {
                let has_call = self.open.iter().any(|t| t.id == a.item_id);
                if !has_call && !asks::approves_a_call(&a.questions) {
                    self.question_start(&a.item_id, &a.questions, out);
                    questions.clone_from(&a.questions);
                }
                (Some(a.item_id), AskKind::Question(a.questions))
            }
            ServerRequest::Elicitation(a) => (
                None,
                AskKind::Server {
                    message: a.text(),
                    server: a.server_name,
                    url: a.url.get(),
                    meta: a.meta,
                },
            ),
            // Has no thread, so the connection has already refused it.
            ServerRequest::Unsupported { .. } => return,
        };
        self.asks.push(WaitingAsk {
            number: ask,
            tool_id: tool_id.clone(),
            can_allow,
            questions,
        });
        out.push_back(Event::Ask(Ask {
            id: ask,
            tool_id,
            can_allow,
            what,
            details: match unknown.is_empty() {
                true => Value::Null,
                false => Value::Object(unknown),
            },
        }));
    }
}

/// Nobody waits for the answer, which is the user's next message (PROTOCOL.md, "Questions").
fn message_question(id: String, questions: Vec<AsyncQuestion>) -> [Event; 2] {
    let questions: Vec<_> = (questions.into_iter())
        .map(|q| {
            let options: Vec<_> = q.options.iter().map(|o| json!({ "label": o })).collect();
            json!({ "question": q.title, "header": "", "options": options })
        })
        .collect();
    let start = ToolStart {
        id: id.clone(),
        kind: ToolKind::Question,
        name: "question".into(),
        input: json!({ "questions": questions }),
    };
    let end = ToolEnd {
        id,
        outcome: ToolOutcome::Done,
        output: String::new(),
        exit_code: None,
        files: Vec::new(),
    };
    [Event::ToolStart(start), Event::ToolEnd(end)]
}

/// `None` for items that are not tools.
fn tool_start(item: &Item) -> Option<(ToolStart, OpenTool)> {
    let mut edits: &[FileChange] = &[];
    let (id, kind, name, input) = match item {
        Item::CommandExecution {
            id,
            command,
            cwd,
            command_actions,
            ..
        } => {
            let (kind, input) = command_input(command, cwd, command_actions);
            (id, kind, "shell", input)
        }
        Item::FileChange { id, changes, .. } => {
            edits = changes;
            let paths: Vec<_> = changes.iter().map(|c| &c.path).collect();
            let input = json!({ "file_path": paths.first(), "files": paths });
            (id, ToolKind::Edit, "edit", input)
        }
        Item::McpToolCall {
            id,
            server,
            tool,
            arguments,
            ..
        } => {
            let start = ToolStart {
                id: id.clone(),
                kind: ToolKind::Other,
                name: format!("{server}.{tool}"),
                input: arguments.clone(),
            };
            return Some((start, open_tool(id, &[])));
        }
        Item::WebSearch { id, query, action } => {
            let mut input = json!({ "query": query, "action": action });
            if let Some(url) = action["url"].as_str() {
                input["url"] = json!(url);
            }
            (id, ToolKind::Web, "web_search", input)
        }
        Item::ImageView { id, path } => (
            id,
            ToolKind::Read,
            "view_image",
            json!({ "file_path": path }),
        ),
        Item::ImageGeneration {
            id, revised_prompt, ..
        } => (
            id,
            ToolKind::Other,
            "generate_image",
            json!({ "prompt": revised_prompt }),
        ),
        // A step of the turn that takes time, so it gets a line like a call.
        Item::ContextCompaction { id } => (id, ToolKind::Other, "Compact history", json!({})),
        Item::AgentMessage { .. }
        | Item::Reasoning { .. }
        | Item::SubAgentActivity { .. }
        | Item::Unknown => return None,
    };
    let start = ToolStart {
        id: id.clone(),
        kind,
        name: name.to_owned(),
        input,
    };
    let mut open = open_tool(id, edits);
    if let Item::CommandExecution { .. } = item {
        open.command = Some(start.input["command"].as_str().unwrap_or_default().into());
    }
    Some((start, open))
}

fn open_tool(id: &str, changes: &[FileChange]) -> OpenTool {
    OpenTool {
        id: id.to_owned(),
        command: None,
        output: String::new(),
        changes: changes.to_vec(),
    }
}

/// It counts as reading or searching only if every part of it does, and there is something to show.
/// `raw` is always what Codex ran.
fn command_input(raw: &str, cwd: &str, actions: &[CommandAction]) -> (ToolKind, Value) {
    let mut input = json!({ "command": raw, "raw": raw, "cwd": cwd });
    if let [action] = actions
        && !action.command.is_empty()
    {
        input["command"] = json!(action.command);
    }
    let given = |text: &Option<String>| text.clone().filter(|t| !t.is_empty());
    if let [action] = actions
        && action.kind == "read"
        && let Some(path) = given(&action.path)
    {
        input["file_path"] = json!(path);
        return (ToolKind::Read, input);
    }
    let looks = |a: &&CommandAction| a.kind == "search" || a.kind == "listFiles";
    if let Some(action) = actions.iter().find(looks)
        && actions.iter().all(|a| looks(&a) || a.kind == "read")
    {
        let pattern = given(&action.query).or_else(|| given(&action.path));
        input["pattern"] = json!(pattern.unwrap_or_else(|| action.command.clone()));
        return (ToolKind::Search, input);
    }
    (ToolKind::Command, input)
}

fn tool_end(open: OpenTool, item: Item, kind: ToolKind) -> ToolEnd {
    let mut exit_code = None;
    let mut status = Status::Completed;
    let mut output = String::new();
    match item {
        Item::CommandExecution {
            status: s,
            aggregated_output,
            exit_code: code,
            ..
        } => {
            status = s;
            exit_code = code;
            output = aggregated_output.unwrap_or_default();
        }
        Item::FileChange { status: s, .. } => status = s,
        Item::McpToolCall {
            status: s,
            result,
            error,
            ..
        } => {
            status = s;
            output = match (error, result) {
                (Some(error), _) => error.message,
                (None, Some(result)) => mcp_text(&result.content),
                (None, None) => String::new(),
            };
        }
        Item::ImageGeneration {
            saved_path,
            failure,
            ..
        } => {
            if !failure.is_null() {
                status = Status::Failed;
            }
            output = saved_path.unwrap_or_default();
        }
        _ => {}
    }
    let outcome = match status {
        Status::Failed => ToolOutcome::Failed,
        Status::Declined => ToolOutcome::Declined,
        Status::Interrupted => ToolOutcome::Stopped,
        Status::Completed | Status::Pending | Status::InProgress => ToolOutcome::Done,
        Status::Unknown => match exit_code {
            Some(0) => ToolOutcome::Done,
            Some(_) => ToolOutcome::Failed,
            None => ToolOutcome::Unknown,
        },
    };
    let made = outcome == ToolOutcome::Done;
    ToolEnd {
        id: open.id,
        outcome,
        output: kept_output(output, kind == ToolKind::Command),
        exit_code,
        files: if made {
            file_patches(&open.changes)
        } else {
            Vec::new()
        },
    }
}

fn mcp_text(content: &[Value]) -> String {
    let parts: Vec<String> = (content.iter())
        .map(|part| match part["text"].as_str() {
            Some(text) => text.to_owned(),
            None => format!("[{}]", part["type"].as_str().unwrap_or("content")),
        })
        .collect();
    parts.join("\n")
}

fn failure(error: TurnError) -> Failure {
    let message = match error.additional_details {
        Some(details) if !details.is_empty() => format!("{}\n{details}", error.message),
        _ => error.message,
    };
    Failure {
        kind: failure_kind(&error.codex_error_info),
        message: truncate(message, MAX_OUTPUT_BYTES),
    }
}

fn failure_kind(info: &Value) -> FailureKind {
    let name = match info {
        Value::String(name) => name.as_str(),
        Value::Object(fields) => fields.keys().next().map_or("", String::as_str),
        _ => "",
    };
    match name {
        "usageLimitExceeded"
        | "sessionBudgetExceeded"
        | "apiKeySpendLimitExceeded"
        | "projectSpendLimitExceeded"
        | "organizationSpendLimitExceeded"
        | "gatewaySpendLimitExceeded" => FailureKind::UsageLimit,
        "rateLimitExceeded"
        | "serverOverloaded"
        | "flexUnavailable"
        | "policyCapacityUnavailable"
        | "internalServerError" => FailureKind::Overloaded,
        "contextWindowExceeded" => FailureKind::ContextFull,
        "unauthorized" => FailureKind::SignedOut,
        "modelNotFound" => FailureKind::ModelNotFound,
        "httpConnectionFailed"
        | "responseStreamConnectionFailed"
        | "responseStreamDisconnected"
        | "responseTooManyFailedAttempts" => FailureKind::Connection,
        "cyberPolicy"
        | "bioPolicy"
        | "misalignmentPolicyViolation"
        | "inferenceHookDenied"
        | "tooManyDenials" => FailureKind::Policy,
        "sandboxError" => FailureKind::Sandbox,
        _ => FailureKind::Other,
    }
}
