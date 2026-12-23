use super::*;

#[test]
fn node_list_is_kept_in_preorder_and_newest_is_selected() {
    let m = model();
    assert_eq!(ids(&m), vec![1, 2, 3, 4]);
    assert_eq!(m.depth, vec![0, 1, 2, 2]);
    assert_eq!(m.selected, Some(4));
}

#[test]
fn j_k_walk_tree_order_and_stop_at_ends() {
    let mut m = model();
    press(&mut m, &["g", "g"]);
    assert_eq!(m.selected, Some(1));
    press(&mut m, &["j", "j"]);
    assert_eq!(m.selected, Some(3));
    press(&mut m, &["j", "j", "j"]);
    assert_eq!(m.selected, Some(4));
    press(&mut m, &["k"]);
    assert_eq!(m.selected, Some(3));
    press(&mut m, &["k", "k", "k", "k"]);
    assert_eq!(m.selected, Some(1));
}

#[test]
fn gg_needs_two_gs_and_capital_g_jumps_to_last() {
    let mut m = model();
    press(&mut m, &["g", "g"]);
    assert_eq!(m.selected, Some(1));
    press(&mut m, &["G"]);
    assert_eq!(m.selected, Some(4));
    // A key between the two g's cancels the chord.
    press(&mut m, &["g", "k", "g"]);
    assert_eq!(m.selected, Some(3));
}

#[test]
fn b_branches_from_the_selected_node_and_enters_insert() {
    let mut m = model();
    press(&mut m, &["k"]); // select 3
    let picked = clerse_protocol::TurnOptions {
        model: Some("opus".into()),
        ..Default::default()
    };
    m.turn_options = picked.clone();
    let calls = press(&mut m, &["b"]);
    assert_eq!(
        calls,
        vec![Call::BranchCreate {
            project_id: 1,
            parent_id: Some(3),
            message_id: None,
            options: picked,
        }]
    );
    let mut draft = node(9, Some(3), Role::User);
    draft.status = NodeStatus::Draft;
    m.on_response(&calls[0], Ok(json!(draft)));
    assert_eq!(m.selected, Some(9));
    assert_eq!(m.mode, Mode::Insert);
    assert_eq!(ids(&m), vec![1, 2, 3, 9, 4]);
}

#[test]
fn enter_inserts_esc_returns_to_normal() {
    let mut m = model();
    press(&mut m, &["enter"]);
    assert_eq!(m.mode, Mode::Insert);
    // In insert mode, j belongs to the text input, not navigation (and not the model).
    press(&mut m, &["j"]);
    assert!(m.prompt.text.is_empty());
    assert_eq!(m.selected, Some(4));
    press(&mut m, &["escape"]);
    assert_eq!(m.mode, Mode::Normal);
}

#[test]
fn insert_enter_sends_prompt_to_the_selected_windows_end() {
    let mut m = model();
    m.upsert(node(5, Some(4), Role::Assistant));
    m.select(Some(5));
    press(&mut m, &["enter"]);
    let calls = m.submit("hi");
    assert_eq!(
        calls,
        vec![Call::TurnSend {
            node_id: 5,
            prompt: "hi".into(),
            options: Default::default(),
            attachments: vec![],
        }]
    );
    // The text box keeps the keys: on the canvas the next message's letters would be keys.
    assert_eq!(m.mode, Mode::Insert);
    assert!(m.prompt.text.is_empty());
}

#[test]
fn an_answered_message_sends_from_its_reply_or_refuses() {
    let mut m = model();
    m.upsert(node(5, Some(3), Role::Assistant));
    m.select(Some(3)); // a message whose reply is 5
    press(&mut m, &["enter"]);
    let calls = m.submit("x");
    assert_eq!(
        calls,
        vec![Call::TurnSend {
            node_id: 5,
            prompt: "x".into(),
            options: Default::default(),
            attachments: vec![],
        }]
    );
    // Escape: the text box kept the keys. 4: a message without a reply.
    press(&mut m, &["escape"]);
    m.select(Some(4));
    press(&mut m, &["enter"]);
    let calls = m.submit("y");
    assert!(calls.is_empty());
    assert_eq!(m.mode, Mode::Insert);
    assert_eq!(m.prompt.text, "y", "prompt kept");
}

#[test]
fn capital_e_edits_the_chats_description_in_the_composer() {
    let mut m = model();
    m.nodes[0].content.description = Some("old".into());
    press(&mut m, &["E"]);
    assert_eq!(m.mode, Mode::Insert);
    assert_eq!(m.prompt.text, "old", "starts from the stored text");
    m.prompt.set("  new words ");
    let root = m.nodes[0].id;
    assert_eq!(
        press(&mut m, &["enter"]),
        vec![Call::ChatUpdate {
            node_id: root,
            title: None,
            tab_named: None,
            description: Some("new words".into()),
            by: clerse_protocol::Author::Owner,
            collection: None,
            state: None,
        }]
    );
    assert!(m.desc_armed.is_none() && m.mode == Mode::Normal);
    // Esc cancels; an empty text clears.
    press(&mut m, &["E", "escape"]);
    assert!(m.desc_armed.is_none() && m.mode == Mode::Normal);
    press(&mut m, &["E"]);
    m.prompt.set("");
    let calls = press(&mut m, &["enter"]);
    assert!(matches!(
        &calls[..],
        [Call::ChatUpdate { description: Some(d), .. }] if d.is_empty()
    ));
}

#[test]
fn ctrl_c_cancels_the_selected_chat_and_sends_nothing_without_one() {
    let mut m = model();
    // The turn may be in another project or not streamed here yet; it names the selected chat.
    assert!(m.selected.is_some());
    let cancel = Call::TurnCancel {
        node_id: m.selected,
    };
    assert_eq!(m.key("ctrl-c"), vec![cancel.clone()]);
    m.apply(Event::AssistantDelta {
        node_id: 2,
        text: "…".into(),
        offset: None,
    });
    assert_eq!(m.key("ctrl-c"), vec![cancel]);
    // Nothing selected: nothing is sent (the old `{}` meant every turn in every workspace;
    // review-6 #6 changed this test on purpose).
    m.selected = None;
    assert!(m.key("ctrl-c").is_empty());
    assert_eq!(m.status, "no chat selected");
}

#[test]
fn whitespace_prompt_is_rejected_with_a_message() {
    let mut m = model();
    press(&mut m, &["enter"]);
    let calls = m.submit("  ");
    assert!(calls.is_empty());
    assert_eq!(m.mode, Mode::Insert);
    assert!(m.status.contains("empty prompt"));
}

#[test]
fn busy_turn_send_gives_the_prompt_back() {
    let mut m = model();
    m.upsert(node(5, Some(4), Role::Assistant));
    m.select(Some(5));
    press(&mut m, &["enter"]);
    let calls = m.submit("x");
    m.on_response(
        &calls[0],
        Err(RpcError::new(ErrorCode::Busy, "a turn is running")),
    );
    assert_eq!(m.returned, [(5, "x".into())]);
    assert_eq!(m.status, "A turn is running");
}

#[test]
fn prompt_in_empty_project_creates_a_root_then_sends() {
    let mut m = Model::new("/");
    m.on_connected();
    m.on_response(&Call::ProjectList {}, Ok(json!([project(1, "a")])));
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!([])));
    press(&mut m, &["enter"]);
    let calls = m.submit("hi");
    assert_eq!(
        calls,
        vec![Call::BranchCreate {
            project_id: 1,
            parent_id: None,
            message_id: None,
            options: Default::default(),
        }]
    );
    let next = m.on_response(&calls[0], Ok(json!(node(1, None, Role::User))));
    assert_eq!(
        next,
        vec![Call::TurnSend {
            node_id: 1,
            prompt: "hi".into(),
            options: Default::default(),
            attachments: vec![],
        }]
    );
}

#[test]
fn turn_started_selects_the_assistant_node() {
    let mut m = model();
    m.upsert(node(5, Some(4), Role::Assistant));
    m.select(Some(5));
    press(&mut m, &["enter"]);
    let calls = m.submit("x");
    let mut a = node(7, Some(6), Role::Assistant);
    a.status = NodeStatus::Streaming;
    let started = json!({"user_node": node(6, Some(5), Role::User), "assistant_node": a});
    m.on_response(&calls[0], Ok(started));
    assert_eq!(m.selected, Some(7));
    assert_eq!(ids(&m), vec![1, 2, 3, 4, 5, 6, 7]);
}

/// review-p4 high 2: a held message the queue sends for chat A must not pull the user out of
/// chat B, where they are typing.
#[test]
fn a_turn_started_in_another_window_keeps_the_selection() {
    let mut m = model();
    m.upsert(node(5, None, Role::User));
    m.upsert(node(6, Some(5), Role::Assistant));
    m.select(Some(6));
    press(&mut m, &["enter"]);
    let call = Call::TurnSend {
        node_id: 4,
        prompt: "held".into(),
        options: Default::default(),
        attachments: vec![],
    };
    let mut a = node(8, Some(7), Role::Assistant);
    a.status = NodeStatus::Streaming;
    let started = json!({"user_node": node(7, Some(4), Role::User), "assistant_node": a});
    m.on_response(&call, Ok(started));
    assert_eq!(m.selected, Some(6), "typing in chat B stays in B");
    assert_eq!(m.mode, Mode::Insert);
    assert!(
        m.index_of(8).is_some(),
        "the reply is still shown in its chat"
    );
}

#[test]
fn permission_keys_map_to_decisions() {
    for (key, decision) in [
        ("y", Decision::Allow),
        ("n", Decision::Deny),
        ("a", Decision::AllowAlways),
        ("d", Decision::Defer),
    ] {
        let mut m = model();
        m.apply(Event::ControlRequest(permission(
            "r1",
            "Write",
            json!({"file_path": "x"}),
        )));
        assert_eq!(m.mode, Mode::Modal);
        // Navigation keys do nothing while a modal is up.
        assert!(m.key("j").is_empty());
        let calls = m.key(key);
        assert!(
            matches!(&calls[..], [Call::PermissionRespond { request_id, decision: d, .. }]
                if request_id == "r1" && *d == decision),
            "{key}: {calls:?}"
        );
        m.apply(Event::PermissionResolved {
            request_id: "r1".into(),
            node_id: None,
            agent_id: None,
            allowed: decision == Decision::Allow,
            reason: String::new(),
            outcome: None,
            resolved_at: None,
            message: None,
            tool_use_id: None,
        });
        assert_eq!(m.mode, Mode::Normal);
        assert!(m.permissions.is_empty());
    }
}

/// A request that takes no "always", or no allow at all, is not answered by those keys.
#[test]
fn keys_answer_no_more_than_the_request_takes() {
    use clerse_protocol::Allow;
    for (allow, dead) in [(Allow::Once, "a"), (Allow::No, "ya")] {
        let mut m = model();
        let mut ask = permission("r1", "Write", json!({"file_path": "x"}));
        ask.allow = allow;
        m.apply(Event::ControlRequest(ask));
        for key in dead.chars() {
            assert!(m.key(&key.to_string()).is_empty(), "{allow:?} {key}");
        }
        assert_eq!(m.key("n").len(), 1, "{allow:?}: a deny always works");
    }
}

#[test]
fn modal_returns_to_insert_and_keeps_the_draft() {
    let mut m = model();
    // The draft itself lives in the composer's text input (views); the model keeps the mode.
    press(&mut m, &["enter"]);
    m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
    assert_eq!(m.mode, Mode::Modal);
    // A duplicate (e.g. re-sent on subscribe) is not queued twice.
    m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
    assert_eq!(m.permissions.len(), 1);
    m.apply(Event::PermissionResolved {
        request_id: "r1".into(),
        node_id: None,
        agent_id: None,
        allowed: false,
        reason: "timed out".into(),
        outcome: None,
        resolved_at: None,
        message: None,
        tool_use_id: None,
    });
    assert_eq!(m.mode, Mode::Insert);
    assert_eq!(
        m.selected,
        Some(4),
        "typing: the card does not move the selection"
    );
    assert!(m.status.contains("timed out"));
}

#[test]
fn a_question_that_takes_no_answer_gets_none() {
    let input = json!({"questions": [{"question": "Password?", "options": [{"label": "A"}]}]});
    let mut ask = permission("q1", "AskUserQuestion", input);
    ask.allow = clerse_protocol::Allow::No;
    let mut m = model();
    m.apply(Event::ControlRequest(ask));
    for key in ["1", "enter", "y", "a", "j", "enter"] {
        assert!(m.key(key).is_empty(), "{key}");
    }
    let declined = m.key("n");
    assert!(
        matches!(&declined[..], [Call::PermissionRespond { decision, .. }] if *decision == Decision::Deny)
    );
}

#[test]
fn ask_user_question_answers_with_the_picked_label() {
    let input = json!({"questions": [{
        "question": "Do you prefer red or blue?", "header": "Color", "multiSelect": false,
        "options": [{"label": "Red", "description": "r"}, {"label": "Blue", "description": "b"}]
    }]});
    let mut m = model();
    m.apply(Event::ControlRequest(permission(
        "q1",
        "AskUserQuestion",
        input.clone(),
    )));
    // y is not an answer here; j moves to Blue, Enter picks it.
    assert!(m.key("y").is_empty());
    let calls = press(&mut m, &["j", "enter"]);
    let mut expected = input.clone();
    expected["answers"] = json!({"Do you prefer red or blue?": "Blue"});
    assert_eq!(
        calls,
        vec![Call::PermissionRespond {
            request_id: "q1".into(),
            decision: Decision::Allow,
            updated_input: Some(expected),
            message: None
        }]
    );
    // Digits pick directly too.
    let mut m = model();
    m.apply(Event::ControlRequest(permission(
        "q2",
        "AskUserQuestion",
        input,
    )));
    let calls = m.key("1");
    assert!(
        matches!(&calls[..], [Call::PermissionRespond { updated_input: Some(v), .. }]
        if v["answers"]["Do you prefer red or blue?"] == "Red")
    );
}

/// A question that takes several answers: a row is ticked and the tick taken off again, nothing goes
/// out before Enter, and then all that is ticked, as a list in the order of the rows.
#[test]
fn a_question_that_takes_several_answers_waits_for_enter() {
    let two = json!({"questions": [
        {"question": "Which?", "multiSelect": true,
            "options": [{"label": "A"}, {"label": "B, C"}, {"label": "D"}]},
        {"question": "And?", "options": [{"label": "E"}]},
    ]});
    let asked = |input: &Value| {
        let mut m = model();
        m.apply(Event::ControlRequest(permission(
            "q",
            "AskUserQuestion",
            input.clone(),
        )));
        m
    };
    let answers = |calls: &[Call]| match calls {
        [
            Call::PermissionRespond {
                updated_input: Some(v),
                ..
            },
        ] => v["answers"].clone(),
        _ => panic!("{calls:?}"),
    };
    let mut m = asked(&two);
    assert!(m.takes_several());
    assert!(m.key("enter").is_empty(), "nothing is ticked");
    assert!(m.ticked.none && m.question_index() == 0);
    // 3, then 1 by the cursor, 2 on and off and on.
    assert!(press(&mut m, &["3", "k", "k", " ", "2", "2", "2"]).is_empty());
    assert_eq!(m.ticked.options, [0, 1, 2].into());
    assert!(!m.ticked.none);
    assert!(press(&mut m, &["1", "enter"]).is_empty());
    assert!(m.question_index() == 1 && !m.takes_several());
    assert_eq!(m.ticked, Ticks::default());
    assert_eq!(
        answers(&m.key("1")),
        json!({"Which?": ["B, C", "D"], "And?": "E"})
    );

    // Own words are one of them: written, taken off, written again, sent from the last row.
    let one = json!({"questions": [two["questions"][0]]});
    let mut m = asked(&one);
    m.key("4");
    assert!(std::mem::take(&mut m.own_words));
    assert!(m.answer_in_words("q", 0, " mine ").is_empty());
    assert_eq!(m.ticked.words.as_deref(), Some("mine"));
    m.key("4");
    assert_eq!((m.own_words, m.ticked.words.clone()), (false, None));
    assert_eq!(m.take_lost_reason("q").as_deref(), Some("mine"));
    m.answer_in_words("q", 0, "mine");
    // What reads as an option is that option.
    m.answer_in_words("q", 0, "D");
    let sent = m.key(" ");
    assert_eq!(answers(&sent), json!({"Which?": ["D", "mine"]}));
    // The daemon did not get it: ticked as before.
    m.not_answered("q", None);
    assert_eq!(m.ticked.options, [2].into());
    assert_eq!(answers(&m.key("enter")), json!({"Which?": ["D", "mine"]}));

    // It times out: the ticked words are not lost.
    let mut m = asked(&one);
    m.answer_in_words("q", 0, "mine");
    m.key("1");
    m.drop_permission("q");
    let back: Vec<_> = m.returned.iter().map(|(_, w)| w.text.as_str()).collect();
    assert_eq!(back, ["mine"]);

    // One that needs no answer has a row for that.
    let mut left = one.clone();
    left["questions"][0]["optional"] = json!(true);
    let calls = press(&mut asked(&left), &["1", "4"]);
    assert_eq!(answers(&calls), json!({"Which?": null}));
}

/// M3: own words the user took off again are not in the field of the next question.
#[test]
fn words_taken_off_one_question_are_not_for_the_next() {
    let input = json!({"questions": [
        {"question": "Which?", "multiSelect": true, "options": [{"label": "A"}]},
        {"question": "And?", "options": [{"label": "B"}]},
    ]});
    let mut m = model();
    let ask = permission("q", "AskUserQuestion", input);
    m.apply(Event::ControlRequest(ask));
    m.answer_in_words("q", 0, "mine");
    // The tick off the words, one on "A", then Done.
    assert!(press(&mut m, &["2", "1", "enter"]).is_empty());
    assert_eq!(m.question_index(), 1);
    press(&mut m, &["2"]);
    assert!(m.own_words);
    assert_eq!(m.take_lost_reason("q"), None);
}

/// A form of Antigravity's: what need not be answered has a row of its own for that.
#[test]
fn an_optional_question_can_be_left_empty() {
    let input = json!({"questions": [
        {"question": "Why?", "options": [{"label": "A"}], "optional": true},
        {"question": "Name?", "options": [], "optional": true},
        {"question": "Which?", "options": [{"label": "B"}]},
    ]});
    let mut m = model();
    m.apply(Event::ControlRequest(permission(
        "q",
        "AskUserQuestion",
        input,
    )));
    let rows = questions(&m.permissions[0])
        .into_iter()
        .map(|q| q.options.len());
    assert_eq!(rows.collect::<Vec<_>>(), [2, 1, 1]);
    let calls = press(&mut m, &["2", "1", "1"]);
    let [
        Call::PermissionRespond {
            updated_input: Some(v),
            ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?}");
    };
    assert_eq!(
        v["answers"],
        json!({"Why?": null, "Name?": null, "Which?": "B"})
    );
}

/// Review 4: Esc in the composer over a waiting card leaves the text box and gives the card
/// the keys back; it never answers the card. On the canvas it does not either: what is ticked and
/// answered so far stays.
#[test]
fn esc_from_the_composer_returns_to_a_waiting_card_unanswered() {
    let question = json!({"questions": [{
        "question": "Red or blue?", "header": "Color", "multiSelect": false,
        "options": [{"label": "Red", "description": "r"}, {"label": "Blue", "description": "b"}]
    }, {"question": "Which?", "multiSelect": true, "options": [{"label": "A"}, {"label": "B"}]}]});
    for (tool, input) in [
        ("AskUserQuestion", question),
        ("Write", json!({"file_path": "x"})),
    ] {
        // The card arrived on the canvas, then a click put the keys in the composer.
        let mut m = model();
        m.apply(Event::ControlRequest(permission("r1", tool, input.clone())));
        m.keys_moved(true);
        assert!(m.key("escape").is_empty(), "{tool}: Esc left the composer");
        assert_eq!(m.mode, Mode::Modal, "{tool}: the card has the keys");
        assert_eq!(m.permissions.len(), 1, "{tool}: still waiting");
        m.keys_moved(false);
        // The card arrived while typing: the same.
        let mut m = model();
        press(&mut m, &["enter"]);
        m.apply(Event::ControlRequest(permission("r1", tool, input)));
        assert!(m.key("escape").is_empty(), "{tool}: typing, Esc only left");
        assert_eq!(m.mode, Mode::Modal);
        m.keys_moved(false);
        // Now on the canvas.
        if tool == "AskUserQuestion" {
            assert!(press(&mut m, &["2", "1"]).is_empty());
        }
        let so_far = (m.question_index(), m.ticked.clone());
        assert!(press(&mut m, &["escape", "escape"]).is_empty(), "{tool}");
        assert_eq!((m.question_index(), m.ticked.clone()), so_far);
        assert_eq!(m.permissions.len(), 1);
    }
}

#[test]
fn assistant_delta_appends_to_its_node_only() {
    let mut m = model();
    m.apply(Event::AssistantDelta {
        node_id: 2,
        text: "Hel".into(),
        offset: None,
    });
    m.apply(Event::AssistantDelta {
        node_id: 2,
        text: "lo".into(),
        offset: None,
    });
    assert_eq!(m.nodes[1].content.text, "Hello");
    assert_eq!(m.nodes[1].status, NodeStatus::Streaming);
    assert!(
        m.nodes
            .iter()
            .filter(|n| n.id != 2)
            .all(|n| n.content.text.is_empty())
    );
    // Unknown node: ignored, no panic.
    m.apply(Event::AssistantDelta {
        node_id: 99,
        text: "x".into(),
        offset: None,
    });
}

#[test]
fn node_created_inserts_in_preorder_and_ignores_other_projects() {
    let mut m = model();
    m.apply(Event::NodeCreated {
        node: node(5, Some(3), Role::Assistant),
    });
    assert_eq!(ids(&m), vec![1, 2, 3, 5, 4]);
    assert_eq!(m.depth, vec![0, 1, 2, 3, 2]);
    let mut other = node(6, None, Role::User);
    other.project_id = 2;
    m.apply(Event::NodeCreated { node: other });
    assert_eq!(m.nodes.len(), 5);
    m.selected = None;
    m.apply(Event::NodeCreated {
        node: node(7, Some(5), Role::User),
    });
    assert_eq!(m.selected, Some(7), "with nothing selected, a new node is");
}

#[test]
fn a_turn_starting_elsewhere_takes_the_selection_unless_typing() {
    let mut m = model();
    m.selected = Some(2);
    let streaming = |id| {
        let mut n = node(id, Some(3), Role::Assistant);
        n.status = NodeStatus::Streaming;
        n
    };
    m.apply(Event::NodeCreated { node: streaming(5) });
    assert_eq!(m.selected, Some(5));
    // Typing: the selection stays.
    m.mode = Mode::Insert;
    m.apply(Event::NodeCreated { node: streaming(6) });
    assert_eq!(m.selected, Some(5));
    // A request card is up (opened while typing): the selection stays on it.
    m.mode = Mode::Modal;
    m.prev_mode = Mode::Insert;
    m.apply(Event::NodeCreated { node: streaming(8) });
    assert_eq!(m.selected, Some(5));
    // A finished node does not move it either.
    m.mode = Mode::Normal;
    m.apply(Event::NodeCreated {
        node: node(7, Some(3), Role::Assistant),
    });
    assert_eq!(m.selected, Some(5));
}

#[test]
fn tool_events_attach_to_the_node() {
    let mut m = model();
    m.apply(Event::ToolUse {
        node_id: 2,
        id: "t1".into(),
        name: "Write".into(),
        kind: crate::fixtures::kind_of("Write"),
        input: json!({}),
        started_at: None,
        text_offset: None,
    });
    m.apply(Event::ToolResult {
        files: vec![],
        node_id: 2,
        tool_use_id: "t1".into(),
        content: "ok".into(),
        is_error: false,
        stopped: None,
        finished_at: None,
    });
    assert_eq!(m.nodes[1].content.tools[0].result.as_deref(), Some("ok"));
}

#[test]
fn thinking_joins_the_reply_where_it_stands() {
    let mut m = model();
    let think = |index, text: &str, started_at| Event::ThinkingDelta {
        node_id: 2,
        index,
        text: text.into(),
        started_at,
        offset: None,
    };
    m.apply(think(0, "Let me", Some(5)));
    m.apply(think(0, " see.", None));
    let text = m.nodes[1].content.text.len() as u32;
    m.apply(Event::AssistantDelta {
        node_id: 2,
        text: "Hi.".into(),
        offset: None,
    });
    m.apply(think(1, "And", Some(9)));
    m.apply(think(7, "lost", None)); // a stretch we never saw start: nothing to add it to
    let got = &m.nodes[1].content.thinking;
    assert_eq!(got.len(), 2);
    assert_eq!(
        (got[0].text.as_str(), got[0].started_at),
        ("Let me see.", 5)
    );
    assert_eq!((got[0].text_offset, got[1].text_offset), (text, text + 3));
}

#[test]
fn add_project_flow_prefills_cwd_and_opens_it() {
    let mut m = Model::new("/home/me/code");
    m.on_response(&Call::ProjectList {}, Ok(json!([])));
    press(&mut m, &["ctrl-n"]);
    assert_eq!(m.mode, Mode::AddProject);
    assert_eq!(m.path_input.text, "/home/me/code");
    let calls = press(&mut m, &["/", "x", "enter"]);
    assert_eq!(
        calls,
        vec![Call::ProjectAdd {
            path: "/home/me/code/x".into(),
            collection_id: None,
        }]
    );
    let next = m.on_response(&calls[0], Ok(json!(project(3, "x"))));
    assert_eq!(m.project, Some(3));
    assert_eq!(next[0], Call::EventsSubscribe { project_id: 3 });
}

#[test]
fn brackets_cycle_the_chats_on_the_canvas() {
    let mut m = model(); // chat 1: 1 -> 2 -> {3, 4}
    m.upsert(node(5, None, Role::User));
    m.upsert(node(6, Some(5), Role::Assistant));
    let mut closed = node(7, None, Role::User);
    closed.content.off_canvas = true;
    m.upsert(closed);
    m.select(Some(3));
    assert!(m.key("]").is_empty());
    assert_eq!(m.selected, Some(6), "the next chat's newest node");
    m.key("]");
    assert_eq!(m.selected, Some(4), "wraps, skipping the closed chat");
    m.key("[");
    assert_eq!(m.selected, Some(6));
    assert_eq!(m.project, Some(1), "workspaces stay put");
}

#[test]
fn input_edits_take_whole_characters() {
    let mut i = Input::default();
    for k in ["h", "é", "y"] {
        i.edit(k);
    }
    i.edit("left");
    i.edit("backspace");
    assert_eq!(i.text, "hy");
    assert_eq!(i.cursor, 1);
    i.edit("home");
    i.edit("delete");
    assert_eq!(i.text, "y");
    i.set("a👍🏽e\u{301}");
    i.edit("left");
    i.edit("backspace");
    assert_eq!((i.text.as_str(), i.cursor), ("ae\u{301}", 1));
    i.edit("delete");
    assert_eq!(i.text, "a");
}

/// `:` and ctrl-k open no command palette (removed in H1): on the canvas both keys do
/// nothing at all, not even a "not in v0" status line.
#[test]
fn colon_and_ctrl_k_do_nothing_on_the_canvas() {
    let mut m = model();
    m.status = "ready".into();
    let (mode, sel) = (m.mode, m.selected);
    for k in [":", "ctrl-k"] {
        assert!(m.key(k).is_empty(), "{k}");
        assert_eq!(m.status, "ready", "{k}");
        assert_eq!((m.mode, m.selected), (mode, sel), "{k}");
    }
}

/// The canvas keys sheet is modal: only `?` and Esc close it; other keys are spent on it.
#[test]
fn the_canvas_keys_sheet_closes_on_question_mark_and_escape_only() {
    let mut m = model();
    let at = m.selected;
    for close in ["?", "escape"] {
        press(&mut m, &["?"]);
        assert!(m.help);
        press(&mut m, &["k", "j", "x"]);
        assert!(m.help, "a plain key leaves it open");
        assert_eq!(m.selected, at, "and does not move the canvas");
        press(&mut m, &[close]);
        assert!(!m.help, "{close}");
    }
}

/// A sheet opened alone over the canvas (the rail's Waiting and Settings) takes the Hub with it
/// when it closes, and the Hub's own sheets still close onto the list.
#[test]
fn closing_a_sheet_opened_alone_closes_the_hub() {
    use crate::hub::live::{Layer, open_settings};
    let mut m = model();
    press(&mut m, &["tab"]);
    assert_eq!(m.view, View::Menu);
    open_settings(&mut m.menu, None);
    press(&mut m, &["escape"]);
    assert_eq!(
        (m.view, m.menu.layer),
        (View::Menu, Layer::None),
        "over the list"
    );

    m.menu.opened();
    open_settings(&mut m.menu, None);
    m.menu.alone = true;
    m.menu.say("rule deleted");
    press(&mut m, &["escape"]);
    assert_eq!(m.view, View::Canvas, "alone: back to where it was opened");
    assert!(!m.menu.alone);
    assert!(
        m.menu.toast.is_none(),
        "the sheet's toast does not wait for the next Hub"
    );
}

/// REV2 D2: `node.list` was read while the reply ran: its answer has what the events after it say
/// once more.
#[test]
fn an_event_of_what_the_list_had_already_adds_nothing() {
    let mut m = model();
    let mut reply = node(2, Some(1), Role::Assistant);
    reply.status = NodeStatus::Streaming;
    reply.content.text = "ab".into();
    reply.content.tools = vec![ToolCall {
        id: "t1".into(),
        ..Default::default()
    }];
    reply.content.thinking = vec![Thinking {
        text: "hm".into(),
        ..Default::default()
    }];
    let list = json!([node(1, None, Role::User), reply]);
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(list));
    let says = |text: &str, offset| Event::AssistantDelta {
        node_id: 2,
        text: text.into(),
        offset: Some(offset),
    };
    let thinks = |text: &str, offset| Event::ThinkingDelta {
        node_id: 2,
        index: 0,
        text: text.into(),
        offset: Some(offset),
        started_at: None,
    };
    let calls = |id: &str| Event::ToolUse {
        node_id: 2,
        id: id.into(),
        name: "Bash".into(),
        kind: Default::default(),
        input: json!({}),
        started_at: None,
        text_offset: None,
    };
    let events = [
        says("b", 1),
        thinks("m", 1),
        calls("t1"),
        says("bc", 1), // half of it is new
        says("d", 3),
        thinks("m", 2),
        calls("t2"),
    ];
    for e in events {
        m.apply(e);
    }
    let c = &m.nodes[1].content;
    assert_eq!(
        (c.text.as_str(), c.thinking[0].text.as_str()),
        ("abcd", "hmm")
    );
    let ids: Vec<&str> = c.tools.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["t1", "t2"]);
}

/// "Other…", the row after the options, answers nothing by itself: the words typed for it do, and
/// only for the question they were typed for.
#[test]
fn a_question_is_answered_in_the_users_own_words() {
    let input = json!({"questions": [
        {"question": "Which?", "options": [{"label": "A"}]},
        {"question": "Name?", "options": []},
    ]});
    let mut m = model();
    let ask = permission("q", "AskUserQuestion", input.clone());
    m.apply(Event::ControlRequest(ask));
    assert!(press(&mut m, &["down", "down", "enter"]).is_empty());
    assert!(std::mem::take(&mut m.own_words), "the cursor stops on it");
    assert!(m.key("2").is_empty());
    assert!(std::mem::take(&mut m.own_words), "its number");
    assert!(m.key("3").is_empty() && !m.own_words, "no such row");
    assert!(m.answer_in_words("q", 0, "  ").is_empty());
    assert!(m.answer_in_words("other", 0, "x").is_empty());
    assert_eq!(m.question_index(), 0);
    assert!(m.answer_in_words("q", 0, " neither, B ").is_empty());
    assert_eq!(m.question_index(), 1);
    // Sent once more, it does not answer the next one.
    assert!(m.answer_in_words("q", 0, "neither, B").is_empty());
    let calls = m.answer_in_words("q", 1, "42");
    let [
        Call::PermissionRespond {
            decision: Decision::Allow,
            updated_input: Some(v),
            ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?}");
    };
    assert_eq!(v["questions"], input["questions"]);
    assert_eq!(v["answers"], json!({"Which?": "neither, B", "Name?": "42"}));
    // It did not arrive: what was written is there again.
    m.not_answered("q", None);
    assert_eq!(m.question_index(), 1);
    assert_eq!(m.take_lost_reason("q").as_deref(), Some("42"));
}

/// Another CLI takes own words only where its question says so.
#[test]
fn own_words_are_offered_where_the_cli_takes_them() {
    let input = json!({"questions": [
        {"question": "Which?", "options": [{"label": "A"}]},
        {"question": "Name?", "options": [], "typed": true},
    ]});
    let mut m = model();
    let mut ask = permission("q", "requestUserInput", input);
    ask.kind = clerse_protocol::ToolKind::Question;
    ask.driver = Driver::Codex;
    m.apply(Event::ControlRequest(ask));
    m.key("2");
    assert!(!m.own_words);
    assert!(m.answer_in_words("q", 0, "x").is_empty());
    assert_eq!(m.question_index(), 0);
    press(&mut m, &["1", "1"]);
    assert!(m.own_words);
    assert_eq!(m.answer_in_words("q", 1, "x").len(), 1);
}

/// Another chat's card gets the keys between two questions: it begins with its own first question, and
/// the first card goes on where it was.
#[test]
fn a_half_answered_question_card_keeps_its_answers_to_itself() {
    let two = json!({"questions": [
        {"question": "Which?", "options": [{"label": "A"}, {"label": "B"}]},
        {"question": "Where?", "options": [{"label": "C"}, {"label": "D"}]},
    ]});
    let mut m = model();
    let mut away = permission("x", "AskUserQuestion", two.clone());
    away.node_id = 9;
    m.apply(Event::ControlRequest(away));
    m.apply(Event::ControlRequest(permission(
        "y",
        "AskUserQuestion",
        two,
    )));
    assert_eq!(m.front_request(), Some("y"));
    assert!(press(&mut m, &["2", "down"]).is_empty());
    assert_eq!(m.question_index(), 1);
    m.apply(Event::NodeCreated {
        node: node(9, None, Role::User),
    });
    assert_eq!(m.front_request(), Some("y"), "of the selected chat");
    m.select(Some(9));
    assert_eq!(m.front_request(), Some("x"));
    assert_eq!((m.question_index(), m.option_cursor), (0, 0));
    assert_eq!((m.half_given("y").0, m.half_given("y").1.len()), (1, 1));
    assert!(m.key("1").is_empty());
    let calls = m.key("1");
    let [
        Call::PermissionRespond {
            updated_input: Some(v),
            ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?}")
    };
    assert_eq!(v["answers"], json!({"Which?": "A", "Where?": "C"}));
    m.drop_permission("x");
    assert_eq!(m.front_request(), None, "nothing waits in this chat now");
    m.show_front();
    assert_eq!((m.question_index(), m.option_cursor), (1, 1));
    let calls = m.key("enter");
    let [
        Call::PermissionRespond {
            updated_input: Some(v),
            ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?}")
    };
    assert_eq!(v["answers"], json!({"Which?": "B", "Where?": "D"}));
}

fn gone(id: &str, outcome: PermissionOutcome) -> Event {
    Event::PermissionResolved {
        request_id: id.into(),
        node_id: None,
        agent_id: None,
        allowed: outcome == PermissionOutcome::Allowed,
        reason: "gone".into(),
        outcome: Some(outcome),
        resolved_at: None,
        message: None,
        tool_use_id: None,
    }
}

/// What the user wrote for a request goes to the box of its chat when nobody takes it any more,
/// and only then.
#[test]
fn words_for_a_request_that_is_gone_go_to_the_chats_box() {
    let input = json!({"questions": [
        {"question": "Which?", "options": [{"label": "A"}]},
        {"question": "And?", "options": [{"label": "B"}]},
    ]});
    let not_found = || Err(rpc(ErrorCode::NotFound));
    let asked = || {
        let mut m = model();
        let ask = permission("q", "AskUserQuestion", input.clone());
        m.apply(Event::ControlRequest(ask));
        m
    };
    let words = |t: &str| vec![(2, crate::chat::queue::Message::from(t))];
    // The first question was answered in words, then the time was up.
    let mut m = asked();
    m.answer_in_words("q", 0, "neither");
    m.apply(gone("q", PermissionOutcome::TimedOut));
    assert_eq!(m.returned, words("neither"));
    // An option is no text.
    let mut m = asked();
    m.key("1");
    m.apply(gone("q", PermissionOutcome::TimedOut));
    assert_eq!(m.returned, []);
    // The answer was on its way, and came too late: whatever is heard first.
    for event_first in [true, false] {
        let mut m = asked();
        m.answer_in_words("q", 0, "neither");
        let calls = m.answer_in_words("q", 1, "both");
        if event_first {
            m.apply(gone("q", PermissionOutcome::TimedOut));
            assert_eq!(m.returned, [], "not known yet");
        }
        m.on_response(&calls[0], not_found());
        m.apply(gone("q", PermissionOutcome::TimedOut));
        let all: Vec<_> = m.returned.iter().map(|r| r.1.text.as_str()).collect();
        let all = all.join("\n\n");
        assert!(all.contains("neither") && all.contains("both"), "{all}");
        assert_eq!(all.matches("neither").count(), 1);
    }
    // It arrived.
    let mut m = asked();
    m.answer_in_words("q", 0, "neither");
    let calls = m.answer_in_words("q", 1, "both");
    m.on_response(&calls[0], Ok(json!({})));
    m.apply(gone("q", PermissionOutcome::Allowed));
    assert_eq!(m.returned, []);
    // The user declined after all.
    let mut m = asked();
    m.answer_in_words("q", 0, "neither");
    let calls = m.key("n");
    m.on_response(&calls[0], Ok(json!({})));
    assert_eq!(m.returned, []);
    // No daemon.
    let mut m = asked();
    m.answer_in_words("q", 0, "neither");
    m.on_disconnected("gone");
    assert_eq!(m.returned, words("neither"));
}

/// The Hub's reason: its request leaves, and so does one whose deny waits for `u`.
#[test]
fn a_reason_typed_in_the_hub_goes_to_the_chats_box_when_its_request_leaves() {
    let ask = |id: &str| Event::ControlRequest(permission(id, "Bash", json!({"command": "ls"})));
    let mut m = model();
    press(&mut m, &["tab"]);
    m.apply(ask("r1"));
    m.apply(ask("r2"));
    m.menu.layer = crate::hub::live::Layer::Waiting;
    // The first key only picks the request that shows.
    assert!(press(&mut m, &["y", "N", "n", "o"]).is_empty());
    m.apply(gone("r1", PermissionOutcome::TimedOut));
    let said = m.menu.toast_text().unwrap().to_string();
    assert!(
        said.starts_with("Timed out, denied") && said.contains("box"),
        "{said}"
    );
    m.take_spill();
    assert_eq!(m.returned, [], "still typed");
    // What is typed on answers no other request.
    assert!(press(&mut m, &["space", "y", "a", "y"]).is_empty());
    assert!(m.menu.toast_text().unwrap().ends_with("no yay"));
    assert!(m.menu.held.is_empty() && m.permissions.len() == 1);
    press(&mut m, &["escape"]);
    m.take_spill();
    assert_eq!(m.returned, [(2, "no yay".into())]);
    assert_eq!(m.menu.layer, crate::hub::live::Layer::Waiting);
    // Denied with a reason, and taken back before it went out.
    m.returned.clear();
    press(&mut m, &["N", "x", "enter"]);
    assert_eq!(m.menu.held.len(), 1, "{:?}", m.menu);
    m.apply(gone("r2", PermissionOutcome::Cancelled));
    assert_eq!(m.returned, [(2, "x".into())]);
    assert!(m.menu.held.is_empty());
}

/// A reason half typed in the Hub when the Hub goes, or when a canvas that was added comes: it is in
/// the text box of the chat that asked.
#[test]
fn a_reason_half_typed_in_the_hub_outlives_its_box() {
    let ask = Event::ControlRequest(permission("r1", "Bash", json!({"command": "ls"})));
    let typing = || {
        let mut m = model();
        press(&mut m, &["tab"]);
        m.apply(ask.clone());
        let add = m.add_folder("/home/me/x".into()).remove(0);
        m.menu.layer = crate::hub::live::Layer::Waiting;
        press(&mut m, &["y", "N", "n", "o"]);
        assert_eq!(m.menu.text, "no");
        (m, add)
    };
    let left = |m: &mut Model, _: &Call| m.leave_menu(View::Canvas);
    let added = |m: &mut Model, add: &Call| {
        m.on_response(add, Ok(json!(project(7, "x"))));
    };
    for goes in [&left as &dyn Fn(&mut Model, &Call), &added] {
        let (mut m, add) = typing();
        goes(&mut m, &add);
        m.take_spill();
        assert_eq!(m.returned, [(2, "no".into())]);
        assert!(m.menu.text.is_empty() && m.permissions.len() == 1);
    }
}

/// The same for a card that waits behind another one, half answered in words.
#[test]
fn words_on_a_card_behind_another_one_go_to_the_box_too() {
    let two = json!({"questions": [
        {"question": "Which?", "options": [{"label": "A"}]},
        {"question": "And?", "options": [{"label": "B"}]},
    ]});
    let mut m = model();
    let mut away = permission("x", "AskUserQuestion", two.clone());
    away.node_id = 9;
    m.apply(Event::ControlRequest(away));
    let y = permission("y", "AskUserQuestion", two);
    m.apply(Event::ControlRequest(y));
    m.answer_in_words("y", 0, "neither");
    m.apply(Event::NodeCreated {
        node: node(9, None, Role::User),
    });
    m.select(Some(9));
    m.apply(gone("y", PermissionOutcome::TimedOut));
    assert_eq!(m.returned, [(2, "neither".into())]);
    assert_eq!(m.front_request(), Some("x"));
}

/// What is ticked waits with its card too, and an answer that did not arrive while another card is
/// in front is ticked again on its own.
#[test]
fn ticks_stay_with_their_card() {
    let one = json!({"questions": [{"question": "Which?", "multiSelect": true,
        "options": [{"label": "A"}, {"label": "B"}]}]});
    let ask = |id: &str, node_id| {
        let mut r = permission(id, "AskUserQuestion", one.clone());
        r.node_id = node_id;
        Event::ControlRequest(r)
    };
    let come = |m: &mut Model| {
        m.apply(Event::NodeCreated {
            node: node(9, None, Role::User),
        });
        m.select(Some(9));
        assert_eq!(m.front_request(), Some("x"));
    };
    let mut m = model();
    m.apply(ask("x", 9));
    m.apply(ask("y", permission("y", "Bash", json!({})).node_id));
    m.key("2");
    m.answer_in_words("y", 0, "mine");
    come(&mut m);
    assert_eq!(m.ticked, Ticks::default());
    m.key("1");
    m.drop_permission("x");
    m.show_front();
    assert_eq!(m.ticked.options, [1].into());
    assert_eq!(m.ticked.words.as_deref(), Some("mine"));

    // Its card goes away behind the other one: the words are not lost.
    let mut m = model();
    m.apply(ask("x", 9));
    m.apply(ask("y", permission("y", "Bash", json!({})).node_id));
    m.answer_in_words("y", 0, "mine");
    come(&mut m);
    m.drop_permission("y");
    assert_eq!(m.returned.len(), 1);
    assert_eq!(m.returned[0].1.text, "mine");

    // Sent, not arrived, and not in front any more.
    let mut m = model();
    m.apply(ask("x", 9));
    m.apply(ask("y", permission("y", "Bash", json!({})).node_id));
    assert_eq!(press(&mut m, &["2", "enter"]).len(), 1);
    come(&mut m);
    m.not_answered("y", None);
    m.drop_permission("x");
    m.show_front();
    assert_eq!(
        (m.question_index(), m.ticked.options.clone()),
        (0, [1].into())
    );
}

/// Own words stand in quotes among the answers: a comma in them does not begin another one.
#[test]
fn own_words_are_quoted_in_what_was_chosen() {
    let ask = json!({"questions": [{"question": "Which?", "multiSelect": true,
        "options": [{"label": "Capers"}]}]});
    let mut m = model();
    let mut ask = permission("q", "AskUserQuestion", ask);
    ask.tool_use_id = Some("t".into());
    m.apply(Event::ControlRequest(ask));
    m.key("1");
    m.answer_in_words("q", 0, "tofu, a little");
    m.key("enter");
    let said: Vec<_> = m.question_answers.values().collect();
    assert_eq!(said, ["Capers, \u{201c}tofu, a little\u{201d}"]);
}

/// What can happen while cards wait in three windows: chat 1 (messages 1, 2), its branch (5, 6) and
/// another chat (7, 8).
#[derive(Debug, Clone)]
enum Step {
    /// A request comes at message `.0`, a question if `.1`.
    Comes(NodeId, bool),
    /// The `n`th that waits is taken back.
    Goes(usize),
    Select(NodeId),
    Key(&'static str),
    /// A click on the `n`th card.
    Click(usize, &'static str),
}

fn step() -> impl proptest::strategy::Strategy<Value = Step> {
    use proptest::prelude::*;
    let at = || prop::sample::select(vec![2, 6, 8]);
    let keys = [
        "y", "a", "n", "d", "1", "2", "enter", " ", "j", "k", "escape",
    ];
    let key = prop::sample::select(keys.to_vec());
    prop_oneof![
        2 => (at(), any::<bool>()).prop_map(|(n, q)| Step::Comes(n, q)),
        1 => (0..4usize).prop_map(Step::Goes),
        2 => prop::sample::select(vec![1, 2, 5, 6, 7, 8]).prop_map(Step::Select),
        6 => key.clone().prop_map(Step::Key),
        3 => (0..4usize, key).prop_map(|(i, k)| Step::Click(i, k)),
    ]
}

proptest::proptest! {
    /// A key answers only the request that had the keys before it was pressed, in the selected window,
    /// and a click only the card it is on; what is half given to one never goes out with another.
    #[test]
    fn no_answer_reaches_another_request(
        steps in proptest::collection::vec(step(), 1..60)
    ) {
        let mut m = Model::new("/w");
        m.project = Some(1);
        m.nodes_of = Some(1);
        for n in [
            node(1, None, Role::User),
            node(2, Some(1), Role::Assistant),
            heads_branch(node(5, Some(2), Role::User)),
            node(6, Some(5), Role::Assistant),
            node(7, None, Role::User),
            node(8, Some(7), Role::Assistant),
        ] {
            m.apply(Event::NodeCreated { node: n });
        }
        m.view = View::Canvas;
        m.select(Some(2));
        let mut made = 0;
        for s in steps {
            let (allowed, calls) = match s {
                Step::Comes(at, question) => {
                    made += 1;
                    let id = format!("r{made}");
                    let q = |n: u32| json!({"question": format!("{id} {n}?"), "multiSelect": n == 1,
                        "options": [{"label": "A"}, {"label": "B"}]});
                    let mut r = match question {
                        true => {
                            let input = json!({"questions": [q(0), q(1)]});
                            permission(&id, "AskUserQuestion", input)
                        }
                        false => permission(&id, "Bash", json!({"command": "ls"})),
                    };
                    r.node_id = at;
                    let had = m.front_request().map(str::to_string);
                    m.apply(Event::ControlRequest(r));
                    if had.is_some() {
                        proptest::prop_assert_eq!(m.front_request(), had.as_deref());
                    }
                    (None, vec![])
                }
                Step::Goes(i) => {
                    let id = m.permissions.get(i).map(|p| p.request_id.clone());
                    if let Some(id) = id {
                        m.apply(gone(&id, PermissionOutcome::TimedOut));
                    }
                    (None, vec![])
                }
                Step::Select(n) => {
                    m.select(Some(n));
                    (None, vec![])
                }
                Step::Key(k) => {
                    let had = m.front().map(|r| (r.request_id.clone(), r.node_id));
                    if let Some((_, at)) = &had {
                        let window = |n: NodeId| m.own_line(n).map(|l| l.head);
                        proptest::prop_assert_eq!(window(*at), window(m.selected.unwrap()));
                    }
                    let calls = m.key(k);
                    proptest::prop_assert!(k != "escape" || calls.is_empty());
                    (had.map(|h| h.0), calls)
                }
                Step::Click(i, k) => match m.permissions.get(i).map(|p| p.request_id.clone()) {
                    Some(id) => {
                        let calls = m.click_card(&id, k);
                        (Some(id), calls)
                    }
                    None => (None, vec![]),
                },
            };
            m.own_words = false;
            for c in calls {
                let Call::PermissionRespond { request_id, updated_input, .. } = c else {
                    continue;
                };
                proptest::prop_assert_eq!(Some(&request_id), allowed.as_ref());
                if let Some(input) = updated_input {
                    let answers = input["answers"].as_object().unwrap();
                    let own = format!("{request_id} ");
                    proptest::prop_assert_eq!(answers.len(), 2);
                    proptest::prop_assert!(answers.keys().all(|q| q.starts_with(&own)));
                }
                // The daemon says that it has it.
                m.apply(gone(&request_id, PermissionOutcome::Allowed));
            }
            if m.permissions.is_empty() {
                proptest::prop_assert_ne!(m.mode, Mode::Modal);
            }
        }
    }
}
