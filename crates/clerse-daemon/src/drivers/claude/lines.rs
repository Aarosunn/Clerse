//! Every line we write to `claude`'s stdin.

use clerse_protocol::{AttachmentInput, AttachmentKind};
use serde_json::{Value, json};

/// A message of the user, `content` being what [`user_content`] made.
pub(crate) fn user_line(content: &Value) -> String {
    let v = json!({"type": "user", "message": {"role": "user", "content": content}});
    format!("{v}\n")
}

/// The `content` of the stdin user message. No attachments: the plain string, exactly as before.
/// Otherwise blocks: images first, then one text block per text attachment, then the prompt.
/// Verified against the real CLI: image blocks on stream-json stdin (`dev/fixtures/claude/attach.ndjson`).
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
        let kind = serde_json::to_value(a.kind).unwrap_or_default();
        // ponytail: a file containing `</attachment>` can close its own wrapper; harmless here.
        blocks.push(json!({"type": "text", "text": format!(
            "<attachment kind=\"{}\" name=\"{}\">\n{}\n</attachment>",
            kind.as_str().unwrap_or("file"), a.name.replace('"', "'"), a.data)}));
    }
    blocks.push(json!({"type": "text", "text": prompt}));
    Value::Array(blocks)
}

pub(crate) fn allow_line(request_id: &str, updated_input: Value) -> String {
    control_response(json!({
        "subtype": "success",
        "request_id": request_id,
        "response": {"behavior": "allow", "updatedInput": updated_input},
    }))
}

pub(crate) fn deny_line(request_id: &str, message: &str) -> String {
    control_response(json!({
        "subtype": "success",
        "request_id": request_id,
        "response": {"behavior": "deny", "message": message},
    }))
}

/// Reply for control requests other than `can_use_tool`.
pub(crate) fn unsupported_line(request_id: &str) -> String {
    control_response(json!({
        "subtype": "error",
        "request_id": request_id,
        "error": "unsupported in clerse v0",
    }))
}

fn control_response(response: Value) -> String {
    let mut s = json!({"type": "control_response", "response": response}).to_string();
    s.push('\n');
    s
}

/// `n`: how often this process was asked. A late answer must not pass for the next turn's.
pub(crate) fn context_request_id(n: u64) -> String {
    format!("clerse-ctx-{n}")
}

/// The stdin line asking for the usage. `detail` is explicit: the CLI's default (`full`) makes
/// token-count API calls on every turn end; `summary` answers from the last response's usage.
pub(crate) fn context_request_line(id: &str) -> String {
    let v = json!({"type": "control_request", "request_id": id,
        "request": {"subtype": "get_context_usage", "detail": "summary"}});
    format!("{v}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_context_question_asks_for_the_summary_and_is_numbered() {
        let v: Value =
            serde_json::from_str(context_request_line(&context_request_id(7)).trim()).unwrap();
        assert_eq!(v["request_id"], "clerse-ctx-7");
        assert_eq!(v["request"]["subtype"], "get_context_usage");
        assert_eq!(v["request"]["detail"], "summary");
    }
}
