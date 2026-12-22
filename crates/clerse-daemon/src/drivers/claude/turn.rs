//! What is left of the turn code in the driver.

use clerse_protocol::{AttachmentInput, AttachmentKind, EndReason};
use serde_json::{Value, json};
use tokio::task::JoinHandle;

pub(crate) const STDERR_TAIL_BYTES: usize = 2048;

/// The CLI keeps a task list per session id, and every spawn forks a new session (empty list).
/// We name the list instead (recorded: `btw_tasks.ndjson` vs `btw_fork_notasks.ndjson`), so a
/// chat's plan survives respawns and a btw's TaskUpdate reaches it. Not scrubbed by `scrub_env`.
/// The daemon never reads `~/.claude/tasks`: the plan is built from the stream.
pub(crate) const TASK_LIST_ENV: &str = "CLAUDE_CODE_TASK_LIST_ID";

/// Aborts the task when dropped, so nothing we spawn outlives the owner that created it.
pub(crate) struct AbortOnDrop<T = ()>(pub(crate) JoinHandle<T>);
impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Why a `result` line ended the turn. Shape verified for a 404 (`api_error.ndjson`); an overload
/// that arrives some other way is `CliError` and its text is still shown.
pub(crate) fn classify(is_error: bool, api_status: Option<u16>) -> EndReason {
    match (is_error, api_status) {
        (false, _) => EndReason::Completed,
        (true, Some(529)) => EndReason::Overloaded,
        (true, Some(429)) => EndReason::RateLimited,
        (true, Some(401 | 403)) => EndReason::Auth,
        (true, Some(_)) => EndReason::ApiError,
        (true, None) => EndReason::CliError,
    }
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
