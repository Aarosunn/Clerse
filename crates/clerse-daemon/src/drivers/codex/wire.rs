//! The part of the app-server protocol we use, as types. Pure: bytes in, values out.
//!
//! Defensive by design: a method, item type or field we do not know is ignored, and a field with
//! an unexpected shape becomes its default, so that a new Codex can never make us lose the end of
//! a turn. Only the ids that say where a message belongs are required.
//!
//! Asks are the exception: what the user must see before allowing is [`Shown`], which remembers
//! that it could not be read, and then the ask can only be denied.

use super::command::path_text;
use serde::de::{DeserializeOwned, DeserializeSeed, IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

/// Reads any JSON value; one that does not fit `T` becomes `T::default()`.
fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).unwrap_or_default())
}

/// A field of an ask that the user must see before they allow it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Shown<T> {
    #[default]
    Absent,
    Is(T),
    /// It is there, in a shape we do not know.
    Unreadable,
}

impl<T> Shown<T> {
    fn readable(&self) -> bool {
        !matches!(self, Self::Unreadable)
    }

    pub fn get(self) -> Option<T> {
        match self {
            Self::Is(value) => Some(value),
            Self::Absent | Self::Unreadable => None,
        }
    }
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Shown<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match Value::deserialize(d)? {
            Value::Null => Self::Absent,
            value => serde_json::from_value(value).map_or(Self::Unreadable, Self::Is),
        })
    }
}

/// Codex's requests and ours count separately; the two kinds of id are never mixed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RequestId {
    Number(i64),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct RpcError {
    #[serde(default, deserialize_with = "lenient")]
    pub code: i64,
    #[serde(default, deserialize_with = "lenient")]
    pub message: String,
}

/// One line from Codex.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    /// The answer to one of our requests.
    Reply {
        id: RequestId,
        result: Result<Value, RpcError>,
    },
    /// Codex waits until this is answered.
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
    /// Known not to matter, unknown, or broken.
    Ignored,
}

#[derive(Deserialize)]
struct Envelope {
    #[serde(default, deserialize_with = "lenient")]
    id: Option<RequestId>,
    #[serde(default, deserialize_with = "lenient")]
    method: Option<String>,
    #[serde(default)]
    params: Value,
    #[serde(default)]
    result: Value,
    #[serde(default, deserialize_with = "lenient")]
    error: Option<RpcError>,
}

pub fn parse_line(line: &[u8]) -> Incoming {
    let Ok(m) = serde_json::from_slice::<Envelope>(line) else {
        return parse_unread(line);
    };
    match (m.id, m.method) {
        (Some(id), Some(method)) => Incoming::Request {
            id,
            request: ServerRequest::parse(method, m.params),
        },
        (Some(id), None) => Incoming::Reply {
            id,
            result: m.error.map_or(Ok(m.result), Err),
        },
        (None, Some(method)) => notification(&method, m.params).unwrap_or(Incoming::Ignored),
        (None, None) => Incoming::Ignored,
    }
}

/// What a line was that cannot be read as a whole: cut off, or nested too deep. A request still
/// needs its answer. The end of a turn must reach the chat, or it would go on "working": it comes
/// as an empty [`Turn`], which ends whatever turn runs.
pub(super) fn parse_unread(line: &[u8]) -> Incoming {
    if let Some(id) = unread_request(line) {
        return Incoming::Unreadable(id);
    }
    if text_at(line, &["method"]).as_deref() == Some("turn/completed")
        && let Some(thread_id) = text_at(line, &["params", "threadId"])
    {
        let event = ThreadEvent::TurnCompleted(Turn::default());
        return Incoming::Event { thread_id, event };
    }
    Incoming::Ignored
}

/// The text at `path`, if it stands before the part of `line` that cannot be read. Skips any depth.
fn text_at(line: &[u8], path: &[&str]) -> Option<String> {
    struct Find<'a> {
        path: &'a [&'a str],
        found: &'a mut Option<String>,
    }
    impl<'de> DeserializeSeed<'de> for Find<'_> {
        type Value = ();

        fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
            d.deserialize_map(self)
        }
    }
    impl<'de> Visitor<'de> for Find<'_> {
        type Value = ();

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an object")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<(), A::Error> {
            while let Some(name) = fields.next_key::<String>()? {
                match self.path {
                    [last] if name == *last => *self.found = Some(fields.next_value()?),
                    [first, rest @ ..] if name == *first => {
                        let found = &mut *self.found;
                        fields.next_value_seed(Find { path: rest, found })?;
                    }
                    _ => {
                        fields.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok(())
        }
    }
    let mut found = None;
    let find = Find {
        path,
        found: &mut found,
    };
    // An error only says where the readable part ends; what came before it counts.
    let _ = find.deserialize(&mut serde_json::Deserializer::from_slice(line));
    found
}

/// The id of a request in a line that cannot be read as a whole.
/// Codex writes the id before the long part (recorded: `method`, `id`, `params`).
pub(super) fn unread_request(line: &[u8]) -> Option<RequestId> {
    #[derive(Default)]
    struct Head {
        method: bool,
        id: Option<RequestId>,
    }
    impl<'de> Visitor<'de> for &mut Head {
        type Value = ();

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a message")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<(), A::Error> {
            while let Some(name) = fields.next_key::<String>()? {
                match name.as_str() {
                    "id" => self.id = fields.next_value()?,
                    name => {
                        self.method |= name == "method";
                        // Skips any depth.
                        fields.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok(())
        }
    }
    let mut head = Head::default();
    // An error only says where the readable part ends; what came before it counts.
    let _ = serde_json::Deserializer::from_slice(line).deserialize_map(&mut head);
    head.id.filter(|_| head.method)
}

/// What happened in a thread.
#[derive(Debug, Clone, PartialEq)]
pub enum ThreadEvent {
    TurnStarted {
        turn_id: String,
    },
    TurnCompleted(Turn),
    ItemStarted(Item),
    ItemCompleted(Item),
    TextDelta(Delta),
    /// The summary of the model's thinking; `index` counts its paragraphs.
    ThinkingSummary(Delta),
    /// The thinking itself, where the model gives it out.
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
    /// A request of Codex needs no answer any more (we answered, or the turn moved on).
    RequestResolved(RequestId),
    Warning(String),
    ModelRerouted {
        to: String,
    },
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

/// The params of every notification we use, in one struct: each names its own few fields.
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

fn notification(method: &str, params: Value) -> Option<Incoming> {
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
    // Named before the params are read, so that messages we skip cost nothing more.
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

/// The state of a turn, a tool call or a plan step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Pending,
    InProgress,
    Completed,
    Failed,
    Declined,
    Interrupted,
    #[default]
    Unknown,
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
    /// Is this the end of the turn `running`?
    pub fn ends(&self, running: &str) -> bool {
        same_turn(&self.id, running)
    }
}

/// Do two messages mean the same turn? An id we could not read, or do not know yet (empty), is
/// taken for it: a chat must never go on "working" for that, and a stop must not miss a command.
pub(super) fn same_turn(a: &str, b: &str) -> bool {
    a == b || a.is_empty() || b.is_empty()
}

/// One step of a turn. `id` is the call's id; asks and deltas name it.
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
        /// Set (`delivery: "async"`) when the message is a question to the user; the turn ends
        /// and the next user message is the answer.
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
    /// The model's own calls to start, message or wait for subagents.
    CollabAgentToolCall {
        id: String,
        #[serde(default, deserialize_with = "lenient")]
        tool: String,
        #[serde(default, deserialize_with = "lenient")]
        status: Status,
        #[serde(default, deserialize_with = "lenient")]
        prompt: Option<String>,
    },
    /// A subagent started or stopped; it is a thread of its own.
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
    ContextCompaction {},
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

/// What Codex thinks a shell command does.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CommandAction {
    #[serde(rename = "type", default, deserialize_with = "lenient")]
    pub kind: String,
    /// The command without its shell wrapper.
    #[serde(default, deserialize_with = "lenient")]
    pub command: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FileChange {
    #[serde(default, deserialize_with = "lenient")]
    pub path: String,
    #[serde(default, deserialize_with = "lenient")]
    pub kind: ChangeKind,
    /// Not lenient: the user decides on it.
    #[serde(default)]
    pub diff: Shown<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ChangeKind {
    Add,
    Delete,
    Update {
        /// Not lenient: with a target we cannot read, the change is [`ChangeKind::Unknown`].
        #[serde(default)]
        move_path: Option<String>,
    },
    #[default]
    #[serde(other)]
    Unknown,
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

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PlanStep {
    #[serde(rename = "step", default, deserialize_with = "lenient")]
    pub text: String,
    #[serde(default, deserialize_with = "lenient")]
    pub status: Status,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    #[serde(rename = "totalTokens", default, deserialize_with = "lenient")]
    pub total: u64,
    /// Includes the cached ones.
    #[serde(rename = "inputTokens", default, deserialize_with = "lenient")]
    pub input: u64,
    #[serde(rename = "cachedInputTokens", default, deserialize_with = "lenient")]
    pub cached_input: u64,
    /// Includes the thinking ones.
    #[serde(rename = "outputTokens", default, deserialize_with = "lenient")]
    pub output: u64,
    #[serde(
        rename = "reasoningOutputTokens",
        default,
        deserialize_with = "lenient"
    )]
    pub thinking: u64,
}

impl Tokens {
    pub fn since(self, base: Tokens) -> Tokens {
        Tokens {
            total: self.total.saturating_sub(base.total),
            input: self.input.saturating_sub(base.input),
            cached_input: self.cached_input.saturating_sub(base.cached_input),
            output: self.output.saturating_sub(base.output),
            thinking: self.thinking.saturating_sub(base.thinking),
        }
    }
}

/// The usage windows of one limit. An update may leave out what did not change.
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

/// Something Codex waits for. Nothing in this module answers one by itself.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerRequest {
    Command(CommandAsk),
    FileChange(FileAsk),
    Permissions(PermissionsAsk),
    UserInput(UserInputAsk),
    Elicitation(ElicitationAsk),
    /// A request we do not serve: a tool of the client's, a token refresh, an older protocol.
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
    /// Where it would run: `local` (recorded).
    #[serde(default)]
    pub environment_id: Shown<String>,
    /// Set when the ask is about reaching a host.
    #[serde(default)]
    pub network_approval_context: Shown<NetworkContext>,
    #[serde(default)]
    pub additional_permissions: Value,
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
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserInputAsk {
    pub thread_id: String,
    pub item_id: String,
    #[serde(default, deserialize_with = "lenient")]
    pub questions: Vec<InputQuestion>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InputQuestion {
    pub id: String,
    #[serde(default, deserialize_with = "lenient")]
    pub header: String,
    #[serde(default, deserialize_with = "lenient")]
    pub question: String,
    /// The user may also type an answer.
    #[serde(default, deserialize_with = "lenient")]
    pub is_other: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub is_secret: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub options: Vec<InputOption>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct InputOption {
    pub label: String,
    #[serde(default, deserialize_with = "lenient")]
    pub description: String,
}

/// An MCP server asks the user something through Codex.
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
    /// Free-form details, e.g. the tool call it is about.
    #[serde(default, rename = "_meta")]
    pub meta: Value,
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

    /// Does its form ask for nothing but a yes? A key we do not know could be a field.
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

/// What the user decided. Always for this one request: "always allow" is our own memory
/// (`docs/spec/DRIVERS.md` §4.3), so `acceptForSession` and the like are never sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Allow,
    Deny,
    /// Question id → chosen labels or typed text.
    Choices(BTreeMap<String, Vec<String>>),
}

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

    /// Can [`Answer::Allow`] be sent? Only if we can show what it allows. An MCP form with fields
    /// needs values we have no UI for; an ask about input for a running command has no field for
    /// that input. What an edit changes is not in its ask: `Session::answer` also checks that.
    pub fn can_allow(&self) -> bool {
        match self {
            Self::Command(a) => {
                let named = matches!(&a.command, Shown::Is(c) if !c.trim().is_empty())
                    || matches!(a.network_approval_context, Shown::Is(_));
                let new_command =
                    matches!(a.kind, Shown::Absent | Shown::Is(CommandAskKind::Command));
                let here = match &a.environment_id {
                    Shown::Absent => true,
                    Shown::Is(place) => place == "local",
                    Shown::Unreadable => false,
                };
                named
                    && new_command
                    && here
                    && a.command.readable()
                    && a.network_approval_context.readable()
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

    /// The `result` to send for `answer`; `None` if this request cannot take it.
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

/// What a thread may do without asking.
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

    /// The name of the same sandbox in a `SandboxPolicy` object.
    fn policy(self) -> &'static str {
        match self {
            Self::Auto => "workspaceWrite",
            Self::Bypass => "dangerFullAccess",
            Self::Aside => "readOnly",
        }
    }

    fn approval(self) -> &'static str {
        match self {
            Self::Auto => "on-request",
            Self::Bypass | Self::Aside => "never",
        }
    }

    /// The access a thread reports, so that a chat shows the real one. The user's Codex config
    /// can make a sandbox of the same type wider; that is not the access we name.
    fn of(opened: &Value) -> Option<Self> {
        (Self::ALL.into_iter()).find(|a| {
            opened["sandbox"]["type"] == a.policy()
                && (*a == Self::Bypass || !Self::widened(opened))
                && opened["approvalPolicy"] == a.approval()
                && opened["approvalsReviewer"] == REVIEWER
        })
    }

    /// Does the sandbox reach the network, or write outside the thread's folder?
    fn widened(opened: &Value) -> bool {
        let only_cwd = |roots: &Value| match roots {
            Value::Null => true,
            Value::Array(roots) => roots.iter().all(|r| *r == opened["cwd"]),
            _ => false,
        };
        let sandbox = &opened["sandbox"];
        let offline = matches!(sandbox["networkAccess"], Value::Null | Value::Bool(false));
        !(offline
            && only_cwd(&sandbox["writableRoots"])
            && only_cwd(&opened["runtimeWorkspaceRoots"]))
    }
}

/// The user decides, whatever their Codex config says (it can name a model as the reviewer).
const REVIEWER: &str = "user";

/// Settings of a thread, sent whenever one is opened so that nothing comes from a config by
/// accident.
#[derive(Debug, Clone)]
pub struct ThreadOptions {
    pub cwd: PathBuf,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub access: Access,
    /// More Codex config for this thread only (e.g. `mcp_servers`).
    pub config: Map<String, Value>,
}

/// Which conversation to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Open {
    New,
    Resume {
        thread_id: String,
    },
    /// A copy that ends after `last_turn_id` (`None`: the whole thread).
    Fork {
        thread_id: String,
        last_turn_id: Option<String>,
        /// Not saved by Codex.
        ephemeral: bool,
    },
}

impl Open {
    pub(super) fn request(&self, options: &ThreadOptions) -> (&'static str, Value) {
        let mut config = options.config.clone();
        if let Some(effort) = &options.effort {
            config.insert("model_reasoning_effort".into(), json!(effort));
        }
        let mut params = json!({
            "cwd": path_text(&options.cwd),
            "sandbox": options.access.sandbox(),
            "approvalPolicy": options.access.approval(),
            "approvalsReviewer": REVIEWER,
            "config": config,
        });
        if let Some(model) = &options.model {
            params["model"] = json!(model);
        }
        let method = match self {
            Self::New => "thread/start",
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
        if *self != Self::New {
            // Our database has the history; an ephemeral fork even refuses to send it.
            params["excludeTurns"] = json!(true);
        }
        (method, params)
    }
}

/// A thread as Codex opened it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub thread_id: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// `None`: a mix we did not ask for.
    pub access: Option<Access>,
}

impl Opened {
    pub(super) fn parse(result: &Value) -> Option<Self> {
        let text = |v: &Value| v.as_str().map(str::to_owned);
        Some(Self {
            thread_id: text(&result["thread"]["id"])?,
            model: text(&result["model"]),
            effort: text(&result["reasoningEffort"]),
            access: Access::of(result),
        })
    }
}

/// One part of a user message.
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
    Skill {
        name: String,
        path: PathBuf,
    },
}

/// A user message. `None` keeps the thread's setting; a value also holds for later turns.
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
            params["sandboxPolicy"] = json!({ "type": access.policy() });
            params["approvalPolicy"] = json!(access.approval());
            params["approvalsReviewer"] = json!(REVIEWER);
        }
        params
    }
}

/// A model of the account's list.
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
