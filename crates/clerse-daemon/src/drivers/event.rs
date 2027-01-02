use super::failure_for_log;
use clerse_protocol::{
    Allow, AttachmentInput, EndReason, FilePatch, RuleSource, ShellStatus, TaskStatus, ToolKind,
    ToolStop, UsageWindow,
};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) const SESSION_LIMIT: &str = "Current session";
pub(crate) const WEEK_LIMIT: &str = "This week";

#[derive(Debug, PartialEq)]
pub(crate) enum DriverEvent {
    Opened {
        session_id: String,
    },
    Model(String),
    TextStart,
    Text(String),
    Thinking(String),
    BlockEnd,
    Compaction(Compacting),
    Filled(u64),
    ToolComing(Option<ToolStart>),
    ToolStart(ToolStart),
    ToolOutput {
        id: String,
        text: String,
    },
    ToolEnd(ToolEnd),
    Ask(Ask),
    AskGone(AskId),
    PhoneAnswered(AskId),
    YesNotSaid {
        ask: AskId,
        told_no: bool,
        why: String,
    },
    Agent(AgentLine),
    Commands(CommandsLine),
    Plan(Vec<PlanStep>),
    Limits(Vec<UsageWindow>),
    Context(Option<ContextNow>),
    ResumeAt(String),
    TurnEnd(TurnEnd),
    Woken(Woke),
    SelfTurn,
    OwnTurn {
        cost: Option<f64>,
    },
    Background(BackgroundLine),
    Warning(String),
    Notice(String),
}

impl DriverEvent {
    pub(crate) fn is_report(&self) -> bool {
        matches!(self, Self::Woken(woke) if !matches!(woke, Woke::Phone(_)))
    }

    pub(crate) fn outlives_the_process(&self) -> bool {
        matches!(self, Self::YesNotSaid { .. } | Self::PhoneAnswered(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Compacting {
    Began,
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
    Phone(FromPhone),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FromPhone {
    pub ids: Vec<String>,
    pub session: Option<String>,
    pub text: Option<String>,
    pub files: Vec<AttachmentInput>,
}

impl FromPhone {
    pub(crate) const NOT_READ: &str = "Message from your phone (Clerse could not read its text)";

    pub(crate) fn words(&self) -> &str {
        self.text.as_deref().unwrap_or(Self::NOT_READ)
    }

    pub(crate) fn quoted(&self) -> String {
        let quoted = format!("From your phone:\n{}", self.words());
        let pictures = match self.files.len() {
            0 => String::new(),
            1 => "[1 picture]".into(),
            n => format!("[{n} pictures]"),
        };
        let lines = quoted.lines().chain(pictures.lines());
        lines
            .map(|line| format!("> {line}"))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Woke {
    pub(crate) fn words(&self) -> String {
        match self {
            Woke::Task {
                shell,
                title,
                failed,
            } => {
                let what = if *shell { "Command" } else { "Agent" };
                let end = if *failed { "failed" } else { "finished" };
                format!("{what} \u{201c}{title}\u{201d} {end}")
            }
            Woke::Unknown => "Claude went on by itself".into(),
            Woke::Phone(message) => message.words().to_owned(),
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum BackgroundLine {
    Started {
        task: String,
        shell: Option<(String, String)>,
    },
    Output {
        task: String,
        path: PathBuf,
        ours: bool,
    },
    Ended {
        task: String,
        status: ShellStatus,
        exit_code: Option<i32>,
        output: Option<PathBuf>,
    },
    NotEnded {
        task: String,
        why: String,
    },
    Told {
        task: String,
    },
}

#[derive(Debug, PartialEq)]
pub(crate) struct ToolStart {
    pub id: String,
    pub name: String,
    pub kind: ToolKind,
    pub input: Value,
}

#[derive(Debug, PartialEq)]
pub(crate) struct ToolEnd {
    pub id: String,
    pub output: String,
    pub whole: Option<String>,
    pub is_error: bool,
    pub stopped: Option<ToolStop>,
    pub files: Vec<FilePatch>,
}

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
    pub agent: Option<String>,
    pub tool: String,
    pub kind: ToolKind,
    pub input: Value,
    pub files: Vec<FilePatch>,
    pub moves_to: Vec<String>,
    pub details: Vec<String>,
    pub description: Option<String>,
    pub reason: Option<String>,
    pub ask_rule: Option<RuleSource>,
    pub allow: Allow,
}

pub(crate) const ALWAYS_COVERS: &str = "\"always\" covers ";

impl Ask {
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
    pub text: String,
    pub session_id: Option<String>,
    pub usage: Value,
    pub denied: usize,
    pub cost_turn: Option<f64>,
    pub cost_session: Option<f64>,
    pub context_follows: bool,
    pub unsent: bool,
}

impl TurnEnd {
    pub(crate) fn without_words(end: End) -> Self {
        Self {
            end,
            text: String::new(),
            session_id: None,
            usage: Value::Null,
            denied: 0,
            cost_turn: None,
            cost_session: None,
            context_follows: false,
            unsent: false,
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum End {
    Completed,
    Interrupted,
    Failed {
        reason: EndReason,
        api_status: Option<u16>,
        message: String,
        log: Option<String>,
    },
    SessionGone,
}

impl End {
    pub(crate) fn failure_for_log(&self) -> Option<String> {
        match self {
            End::Completed | End::Interrupted => None,
            End::Failed {
                reason,
                api_status,
                log,
                ..
            } => Some(failure_for_log(*reason, *api_status, log.as_deref())),
            End::SessionGone => {
                let log = Some("its session is gone");
                Some(failure_for_log(EndReason::CliError, None, log))
            }
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum CommandsLine {
    Names {
        commands: Vec<String>,
        skills: Vec<String>,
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
    Said {
        call: String,
        said: Said,
    },
    Result(SubagentResultLine),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Said {
    Prompt(String),
    TextStart,
    Text(String),
    Thinking(String),
    BlockEnd,
    ToolOutput { id: String, text: String },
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
    pub whole: Option<String>,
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
