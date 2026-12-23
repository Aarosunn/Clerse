//! What a driver tells the daemon while a CLI works, in the same words for every CLI.
//!
//! "In a turn" starts when a message is sent, not when the CLI says that a turn began, or with
//! [`DriverEvent::Woken`]. What a CLI does outside a turn is only [`DriverEvent::OwnTurn`] or
//! [`DriverEvent::SelfTurn`]: its text, tools and asks belong to no node.

use clerse_protocol::{
    Allow, EndReason, FilePatch, RuleSource, ShellStatus, TaskStatus, ToolKind, ToolStop,
    UsageWindow,
};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// No catch-all where these are read: a new one must be decided about everywhere.
#[derive(Debug, PartialEq)]
pub(crate) enum DriverEvent {
    /// The CLI's id of the conversation. Can come again in every turn.
    Opened {
        session_id: String,
    },
    /// The model that answers; the driver has decided which of the CLI's lines counts.
    Model(String),
    /// A new piece of text begins.
    TextStart,
    Text(String),
    Thinking(String),
    /// A piece of text or thinking is whole (a moment to save). Also ends an open thought.
    BlockEnd,
    /// The CLI summarises the chat to make room, or has.
    Compaction(Compacting),
    /// So many tokens fill the context window after the last call to the model.
    Filled(u64),
    ToolStart(ToolStart),
    /// A piece of a running call's output. [`Self::ToolEnd`] has what is kept of it.
    ToolOutput {
        id: String,
        text: String,
    },
    ToolEnd(ToolEnd),
    /// The CLI waits for the user's decision.
    Ask(Ask),
    /// The CLI takes no answer to this ask any more. Not said of an ask that was answered: a yes it
    /// did not hear is [`Self::YesNotSaid`].
    AskGone(AskId),
    /// The bridge said yes to this ask, and the CLI never heard it.
    YesNotSaid {
        ask: AskId,
        /// It was told no instead. Else it took the ask back, or asks something else by now.
        told_no: bool,
        why: String,
    },
    /// Something about an agent the reply started.
    Agent(AgentLine),
    Commands(CommandsLine),
    /// The CLI's list of steps: always the whole list, and empty when it has none any more.
    Plan(Vec<PlanStep>),
    /// The account's usage windows that this report names.
    Limits(Vec<UsageWindow>),
    /// How full the context window is. `None`: the CLI has answered, but not with that.
    Context(Option<ContextNow>),
    /// The conversation can be forked here. The last one before a completed end counts.
    ResumeAt(String),
    /// Exactly one for each message sent, and for each [`Self::Woken`] outside a turn, unless the
    /// process ends first.
    TurnEnd(TurnEnd),
    /// The CLI has started a turn by itself that must not be interrupted: what follows is that turn,
    /// a reply like any other. In a turn of ours that the CLI has not begun with, it is told as the
    /// start of that one and ends with [`Self::OwnTurn`].
    Woken(Woke),
    /// The CLI does something nobody sent for, and its driver cannot hold it.
    SelfTurn,
    /// The CLI had started a turn by itself, and its driver has ended it; or there was nothing in it, or it
    /// did not come though it was due. What it cost, if known.
    OwnTurn {
        cost: Option<f64>,
    },
    /// Something the CLI leaves running when a turn ends. Can come at any time.
    Background(BackgroundLine),
    /// A word of the CLI, or of its driver, that is no part of the reply: for the log.
    Warning(String),
    /// What the user must know of the last reply, and what came too late for it.
    Notice(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Compacting {
    Began,
    /// The model goes on from a summary. Can come twice for one: the sizes with the second.
    Done {
        before: Option<u64>,
        after: Option<u64>,
    },
    Failed,
}

/// What made the CLI start a turn by itself.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Woke {
    /// This task in the background ended.
    Task {
        /// It is a command, not an agent.
        shell: bool,
        /// The CLI's few words for it.
        title: String,
        failed: bool,
    },
    Unknown,
}

/// What is said of a task in the background, by the CLI's id for it.
#[derive(Debug, PartialEq)]
pub(crate) enum BackgroundLine {
    /// `shell`: it is a command; its tool call, and the CLI's few words for it.
    Started {
        task: String,
        shell: Option<(String, String)>,
    },
    /// Where its output goes. `ours`: the driver writes that file for a CLI that has none; whoever
    /// is told removes it when the task is over.
    Output {
        task: String,
        path: PathBuf,
        ours: bool,
    },
    /// Exactly one for each start, unless the process ends first.
    Ended {
        task: String,
        /// `Done`, `Failed` or `Stopped`; `Unknown` if the CLI only says that it is gone.
        status: ShellStatus,
        exit_code: Option<i32>,
        output: Option<PathBuf>,
    },
    /// The user wanted it ended, and the CLI could not: it still runs, or may.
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
    /// A Stop ended it, not the call itself. `is_error` is true then.
    pub stopped: Option<ToolStop>,
    /// What an edit has changed. Empty if it was not made.
    pub files: Vec<FilePatch>,
}

/// Names one ask in this run of the daemon. Ours, because each CLI process numbers its own from the
/// start: two chats could ask under the same id. The driver alone knows which of the CLI's it is.
/// A later ask is greater.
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
    /// The tool call it is about, if any.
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
    /// What else an allow covers, one line each: the user sees every one of them.
    pub details: Vec<String>,
    pub description: Option<String>,
    pub reason: Option<String>,
    /// As in [`clerse_protocol::PermissionRequest`].
    pub ask_rule: Option<RuleSource>,
    /// What the CLI takes for an answer.
    pub allow: Allow,
}

/// How a line of [`Ask::details`] begins that says how far an "always" reaches. No line that has a
/// CLI's or a model's words begins with them.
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
    /// The whole answer, for the details it may hold.
    pub raw: Value,
}

#[derive(Debug, PartialEq)]
pub(crate) struct TurnEnd {
    pub end: End,
    /// The CLI's final text (of a failed turn: its error).
    pub text: String,
    pub session_id: Option<String>,
    /// Token counts, in Claude's words.
    pub usage: Value,
    /// Tool calls the CLI itself refused.
    pub denied: usize,
    /// What this turn cost, by the CLI's own count.
    pub cost_turn: Option<f64>,
    /// What the session has cost so far.
    pub cost_session: Option<f64>,
    /// A [`DriverEvent::Context`] for this turn is still to come.
    pub context_follows: bool,
    /// The CLI never got the message. What was told before this is of turns of its own.
    pub unsent: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) enum End {
    Completed,
    /// By `Session::interrupt`: what was said and done until then has been told.
    Interrupted,
    Failed {
        reason: EndReason,
        api_status: Option<u16>,
        message: String,
    },
    /// The conversation to go on with is gone, and nothing was said or done yet: the same message
    /// can be sent to a new one.
    SessionGone,
}

/// The slash commands a CLI has.
#[derive(Debug, PartialEq)]
pub(crate) enum CommandsLine {
    /// All names, without a word about them.
    Names {
        commands: Vec<String>,
        /// Those that are skills.
        skills: Vec<String>,
        /// Those that work in a terminal only.
        terminal: Vec<String>,
    },
    /// What some of them do.
    About(Vec<CommandMeta>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommandMeta {
    pub name: String,
    pub description: Option<String>,
    pub argument_hint: Option<String>,
}

/// What a CLI says about the agents a reply started. The one place with Claude's shape: its lines,
/// as plain data.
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

/// An agent's own words. As for a reply, a whole message is a start, its text and an end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Said {
    /// The task it was given, word for word.
    Prompt(String),
    TextStart,
    Text(String),
    Thinking(String),
    BlockEnd,
    /// A piece of a running call's output.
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
    /// As [`ToolEnd::stopped`].
    pub stopped: Option<ToolStop>,
    /// As [`ToolEnd::files`].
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
