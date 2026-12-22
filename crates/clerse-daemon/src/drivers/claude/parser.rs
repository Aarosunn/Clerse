//! Parsing `claude`'s stream-json stdout into `CliEvent`s. Defensive: unknown types are ignored.

use crate::data::store::ModelList;
use crate::drivers::event::{
    CommandMeta, Said, SubagentResultLine, SubagentToolResultLine, SubagentToolUseLine,
    TaskNotificationLine, TaskProgressLine, TaskStartedLine,
};
use crate::drivers::json;
use crate::drivers::rpc::event::MAX_OUTPUT_BYTES;
use crate::drivers::rpc::message::text_at;
use crate::features::agent_tools;
use clerse_protocol::{
    CUT_MARK, EndReason, FileChange, FilePatch, Model, PatchHunk, ShellStatus, ToolKind, ToolStop,
    UsageWindow,
};
use serde::{Deserialize, de::IgnoredAny};
use serde_json::Value;
use std::borrow::Cow;
use std::path::PathBuf;

const MAX_PATCH_BYTES: usize = 64 * 1024;
/// The error of a turn whose `result` line is damaged.
const UNREADABLE_END: &str =
    "Clerse could not read how Claude ended this reply, so its end may be missing";

#[derive(Debug, PartialEq)]
pub(crate) enum CliEvent {
    Init {
        session_id: String,
        model: Option<String>,
        /// The `tools` array: what this process actually exposes.
        tools: Vec<String>,
        /// The `slash_commands` array: CLI slash commands and skills.
        slash_commands: Vec<String>,
        /// The `skills` array: skill names exposed to the session.
        skills: Vec<String>,
        /// The `terminal_slash_commands` array: commands that only work in a terminal.
        terminal_slash_commands: Vec<String>,
    },
    /// Detailed command metadata from a `system` / `commands_changed` line.
    CommandsChanged(Vec<CommandMeta>),
    /// A new text content block starts (used to separate text blocks).
    TextStart,
    TextDelta(String),
    /// Full text block from an `assistant` message; usually already seen as deltas.
    AssistantText(String),
    /// A new thinking block starts.
    ThinkingStart,
    /// Never empty: the CLI prints empty ones when it is not asked for the text.
    ThinkingDelta(String),
    /// Full thinking block from an `assistant` message; usually already seen as deltas.
    AssistantThinking(String),
    /// The model that actually answered (top-level `message_start` or `assistant.message.model`,
    /// ignoring `"<synthetic>"`). May differ from `Init.model` (e.g. Plan mode answering on Sonnet
    /// when `--model haiku` was requested; ADR 0013, `dev/fixtures/claude/mode_plan.ndjson`).
    AssistantModel(String),
    /// The `uuid` of a top-level `assistant` line: the last one of a turn is the point a fork
    /// resumes at (`--resume-session-at`).
    MessageUuid(String),
    ToolUse {
        id: String,
        name: String,
        kind: ToolKind,
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        content: String,
        is_error: bool,
        stopped: Option<ToolStop>,
        /// The file an Edit or Write changed (the line's `tool_use_result`).
        files: Vec<FilePatch>,
    },
    CanUseTool(AskLine),
    /// The CLI's answer to a control request WE sent (`response` is `None` for `subtype: "error"`).
    /// Recorded: `dev/fixtures/claude/context_usage.json` (see `features/context.rs`).
    ControlResponse {
        request_id: String,
        response: Option<Value>,
    },
    /// Any other control request subtype; must still be answered or claude waits forever.
    OtherControl {
        request_id: String,
    },
    /// A control request of which no more than this could be read.
    UnreadControl {
        request_id: String,
    },
    /// The CLI takes its own request back: an answer to it does nothing any more (recorded:
    /// `interrupt_ask.ndjson`).
    AskGone {
        request_id: String,
    },
    /// Plan rate-limit windows from a `rate_limit_event` line (`unifiedWindows`).
    RateLimit(Vec<UsageWindow>),
    /// A subagent's own tool call (`assistant` line with a non-null `parent_tool_use_id`).
    /// Never turned into a top-level chat `ToolCall`.
    SubagentToolUse(Box<SubagentToolUseLine>),
    /// A subagent's own tool result (`user` line with a non-null `parent_tool_use_id`).
    SubagentToolResult(SubagentToolResultLine),
    /// The task of the subagent of the call `call`, or its own words (`--forward-subagent-text`):
    /// whole messages, never deltas (recorded 2026-12-22, CLI 2.1.354).
    SubagentSaid {
        call: String,
        said: Said,
    },
    /// Top-level `system:task_started` line (subagents and background tasks).
    TaskStarted(TaskStartedLine),
    /// Top-level `system:task_progress` line.
    TaskProgress(TaskProgressLine),
    /// Top-level `system:task_updated` line (carries `task_id`, no `tool_use_id`).
    TaskUpdated {
        task_id: String,
        status: Option<String>,
        end_time: Option<i64>,
        /// It ran in the foreground until now, and goes on after its turn. In the CLI's own schema,
        /// not recorded: a command that is moved is started only then (`moved_to_background`).
        background: bool,
    },
    /// Top-level `system:task_notification` line.
    TaskNotification(TaskNotificationLine),
    /// A `task_started` whose task goes on after the turn (`is_backgrounded`): a shell or an agent.
    /// Commands in the foreground print the same line without that mark.
    BackgroundStarted {
        task: String,
        call: Option<String>,
        title: String,
        /// `task_type` is `local_bash`.
        shell: bool,
    },
    /// Where the output of the background shell `task` goes, from the result of its call.
    BackgroundOutput {
        task: String,
        path: PathBuf,
    },
    /// The agents that work in the background now, by their tasks' ids.
    AgentsOpen(Vec<String>),
    /// The same line as [`Self::TaskNotification`], as the end of any task, in the foreground too.
    TaskEnded {
        task: String,
        /// The turn the CLI starts for it names it by this ([`Origin::run`]).
        run: Option<String>,
        status: ShellStatus,
        exit_code: Option<i32>,
        output: Option<PathBuf>,
    },
    /// The CLI asks the model (again): what ended before this line is in the question.
    Requesting,
    /// Subagent summary metadata carried on the spawn's top-level `tool_result` line
    /// (`tool_use_result`: `agentId`, `agentType`, `resolvedModel`, `totalToolUseCount`, ...).
    SubagentResult(SubagentResultLine),
    Result {
        text: String,
        is_error: bool,
        /// Our `interrupt` ended it (`terminal_reason` `aborted_streaming` or `aborted_tools`).
        aborted: bool,
        session_id: Option<String>,
        cost_usd: Option<f64>,
        usage: Value,
        /// The CLI's `api_error_status` when it is a number (recorded: `api_error.ndjson`, 404).
        api_status: Option<u16>,
        /// This turn's cost alone: the `costUSD` of `result.model_usage_since_last_result`, which
        /// unlike `total_cost_usd` never includes what the session had spent before.
        turn_cost_usd: Option<f64>,
        /// Model reported in `result.model_usage_since_last_result` / `result.modelUsage`, if any.
        model: Option<String>,
        /// How many tool calls the CLI itself denied (`permission_denials`; recorded:
        /// `aside_deny.ndjson`, a btw under `--permission-prompts none`).
        denials: usize,
        /// Set on a turn the CLI started by itself.
        origin: Option<Origin>,
    },
}

/// Why the CLI started a turn by itself: a background task ended (`task-notification`), or an
/// agent in the background handed its report over (`peer`).
#[derive(Debug, PartialEq)]
pub(crate) struct Origin {
    /// The ended task's `run_id`; not on a hand-over.
    pub run: Option<String>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct AskLine {
    pub request_id: String,
    pub tool_use_id: Option<String>,
    pub tool_name: String,
    pub kind: ToolKind,
    pub input: Value,
    pub description: Option<String>,
    pub decision_reason: Option<String>,
    pub requires_user_interaction: bool,
    /// The CLI's id of the agent that asks; `None` for the reply itself.
    pub agent_id: Option<String>,
    /// What else the request says, by the names it has there.
    pub unknown: Vec<(String, Value)>,
}

/// The parts of a `can_use_tool` that [`AskLine`] has or that say nothing about what is asked: the
/// tool's name once more, what Claude would remember for an "always" (Clerse has its own rules), of
/// which sort its reason is, and that it offers the Auto mode.
const ASK_PARTS: &[&str] = &[
    "subtype",
    "tool_use_id",
    "tool_name",
    "display_name",
    "input",
    "description",
    "decision_reason",
    "decision_reason_type",
    "permission_suggestions",
    "auto_mode_offered",
    "requires_user_interaction",
    "agent_id",
];

/// The CLI's texts for a `--resume` / `--resume-session-at` it cannot satisfy: the session is gone,
/// or the uuid is not in it (recorded: `gone.ndjson`, `gone_uuid.ndjson`).
pub(crate) fn is_resume_miss(text: &str) -> bool {
    text.contains("No conversation found") || text.contains("No message found with message.uuid")
}

/// The tool with which an agent sends its report to whoever started it (CLI 2.1.355).
const HAND_BACK: &str = "SubagentHandback";

/// How the CLI's text begins when its settings folder has no login: it then gives no API status
/// (wording from the 2.1.354 binary, not recorded yet).
const NOT_LOGGED_IN: &str = "Not logged in";

/// Why a `result` line ended the turn. Shape verified for a 404 (`api_error.ndjson`); an overload
/// that arrives some other way is `CliError` and its text is still shown.
pub(crate) fn classify(is_error: bool, api_status: Option<u16>, text: &str) -> EndReason {
    match (is_error, api_status) {
        (false, _) => EndReason::Completed,
        (true, Some(529)) => EndReason::Overloaded,
        (true, Some(429)) => EndReason::RateLimited,
        (true, Some(401)) => EndReason::Auth,
        (true, Some(_)) => EndReason::ApiError,
        (true, None) if text.starts_with(NOT_LOGGED_IN) => EndReason::Auth,
        (true, None) => EndReason::CliError,
    }
}

/// The line the CLI prints for every few tokens, read as just the fields used: no JSON tree per
/// token. `None`: not a `content_block_delta`, so [`parse_line`] reads it in full.
fn parse_block_delta(line: &str) -> Option<Vec<CliEvent>> {
    #[derive(Deserialize)]
    struct Line<'a> {
        #[serde(borrow, rename = "type")]
        ty: Cow<'a, str>,
        /// Present and not null on a subagent's line.
        parent_tool_use_id: Option<IgnoredAny>,
        #[serde(borrow)]
        event: StreamEvent<'a>,
    }
    #[derive(Deserialize)]
    struct StreamEvent<'a> {
        #[serde(borrow, rename = "type")]
        ty: Cow<'a, str>,
        #[serde(borrow)]
        delta: Option<Delta<'a>>,
    }
    #[derive(Deserialize)]
    struct Delta<'a> {
        #[serde(borrow, rename = "type")]
        ty: Option<Cow<'a, str>>,
        text: Option<String>,
        thinking: Option<String>,
    }
    if !line.starts_with(r#"{"type":"stream_event""#) {
        return None;
    }
    let l: Line = serde_json::from_str(line).ok()?;
    if l.ty != "stream_event" || l.event.ty != "content_block_delta" {
        return None;
    }
    let Some(d) = (l.event.delta).filter(|_| l.parent_tool_use_id.is_none()) else {
        return Some(vec![]);
    };
    let ev = match d.ty.as_deref() {
        Some("text_delta") => d.text.map(CliEvent::TextDelta),
        Some("thinking_delta") => said(d.thinking).map(CliEvent::ThinkingDelta),
        _ => None,
    };
    Some(ev.into_iter().collect())
}

/// One stdout line → the events we care about. Unknown types/fields are ignored, never fatal.
pub(crate) fn parse_line(line: &str) -> Vec<CliEvent> {
    if let Some(events) = parse_block_delta(line) {
        return events;
    }
    match serde_json::from_str(line) {
        Ok(v) => parse_tree(v),
        Err(_) if line.trim().is_empty() => vec![],
        Err(_) => parse_broken(line),
    }
}

/// [`parse_line`] for a line that is no JSON, or of which only the start was kept. An ask may be
/// mended: a yes sends back the input that was shown, and Claude runs that.
fn parse_broken(line: &str) -> Vec<CliEvent> {
    let mended = json::mend(line.as_bytes());
    let line = mended.as_deref().unwrap_or(line);
    if mended.is_some()
        && let Ok(v) = serde_json::from_str(line)
    {
        return parse_tree(v);
    }
    eprintln!("clerse-daemon: warn: claude: a line that cannot be read");
    let Some(at) = json::second_message(line) else {
        return parse_part(line);
    };
    let (part, whole) = line.split_at(at);
    let mut out = parse_part(part);
    out.extend(serde_json::from_str(whole).map_or_else(|_| vec![], parse_tree));
    out
}

/// What must not get lost of a line whose end is missing: that the turn is over, and what the CLI
/// waits for an answer to.
fn parse_part(line: &str) -> Vec<CliEvent> {
    let text = |path: &[&str]| text_at(line.as_bytes(), path);
    // The CLI does not always say first what a `result` is; no other line has this field.
    let is_result = || {
        line.contains(r#""duration_api_ms":"#)
            .then(|| "result".to_owned())
    };
    match text(&["type"]).or_else(is_result).as_deref() {
        Some("result") => vec![CliEvent::Result {
            text: UNREADABLE_END.into(),
            is_error: true,
            aborted: false,
            session_id: text(&["session_id"]),
            cost_usd: None,
            usage: Value::Null,
            api_status: None,
            turn_cost_usd: None,
            model: None,
            denials: 0,
            origin: None,
        }],
        Some("control_request") => match text(&["request_id"]) {
            Some(request_id) => vec![CliEvent::UnreadControl { request_id }],
            None => vec![],
        },
        _ => vec![],
    }
}

/// [`parse_line`] for every other kind of line.
fn parse_tree(v: Value) -> Vec<CliEvent> {
    let s = |v: &Value| v.as_str().map(str::to_owned);
    let mut out = Vec::new();
    let ty = v["type"].as_str().unwrap_or("");
    // Subagent internals carry the parent `Agent` call's tool_use id: never emit them as
    // top-level turn text, tool calls, or resume UUIDs, only as `Subagent*` events. Nor does
    // the text of an API error count as its words: the call's result says it.
    if matches!(ty, "assistant" | "user" | "stream_event") && !v["parent_tool_use_id"].is_null() {
        let Some(parent) = s(&v["parent_tool_use_id"]).filter(|p| !p.is_empty()) else {
            return out;
        };
        let say = |said| CliEvent::SubagentSaid {
            call: parent.clone(),
            said,
        };
        match ty {
            "assistant" => {
                let words = v["is_api_error_message"] != true;
                let model = s(&v["message"]["model"]);
                let agent_id = s(&v["agent_id"]);
                let subagent_type = s(&v["subagent_type"]);
                let task_description = s(&v["task_description"]);
                for block in v["message"]["content"].as_array().into_iter().flatten() {
                    match block["type"].as_str() {
                        Some("text") if words => {
                            if let Some(t) = said(s(&block["text"])) {
                                out.extend(
                                    [Said::TextStart, Said::Text(t), Said::BlockEnd].map(say),
                                );
                            }
                        }
                        Some("thinking") => {
                            if let Some(t) = said(s(&block["thinking"])) {
                                out.extend([Said::Thinking(t), Said::BlockEnd].map(say));
                            }
                        }
                        // Its report, which the CLI has it send with a tool (recorded:
                        // `agent_nested`): there is no other text.
                        Some("tool_use") if block["name"] == HAND_BACK => {
                            if let Some(t) = said(s(&block["input"]["message"])) {
                                out.extend(
                                    [Said::TextStart, Said::Text(t), Said::BlockEnd].map(say),
                                );
                            }
                        }
                        Some("tool_use") => {
                            let name = s(&block["name"]).unwrap_or_default();
                            out.push(CliEvent::SubagentToolUse(Box::new(SubagentToolUseLine {
                                parent_tool_use_id: parent.clone(),
                                tool_use_id: s(&block["id"]).unwrap_or_default(),
                                kind: tool_kind(&name),
                                name,
                                input: block["input"].clone(),
                                model: model.clone(),
                                agent_id: agent_id.clone(),
                                subagent_type: subagent_type.clone(),
                                task_description: task_description.clone(),
                            })));
                        }
                        _ => {}
                    }
                }
            }
            "user" => {
                for block in v["message"]["content"].as_array().into_iter().flatten() {
                    if block["type"] == "text" {
                        out.extend(said(s(&block["text"])).map(|t| say(Said::Prompt(t))));
                    } else if block["type"] == "tool_result" {
                        let stopped = stopped(&v, &block["tool_use_id"]);
                        out.push(CliEvent::SubagentToolResult(SubagentToolResultLine {
                            parent_tool_use_id: parent.clone(),
                            tool_use_id: s(&block["tool_use_id"]).unwrap_or_default(),
                            content: own_words(tool_result_text(&block["content"]), stopped),
                            is_error: block["is_error"].as_bool().unwrap_or(false),
                            stopped,
                            files: file_patch(&v["tool_use_result"]).into_iter().collect(),
                        }));
                    }
                }
            }
            _ => {}
        }
        return out;
    }
    // On an API error the CLI writes a synthetic assistant line holding the error text, then the
    // error `result` with the same text. The text belongs in `content.error`, not the reply.
    if ty == "assistant" && v["is_api_error_message"] == true {
        return out;
    }
    match ty {
        "system" if v["subtype"] == "init" => {
            if let Some(session_id) = s(&v["session_id"]) {
                let strings = |field: &str| -> Vec<String> {
                    v[field]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(s)
                        .collect()
                };
                out.push(CliEvent::Init {
                    session_id,
                    model: s(&v["model"]),
                    tools: strings("tools"),
                    slash_commands: strings("slash_commands"),
                    skills: strings("skills"),
                    terminal_slash_commands: strings("terminal_slash_commands"),
                });
            }
        }
        "system" if v["subtype"] == "commands_changed" => {
            let cmds = parse_commands_changed(&v["commands"]);
            if !cmds.is_empty() {
                out.push(CliEvent::CommandsChanged(cmds));
            }
        }
        "system" if v["subtype"] == "task_started" => {
            let task_id = s(&v["task_id"]).filter(|x| !x.is_empty());
            let tool_use_id = s(&v["tool_use_id"]).filter(|x| !x.is_empty());
            if task_id.is_some() || tool_use_id.is_some() {
                out.push(CliEvent::TaskStarted(TaskStartedLine {
                    task_id,
                    tool_use_id,
                    description: s(&v["description"]),
                    subagent_type: s(&v["subagent_type"]),
                    task_type: s(&v["task_type"]),
                    background: v["is_backgrounded"] == true,
                }));
            }
            if v["is_backgrounded"] == true
                && let Some(task) = s(&v["task_id"]).filter(|x| !x.is_empty())
            {
                out.push(CliEvent::BackgroundStarted {
                    task,
                    call: s(&v["tool_use_id"]).filter(|x| !x.is_empty()),
                    title: s(&v["description"]).unwrap_or_default(),
                    shell: v["task_type"] == "local_bash",
                });
            }
        }
        "system" if v["subtype"] == "task_progress" => {
            let task_id = s(&v["task_id"]).filter(|x| !x.is_empty());
            let tool_use_id = s(&v["tool_use_id"]).filter(|x| !x.is_empty());
            if task_id.is_some() || tool_use_id.is_some() {
                out.push(CliEvent::TaskProgress(TaskProgressLine {
                    task_id,
                    tool_use_id,
                    description: s(&v["description"]),
                    subagent_type: s(&v["subagent_type"]),
                    tool_uses: v["usage"]["tool_uses"]
                        .as_u64()
                        .and_then(|n| u32::try_from(n).ok()),
                    last_tool_name: s(&v["last_tool_name"]),
                }));
            }
        }
        "system" if v["subtype"] == "background_tasks_changed" => {
            let tasks = v["tasks"].as_array().into_iter().flatten();
            // A kind of task that is not known may be one that an interrupt ends too.
            let agents = tasks.filter(|t| t["task_type"] != "local_bash");
            out.push(CliEvent::AgentsOpen(
                agents.filter_map(|t| s(&t["task_id"])).collect(),
            ));
        }
        "system" if v["subtype"] == "task_updated" => {
            if let Some(task_id) = s(&v["task_id"]).filter(|x| !x.is_empty()) {
                let patch = &v["patch"];
                out.push(CliEvent::TaskUpdated {
                    task_id,
                    status: s(&patch["status"]).or_else(|| s(&v["status"])),
                    end_time: patch["end_time"].as_i64(),
                    background: patch["is_backgrounded"] == true,
                });
            }
        }
        "system" if v["subtype"] == "task_notification" => {
            let task_id = s(&v["task_id"]).filter(|x| !x.is_empty());
            let tool_use_id = s(&v["tool_use_id"]).filter(|x| !x.is_empty());
            if task_id.is_some() || tool_use_id.is_some() {
                out.push(CliEvent::TaskNotification(TaskNotificationLine {
                    task_id,
                    tool_use_id,
                    status: s(&v["status"]),
                    tool_uses: v["usage"]["tool_uses"]
                        .as_u64()
                        .and_then(|n| u32::try_from(n).ok()),
                }));
            }
            if let Some(task) = s(&v["task_id"]).filter(|x| !x.is_empty()) {
                let (status, exit_code) = task_end(
                    v["status"].as_str().unwrap_or_default(),
                    v["summary"].as_str().unwrap_or_default(),
                );
                out.push(CliEvent::TaskEnded {
                    output: output_path(&v["output_file"], &task),
                    task,
                    run: s(&v["run_id"]),
                    status,
                    exit_code,
                });
            }
        }
        "system" if v["subtype"] == "status" && v["status"] == "requesting" => {
            out.push(CliEvent::Requesting);
        }
        "stream_event" => {
            let ev = &v["event"];
            match ev["type"].as_str() {
                Some("message_start") => {
                    if let Some(m) = real_model(&ev["message"]["model"]) {
                        out.push(CliEvent::AssistantModel(m));
                    }
                }
                Some("content_block_start") if ev["content_block"]["type"] == "text" => {
                    out.push(CliEvent::TextStart)
                }
                Some("content_block_start") if ev["content_block"]["type"] == "thinking" => {
                    out.push(CliEvent::ThinkingStart)
                }
                Some("content_block_delta") if ev["delta"]["type"] == "text_delta" => {
                    if let Some(t) = s(&ev["delta"]["text"]) {
                        out.push(CliEvent::TextDelta(t));
                    }
                }
                Some("content_block_delta") if ev["delta"]["type"] == "thinking_delta" => {
                    out.extend(said(s(&ev["delta"]["thinking"])).map(CliEvent::ThinkingDelta));
                }
                _ => {}
            }
        }
        "assistant" => {
            if let Some(m) = real_model(&v["message"]["model"]) {
                out.push(CliEvent::AssistantModel(m));
            }
            for block in v["message"]["content"].as_array().into_iter().flatten() {
                match block["type"].as_str() {
                    Some("text") => {
                        if let Some(t) = s(&block["text"]) {
                            out.push(CliEvent::AssistantText(t));
                        }
                    }
                    Some("thinking") => {
                        out.extend(said(s(&block["thinking"])).map(CliEvent::AssistantThinking))
                    }
                    Some("tool_use") => {
                        let name = s(&block["name"]).unwrap_or_default();
                        let (name, kind, input) = call_row(name, block["input"].clone());
                        out.push(CliEvent::ToolUse {
                            id: s(&block["id"]).unwrap_or_default(),
                            kind,
                            name,
                            input,
                        })
                    }
                    _ => {}
                }
            }
            if let Some(u) = s(&v["uuid"]) {
                out.push(CliEvent::MessageUuid(u));
            }
        }
        "user" => {
            let mut first_tool_use_id = None;
            for block in v["message"]["content"].as_array().into_iter().flatten() {
                if block["type"] == "tool_result" {
                    let tool_use_id = s(&block["tool_use_id"]).unwrap_or_default();
                    if first_tool_use_id.is_none() && !tool_use_id.is_empty() {
                        first_tool_use_id = Some(tool_use_id.clone());
                    }
                    let stopped = stopped(&v, &block["tool_use_id"]);
                    out.push(CliEvent::ToolResult {
                        tool_use_id,
                        content: own_words(result_text(&block["content"]), stopped),
                        is_error: block["is_error"].as_bool().unwrap_or(false),
                        stopped,
                        files: file_patch(&v["tool_use_result"]).into_iter().collect(),
                    });
                }
            }
            let result = &v["tool_use_result"];
            if let Some(task) = s(&result["backgroundTaskId"])
                && let Some(path) = output_path(&result["backgroundOutputPath"], &task)
            {
                out.push(CliEvent::BackgroundOutput { task, path });
            }
            if let Some(meta) = parse_subagent_result(&v["tool_use_result"], first_tool_use_id) {
                out.push(CliEvent::SubagentResult(meta));
            }
        }
        "control_request" => {
            let request_id = s(&v["request_id"]).unwrap_or_default();
            let r = &v["request"];
            if r["subtype"] == "can_use_tool" {
                out.push(CliEvent::CanUseTool(AskLine {
                    request_id,
                    tool_use_id: s(&r["tool_use_id"]),
                    kind: tool_kind(r["tool_name"].as_str().unwrap_or_default()),
                    tool_name: s(&r["tool_name"]).unwrap_or_default(),
                    input: r["input"].clone(),
                    description: s(&r["description"]),
                    decision_reason: s(&r["decision_reason"]),
                    requires_user_interaction: r["requires_user_interaction"]
                        .as_bool()
                        .unwrap_or(false),
                    agent_id: s(&r["agent_id"]).filter(|a| !a.is_empty()),
                    unknown: (r.as_object().into_iter().flatten())
                        .filter(|(name, v)| !v.is_null() && !ASK_PARTS.contains(&name.as_str()))
                        .map(|(name, v)| (name.clone(), v.clone()))
                        .collect(),
                }));
            } else {
                out.push(CliEvent::OtherControl { request_id });
            }
        }
        "control_cancel_request" => out.push(CliEvent::AskGone {
            request_id: s(&v["request_id"]).unwrap_or_default(),
        }),
        "control_response" => {
            let r = &v["response"];
            out.push(CliEvent::ControlResponse {
                request_id: s(&r["request_id"]).unwrap_or_default(),
                response: (r["subtype"] == "success").then(|| r["response"].clone()),
            });
        }
        "rate_limit_event" => {
            let windows = parse_rate_limit(&v["rate_limit_info"]);
            if !windows.is_empty() {
                out.push(CliEvent::RateLimit(windows));
            }
        }
        "result" => out.push(CliEvent::Result {
            // An `error_during_execution` result has no `result`; the reason is in `errors[]`.
            text: s(&v["result"]).unwrap_or_else(|| {
                v["errors"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("; ")
            }),
            is_error: (v["is_error"].as_bool()).unwrap_or_else(|| {
                v["subtype"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("error"))
            }),
            aborted: (v["terminal_reason"].as_str()).is_some_and(|r| r.starts_with("aborted_")),
            session_id: s(&v["session_id"]),
            cost_usd: v["total_cost_usd"].as_f64(),
            turn_cost_usd: turn_cost(&v),
            usage: v["usage"].clone(),
            api_status: v["api_error_status"]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok()),
            model: result_model(&v),
            denials: v["permission_denials"].as_array().map_or(0, Vec::len),
            origin: match v["origin"]["kind"].as_str() {
                Some("task-notification" | "peer") => Some(Origin {
                    run: s(&v["origin"]["runId"]),
                }),
                _ => None,
            },
        }),
        _ => {}
    }
    out
}

/// How a task ended. The exit code stands only at the end of `summary`, after a description that is
/// free text: "… completed (exit code 0)", "… failed with exit code 3" (recorded 2026-12-22, CLI
/// 2.1.355). Other words give no code, never 0.
fn task_end(status: &str, summary: &str) -> (ShellStatus, Option<i32>) {
    let summary = summary.trim_end();
    let after = |words: &str, close: &str| -> Option<i32> {
        let (_, code) = summary.strip_suffix(close)?.rsplit_once(words)?;
        code.parse().ok()
    };
    match status {
        "completed" => (ShellStatus::Done, after("completed (exit code ", ")")),
        "stopped" | "killed" => (ShellStatus::Stopped, None),
        _ => (ShellStatus::Failed, after("failed with exit code ", "")),
    }
}

/// The file the CLI writes the output of `task` to: only a whole path to a file of that name.
fn output_path(v: &Value, task: &str) -> Option<PathBuf> {
    let path = PathBuf::from(v.as_str()?);
    let own = path.file_name()?.to_str()? == format!("{task}.output");
    (own && path.is_absolute()).then_some(path)
}

/// Non-empty model name that is not the CLI's `"<synthetic>"` placeholder for local commands
/// (such as `/model` in `dev/fixtures/claude/model_*.ndjson`).
fn real_model(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|m| !m.is_empty() && *m != "<synthetic>")
        .map(str::to_owned)
}

/// The sum of `model_usage_since_last_result`'s `costUSD` over its models (subagents' included);
/// `None` when the line lacks the map or an entry lacks the number.
fn turn_cost(v: &Value) -> Option<f64> {
    let map = v["model_usage_since_last_result"].as_object()?;
    map.values().map(|entry| entry["costUSD"].as_f64()).sum()
}

/// Extract the answering model from a `result` line's `model_usage_since_last_result` (preferred
/// for multi-turn sessions) or `modelUsage` object. Deterministic tie-breaking by output tokens,
/// cost, then model name.
fn result_model(v: &Value) -> Option<String> {
    let map = v["model_usage_since_last_result"]
        .as_object()
        .filter(|m| !m.is_empty())
        .or_else(|| v["modelUsage"].as_object().filter(|m| !m.is_empty()))?;
    map.iter()
        .filter_map(|(key, entry)| {
            let name = real_model(&entry["canonicalModel"])
                .or_else(|| real_model(&Value::String(key.clone())))?;
            let out_tokens = entry["outputTokens"].as_u64().unwrap_or(0);
            let cost_micros = (entry["costUSD"].as_f64().unwrap_or(0.0) * 1e6).round() as u64;
            Some((out_tokens, cost_micros, name))
        })
        .max_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)))
        .map(|(_, _, name)| name)
}

/// Extract subagent metadata from a top-level `user` line's `tool_use_result` object.
/// Only matches when subagent-identifying keys (`agentId`, `agentType`, or `resolvedModel`) are
/// present, so ordinary tool results never emit a `SubagentResult`.
fn parse_subagent_result(v: &Value, tool_use_id: Option<String>) -> Option<SubagentResultLine> {
    let obj = v.as_object()?;
    let tool_use_id = tool_use_id.filter(|id| !id.is_empty())?;
    let s = |k: &str| obj.get(k).and_then(Value::as_str).map(str::to_owned);
    let agent_id = s("agentId");
    let agent_type = s("agentType");
    let resolved_model = s("resolvedModel");
    if agent_id.is_none() && agent_type.is_none() && resolved_model.is_none() {
        return None;
    }
    Some(SubagentResultLine {
        tool_use_id,
        agent_id,
        agent_type,
        status: s("status"),
        resolved_model,
        total_tool_use_count: obj
            .get("totalToolUseCount")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok()),
    })
}

/// Parse `system:commands_changed`'s `commands` array defensively. Prefers `menuDescription`
/// over `description` (full skill descriptions can be multi-paragraph prompt triggers).
fn parse_commands_changed(v: &Value) -> Vec<CommandMeta> {
    const MAX_DESC_CHARS: usize = 160;
    let non_empty = |val: &Value| {
        val.as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let short_desc = |entry: &Value| -> Option<String> {
        if let Some(m) = non_empty(&entry["menuDescription"]) {
            return Some(shorten_chars(&m, MAX_DESC_CHARS));
        }
        let first = entry["description"]
            .as_str()?
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())?;
        Some(shorten_chars(first, MAX_DESC_CHARS))
    };
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let raw = entry["name"].as_str()?.trim();
            let name = raw.strip_prefix('/').unwrap_or(raw).trim();
            if name.is_empty() {
                return None;
            }
            Some(CommandMeta {
                name: name.to_owned(),
                description: short_desc(entry),
                argument_hint: non_empty(&entry["argumentHint"]),
            })
        })
        .collect()
}

fn shorten_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        let trimmed: String = prefix.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{}…", trimmed.trim_end())
    } else {
        prefix
    }
}

/// What a client shows for one of Claude's limits; a name we do not know is shown as words.
fn limit_label(name: &str) -> String {
    match name {
        "five_hour" => "Current session".into(),
        "seven_day" => "This week".into(),
        "seven_day_overage_included" => "This week, extra usage included".into(),
        other => other.replace('_', " "),
    }
}

/// Parse every valid window in `rate_limit_info.unifiedWindows` (falling back to top-level
/// `rateLimitType` when `unifiedWindows` is absent). Unknown or malformed fields are ignored.
fn parse_rate_limit(info: &Value) -> Vec<UsageWindow> {
    let parse_entry = |name: &str, entry: &Value| -> Option<UsageWindow> {
        let utilization = entry["utilization"].as_f64().filter(|u| u.is_finite())?;
        let resets_secs = entry["resetsAt"].as_i64().or_else(|| {
            entry["resetsAt"]
                .as_f64()
                .filter(|n| n.is_finite())
                .map(|n| n as i64)
        })?;
        Some(UsageWindow {
            id: name.to_owned(),
            label: limit_label(name),
            group: None,
            used: utilization,
            resets_at: Some(resets_secs.saturating_mul(1000)),
        })
    };
    let mut out = Vec::new();
    if let Some(windows) = info["unifiedWindows"].as_object() {
        for (name, entry) in windows {
            if let Some(w) = parse_entry(name, entry) {
                out.push(w);
            }
        }
    }
    if out.is_empty()
        && let Some(name) = info["rateLimitType"].as_str()
        && let Some(w) = parse_entry(name, info)
    {
        out.push(w);
    }
    out
}

/// The windows in an answer to `get_usage` (tried 2026-12-22, CLI 2.1.355; in no public document):
/// under its name each has a `utilization` in percent and `resets_at` in ISO 8601 or null. What does
/// not look like one is left out, never read as 0 %.
pub(super) fn usage_answer(answer: &Value) -> Vec<UsageWindow> {
    let windows = answer["rate_limits"].as_object();
    let window = |(name, w): (&String, &Value)| {
        let percent = w["utilization"].as_f64().filter(|p| *p >= 0.0)?;
        let resets_at = match w.get("resets_at")? {
            Value::Null => None,
            at => {
                let at: jiff::Timestamp = at.as_str()?.parse().ok()?;
                Some(at.as_millisecond())
            }
        };
        Some(UsageWindow {
            id: name.clone(),
            label: limit_label(name),
            group: None,
            used: percent / 100.0,
            resets_at,
        })
    };
    windows.into_iter().flatten().filter_map(window).collect()
}

/// The models in an answer to `initialize` (tried 2026-12-22, CLI 2.1.355), without `default`: that
/// is one of the others. `None`: it offers none that reads. **The answer has the user's e-mail and
/// organisation too: nothing else of it may be read, kept or logged.**
pub(super) fn models_answer(answer: &Value) -> Option<ModelList> {
    let mut list = ModelList::default();
    for m in answer["models"].as_array()? {
        let word = |key: &str| m[key].as_str().filter(|s| !s.is_empty());
        let Some(id) = word("value").filter(|id| *id != "default") else {
            continue;
        };
        let efforts = (m["supportsEffort"] == true).then(|| m["supportedEffortLevels"].as_array());
        let model = Model {
            id: id.to_owned(),
            name: word("displayName").unwrap_or(id).to_owned(),
            efforts: (efforts.flatten().into_iter().flatten())
                .filter_map(|e| e.as_str().map(str::to_owned))
                .collect(),
        };
        match m["overflow"] == true {
            true => list.older.push(model),
            false => list.offered.push(model),
        }
    }
    (!list.offered.is_empty()).then_some(list)
}

/// What each of Claude's own tools does; a user's MCP tool is `Other`.
pub(crate) fn tool_kind(name: &str) -> ToolKind {
    match name {
        "Bash" => ToolKind::Command,
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => ToolKind::Edit,
        "Read" => ToolKind::Read,
        "Grep" | "Glob" => ToolKind::Search,
        "WebFetch" | "WebSearch" => ToolKind::Web,
        "Agent" | "Task" => ToolKind::Agent,
        "AskUserQuestion" => ToolKind::Question,
        _ => ToolKind::Other,
    }
}

/// A reply's call as its row has it: name, kind and input.
fn call_row(name: String, input: Value) -> (String, ToolKind, Value) {
    match agent_tools::ours(&name).and_then(|tool| agent_tools::row(tool, &input)) {
        Some((name, kind, input)) => (name.into(), kind, input),
        None => (name.clone(), tool_kind(&name), input),
    }
}

/// `text` unless it is missing or empty.
fn said(text: Option<String>) -> Option<String> {
    text.filter(|t| !t.is_empty())
}

/// The file an Edit or Write changed: their `tool_use_result` names it beside its patch.
fn file_patch(result: &Value) -> Option<FilePatch> {
    let hunks = result["structuredPatch"].as_array()?;
    Some(FilePatch {
        path: result["filePath"].as_str()?.to_owned(),
        change: match result["type"].as_str() {
            Some("create") => FileChange::Added,
            _ => FileChange::Edited,
        },
        hunks: patch_hunks(hunks),
    })
}

/// A patch's hunks; empty when the shape is not the one we know, or they are too large to keep.
fn patch_hunks(patch: &[Value]) -> Vec<PatchHunk> {
    let number = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
    let mut bytes = 0;
    let hunks: Option<Vec<PatchHunk>> = (patch.iter())
        .map(|h| {
            let lines = h["lines"]
                .as_array()?
                .iter()
                .map(|l| l.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()?;
            bytes += lines.iter().map(String::len).sum::<usize>();
            Some(PatchHunk {
                old_start: number(&h["oldStart"])?,
                new_start: number(&h["newStart"])?,
                lines,
            })
        })
        .collect();
    // Half a patch would show wrong gaps: all of it, or none.
    hunks
        .filter(|_| bytes <= MAX_PATCH_BYTES)
        .unwrap_or_default()
}

/// What is kept of an agent's tool result.
fn tool_result_text(content: &Value) -> String {
    truncate(result_text(content), MAX_OUTPUT_BYTES)
}

/// `tool_result.content` is a string or an array of blocks; keep the text, note anything else.
fn result_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .map(|b| match b["text"].as_str() {
                Some(t) => t.to_owned(),
                None => format!("[{}]", b["type"].as_str().unwrap_or("block")),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// `s` cut to at most `max` bytes, the marker included, so the result still passes a `max`
/// limit check (review-p4: a linked View's item was cut to `max` and then grew past it).
pub(crate) fn truncate(mut s: String, max: usize) -> String {
    if s.len() > max {
        let mark = format!("\n{CUT_MARK}");
        let mut cut = max.saturating_sub(mark.len());
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
        s.push_str(&mark);
    }
    s
}

/// `s` in at most `max` bytes, with `mark` on a line of its own in place of its middle: the start
/// and the end say the most.
pub(crate) fn cut_middle(mut s: String, max: usize, mark: &str) -> String {
    if s.len() > max {
        let mark = format!("\n{mark}\n");
        let half = max.saturating_sub(mark.len()) / 2;
        let from = s.floor_char_boundary(half);
        let to = s.ceil_char_boundary(s.len() - half);
        s.replace_range(from..to, &mark);
    }
    s
}

/// What the `user` line `v` says beside the result of `call`: a Stop ended it (recorded:
/// `interrupt_tool`, `interrupt_ask`; of an agent's call only `stop_kind`: `interrupt_agents`).
fn stopped(v: &Value, call: &Value) -> Option<ToolStop> {
    let meta = v["tool_result_meta"].as_array()?;
    let meta = meta.iter().find(|m| m["id"] == *call)?;
    match meta["call_ended"].as_str() {
        Some("stopped_before_run") => Some(ToolStop::BeforeRun),
        Some("stopped_during_run") => Some(ToolStop::DuringRun),
        _ => meta["stop_kind"].is_string().then_some(ToolStop::DuringRun),
    }
}

/// The result of a call without what the CLI tells the model in its place when a Stop ended it:
/// that the user rejected the call.
fn own_words(result: String, stopped: Option<ToolStop>) -> String {
    match stopped {
        Some(_) if result.starts_with("The user doesn't want to proceed") => String::new(),
        _ => result,
    }
}

/// What is kept of a finished call's output. A command says at its end how it went; the lines of a
/// file have to stay together.
pub(crate) fn kept_output(output: String, is_command: bool) -> String {
    match is_command {
        true => cut_middle(output, MAX_OUTPUT_BYTES, CUT_MARK),
        false => truncate(output, MAX_OUTPUT_BYTES),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tree(line: &str) -> Vec<CliEvent> {
        parse_tree(serde_json::from_str(line).unwrap())
    }

    /// Without its `result` a turn never ends, and without an answer the CLI waits for ever.
    #[test]
    fn a_damaged_line_still_ends_the_turn_or_gets_its_answer() {
        let failed = |events: &[CliEvent]| matches!(events, [CliEvent::Result { is_error: true, text, .. }] if text == UNREADABLE_END);
        let result = r#"{"type":"result","subtype":"success","is_error":false,"result":"Hi","session_id":"s"}"#;
        assert!(failed(&parse_line(&result[..60])));
        let recorded =
            r#"{"duration_api_ms":2762,"stop_reason":"end_turn","session_id":"s","total_"#;
        assert!(failed(&parse_line(recorded)));
        let ask = r#"{"type":"control_request","request_id":"r","request":{"subtype":"can_use_tool","input":{"a":1}}}"#;
        let unread = CliEvent::UnreadControl {
            request_id: "r".into(),
        };
        assert_eq!(parse_line(&ask[..80]), [unread]);
        // The first half of a line, and the next line behind it.
        let glued = format!("{}{result}", &ask[..20]);
        assert_eq!(parse_line(&glued), parse_line(result));
        // JavaScript cut the text inside an emoji.
        let half = result.replace("Hi", r"Hi\ud83d");
        let [CliEvent::Result { text, .. }] = &parse_line(&half)[..] else {
            panic!("no result");
        };
        assert_eq!(text, "Hi\u{fffd}");
        for junk in [
            "",
            "  ",
            "Warning: x",
            "{",
            r#"{"type":"assistant","message":{"#,
        ] {
            assert_eq!(parse_line(junk), [], "{junk}");
        }
    }

    #[test]
    fn a_result_that_does_not_say_whether_it_failed_is_read_by_its_kind() {
        for (kind, fails) in [("success", false), ("error_max_turns", true)] {
            let line = json!({ "type": "result", "subtype": kind, "is_error": "no" });
            let [CliEvent::Result { is_error, .. }] = &parse_line(&line.to_string())[..] else {
                panic!("no result");
            };
            assert_eq!(*is_error, fails, "{kind}");
        }
    }

    #[test]
    fn result_line_api_status_is_read_only_when_a_number() {
        let status = |extra: &str| {
            let l = format!(r#"{{"type":"result","is_error":true,"result":"x"{extra}}}"#);
            match parse_line(&l).pop() {
                Some(CliEvent::Result { api_status, .. }) => api_status,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(status(r#","api_error_status":529"#), Some(529));
        assert_eq!(status(r#","api_error_status":"overloaded""#), None);
        assert_eq!(status(r#","api_error_status":null"#), None);
        assert_eq!(status(""), None);
    }

    #[test]
    fn a_result_counts_the_denials_the_cli_made() {
        let denials = |extra: &str| {
            let l = format!(r#"{{"type":"result","is_error":false,"result":"x"{extra}}}"#);
            match parse_line(&l).pop() {
                Some(CliEvent::Result { denials, .. }) => denials,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(denials(""), 0);
        assert_eq!(denials(r#","permission_denials":[]"#), 0);
        assert_eq!(
            denials(r#","permission_denials":[{"tool_name":"Write"},{}]"#),
            2
        );
        assert_eq!(denials(r#","permission_denials":"none""#), 0);
    }

    #[test]
    fn a_models_answer_gives_the_models_in_its_order_and_nothing_else_of_it() {
        let levels = ["low", "medium", "high", "max"];
        let answer = json!({
            "account": {"email": "someone@example.com", "organization": "Example Org"},
            "models": [
                {"value": "default", "displayName": "Default (recommended)", "supportsEffort": true,
                 "supportedEffortLevels": levels},
                {"value": "sonnet", "resolvedModel": "claude-sonnet-5-6", "displayName": "Sonnet 5.6",
                 "supportsEffort": true, "supportedEffortLevels": levels},
                {"value": "claude-haiku-4-5-20251001", "displayName": "Haiku 4.5", "overflow": true},
                {"value": "opus", "supportsEffort": false, "supportedEffortLevels": levels},
                {"displayName": "No id"}, "junk",
            ],
        });
        let model = |id: &str, name: &str, efforts: &[&str]| Model {
            id: id.into(),
            name: name.into(),
            efforts: efforts.iter().map(|e| (*e).into()).collect(),
        };
        let list = ModelList {
            offered: vec![
                model("sonnet", "Sonnet 5.6", &levels),
                model("opus", "opus", &[]),
            ],
            older: vec![model("claude-haiku-4-5-20251001", "Haiku 4.5", &[])],
        };
        assert_eq!(models_answer(&answer), Some(list));
        for other in [
            json!(null),
            json!({"models": "none"}),
            json!({"models": []}),
            json!({"models": [{"value": "default"}, {"value": "x", "overflow": true}]}),
        ] {
            assert_eq!(models_answer(&other), None, "{other}");
        }
    }

    #[test]
    fn a_usage_answer_gives_the_windows_that_read_and_never_a_guess() {
        let answer = json!({"rate_limits_available": true, "subscription_type": "max",
        "rate_limits": {
            "five_hour": {"utilization": 34, "utilization_precise": 34.2,
                "resets_at": "2026-12-22T15:20:00.5+00:00"},
            "seven_day": {"utilization": 0, "resets_at": null},
            "seven_day_opus": null,
            "extra_usage": {"is_enabled": false, "utilization": 0},
            "renamed": {"used": 12, "resets_at": null},
            "other_time": {"utilization": 5, "resets_at": "tomorrow"},
        }});
        let read: Vec<_> = (usage_answer(&answer).into_iter())
            .map(|w| (w.id, w.used, w.resets_at))
            .collect();
        assert_eq!(
            read,
            [
                ("five_hour".into(), 0.34, Some(1_797_952_800_500)),
                ("seven_day".into(), 0.0, None),
            ]
        );
        for other in [
            json!(null),
            json!({}),
            json!({"rate_limits_available": false, "rate_limits": null}),
            json!({"rate_limits": [1]}),
            json!({"rate_limits": {"five_hour": 12}}),
        ] {
            assert_eq!(usage_answer(&other), [], "{other}");
        }
    }

    #[test]
    fn control_response_parses_success_and_error() {
        let ok = parse_line(
            r#"{"type":"control_response","response":{"request_id":"r1","subtype":"success","response":{"totalTokens":5}}}"#,
        );
        assert_eq!(
            ok,
            vec![CliEvent::ControlResponse {
                request_id: "r1".into(),
                response: Some(json!({"totalTokens": 5}))
            }]
        );
        let bad = parse_line(
            r#"{"type":"control_response","response":{"request_id":"r2","subtype":"error","error":"nope"}}"#,
        );
        assert_eq!(
            bad,
            vec![CliEvent::ControlResponse {
                request_id: "r2".into(),
                response: None
            }]
        );
    }

    #[test]
    fn junk_and_unknown_lines_are_ignored() {
        assert_eq!(parse_line("not json"), vec![]);
        assert_eq!(parse_line(r#"{"type":"brand_new","x":1}"#), vec![]);
        assert_eq!(parse_line(r#"{"type":"system","subtype":"hook"}"#), vec![]);
        let other = parse_line(
            r#"{"type":"control_request","request_id":"r","request":{"subtype":"mcp"}}"#,
        );
        assert_eq!(
            other,
            vec![CliEvent::OtherControl {
                request_id: "r".into()
            }]
        );
    }

    /// The shape of an Edit's `tool_use_result` (CLI 2.1.339; the recorded fixtures hold only the
    /// empty patch of a new file).
    #[test]
    fn an_edits_structured_patch_rides_its_tool_result() {
        let file = |patch: Value| {
            let v = json!({"type":"user","parent_tool_use_id":null,
                "message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t","content":"ok"}]},
                "tool_use_result":{"filePath":"a.rs","structuredPatch":patch}});
            match parse_line(&v.to_string()).pop() {
                Some(CliEvent::ToolResult { files, .. }) => {
                    assert_eq!(files.len(), 1);
                    assert_eq!(files[0].path, "a.rs");
                    files[0].clone()
                }
                other => panic!("{other:?}"),
            }
        };
        let line = |patch: Value| file(patch).hunks;
        let hunk =
            json!({"oldStart":41,"oldLines":2,"newStart":43,"newLines":2,"lines":[" a","-b","+c"]});
        assert_eq!(
            line(json!([hunk])),
            vec![PatchHunk {
                old_start: 41,
                new_start: 43,
                lines: vec![" a".into(), "-b".into(), "+c".into()],
            }]
        );
        assert!(line(json!([])).is_empty());
        assert_eq!(file(json!([])).change, FileChange::Edited);
        assert!(
            line(json!([{"oldStart":1}])).is_empty(),
            "a shape we do not know"
        );
        let huge = json!([{"oldStart":1,"newStart":1,"lines":["+".repeat(MAX_PATCH_BYTES + 1)]}]);
        assert!(line(huge).is_empty());
    }

    /// The recorded shapes of `--thinking-display summarized` (CLI 2.1.354): the words come as
    /// deltas, then whole; without the flag both are empty and say nothing.
    #[test]
    fn thinking_is_read_from_deltas_and_whole_blocks_and_never_empty() {
        let delta = |t: &str, parent: Value| {
            json!({"type":"stream_event","parent_tool_use_id":parent,"event":{
                "type":"content_block_delta","index":0,
                "delta":{"type":"thinking_delta","thinking":t}}})
            .to_string()
        };
        let words = vec![CliEvent::ThinkingDelta("Let me".into())];
        let line = delta("Let me", Value::Null);
        assert_eq!(parse_line(&line), words);
        assert_eq!(tree(&line), words, "the slow path reads it the same");
        assert_eq!(parse_line(&delta("", Value::Null)), vec![]);
        assert_eq!(tree(&delta("", Value::Null)), vec![]);
        assert_eq!(
            parse_line(&delta("hidden", json!("t1"))),
            vec![],
            "an agent's"
        );
        let start = json!({"type":"stream_event","parent_tool_use_id":null,"event":{
            "type":"content_block_start","index":0,
            "content_block":{"type":"thinking","thinking":"","signature":""}}});
        assert_eq!(
            parse_line(&start.to_string()),
            vec![CliEvent::ThinkingStart]
        );
        let whole = |t: &str| {
            let v = json!({"type":"assistant","parent_tool_use_id":null,"message":{
                "content":[{"type":"thinking","thinking":t,"signature":"x"}]}});
            parse_line(&v.to_string())
        };
        assert_eq!(
            whole("Let me see."),
            vec![CliEvent::AssistantThinking("Let me see.".into())]
        );
        assert_eq!(whole(""), vec![]);
    }

    #[test]
    fn tool_result_blocks_are_flattened_and_truncated() {
        let v = json!([{"type":"text","text":"a"},{"type":"image"}]);
        assert_eq!(tool_result_text(&v), "a\n[image]");
        let long = tool_result_text(&json!("é".repeat(5000)));
        assert!(long.len() <= MAX_OUTPUT_BYTES && long.ends_with("[truncated by clerse]"));
        // review-p4: the cut text, marker included, stays within the limit (a linked View item
        // over 256 KiB must not fail every send's attachment check).
        let max = crate::features::attachments::MAX_TEXT_BYTES as usize;
        for s in ["a".repeat(max + 1), "é".repeat(max)] {
            let cut = truncate(s, max);
            assert!(cut.len() <= max && cut.ends_with("[truncated by clerse]"));
        }
    }

    #[test]
    fn a_commands_output_keeps_its_start_and_its_end() {
        for pad in 0..4 {
            let text = format!("{}START {} END", "a".repeat(pad), "🦀".repeat(2000));
            let kept = kept_output(text.clone(), true);
            assert!(kept.len() <= MAX_OUTPUT_BYTES, "{}", kept.len());
            assert!(kept.len() > MAX_OUTPUT_BYTES - 16, "{}", kept.len());
            assert!(kept.contains("START") && kept.ends_with(" END"));
            assert_eq!(kept.matches("🦀\n[truncated by clerse]\n🦀").count(), 1);
            assert!(kept_output(text, false).ends_with("🦀\n[truncated by clerse]"));
        }
        let whole = "é".repeat(MAX_OUTPUT_BYTES / 2);
        assert_eq!(kept_output(whole.clone(), true), whole);
    }

    #[test]
    fn a_subagents_words_and_results_stay_its_own() {
        let sub = |t: &str, body: &str| {
            format!(r#"{{"type":"{t}","parent_tool_use_id":"toolu_1",{body}}}"#)
        };
        let text_line = sub(
            "assistant",
            r#""message":{"content":[{"type":"text","text":"inner"}]}"#,
        );
        let delta_line = sub(
            "stream_event",
            r#""event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"inner"}}"#,
        );
        let say = |said| CliEvent::SubagentSaid {
            call: "toolu_1".into(),
            said,
        };
        let inner = [Said::TextStart, Said::Text("inner".into()), Said::BlockEnd];
        assert_eq!(parse_line(&text_line), inner.map(say), "{text_line}");
        assert_eq!(parse_line(&delta_line), vec![], "{delta_line}");
        let api_error =
            text_line.replace(r#""message""#, r#""is_api_error_message":true,"message""#);
        assert_eq!(parse_line(&api_error), vec![]);
        let thought = r#""message":{"content":[{"type":"thinking","thinking":"hm"},{"type":"thinking","thinking":""}]}"#;
        assert_eq!(
            parse_line(&sub("assistant", thought)),
            [Said::Thinking("hm".into()), Said::BlockEnd].map(say)
        );
        let task = r#""message":{"content":[{"type":"text","text":"what is 12*13?"}]}"#;
        assert_eq!(
            parse_line(&sub("user", task)),
            [say(Said::Prompt("what is 12*13?".into()))]
        );

        // Subagent tool_result produces a scoped SubagentToolResult, never a top-level ToolResult.
        let res_line = sub(
            "user",
            r#""message":{"content":[{"type":"tool_result","tool_use_id":"t","content":"x"}]}"#,
        );
        assert_eq!(
            parse_line(&res_line),
            vec![CliEvent::SubagentToolResult(SubagentToolResultLine {
                parent_tool_use_id: "toolu_1".into(),
                tool_use_id: "t".into(),
                content: "x".into(),
                is_error: false,
                stopped: None,
                files: vec![],
            })]
        );

        // The same assistant text line with a null parent is the main agent's and is kept.
        let main = text_line.replace(r#""toolu_1""#, "null");
        assert_eq!(
            parse_line(&main),
            vec![CliEvent::AssistantText("inner".into())]
        );
    }

    #[test]
    fn subagent_lifecycle_and_tool_use_lines_parse_defensively() {
        let started = r#"{"type":"system","subtype":"task_started","task_id":"a9c","tool_use_id":"toolu_1","description":"Read files","subagent_type":"general-purpose","task_type":"local_agent","unknown":1}"#;
        assert_eq!(
            parse_line(started),
            vec![CliEvent::TaskStarted(TaskStartedLine {
                task_id: Some("a9c".into()),
                tool_use_id: Some("toolu_1".into()),
                description: Some("Read files".into()),
                subagent_type: Some("general-purpose".into()),
                task_type: Some("local_agent".into()),
                background: false,
            })]
        );

        let progress = r#"{"type":"system","subtype":"task_progress","task_id":"a9c","tool_use_id":"toolu_1","description":"Reading a.txt","subagent_type":"general-purpose","usage":{"tool_uses":3,"total_tokens":100},"last_tool_name":"Read"}"#;
        assert_eq!(
            parse_line(progress),
            vec![CliEvent::TaskProgress(TaskProgressLine {
                task_id: Some("a9c".into()),
                tool_use_id: Some("toolu_1".into()),
                description: Some("Reading a.txt".into()),
                subagent_type: Some("general-purpose".into()),
                tool_uses: Some(3),
                last_tool_name: Some("Read".into()),
            })]
        );

        let sub_tool = r#"{"type":"assistant","parent_tool_use_id":"toolu_1","agent_id":"a9c","subagent_type":"general-purpose","task_description":"Read files","message":{"model":"claude-haiku-5-5","content":[{"type":"tool_use","id":"toolu_sub","name":"Read","input":{"file_path":"/p/a.txt"}}]}}"#;
        assert_eq!(
            parse_line(sub_tool),
            vec![CliEvent::SubagentToolUse(Box::new(SubagentToolUseLine {
                parent_tool_use_id: "toolu_1".into(),
                tool_use_id: "toolu_sub".into(),
                name: "Read".into(),
                kind: ToolKind::Read,
                input: json!({"file_path": "/p/a.txt"}),
                model: Some("claude-haiku-5-5".into()),
                agent_id: Some("a9c".into()),
                subagent_type: Some("general-purpose".into()),
                task_description: Some("Read files".into()),
            }))]
        );

        let updated = r#"{"type":"system","subtype":"task_updated","task_id":"a9c","patch":{"status":"completed","end_time":1796725333966}}"#;
        assert_eq!(
            parse_line(updated),
            vec![CliEvent::TaskUpdated {
                task_id: "a9c".into(),
                status: Some("completed".into()),
                end_time: Some(1_796_725_333_966),
                background: false,
            }]
        );

        let notif = r#"{"type":"system","subtype":"task_notification","task_id":"a9c","tool_use_id":"toolu_1","status":"completed","usage":{"tool_uses":6}}"#;
        assert_eq!(
            parse_line(notif),
            vec![
                CliEvent::TaskNotification(TaskNotificationLine {
                    task_id: Some("a9c".into()),
                    tool_use_id: Some("toolu_1".into()),
                    status: Some("completed".into()),
                    tool_uses: Some(6),
                }),
                CliEvent::TaskEnded {
                    task: "a9c".into(),
                    run: None,
                    status: ShellStatus::Done,
                    exit_code: None,
                    output: None,
                },
            ]
        );

        let res = r#"{"type":"user","parent_tool_use_id":null,"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"done"}]},"tool_use_result":{"status":"completed","agentId":"a9c","agentType":"general-purpose","resolvedModel":"claude-haiku-5-5","totalToolUseCount":6}}"#;
        assert_eq!(
            parse_line(res),
            vec![
                CliEvent::ToolResult {
                    tool_use_id: "toolu_1".into(),
                    content: "done".into(),
                    is_error: false,
                    stopped: None,
                    files: vec![],
                },
                CliEvent::SubagentResult(SubagentResultLine {
                    tool_use_id: "toolu_1".into(),
                    agent_id: Some("a9c".into()),
                    agent_type: Some("general-purpose".into()),
                    status: Some("completed".into()),
                    resolved_model: Some("claude-haiku-5-5".into()),
                    total_tool_use_count: Some(6),
                }),
            ]
        );

        // Missing ids or unknown subtypes are ignored, never fatal.
        assert_eq!(
            parse_line(r#"{"type":"system","subtype":"task_started"}"#),
            vec![]
        );
        assert_eq!(
            parse_line(r#"{"type":"system","subtype":"task_updated"}"#),
            vec![]
        );
        assert_eq!(
            parse_line(r#"{"type":"system","subtype":"task_future","x":1}"#),
            vec![]
        );
    }

    #[test]
    fn can_use_tool_says_if_it_needs_the_user_and_which_agent_asks() {
        let l = |flag: &str| {
            format!(
                r#"{{"type":"control_request","request_id":"r","request":{{"subtype":"can_use_tool","tool_name":"X","input":{{}}{flag}}}}}"#
            )
        };
        let flag = |l: String| match parse_line(&l).pop() {
            Some(CliEvent::CanUseTool(a)) => a.requires_user_interaction,
            other => panic!("{other:?}"),
        };
        assert!(flag(l(r#","requires_user_interaction":true"#)));
        assert!(!flag(l("")));
        let agent = |l: String| match parse_line(&l).pop() {
            Some(CliEvent::CanUseTool(a)) => a.agent_id,
            other => panic!("{other:?}"),
        };
        assert_eq!(agent(l(r#","agent_id":"a9c""#)).as_deref(), Some("a9c"));
        assert_eq!(agent(l("")), None);
        // What a newer CLI says beside that is kept by its name.
        let unknown = |l: String| match parse_line(&l).pop() {
            Some(CliEvent::CanUseTool(a)) => a.unknown,
            other => panic!("{other:?}"),
        };
        let more = r#","blocked_path":"/etc/x","permission_suggestions":[],"later":null,
            "decision_reason_type":"subcommandResults","auto_mode_offered":true"#
            .replace('\n', "");
        assert_eq!(
            unknown(l(&more)),
            [("blocked_path".to_owned(), "/etc/x".into())]
        );
        for recorded in ["ask", "deny"] {
            let path = format!(
                "{}/../../dev/fixtures/claude/{recorded}.ndjson",
                env!("CARGO_MANIFEST_DIR")
            );
            let text = std::fs::read_to_string(path).unwrap();
            let asks = text.lines().filter(|l| l.contains(r#""can_use_tool""#));
            let asks: Vec<_> = asks.map(|l| unknown(l.to_owned())).collect();
            assert_eq!(asks, [vec![]], "{recorded}");
        }
    }

    #[test]
    fn rate_limit_event_reads_unified_windows_and_ignores_unknown_or_bad_entries() {
        let line = r#"{"type":"rate_limit_event","rate_limit_info":{"rateLimitType":"five_hour","status":"allowed_warning","resetsAt":1800000000,"isUsingOverage":false,"overageStatus":"rejected","overageDisabledReason":"redacted","future":42,"unifiedWindows":{"five_hour":{"resetsAt":1800000000,"status":"allowed_warning","surpassedThreshold":0.9,"utilization":0.95},"seven_day":{"resetsAt":1800604800,"status":"allowed","utilization":0.5},"broken":{"resetsAt":"nope","utilization":0.2}}}}"#;
        assert_eq!(
            parse_line(line),
            vec![CliEvent::RateLimit(vec![
                UsageWindow {
                    id: "five_hour".into(),
                    label: "Current session".into(),
                    group: None,
                    used: 0.95,
                    resets_at: Some(1_800_000_000_000),
                },
                UsageWindow {
                    id: "seven_day".into(),
                    label: "This week".into(),
                    group: None,
                    used: 0.5,
                    resets_at: Some(1_800_604_800_000),
                },
            ])]
        );
        // Fallback when unifiedWindows is absent, and never fatal on empty/missing info.
        let top = r#"{"type":"rate_limit_event","rate_limit_info":{"rateLimitType":"five_hour","resetsAt":1800000000,"status":"allowed","utilization":0.4}}"#;
        assert_eq!(
            parse_line(top),
            vec![CliEvent::RateLimit(vec![UsageWindow {
                id: "five_hour".into(),
                label: "Current session".into(),
                group: None,
                used: 0.4,
                resets_at: Some(1_800_000_000_000),
            }])]
        );
        assert_eq!(parse_line(r#"{"type":"rate_limit_event"}"#), vec![]);
        assert_eq!(
            parse_line(r#"{"type":"rate_limit_event","rate_limit_info":{"unifiedWindows":{}}}"#),
            vec![]
        );
    }

    #[test]
    fn init_keeps_slash_commands_skills_and_terminal_commands_defensively() {
        let line = r#"{"type":"system","subtype":"init","session_id":"s1","model":"claude-haiku-5-5","tools":["Read"],"slash_commands":["compact","verify",42,null],"skills":["verify"],"terminal_slash_commands":["doctor"],"unknown_future":true}"#;
        assert_eq!(
            parse_line(line),
            vec![CliEvent::Init {
                session_id: "s1".into(),
                model: Some("claude-haiku-5-5".into()),
                tools: vec!["Read".into()],
                slash_commands: vec!["compact".into(), "verify".into()],
                skills: vec!["verify".into()],
                terminal_slash_commands: vec!["doctor".into()],
            }]
        );
        // Missing or wrong-typed command arrays default to empty, never fatal.
        let minimal =
            r#"{"type":"system","subtype":"init","session_id":"s2","slash_commands":"bad"}"#;
        assert_eq!(
            parse_line(minimal),
            vec![CliEvent::Init {
                session_id: "s2".into(),
                model: None,
                tools: vec![],
                slash_commands: vec![],
                skills: vec![],
                terminal_slash_commands: vec![],
            }]
        );
    }

    #[test]
    fn commands_changed_prefers_menu_description_and_ignores_bad_entries() {
        let line = r#"{"type":"system","subtype":"commands_changed","commands":[{"name":"compact","description":"Free up context\nsecond line","argumentHint":"<instructions>"},{"name":"/verify","description":"Very long prompt trigger","menuDescription":"Try your change","argumentHint":""},{"name":""},{"not_a_name":1}]}"#;
        assert_eq!(
            parse_line(line),
            vec![CliEvent::CommandsChanged(vec![
                CommandMeta {
                    name: "compact".into(),
                    description: Some("Free up context".into()),
                    argument_hint: Some("<instructions>".into()),
                },
                CommandMeta {
                    name: "verify".into(),
                    description: Some("Try your change".into()),
                    argument_hint: None,
                },
            ])]
        );
        assert_eq!(
            parse_line(r#"{"type":"system","subtype":"commands_changed","commands":[]}"#),
            vec![]
        );
        assert_eq!(
            parse_line(r#"{"type":"system","subtype":"commands_changed"}"#),
            vec![]
        );
    }

    #[test]
    fn assistant_and_result_extract_actual_reply_model_and_ignore_synthetic() {
        let start = r#"{"type":"stream_event","event":{"type":"message_start","message":{"model":"claude-sonnet-5-5"}}}"#;
        assert_eq!(
            parse_line(start),
            vec![CliEvent::AssistantModel("claude-sonnet-5-5".into())]
        );

        let asst = r#"{"type":"assistant","message":{"model":"claude-sonnet-5-5","content":[{"type":"text","text":"OK"}]},"uuid":"u1"}"#;
        assert_eq!(
            parse_line(asst),
            vec![
                CliEvent::AssistantModel("claude-sonnet-5-5".into()),
                CliEvent::AssistantText("OK".into()),
                CliEvent::MessageUuid("u1".into()),
            ]
        );

        // Local commands (`/model`) emit `<synthetic>` — must NOT override the real init model.
        let synth = r#"{"type":"assistant","message":{"model":"<synthetic>","content":[{"type":"text","text":"Current model"}]}}"#;
        assert_eq!(
            parse_line(synth),
            vec![CliEvent::AssistantText("Current model".into())]
        );

        let res = r#"{"type":"result","is_error":false,"result":"OK","modelUsage":{"claude-haiku-5-5":{"outputTokens":10,"costUSD":0.001},"claude-sonnet-5-5":{"canonicalModel":"claude-sonnet-5-5","outputTokens":40,"costUSD":0.05}}}"#;
        match parse_line(res).pop() {
            Some(CliEvent::Result { model, .. }) => {
                assert_eq!(model.as_deref(), Some("claude-sonnet-5-5"));
            }
            other => panic!("expected Result, got {other:?}"),
        }
    }
}

#[cfg(test)]
mod delta_tests {
    use super::*;

    #[test]
    fn the_typed_delta_path_reads_lines_as_the_json_tree_does() {
        let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../../dev/fixtures/claude");
        let mut lines: Vec<String> = std::fs::read_dir(fixtures)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "ndjson"))
            .flat_map(|p| {
                let text = std::fs::read_to_string(p).unwrap();
                text.lines().map(str::to_owned).collect::<Vec<_>>()
            })
            .collect();
        for (parent, delta) in [
            ("null", r#"{"type":"text_delta","text":"a \"b\" é"}"#),
            (r#""toolu_1""#, r#"{"type":"text_delta","text":"sub"}"#),
            (r#""""#, r#"{"type":"text_delta","text":"sub"}"#),
            ("null", r#"{"type":"input_json_delta","partial_json":"{"}"#),
            ("null", r#"{"type":"text_delta"}"#),
        ] {
            lines.push(format!(
                r#"{{"type":"stream_event","parent_tool_use_id":{parent},"event":{{"type":"content_block_delta","index":0,"delta":{delta}}}}}"#
            ));
        }
        let mut typed = 0;
        for line in &lines {
            if let Some(events) = parse_block_delta(line) {
                assert_eq!(
                    events,
                    parse_tree(serde_json::from_str(line).unwrap()),
                    "{line}"
                );
                typed += 1;
            }
        }
        assert!(typed > 5, "recorded deltas take the typed path: {typed}");
    }

    #[test]
    fn an_exit_code_is_read_from_the_summary() {
        use ShellStatus::{Done, Failed, Stopped};
        for (status, summary, expected) in [
            (
                "completed",
                "Background command \"Build\" completed (exit code 0)",
                (Done, Some(0)),
            ),
            (
                "failed",
                "Background command \"Wait\" failed with exit code 3",
                (Failed, Some(3)),
            ),
            // The description is the model's: a number in it is not the code.
            (
                "failed",
                "Background command \"failed with exit code 7\" ended",
                (Failed, None),
            ),
            (
                "completed",
                "\"completed (exit code 9)\" completed",
                (Done, None),
            ),
            ("completed", "", (Done, None)),
            ("stopped", "was stopped", (Stopped, None)),
        ] {
            assert_eq!(task_end(status, summary), expected, "{status} {summary}");
        }
    }

    #[test]
    fn only_a_backgrounded_task_with_a_file_of_its_own_name_is_told() {
        let started = |back: bool| {
            let line = serde_json::json!({"type": "system", "subtype": "task_started",
                "task_id": "b1", "tool_use_id": "toolu_1", "description": "Wait",
                "is_backgrounded": back, "task_type": "local_bash"});
            parse_line(&line.to_string())
                .iter()
                .any(|e| matches!(e, CliEvent::BackgroundStarted { shell: true, .. }))
        };
        assert!(started(true) && !started(false));
        for (path, named) in [
            ("/tmp/c/tasks/b1.output", true),
            ("/tmp/c/tasks/b2.output", false),
            ("tasks/b1.output", false),
            ("/etc/passwd", false),
        ] {
            assert_eq!(output_path(&path.into(), "b1").is_some(), named, "{path}");
        }
    }
}
