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
            { "question": "Which? (2)", "header": "", "options": [], "multiSelect": false, "typed": true },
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
    let mut typed = questions.clone();
    typed[0].is_other = true;
    let own = json!({ "answers": { "Which?": ["A", "my own"] } });
    assert_eq!(choices(&typed, &own), q(&["A", "my own"]));
    assert_eq!(choices(&questions, &own), None, "it takes no words");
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
        (No::Away, false, Some(AWAY)),
        (
            No::Away,
            true,
            Some(
                "One of your agents asked something. The user is away. Decide yourself and say what you \
                 assumed. This is not a yes to anything that needs their permission.",
            ),
        ),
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
