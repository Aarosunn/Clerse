//! What a driver tells the daemon, in the same words for every CLI. A turn starts when its message
//! is sent, or with [`DriverEvent::Woken`].

use clerse_protocol::{
    Allow, EndReason, FilePatch, RuleSource, ShellStatus, TaskStatus, ToolKind, ToolStop,
    UsageWindow,
};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// The labels of the two limits that every CLI has.
pub(crate) const SESSION_LIMIT: &str = "Current session";
pub(crate) const WEEK_LIMIT: &str = "This week";

#[derive(Debug, PartialEq)]
pub(crate) enum DriverEvent {
    /// Can come again in every turn.
    Opened {
        session_id: String,
    },
    Model(String),
    TextStart,
    Text(String),
    Thinking(String),
    /// A piece of text or thinking is whole.
    BlockEnd,
    Compaction(Compacting),
    /// Tokens in the context window after the last call to the model.
    Filled(u64),
    /// The model writes the input of this call, of which `input` has what could be read. `None`:
    /// that call does not come. [`Self::ToolStart`] and the turn's end are the end of it too.
    ToolComing(Option<ToolStart>),
    ToolStart(ToolStart),
    /// [`Self::ToolEnd`] has what is kept of it.
    ToolOutput {
        id: String,
        text: String,
    },
    ToolEnd(ToolEnd),
    Ask(Ask),
    /// The CLI takes no answer to this ask any more. Not said of one that was answered.
    AskGone(AskId),
    /// The bridge said yes to this ask, and the CLI never heard it.
    YesNotSaid {
        ask: AskId,
        /// It was told no instead.
        told_no: bool,
        why: String,
    },
    Agent(AgentLine),
    Commands(CommandsLine),
    /// The CLI's list of steps, always whole.
    Plan(Vec<PlanStep>),
    Limits(Vec<UsageWindow>),
    /// `None`: the CLI has answered, but not with that.
    Context(Option<ContextNow>),
    /// The conversation can be forked here. The last one before a completed end counts.
    ResumeAt(String),
    /// Exactly one for each message sent, and for each [`Self::Woken`] outside a turn, unless the
    /// process ends first.
    TurnEnd(TurnEnd),
    /// The CLI has started a turn by itself, which becomes a reply. If a message of ours waits, it
    /// is told as the start of its turn and ends with [`Self::OwnTurn`].
    Woken(Woke),
    /// The CLI does something nobody sent for, and its driver cannot hold it.
    SelfTurn,
    /// A turn that the CLI had started by itself is over, or did not come though it was due.
    OwnTurn {
        cost: Option<f64>,
    },
    /// Something the CLI leaves running when a turn ends. Can come at any time.
    Background(BackgroundLine),
    /// For the log.
    Warning(String),
    /// What the user must know of the last reply, and what came too late for it.
    Notice(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Compacting {
    Began,
    /// Can come twice for one: the sizes with the second.
    Done {
        before: Option<u64>,
        after: Option<u64>,
    },
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Woke {
    Task {
        shell: bool,
        title: String,
        failed: bool,
    },
    Unknown,
}

#[derive(Debug, PartialEq)]
pub(crate) enum BackgroundLine {
    /// `shell`: its tool call, and the CLI's few words for it.
    Started {
        task: String,
        shell: Option<(String, String)>,
    },
    /// `ours`: the driver writes that file; whoever is told removes it when the task is over.
    Output {
        task: String,
        path: PathBuf,
        ours: bool,
    },
    /// Exactly one for each start, unless the process ends first.
    Ended {
        task: String,
        /// `Unknown`: the CLI only says that it is gone.
        status: ShellStatus,
        exit_code: Option<i32>,
        output: Option<PathBuf>,
    },
    /// It still runs, or may.
    NotEnded { task: String, why: String },
    /// It ended in the turn that runs, and the model knows.
    Told { task: String },
}

#[derive(Debug, PartialEq)]
pub(crate) struct ToolStart {
    pub id: String,
    pub name: String,
    pub kind: ToolKind,
    /// Has what the kind promises (PROTOCOL.md, "ToolKind").
    pub input: Value,
}

#[derive(Debug, PartialEq)]
pub(crate) struct ToolEnd {
    pub id: String,
    pub output: String,
    pub is_error: bool,
    /// `is_error` is true then.
    pub stopped: Option<ToolStop>,
    /// Empty if the edit was not made.
    pub files: Vec<FilePatch>,
}

/// One ask in this run of the daemon. Each CLI process numbers its own from the start, so two chats
/// could ask under the same id. A later one is greater.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct AskId(u64);

impl AskId {
    pub(crate) fn next() -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Self(LAST.fetch_add(1, Ordering::Relaxed) + 1)
    }
}

impl std::fmt::Display for AskId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct Ask {
    pub id: AskId,
    pub tool_id: Option<String>,
    /// The CLI's id of the agent that asks; `None`: the reply itself.
    pub agent: Option<String>,
    pub tool: String,
    pub kind: ToolKind,
    pub input: Value,
    /// What an edit would change, when `input` does not say it.
    pub files: Vec<FilePatch>,
    /// Where an edit moves files to, which `files` has no place for.
    pub moves_to: Vec<String>,
    /// What else an allow covers: the user sees every line.
    pub details: Vec<String>,
    pub description: Option<String>,
    pub reason: Option<String>,
    /// As in [`clerse_protocol::PermissionRequest`].
    pub ask_rule: Option<RuleSource>,
    pub allow: Allow,
}

/// How a line of [`Ask::details`] begins that says how far an "always" reaches. None with a CLI's
/// or a model's words begins so.
pub(crate) const ALWAYS_COVERS: &str = "\"always\" covers ";

impl Ask {
    /// No rule answers it and none is made from it, and its card says nothing of one.
    pub(crate) fn without_rules(&mut self) {
        if self.allow == Allow::Always {
            self.allow = Allow::Once;
            self.details.retain(|line| !line.starts_with(ALWAYS_COVERS));
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct PlanStep {
    pub text: String,
    pub status: TaskStatus,
}

#[derive(Debug, PartialEq)]
pub(crate) struct ContextNow {
    pub used: u64,
    pub max: u64,
    pub raw: Value,
}

#[derive(Debug, PartialEq)]
pub(crate) struct TurnEnd {
    pub end: End,
    /// Of a failed turn: its error.
    pub text: String,
    pub session_id: Option<String>,
    /// In Claude's words.
    pub usage: Value,
    /// Tool calls the CLI itself refused.
    pub denied: usize,
    /// By the CLI's own count.
    pub cost_turn: Option<f64>,
    pub cost_session: Option<f64>,
    /// A [`DriverEvent::Context`] for this turn is still to come.
    pub context_follows: bool,
    /// The CLI never got the message.
    pub unsent: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) enum End {
    Completed,
    Interrupted,
    Failed {
        reason: EndReason,
        api_status: Option<u16>,
        message: String,
    },
    /// The conversation to go on with is gone, and nothing was said or done yet.
    SessionGone,
}

#[derive(Debug, PartialEq)]
pub(crate) enum CommandsLine {
    /// All names.
    Names {
        commands: Vec<String>,
        skills: Vec<String>,
        /// Those that work in a terminal only.
        terminal: Vec<String>,
    },
    About(Vec<CommandMeta>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommandMeta {
    pub name: String,
    pub description: Option<String>,
    pub argument_hint: Option<String>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum AgentLine {
    Started(TaskStartedLine),
    Progress(TaskProgressLine),
    Updated {
        task_id: String,
        status: Option<String>,
    },
    Notification(TaskNotificationLine),
    ToolUse(Box<SubagentToolUseLine>),
    ToolResult(SubagentToolResultLine),
    /// What the agent of the tool call `call` was told, or says itself.
    Said {
        call: String,
        said: Said,
    },
    Result(SubagentResultLine),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Said {
    /// The task it was given, word for word.
    Prompt(String),
    TextStart,
    Text(String),
    Thinking(String),
    BlockEnd,
    ToolOutput {
        id: String,
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SubagentToolUseLine {
    pub parent_tool_use_id: String,
    pub tool_use_id: String,
    pub name: String,
    pub kind: ToolKind,
    pub input: Value,
    pub model: Option<String>,
    pub agent_id: Option<String>,
    pub subagent_type: Option<String>,
    pub task_description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SubagentToolResultLine {
    pub parent_tool_use_id: String,
    pub tool_use_id: String,
    pub content: String,
    pub is_error: bool,
    pub stopped: Option<ToolStop>,
    pub files: Vec<FilePatch>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TaskStartedLine {
    pub task_id: Option<String>,
    pub tool_use_id: Option<String>,
    pub description: Option<String>,
    pub subagent_type: Option<String>,
    pub task_type: Option<String>,
    /// It works on beside the reply, and after it.
    pub background: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TaskProgressLine {
    pub task_id: Option<String>,
    pub tool_use_id: Option<String>,
    pub description: Option<String>,
    pub subagent_type: Option<String>,
    pub tool_uses: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TaskNotificationLine {
    pub task_id: Option<String>,
    pub tool_use_id: Option<String>,
    pub status: Option<String>,
    pub tool_uses: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SubagentResultLine {
    pub tool_use_id: String,
    pub agent_id: Option<String>,
    pub agent_type: Option<String>,
    pub status: Option<String>,
    pub resolved_model: Option<String>,
    pub total_tool_use_count: Option<u32>,
}
