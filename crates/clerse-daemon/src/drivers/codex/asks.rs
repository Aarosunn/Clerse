//! What Codex asks, as the user is shown it.

use super::translate::{Ask, AskKind, InputQuestion};
use crate::drivers::event::{self, AskId};
use clerse_protocol::{Allow, ToolKind};
use serde_json::{Value, json};

/// `ask` for the permission bridge, under the number `id`; `agent`: the subagent that asks.
///
/// Every ask can only be denied: the card does not show yet all that an allow would cover (several
/// files, a folder to write in, a host).
pub(super) fn present(id: AskId, ask: Ask, agent: Option<String>) -> event::Ask {
    let (kind, tool, input, reason) = match ask.what {
        AskKind::Command {
            input,
            command,
            cwd,
            reason,
            network,
            permissions,
        } => {
            let tool = if input {
                "input for a running command"
            } else {
                "shell"
            };
            let mut shown = json!({ "command": command, "cwd": cwd });
            if let Some(host) = network {
                shown["network"] = json!(host);
            }
            if !permissions.is_null() {
                shown["permissions"] = permissions;
            }
            (ToolKind::Command, tool.to_owned(), shown, reason)
        }
        AskKind::Edit {
            files,
            reason,
            grant_root,
        } => {
            let paths: Vec<_> = files.iter().map(|f| &f.path).collect();
            let mut shown = json!({ "file_path": paths.first(), "files": paths });
            if let Some(folder) = grant_root {
                shown["grant_root"] = json!(folder);
            }
            (ToolKind::Edit, "edit".to_owned(), shown, reason)
        }
        AskKind::Permissions {
            permissions,
            cwd,
            reason,
        } => {
            let shown = json!({ "permissions": permissions, "cwd": cwd });
            let tool = "more rights for this turn".to_owned();
            (ToolKind::Other, tool, shown, reason)
        }
        AskKind::Server {
            server,
            message,
            url,
            meta,
        } => {
            let shown = json!({ "message": message, "url": url, "meta": meta });
            (ToolKind::Other, server, shown, None)
        }
        AskKind::Tool { kind, name, input } => (kind, name, input, None),
        AskKind::Question(questions) => {
            let questions: Vec<_> = questions.iter().map(question).collect();
            let shown = json!({ "questions": questions });
            (ToolKind::Question, "question".to_owned(), shown, None)
        }
    };
    event::Ask {
        id,
        tool_id: ask.tool_id,
        agent,
        tool,
        kind,
        input,
        description: None,
        reason,
        allow: Allow::No,
    }
}

fn question(q: &InputQuestion) -> Value {
    let options = q.options.iter();
    let options: Vec<_> = options
        .map(|o| json!({ "label": o.label, "description": o.description }))
        .collect();
    json!({
        "question": q.question,
        "header": q.header,
        "options": options,
        "multiSelect": q.multiple,
    })
}
