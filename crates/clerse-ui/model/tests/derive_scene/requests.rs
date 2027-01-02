use super::*;
use clerse_theme::components::{CommandPlace, PermOpening, PermOpeningRow};

#[test]
fn pending_request_is_a_card_in_its_thread() {
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let mut m = model(nodes);
    m.apply(Event::ControlRequest(request(
        "r1",
        1,
        6,
        "Bash",
        json!({"command": "cargo clippy"}),
    )));
    let d = run(&m, &UiState::default());
    let it = items(&d, 5);
    let Item::Permission(card) = it.last().unwrap() else {
        panic!()
    };
    assert_eq!(card.title, "Claude wants to run");
    assert_eq!(card.command, "cargo clippy");
    assert_eq!(card.seconds_left, Some(41));
    let opts: Vec<_> = card
        .options
        .iter()
        .map(|o| (o.key.as_str(), o.label.as_str()))
        .collect();
    assert_eq!(
        opts,
        [
            ("y", "allow once"),
            ("a", "always allow Bash in this project"),
            ("n", "deny"),
            ("d", "defer"),
            ("r", "deny and tell Claude why"),
        ]
    );
    let short = card.options.iter().find_map(|o| o.short.as_deref());
    assert_eq!(short, Some("always allow Bash"), "for a narrow card");
    assert_eq!(d.request_of_item[&(5, it.len() - 1)], "r1");
    for (allow, keys) in [
        (clerse_protocol::Allow::Once, "yndr"),
        (clerse_protocol::Allow::No, "ndr"),
    ] {
        m.permissions[0].allow = allow;
        let d = run(&m, &UiState::default());
        let Some(Item::Permission(card)) = items(&d, 5).last() else {
            panic!("no card")
        };
        let got: String = card.options.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(got, keys);
    }
    assert_eq!(win(&d, 5).status, TabStatus::Waiting);
    assert_eq!(win(&d, 1).status, TabStatus::Idle("4 min ago".into()));
    assert_eq!(d.scene.inbox, 1);
}

#[test]
fn every_card_but_a_question_offers_a_no_with_a_reason() {
    use clerse_protocol::{Allow, Driver, FileChange};
    for (driver, who) in [
        (Driver::Claude, "Claude"),
        (Driver::Codex, "Codex"),
        (Driver::Antigravity, "Antigravity"),
    ] {
        for (tool, no) in [
            ("Bash", "deny"),
            ("Edit", "reject"),
            ("Write", "reject"),
            ("Read", "deny"),
            ("WebFetch", "deny"),
            ("Agent", "deny"),
            ("mcp__docs__search", "deny"),
        ] {
            for (allow, keys) in [
                (Allow::Always, &["y", "a"][..]),
                (Allow::Once, &["y"]),
                (Allow::No, &[]),
            ] {
                let mut req = request("r1", 1, 4, tool, json!({"file_path": "a.rs"}));
                (req.driver, req.allow) = (driver, allow);
                if tool == "Edit" {
                    req.files = vec![edits("a.rs", FileChange::Edited, 1)];
                }
                let card = ask_card(req);
                let got: Vec<_> = (card.options.iter())
                    .map(|o| (o.key.as_str(), o.label.as_str()))
                    .collect();
                let (yes, noes) = got.split_at(keys.len());
                assert!(yes.iter().map(|o| &o.0).eq(keys), "{who} {tool}: {got:?}");
                let why = format!("deny and tell {who} why");
                assert_eq!(noes, [("n", no), ("d", "defer"), ("r", &why)], "{tool}");
            }
        }
        let input = json!({"questions": [{"question": "Which?", "options": [{"label": "A"}]}]});
        let mut ask = request("q1", 1, 4, "AskUserQuestion", input);
        ask.driver = driver;
        let card = ask_card(ask);
        assert!(card.options.iter().all(|o| o.key != "r"), "{who}");
    }
}

#[test]
fn request_of_another_project_only_counts_in_the_inbox() {
    let mut m = model(chain());
    m.apply(Event::ControlRequest(request(
        "r2",
        2,
        4,
        "Bash",
        json!({}),
    )));
    let d = run(&m, &UiState::default());
    assert!(
        !items(&d, 1)
            .iter()
            .any(|i| matches!(i, Item::Permission(_)))
    );
    assert!(d.request_of_item.is_empty());
    assert_eq!(d.scene.inbox, 1);
}

#[test]
fn ask_user_question_lists_its_options_with_the_cursor() {
    let mut m = model(chain());
    m.apply(Event::ControlRequest(request(
        "q1",
        1,
        4,
        "AskUserQuestion",
        json!({"questions": [{"question": "Which?", "header": "Pick",
            "options": [{"label": "A", "description": ""}, {"label": "B", "description": ""}]}]}),
    )));
    m.key("j");
    let d = run(&m, &UiState::default());
    let Some(Item::Permission(card)) = items(&d, 1).last() else {
        panic!()
    };
    assert_eq!(card.title, "Which?");
    let opts: Vec<_> = card
        .options
        .iter()
        .map(|o| (o.key.as_str(), o.label.as_str(), o.primary))
        .collect();
    assert_eq!(
        opts,
        [
            ("1", "A", false),
            ("2", "B", true),
            ("3", "Other\u{2026}", false),
            ("n", "decline", false)
        ]
    );
}

#[test]
fn a_question_that_takes_no_answer_can_only_be_declined() {
    let questions = json!({"questions": [
        {"question": "Password\u{202e}?", "options": [{"label": "A"}]},
        {"question": "And\nthe user?", "options": [{"label": "B"}]},
    ]});
    let mut ask = request("q1", 1, 4, "AskUserQuestion", questions);
    ask.allow = clerse_protocol::Allow::No;
    ask.driver = clerse_protocol::Driver::Codex;
    ask.details = vec!["asks for a secret".into()];
    let mut m = model(chain());
    m.apply(Event::ControlRequest(ask));
    let d = run(&m, &UiState::default());
    let Some(Item::Permission(card)) = items(&d, 1).last() else {
        panic!()
    };
    assert_eq!(card.title, "Codex asks");
    assert_eq!(card.command, "Password\u{fffd}?\nAnd\nthe user?");
    assert_eq!(card.place, CommandPlace::Below);
    assert_eq!(card.details, ["asks for a secret"]);
    let keys: Vec<_> = card.options.iter().map(|o| o.key.as_str()).collect();
    assert_eq!(keys, ["n"]);
}

#[test]
fn an_edit_request_card_previews_the_change_and_a_denied_edit_reads_rejected() {
    let mut m = model(chain());
    m.apply(Event::ControlRequest(request(
        "r1",
        1,
        4,
        "Edit",
        json!({"file_path": "a.rs", "old_string": "x", "new_string": (0..12).map(|i| i.to_string()).collect::<Vec<_>>().join("\n")}),
    )));
    let d = run(&m, &UiState::default());
    let Some(Item::Permission(card)) = items(&d, 1).last() else {
        panic!()
    };
    assert_eq!(card.command, "a.rs");
    let rows = &card.files[0].rows;
    assert_eq!(rows.len(), 13, "all of the change");
    assert_eq!(rows[0].kind, DiffKind::Removed);
    assert_eq!(rows[1].kind, DiffKind::Added);

    let mut nodes = chain();
    nodes[3].content.tools = vec![tool(
        "Edit",
        json!({"file_path": "a.rs", "old_string": "x", "new_string": "y"}),
        Some("User denied in Clerse"),
        true,
    )];
    let d = run(&model(nodes.clone()), &UiState::default());
    assert!(matches!(&items(&d, 1)[4], Item::Tool(r)
        if r.stat.as_deref() != Some("denied") && r.state == ToolState::Failed));
    for (outcome, expected) in [
        (PermissionOutcome::Denied, "denied"),
        (PermissionOutcome::Deferred, "deferred"),
        (PermissionOutcome::TimedOut, "timed out"),
    ] {
        nodes[3].content.tools[0].permission = Some(ToolPermission {
            outcome,
            requested_at: 1,
            resolved_at: Some(2),
            message: None,
        });
        let d = run(&model(nodes.clone()), &UiState::default());
        assert!(matches!(&items(&d, 1)[4], Item::Tool(r)
            if r.stat.as_deref() == Some(expected) && r.state == ToolState::Failed));
    }
}

#[test]
fn a_request_waits_the_tool_it_names_by_id_not_by_looks() {
    let mut nodes = chain();
    nodes[3].status = NodeStatus::Streaming;
    nodes[3].content.tools = vec![
        ToolCall {
            id: "other".into(),
            ..tool("Bash", json!({"command": "ls"}), None, false)
        },
        ToolCall {
            id: "mine".into(),
            ..tool("Bash", json!({"command": "ls"}), None, false)
        },
    ];
    let mut m = model(nodes);
    let mut req = request("r1", 1, 4, "Bash", json!({"command": "ls"}));
    req.tool_use_id = Some("mine".into());
    m.apply(Event::ControlRequest(req));
    let d = run(&m, &UiState::default());
    let states: Vec<_> = items(&d, 1)
        .iter()
        .filter_map(|i| match i {
            Item::Tool(r) => Some(r.state),
            _ => None,
        })
        .collect();
    assert_eq!(states, [ToolState::Running, ToolState::Waiting]);
}

fn edits(
    path: &str,
    change: clerse_protocol::FileChange,
    added: usize,
) -> clerse_protocol::FilePatch {
    clerse_protocol::FilePatch {
        path: path.into(),
        change,
        cut: None,
        hunks: vec![clerse_protocol::PatchHunk {
            old_start: 1,
            new_start: 1,
            lines: (0..added).map(|i| format!("+{i}")).collect(),
        }],
    }
}

fn ask_card(req: PermissionRequest) -> clerse_ui::canvas::scene::PermissionCard {
    let mut m = model(chain());
    m.apply(Event::ControlRequest(req));
    let d = run(&m, &UiState::default());
    let Some(Item::Permission(card)) = items(&d, 1).last() else {
        panic!("no card")
    };
    card.clone()
}

#[test]
fn every_file_of_an_edit_ask_is_named() {
    use clerse_protocol::FileChange::{Added, Deleted, Edited};
    let mut req = request("r1", 1, 4, "Edit", json!({}));
    req.driver = clerse_protocol::Driver::Codex;
    req.tool_name = "edits outside this folder".into();
    req.files = vec![
        edits("a.rs", Edited, 7),
        edits("/x/b.rs", Added, 5),
        edits("c.rs", Deleted, 0),
        edits("d\u{202e}sr.rs\n", Edited, 3),
    ];
    let card = ask_card(req);
    assert_eq!(
        (card.title.as_str(), card.command.as_str()),
        ("Codex wants to edit", "4 files")
    );
    let files: Vec<_> = (card.files.iter())
        .map(|f| (f.path.as_str(), f.change, f.added, f.rows.len()))
        .collect();
    assert_eq!(
        files,
        [
            ("a.rs", None, 7, 7),
            ("/x/b.rs", Some("new"), 5, 5),
            ("c.rs", Some("deleted"), 0, 0),
            ("d\u{fffd}sr.rs\u{fffd}", None, 3, 3),
        ]
    );
    let always = card.options.iter().find(|o| o.key == "a").unwrap();
    assert_eq!(
        always.label,
        "always, in this project: edits outside this folder"
    );
}

#[test]
fn a_claude_card_says_what_its_edit_does() {
    let covers = |tool: &str| {
        let req = request("r1", 1, 4, tool, json!({}));
        crate::derive::always_covers(&req).unwrap()
    };
    let input = json!({"file_path": "a.rs", "old_string": "x", "new_string": "y"});
    let card = ask_card(request("r1", 1, 4, "Edit", input));
    assert_eq!(
        (card.title.as_str(), card.command.as_str()),
        ("Claude wants to edit", "a.rs")
    );
    let [file] = &card.files[..] else {
        panic!("{:?}", card.files)
    };
    assert_eq!((file.path.as_str(), file.rows.len()), ("a.rs", 2));
    assert_eq!(card.details, [covers("Edit")]);
    let input =
        json!({"file_path": "a.rs", "old_string": "x", "new_string": "y", "replace_all": true});
    let all = ask_card(request("r1", 1, 4, "Edit", input));
    assert_eq!(
        all.details,
        [
            "in every place of the file that has this text",
            &covers("Edit")
        ]
    );
    let input = json!({"notebook_path": "a.ipynb", "cell_id": "c1", "edit_mode": "delete"});
    let cell = ask_card(request("r1", 1, 4, "NotebookEdit", input));
    assert_eq!(cell.command, "a.ipynb");
    assert_eq!(cell.details, ["delete: cell c1", &covers("NotebookEdit")]);
    let labels: Vec<_> = card.options.iter().map(|o| o.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "allow once",
            "always allow Edit in this project",
            "reject",
            "defer",
            "deny and tell Claude why"
        ]
    );
}

#[test]
fn a_claude_card_says_how_far_an_always_reaches() {
    let reach = "in all its chats and by their agents, until removed in the Hub";
    for (tool, input, covers) in [
        (
            "Bash",
            json!({"command": "ls"}),
            "any command, also outside its folder",
        ),
        (
            "Edit",
            json!({"file_path": "/a", "old_string": "a", "new_string": "b"}),
            "any file, also outside its folder",
        ),
        (
            "mcp__docs__search",
            json!({"q": "x"}),
            "whatever it is asked",
        ),
    ] {
        let says = format!("always allow {tool} in this project: {covers}, {reach}");
        let req = request("r1", 1, 4, tool, input);
        let card = ask_card(req.clone());
        assert_eq!(card.details, std::slice::from_ref(&says));
        let button = card.options.iter().find(|o| o.key == "a").unwrap();
        assert_eq!(button.tip, Some(says));
        let once = clerse_protocol::Allow::Once;
        assert_eq!(
            ask_card(PermissionRequest { allow: once, ..req }).details,
            [""; 0]
        );
    }
}

#[test]
fn a_card_that_a_rule_raised_says_whose_and_offers_no_always() {
    use clerse_protocol::RuleSource::{Local, Managed, Other, Project, User};
    for (whose, rule) in [
        (
            Project,
            "a rule in the project's settings (.claude/settings.json)",
        ),
        (
            Local,
            "a rule in your settings for this project (.claude/settings.local.json)",
        ),
        (User, "a rule in your own Claude settings"),
        (Managed, "a rule in your organization's settings"),
        (Other, "one of Claude's rules"),
    ] {
        let mut req = request("r1", 1, 4, "Bash", json!({"command": "python3 x.py"}));
        req.allow = clerse_protocol::Allow::Once;
        req.ask_rule = Some(whose);
        let card = ask_card(req);
        let says = "wants this asked every time, even if Bash is always allowed";
        assert_eq!(card.details, [format!("asks because: {rule} {says}")]);
        let keys: String = card.options.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(keys, "yndr");
    }
    let mut req = request(
        "r1",
        1,
        4,
        "Bash",
        json!({"command": "touch a && python3 x.py"}),
    );
    req.allow = clerse_protocol::Allow::Once;
    req.ask_rule = Some(clerse_protocol::RuleSource::Unnamed);
    assert_eq!(
        ask_card(req).details,
        [
            "asks because: a part of this command is on an ask list or needs a yes of its own \
          (Claude does not say which), even if Bash is always allowed"
        ]
    );
}

#[test]
fn an_answered_question_shows_the_choice() {
    let ask = ToolCall {
        id: "q".into(),
        name: "question".into(),
        kind: clerse_protocol::ToolKind::Question,
        input: json!({"questions": [{"question": "Which DB?", "options":
            [{"label": "SQLite"}, {"label": "Post\u{200b}gres"}]}]}),
        result: Some(String::new()),
        ..Default::default()
    };
    let mut nodes = chain();
    nodes[3].content.tools = vec![ask.clone()];
    let d = run(&codex_model(nodes), &UiState::default());
    assert_eq!(items(&d, 1).len(), 5);
    let card = Item::Question {
        question: "Which DB?".into(),
        options: vec!["SQLite".into(), "Post\u{fffd}gres".into()],
    };
    assert_eq!(items(&d, 1).last(), Some(&card));
    for (said, verb, target) in [
        ("SQLite", "You chose:", "SQLite"),
        ("neither", "Asked:", "Which DB?"),
    ] {
        let mut nodes = chain();
        nodes[1].content.tools = vec![ask.clone()];
        nodes[2].content.text = said.into();
        let d = run(&codex_model(nodes), &UiState::default());
        assert!(!items(&d, 1).contains(&card));
        let row = items(&d, 1).iter().find_map(|i| match i {
            Item::Tool(r) => Some((r.verb.as_str(), r.target.as_str())),
            _ => None,
        });
        assert_eq!(row, Some((verb, target)));
    }
}

fn asked_which_db(outcome: PermissionOutcome, answers: Option<Value>) -> Node {
    let mut reply = a(4, 3);
    reply.status = match outcome {
        PermissionOutcome::Cancelled => NodeStatus::Error,
        _ => NodeStatus::Streaming,
    };
    let mut input = json!({"questions": [{"question": "Which DB?", "optional": true,
        "options": [{"label": "SQLite"}, {"label": "Postgres"}]}]});
    if let Some(answers) = answers {
        input["answers"] = answers;
    }
    let mut ask = tool("AskUserQuestion", input, None, false);
    ask.permission = Some(ToolPermission {
        outcome,
        requested_at: NOW,
        resolved_at: None,
        message: None,
    });
    reply.content.tools = vec![ask];
    reply
}

fn picked_sqlite() -> (Model, Call) {
    let mut nodes = chain();
    nodes[3] = asked_which_db(PermissionOutcome::Pending, None);
    let ask = nodes[3].content.tools[0].clone();
    let mut m = model(nodes);
    let mut req = request("r1", 1, 4, "AskUserQuestion", ask.input);
    req.tool_use_id = Some(ask.id);
    m.apply(Event::ControlRequest(req));
    let calls = m.key("1");
    let [call @ Call::PermissionRespond { .. }] = &calls[..] else {
        panic!("{calls:?}")
    };
    (m, call.clone())
}

fn question_row(m: &Model) -> (String, String) {
    let d = run(m, &UiState::default());
    let row = items(&d, 1).iter().rev().find_map(|i| match i {
        Item::Tool(r) => Some((r.verb.clone(), r.target.clone())),
        _ => None,
    });
    row.expect("a row for the question")
}

fn resolved(outcome: PermissionOutcome) -> Event {
    Event::PermissionResolved {
        request_id: "r1".into(),
        allowed: outcome == PermissionOutcome::Allowed,
        reason: String::new(),
        tool_use_id: Some("t-AskUserQuestion".into()),
        node_id: Some(4),
        agent_id: None,
        outcome: Some(outcome),
        resolved_at: Some(NOW),
        message: None,
    }
}

fn asked_row() -> (String, String) {
    ("Asked:".into(), "Which DB?".into())
}

fn chose_row(what: &str) -> (String, String) {
    ("You chose:".into(), what.into())
}

#[test]
fn an_answer_lost_with_the_daemon_is_not_shown_as_chosen() {
    let (mut m, call) = picked_sqlite();
    m.on_lost(9, &call);
    m.on_closed("socket closed");
    m.on_connected();
    m.on_response(&Call::EventsSubscribe { project_id: 1 }, Ok(json!([])));
    let mut nodes = chain();
    nodes[3] = asked_which_db(PermissionOutcome::Cancelled, None);
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    assert!(m.permissions.is_empty());
    assert_eq!(question_row(&m), asked_row());
}

#[test]
fn a_pick_after_an_answer_on_the_phone_is_not_shown_as_chosen() {
    use PermissionOutcome::Unknown;
    let not_found =
        || clerse_protocol::RpcError::new(clerse_protocol::ErrorCode::NotFound, "not pending");
    for refused in [true, false] {
        let (mut m, call) = picked_sqlite();
        match refused {
            true => m.on_response(&call, Err(not_found())),
            false => m.on_response(&call, Ok(Value::Null)),
        };
        m.apply(resolved(Unknown));
        m.apply(Event::NodeUpdated {
            node: asked_which_db(Unknown, None),
        });
        assert_eq!(question_row(&m), asked_row(), "refused: {refused}");
    }
}

#[test]
fn a_question_shows_the_answer_the_daemon_holds_and_not_the_click() {
    use PermissionOutcome::{Allowed, Cancelled};
    let (mut m, call) = picked_sqlite();
    m.on_response(&call, Ok(Value::Null));
    m.apply(resolved(Allowed));
    for what in ["SQLite", "Postgres"] {
        m.apply(Event::NodeUpdated {
            node: asked_which_db(Allowed, Some(json!({"Which DB?": what}))),
        });
        assert_eq!(question_row(&m), chose_row(what));
    }
    m.apply(resolved(Cancelled));
    m.apply(Event::NodeUpdated {
        node: asked_which_db(Cancelled, None),
    });
    assert_eq!(question_row(&m), asked_row(), "the CLI never heard it");
}

#[test]
fn a_question_left_empty_says_so_after_a_restart_too() {
    let mut nodes = chain();
    let left = json!({"Which DB?": null});
    nodes[3] = asked_which_db(PermissionOutcome::Allowed, Some(left));
    assert_eq!(question_row(&model(nodes)), chose_row("leave it empty"));
}

#[test]
fn codex_chats_do_not_name_claude() {
    let mut m = codex_model(chain());
    let agent = |m: &Model| {
        let d = run(m, &UiState::default());
        win(&d, 1).about.as_ref().unwrap().agent.clone()
    };
    assert_eq!(agent(&m), "Codex");
    m.edit_reply_display(4, None, "mine".into());
    assert!(!m.status.contains("Claude"), "{}", m.status);
    m.accounts[1].driver = clerse_protocol::Driver::Unknown;
    assert_eq!(agent(&m), "Work");
    assert_eq!(agent(&model(chain())), "Claude");
}

#[test]
fn a_question_that_timed_out_can_still_be_read() {
    let mut nodes = chain();
    nodes[3].content.tools = vec![ToolCall {
        id: "q".into(),
        name: "AskUserQuestion".into(),
        kind: clerse_protocol::ToolKind::Question,
        input: json!({"questions": [
            {"question": "Which DB?", "options": [{"label": "SQLite"}]},
            {"question": "And which\nport?", "options": [{"label": "80"}]},
        ]}),
        result: Some("Timed out waiting for approval in Clerse".into()),
        permission: Some(ToolPermission {
            outcome: PermissionOutcome::TimedOut,
            requested_at: 1,
            resolved_at: Some(2),
            message: None,
        }),
        ..Default::default()
    }];
    let d = run(&model(nodes), &UiState::default());
    let Item::Tool(r) = &items(&d, 1)[4] else {
        panic!("{:?}", items(&d, 1));
    };
    assert_eq!(r.verb, "Asked:");
    assert_eq!(r.target, "Which DB? And which port?");
    assert_eq!(r.stat.as_deref(), Some("timed out"));
    assert_eq!(r.state, ToolState::Failed);
}

fn opens_a_chat(tool: &str, opens: Value) -> PermissionRequest {
    let input = json!({"text": opens["text"], "folder": "/tmp/asked"});
    let mut req = serde_json::to_value(request("r1", 1, 4, tool, input)).unwrap();
    req["allow"] = json!("once");
    req["opens"] = opens;
    serde_json::from_value(req).unwrap()
}

#[test]
fn a_card_that_opens_a_chat_says_so_in_words() {
    let starts = json!({"starts": {"folder": "/tmp/shop", "account": "Claude"}});
    let new = json!({"kind": "new", "text": "List what is missing.", "outcome": starts});
    let starts = json!({"starts": {"account": "Claude"}});
    let branch = json!({"kind": "branch", "text": "Try it.", "outcome": starts});
    for (tool, opens, title, words) in [
        (
            "mcp__clerse__open_chat",
            new,
            "Claude wants to open a new chat",
            "\u{201c}List what is missing.\u{201d}",
        ),
        (
            "mcp__clerse__branch_chat",
            branch,
            "Claude wants to open a branch of this chat",
            "\u{201c}Try it.\u{201d}",
        ),
    ] {
        let card = ask_card(opens_a_chat(tool, opens));
        assert_eq!((&card.title[..], &card.command[..]), (title, words));
        assert_eq!(card.details, [""; 0]);
        let keys: String = card.options.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(keys, "yndr");
    }
}

#[test]
fn the_rows_of_an_opening_say_where_and_on_whose_quota() {
    let says = |account: &str| {
        let quota = format!("Uses the quota of \u{201c}{account}\u{201d}");
        vec!["Starts at once, in Auto mode".into(), quota.into()]
    };
    let row = |label, place: &str, is_path| PermOpeningRow {
        label,
        place: place.to_owned().into(),
        is_path,
    };
    let repos = json!(["/tmp/designs", "/tmp/a\u{202e}b"]);
    let in_words = "a new folder of Clerse";
    for (kind, starts, rows, account) in [
        (
            "new",
            json!({"folder": "/tmp/shop", "repos": repos, "account": "Claude"}),
            vec![
                row("Folder", "/tmp/shop", true),
                row("Repo", "/tmp/designs", true),
                row("Repo", "/tmp/a\u{fffd}b", true),
            ],
            "Claude",
        ),
        (
            "new",
            json!({"account": "Wo\u{200b}rk"}),
            vec![row("Folder", in_words, false)],
            "Wo\u{fffd}rk",
        ),
        ("branch", json!({"account": "Claude"}), vec![], "Claude"),
    ] {
        let opens = json!({"kind": kind, "text": "t", "outcome": {"starts": starts}});
        let card = ask_card(opens_a_chat("mcp__clerse__open_chat", opens));
        let says = says(account);
        assert_eq!(card.opening, Some(PermOpening { rows, says }), "{kind}");
    }
}

#[test]
fn a_card_that_names_a_question_first_does_not_say_the_chat_starts_at_once() {
    let waits = "this folder has its own Claude settings: you are asked about them before the \
                 agent runs";
    for (tool, kind) in [
        ("mcp__clerse__open_chat", "new"),
        ("mcp__clerse__branch_chat", "branch"),
    ] {
        let opens =
            json!({"kind": kind, "text": "t", "outcome": {"starts": {"account": "Claude"}}});
        let mut req = opens_a_chat(tool, opens);
        req.details = vec![waits.into()];
        let card = ask_card(req);
        let says = card.opening.map(|opening| opening.says);
        let quota = "Uses the quota of \u{201c}Claude\u{201d}";
        assert_eq!(
            says,
            Some(vec!["Opens in Auto mode".into(), quota.into()]),
            "{kind}"
        );
        assert_eq!(card.details, [waits], "{kind}");
    }
}

#[test]
fn a_card_that_opens_nothing_keeps_the_message_and_says_why() {
    let why = "Clerse has no folder /p\u{430}y\u{200b}: only the user can add one";
    let outcome = json!({"nothing": {"why": why}});
    let opens = json!({"kind": "new", "text": " Look\n\tat \u{202e}it. ", "outcome": outcome});
    let card = ask_card(opens_a_chat("mcp__clerse__open_chat", opens));
    assert_eq!(card.title, "Claude wants to open a new chat");
    let words = "\u{201c}Look\n    at \u{fffd}it.\u{201d}";
    assert_eq!(
        (&card.command[..], card.place),
        (words, CommandPlace::Quote)
    );
    assert_eq!(card.opening, None);
    let looks_like =
        "\u{201c}p\u{430}y\u{201d} mixes Latin letters with others that can look the same";
    let nothing =
        "nothing will open: Clerse has no folder /p\u{430}y\u{fffd}: only the user can add one";
    assert_eq!(card.details, [nothing, looks_like]);
}

#[test]
fn a_place_that_only_looks_like_another_is_named_on_the_card() {
    let other = "p\u{430}y";
    let word =
        format!("\u{201c}{other}\u{201d} mixes Latin letters with others that can look the same");
    for starts in [
        json!({"folder": other, "account": "a"}),
        json!({"folder": "/a", "repos": [other], "account": "a"}),
        json!({"account": other}),
    ] {
        let opens = json!({"kind": "new", "text": "t", "outcome": {"starts": starts}});
        let card = ask_card(opens_a_chat("mcp__clerse__open_chat", opens));
        assert_eq!(card.details, [&word[..]], "{starts}");
    }
}

#[test]
fn a_question_that_opens_a_chat_shows_the_chat_and_can_only_be_declined() {
    let outcome = json!({"starts": {"folder": "/tmp/shop", "account": "Work"}});
    let opens = json!({"kind": "new", "text": "Look.", "outcome": outcome});
    let mut req = opens_a_chat("question", opens);
    req.kind = clerse_protocol::ToolKind::Question;
    req.driver = clerse_protocol::Driver::Codex;
    req.allow = clerse_protocol::Allow::No;
    let words = "Allow clerse to run tool \"open_chat\"?";
    req.input = json!({"questions": [{"question": words, "options": [{"label": "Allow"}]}]});
    let card = ask_card(req);
    assert_eq!(card.title, "Codex wants to open a new chat");
    assert_eq!(card.command, "\u{201c}Look.\u{201d}");
    assert!(card.opening.is_some());
    let options: Vec<_> = (card.options.iter())
        .map(|o| (o.key.as_str(), o.label.as_str()))
        .collect();
    assert_eq!(options, [("n", "decline")]);
}

#[test]
fn a_request_that_does_not_say_what_opens_looks_like_any_other() {
    let input = json!({"text": "Look."});
    for opens in [Value::Null, json!({"kind": "of_a_newer_clerse"})] {
        let mut req = opens_a_chat("mcp__clerse__open_chat", opens);
        req.input = input.clone();
        let card = ask_card(req);
        assert_eq!(card.title, "Claude wants to use mcp__clerse__open_chat");
        assert_eq!(card.command, input.to_string());
        assert_eq!((card.place, card.opening), (CommandPlace::Beside, None));
    }
}
