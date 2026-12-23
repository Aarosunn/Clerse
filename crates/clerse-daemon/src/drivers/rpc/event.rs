//! What the driver of a JSON-RPC agent says, and what the user can answer. Some of these types also
//! read an agent's JSON.

use super::AskNumber;
use super::message::lenient;
use clerse_protocol::{EndReason, FilePatch, PatchHunk, ToolKind, ToolStop};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub const MAX_OUTPUT_BYTES: usize = 4096;
pub const MAX_PATCH_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    TurnStart {
        turn_id: String,
    },
    /// The text before it is complete.
    TextStart,
    Text(String),
    Thinking(String),
    /// A message or a thought is whole.
    BlockEnd,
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
    /// The command of this call goes on after its turn. Comes after the call's [`Event::ToolEnd`].
    LeftRunning {
        id: String,
        command: String,
        /// The end of what it wrote so far.
        output: String,
    },
    LeftOutput {
        id: String,
        text: String,
    },
    LeftEnded {
        id: String,
        outcome: ToolOutcome,
        exit_code: Option<i64>,
        /// All it wrote, if the agent says that at the end.
        output: String,
    },
    Ask(Ask),
    /// Also follows our own answer.
    AskGone(AskNumber),
    /// Always the whole list.
    Plan(Vec<PlanStep>),
    Context {
        used: u64,
        max: Option<u64>,
    },
    /// From now on. Mostly nobody asked for it.
    Model(String),
    /// In its own word. It can allow more than the mode that was asked for.
    Mode(String),
    /// The agent may do something else from now on than was asked for; in words, what.
    OtherRights(Vec<String>),
    Commands(Vec<SlashCommand>),
    /// The agent works although nobody sent a message. In place of a [`Event::TurnStart`], once
    /// until the next turn.
    SelfTurn,
    Warning(String),
    /// The agent tries the request again by itself.
    /// The agent could not end the commands of a stopped turn alone: it ended so many others too.
    OthersEnded(usize),
    Retrying(Failure),
    /// `child_id`: of its `agent` call; after a chat was reopened there may be no such call.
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

/// Without its `/`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SlashCommand {
    pub name: String,
    #[serde(default, deserialize_with = "lenient")]
    pub description: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolStart {
    pub id: String,
    pub kind: ToolKind,
    pub name: String,
    /// Has what the kind promises (PROTOCOL.md, "ToolKind").
    pub input: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolEnd {
    pub id: String,
    pub outcome: ToolOutcome,
    pub output: String,
    pub exit_code: Option<i64>,
    /// Empty if the edit was not made.
    pub files: Vec<FilePatch>,
}

impl ToolEnd {
    /// The text a chat shows, and whether that is an error.
    pub fn result(&self) -> (String, bool) {
        let code = self.exit_code.filter(|code| *code != 0);
        let (says, is_error) = match self.outcome {
            ToolOutcome::Done => (None, false),
            ToolOutcome::Failed if code.is_none() && self.output.is_empty() => {
                (Some("failed"), true)
            }
            ToolOutcome::Failed => (None, true),
            ToolOutcome::Declined => (Some("declined"), true),
            ToolOutcome::Stopped => (None, true),
            ToolOutcome::Unknown => (Some("ended; not known whether it worked"), false),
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

    pub fn stopped(&self) -> Option<ToolStop> {
        (self.outcome == ToolOutcome::Stopped).then_some(ToolStop::DuringRun)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolOutcome {
    Done,
    Failed,
    Declined,
    /// It is over, and the agent said how in a word that we do not know.
    Unknown,
    /// The turn ended first.
    Stopped,
    /// The turn is over and the command still runs.
    Background,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub id: AskNumber,
    /// One call can ask more than once.
    pub tool_id: Option<String>,
    /// `false`: only "deny" may be offered (or, for a question, its answers). Also when we cannot
    /// show all that would be allowed.
    pub can_allow: bool,
    pub what: AskKind,
    /// What the agent sent about it that `what` does not hold (`null`: nothing).
    pub details: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AskKind {
    Command {
        /// Not a new command: input for one that is running.
        input: bool,
        command: Option<String>,
        cwd: Option<String>,
        reason: Option<String>,
        /// `protocol://host` when it is about reaching a host.
        network: Option<String>,
        /// As the agent wrote them (`null`: none).
        permissions: Value,
    },
    Edit {
        /// Empty: the agent did not say what it wants to change.
        files: Vec<AskedPatch>,
        reason: Option<String>,
        /// Allowing also opens this folder for writing until the session ends.
        grant_root: Option<String>,
    },
    /// For the rest of the turn.
    Permissions {
        permissions: Value,
        cwd: Option<String>,
        reason: Option<String>,
    },
    Server {
        server: String,
        message: String,
        url: Option<String>,
        /// As the server or the agent wrote them, e.g. a tool's arguments (`null`: none).
        meta: Value,
    },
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
    /// Trying again later helps.
    Overloaded,
    ContextFull,
    SignedOut,
    ModelNotFound,
    Connection,
    Policy,
    Sandbox,
    Other,
}

impl FailureKind {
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

/// Not the protocol's [`FilePatch`]: that one cannot tell "no change" from a change we cannot show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskedPatch {
    pub path: String,
    pub kind: ChangeKind,
    /// `None`: it could not be read or is too large, so it must not be shown as "no change".
    pub hunks: Option<Vec<PatchHunk>>,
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

/// In Claude's words: there the input is without its cached part.
pub fn usage(tokens: Tokens) -> Value {
    json!({
        "input_tokens": tokens.input.saturating_sub(tokens.cached_input),
        "cache_read_input_tokens": tokens.cached_input,
        "output_tokens": tokens.output,
    })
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
    /// The answer must not be kept. Also when we cannot read this.
    #[serde(default, deserialize_with = "unless_false")]
    pub is_secret: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub multiple: bool,
    /// It can be left without an answer. Only Antigravity's forms say so.
    #[serde(skip)]
    pub optional: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub options: Vec<InputOption>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// A flag that asks for more care: on, unless it says that it is off.
fn unless_false<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(!matches!(
        Value::deserialize(d)?,
        Value::Null | Value::Bool(false)
    ))
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct InputOption {
    pub label: String,
    #[serde(default, deserialize_with = "lenient")]
    pub description: String,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// Always for this one request: `acceptForSession` and the like are never sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Allow,
    Deny,
    /// Question id → chosen labels or typed text.
    Choices(BTreeMap<String, Vec<String>>),
}
