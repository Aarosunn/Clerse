use super::AskNumber;
use super::message::lenient;
use clerse_protocol::{EndReason, FilePatch, PatchHunk, ToolKind, ToolStop};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub(crate) const MAX_OUTPUT_BYTES: usize = 4096;
pub(crate) const MAX_WHOLE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Event {
    TurnStart {
        turn_id: String,
    },
    TextStart,
    Text(String),
    Thinking(String),
    BlockEnd,
    ToolStart(ToolStart),
    ToolOutput {
        id: String,
        text: String,
    },
    ToolEnd(ToolEnd),
    StillRunning {
        ids: Vec<String>,
    },
    LeftRunning {
        id: String,
        command: String,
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
        output: String,
    },
    Ask(Ask),
    AskGone(AskNumber),
    Plan(Vec<PlanStep>),
    Context {
        used: u64,
        max: Option<u64>,
    },
    Model(String),
    Mode(String),
    OtherRights(Vec<String>),
    Commands(Vec<SlashCommand>),
    SelfTurn,
    Warning(Option<FailureKind>),
    OthersEnded(usize),
    Retrying(FailureKind),
    Child {
        child_id: String,
        event: Box<Event>,
    },
    ResumeAt(String),
    TurnEnd {
        end: TurnEnd,
        tokens: Option<Tokens>,
        duration_ms: Option<i64>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct SlashCommand {
    pub name: String,
    #[serde(default, deserialize_with = "lenient")]
    pub description: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ToolStart {
    pub id: String,
    pub kind: ToolKind,
    pub name: String,
    pub input: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ToolEnd {
    pub id: String,
    pub outcome: ToolOutcome,
    pub output: String,
    pub whole: Option<String>,
    pub exit_code: Option<i64>,
    pub files: Vec<FilePatch>,
}

impl ToolEnd {
    pub(crate) fn result(&self) -> (String, bool) {
        self.told(&self.output)
    }

    pub(crate) fn whole_result(&self) -> Option<String> {
        self.whole.as_ref().map(|whole| self.told(whole).0)
    }

    fn told(&self, output: &str) -> (String, bool) {
        let code = self.exit_code.filter(|code| *code != 0);
        let (says, is_error) = match self.outcome {
            ToolOutcome::Done => (None, false),
            ToolOutcome::Failed if code.is_none() && output.is_empty() => (Some("failed"), true),
            ToolOutcome::Failed => (None, true),
            ToolOutcome::Declined => (Some("declined"), true),
            ToolOutcome::Unknown => (Some("ended; not known whether it worked"), false),
            ToolOutcome::Stopped => (None, true),
            ToolOutcome::Background => (Some("still running in the background"), false),
        };
        let parts = [
            says.map(str::to_owned),
            code.map(|code| format!("exit code {code}")),
            Some(output.to_owned()).filter(|output| !output.is_empty()),
        ];
        let parts: Vec<_> = parts.into_iter().flatten().collect();
        (parts.join("\n"), is_error)
    }

    pub(crate) fn stopped(&self) -> Option<ToolStop> {
        (self.outcome == ToolOutcome::Stopped).then_some(ToolStop::DuringRun)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolOutcome {
    Done,
    Failed,
    Declined,
    Unknown,
    Stopped,
    Background,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Ask {
    pub id: AskNumber,
    pub tool_id: Option<String>,
    pub can_allow: bool,
    pub what: AskKind,
    pub details: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum AskKind {
    Command {
        input: bool,
        command: Option<String>,
        cwd: Option<String>,
        reason: Option<String>,
        network: Option<String>,
        permissions: Value,
    },
    Edit {
        files: Vec<AskedPatch>,
        reason: Option<String>,
        grant_root: Option<String>,
    },
    Permissions {
        permissions: Value,
        cwd: Option<String>,
        reason: Option<String>,
    },
    Server {
        server: String,
        message: String,
        url: Option<String>,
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
pub(crate) enum TurnEnd {
    Completed,
    Interrupted,
    Failed(Failure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failure {
    pub kind: FailureKind,
    pub message: Why,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Why {
    Ours(&'static str),
    Theirs(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailureKind {
    UsageLimit,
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
    pub(crate) fn end_reason(self) -> EndReason {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AskedPatch {
    pub path: String,
    pub kind: ChangeKind,
    pub hunks: Option<Vec<PatchHunk>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum ChangeKind {
    Add,
    Delete,
    Update {
        #[serde(default)]
        move_path: Option<String>,
    },
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Status {
    Pending,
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
pub(crate) struct PlanStep {
    #[serde(rename = "step", default, deserialize_with = "lenient")]
    pub text: String,
    #[serde(default, deserialize_with = "lenient")]
    pub status: Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Tokens {
    #[serde(rename = "totalTokens", default, deserialize_with = "lenient")]
    pub total: u64,
    #[serde(rename = "inputTokens", default, deserialize_with = "lenient")]
    pub input: u64,
    #[serde(rename = "cachedInputTokens", default, deserialize_with = "lenient")]
    pub cached_input: u64,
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
    pub(crate) fn since(self, base: Tokens) -> Tokens {
        Tokens {
            total: self.total.saturating_sub(base.total),
            input: self.input.saturating_sub(base.input),
            cached_input: self.cached_input.saturating_sub(base.cached_input),
            output: self.output.saturating_sub(base.output),
            thinking: self.thinking.saturating_sub(base.thinking),
        }
    }
}

pub(crate) fn usage(tokens: Tokens) -> Value {
    json!({
        "input_tokens": tokens.input.saturating_sub(tokens.cached_input),
        "cache_read_input_tokens": tokens.cached_input,
        "output_tokens": tokens.output,
    })
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InputQuestion {
    pub id: String,
    #[serde(default, deserialize_with = "lenient")]
    pub header: String,
    #[serde(default, deserialize_with = "lenient")]
    pub question: String,
    #[serde(default, deserialize_with = "lenient")]
    pub is_other: bool,
    #[serde(default, deserialize_with = "unless_false")]
    pub is_secret: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub multiple: bool,
    #[serde(skip)]
    pub optional: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub options: Vec<InputOption>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

fn unless_false<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(!matches!(
        Value::deserialize(d)?,
        Value::Null | Value::Bool(false)
    ))
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct InputOption {
    pub label: String,
    #[serde(default, deserialize_with = "lenient")]
    pub description: String,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Answer {
    Allow,
    Deny,
    Choices(BTreeMap<String, Vec<String>>),
}
