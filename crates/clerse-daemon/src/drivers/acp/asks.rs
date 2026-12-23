//! What agy asks, as the user is shown it. What is shown is what is approved: every fact of an ask
//! is in the card's input, its files or its details, and one that hides something can only be denied
//! ([`Ask::can_allow`]). An allow is for that one call: no card offers an "always".

use super::diff::file_patch;
use super::translate::{Ask, AskKind};
use crate::drivers::codex::asks::questions_shown;
use crate::drivers::event::{self, AskId};
use crate::drivers::rpc::event::InputQuestion;
use clerse_protocol::{Allow, Driver, FilePatch, ToolKind};
use serde_json::{Value, json};
use std::collections::HashSet;

/// Why a card has no "allow".
const HIDDEN: &str =
    "Antigravity sent something with this that Clerse cannot show, so it can only be denied";
const TYPED: &str = "Clerse cannot take typed answers yet, so this can only be declined";
const LEFT_EMPTY: &str =
    "Clerse cannot take typed answers yet, so such a question can only be left empty";
const TWICE: &str = "two answers have the same name, so it can only be declined";
/// agy's own name for "this once" says nothing new.
const ONCE: [&str; 3] = ["allow once", "allow", "yes"];

/// Names in a tool's input that say what the card has under another one (`Tool::input_text` reads them).
const CARD_NAMES: [(&[&str], &str); 6] = [
    (&["CommandLine", "command_line", "cmd"], "command"),
    (&["Cwd", "working_directory"], "cwd"),
    (&["path", "AbsolutePath", "TargetFile"], "file_path"),
    (&["Pattern", "Query"], "pattern"),
    (&["Url"], "url"),
    (&["query"], "query"),
];
/// Names of a text that an edit writes or takes away: its lines are those of the change.
const CONTENTS: [&str; 6] = [
    "content",
    "Content",
    "CodeContent",
    "TargetContent",
    "ReplacementContent",
    "new_string",
];

/// `ask` for the permission bridge, under the number `id`; `folder`: where the chat works.
pub(super) fn present(id: AskId, ask: Ask, folder: &str) -> event::Ask {
    let said = &ask.details;
    let mut files = Vec::new();
    let mut details = Vec::new();
    let mut offer = Allow::Once;
    let (kind, tool, input, reason) = match ask.what {
        AskKind::Command {
            command,
            cwd,
            reason,
            ..
        } => {
            match &cwd {
                Some(cwd) if cwd != folder => details.push(format!("in the folder {cwd}")),
                Some(_) => {}
                None => details.push("Antigravity did not say in which folder".into()),
            }
            let input = json!({ "command": command, "cwd": cwd });
            (ToolKind::Command, "command".to_owned(), input, reason)
        }
        AskKind::Edit {
            files: asked,
            reason,
            ..
        } => {
            files.extend(asked.into_iter().map(file_patch));
            let input = json!({ "file_path": files.first().map(|f| &f.path) });
            (ToolKind::Edit, "edit".to_owned(), input, reason)
        }
        AskKind::Tool { kind, name, input } => (kind, name, input, None),
        AskKind::Server { message, meta, .. } => {
            let mut input = json!({ "message": message });
            if !meta.is_null() {
                input["meta"] = meta;
            }
            (ToolKind::Other, "a question".to_owned(), input, None)
        }
        AskKind::Question(questions) => {
            let (allow, input, why) = questions_shown(&questions, Driver::Antigravity);
            offer = allow;
            // An answer is a label: of two that are the same, nobody could say which was meant.
            let twice = |q: &InputQuestion| {
                let labels: HashSet<_> = q.options.iter().map(|o| &o.label).collect();
                labels.len() < q.options.len()
            };
            let twice = questions.iter().any(twice);
            let mut bare = questions.iter().filter(|q| q.options.is_empty()).peekable();
            let why = match (why, bare.peek().is_some()) {
                (None, _) if twice => {
                    offer = Allow::No;
                    Some(TWICE.to_owned())
                }
                (None, true) if bare.all(|q| q.optional) => Some(LEFT_EMPTY.to_owned()),
                (None, true) => {
                    offer = Allow::No;
                    Some(TYPED.to_owned())
                }
                (why, _) => why,
            };
            details.extend(why);
            (ToolKind::Question, "question".to_owned(), input, None)
        }
        // agy has no such ask.
        AskKind::Permissions { permissions, .. } => {
            offer = Allow::No;
            (ToolKind::Other, "more rights".to_owned(), permissions, None)
        }
    };
    let question = kind == ToolKind::Question;
    if !question && !ask.can_allow {
        offer = Allow::No;
    }
    if offer == Allow::No && !question {
        details.insert(0, HIDDEN.into());
    }
    if question {
        match said {
            Value::Null => {}
            Value::Object(meta) => details.extend(meta.iter().map(|(k, v)| format!("{k} = {v}"))),
            other => details.push(format!("meta = {other}")),
        }
    } else if said.is_object() {
        details.extend(beside(said, &input, &files));
    }
    // Last, and named: they are the model's words, not ours.
    details.extend(reason.map(|r| format!("Antigravity says: {r}")));
    event::Ask {
        id,
        tool_id: ask.tool_id,
        agent: None,
        tool,
        kind,
        input,
        files,
        moves_to: Vec::new(),
        details,
        description: None,
        reason: None,
        ask_rule: None,
        allow: offer,
    }
}

/// What agy sent with an ask that its card (`input`, `files`) does not show yet, by name and value.
fn beside(said: &Value, input: &Value, files: &[FilePatch]) -> Vec<String> {
    let is_file = |text: &str| files.iter().any(|f| f.path == text);
    // Only what the card says of the same thing: another value that happens to be equal may mean more.
    let shown = |name: &str, value: &Value| {
        let on_card = CARD_NAMES.iter().find(|(names, _)| names.contains(&name));
        let on_card = on_card.map_or(name, |(_, card)| card);
        value.is_null()
            || input.get(on_card).or_else(|| input.get(name)) == Some(value)
            || value.as_str().is_some_and(|text| {
                on_card == "file_path" && is_file(text)
                    || CONTENTS.contains(&name) && !files.is_empty() && is_shown(text, input, files)
            })
    };
    let mut lines = Vec::new();
    let text = said["text"].as_str().unwrap_or_default();
    if !is_shown(text, input, files) {
        lines.push(format!("Antigravity also says: {text}"));
    }
    let paths = said["paths"].as_array().into_iter().flatten();
    for path in paths.filter(|path| !shown("file_path", path) && !shown("cwd", path)) {
        lines.push(format!("about {}", path.as_str().unwrap_or_default()));
    }
    for part in ["input", "tool_meta", "meta"] {
        match &said[part] {
            Value::Object(parts) => {
                let new = parts.iter().filter(|(name, value)| !shown(name, value));
                lines.extend(new.map(|(name, value)| format!("{name} = {value}")));
            }
            value if !shown(part, value) => lines.push(format!("{part} = {value}")),
            _ => {}
        }
    }
    let allow = said["allow"].as_str().unwrap_or_default();
    if !allow.is_empty() && !ONCE.contains(&allow.to_lowercase().as_str()) {
        lines.push(format!("Antigravity's name for a yes: {allow}"));
    }
    lines
}

/// Is each line of `text` on the card: a value of its input, a path, or a line of the change?
fn is_shown(text: &str, input: &Value, files: &[FilePatch]) -> bool {
    let whole = (input.as_object().into_iter().flatten()).any(|(_, v)| v.as_str() == Some(text));
    let in_files = |line: &str| {
        files.iter().any(|f| {
            let mut lines = f.hunks.iter().flat_map(|h| &h.lines);
            f.path == line || lines.any(|l| l.get(1..) == Some(line))
        })
    };
    whole || text.lines().all(|l| l.trim().is_empty() || in_files(l))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::rpc::AskNumber;
    use crate::drivers::rpc::event::{AskedPatch, ChangeKind};
    use clerse_protocol::PatchHunk;

    fn shown(what: AskKind, details: Value, can_allow: bool) -> event::Ask {
        let ask = Ask {
            id: AskNumber::next(),
            tool_id: Some("t".into()),
            can_allow,
            what,
            details,
        };
        present(AskId::next(), ask, "/p")
    }

    fn command(cwd: Option<&str>) -> AskKind {
        AskKind::Command {
            input: false,
            command: Some("rm -r build".into()),
            cwd: cwd.map(str::to_owned),
            reason: Some("Clean up".into()),
            network: None,
            permissions: Value::Null,
        }
    }

    #[test]
    fn a_command_is_offered_once_with_all_that_goes_with_it() {
        let details = json!({
            "title": "Clean up", "text": "", "paths": [], "allow": "Allow once", "meta": null,
            "input": { "CommandLine": "rm -r build", "Cwd": "/p", "Background": true },
            "tool_meta": { "why": "deletes files" },
        });
        let ask = shown(command(Some("/p")), details, true);
        assert_eq!((ask.allow, ask.kind), (Allow::Once, ToolKind::Command));
        assert_eq!(ask.input["command"], "rm -r build");
        let lines = [
            "Background = true",
            "why = \"deletes files\"",
            "Antigravity says: Clean up",
        ];
        assert_eq!(ask.details, lines);
        let elsewhere = shown(command(Some("/etc")), Value::Null, true);
        assert_eq!(elsewhere.details[0], "in the folder /etc");
        let nowhere = shown(command(None), Value::Null, true);
        assert!(nowhere.details[0].contains("did not say in which folder"));
        let other = shown(
            command(Some("/p")),
            json!({ "allow": "Allow for 1 h" }),
            true,
        );
        assert_eq!(
            other.details[0],
            "Antigravity's name for a yes: Allow for 1 h"
        );
    }

    #[test]
    fn an_ask_that_hides_something_has_no_allow() {
        let ask = shown(command(Some("/p")), Value::Null, false);
        assert_eq!((ask.allow, ask.details[0].as_str()), (Allow::No, HIDDEN));
    }

    #[test]
    fn an_edit_shows_its_change_once_and_what_the_change_does_not_say() {
        let hunk = PatchHunk {
            old_start: 1,
            new_start: 1,
            lines: vec!["-a".into(), "+b".into()],
        };
        let what = AskKind::Edit {
            files: vec![AskedPatch {
                path: "/p/x".into(),
                kind: ChangeKind::Add,
                hunks: Some(vec![hunk]),
            }],
            reason: None,
            grant_root: None,
        };
        let details = json!({
            "text": "", "paths": ["/p/x", "/p/y"], "allow": "yes",
            "input": { "TargetFile": "/p/x", "Content": "b\n", "Overwrite": true },
        });
        let ask = shown(what, details, true);
        assert_eq!(ask.files.len(), 1);
        assert_eq!(ask.input["file_path"], "/p/x");
        assert_eq!(ask.details, ["about /p/y", "Overwrite = true"]);
    }

    /// Equal by chance is not the same thing.
    #[test]
    fn a_value_is_left_out_only_where_the_card_says_the_same_of_the_same() {
        let details = json!({ "input": {
            "CommandLine": "rm -r build", "Cwd": "/p", "run_after": "rm -r build", "root": "/p", "note": "",
        }});
        let mut lines = shown(command(Some("/p")), details, true).details;
        lines.sort();
        let want = [
            "Antigravity says: Clean up",
            "note = \"\"",
            "root = \"/p\"",
            "run_after = \"rm -r build\"",
        ];
        assert_eq!(lines, want);
        let hunk = PatchHunk {
            old_start: 1,
            new_start: 1,
            lines: vec!["+force".into()],
        };
        let what = AskKind::Edit {
            files: vec![AskedPatch {
                path: "/p/x".into(),
                kind: ChangeKind::Add,
                hunks: Some(vec![hunk]),
            }],
            reason: None,
            grant_root: None,
        };
        let details = json!({ "input": { "Content": "force\n", "mode": "force" } });
        assert_eq!(shown(what, details, true).details, ["mode = \"force\""]);
    }

    fn ask_of(questions: Value, optional: bool, meta: Value) -> event::Ask {
        let mut all: Vec<InputQuestion> = serde_json::from_value(questions).unwrap();
        all.iter_mut().for_each(|q| q.optional = optional);
        shown(AskKind::Question(all), meta, true)
    }

    #[test]
    fn a_question_says_why_it_cannot_be_answered_and_shows_what_came_with_it() {
        let of = |label: &str| json!([{ "id": "q", "question": "Which?", "options": [{ "label": "A" }, { "label": label }] }]);
        let ask = ask_of(of("B"), false, json!({ "from": "db" }));
        assert_eq!(
            (ask.allow, &ask.details[..]),
            (Allow::Once, &["from = \"db\"".to_owned()][..])
        );
        let why = |ask: event::Ask| (ask.allow, ask.details.concat());
        assert_eq!(
            why(ask_of(of("A"), false, Value::Null)),
            (Allow::No, TWICE.into())
        );
        let typed = json!([{ "id": "q", "question": "Name?", "isOther": true }]);
        assert_eq!(
            why(ask_of(typed.clone(), false, Value::Null)),
            (Allow::No, TYPED.into())
        );
        assert_eq!(
            why(ask_of(typed, true, Value::Null)),
            (Allow::Once, LEFT_EMPTY.into())
        );
        for (question, says) in [
            (of("Allow and don't ask me again"), "more than this once"),
            (
                json!([{ "id": "q", "question": "Key?", "isSecret": true }]),
                "use Antigravity in",
            ),
        ] {
            let (allow, why) = why(ask_of(question, false, Value::Null));
            assert!(
                allow == Allow::No && why.contains(says) && !why.contains("Codex"),
                "{why}"
            );
        }
    }
}
