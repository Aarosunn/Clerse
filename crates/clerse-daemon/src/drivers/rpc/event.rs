//! What a driver tells the daemon, and what the user can answer, in the shape of
//! `docs/spec/DRIVERS.md` §3. The same for every agent.
//!
//! Some of these types also read an agent's JSON, where its shape is the same.

use super::AskNumber;
use super::message::lenient;
use clerse_protocol::{EndReason, FilePatch, PatchHunk, ToolKind, ToolStop};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Tool output kept per call.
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
    /// More that a command left running wrote.
    LeftOutput {
        id: String,
        text: String,
    },
    /// A command left running is over.
    LeftEnded {
        id: String,
        outcome: ToolOutcome,
        exit_code: Option<i64>,
        /// All it wrote, if the agent says that at the end.
        output: String,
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
    /// The agent answers with this model from now on. Mostly nobody asked for it.
    Model(String),
    /// The agent runs in this mode from now on, in its own word. It can allow more than the mode
    /// that was asked for.
    Mode(String),
    /// The agent may do something else from now on than was asked for; in words, what. The chat must
    /// not go on.
    OtherRights(Vec<String>),
    /// Always the whole list.
    Commands(Vec<SlashCommand>),
    /// The agent works although nobody sent a message, e.g. because a background task ended. In place
    /// of a [`Event::TurnStart`], once until the next turn. What it does and says then is reported
    /// as in any turn, or not at all: the driver says which.
    SelfTurn,
    Warning(String),
    /// The agent could not end the commands of a stopped turn alone: it ended so many others too.
    OthersEnded(usize),
    /// The turn goes on: the agent tries the request again by itself.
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
            ToolOutcome::Unknown => (Some("ended; not known whether it worked"), false),
            ToolOutcome::Stopped => (None, true), // [`Self::stopped`] says so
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
    /// The user said no.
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
    /// For the session's `answer`.
    pub id: AskNumber,
    /// The tool call it is about, if any. One call can ask more than once.
    pub tool_id: Option<String>,
    /// `false`: only "deny" may be offered (or, for a question, its answers). Also when we cannot
    /// show all that would be allowed.
    pub can_allow: bool,
    pub what: AskKind,
    /// What the agent sent about it that `what` does not hold, as it wrote it (`null`: nothing).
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

impl FailureKind {
    /// The reason in the words a client knows.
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

/// What an ask wants to do to one file. Not the protocol's [`FilePatch`]: that one cannot tell "no
/// change" from a change we cannot show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskedPatch {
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
        /// Not lenient: with a target we cannot read, the change is [`ChangeKind::Unknown`].
        #[serde(default)]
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

/// Token counts as `NodeContent.usage` has them, in Claude's words: there the input is
/// without its cached part.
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
    /// More than one option can be chosen.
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

/// What the user decided. Always for this one request: "always allow" is our own memory
/// (`docs/spec/DRIVERS.md` §4.3), so `acceptForSession` and the like are never sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Allow,
    Deny,
    /// Question id → chosen labels or typed text.
    Choices(BTreeMap<String, Vec<String>>),
}
