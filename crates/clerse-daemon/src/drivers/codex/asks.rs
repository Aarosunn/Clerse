//! What Codex asks, as the user is shown it. The one place that says what an allow may be given for,
//! and what an "always" covers (ADR 0029).
//!
//! What is shown is what is approved: every fact of an ask is in the card's input, its files or its
//! details, and an ask that hides something can only be denied ([`Ask::can_allow`]).
//!
//! A question is no approval: it gets the text the user picked ([`choices`]), never an "allow".
//! Where one approves something after all, it can only be declined ([`no_answer`]).

use super::diff::file_patch;
use super::translate::{Ask, AskKind, InputQuestion};
use super::wire::{Answer, ChangeKind};
use crate::control::permissions::No;
use crate::drivers::event::{self, ALWAYS_COVERS, AskId};
use crate::features::agent_tools;
use clerse_protocol::{Allow, Driver, ToolKind};
use serde_json::{Value, json};
use std::collections::HashSet;

/// The names that an allow rule is kept under, so they say all that it covers. In Auto Codex asks
/// when something has to leave its sandbox, whatever tool that is: a rule named after the tool would
/// say less than it allows.
const COMMANDS: &str = "any command outside the sandbox";
const EDITS: &str = "any edit outside the sandbox";

/// Why a card has no "allow".
const HIDDEN: &str =
    "Codex sent something with this that Clerse cannot show, so it can only be denied";

const UNCLEAR: &str = "Clerse cannot show all of this question, so it can only be declined";

/// Why a question can only be declined.
#[derive(Clone, Copy, Debug, PartialEq)]
enum NoAnswer {
    Secret,
    Unclear,
    Approves,
}

impl NoAnswer {
    /// `cli`: who asks.
    fn says(self, cli: Driver) -> String {
        let name = match cli {
            Driver::Antigravity => "Antigravity",
            _ => "Codex",
        };
        match self {
            Self::Secret => format!(
                "asks for a secret: Clerse would store the answer; use {name} in a terminal"
            ),
            Self::Unclear => UNCLEAR.into(),
            Self::Approves if cli == Driver::Codex => {
                "a yes here runs a tool of an MCP server, and Codex does not say with what input, so it \
                 can only be declined"
                    .into()
            }
            Self::Approves => format!(
                "a yes here can count for more than this once, and {name} does not say for what, so it \
                 can only be declined"
            ),
        }
    }
}

const WHICH: &str = "Codex does not say which call of the agent tools this is about, so it can only \
be denied";

/// What Codex says of an MCP tool's call in the `_meta` of its ask, and the card of one of ours has
/// already, or needs not: the tool and its input, its description (our words), and which lasting
/// answers Codex would take (never sent). The names are from the binary of 0.179.0-alpha.5.1, but for
/// the last two of them, which are a guess. None was seen on the wire: one that is called otherwise
/// is on the card as it is.
const OF_THE_CALL: [&str; 6] = [
    "tool_name",
    "tool_params",
    "tool_params_display",
    "tool_description",
    "tool_title",
    "persist",
];
/// It says what the ask is about. The one we know:
const KIND: (&str, &str) = ("codex_approval_kind", "mcp_tool_call");

/// Codex can ask for the approval of an MCP tool in the form of a question. Its id starts with
/// this, and among its options are a yes for the session and one for good. Read in the binary of
/// 0.179.0-alpha.5.1, never seen on the wire.
const APPROVAL_ID: &str = "mcp_tool_call_approval";
const LASTING_YES: [&str; 2] = ["Allow for this session", "Allow and don't ask me again"];

/// How far an "always" reaches beside what its name says.
fn always(kind: ToolKind) -> String {
    let what = match kind {
        ToolKind::Edit => {
            "any file, also shell start files and .git/hooks, so it equals running any command"
        }
        ToolKind::Web => "this host on every port",
        _ => "any command",
    };
    format!(
        "{ALWAYS_COVERS}{what}: in every chat, for every agent and Codex account of this \
         project, until you remove the rule in the Hub"
    )
}

/// A call of one of the daemon's own tools, as Codex announced it (ADR 0031).
pub(super) struct OurCall {
    pub id: String,
    pub tool: String,
    pub input: Value,
    /// The user was asked about it.
    pub asked: bool,
}

/// An ask of our own server, which is always Codex's about one of `calls`: its card is that of the
/// call, with all of its input. Codex names the call by its input and not by its id; if that fits
/// none, the only one that is open is meant. `ask`: as [`present`] made it.
pub(super) fn about_ours(mut ask: event::Ask, calls: &mut [OurCall]) -> event::Ask {
    let meta = ask.input["meta"].clone();
    let (tool, params) = (meta["tool_name"].as_str(), &meta["tool_params"]);
    let mut open: Vec<_> = (calls.iter_mut())
        .filter(|c| !c.asked && tool.is_none_or(|name| name == c.tool))
        .collect();
    let same = open.iter().position(|c| c.input == *params);
    let Some(at) = same.or((open.len() == 1).then_some(0)) else {
        ask.allow = Allow::No;
        ask.details.insert(0, WHICH.into());
        return ask;
    };
    let call = open.swap_remove(at);
    call.asked = true;
    let said = std::mem::take(&mut ask.input);
    ask.tool_id = Some(call.id.clone());
    ask.tool = agent_tools::full_name(&call.tool);
    // As Codex says it: what starts must be the same (`features/spawned.rs`).
    ask.input = match params {
        Value::Null => call.input.clone(),
        params => params.clone(),
    };
    let says = said["message"].as_str().unwrap_or_default();
    ask.details.push(format!("Codex asks: {says}"));
    let url = said.get("url").map(|url| ("url", url));
    let rest = meta.as_object().into_iter().flatten();
    let rest = rest.map(|(key, value)| (key.as_str(), value)).chain(url);
    let known =
        |key: &str, value: &Value| OF_THE_CALL.contains(&key) || key == KIND.0 && value == KIND.1;
    let new = rest.filter(|(key, value)| !value.is_null() && !known(key, value));
    (ask.details).extend(new.map(|(key, value)| format!("Codex also says: {key} = {value}")));
    ask
}

/// The one of `calls` that is to be approved by these questions, whose id ends in that of the call.
pub(super) fn questioned<'a>(
    questions: &[InputQuestion],
    calls: &'a [OurCall],
) -> Option<&'a OurCall> {
    let approves = |q: &&InputQuestion| q.id.starts_with(APPROVAL_ID);
    let q = questions.iter().find(approves)?;
    calls.iter().find(|c| q.id.ends_with(&c.id))
}

/// `ask` for the permission bridge, under the number `id`; `agent`: the subagent that asks;
/// `folder`: where the chat works.
pub(super) fn present(id: AskId, ask: Ask, agent: Option<String>, folder: &str) -> event::Ask {
    let mut files = Vec::new();
    let mut moves_to = Vec::new();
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
                    details.push(match command {
                        Some(command) => format!("for the command: {command}"),
                        None => "Codex did not say for which command".into(),
                    });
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
                    moves_to.push(to.clone());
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
            let (offer, shown, why) = questions_shown(&questions, Driver::Codex);
            details.extend(why);
            let kind = ToolKind::Question;
            (offer, kind, "question".to_owned(), shown, None, None)
        }
    };
    match cwd {
        Some(Some(cwd)) if cwd != folder => details.push(format!("in the folder {cwd}")),
        Some(None) => details.push("Codex did not say in which folder".into()),
        Some(Some(_)) | None => {}
    }
    for (name, value) in ask.details.as_object().into_iter().flatten() {
        details.push(match name.as_str() {
            "environmentId" => format!("not on this computer, but in the environment {value}"),
            _ => format!("Clerse does not know this part: {name} = {value}"),
        });
    }
    // Codex takes no `Answer::Allow` for a question, so `can_allow` says nothing about one.
    let question = kind == ToolKind::Question;
    let allow = match offer {
        // A rule would allow the next one with such a part unseen.
        Allow::Always if ask.can_allow && !ask.details.is_null() => Allow::Once,
        offer if ask.can_allow || question => offer,
        _ => Allow::No,
    };
    if allow == Allow::No && !question {
        details.insert(0, HIDDEN.into());
    }
    details.extend((allow == Allow::Always).then(|| always(kind)));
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
        moves_to,
        details,
        description: None,
        reason: None,
        allow,
    }
}

/// The offer and the input of a card with these questions; with it, why they can only be declined, if
/// so.
pub(in crate::drivers) fn questions_shown(
    questions: &[InputQuestion],
    cli: Driver,
) -> (Allow, Value, Option<String>) {
    let why = no_answer(questions).map(|why| why.says(cli));
    let shown: Vec<_> = (questions.iter().zip(titles(questions)))
        .map(|(q, title)| question(q, title))
        .collect();
    let offer = match why {
        None => Allow::Once,
        Some(_) => Allow::No,
    };
    (offer, json!({ "questions": shown }), why)
}

/// Why these questions can only be declined, if so.
fn no_answer(questions: &[InputQuestion]) -> Option<NoAnswer> {
    let any = |f: fn(&InputQuestion) -> bool| questions.iter().any(f);
    let lasting =
        |q: &InputQuestion| (q.options.iter()).any(|o| LASTING_YES.contains(&o.label.as_str()));
    let ids: HashSet<_> = questions.iter().map(|q| &q.id).collect();
    if any(|q| q.is_secret) {
        Some(NoAnswer::Secret)
    } else if any(|q| q.id.starts_with(APPROVAL_ID)) || questions.iter().any(lasting) {
        Some(NoAnswer::Approves)
    } else if ids.len() != questions.len()
        || questions.is_empty()
        || any(|q| {
            q.question.trim().is_empty() || (q.options.is_empty() && !q.is_other && !q.optional)
        })
    {
        Some(NoAnswer::Unclear)
    } else {
        None
    }
}

/// The questions as they are shown. An answer names its question by this text, so each is another:
/// the second of two that are the same ends in " (2)".
fn titles(questions: &[InputQuestion]) -> Vec<String> {
    let mut titles = Vec::new();
    for q in questions {
        let again = (2..).map(|n| format!("{} ({n})", q.question));
        let mut names = std::iter::once(q.question.clone()).chain(again);
        titles.extend(names.find(|name| !titles.contains(name)));
    }
    titles
}

/// What the user picked, for the CLI. `input` is the ask's input with their `answers` by question
/// text: an option's label, or a list of labels where several can be picked. An optional one without an
/// answer is left out. `None` if another has none, or one has an answer that was not to be chosen.
pub(in crate::drivers) fn choices(questions: &[InputQuestion], input: &Value) -> Option<Answer> {
    if no_answer(questions).is_some() {
        return None;
    }
    let picked = questions.iter().zip(titles(questions)).map(|(q, title)| {
        let is_option = |said: &str| q.options.iter().any(|o| o.label == said);
        let said = match &input["answers"][title] {
            Value::Null => vec![],
            Value::String(said) => {
                let typed = q.is_other && !said.trim().is_empty();
                (typed || is_option(said)).then(|| vec![said.clone()])?
            }
            Value::Array(several) if q.multiple => {
                let label = |v: &Value| v.as_str().filter(|s| is_option(s)).map(str::to_owned);
                several.iter().map(label).collect::<Option<_>>()?
            }
            _ => return None,
        };
        (q.optional || !said.is_empty()).then(|| (q.id.clone(), said))
    });
    let mut picked = picked.collect::<Option<Vec<_>>>()?;
    picked.retain(|(_, said)| !said.is_empty());
    Some(Answer::Choices(picked.into_iter().collect()))
}

/// What the CLI reads after a no: its answer to an ask has no place for words. `None`: the no alone
/// says it. `by_agent`: a subagent asked, and the one that started it reads this.
pub(in crate::drivers) fn words(no: No, by_agent: bool) -> Option<String> {
    let that = match by_agent {
        true => "what one of your agents asked for",
        false => "that",
    };
    match no {
        No::Because(words) => Some(format!("The user said no to {that}: {words}")),
        No::PutOff => Some(format!("The user put off {that}: go on without it for now")),
        // Of a deadline Codex would hear that the user said something.
        No::Plain | No::Unanswered | No::TimedOut | No::TooMany => None,
    }
}

fn question(q: &InputQuestion, title: String) -> Value {
    let options = q.options.iter();
    let options: Vec<_> = options
        .map(|o| json!({ "label": o.label, "description": o.description }))
        .collect();
    let mut shown = json!({
        "question": title,
        "header": q.header,
        "options": options,
        "multiSelect": q.multiple,
    });
    if q.optional {
        shown["optional"] = json!(true);
    }
    shown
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

    /// As Codex sends them.
    fn asked(questions: Value) -> Vec<InputQuestion> {
        serde_json::from_value(questions).unwrap()
    }

    fn start_on(account: i64) -> Value {
        json!({ "name": "n", "task": "t", "account": account })
    }

    fn our_call(id: &str, account: i64) -> OurCall {
        OurCall {
            id: id.into(),
            tool: "spawn_agent".into(),
            input: start_on(account),
            asked: false,
        }
    }

    /// Codex names the call by its input only.
    #[test]
    fn an_ask_of_our_own_server_has_the_card_of_its_call() {
        let about = |calls: &mut [OurCall], meta: Value| {
            let mut ask = shown(
                AskKind::Server {
                    server: "clerse".into(),
                    message: "Allow it?".into(),
                    url: None,
                    meta,
                },
                true,
            );
            ask.tool_id = None;
            about_ours(ask, calls)
        };
        let named = |account| {
            json!({ "codex_approval_kind": "mcp_tool_call", "tool_name": "spawn_agent",
                "tool_params": start_on(account), "persist": ["session"] })
        };
        let mut calls = [our_call("a", 1), our_call("b", 2)];
        let ask = about(&mut calls, named(2));
        assert_eq!(
            (ask.tool_id.as_deref(), ask.allow),
            (Some("b"), Allow::Once)
        );
        assert_eq!(
            (&ask.tool[..], &ask.input),
            ("mcp__clerse__spawn_agent", &start_on(2))
        );
        assert_eq!(ask.details, ["Codex asks: Allow it?"]);
        // The other one is left. The card has what Codex says, and all that is new in it.
        let mut other = named(3);
        other["codex_approval_kind"] = "x".into();
        other["new"] = 1.into();
        let ask = about(&mut calls, other);
        assert_eq!(
            (ask.tool_id.as_deref(), &ask.input),
            (Some("a"), &start_on(3))
        );
        let details = ask.details.join("; ");
        for said in ["codex_approval_kind = \"x\"", "new = 1"] {
            assert!(details.contains(said), "{details}");
        }
        let ask = about(&mut [our_call("c", 1)], Value::Null);
        assert_eq!(
            (ask.tool_id.as_deref(), &ask.input),
            (Some("c"), &start_on(1))
        );
        // None is open; one of two, and not said which; another tool.
        for (calls, meta) in [
            (&mut calls[..], named(1)),
            (&mut [our_call("d", 1), our_call("e", 2)][..], Value::Null),
            (&mut [our_call("f", 1)][..], json!({ "tool_name": "other" })),
        ] {
            let ask = about(calls, meta);
            assert_eq!((ask.tool_id, ask.allow), (None, Allow::No));
            assert_eq!(ask.details[0], WHICH);
        }
    }

    #[test]
    fn a_question_that_approves_one_of_our_calls_is_about_it() {
        let calls = [our_call("call-1", 1), our_call("call-2", 1)];
        let of = |id: &str| {
            let questions = asked(json!([{ "id": id, "question": "Allow it?" }]));
            questioned(&questions, &calls).map(|c| c.id.clone())
        };
        assert_eq!(
            of("mcp_tool_call_approval_call-2").as_deref(),
            Some("call-2")
        );
        assert_eq!(of("mcp_tool_call_approval_call-9"), None);
        assert_eq!(of("call-1"), None, "a question like any other");
    }

    #[test]
    fn a_secret_question_can_only_be_denied() {
        let ab = json!([{ "label": "A", "description": "a" }, { "label": "B", "description": "" }]);
        let q = |id: &str, more: Value| {
            let mut q = json!({ "id": id, "question": "Which?", "header": "H", "options": ab });
            q.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            q
        };
        let approval = "mcp_tool_call_approval_call-1";
        let lasting = json!([{ "label": "Allow for this session", "description": "" }]);
        for (questions, why) in [
            (json!([q("a", json!({}))]), None),
            (json!([q("a", json!({ "isSecret": false }))]), None),
            (json!([q("a", json!({})), q("b", json!({}))]), None),
            (
                json!([q("a", json!({ "options": null, "isOther": true }))]),
                None,
            ),
            (
                json!([q("a", json!({ "isSecret": true }))]),
                Some(NoAnswer::Secret),
            ),
            // We cannot read whether it is one.
            (
                json!([q("a", json!({ "isSecret": "no" }))]),
                Some(NoAnswer::Secret),
            ),
            (
                json!([q("a", json!({})), q("b", json!({ "isSecret": true }))]),
                Some(NoAnswer::Secret),
            ),
            (json!([q(approval, json!({}))]), Some(NoAnswer::Approves)),
            (
                json!([q("a", json!({ "options": lasting }))]),
                Some(NoAnswer::Approves),
            ),
            (json!([]), Some(NoAnswer::Unclear)),
            (
                json!([q("a", json!({ "options": null }))]),
                Some(NoAnswer::Unclear),
            ),
            (
                json!([q("a", json!({ "question": " " }))]),
                Some(NoAnswer::Unclear),
            ),
            (
                json!([q("a", json!({})), q("a", json!({}))]),
                Some(NoAnswer::Unclear),
            ),
        ] {
            let list = asked(questions.clone());
            let ask = shown(AskKind::Question(list.clone()), false);
            let offer = if why.is_none() {
                Allow::Once
            } else {
                Allow::No
            };
            assert_eq!(ask.allow, offer, "{questions}");
            let says = why.map(|why: NoAnswer| why.says(Driver::Codex));
            assert_eq!(ask.details, Vec::from_iter(says), "{questions}");
            // The bridge refuses it first; this is the driver's own look.
            let input = json!({ "answers": { "Which?": "A", "Which? (2)": "B" } });
            assert_eq!(
                choices(&list, &input).is_none(),
                why.is_some(),
                "{questions}"
            );
        }
    }

    #[test]
    fn answers_go_back_by_question_id() {
        let options = json!([{ "label": "A", "description": "a" }]);
        let questions = asked(json!([
            { "id": "x", "question": "Which?", "header": "H", "options": options },
            { "id": "y", "question": "Which?", "header": "", "options": [], "isOther": true },
        ]));
        let ask = shown(AskKind::Question(questions.clone()), false);
        assert_eq!(
            ask.input,
            json!({ "questions": [
                { "question": "Which?", "header": "H", "options": options, "multiSelect": false },
                { "question": "Which? (2)", "header": "", "options": [], "multiSelect": false },
            ]})
        );
        let say = |answers: Value| choices(&questions, &json!({ "answers": answers }));
        let picked = [("x", "A"), ("y", "my own")];
        let picked = picked.map(|(id, said)| (id.to_owned(), vec![said.to_owned()]));
        assert_eq!(
            say(json!({ "Which?": "A", "Which? (2)": "my own" })),
            Some(Answer::Choices(picked.into()))
        );
        for wrong in [
            json!(null),
            json!({ "Which?": "A" }),
            json!({ "Which?": "A", "Which? (2)": " " }),
            json!({ "Which?": "A", "Which? (2)": ["x"] }),
            // Not one of its options, and it takes no other.
            json!({ "Which?": "B", "Which? (2)": "x" }),
        ] {
            assert_eq!(say(wrong.clone()), None, "{wrong}");
        }
        assert_eq!(choices(&questions, &Value::Null), None);
    }

    /// Antigravity's forms. A label can hold the comma that would part two of them in a text.
    #[test]
    fn several_answers_are_a_list_and_an_optional_question_can_be_left_out() {
        let options = json!([{ "label": "A" }, { "label": "B" }, { "label": "A, B" }]);
        let mut questions = asked(json!([
            { "id": "q", "question": "Which?", "multiple": true, "options": options },
            { "id": "o", "question": "Why?", "options": options },
        ]));
        questions[1].optional = true;
        let say = |answers: Value| choices(&questions, &json!({ "answers": answers }));
        let q = |said: &[&str]| {
            let said = said.iter().map(|s| s.to_string()).collect();
            Some(Answer::Choices([("q".to_owned(), said)].into()))
        };
        assert_eq!(say(json!({ "Which?": "A, B" })), q(&["A, B"]));
        assert_eq!(say(json!({ "Which?": ["A", "B"] })), q(&["A", "B"]));
        let left = say(json!({ "Which?": ["A, B"], "Why?": null }));
        assert_eq!(left, q(&["A, B"]));
        for wrong in [
            json!({ "Which?": "A,B" }),
            json!({ "Which?": ["A", "C"] }),
            json!({ "Which?": ["A", 1] }),
            json!({ "Which?": [] }),
            json!({ "Why?": "A" }),
            json!({ "Which?": "A", "Why?": "C" }),
            // It takes only one.
            json!({ "Which?": "A", "Why?": ["A"] }),
        ] {
            assert_eq!(say(wrong.clone()), None, "{wrong}");
        }
        let shown = questions_shown(&questions, Driver::Antigravity).1;
        assert_eq!(shown["questions"][0].get("optional"), None);
        assert_eq!(shown["questions"][1]["optional"], true);
    }

    #[test]
    fn a_no_is_passed_on_in_the_users_words() {
        let because = || No::Because("too big".into());
        for (no, by_agent, says) in [
            (because(), false, Some("The user said no to that: too big")),
            (
                because(),
                true,
                Some("The user said no to what one of your agents asked for: too big"),
            ),
            (
                No::PutOff,
                false,
                Some("The user put off that: go on without it for now"),
            ),
            (No::Plain, false, None),
            (No::Unanswered, false, None),
            (No::TimedOut, true, None),
            (No::TooMany, false, None),
        ] {
            assert_eq!(words(no, by_agent).as_deref(), says);
        }
    }

    /// A text that already ends in a number is not taken for the second of two.
    #[test]
    fn every_question_has_a_text_of_its_own() {
        let list = ["a", "a (2)", "a", "a"].map(|q| json!({ "id": "i", "question": q }));
        let titles = titles(&asked(json!(list)));
        assert_eq!(titles, ["a", "a (2)", "a (3)", "a (4)"]);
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
        let of_no_command = AskKind::Command {
            input: false,
            command: None,
            cwd: Some("/p".into()),
            reason: None,
            network: Some("https://a.example".into()),
            permissions: Value::Null,
        };
        let command_rule = always(ToolKind::Command);
        for (what, details) in [
            (command(None, Value::Null), vec![&command_rule[..]]),
            (
                of_no_command,
                vec![
                    "Codex did not say for which command",
                    &always(ToolKind::Web),
                ],
            ),
            (
                edit(None),
                vec![
                    "moves /q/a to /q/b",
                    &always(ToolKind::Edit),
                    "Codex says: because",
                ],
            ),
            (
                command(Some("https://a.example"), rights),
                vec![
                    r#"also gives it these rights: {"network":{"enabled":true}}"#,
                    "for the command: curl x",
                ],
            ),
            (
                elsewhere(Some("/p")),
                vec![&command_rule, "Codex says: I must"],
            ),
            (
                elsewhere(Some("/q")),
                vec!["in the folder /q", &command_rule, "Codex says: I must"],
            ),
            (
                elsewhere(None),
                vec![
                    "Codex did not say in which folder",
                    &command_rule,
                    "Codex says: I must",
                ],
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
        assert_eq!(shown(edit(None), true).moves_to, ["/q/b"]);
        let files = shown(edit(None), true).files;
        let files: Vec<_> = files.iter().map(|f| (&f.path[..], f.change)).collect();
        use clerse_protocol::FileChange::{Added, Edited};
        assert_eq!(files, [("/q/a", Edited), ("/q/c", Added)]);
    }
}
