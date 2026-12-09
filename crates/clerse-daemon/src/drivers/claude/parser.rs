//! Parsing `claude`'s stream-json stdout into `CliEvent`s. Defensive: unknown types are ignored.

use clerse_protocol::UsageWindow;
use serde_json::Value;

const MAX_TOOL_RESULT_BYTES: usize = 4096;

#[derive(Debug, PartialEq)]
pub enum CliEvent {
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
    /// The `uuid` of a top-level `assistant` line: the last one of a turn is the point a fork
    /// resumes at (`--resume-session-at`).
    MessageUuid(String),
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        content: String,
        is_error: bool,
    },
    CanUseTool(AskLine),
    /// The CLI's answer to a control request WE sent (`response` is `None` for `subtype: "error"`).
    /// Recorded: `fixtures/claude/context_usage.json` (see `features/context.rs`).
    ControlResponse {
        request_id: String,
        response: Option<Value>,
    },
    /// Any other control request subtype; must still be answered or claude waits forever.
    OtherControl {
        request_id: String,
    },
    /// Plan rate-limit windows from a `rate_limit_event` line (`unifiedWindows`).
    RateLimit(Vec<(String, UsageWindow)>),
    Result {
        text: String,
        is_error: bool,
        session_id: Option<String>,
        cost_usd: Option<f64>,
        usage: Value,
        /// The CLI's `api_error_status` when it is a number (recorded: `api_error.ndjson`, 404).
        api_status: Option<u16>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandMeta {
    pub name: String,
    pub description: Option<String>,
    pub argument_hint: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct AskLine {
    pub request_id: String,
    pub tool_use_id: Option<String>,
    pub tool_name: String,
    pub input: Value,
    pub description: Option<String>,
    pub decision_reason: Option<String>,
    pub requires_user_interaction: bool,
}

/// The CLI's texts for a `--resume` / `--resume-session-at` it cannot satisfy: the session is gone,
/// or the uuid is not in it (the second is from the 2.1.332 binary's strings, not recorded).
pub(crate) fn is_resume_miss(text: &str) -> bool {
    text.contains("No conversation found") || text.contains("No message found with message.uuid")
}

/// One stdout line → the events we care about. Unknown types/fields are ignored, never fatal.
pub fn parse_line(line: &str) -> Vec<CliEvent> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return vec![];
    };
    let s = |v: &Value| v.as_str().map(str::to_owned);
    let mut out = Vec::new();
    let ty = v["type"].as_str().unwrap_or("");
    // Subagent internals (Task tool) carry the parent's tool_use id; they are not this turn's text.
    if matches!(ty, "assistant" | "user" | "stream_event") && !v["parent_tool_use_id"].is_null() {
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
        "stream_event" => {
            let ev = &v["event"];
            match ev["type"].as_str() {
                Some("content_block_start") if ev["content_block"]["type"] == "text" => {
                    out.push(CliEvent::TextStart)
                }
                Some("content_block_delta") if ev["delta"]["type"] == "text_delta" => {
                    if let Some(t) = s(&ev["delta"]["text"]) {
                        out.push(CliEvent::TextDelta(t));
                    }
                }
                _ => {}
            }
        }
        "assistant" => {
            for block in v["message"]["content"].as_array().into_iter().flatten() {
                match block["type"].as_str() {
                    Some("text") => {
                        if let Some(t) = s(&block["text"]) {
                            out.push(CliEvent::AssistantText(t));
                        }
                    }
                    Some("tool_use") => out.push(CliEvent::ToolUse {
                        id: s(&block["id"]).unwrap_or_default(),
                        name: s(&block["name"]).unwrap_or_default(),
                        input: block["input"].clone(),
                    }),
                    _ => {}
                }
            }
            if let Some(u) = s(&v["uuid"]) {
                out.push(CliEvent::MessageUuid(u));
            }
        }
        "user" => {
            for block in v["message"]["content"].as_array().into_iter().flatten() {
                if block["type"] == "tool_result" {
                    out.push(CliEvent::ToolResult {
                        tool_use_id: s(&block["tool_use_id"]).unwrap_or_default(),
                        content: tool_result_text(&block["content"]),
                        is_error: block["is_error"].as_bool().unwrap_or(false),
                    });
                }
            }
        }
        "control_request" => {
            let request_id = s(&v["request_id"]).unwrap_or_default();
            let r = &v["request"];
            if r["subtype"] == "can_use_tool" {
                out.push(CliEvent::CanUseTool(AskLine {
                    request_id,
                    tool_use_id: s(&r["tool_use_id"]),
                    tool_name: s(&r["tool_name"]).unwrap_or_default(),
                    input: r["input"].clone(),
                    description: s(&r["description"]),
                    decision_reason: s(&r["decision_reason"]),
                    requires_user_interaction: r["requires_user_interaction"]
                        .as_bool()
                        .unwrap_or(false),
                }));
            } else {
                out.push(CliEvent::OtherControl { request_id });
            }
        }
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
            is_error: v["is_error"].as_bool().unwrap_or(false),
            session_id: s(&v["session_id"]),
            cost_usd: v["total_cost_usd"].as_f64(),
            usage: v["usage"].clone(),
            api_status: v["api_error_status"]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok()),
        }),
        _ => {}
    }
    out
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

/// Parse every valid window in `rate_limit_info.unifiedWindows` (falling back to top-level
/// `rateLimitType` when `unifiedWindows` is absent). Unknown or malformed fields are ignored.
fn parse_rate_limit(info: &Value) -> Vec<(String, UsageWindow)> {
    let parse_entry = |entry: &Value| -> Option<UsageWindow> {
        let utilization = entry["utilization"].as_f64().filter(|u| u.is_finite())?;
        let resets_secs = entry["resetsAt"].as_i64().or_else(|| {
            entry["resetsAt"]
                .as_f64()
                .filter(|n| n.is_finite())
                .map(|n| n as i64)
        })?;
        Some(UsageWindow {
            utilization,
            resets_at: resets_secs.saturating_mul(1000),
            status: entry["status"].as_str().unwrap_or_default().to_owned(),
        })
    };
    let mut out = Vec::new();
    if let Some(windows) = info["unifiedWindows"].as_object() {
        for (name, entry) in windows {
            if let Some(w) = parse_entry(entry) {
                out.push((name.clone(), w));
            }
        }
    }
    if out.is_empty()
        && let Some(name) = info["rateLimitType"].as_str()
        && let Some(w) = parse_entry(info)
    {
        out.push((name.to_owned(), w));
    }
    out
}

/// `tool_result.content` is a string or an array of blocks; keep the text, note anything else.
fn tool_result_text(content: &Value) -> String {
    let full = match content {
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
    };
    truncate(full, MAX_TOOL_RESULT_BYTES)
}

/// `s` cut to at most `max` bytes, the marker included, so the result still passes a `max`
/// limit check (review-p4: a linked View's tab was cut to `max` and then grew past it).
pub(crate) fn truncate(mut s: String, max: usize) -> String {
    const MARK: &str = "\n[truncated by clerse]";
    if s.len() > max {
        let mut cut = max.saturating_sub(MARK.len());
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
        s.push_str(MARK);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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

    #[test]
    fn tool_result_blocks_are_flattened_and_truncated() {
        let v = json!([{"type":"text","text":"a"},{"type":"image"}]);
        assert_eq!(tool_result_text(&v), "a\n[image]");
        let long = tool_result_text(&json!("é".repeat(5000)));
        assert!(long.len() < MAX_TOOL_RESULT_BYTES + 40 && long.ends_with("[truncated by clerse]"));
        // review-p4: the cut text, marker included, stays within the limit (a linked View tab
        // over 256 KiB must not fail every send's attachment check).
        let max = crate::drivers::claude::MAX_TEXT_BYTES as usize;
        for s in ["a".repeat(max + 1), "é".repeat(max)] {
            let cut = truncate(s, max);
            assert!(cut.len() <= max && cut.ends_with("[truncated by clerse]"));
        }
    }

    #[test]
    fn subagent_lines_are_ignored() {
        let sub = |t: &str, body: &str| {
            format!(r#"{{"type":"{t}","parent_tool_use_id":"toolu_1",{body}}}"#)
        };
        let lines = [
            sub(
                "assistant",
                r#""message":{"content":[{"type":"text","text":"inner"}]}"#,
            ),
            sub(
                "stream_event",
                r#""event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"inner"}}"#,
            ),
            sub(
                "user",
                r#""message":{"content":[{"type":"tool_result","tool_use_id":"t","content":"x"}]}"#,
            ),
        ];
        for l in &lines {
            assert_eq!(parse_line(l), vec![], "{l}");
        }
        // The same line with a null parent is the main agent's and is kept.
        let main = lines[0].replace(r#""toolu_1""#, "null");
        assert_eq!(
            parse_line(&main),
            vec![CliEvent::AssistantText("inner".into())]
        );
    }

    #[test]
    fn can_use_tool_carries_requires_user_interaction() {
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
    }

    #[test]
    fn rate_limit_event_reads_unified_windows_and_ignores_unknown_or_bad_entries() {
        let line = r#"{"type":"rate_limit_event","rate_limit_info":{"rateLimitType":"five_hour","status":"allowed_warning","resetsAt":1800000000,"isUsingOverage":false,"overageStatus":"rejected","overageDisabledReason":"redacted","future":42,"unifiedWindows":{"five_hour":{"resetsAt":1800000000,"status":"allowed_warning","surpassedThreshold":0.9,"utilization":0.95},"seven_day":{"resetsAt":1800604800,"status":"allowed","utilization":0.5},"broken":{"resetsAt":"nope","utilization":0.2}}}}"#;
        assert_eq!(
            parse_line(line),
            vec![CliEvent::RateLimit(vec![
                (
                    "five_hour".into(),
                    UsageWindow {
                        utilization: 0.95,
                        resets_at: 1_800_000_000_000,
                        status: "allowed_warning".into(),
                    }
                ),
                (
                    "seven_day".into(),
                    UsageWindow {
                        utilization: 0.5,
                        resets_at: 1_800_604_800_000,
                        status: "allowed".into(),
                    }
                ),
            ])]
        );
        // Fallback when unifiedWindows is absent, and never fatal on empty/missing info.
        let top = r#"{"type":"rate_limit_event","rate_limit_info":{"rateLimitType":"five_hour","resetsAt":1800000000,"status":"allowed","utilization":0.4}}"#;
        assert_eq!(
            parse_line(top),
            vec![CliEvent::RateLimit(vec![(
                "five_hour".into(),
                UsageWindow {
                    utilization: 0.4,
                    resets_at: 1_800_000_000_000,
                    status: "allowed".into(),
                }
            )])]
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
}
