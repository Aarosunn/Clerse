//! What a driver tells the daemon, and what the user can answer, in the shape of
//! `docs/spec/DRIVERS.md` §3. The same for every agent.
//!
//! Some of these types also read an agent's JSON, where its shape is the same.

use super::AskNumber;
use super::message::lenient;
use clerse_protocol::PatchHunk;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// Tool output kept per call (the same limit as the Claude driver's).
pub const MAX_OUTPUT_BYTES: usize = 4096;
/// Above this, one tool call's hunks are not kept (the same limit as the Claude driver's).
pub const MAX_PATCH_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    TurnStart {
        turn_id: String,
    },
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
    Ask(Ask),
    /// The ask needs no answer any more. Also follows our own answer.
    AskGone(AskId),
    /// Always the whole list.
    Plan(Vec<PlanStep>),
    Context {
        used: u64,
        max: Option<u64>,
    },
    /// The conversation was compacted.
    Compacted,
    /// The agent answers with this model from now on. Mostly nobody asked for it.
    Model(String),
    /// The agent runs in this mode from now on, in its own word: we changed it, or it did by
    /// itself. It can allow more than the mode that was asked for, so check it.
    Mode(String),
    /// Always the whole list.
    Commands(Vec<SlashCommand>),
    /// The agent works although nobody sent a message, e.g. because a background task ended. Said
    /// once until the next turn; what it does and says then is not reported.
    SelfTurn,
    Warning(String),
    /// The turn goes on: the agent tries the request again by itself.
    Retrying(Failure),
    /// A subagent works. Can come again for the same one: its parent wrote to it. After a chat was
    /// reopened, a child's events can also come without it.
    ChildStart {
        child_id: String,
        name: String,
        model: Option<String>,
    },
    ChildEnd {
        child_id: String,
        interrupted: bool,
    },
    Child {
        child_id: String,
        event: Box<Event>,
    },
    /// The conversation can be forked after this turn.
    ResumeAt(String),
    TurnEnd {
        end: TurnEnd,
        /// Of this turn alone; `None` if the agent sent no count.
        tokens: Option<Tokens>,
        duration_ms: Option<i64>,
    },
}

/// A command of the agent that the user can send as text, without its `/`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SlashCommand {
    pub name: String,
    #[serde(default, deserialize_with = "lenient")]
    pub description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    Command,
    Edit,
    Read,
    Search,
    Web,
    Agent,
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolStart {
    pub id: String,
    pub kind: ToolKind,
    pub name: String,
    pub input: Value,
    /// An edit's files.
    pub files: Vec<FilePatch>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolEnd {
    pub id: String,
    pub outcome: ToolOutcome,
    pub output: String,
    pub exit_code: Option<i64>,
    /// An edit's files, as they were in the end.
    pub files: Vec<FilePatch>,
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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AskId {
    /// Answered through `Connection::answer`.
    Request(AskNumber),
    /// A question in a message: the user's next message is the answer.
    Message(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub id: AskId,
    /// The tool call it is about, if any. One call can ask more than once.
    pub tool_id: Option<String>,
    /// `false`: only "deny" may be offered (or, for a question, its answers). Also when we cannot
    /// show all that would be allowed.
    pub can_allow: bool,
    pub what: AskKind,
    /// All the agent sent about it, as it wrote it, where `what` does not hold it all (`null`: it
    /// does).
    pub details: Value,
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
        /// More rights the command wants, as the agent wrote them (`null`: none).
        permissions: Value,
    },
    Edit {
        /// Empty: the agent did not say what it wants to change.
        files: Vec<FilePatch>,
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
        /// Details as the server or the agent wrote them, e.g. a tool's arguments (`null`: none).
        meta: Value,
    },
    /// Use a tool that is none of the above.
    Tool {
        kind: ToolKind,
        name: String,
        input: Value,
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

/// What one tool call does to one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePatch {
    pub path: String,
    pub kind: ChangeKind,
    /// `None`: the diff could not be read or is too large, so it must not be shown as "no change".
    pub hunks: Option<Vec<PatchHunk>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ChangeKind {
    Add,
    Delete,
    Update {
        #[serde(default, deserialize_with = "lenient")]
        move_path: Option<String>,
    },
    #[default]
    #[serde(other)]
    Unknown,
}

/// The state of a turn, a tool call or a plan step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Pending,
    /// ACP writes it with an underscore.
    #[serde(alias = "in_progress")]
    InProgress,
    Completed,
    Failed,
    Declined,
    Interrupted,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PlanStep {
    #[serde(rename = "step", default, deserialize_with = "lenient")]
    pub text: String,
    #[serde(default, deserialize_with = "lenient")]
    pub status: Status,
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
    /// More than one option can be chosen.
    #[serde(default, deserialize_with = "lenient")]
    pub multiple: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub options: Vec<InputOption>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct InputOption {
    pub label: String,
    #[serde(default, deserialize_with = "lenient")]
    pub description: String,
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
