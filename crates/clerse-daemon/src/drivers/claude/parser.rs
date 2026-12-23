//! Parsing `claude`'s stream-json stdout into `CliEvent`s. Defensive: unknown types are ignored.

use crate::data::store::ModelList;
use crate::drivers::event::{
    CommandMeta, Compacting, Said, SubagentResultLine, SubagentToolResultLine, SubagentToolUseLine,
    TaskNotificationLine, TaskProgressLine, TaskStartedLine,
};
use crate::drivers::json;
use crate::drivers::rpc::event::MAX_OUTPUT_BYTES;
use crate::drivers::rpc::message::text_at;
use crate::features::agent_tools;
use clerse_protocol::{
    CUT_MARK, EndReason, FileChange, FilePatch, Model, PatchHunk, RuleSource, ShellStatus,
    ToolKind, ToolStop, UsageWindow,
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
    /// `system` / `status` `compacting`, how that ended (`compact_result`), and `compact_boundary`,
    /// which has the sizes.
    Compacting(Compacting),
    /// `usage` of one call to the model: what it read and wrote, which is what fills the window.
    Filled(u64),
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
    /// The task of the agent that hands over.
    pub from: Option<String>,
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
    /// An `ask` rule raised the request, or may have: whose.
    pub ask_rule: Option<RuleSource>,
    /// A hook asked, alone or beside a rule or a check of the CLI's.
    pub hook_asked: bool,
    /// The CLI's own safety check wants a person's yes, as for a dangerous rm.
    pub safety_check: bool,
    /// The CLI wants no lasting yes offered for this request.
    pub no_always: bool,
    pub requires_user_interaction: bool,
    /// The CLI's id of the agent that asks; `None` for the reply itself.
    pub agent_id: Option<String>,
    /// What else the request says, by the names it has there.
    pub unknown: Vec<(String, Value)>,
}

/// The parts of a `can_use_tool` that [`AskLine`] has or that say nothing about what is asked: the
/// tool's name once more, what Claude would remember for an "always" (Clerse has its own rules), of
/// which sort its reason is, whether only a policy of the program that started the CLI asks, and that
/// it offers the Auto mode.
const ASK_PARTS: &[&str] = &[
    "subtype",
    "tool_use_id",
    "tool_name",
    "display_name",
    "input",
    "description",
    "decision_reason",
    "decision_reason_type",
    "decision_reason_rule_source",
    "ask_rule_source",
    "matched_ask_rule",
    "hook_asked",
    "classifier_approvable",
    "suppress_always_allow_rule",
    "server_policy_ask_only",
    "permission_suggestions",
    "auto_mode_offered",
    "requires_user_interaction",
    "agent_id",
];

/// Whose `ask` rule raised `request`, if one did or may have. By the CLI's text for `ask_rule_source`, an
/// ask rule asks wherever that part is; for `matched_ask_rule` it has a name and no text (2.1.356).
fn ask_rule(request: &Value) -> Option<RuleSource> {
    let says = |part: &str| !matches!(request[part], Value::Null | Value::Bool(false));
    let kind = &request["decision_reason_type"];
    if kind == "rule" {
        Some(rule_source(&request["decision_reason_rule_source"]))
    } else if says("ask_rule_source") || says("matched_ask_rule") {
        Some(rule_source(&request["ask_rule_source"]))
    } else {
        // A command of several parts: with an `ask` rule for one of them it names none (recorded: `ask_rule`).
        (kind == "subcommandResults").then_some(RuleSource::Unnamed)
    }
}

/// Whose settings the CLI's word for them means (the words: CLI 2.1.356; recorded: `projectSettings`).
fn rule_source(word: &Value) -> RuleSource {
    match word.as_str() {
        Some("projectSettings") => RuleSource::Project,
        Some("localSettings") => RuleSource::Local,
        Some("userSettings") => RuleSource::User,
        Some("policySettings") => RuleSource::Managed,
        _ => RuleSource::Other,
    }
}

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

/// The sum of a call's `usage`. `None` without what it read (a newer CLI's shape), and for the lines the
/// CLI writes itself, which have zeros.
fn filled(usage: &Value) -> Option<CliEvent> {
    let n = |k: &str| usage[k].as_u64();
    let read = n("input_tokens")?;
    let rest = [
        "cache_read_input_tokens",
        "cache_creation_input_tokens",
        "output_tokens",
    ];
    let total = (rest.iter()).fold(read, |sum, k| sum.saturating_add(n(k).unwrap_or(0)));
    (total > 0).then_some(CliEvent::Filled(total))
}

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
        "system" if v["subtype"] == "status" && v["status"] == "compacting" => {
            out.push(CliEvent::Compacting(Compacting::Began));
        }
        // Any word but these two is a newer CLI's: what happened is not known.
        "system" if v["subtype"] == "status" && v["compact_result"].is_string() => {
            match v["compact_result"].as_str() {
                Some("success") => out.push(CliEvent::Compacting(Compacting::Done {
                    before: None,
                    after: None,
                })),
                Some("failed") => out.push(CliEvent::Compacting(Compacting::Failed)),
                _ => {}
            }
        }
        "system" if v["subtype"] == "compact_boundary" => {
            let sizes = &v["compact_metadata"];
            out.push(CliEvent::Compacting(Compacting::Done {
                before: sizes["pre_tokens"].as_u64(),
                after: sizes["post_tokens"].as_u64(),
            }));
        }
        "stream_event" => {
            let ev = &v["event"];
            match ev["type"].as_str() {
                Some("message_start") => {
                    if let Some(m) = real_model(&ev["message"]["model"]) {
                        out.push(CliEvent::AssistantModel(m));
                    }
                }
                Some("message_delta") => out.extend(filled(&ev["usage"])),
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
            out.extend(filled(&v["message"]["usage"]));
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
                    ask_rule: ask_rule(r),
                    hook_asked: r["decision_reason_type"] == "hook" || r["hook_asked"] == true,
                    safety_check: r["classifier_approvable"] == false,
                    no_always: r["suppress_always_allow_rule"] == true,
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
                    from: s(&v["origin"]["from"]),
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
/// limit check (a linked View's item was cut to `max` and then grew past it).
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
fn cut_middle(mut s: String, max: usize, mark: &str) -> String {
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
mod tests;

#[cfg(test)]
mod delta_tests;
