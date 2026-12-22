//! What Codex asks, as the user is shown it. The one place that says what an allow may be given for,
//! and what an "always" covers (ADR 0029).
//!
//! What is shown is what is approved: every fact of an ask is in the card's input, its files or its
//! details, and an ask that hides something can only be denied ([`Ask::can_allow`]).

use super::diff::file_patch;
use super::translate::{Ask, AskKind, InputQuestion};
use super::wire::ChangeKind;
use crate::drivers::event::{self, AskId};
use clerse_protocol::{Allow, ToolKind};
use serde_json::{Value, json};

/// The names that an allow rule is kept under, so they say all that it covers. In Auto Codex asks
/// when something has to leave its sandbox, whatever tool that is: a rule named after the tool would
/// say less than it allows.
const COMMANDS: &str = "any command outside the sandbox";
const EDITS: &str = "any edit outside the sandbox";

/// Why a card has no "allow".
const HIDDEN: &str =
    "Codex sent something with this that Clerse cannot show, so it can only be denied";

/// `ask` for the permission bridge, under the number `id`; `agent`: the subagent that asks;
/// `folder`: where the chat works.
pub(super) fn present(id: AskId, ask: Ask, agent: Option<String>, folder: &str) -> event::Ask {
    let mut files = Vec::new();
    let mut details = Vec::new();
    // `offer`: what an ask of this kind takes if nothing of it is hidden.
    let (offer, kind, tool, input, cwd, reason) = match ask.what {
        AskKind::Command {
            input,
            command,
            cwd,
            reason,
            network,
            permissions,
        } => {
            let more_rights = !permissions.is_null();
            if more_rights {
                details.push(format!("also gives it these rights: {permissions}"));
            }
            match network {
                Some(host) => {
                    details.extend(command.map(|c| format!("for the command: {c}")));
                    // A rule goes by the host's name, so that has to be readable.
                    let clear = host.chars().all(|c| c.is_ascii_graphic());
                    let offer = match clear && !more_rights && !input {
                        true => Allow::Always,
                        false => Allow::Once,
                    };
                    let tool = format!("network access to {host}");
                    let shown = json!({ "url": host });
                    (offer, ToolKind::Web, tool, shown, cwd.map(Some), reason)
                }
                None => {
                    let (offer, tool) = match (input, more_rights) {
                        (true, _) => (Allow::Once, "input for a running command"),
                        (false, true) => (Allow::Once, COMMANDS),
                        (false, false) => (Allow::Always, COMMANDS),
                    };
                    let shown = json!({ "command": command, "cwd": cwd });
                    let kind = ToolKind::Command;
                    (offer, kind, tool.to_owned(), shown, Some(cwd), reason)
                }
            }
        }
        AskKind::Edit {
            files: asked,
            reason,
            grant_root,
        } => {
            for file in &asked {
                if let ChangeKind::Update {
                    move_path: Some(to),
                } = &file.kind
                {
                    details.push(format!("moves {} to {to}", file.path));
                }
            }
            let offer = match &grant_root {
                Some(folder) => {
                    details.push(format!(
                        "also opens {folder} for writing until this chat's Codex session ends"
                    ));
                    Allow::Once
                }
                None => Allow::Always,
            };
            files.extend(asked.into_iter().map(file_patch));
            let shown = json!({ "file_path": files.first().map(|f| &f.path) });
            let kind = ToolKind::Edit;
            (offer, kind, EDITS.to_owned(), shown, None, reason)
        }
        AskKind::Permissions {
            permissions,
            cwd,
            reason,
        } => {
            let tool = "more rights for this turn".to_owned();
            let shown = json!({ "permissions": permissions });
            let kind = ToolKind::Other;
            (Allow::Once, kind, tool, shown, Some(cwd), reason)
        }
        AskKind::Server {
            server,
            message,
            url,
            meta,
        } => {
            let mut shown = json!({ "message": message });
            if let Some(url) = url {
                shown["url"] = json!(url);
            }
            if !meta.is_null() {
                shown["meta"] = meta;
            }
            (Allow::Once, ToolKind::Other, server, shown, None, None)
        }
        // Codex has no such ask.
        AskKind::Tool { kind, name, input } => (Allow::No, kind, name, input, None, None),
        AskKind::Question(questions) => {
            let questions: Vec<_> = questions.iter().map(question).collect();
            let shown = json!({ "questions": questions });
            let kind = ToolKind::Question;
            (Allow::No, kind, "question".to_owned(), shown, None, None)
        }
    };
    match cwd {
        Some(Some(cwd)) if cwd != folder => details.push(format!("in the folder {cwd}")),
        Some(None) => details.push("Codex did not say in which folder".into()),
        Some(Some(_)) | None => {}
    }
    if !ask.details.is_null() {
        details.push(ask.details.to_string());
    }
    let allow = if ask.can_allow { offer } else { Allow::No };
    if allow == Allow::No && kind != ToolKind::Question {
        details.insert(0, HIDDEN.into());
    }
    // Last, and named: they are the model's words, not ours.
    details.extend(reason.map(|r| format!("Codex says: {r}")));
    event::Ask {
        id,
        tool_id: ask.tool_id,
        agent,
        tool,
        kind,
        input,
        files,
        details,
        description: None,
        reason: None,
        allow,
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

#[cfg(test)]
mod tests {
    use super::super::connection::AskNumber;
    use super::*;
    use crate::drivers::rpc::event::AskedPatch;

    fn shown(what: AskKind, can_allow: bool) -> event::Ask {
        let ask = Ask {
            id: AskNumber::next(),
            tool_id: Some("i".into()),
            can_allow,
            what,
            details: Value::Null,
        };
        present(AskId::next(), ask, None, "/p")
    }

    fn command(network: Option<&str>, permissions: Value) -> AskKind {
        AskKind::Command {
            input: false,
            command: Some("curl x".into()),
            cwd: Some("/p".into()),
            reason: None,
            network: network.map(str::to_owned),
            permissions,
        }
    }

    fn patch(path: &str, kind: ChangeKind) -> AskedPatch {
        AskedPatch {
            path: path.into(),
            kind,
            hunks: Some(vec![]),
        }
    }

    fn edit(grant_root: Option<&str>) -> AskKind {
        let to = Some("/q/b".into());
        AskKind::Edit {
            files: vec![
                patch("/q/a", ChangeKind::Update { move_path: to }),
                patch("/q/c", ChangeKind::Add),
            ],
            reason: Some("because".into()),
            grant_root: grant_root.map(str::to_owned),
        }
    }

    /// The table of ADR 0029, one line per kind of ask. Whatever the kind, an ask that hides
    /// something can only be denied.
    #[test]
    fn every_kind_of_ask_has_its_offer_and_its_name() {
        let rights = json!({ "network": { "enabled": true } });
        let running = AskKind::Command {
            input: true,
            command: Some("y".into()),
            cwd: Some("/p".into()),
            reason: None,
            network: None,
            permissions: Value::Null,
        };
        let more = AskKind::Permissions {
            permissions: rights.clone(),
            cwd: Some("/p".into()),
            reason: None,
        };
        let server = AskKind::Server {
            server: "mail".into(),
            message: "Send?".into(),
            url: None,
            meta: json!({ "to": "all" }),
        };
        let tool = AskKind::Tool {
            kind: ToolKind::Read,
            name: "x".into(),
            input: json!({}),
        };
        let host = "https://a.example";
        use Allow::{Always, No, Once};
        use ToolKind::*;
        for (what, offer, kind, name, input) in [
            (
                command(None, Value::Null),
                Always,
                Command,
                "any command outside the sandbox",
                json!({ "command": "curl x", "cwd": "/p" }),
            ),
            (
                command(None, rights.clone()),
                Once,
                Command,
                "any command outside the sandbox",
                json!({ "command": "curl x", "cwd": "/p" }),
            ),
            (
                running,
                Once,
                Command,
                "input for a running command",
                json!({ "command": "y", "cwd": "/p" }),
            ),
            (
                command(Some(host), Value::Null),
                Always,
                Web,
                "network access to https://a.example",
                json!({ "url": host }),
            ),
            (
                command(Some(host), rights.clone()),
                Once,
                Web,
                "network access to https://a.example",
                json!({ "url": host }),
            ),
            // Cyrillic: it reads as another host.
            (
                command(Some("https://\u{430}.example"), Value::Null),
                Once,
                Web,
                "network access to https://\u{430}.example",
                json!({ "url": "https://\u{430}.example" }),
            ),
            (
                edit(None),
                Always,
                Edit,
                "any edit outside the sandbox",
                json!({ "file_path": "/q/a" }),
            ),
            (
                edit(Some("/q")),
                Once,
                Edit,
                "any edit outside the sandbox",
                json!({ "file_path": "/q/a" }),
            ),
            (
                more,
                Once,
                Other,
                "more rights for this turn",
                json!({ "permissions": rights }),
            ),
            (
                server,
                Once,
                Other,
                "mail",
                json!({ "message": "Send?", "meta": { "to": "all" } }),
            ),
            (tool, No, Read, "x", json!({})),
            (
                AskKind::Question(vec![]),
                No,
                Question,
                "question",
                json!({ "questions": [] }),
            ),
        ] {
            let ask = shown(what.clone(), true);
            let is = (ask.allow, ask.kind, ask.tool.as_str(), &ask.input);
            assert_eq!(is, (offer, kind, name, &input));
            let hides = shown(what, false);
            assert_eq!(hides.allow, No, "{name}");
            let says = hides.details.first().is_some_and(|d| d == HIDDEN);
            assert_eq!(says, kind != Question, "{name}");
        }
    }

    #[test]
    fn what_else_an_allow_covers_is_said() {
        let rights = json!({ "network": { "enabled": true } });
        let elsewhere = |cwd: Option<&str>| AskKind::Command {
            input: false,
            command: Some("ls".into()),
            cwd: cwd.map(str::to_owned),
            reason: Some("I must".into()),
            network: None,
            permissions: Value::Null,
        };
        let more = AskKind::Permissions {
            permissions: rights.clone(),
            cwd: Some("/q".into()),
            reason: Some("I must".into()),
        };
        for (what, details) in [
            (command(None, Value::Null), vec![]),
            (
                command(Some("https://a.example"), rights),
                vec![
                    r#"also gives it these rights: {"network":{"enabled":true}}"#,
                    "for the command: curl x",
                ],
            ),
            (elsewhere(Some("/p")), vec!["Codex says: I must"]),
            (
                elsewhere(Some("/q")),
                vec!["in the folder /q", "Codex says: I must"],
            ),
            (
                elsewhere(None),
                vec!["Codex did not say in which folder", "Codex says: I must"],
            ),
            (more, vec!["in the folder /q", "Codex says: I must"]),
            (
                edit(Some("/q")),
                vec![
                    "moves /q/a to /q/b",
                    "also opens /q for writing until this chat's Codex session ends",
                    "Codex says: because",
                ],
            ),
        ] {
            assert_eq!(shown(what, true).details, details);
        }
        let files = shown(edit(None), true).files;
        let files: Vec<_> = files.iter().map(|f| (&f.path[..], f.change)).collect();
        use clerse_protocol::FileChange::{Added, Edited};
        assert_eq!(files, [("/q/a", Edited), ("/q/c", Added)]);
    }
}
