//! The part of the app-server protocol we use. A field with an unexpected shape becomes its
//! default, so that a new Codex can never make us lose the end of a turn. What the user must see
//! before allowing is [`Shown`]: an ask that could not be read can only be denied. A field of an
//! ask that we do not know is shown to them ([`ServerRequest::unknown`]).

use super::command::path_text;
use crate::drivers::json::second_message;
use crate::drivers::rpc::message::{self, Line, lenient, text_at};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::path::PathBuf;

pub use crate::drivers::rpc::event::{Answer, ChangeKind, InputQuestion, PlanStep, Status, Tokens};
pub use crate::drivers::rpc::message::{RequestId, RpcError, Shown};

#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Reply {
        id: RequestId,
        result: Result<Value, RpcError>,
    },
    Request {
        id: RequestId,
        request: ServerRequest,
    },
    Event {
        thread_id: String,
        event: ThreadEvent,
    },
    /// Of the account, not of a thread.
    RateLimits(RateLimits),
    /// Codex waits for an answer to something we could not read.
    Unreadable(RequestId),
    /// An answer to one of our requests that we could not read.
    UnreadReply(RequestId),
    Ignored,
}

pub fn parse_line(line: &[u8]) -> Incoming {
    match message::read(line) {
        Line::Request { id, method, params } => Incoming::Request {
            id,
            request: ServerRequest::parse(method, params),
        },
        Line::Reply { id, result } => Incoming::Reply { id, result },
        Line::Notification { method, params } => {
            notification(&method, params).unwrap_or(Incoming::Ignored)
        }
        Line::UnreadRequest(id) => Incoming::Unreadable(id),
        Line::UnreadReply(id) => Incoming::UnreadReply(id),
        Line::Broken => match unread_end(line) {
            // Half a line without its end stands before a whole one.
            Incoming::Ignored => (std::str::from_utf8(line).ok())
                .and_then(|line| Some(&line[second_message(line)?..]))
                .map_or(Incoming::Ignored, |whole| parse_line(whole.as_bytes())),
            end => end,
        },
    }
}

/// Only the `start` and the `end` of the line were kept.
pub(super) fn parse_unread(start: &[u8], end: &[u8]) -> Incoming {
    match message::unread(start, end) {
        Line::UnreadRequest(id) => Incoming::Unreadable(id),
        Line::UnreadReply(id) => Incoming::UnreadReply(id),
        _ => unread_end(start),
    }
}

/// Without the end of its turn a chat would go on "working". One that cannot be read comes as an
/// empty [`Turn`], which ends whatever turn runs.
fn unread_end(line: &[u8]) -> Incoming {
    if text_at(line, &["method"]).as_deref() == Some("turn/completed")
        && let Some(thread_id) = text_at(line, &["params", "threadId"])
    {
        let event = ThreadEvent::TurnCompleted(Turn::default());
        return Incoming::Event { thread_id, event };
    }
    Incoming::Ignored
}

#[derive(Debug, Clone, PartialEq)]
pub enum ThreadEvent {
    TurnStarted {
        turn_id: String,
    },
    TurnCompleted(Turn),
    ItemStarted(Item),
    ItemCompleted(Item),
    TextDelta(Delta),
    /// `index` counts its paragraphs.
    ThinkingSummary(Delta),
    ThinkingRaw(Delta),
    OutputDelta(Delta),
    PatchUpdated {
        item_id: String,
        changes: Vec<FileChange>,
    },
    Plan(Vec<PlanStep>),
    Usage {
        turn_id: String,
        usage: TokenUsage,
    },
    Error {
        error: TurnError,
        will_retry: bool,
    },
    /// We answered, or the turn moved on.
    RequestResolved(RequestId),
    Warning(String),
    ModelRerouted {
        to: String,
    },
    /// As Codex wrote them. `null`: it did not say which.
    Settings(Value),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Delta {
    pub item_id: String,
    #[serde(rename = "delta")]
    pub text: String,
    #[serde(
        default,
        alias = "summaryIndex",
        alias = "contentIndex",
        deserialize_with = "lenient"
    )]
    pub index: i64,
}

/// Each notification names its own few.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Params {
    thread_id: String,
    #[serde(default, deserialize_with = "lenient")]
    turn_id: String,
    #[serde(default, deserialize_with = "lenient")]
    turn: Turn,
    #[serde(default, deserialize_with = "lenient")]
    item: Item,
    #[serde(default, deserialize_with = "lenient")]
    item_id: String,
    #[serde(default, deserialize_with = "lenient")]
    changes: Vec<FileChange>,
    #[serde(default, deserialize_with = "lenient")]
    plan: Vec<PlanStep>,
    #[serde(default, deserialize_with = "lenient")]
    token_usage: Option<TokenUsage>,
    #[serde(default, deserialize_with = "lenient")]
    error: TurnError,
    #[serde(default, deserialize_with = "lenient")]
    will_retry: bool,
    #[serde(default, deserialize_with = "lenient")]
    request_id: Option<RequestId>,
    #[serde(default, deserialize_with = "lenient")]
    message: String,
    #[serde(default, deserialize_with = "lenient")]
    to_model: String,
}

/// The deltas come many times a second, so they skip [`Params`].
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeltaParams {
    thread_id: String,
    #[serde(flatten)]
    delta: Delta,
}

fn notification(method: &str, mut params: Value) -> Option<Incoming> {
    let delta: Option<fn(Delta) -> ThreadEvent> = match method {
        "item/agentMessage/delta" => Some(ThreadEvent::TextDelta),
        "item/reasoning/summaryTextDelta" => Some(ThreadEvent::ThinkingSummary),
        "item/reasoning/textDelta" => Some(ThreadEvent::ThinkingRaw),
        "item/commandExecution/outputDelta" => Some(ThreadEvent::OutputDelta),
        _ => None,
    };
    if let Some(event) = delta {
        let p: DeltaParams = serde_json::from_value(params).ok()?;
        return Some(Incoming::Event {
            thread_id: p.thread_id,
            event: event(p.delta),
        });
    }
    if method == "account/rateLimits/updated" {
        let limits = params.get("rateLimits")?;
        return Some(Incoming::RateLimits(RateLimits::deserialize(limits).ok()?));
    }
    if method == "thread/settings/updated" {
        let thread_id = params.get("threadId")?.as_str()?.to_owned();
        let settings = params.get_mut("threadSettings").map(Value::take);
        let event = ThreadEvent::Settings(settings.unwrap_or_default());
        return Some(Incoming::Event { thread_id, event });
    }
    let event: fn(Params) -> Option<ThreadEvent> = match method {
        "turn/started" => |p| Some(ThreadEvent::TurnStarted { turn_id: p.turn.id }),
        "turn/completed" => |p| Some(ThreadEvent::TurnCompleted(p.turn)),
        "item/started" => |p| Some(ThreadEvent::ItemStarted(p.item)),
        "item/completed" => |p| Some(ThreadEvent::ItemCompleted(p.item)),
        "item/fileChange/patchUpdated" => |p| {
            Some(ThreadEvent::PatchUpdated {
                item_id: p.item_id,
                changes: p.changes,
            })
        },
        "turn/plan/updated" => |p| Some(ThreadEvent::Plan(p.plan)),
        "thread/tokenUsage/updated" => |p| {
            Some(ThreadEvent::Usage {
                turn_id: p.turn_id,
                usage: p.token_usage?,
            })
        },
        "error" => |p| {
            Some(ThreadEvent::Error {
                error: p.error,
                will_retry: p.will_retry,
            })
        },
        "serverRequest/resolved" => |p| Some(ThreadEvent::RequestResolved(p.request_id?)),
        "warning" => |p| Some(ThreadEvent::Warning(p.message)),
        "model/rerouted" => |p| Some(ThreadEvent::ModelRerouted { to: p.to_model }),
        _ => return None,
    };
    let mut p: Params = serde_json::from_value(params).ok()?;
    let thread_id = std::mem::take(&mut p.thread_id);
    Some(Incoming::Event {
        thread_id,
        event: event(p)?,
    })
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    #[serde(default, deserialize_with = "lenient")]
    pub id: String,
    #[serde(default, deserialize_with = "lenient")]
    pub status: Status,
    #[serde(default, deserialize_with = "lenient")]
    pub error: Option<TurnError>,
    #[serde(default, deserialize_with = "lenient")]
    pub duration_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnError {
    #[serde(default, deserialize_with = "lenient")]
    pub message: String,
    /// A name, or an object with one key (the name) and details.
    #[serde(default)]
    pub codex_error_info: Value,
    #[serde(default, deserialize_with = "lenient")]
    pub additional_details: Option<String>,
}

impl Turn {
    pub fn ends(&self, running: &str) -> bool {
        same_turn(&self.id, running)
    }
}

/// An id we could not read, or do not know yet (empty), is taken for it: a chat must never go on
/// "working" for that, and a stop must not miss a command.
pub(super) fn same_turn(a: &str, b: &str) -> bool {
    a == b || a.is_empty() || b.is_empty()
}

/// `id` is the call's id; asks and deltas name it.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Item {
    AgentMessage {
        id: String,
        #[serde(default, deserialize_with = "lenient")]
        text: String,
        /// Set when the message is a question to the user: the next user message is the answer
        /// (recorded: `subagent-question`).
        #[serde(default, deserialize_with = "lenient")]
        questions: Vec<AsyncQuestion>,
    },
    Reasoning {
        id: String,
        #[serde(default, deserialize_with = "lenient")]
        summary: Vec<String>,
        #[serde(default, deserialize_with = "lenient")]
        content: Vec<String>,
    },
    CommandExecution {
        id: String,
        #[serde(default, deserialize_with = "lenient")]
        command: String,
        #[serde(default, deserialize_with = "lenient")]
        cwd: String,
        /// Codex's name for the terminal, not an OS process id.
        #[serde(default, deserialize_with = "lenient")]
        process_id: Option<String>,
        #[serde(default, deserialize_with = "lenient")]
        status: Status,
        #[serde(default, deserialize_with = "lenient")]
        command_actions: Vec<CommandAction>,
        #[serde(default, deserialize_with = "lenient")]
        aggregated_output: Option<String>,
        #[serde(default, deserialize_with = "lenient")]
        exit_code: Option<i64>,
    },
    FileChange {
        id: String,
        #[serde(default, deserialize_with = "lenient")]
        changes: Vec<FileChange>,
        #[serde(default, deserialize_with = "lenient")]
        status: Status,
    },
    McpToolCall {
        id: String,
        #[serde(default, deserialize_with = "lenient")]
        server: String,
        #[serde(default, deserialize_with = "lenient")]
        tool: String,
        #[serde(default, deserialize_with = "lenient")]
        status: Status,
        #[serde(default)]
        arguments: Value,
        #[serde(default, deserialize_with = "lenient")]
        result: Option<McpResult>,
        #[serde(default, deserialize_with = "lenient")]
        error: Option<McpError>,
    },
    /// A subagent is a thread of its own. The model's own calls for it (`collabAgentToolCall`:
    /// mostly `wait`) say nothing more, and are left out.
    SubAgentActivity {
        #[serde(default, deserialize_with = "lenient")]
        kind: AgentActivity,
        agent_thread_id: String,
        /// Its name as a path, e.g. `/root/list_files`.
        #[serde(default, deserialize_with = "lenient")]
        agent_path: String,
        #[serde(default, deserialize_with = "lenient")]
        model: Option<String>,
    },
    WebSearch {
        id: String,
        #[serde(default, deserialize_with = "lenient")]
        query: String,
        #[serde(default)]
        action: Value,
    },
    ImageView {
        id: String,
        #[serde(default, deserialize_with = "lenient")]
        path: String,
    },
    ImageGeneration {
        id: String,
        #[serde(default, deserialize_with = "lenient")]
        revised_prompt: Option<String>,
        #[serde(default, deserialize_with = "lenient")]
        saved_path: Option<String>,
        #[serde(default)]
        failure: Value,
    },
    /// By itself, inside a turn.
    ContextCompaction { id: String },
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentActivity {
    Started,
    /// Its parent wrote to it, so it works again.
    Interacted,
    Completed,
    Interrupted,
    #[default]
    Other,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AsyncQuestion {
    #[serde(default, deserialize_with = "lenient")]
    pub title: String,
    #[serde(default, deserialize_with = "lenient")]
    pub options: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CommandAction {
    #[serde(rename = "type", default, deserialize_with = "lenient")]
    pub kind: String,
    /// The command without its shell wrapper.
    #[serde(default, deserialize_with = "lenient")]
    pub command: String,
    /// What is read, listed or searched in.
    #[serde(default, deserialize_with = "lenient")]
    pub path: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub query: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(from = "FileChangeFields")]
pub struct FileChange {
    pub path: String,
    pub kind: ChangeKind,
    /// Not lenient: the user decides on it.
    pub diff: Shown<String>,
    /// Those of `kind` as `kind.<name>`.
    pub rest: Map<String, Value>,
}

#[derive(Deserialize)]
struct FileChangeFields {
    #[serde(default, deserialize_with = "lenient")]
    path: String,
    #[serde(default)]
    kind: Value,
    #[serde(default)]
    diff: Shown<String>,
    #[serde(flatten)]
    rest: Map<String, Value>,
}

impl From<FileChangeFields> for FileChange {
    fn from(change: FileChangeFields) -> Self {
        let mut rest = change.rest;
        for (key, value) in change.kind.as_object().into_iter().flatten() {
            if !["type", "move_path"].contains(&key.as_str()) {
                rest.insert(format!("kind.{key}"), value.clone());
            }
        }
        Self {
            path: change.path,
            kind: serde_json::from_value(change.kind).unwrap_or_default(),
            diff: change.diff,
            rest,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct McpResult {
    #[serde(default, deserialize_with = "lenient")]
    pub content: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct McpError {
    #[serde(default, deserialize_with = "lenient")]
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsage {
    /// Of the thread so far, earlier turns included.
    #[serde(default, deserialize_with = "lenient")]
    pub total: Tokens,
    /// Of the last request to the model: what is in its context now.
    #[serde(default, deserialize_with = "lenient")]
    pub last: Tokens,
    #[serde(default, deserialize_with = "lenient")]
    pub model_context_window: Option<u64>,
}

/// An update may leave out what did not change.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RateLimits {
    #[serde(default, deserialize_with = "lenient")]
    pub limit_id: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub limit_name: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub primary: Option<RateWindow>,
    #[serde(default, deserialize_with = "lenient")]
    pub secondary: Option<RateWindow>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RateWindow {
    /// 0 to 100.
    pub used_percent: f64,
    #[serde(default, deserialize_with = "lenient")]
    pub window_duration_mins: Option<u32>,
    /// Unix **seconds**.
    #[serde(default, deserialize_with = "lenient")]
    pub resets_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ServerRequest {
    Command(CommandAsk),
    FileChange(FileAsk),
    Permissions(PermissionsAsk),
    UserInput(UserInputAsk),
    Elicitation(ElicitationAsk),
    /// A tool of the client's, a token refresh, an older protocol.
    Unsupported {
        method: String,
    },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandAsk {
    pub thread_id: String,
    pub item_id: String,
    /// Absent in older versions: a command.
    #[serde(default)]
    pub kind: Shown<CommandAskKind>,
    #[serde(default)]
    pub reason: Shown<String>,
    #[serde(default)]
    pub command: Shown<String>,
    #[serde(default)]
    pub cwd: Shown<String>,
    /// Set when the ask is about reaching a host.
    #[serde(default)]
    pub network_approval_context: Shown<NetworkContext>,
    #[serde(default)]
    pub additional_permissions: Value,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// Another kind (`humanCommand`, which we never ask for, or a new one) is unreadable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommandAskKind {
    Command,
    /// Input for a command that is already running.
    WriteStdin,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct NetworkContext {
    pub host: String,
    pub protocol: String,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileAsk {
    pub thread_id: String,
    pub item_id: String,
    #[serde(default)]
    pub reason: Shown<String>,
    /// Allowing also opens this folder for writing until the session ends.
    #[serde(default)]
    pub grant_root: Shown<String>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionsAsk {
    pub thread_id: String,
    pub item_id: String,
    #[serde(default)]
    pub reason: Shown<String>,
    #[serde(default)]
    pub cwd: Shown<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub permissions: Map<String, Value>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserInputAsk {
    pub thread_id: String,
    pub item_id: String,
    #[serde(default, deserialize_with = "lenient")]
    pub questions: Vec<InputQuestion>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// From an MCP server, through Codex.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationAsk {
    pub thread_id: String,
    #[serde(default, deserialize_with = "lenient")]
    pub server_name: String,
    #[serde(default, deserialize_with = "lenient")]
    pub mode: String,
    #[serde(default)]
    pub message: Shown<String>,
    /// `openai/userVerification` has these two instead of a message.
    #[serde(default)]
    pub title: Shown<String>,
    #[serde(default)]
    pub description: Shown<String>,
    #[serde(default)]
    pub url: Shown<String>,
    #[serde(default)]
    pub requested_schema: Value,
    /// E.g. the tool call it is about.
    #[serde(default, rename = "_meta")]
    pub meta: Value,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl ElicitationAsk {
    pub fn text(&self) -> String {
        let parts: Vec<_> = ([&self.message, &self.title, &self.description].into_iter())
            .filter_map(|part| match part {
                Shown::Is(text) if !text.is_empty() => Some(text.as_str()),
                _ => None,
            })
            .collect();
        parts.join("\n")
    }

    /// A key we do not know could be a field.
    fn no_fields(&self) -> bool {
        let schema = match &self.requested_schema {
            Value::Null => return true,
            Value::Object(schema) => schema,
            _ => return false,
        };
        schema.iter().all(|(key, value)| match key.as_str() {
            "type" => value == "object",
            "$schema" => value.is_string(),
            "properties" => value.is_null() || value.as_object().is_some_and(Map::is_empty),
            "required" => value.as_array().is_some_and(Vec::is_empty),
            "additionalProperties" => *value == Value::Bool(false),
            _ => false,
        })
    }
}

/// Ids and times, `command` once more in parts, what Codex would offer as answers, and whether it
/// goes on without one.
const NOT_SHOWN: [&str; 10] = [
    "turnId",
    "startedAtMs",
    "approvalId",
    "elicitationId",
    "commandActions",
    "availableDecisions",
    "proposedExecpolicyAmendment",
    "proposedNetworkPolicyAmendments",
    "isBlocking",
    "autoResolutionMs",
];

impl ServerRequest {
    fn parse(method: String, params: Value) -> Self {
        fn read<T: DeserializeOwned>(
            params: Value,
            ask: fn(T) -> ServerRequest,
        ) -> Option<ServerRequest> {
            serde_json::from_value(params).ok().map(ask)
        }
        let known = match method.as_str() {
            "item/commandExecution/requestApproval" => read(params, Self::Command),
            "item/fileChange/requestApproval" => read(params, Self::FileChange),
            "item/permissions/requestApproval" => read(params, Self::Permissions),
            "item/tool/requestUserInput" => read(params, Self::UserInput),
            "mcpServer/elicitation/request" => read(params, Self::Elicitation),
            _ => None,
        };
        known.unwrap_or(Self::Unsupported { method })
    }

    pub fn thread_id(&self) -> Option<&str> {
        match self {
            Self::Command(a) => Some(&a.thread_id),
            Self::FileChange(a) => Some(&a.thread_id),
            Self::Permissions(a) => Some(&a.thread_id),
            Self::UserInput(a) => Some(&a.thread_id),
            Self::Elicitation(a) => Some(&a.thread_id),
            Self::Unsupported { .. } => None,
        }
    }

    /// Among them is where it would run, if that is not here (`environmentId`; recorded: `local`).
    pub fn unknown(&self) -> Map<String, Value> {
        let mut unknown = Map::new();
        let mut add = |place: String, rest: &Map<String, Value>| {
            let new = rest.iter().filter(|(key, value)| {
                let here = *key == "environmentId" && *value == "local";
                !(value.is_null() || here || NOT_SHOWN.contains(&key.as_str()))
            });
            unknown.extend(new.map(|(key, value)| (format!("{place}{key}"), value.clone())));
        };
        match self {
            Self::Command(a) => {
                add(String::new(), &a.rest);
                if let Shown::Is(network) = &a.network_approval_context {
                    add("networkApprovalContext.".into(), &network.rest);
                }
            }
            Self::FileChange(a) => add(String::new(), &a.rest),
            Self::Permissions(a) => add(String::new(), &a.rest),
            Self::UserInput(a) => {
                add(String::new(), &a.rest);
                for (n, question) in (1..).zip(&a.questions) {
                    add(format!("question {n}: "), &question.rest);
                    for option in &question.options {
                        add(format!("question {n}, {}: ", option.label), &option.rest);
                    }
                }
            }
            Self::Elicitation(a) => add(String::new(), &a.rest),
            Self::Unsupported { .. } => {}
        }
        unknown
    }

    /// An MCP form with fields needs values we have no UI for; an ask about input for a running
    /// command has no field for that input. What an edit changes is not in its ask:
    /// `Session::answer` also checks that.
    pub fn can_allow(&self) -> bool {
        match self {
            Self::Command(a) => {
                let named = match &a.network_approval_context {
                    Shown::Is(n) => !n.host.trim().is_empty() && !n.protocol.trim().is_empty(),
                    Shown::Absent => matches!(&a.command, Shown::Is(c) if !c.trim().is_empty()),
                    Shown::Unreadable => false,
                };
                let new_command =
                    matches!(a.kind, Shown::Absent | Shown::Is(CommandAskKind::Command));
                named
                    && new_command
                    && a.command.readable()
                    && a.cwd.readable()
                    && a.reason.readable()
            }
            Self::FileChange(a) => a.grant_root.readable() && a.reason.readable(),
            Self::Permissions(a) => {
                a.permissions.values().any(|v| !v.is_null())
                    && a.cwd.readable()
                    && a.reason.readable()
            }
            Self::Elicitation(a) => {
                let whole = match a.mode.as_str() {
                    "url" => matches!(a.url, Shown::Is(_)),
                    "form" | "openai/form" | "openaiForm" => a.no_fields(),
                    _ => false,
                };
                let texts = [&a.message, &a.title, &a.description, &a.url];
                whole
                    && texts.into_iter().all(Shown::readable)
                    && !a.server_name.is_empty()
                    && !a.text().is_empty()
            }
            Self::UserInput(_) | Self::Unsupported { .. } => false,
        }
    }

    /// `None` if this request cannot take it.
    pub fn result(&self, answer: &Answer) -> Option<Value> {
        let allow = match answer {
            Answer::Allow if self.can_allow() => true,
            Answer::Deny => false,
            Answer::Choices(choices) => {
                let Self::UserInput(_) = self else {
                    return None;
                };
                let answers: Map<String, Value> = (choices.iter())
                    .map(|(id, picked)| (id.clone(), json!({ "answers": picked })))
                    .collect();
                return Some(json!({ "answers": answers }));
            }
            Answer::Allow => return None,
        };
        Some(match self {
            Self::Command(_) | Self::FileChange(_) => {
                // A command's ask does not list `decline` (`availableDecisions`). Codex takes it
                // all the same, and the turn goes on without the command (recorded:
                // `approvals-edit.jsonl`); `cancel` would end the turn.
                json!({ "decision": if allow { "accept" } else { "decline" } })
            }
            Self::Permissions(ask) => {
                // The request has `null` for what it does not want; the grant leaves it out.
                let granted: Map<String, Value> = (ask.permissions.iter())
                    .filter(|(_, v)| allow && !v.is_null())
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                json!({ "permissions": granted, "scope": "turn" })
            }
            Self::UserInput(_) => json!({ "answers": {} }),
            Self::Elicitation(ask) => json!({
                "action": if allow { "accept" } else { "decline" },
                "content": if allow && ask.mode != "url" { json!({}) } else { Value::Null },
                "_meta": null,
            }),
            Self::Unsupported { .. } => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Commands run inside Codex's sandbox (the project folder); leaving it asks us.
    Auto,
    /// No sandbox, no asks. Only from the user's own pick of Bypass for this chat.
    Bypass,
    /// Reads only, and what would ask is refused by Codex: a side question.
    Aside,
}

impl Access {
    const ALL: [Self; 3] = [Self::Auto, Self::Bypass, Self::Aside];

    fn sandbox(self) -> &'static str {
        match self {
            Self::Auto => "workspace-write",
            Self::Bypass => "danger-full-access",
            Self::Aside => "read-only",
        }
    }

    /// As a `SandboxPolicy` object, with all that could make it wider.
    fn policy(self) -> Value {
        match self {
            Self::Auto => json!({
                "type": "workspaceWrite",
                "writableRoots": [],
                "networkAccess": false,
                "excludeTmpdirEnvVar": false,
                "excludeSlashTmp": false,
            }),
            Self::Bypass => json!({ "type": "dangerFullAccess" }),
            Self::Aside => json!({ "type": "readOnly", "networkAccess": false }),
        }
    }

    fn approval(self) -> &'static str {
        match self {
            Self::Auto => "on-request",
            Self::Bypass | Self::Aside => "never",
        }
    }

    /// The user's Codex config can make a sandbox of the same type wider; that is not the access we
    /// name.
    fn of(now: &Rights) -> Option<Self> {
        (Self::ALL.into_iter()).find(|a| a.differs(now).is_empty())
    }

    /// In words. Empty: nothing.
    pub(super) fn differs(self, now: &Rights) -> Vec<String> {
        let mut differs = Vec::new();
        let sandbox = &now.sandbox["type"];
        if *sandbox != self.policy()["type"] {
            differs.push(format!("its sandbox is {sandbox}"));
        }
        if self != Self::Bypass {
            let network = &now.sandbox["networkAccess"];
            if !matches!(network, Value::Null | Value::Bool(false)) {
                differs.push("the network is open".into());
            }
            match now.other_folders() {
                Some(folders) => {
                    differs.extend(folders.iter().map(|f| format!("it also works in {f}")));
                }
                None => differs.push("it does not say which folders it works in".into()),
            }
        }
        if *now.approval != self.approval() {
            differs.push(format!("it asks by the rule {}", now.approval));
        }
        if *now.reviewer != REVIEWER {
            differs.push("the user does not decide its asks".into());
        }
        // Codex's own profiles (":workspace") are the sandbox above; one of the user's can hold
        // rules that it does not show.
        let own = |id: &str| id.starts_with(':') && now.profile["extends"].is_null();
        if !now.profile.is_null() && !now.profile["id"].as_str().is_some_and(own) {
            let id = &now.profile["id"];
            differs.push(format!("the permission profile {id} applies"));
        }
        differs
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Granted {
    pub access: Access,
    /// In Codex's words: its sandbox is this folder.
    pub cwd: Value,
}

impl Granted {
    /// In words. What we cannot read is something else. `by_agent`: a subagent may also have less.
    pub(super) fn differs(&self, settings: &Value, by_agent: bool) -> Vec<String> {
        let now = Rights::settings(settings);
        if by_agent && Access::Aside.differs(&now).is_empty() {
            return Vec::new();
        }
        let mut differs = self.access.differs(&now);
        if *now.cwd != self.cwd {
            differs.push(format!("it works in {}", now.cwd));
        }
        differs
    }
}

pub(super) struct Rights<'a> {
    sandbox: &'a Value,
    approval: &'a Value,
    reviewer: &'a Value,
    profile: &'a Value,
    pub(super) cwd: &'a Value,
    /// Besides the sandbox's own `writableRoots`. `None`: in a shape we do not know.
    folders: Option<Vec<&'a Value>>,
}

impl<'a> Rights<'a> {
    pub(super) fn opened(reply: &'a Value) -> Self {
        Self {
            sandbox: &reply["sandbox"],
            approval: &reply["approvalPolicy"],
            reviewer: &reply["approvalsReviewer"],
            profile: &reply["activePermissionProfile"],
            cwd: &reply["cwd"],
            folders: list(&reply["runtimeWorkspaceRoots"]),
        }
    }

    pub(super) fn settings(settings: &'a Value) -> Self {
        let environments = settings["environments"].as_array();
        let folders = environments.and_then(|all| {
            let mut folders = Vec::new();
            for environment in all {
                folders.push(&environment["cwd"]);
                folders.extend(list(&environment["runtimeWorkspaceRoots"])?);
            }
            Some(folders)
        });
        Self {
            sandbox: &settings["sandboxPolicy"],
            approval: &settings["approvalPolicy"],
            reviewer: &settings["approvalsReviewer"],
            profile: &settings["activePermissionProfile"],
            cwd: &settings["cwd"],
            folders,
        }
    }

    /// `None`: we cannot tell.
    fn other_folders(&self) -> Option<Vec<&'a Value>> {
        let mut folders = list(&self.sandbox["writableRoots"])?;
        folders.extend(self.folders.iter().flatten());
        folders.retain(|folder| *folder != self.cwd);
        self.folders.is_some().then_some(folders)
    }
}

/// `null` is an empty list; anything else that is no list is `None`.
fn list(value: &Value) -> Option<Vec<&Value>> {
    match value {
        Value::Null => Some(Vec::new()),
        Value::Array(entries) => Some(entries.iter().collect()),
        _ => None,
    }
}

/// The user's Codex config can name a model as the reviewer.
const REVIEWER: &str = "user";

/// Sent whenever one is opened, so that nothing comes from a config.
#[derive(Debug, Clone)]
pub struct ThreadOptions {
    pub cwd: PathBuf,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub access: Access,
    /// For this thread only (e.g. `mcp_servers`).
    pub config: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Open {
    New {
        ephemeral: bool,
    },
    #[allow(dead_code)]
    Resume {
        thread_id: String,
    },
    /// Ends after `last_turn_id` (`None`: the whole thread).
    Fork {
        thread_id: String,
        last_turn_id: Option<String>,
        ephemeral: bool,
    },
}

impl Open {
    /// A new thread is always opened read-only: with more, `thread/start` marks the folder as
    /// trusted in the user's own Codex config, and the folder's Codex settings apply at once (ADR
    /// 0029). [`Self::widen`] comes next.
    pub(super) fn request(&self, options: &ThreadOptions) -> (&'static str, Value) {
        let mut config = options.config.clone();
        // Else the user's config, or a trusted folder's, can make any sandbox wider, also one that
        // a later request names in full.
        config.insert(
            "sandbox_workspace_write".into(),
            json!({ "network_access": false, "writable_roots": [] }),
        );
        if let Some(effort) = &options.effort {
            config.insert("model_reasoning_effort".into(), json!(effort));
        }
        let mut params = json!({
            "cwd": path_text(&options.cwd),
            "sandbox": match self {
                Self::New { .. } => Access::Aside.sandbox(),
                Self::Resume { .. } | Self::Fork { .. } => options.access.sandbox(),
            },
            "approvalPolicy": options.access.approval(),
            "approvalsReviewer": REVIEWER,
            "config": config,
        });
        if let Some(model) = &options.model {
            params["model"] = json!(model);
        }
        let method = match self {
            Self::New { ephemeral } => {
                params["ephemeral"] = json!(ephemeral);
                "thread/start"
            }
            Self::Resume { thread_id } => {
                params["threadId"] = json!(thread_id);
                "thread/resume"
            }
            Self::Fork {
                thread_id,
                last_turn_id,
                ephemeral,
            } => {
                params["threadId"] = json!(thread_id);
                params["ephemeral"] = json!(ephemeral);
                if let Some(turn) = last_turn_id {
                    params["lastTurnId"] = json!(turn);
                }
                "thread/fork"
            }
        };
        if !matches!(self, Self::New { .. }) {
            // Our database has the history; an ephemeral fork even refuses to send it.
            params["excludeTurns"] = json!(true);
        }
        (method, params)
    }
}

impl Open {
    /// `None`: it has the access already.
    pub(super) fn widen(&self, access: Access, thread_id: &str) -> Option<Value> {
        let needed = matches!(self, Self::New { .. }) && access != Access::Aside;
        needed.then(|| json!({ "threadId": thread_id, "sandboxPolicy": access.policy() }))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub thread_id: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// `None`: a mix we did not ask for.
    pub access: Option<Access>,
    /// As Codex wrote it.
    pub cwd: Value,
}

impl Opened {
    pub(super) fn parse(result: &Value) -> Option<Self> {
        let text = |v: &Value| v.as_str().map(str::to_owned);
        Some(Self {
            thread_id: text(&result["thread"]["id"])?,
            model: text(&result["model"]),
            effort: text(&result["reasoningEffort"]),
            access: Access::of(&Rights::opened(result)),
            cwd: result["cwd"].clone(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Input {
    Text {
        text: String,
    },
    LocalImage {
        path: PathBuf,
    },
    /// The text must also name it, as `$name`.
    #[allow(dead_code)]
    Skill {
        name: String,
        path: PathBuf,
    },
}

/// `None` keeps the thread's setting; a value also holds for later turns.
#[derive(Debug, Clone)]
pub struct TurnStart {
    pub thread_id: String,
    pub input: Vec<Input>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub access: Option<Access>,
}

impl TurnStart {
    pub(super) fn params(&self) -> Value {
        let mut params = json!({ "threadId": self.thread_id, "input": self.input });
        if let Some(model) = &self.model {
            params["model"] = json!(model);
        }
        if let Some(effort) = &self.effort {
            params["effort"] = json!(effort);
        }
        if let Some(access) = self.access {
            params["sandboxPolicy"] = access.policy();
            params["approvalPolicy"] = json!(access.approval());
            params["approvalsReviewer"] = json!(REVIEWER);
        }
        params
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    /// What `model` takes in [`ThreadOptions`] and [`TurnStart`].
    pub model: String,
    #[serde(default, deserialize_with = "lenient")]
    pub display_name: String,
    #[serde(default, deserialize_with = "lenient")]
    pub description: String,
    #[serde(default, deserialize_with = "lenient")]
    pub hidden: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub is_default: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub default_reasoning_effort: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub supported_reasoning_efforts: Vec<Effort>,
    #[serde(default, deserialize_with = "lenient")]
    pub input_modalities: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Effort {
    #[serde(rename = "reasoningEffort")]
    pub name: String,
    #[serde(default, deserialize_with = "lenient")]
    pub description: String,
}
