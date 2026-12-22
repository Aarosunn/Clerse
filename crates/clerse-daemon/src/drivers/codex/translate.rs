//! One thread's messages as neutral events, in the shape of `docs/spec/DRIVERS.md` §3. Pure: no
//! clock, no I/O; the same messages always give the same events.
//!
//! Promises to the caller, per thread:
//! - every [`Event::ToolStart`] gets exactly one [`Event::ToolEnd`], before the turn's
//!   [`Event::TurnEnd`];
//! - a call's `input` has what its kind promises (PROTOCOL.md, "ToolKind");
//! - an ask is only ever an event; nothing here answers one;
//! - an ask that does not show all it would allow says so ([`Ask::can_allow`]);
//! - a subagent is one call of kind `agent`, whose id is the subagent's thread. What it does itself
//!   comes wrapped in [`Event::Child`].

use super::connection::{AskNumber, Message, Routed};
use super::diff::{AskedPatch, asked_patches, file_patches};
use super::wire::{
    AgentActivity, AsyncQuestion, CommandAction, CommandAskKind, FileChange, InputQuestion, Item,
    PlanStep, RateLimits, ServerRequest, Shown, Status, ThreadEvent, TokenUsage, Tokens, Turn,
    TurnError, same_turn,
};
use crate::drivers::claude::truncate;
use clerse_protocol::{EndReason, FilePatch, ToolKind};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};

/// Tool output kept per call (the same limit as the Claude driver's).
const MAX_OUTPUT_BYTES: usize = 4096;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    TurnStart {
        turn_id: String,
    },
    /// Codex started a turn although nobody sent anything. In place of its `TurnStart`; the rest of
    /// it comes as usual.
    SelfTurn,
    /// A new message begins; the text before it is complete.
    TextStart,
    Text(String),
    Thinking(String),
    ToolStart(ToolStart),
    ToolOutput {
        id: String,
        text: String,
    },
    ToolEnd(ToolEnd),
    /// Commands of a stopped turn that could not be ended: they were reported as stopped, and may
    /// run on.
    StillRunning {
        ids: Vec<String>,
    },
    Ask(Ask),
    /// The ask needs no answer any more. Also follows our own answer.
    AskGone(AskNumber),
    /// Always the whole list.
    Plan(Vec<PlanStep>),
    Context {
        used: u64,
        max: Option<u64>,
    },
    /// The conversation was compacted.
    Compacted,
    /// Codex answers with another model than the one asked for.
    Model(String),
    Warning(String),
    /// The turn goes on: Codex tries the request again by itself.
    Retrying(Failure),
    /// What a subagent does. `child_id` is the id of its `agent` call; after a chat was reopened
    /// there may be no such call.
    Child {
        child_id: String,
        event: Box<Event>,
    },
    /// The conversation can be forked after this turn.
    ResumeAt(String),
    TurnEnd {
        end: TurnEnd,
        /// Of this turn alone; `None` if Codex sent no count.
        tokens: Option<Tokens>,
        duration_ms: Option<i64>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolStart {
    pub id: String,
    pub kind: ToolKind,
    pub name: String,
    pub input: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolEnd {
    pub id: String,
    pub outcome: ToolOutcome,
    pub output: String,
    pub exit_code: Option<i64>,
    /// What an edit has changed. Empty if it was not made.
    pub files: Vec<FilePatch>,
}

impl ToolEnd {
    /// The text a chat shows as the call's result, and whether that is an error.
    pub fn result(&self) -> (String, bool) {
        let code = self.exit_code.filter(|code| *code != 0);
        let (says, is_error) = match self.outcome {
            ToolOutcome::Done => (None, false),
            ToolOutcome::Failed if code.is_none() && self.output.is_empty() => {
                (Some("failed"), true)
            }
            ToolOutcome::Failed => (None, true),
            ToolOutcome::Declined => (Some("declined"), true),
            ToolOutcome::Stopped => (Some("stopped"), true),
            ToolOutcome::Background => (Some("still running in the background"), false),
        };
        let parts = [
            says.map(str::to_owned),
            code.map(|code| format!("exit code {code}")),
            Some(self.output.clone()).filter(|output| !output.is_empty()),
        ];
        let parts: Vec<_> = parts.into_iter().flatten().collect();
        (parts.join("\n"), is_error)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolOutcome {
    Done,
    Failed,
    /// The user said no.
    Declined,
    /// The turn ended first.
    Stopped,
    /// The turn is over and the command still runs.
    Background,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    /// For `Session::answer`.
    pub id: AskNumber,
    /// The tool call it is about, if any. One call can ask more than once.
    pub tool_id: Option<String>,
    /// `false`: only "deny" may be offered (or, for a question, its answers). Also when we cannot
    /// show all that would be allowed.
    pub can_allow: bool,
    pub what: AskKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AskKind {
    /// Run a command, mostly outside the sandbox.
    Command {
        /// Not a new command: input for one that is running.
        input: bool,
        command: Option<String>,
        cwd: Option<String>,
        reason: Option<String>,
        /// `protocol://host` when it is about reaching a host.
        network: Option<String>,
        /// More rights the command wants, as Codex wrote them (`null`: none).
        permissions: Value,
    },
    Edit {
        /// Empty: Codex did not say what it wants to change.
        files: Vec<AskedPatch>,
        reason: Option<String>,
        /// Allowing also opens this folder for writing until the session ends.
        grant_root: Option<String>,
    },
    /// More rights for the rest of the turn.
    Permissions {
        permissions: Value,
        cwd: Option<String>,
        reason: Option<String>,
    },
    /// An MCP server asks.
    Server {
        server: String,
        message: String,
        url: Option<String>,
        /// Details as the server or Codex wrote them, e.g. a tool's arguments (`null`: none).
        meta: Value,
    },
    Question(Vec<InputQuestion>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnEnd {
    Completed,
    Interrupted,
    Failed(Failure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub kind: FailureKind,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// A plan or spending limit is used up.
    UsageLimit,
    /// Too many requests, or the servers are busy: trying again later helps.
    Overloaded,
    ContextFull,
    SignedOut,
    ModelNotFound,
    /// The network or a stream broke.
    Connection,
    /// A safety policy stopped it.
    Policy,
    Sandbox,
    Other,
}

impl FailureKind {
    /// Codex gives no HTTP status, only these names.
    pub fn end_reason(self) -> EndReason {
        match self {
            Self::UsageLimit => EndReason::RateLimited,
            Self::Overloaded => EndReason::Overloaded,
            Self::SignedOut => EndReason::Auth,
            Self::Connection => EndReason::ApiError,
            Self::ContextFull
            | Self::ModelNotFound
            | Self::Policy
            | Self::Sandbox
            | Self::Other => EndReason::CliError,
        }
    }
}

/// Token counts as `NodeContent.usage` has them, in Claude's words. Codex counts the cached input
/// as input too, Claude does not.
pub fn usage(tokens: Tokens) -> Value {
    json!({
        "input_tokens": tokens.input.saturating_sub(tokens.cached_input),
        "cache_read_input_tokens": tokens.cached_input,
        "output_tokens": tokens.output,
    })
}

/// One usage window of an account.
#[derive(Debug, Clone, PartialEq)]
pub struct LimitWindow {
    /// The limit it belongs to; an account can have several.
    pub limit_id: String,
    pub name: Option<String>,
    pub minutes: Option<u32>,
    /// 0 to 1.
    pub used: f64,
    /// Unix ms.
    pub resets_at: Option<i64>,
}

pub(super) const DEFAULT_LIMIT: &str = "codex";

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

    /// Says whether a turn of ours comes now.
    pub(super) fn sent(&mut self, sent: bool) {
        self.sent = sent;
    }

    /// Appends the events of one message to `out`.
    pub fn push(&mut self, routed: Routed, out: &mut VecDeque<Event>) {
        let Routed { thread_id, message } = routed;
        let from = out.len();
        if !self.threads.contains_key(&thread_id) {
            self.threads.insert(thread_id.clone(), Thread::default());
        }
        let thread = self.threads.get_mut(&thread_id).expect("just inserted");
        match message {
            Message::Ask(ask, request) => thread.ask(ask, request, out),
            Message::AskGone(ask) => thread.ask_gone(ask, out),
            Message::StillRunning(ids) => out.push_back(Event::StillRunning { ids }),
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
            // Only the root: a subagent's turns are its parent's doing.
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

    /// May this ask be allowed? `None`: it is not open. Can turn to `false` after the ask was
    /// shown, see [`Thread::changed`].
    pub(super) fn can_allow(&self, ask: AskNumber) -> Option<bool> {
        let mut asks = self.threads.values().flat_map(|t| &t.asks);
        asks.find(|a| a.number == ask).map(|a| a.can_allow)
    }
}

/// An unanswered ask.
struct WaitingAsk {
    number: AskNumber,
    /// The tool call it is about.
    tool_id: Option<String>,
    can_allow: bool,
}

struct OpenTool {
    id: String,
    /// It can outlive the turn.
    command: bool,
    /// An edit's files: Codex's ask for it does not repeat them.
    changes: Vec<FileChange>,
}

#[derive(Default)]
struct Thread {
    turn: Option<String>,
    open: Vec<OpenTool>,
    /// Tools closed at a turn's end whose own end may still come; it is not reported again.
    closed: Vec<String>,
    /// Subagents (their threads) that had their call. One that its parent writes to again gets no
    /// second one.
    agents: HashSet<String>,
    /// The last whole message.
    said: String,
    /// Messages and thoughts of which a part was already sent.
    streamed: Vec<String>,
    /// The thought being streamed: its item, whether it is the summary, its paragraph.
    thought: Option<(String, bool, i64)>,
    asks: Vec<WaitingAsk>,
    /// Token count of the thread when the turn began, and now.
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
                if self.open.iter().any(|t| t.id == delta.item_id) {
                    out.push_back(Event::ToolOutput {
                        id: delta.item_id,
                        text: delta.text,
                    });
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
            ThreadEvent::RequestResolved(_) => {}
            ThreadEvent::Warning(message) => out.push_back(Event::Warning(message)),
            ThreadEvent::ModelRerouted { to } => out.push_back(Event::Model(to)),
        }
    }

    /// Kept in step with `State::note` of the connection: what it would end with this turn, and
    /// nothing else, is reported as stopped with it.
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

    /// The diff of an edit is now `changes`. The user saw the one before: what they were asked
    /// about it can no longer be allowed.
    fn changed(&mut self, item_id: &str, changes: &[FileChange]) {
        let tool = self.open.iter_mut().find(|t| t.id == item_id);
        if let Some(tool) = tool.filter(|t| t.changes != changes) {
            tool.changes = changes.to_vec();
            for ask in &mut self.asks {
                ask.can_allow &= ask.tool_id.as_deref() != Some(item_id);
            }
        }
    }

    fn turn_end(&mut self, turn: Turn, out: &mut VecDeque<Event>) {
        // The end of a turn that is not the running one says nothing about the running one.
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

    /// The turn is over: so are its tools, its asks and its texts.
    fn close(&mut self, interrupted: bool, out: &mut VecDeque<Event>) {
        for tool in std::mem::take(&mut self.open) {
            // One that still waits for the user has not begun.
            let waits = (self.asks.iter()).any(|a| a.tool_id.as_ref() == Some(&tool.id));
            let running = tool.command && !waits && !interrupted;
            self.closed.push(tool.id.clone());
            out.push_back(Event::ToolEnd(ToolEnd {
                id: tool.id,
                outcome: if running {
                    ToolOutcome::Background
                } else {
                    ToolOutcome::Stopped
                },
                output: String::new(),
                exit_code: None,
                files: Vec::new(),
            }));
        }
        let gone = self.asks.drain(..);
        out.extend(gone.map(|ask| Event::AskGone(ask.number)));
        self.streamed.clear();
        self.thought = None;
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

    /// Is this the first text of `item`?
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
                    out.push_back(Event::Text(text));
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
                    if self.thought.replace((id, true, 0)).is_some() {
                        out.push_back(Event::Thinking("\n\n".into()));
                    }
                    out.push_back(Event::Thinking(parts.join("\n\n")));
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
            Item::ContextCompaction {} => out.push_back(Event::Compacted),
            item => self.tool_completed(item, out),
        }
    }

    /// Codex sends no call for a subagent, only that it works: that is its call.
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
            command: false,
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
                output: String::new(), // the translator knows what it said
                exit_code: None,
                files: Vec::new(),
            }));
        }
    }

    fn tool_completed(&mut self, item: Item, out: &mut VecDeque<Event>) {
        let Some((start, open)) = tool_start(&item) else {
            return;
        };
        if let Some(at) = self.closed.iter().position(|id| *id == open.id) {
            self.closed.swap_remove(at);
            return;
        }
        match self.open.iter().position(|t| t.id == open.id) {
            Some(at) => drop(self.open.remove(at)),
            None => out.push_back(Event::ToolStart(start)),
        }
        out.push_back(Event::ToolEnd(tool_end(open, item)));
    }

    fn ask_gone(&mut self, ask: AskNumber, out: &mut VecDeque<Event>) {
        self.asks.retain(|a| a.number != ask);
        out.push_back(Event::AskGone(ask));
    }

    fn ask(&mut self, ask: AskNumber, request: ServerRequest, out: &mut VecDeque<Event>) {
        let mut can_allow = request.can_allow();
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
            ServerRequest::UserInput(a) => (Some(a.item_id), AskKind::Question(a.questions)),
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
        });
        out.push_back(Event::Ask(Ask {
            id: ask,
            tool_id,
            can_allow,
            what,
        }));
    }
}

/// A question in a message is a finished call: nobody waits for the answer, which is the user's next
/// message (PROTOCOL.md, "Questions").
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

/// The row of a tool item; `None` for items that are not tools.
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
            return Some((start, open_tool(item, id, &[])));
        }
        Item::WebSearch { id, query, action } => {
            let mut input = json!({ "query": query, "action": action });
            // It opened a page.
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
        Item::AgentMessage { .. }
        | Item::Reasoning { .. }
        | Item::SubAgentActivity { .. }
        | Item::ContextCompaction {}
        | Item::Unknown => return None,
    };
    let start = ToolStart {
        id: id.clone(),
        kind,
        name: name.to_owned(),
        input,
    };
    Some((start, open_tool(item, id, edits)))
}

fn open_tool(item: &Item, id: &str, changes: &[FileChange]) -> OpenTool {
    OpenTool {
        id: id.to_owned(),
        command: matches!(item, Item::CommandExecution { .. }),
        changes: changes.to_vec(),
    }
}

/// What a command is to the user. It counts as reading or searching only if every part of it does,
/// and if there is one file, or something looked for, to show. `raw` is always what Codex ran.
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

fn tool_end(open: OpenTool, item: Item) -> ToolEnd {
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
        // A finished item with a status we do not know: finished.
        Status::Completed | Status::Pending | Status::InProgress | Status::Unknown => {
            ToolOutcome::Done
        }
    };
    let made = outcome == ToolOutcome::Done;
    ToolEnd {
        id: open.id,
        outcome,
        output: truncate(output, MAX_OUTPUT_BYTES),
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
