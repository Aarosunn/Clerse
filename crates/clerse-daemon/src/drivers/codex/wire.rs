use super::command::path_text;
use crate::drivers::json::second_message;
use crate::drivers::rpc::message::{self, Line, lenient, text_at};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::path::PathBuf;

pub(super) use crate::drivers::rpc::event::{
    Answer, ChangeKind, InputQuestion, PlanStep, Status, Tokens,
};
pub(super) use crate::drivers::rpc::message::{RequestId, RpcError, Shown};

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Incoming {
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
    RateLimits(RateLimits),
    Unreadable(RequestId),
    UnreadReply(RequestId),
    Ignored,
}

pub(super) fn parse_line(line: &[u8]) -> Incoming {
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
            Incoming::Ignored => (std::str::from_utf8(line).ok())
                .and_then(|line| Some(&line[second_message(line)?..]))
                .map_or(Incoming::Ignored, |whole| parse_line(whole.as_bytes())),
            end => end,
        },
    }
}

pub(super) fn parse_unread(start: &[u8], end: &[u8]) -> Incoming {
    match message::unread(start, end) {
        Line::UnreadRequest(id) => Incoming::Unreadable(id),
        Line::UnreadReply(id) => Incoming::UnreadReply(id),
        _ => unread_end(start),
    }
}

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
pub(crate) enum ThreadEvent {
    TurnStarted {
        turn_id: String,
    },
    TurnCompleted(Turn),
    ItemStarted(Item),
    ItemCompleted(Item),
    TextDelta(Delta),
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
    RequestResolved(RequestId),
    Warning,
    ModelRerouted {
        to: String,
    },
    Settings(Value),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Delta {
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
    to_model: String,
}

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
        "warning" => |_| Some(ThreadEvent::Warning),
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
pub(crate) struct Turn {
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
pub(crate) struct TurnError {
    #[serde(default, deserialize_with = "lenient")]
    pub message: String,
    #[serde(default)]
    pub codex_error_info: Value,
    #[serde(default, deserialize_with = "lenient")]
    pub additional_details: Option<String>,
}

impl Turn {
    pub(crate) fn ends(&self, running: &str) -> bool {
        same_turn(&self.id, running)
    }
}

pub(super) fn same_turn(a: &str, b: &str) -> bool {
    a == b || a.is_empty() || b.is_empty()
}

pub(super) fn goes_on(now: &mut String, id: &str) -> bool {
    let same = same_turn(now, id);
    if same && !id.is_empty() {
        id.clone_into(now);
    }
    same
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum Item {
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
    SubAgentActivity {
        #[serde(default, deserialize_with = "lenient")]
        kind: AgentActivity,
        agent_thread_id: String,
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
    ContextCompaction {
        id: String,
    },
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum AgentActivity {
    Started,
    Interacted,
    Completed,
    Interrupted,
    #[default]
    Other,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct AsyncQuestion {
    #[serde(default, deserialize_with = "lenient")]
    pub title: String,
    #[serde(default, deserialize_with = "lenient")]
    pub options: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct CommandAction {
    #[serde(rename = "type", default, deserialize_with = "lenient")]
    pub kind: String,
    #[serde(default, deserialize_with = "lenient")]
    pub command: String,
    #[serde(default, deserialize_with = "lenient")]
    pub path: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub query: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(from = "FileChangeFields")]
pub(crate) struct FileChange {
    pub path: String,
    pub kind: ChangeKind,
    pub diff: Shown<String>,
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
pub(crate) struct McpResult {
    #[serde(default, deserialize_with = "lenient")]
    pub content: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct McpError {
    #[serde(default, deserialize_with = "lenient")]
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TokenUsage {
    #[serde(default, deserialize_with = "lenient")]
    pub total: Tokens,
    #[serde(default, deserialize_with = "lenient")]
    pub last: Tokens,
    #[serde(default, deserialize_with = "lenient")]
    pub model_context_window: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RateLimits {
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
pub(super) struct RateWindow {
    pub used_percent: f64,
    #[serde(default, deserialize_with = "lenient")]
    pub window_duration_mins: Option<u32>,
    #[serde(default, deserialize_with = "lenient")]
    pub resets_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ServerRequest {
    Command(CommandAsk),
    FileChange(FileAsk),
    Permissions(PermissionsAsk),
    UserInput(UserInputAsk),
    Elicitation(ElicitationAsk),
    Unsupported { method: String },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CommandAsk {
    pub thread_id: String,
    pub item_id: String,
    #[serde(default)]
    pub kind: Shown<CommandAskKind>,
    #[serde(default)]
    pub reason: Shown<String>,
    #[serde(default)]
    pub command: Shown<String>,
    #[serde(default)]
    pub cwd: Shown<String>,
    #[serde(default)]
    pub network_approval_context: Shown<NetworkContext>,
    #[serde(default)]
    pub additional_permissions: Value,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CommandAskKind {
    Command,
    WriteStdin,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct NetworkContext {
    pub host: String,
    pub protocol: String,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileAsk {
    pub thread_id: String,
    pub item_id: String,
    #[serde(default)]
    pub reason: Shown<String>,
    #[serde(default)]
    pub grant_root: Shown<String>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PermissionsAsk {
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
pub(crate) struct UserInputAsk {
    pub thread_id: String,
    pub item_id: String,
    #[serde(default, deserialize_with = "lenient")]
    pub questions: Vec<InputQuestion>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ElicitationAsk {
    pub thread_id: String,
    #[serde(default, deserialize_with = "lenient")]
    pub server_name: String,
    #[serde(default, deserialize_with = "lenient")]
    pub mode: String,
    #[serde(default)]
    pub message: Shown<String>,
    #[serde(default)]
    pub title: Shown<String>,
    #[serde(default)]
    pub description: Shown<String>,
    #[serde(default)]
    pub url: Shown<String>,
    #[serde(default)]
    pub requested_schema: Value,
    #[serde(default, rename = "_meta")]
    pub meta: Value,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl ElicitationAsk {
    pub(crate) fn text(&self) -> String {
        let parts: Vec<_> = ([&self.message, &self.title, &self.description].into_iter())
            .filter_map(|part| match part {
                Shown::Is(text) if !text.is_empty() => Some(text.as_str()),
                _ => None,
            })
            .collect();
        parts.join("\n")
    }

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

    pub(crate) fn thread_id(&self) -> Option<&str> {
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
    pub(crate) fn unknown(&self) -> Map<String, Value> {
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

    pub(crate) fn can_allow(&self) -> bool {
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

    pub(crate) fn result(&self, answer: &Answer) -> Option<Value> {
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
pub(crate) enum Access {
    Auto,
    Bypass,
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

    fn policy(self, also_in: &[String]) -> Value {
        match self {
            Self::Auto => json!({
                "type": "workspaceWrite",
                "writableRoots": also_in,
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

    fn of(now: &Rights) -> Option<Self> {
        (Self::ALL.into_iter()).find(|a| a.differs(now, &[]).is_empty())
    }

    pub(super) fn differs(self, now: &Rights, also_in: &[String]) -> Vec<String> {
        let mut differs = Vec::new();
        let sandbox = &now.sandbox["type"];
        if *sandbox != self.policy(also_in)["type"] {
            differs.push(format!("its sandbox is {sandbox}"));
        } else if self == Self::Auto {
            let writes_in = list(&now.sandbox["writableRoots"]).unwrap_or_default();
            let less = also_in.iter().filter(|a| !writes_in.contains(&&json!(a)));
            differs.extend(less.map(|a| format!("it does not work in {}", json!(a))));
        }
        if self != Self::Bypass {
            let network = &now.sandbox["networkAccess"];
            if !matches!(network, Value::Null | Value::Bool(false)) {
                differs.push("the network is open".into());
            }
            match now.other_folders() {
                Some(folders) => {
                    let more = folders.iter().filter(|f| !also_in.iter().any(|a| **f == a));
                    differs.extend(more.map(|f| format!("it also works in {f}")));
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
        let own = |id: &str| id.starts_with(':') && now.profile["extends"].is_null();
        if !now.profile.is_null() && !now.profile["id"].as_str().is_some_and(own) {
            let id = &now.profile["id"];
            differs.push(format!("the permission profile {id} applies"));
        }
        differs
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Granted {
    pub access: Access,
    pub cwd: Value,
    pub also_in: Vec<String>,
}

impl Granted {
    pub(super) fn of(asked: &ThreadOptions) -> Self {
        Self {
            access: asked.access,
            cwd: path_text(&asked.cwd).into(),
            also_in: asked.also_in.clone(),
        }
    }

    pub(super) fn differs(&self, settings: &Value, by_agent: bool) -> Vec<String> {
        let now = Rights::settings(settings);
        if by_agent && Access::Aside.differs(&now, &self.also_in).is_empty() {
            return Vec::new();
        }
        self.lacks(&now)
    }

    pub(super) fn lacks(&self, now: &Rights) -> Vec<String> {
        let mut differs = self.access.differs(now, &self.also_in);
        differs.extend(self.is_elsewhere(now));
        differs
    }

    pub(super) fn is_elsewhere(&self, now: &Rights) -> Option<String> {
        (*now.cwd != self.cwd).then(|| format!("it works in {}", now.cwd))
    }
}

pub(super) struct Rights<'a> {
    sandbox: &'a Value,
    approval: &'a Value,
    reviewer: &'a Value,
    profile: &'a Value,
    cwd: &'a Value,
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

    fn other_folders(&self) -> Option<Vec<&'a Value>> {
        let mut folders = list(&self.sandbox["writableRoots"])?;
        folders.extend(self.folders.iter().flatten());
        folders.retain(|folder| *folder != self.cwd);
        self.folders.is_some().then_some(folders)
    }
}

fn list(value: &Value) -> Option<Vec<&Value>> {
    match value {
        Value::Null => Some(Vec::new()),
        Value::Array(entries) => Some(entries.iter().collect()),
        _ => None,
    }
}

const REVIEWER: &str = "user";

#[derive(Debug, Clone)]
pub(crate) struct ThreadOptions {
    pub cwd: PathBuf,
    pub also_in: Vec<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub access: Access,
    pub config: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Open {
    New {
        ephemeral: bool,
    },
    Fork {
        thread_id: String,
        last_turn_id: Option<String>,
        ephemeral: bool,
        moves: bool,
    },
}

impl Open {
    /// A thread that is new to its folder is always opened read-only: with more, `thread/start` marks
    /// the folder as trusted in the user's own Codex config, and the folder's Codex settings apply at
    /// once (ADR 0029). [`Self::widen`] comes next.
    pub(super) fn request(&self, options: &ThreadOptions) -> (&'static str, Value) {
        let mut config = options.config.clone();
        config.insert(
            "sandbox_workspace_write".into(),
            json!({ "network_access": false, "writable_roots": options.also_in }),
        );
        if let Some(effort) = &options.effort {
            config.insert("model_reasoning_effort".into(), json!(effort));
        }
        let mut params = json!({
            "cwd": path_text(&options.cwd),
            "sandbox": match self.is_new_to_its_folder() {
                true => Access::Aside.sandbox(),
                false => options.access.sandbox(),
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
            Self::Fork {
                thread_id,
                last_turn_id,
                ephemeral,
                ..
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
            params["excludeTurns"] = json!(true);
        }
        (method, params)
    }
}

impl Open {
    pub(super) fn is_new_to_its_folder(&self) -> bool {
        matches!(self, Self::New { .. } | Self::Fork { moves: true, .. })
    }

    pub(super) fn widen(&self, options: &ThreadOptions, thread_id: &str) -> Option<Value> {
        let needed = self.is_new_to_its_folder() && options.access != Access::Aside;
        let policy = options.access.policy(&options.also_in);
        needed.then(|| json!({ "threadId": thread_id, "sandboxPolicy": policy }))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Opened {
    pub thread_id: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub access: Option<Access>,
}

impl Opened {
    pub(super) fn parse(result: &Value) -> Option<Self> {
        let text = |v: &Value| v.as_str().map(str::to_owned);
        Some(Self {
            thread_id: text(&result["thread"]["id"])?,
            model: text(&result["model"]),
            effort: text(&result["reasoningEffort"]),
            access: Access::of(&Rights::opened(result)),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum Input {
    Text { text: String },
    LocalImage { path: PathBuf },
}

#[derive(Debug, Clone)]
pub(crate) struct TurnStart {
    pub thread_id: String,
    pub input: Vec<Input>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub context: Option<Value>,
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
        if let Some(context) = &self.context {
            params["additionalContext"] = context.clone();
        }
        params
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Model {
    pub model: String,
    #[serde(default, deserialize_with = "lenient")]
    pub display_name: String,
    #[serde(default, deserialize_with = "lenient")]
    pub hidden: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub is_default: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub default_reasoning_effort: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub supported_reasoning_efforts: Vec<Effort>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Effort {
    #[serde(rename = "reasoningEffort")]
    pub name: String,
    #[serde(default, deserialize_with = "lenient")]
    pub description: String,
}
