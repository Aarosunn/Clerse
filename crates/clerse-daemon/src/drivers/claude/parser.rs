use crate::data::store::ModelList;
use crate::drivers::event::{
    CommandMeta, Compacting, SESSION_LIMIT, Said, SubagentResultLine, SubagentToolResultLine,
    SubagentToolUseLine, TaskNotificationLine, TaskProgressLine, TaskStartedLine, WEEK_LIMIT,
};
use crate::drivers::json;
use crate::drivers::rpc::event::{MAX_OUTPUT_BYTES, MAX_WHOLE_BYTES};
use crate::drivers::rpc::message::{text_at, value_at};
use crate::features::agent_tools;
use clerse_protocol::{
    CUT_MARK, EndReason, FileChange, FilePatch, Model, PatchCut, PatchHunk, RuleSource,
    ShellStatus, ToolKind, ToolStop, UsageWindow,
};
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::borrow::Cow;
use std::path::PathBuf;

const UNREADABLE_END: &str =
    "Clerse could not read how Claude ended this reply, so its end may be missing";

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum CommandIs {
    Queued,
    Started,
    Completed,
    Cancelled,
    Refused,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CliEvent {
    Init {
        session_id: String,
        model: Option<String>,
        tools: Vec<String>,
        slash_commands: Vec<String>,
        skills: Vec<String>,
        terminal_slash_commands: Vec<String>,
        version: Option<String>,
    },
    CommandsChanged(Vec<CommandMeta>),
    TextStart,
    TextDelta(String),
    AssistantText(String),
    ThinkingStart,
    ThinkingDelta(String),
    AssistantThinking(String),
    /// The model that answered. It may differ from `Init.model` (ADR 0013; recorded:
    /// `mode_plan.ndjson`).
    AssistantModel(String),
    MessageUuid(String),
    MessageStart,
    ToolStart {
        id: String,
        name: String,
    },
    ToolInput(String),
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
        files: Vec<FilePatch>,
    },
    CanUseTool(AskLine),
    /// `Err`: the CLI answered with an error (recorded: `context_usage.json`).
    ControlResponse {
        request_id: String,
        response: Result<Value, String>,
    },
    BridgeState {
        state: String,
        detail: Option<String>,
    },
    Lifecycle {
        id: String,
        now: CommandIs,
        session: Option<String>,
    },
    OtherControl {
        request_id: String,
    },
    UnreadControl {
        request_id: String,
    },
    /// An answer to it does nothing any more (recorded: `interrupt_ask.ndjson`).
    AskGone {
        request_id: String,
    },
    RateLimit(Vec<UsageWindow>),
    SubagentToolUse(Box<SubagentToolUseLine>),
    SubagentToolResult(SubagentToolResultLine),
    /// The task of the subagent of the call `call`, or its own words: whole messages, never deltas
    /// (recorded: `subagent_forwarded.ndjson`).
    SubagentSaid {
        call: String,
        said: Said,
    },
    TaskStarted(TaskStartedLine),
    TaskProgress(TaskProgressLine),
    TaskUpdated {
        task_id: String,
        status: Option<String>,
        background: bool,
    },
    TaskNotification(TaskNotificationLine),
    BackgroundStarted {
        task: String,
        call: Option<String>,
        title: String,
        shell: bool,
    },
    BackgroundOutput {
        task: String,
        path: PathBuf,
    },
    AgentsOpen(Vec<String>),
    TaskEnded {
        task: String,
        run: Option<String>,
        status: ShellStatus,
        exit_code: Option<i32>,
        output: Option<PathBuf>,
    },
    Requesting,
    Compacting(Compacting),
    CompactBoundary {
        before: Option<u64>,
        after: Option<u64>,
    },
    CompactDone {
        uuid: String,
    },
    Filled(u64),
    SubagentResult(SubagentResultLine),
    Result {
        text: String,
        is_error: bool,
        aborted: bool,
        session_id: Option<String>,
        cost_usd: Option<f64>,
        usage: Value,
        /// When it is a number (recorded: `api_error.ndjson`, 404).
        api_status: Option<u16>,
        /// This turn's alone: `cost_usd` can include what the session had spent before (recorded:
        /// `resume.ndjson`).
        turn_cost_usd: Option<f64>,
        model: Option<String>,
        /// Tool calls the CLI itself refused (recorded: `aside_deny.ndjson`).
        denials: usize,
        origin: Option<Origin>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Origin {
    pub run: Option<String>,
    pub from: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AskLine {
    pub request_id: String,
    pub tool_use_id: Option<String>,
    pub tool_name: String,
    pub kind: ToolKind,
    pub input: Value,
    pub description: Option<String>,
    pub decision_reason: Option<String>,
    pub ask_rule: Option<RuleSource>,
    pub hook_asked: bool,
    pub safety_check: bool,
    pub no_always: bool,
    pub requires_user_interaction: bool,
    pub agent_id: Option<String>,
    pub unknown: Vec<(String, Value)>,
}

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

fn is_set(part: &Value) -> bool {
    !matches!(part, Value::Null | Value::Bool(false))
}

fn ask_rule(request: &Value) -> Option<RuleSource> {
    let says = |part: &str| is_set(&request[part]);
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

/// The session is gone, or the uuid is not in it (recorded: `gone.ndjson`, `gone_uuid.ndjson`).
pub(crate) fn is_resume_miss(text: &str) -> bool {
    text.contains("No conversation found") || text.contains("No message found with message.uuid")
}

/// With it an agent sends its report to whoever started it (recorded: `agent_nested.ndjson`).
const HAND_BACK: &str = "SubagentHandback";

/// The CLI gives no API status then (recorded: `not_logged_in.ndjson`).
const NOT_LOGGED_IN: &str = "Not logged in";

const COMPACT_IS_DONE: &str = "<local-command-stdout>Compacted";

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

fn parse_block_delta(line: &str) -> Option<Vec<CliEvent>> {
    #[derive(Deserialize)]
    struct Line<'a> {
        #[serde(borrow, rename = "type")]
        ty: Cow<'a, str>,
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
        partial_json: Option<String>,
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
        Some("input_json_delta") => said(d.partial_json).map(CliEvent::ToolInput),
        _ => None,
    };
    Some(ev.into_iter().collect())
}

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

#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) enum RowRead {
    #[default]
    Whole,
    Mended,
    Broken,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct SessionRow {
    #[serde(skip)]
    pub read: RowRead,
    #[serde(skip)]
    pub written: usize,
    #[serde(rename = "type")]
    pub kind: Value,
    pub subtype: Value,
    pub uuid: Value,
    #[serde(deserialize_with = "even_null")]
    pub parent_uuid: Option<Value>,
    pub logical_parent_uuid: Value,
    pub timestamp: Value,
    pub entrypoint: Value,
    pub is_sidechain: Value,
    pub is_meta: Value,
    pub is_compact_summary: Value,
    pub is_api_error_message: Value,
    pub api_error_status: Value,
    pub thinking_duration_ms: Value,
    pub custom_title: Value,
    pub ai_title: Value,
    pub compact_metadata: Value,
    pub message: Value,
    pub attachment: Value,
    pub origin: Value,
    pub tool_use_result: Value,
}

fn even_null<'de, D: Deserializer<'de>>(field: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(field).map(Some)
}

impl SessionRow {
    fn of_broken(line: &[u8]) -> Self {
        let value = |key| value_at::<Value>(line, &[key]);
        Self {
            read: RowRead::Broken,
            uuid: value("uuid").unwrap_or_default(),
            parent_uuid: value("parentUuid"),
            logical_parent_uuid: value("logicalParentUuid").unwrap_or_default(),
            ..Default::default()
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct RowOrigin {
    #[serde(skip)]
    pub is_broken: bool,
    #[serde(rename = "type")]
    pub kind: Value,
    pub timestamp: Value,
    pub entrypoint: Value,
    pub is_sidechain: Value,
    pub attachment: Value,
}

impl RowOrigin {
    fn of_broken(line: &[u8]) -> Self {
        let value = |key| value_at::<Value>(line, &[key]).unwrap_or_default();
        Self {
            is_broken: true,
            kind: value("type"),
            timestamp: value("timestamp"),
            entrypoint: value("entrypoint"),
            is_sidechain: value("isSidechain"),
            attachment: value("attachment"),
        }
    }
}

pub(crate) fn row_origins(line: &[u8]) -> Vec<RowOrigin> {
    rows_of(line, RowOrigin::of_broken).0
}

pub(crate) fn session_rows(line: &[u8]) -> Vec<SessionRow> {
    let (mut rows, mended_from) = rows_of(line, SessionRow::of_broken);
    for row in &mut rows[mended_from..] {
        if row.read == RowRead::Whole {
            row.read = RowRead::Mended;
        }
    }
    rows
}

fn rows_of<R: DeserializeOwned>(line: &[u8], of_broken: fn(&[u8]) -> R) -> (Vec<R>, usize) {
    let mut rows = vec![];
    let rest = whole_rows(line, &mut rows);
    let begun = rows.len();
    if rest.is_empty() {
        return (rows, begun);
    }
    let mended = json::mend(rest);
    let mut rest = whole_rows(mended.as_deref().map_or(rest, str::as_bytes), &mut rows);
    while !rest.is_empty() {
        let (part, behind) = rest.split_at(next_row(rest).unwrap_or(rest.len()));
        rows.push(of_broken(part));
        rest = whole_rows(behind, &mut rows);
    }
    let mended_from = if mended.is_some() { begun } else { rows.len() };
    (rows, mended_from)
}

fn whole_rows<'a, R: DeserializeOwned>(line: &'a [u8], rows: &mut Vec<R>) -> &'a [u8] {
    let mut stream = serde_json::Deserializer::from_slice(line).into_iter();
    rows.extend(stream.by_ref().map_while(Result::ok));
    line[stream.byte_offset()..].trim_ascii()
}

fn next_row(cut: &[u8]) -> Option<usize> {
    let is_row = |at: &usize| {
        let mut stream =
            serde_json::Deserializer::from_slice(&cut[*at..]).into_iter::<IgnoredAny>();
        let is_whole = matches!(stream.next(), Some(Ok(_)));
        let behind = cut[*at + stream.byte_offset()..].trim_ascii_start();
        is_whole && !matches!(behind.first(), Some(b',' | b']' | b'}'))
    };
    let opens = |at: &usize| {
        let inside = cut[*at..].strip_prefix(b"{").map(<[u8]>::trim_ascii_start);
        inside.is_some_and(|inside| inside.starts_with(b"\""))
    };
    (1..cut.len()).filter(opens).find(is_row)
}

pub(crate) fn session_events(row: &SessionRow) -> Vec<CliEvent> {
    let mut events = match row.kind.as_str() {
        Some("assistant") => assistant_line(&row.message),
        Some("user") => tool_results(&row.message, &row.tool_use_result, &Value::Null),
        _ => vec![],
    };
    events.shrink_to_fit();
    events
}

pub(crate) fn is_refused(result: &Value) -> bool {
    result["is_error"] == true && stopped_by_words(&result_text(&result["content"])).is_some()
}

pub(crate) fn stopped_by_words(result: &str) -> Option<ToolStop> {
    if !result.starts_with(REFUSED) {
        return None;
    }
    Some(
        match result.contains("this call was stopped while running") {
            true => ToolStop::DuringRun,
            false => ToolStop::BeforeRun,
        },
    )
}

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

fn parse_part(line: &str) -> Vec<CliEvent> {
    let text = |path: &[&str]| text_at(line.as_bytes(), path);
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

fn parse_tree(v: Value) -> Vec<CliEvent> {
    let ty = v["type"].as_str().unwrap_or("");
    if matches!(ty, "assistant" | "user" | "stream_event") && !v["parent_tool_use_id"].is_null() {
        return subagent_line(&v, ty);
    }
    // On an API error the CLI writes the error's text as a message first, then the `result` with
    // the same text (recorded: `api_error.ndjson`).
    if ty == "assistant" && v["is_api_error_message"] == true {
        return vec![];
    }
    match ty {
        "system" => system_line(&v),
        "stream_event" => stream_event(&v["event"]),
        "assistant" => {
            let mut events = assistant_line(&v["message"]);
            events.extend(s(&v["uuid"]).map(CliEvent::MessageUuid));
            events
        }
        "user" => user_line(&v),
        "control_request" => vec![control_request(&v)],
        "control_cancel_request" => vec![CliEvent::AskGone {
            request_id: s(&v["request_id"]).unwrap_or_default(),
        }],
        "control_response" => {
            let r = &v["response"];
            vec![CliEvent::ControlResponse {
                request_id: s(&r["request_id"]).unwrap_or_default(),
                response: match r["subtype"] == "success" {
                    true => Ok(r["response"].clone()),
                    false => Err(s(&r["error"]).unwrap_or_default()),
                },
            }]
        }
        "rate_limit_event" => {
            let windows = parse_rate_limit(&v["rate_limit_info"]);
            (!windows.is_empty())
                .then_some(CliEvent::RateLimit(windows))
                .into_iter()
                .collect()
        }
        "result" => vec![result_line(&v)],
        "command_lifecycle" => lifecycle(&v).into_iter().collect(),
        _ => vec![],
    }
}

fn lifecycle(v: &Value) -> Option<CliEvent> {
    let now = match v["state"].as_str()? {
        "queued" => CommandIs::Queued,
        "started" if v["wakeup_source"].is_null() => CommandIs::Started,
        "completed" => CommandIs::Completed,
        "cancelled" => CommandIs::Cancelled,
        "discarded" | "refused" => CommandIs::Refused,
        _ => return None,
    };
    Some(CliEvent::Lifecycle {
        id: id(&v["command_uuid"])?,
        now,
        session: id(&v["session_id"]),
    })
}

fn s(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

fn id(v: &Value) -> Option<String> {
    s(v).filter(|x| !x.is_empty())
}

fn tool_uses(v: &Value) -> Option<u32> {
    v["usage"]["tool_uses"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
}

fn subagent_line(v: &Value, ty: &str) -> Vec<CliEvent> {
    let mut out = Vec::new();
    let Some(parent) = id(&v["parent_tool_use_id"]) else {
        return out;
    };
    let say = |said| CliEvent::SubagentSaid {
        call: parent.clone(),
        said,
    };
    let content = v["message"]["content"].as_array().into_iter().flatten();
    match ty {
        "assistant" => {
            let words = v["is_api_error_message"] != true;
            for block in content {
                match block["type"].as_str() {
                    Some("text") if words => {
                        if let Some(t) = said(s(&block["text"])) {
                            out.extend([Said::TextStart, Said::Text(t), Said::BlockEnd].map(say));
                        }
                    }
                    Some("thinking") => {
                        if let Some(t) = said(s(&block["thinking"])) {
                            out.extend([Said::Thinking(t), Said::BlockEnd].map(say));
                        }
                    }
                    Some("tool_use") if block["name"] == HAND_BACK => {
                        if let Some(t) = said(s(&block["input"]["message"])) {
                            out.extend([Said::TextStart, Said::Text(t), Said::BlockEnd].map(say));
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
                            model: s(&v["message"]["model"]),
                            agent_id: s(&v["agent_id"]),
                            subagent_type: s(&v["subagent_type"]),
                            task_description: s(&v["task_description"]),
                        })));
                    }
                    _ => {}
                }
            }
        }
        "user" => {
            for block in content {
                if block["type"] == "text" {
                    out.extend(said(s(&block["text"])).map(|t| say(Said::Prompt(t))));
                } else if block["type"] == "tool_result" {
                    let stopped = stopped(&v["tool_result_meta"], &block["tool_use_id"]);
                    let text = own_words(result_text(&block["content"]), stopped);
                    let (content, whole) = kept_and_whole(text, false);
                    out.push(CliEvent::SubagentToolResult(SubagentToolResultLine {
                        parent_tool_use_id: parent.clone(),
                        tool_use_id: s(&block["tool_use_id"]).unwrap_or_default(),
                        content,
                        whole,
                        is_error: block["is_error"].as_bool().unwrap_or(false),
                        stopped,
                        files: file_patch(&v["tool_use_result"]).into_iter().collect(),
                    }));
                }
            }
        }
        _ => {}
    }
    out
}

fn system_line(v: &Value) -> Vec<CliEvent> {
    let mut out = Vec::new();
    let (task_id, tool_use_id) = (id(&v["task_id"]), id(&v["tool_use_id"]));
    let names_a_task = task_id.is_some() || tool_use_id.is_some();
    match v["subtype"].as_str().unwrap_or_default() {
        "init" => {
            if let Some(session_id) = s(&v["session_id"]) {
                let strings = |field: &str| -> Vec<String> {
                    (v[field].as_array().into_iter().flatten())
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
                    version: s(&v["claude_code_version"]),
                });
            }
        }
        "bridge_state" => out.push(CliEvent::BridgeState {
            state: s(&v["state"]).unwrap_or_default(),
            detail: s(&v["detail"]),
        }),
        "commands_changed" => {
            let cmds = parse_commands_changed(&v["commands"]);
            if !cmds.is_empty() {
                out.push(CliEvent::CommandsChanged(cmds));
            }
        }
        "task_started" => {
            let background = v["is_backgrounded"] == true;
            if let (true, Some(task)) = (background, &task_id) {
                out.push(CliEvent::BackgroundStarted {
                    task: task.clone(),
                    call: tool_use_id.clone(),
                    title: s(&v["description"]).unwrap_or_default(),
                    shell: v["task_type"] == "local_bash",
                });
            }
            if names_a_task {
                out.insert(
                    0,
                    CliEvent::TaskStarted(TaskStartedLine {
                        task_id,
                        tool_use_id,
                        description: s(&v["description"]),
                        subagent_type: s(&v["subagent_type"]),
                        task_type: s(&v["task_type"]),
                        background,
                    }),
                );
            }
        }
        "task_progress" if names_a_task => {
            out.push(CliEvent::TaskProgress(TaskProgressLine {
                task_id,
                tool_use_id,
                description: s(&v["description"]),
                subagent_type: s(&v["subagent_type"]),
                tool_uses: tool_uses(v),
            }));
        }
        "background_tasks_changed" => {
            let tasks = v["tasks"].as_array().into_iter().flatten();
            let agents = tasks.filter(|t| t["task_type"] != "local_bash");
            out.push(CliEvent::AgentsOpen(
                agents.filter_map(|t| s(&t["task_id"])).collect(),
            ));
        }
        "task_updated" => {
            if let Some(task_id) = task_id {
                let patch = &v["patch"];
                out.push(CliEvent::TaskUpdated {
                    task_id,
                    status: s(&patch["status"]).or_else(|| s(&v["status"])),
                    background: patch["is_backgrounded"] == true,
                });
            }
        }
        "task_notification" => {
            if let Some(task) = task_id.clone() {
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
            if names_a_task {
                out.insert(
                    0,
                    CliEvent::TaskNotification(TaskNotificationLine {
                        task_id,
                        tool_use_id,
                        status: s(&v["status"]),
                        tool_uses: tool_uses(v),
                    }),
                );
            }
        }
        "status" if v["status"] == "requesting" => out.push(CliEvent::Requesting),
        "status" if v["status"] == "compacting" => {
            out.push(CliEvent::Compacting(Compacting::Began));
        }
        "status" => match v["compact_result"].as_str() {
            Some("success") => out.push(CliEvent::Compacting(Compacting::Done {
                before: None,
                after: None,
            })),
            Some("failed") => out.push(CliEvent::Compacting(Compacting::Failed)),
            _ => {}
        },
        "compact_boundary" => {
            let sizes = &v["compact_metadata"];
            out.push(CliEvent::CompactBoundary {
                before: sizes["pre_tokens"].as_u64(),
                after: sizes["post_tokens"].as_u64(),
            });
        }
        _ => {}
    }
    out
}

fn stream_event(ev: &Value) -> Vec<CliEvent> {
    let block = &ev["content_block"];
    let delta = &ev["delta"];
    match (
        ev["type"].as_str(),
        block["type"].as_str(),
        delta["type"].as_str(),
    ) {
        (Some("message_start"), ..) => {
            let model = real_model(&ev["message"]["model"]).map(CliEvent::AssistantModel);
            [CliEvent::MessageStart].into_iter().chain(model).collect()
        }
        (Some("message_delta"), ..) => filled(&ev["usage"]).into_iter().collect(),
        (Some("content_block_start"), Some("text"), _) => vec![CliEvent::TextStart],
        (Some("content_block_start"), Some("thinking"), _) => vec![CliEvent::ThinkingStart],
        (Some("content_block_start"), Some("tool_use"), _) => {
            let (id, name) = (s(&block["id"]), s(&block["name"]));
            let start = id
                .zip(name)
                .map(|(id, name)| CliEvent::ToolStart { id, name });
            start.into_iter().collect()
        }
        (Some("content_block_delta"), _, Some("input_json_delta")) => {
            said(s(&delta["partial_json"]))
                .map(CliEvent::ToolInput)
                .into_iter()
                .collect()
        }
        (Some("content_block_delta"), _, Some("text_delta")) => s(&delta["text"])
            .map(CliEvent::TextDelta)
            .into_iter()
            .collect(),
        (Some("content_block_delta"), _, Some("thinking_delta")) => said(s(&delta["thinking"]))
            .map(CliEvent::ThinkingDelta)
            .into_iter()
            .collect(),
        _ => vec![],
    }
}

fn assistant_line(message: &Value) -> Vec<CliEvent> {
    let mut out = Vec::new();
    out.extend(real_model(&message["model"]).map(CliEvent::AssistantModel));
    for block in message["content"].as_array().into_iter().flatten() {
        match block["type"].as_str() {
            Some("text") => out.extend(s(&block["text"]).map(CliEvent::AssistantText)),
            Some("thinking") => {
                out.extend(said(s(&block["thinking"])).map(CliEvent::AssistantThinking));
            }
            Some("tool_use") => {
                let name = s(&block["name"]).unwrap_or_default();
                let (name, kind, input) = call_row(name, block["input"].clone());
                out.push(CliEvent::ToolUse {
                    id: s(&block["id"]).unwrap_or_default(),
                    kind,
                    name,
                    input,
                });
            }
            _ => {}
        }
    }
    out.extend(filled(&message["usage"]));
    out
}

fn tool_results(message: &Value, result: &Value, meta: &Value) -> Vec<CliEvent> {
    (message["content"].as_array().into_iter().flatten())
        .filter(|block| block["type"] == "tool_result")
        .map(|block| {
            let stopped = stopped(meta, &block["tool_use_id"]);
            CliEvent::ToolResult {
                tool_use_id: s(&block["tool_use_id"]).unwrap_or_default(),
                content: own_words(result_text(&block["content"]), stopped),
                is_error: block["is_error"].as_bool().unwrap_or(false),
                stopped,
                files: file_patch(result).into_iter().collect(),
            }
        })
        .collect()
}

fn user_line(v: &Value) -> Vec<CliEvent> {
    let result = &v["tool_use_result"];
    let mut out = tool_results(&v["message"], result, &v["tool_result_meta"]);
    let first_tool_use_id = out.iter().find_map(|event| match event {
        CliEvent::ToolResult { tool_use_id, .. } if !tool_use_id.is_empty() => {
            Some(tool_use_id.clone())
        }
        _ => None,
    });
    if let Some(task) = s(&result["backgroundTaskId"])
        && let Some(path) = output_path(&result["backgroundOutputPath"], &task)
    {
        out.push(CliEvent::BackgroundOutput { task, path });
    }
    out.extend(parse_subagent_result(result, first_tool_use_id).map(CliEvent::SubagentResult));
    out.extend(compact_done(v));
    out
}

fn compact_done(v: &Value) -> Option<CliEvent> {
    let words = v["message"]["content"].as_str()?;
    if v["isReplay"] != true || !words.starts_with(COMPACT_IS_DONE) {
        return None;
    }
    s(&v["uuid"]).map(|uuid| CliEvent::CompactDone { uuid })
}

fn control_request(v: &Value) -> CliEvent {
    let request_id = s(&v["request_id"]).unwrap_or_default();
    let r = &v["request"];
    if r["subtype"] != "can_use_tool" {
        return CliEvent::OtherControl { request_id };
    }
    CliEvent::CanUseTool(AskLine {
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
        no_always: is_set(&r["suppress_always_allow_rule"]),
        requires_user_interaction: r["requires_user_interaction"].as_bool().unwrap_or(false),
        agent_id: id(&r["agent_id"]),
        unknown: (r.as_object().into_iter().flatten())
            .filter(|(name, v)| !v.is_null() && !ASK_PARTS.contains(&name.as_str()))
            .map(|(name, v)| (name.clone(), v.clone()))
            .collect(),
    })
}

fn result_line(v: &Value) -> CliEvent {
    CliEvent::Result {
        // An `error_during_execution` has no `result` (recorded: `gone.ndjson`).
        text: s(&v["result"]).unwrap_or_else(|| {
            (v["errors"].as_array().into_iter().flatten())
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("; ")
        }),
        is_error: (v["is_error"].as_bool())
            .unwrap_or_else(|| (v["subtype"].as_str()).is_some_and(|s| s.starts_with("error"))),
        aborted: (v["terminal_reason"].as_str()).is_some_and(|r| r.starts_with("aborted_")),
        session_id: s(&v["session_id"]),
        cost_usd: v["total_cost_usd"].as_f64(),
        turn_cost_usd: turn_cost(v),
        usage: v["usage"].clone(),
        api_status: (v["api_error_status"].as_u64()).and_then(|n| u16::try_from(n).ok()),
        model: result_model(v),
        denials: v["permission_denials"].as_array().map_or(0, Vec::len),
        origin: match v["origin"]["kind"].as_str() {
            Some("task-notification" | "peer") => Some(Origin {
                run: s(&v["origin"]["runId"]),
                from: s(&v["origin"]["from"]),
            }),
            _ => None,
        },
    }
}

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

fn output_path(v: &Value, task: &str) -> Option<PathBuf> {
    let path = PathBuf::from(v.as_str()?);
    let own = path.file_name()?.to_str()? == format!("{task}.output");
    (own && path.is_absolute()).then_some(path)
}

/// `"<synthetic>"` stands on what the CLI answers itself (recorded: `model_haiku.ndjson`).
fn real_model(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|m| !m.is_empty() && *m != "<synthetic>")
        .map(str::to_owned)
}

fn turn_cost(v: &Value) -> Option<f64> {
    let map = v["model_usage_since_last_result"].as_object()?;
    map.values().map(|entry| entry["costUSD"].as_f64()).sum()
}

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

fn limit_label(name: &str) -> String {
    match name {
        "five_hour" => SESSION_LIMIT.into(),
        "seven_day" => WEEK_LIMIT.into(),
        "seven_day_overage_included" => "This week, extra usage included".into(),
        other => other.replace('_', " "),
    }
}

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

/// The answer to `initialize`, without `default`: that is one of the others. **It has the user's
/// e-mail and organisation too: nothing else of it may be read, kept or logged.**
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

pub(crate) fn task_change(name: &str, input: &Value) -> Option<String> {
    if name != "TaskUpdate" {
        return None;
    }
    let task = match &input["taskId"] {
        Value::Number(n) => Some(n.to_string()),
        text => id(text),
    };
    let task = task.map(|id| format!("#{id}"));
    let words: Vec<_> = task.into_iter().chain(said(s(&input["status"]))).collect();
    (!words.is_empty()).then(|| words.join(" "))
}

pub(super) fn call_row(name: String, input: Value) -> (String, ToolKind, Value) {
    match agent_tools::ours(&name).and_then(|tool| agent_tools::row(tool, &input)) {
        Some((name, kind, input)) => (name.into(), kind, input),
        None => (name.clone(), tool_kind(&name), input),
    }
}

fn said(text: Option<String>) -> Option<String> {
    text.filter(|t| !t.is_empty())
}

fn file_patch(result: &Value) -> Option<FilePatch> {
    let patch = result.get("structuredPatch").filter(|p| !p.is_null())?;
    let hunks = patch_hunks(patch);
    Some(FilePatch {
        path: result["filePath"].as_str()?.to_owned(),
        change: match result["type"].as_str() {
            Some("create") => FileChange::Added,
            _ => FileChange::Edited,
        },
        cut: hunks.is_none().then_some(PatchCut::Unreadable),
        hunks: hunks.unwrap_or_default(),
    })
}

fn patch_hunks(patch: &Value) -> Option<Vec<PatchHunk>> {
    let number = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
    (patch.as_array()?.iter())
        .map(|h| {
            let lines = h["lines"]
                .as_array()?
                .iter()
                .map(|l| l.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()?;
            Some(PatchHunk {
                old_start: number(&h["oldStart"])?,
                new_start: number(&h["newStart"])?,
                lines,
            })
        })
        .collect()
}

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

/// A Stop ended `call` (recorded: `interrupt_tool`, `interrupt_ask`; of an agent's call only
/// `stop_kind`: `interrupt_agents`).
fn stopped(meta: &Value, call: &Value) -> Option<ToolStop> {
    let meta = (meta.as_array()?.iter()).find(|m| m["id"] == *call)?;
    match meta["call_ended"].as_str() {
        Some("stopped_before_run") => Some(ToolStop::BeforeRun),
        Some("stopped_during_run") => Some(ToolStop::DuringRun),
        _ => meta["stop_kind"].is_string().then_some(ToolStop::DuringRun),
    }
}

const REFUSED: &str = "The user doesn't want to proceed";

fn own_words(result: String, stopped: Option<ToolStop>) -> String {
    match stopped {
        Some(_) if result.starts_with(REFUSED) => String::new(),
        _ => result,
    }
}

pub(crate) fn kept_and_whole(output: String, is_command: bool) -> (String, Option<String>) {
    if output.len() <= MAX_OUTPUT_BYTES {
        return (output, None);
    }
    let whole = cut(output, MAX_WHOLE_BYTES, is_command);
    let kept = cut(whole.clone(), MAX_OUTPUT_BYTES, is_command);
    (kept, Some(whole))
}

fn cut(output: String, max: usize, is_command: bool) -> String {
    match is_command {
        true => cut_middle(output, max, CUT_MARK),
        false => truncate(output, max),
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod delta_tests;
