//! Every line we write to `claude`'s stdin. Only this file can make a [`Line`], and the one that
//! allows a tool takes a [`Verdict`], which only the permission bridge can make.

use crate::control::permissions::{AWAY, No, Say, Verdict};
use crate::features::attachments::text_block;
use clerse_protocol::{AttachmentInput, AttachmentKind};
use serde_json::{Value, json};

#[derive(Debug, PartialEq)]
pub(crate) struct Line(String);

impl Line {
    fn new(v: &Value) -> Self {
        Self(format!("{v}\n"))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

/// `content`: of [`user_content`].
pub(crate) fn user_line(content: &Value) -> Line {
    Line::new(&json!({"type": "user", "message": {"role": "user", "content": content}}))
}

/// The prompt alone, or blocks: images, text attachments, the prompt (recorded: `attach.ndjson`).
pub(crate) fn user_content(prompt: &str, atts: &[AttachmentInput]) -> Value {
    if atts.is_empty() {
        return json!(prompt);
    }
    let mut blocks = vec![];
    for a in atts.iter().filter(|a| a.kind == AttachmentKind::Image) {
        blocks.push(json!({"type": "image", "source": {"type": "base64",
            "media_type": a.media_type, "data": a.data}}));
    }
    for a in atts.iter().filter(|a| a.kind != AttachmentKind::Image) {
        blocks.push(json!({"type": "text", "text": text_block(a)}));
    }
    blocks.push(json!({"type": "text", "text": prompt}));
    Value::Array(blocks)
}

/// A yes is for this one call: no rule goes to the CLI.
pub(crate) fn answer_line(request_id: &str, input: Value, verdict: Verdict) -> Line {
    match verdict.into_say() {
        Say::Allow { input: changed } => control_response(json!({
            "subtype": "success",
            "request_id": request_id,
            "response": {"behavior": "allow", "updatedInput": changed.unwrap_or(input)},
        })),
        Say::Deny(no) => deny_line(request_id, no_message(&no)),
    }
}

/// What Claude reads as the result of the call.
fn no_message(no: &No) -> &str {
    match no {
        No::Plain => "User denied in Clerse",
        No::Unanswered => "The user declined to answer",
        No::Because(words) => words,
        No::PutOff => "The user put this off: go on without it for now",
        No::TimedOut => "Timed out waiting for approval in Clerse",
        No::Away => AWAY,
        No::TooMany => "Too many requests of this chat already wait for the user in Clerse",
        No::Unasked => "Clerse could not ask the user: its settings cannot be read",
    }
}

pub(crate) fn deny_line(request_id: &str, message: &str) -> Line {
    control_response(json!({
        "subtype": "success",
        "request_id": request_id,
        "response": {"behavior": "deny", "message": message},
    }))
}

/// For control requests other than `can_use_tool`.
pub(crate) fn unsupported_line(request_id: &str) -> Line {
    control_response(json!({
        "subtype": "error",
        "request_id": request_id,
        "error": "unsupported in clerse v0",
    }))
}

fn control_response(response: Value) -> Line {
    Line::new(&json!({"type": "control_response", "response": response}))
}

/// The process takes the next message after it (recorded: `interrupt_text.ndjson`,
/// `interrupt_tool.ndjson`). `n`: how often this process was told.
pub(crate) fn interrupt_line(n: u64) -> Line {
    Line::new(
        &json!({"type": "control_request", "request_id": format!("clerse-stop-{n}"),
        "request": {"subtype": "interrupt"}}),
    )
}

/// Its end is told like any other, as `stopped`, and the CLI starts no turn for it.
pub(crate) fn stop_task_line(task: &str) -> Line {
    Line::new(
        &json!({"type": "control_request", "request_id": format!("clerse-stop-{task}"),
        "request": {"subtype": "stop_task", "task_id": task}}),
    )
}

/// `n`: how often this process was asked. A late answer must not pass for the next turn's.
pub(crate) fn context_request_id(n: u64) -> String {
    format!("clerse-ctx-{n}")
}

/// The CLI's default for `detail` (`full`) calls the API to count tokens.
pub(crate) fn context_request_line(id: &str) -> Line {
    Line::new(&json!({"type": "control_request", "request_id": id,
        "request": {"subtype": "get_context_usage", "detail": "summary"}}))
}

pub(crate) fn usage_request_id(n: u64) -> String {
    format!("clerse-usage-{n}")
}

/// In no public document (tried with 2.1.355). Without `skip_behaviors` the CLI also works out what
/// the use came from.
pub(crate) fn usage_request_line(id: &str) -> Line {
    Line::new(&json!({"type": "control_request", "request_id": id,
        "request": {"subtype": "get_usage", "skip_behaviors": true}}))
}

pub(crate) fn models_request_id(n: u64) -> String {
    format!("clerse-models-{n}")
}

/// Free, and without a message (tried with 2.1.355). Only as a process's first line: what it does
/// in a running chat is not known.
pub(crate) fn models_request_line(id: &str) -> Line {
    Line::new(&json!({"type": "control_request", "request_id": id,
        "request": {"subtype": "initialize"}}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_context_question_asks_for_the_summary_and_is_numbered() {
        let v: Value =
            serde_json::from_str(context_request_line(&context_request_id(7)).as_str()).unwrap();
        assert_eq!(v["request_id"], "clerse-ctx-7");
        assert_eq!(v["request"]["subtype"], "get_context_usage");
        assert_eq!(v["request"]["detail"], "summary");
    }
}
