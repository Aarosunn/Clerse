//! How a turn runs and ends: tab status, times, the model, the context meter, the text itself.

use super::*;

fn failed(why: &str, more: Option<&str>) -> Item {
    Item::Failed {
        why: why.into(),
        more: more.map(Into::into),
    }
}

#[test]
fn streaming_marks_the_last_reply_and_writes_writing() {
    let mut m = model(chain());
    m.apply(Event::AssistantDelta {
        node_id: 4,
        text: " more".into(),
        offset: None,
    });
    let d = run(&m, &UiState::default());
    assert!(matches!(
        items(&d, 1)[3],
        Item::Assistant {
            streaming: true,
            ..
        }
    ));
    assert!(matches!(
        items(&d, 1)[1],
        Item::Assistant {
            streaming: false,
            ..
        }
    ));
    assert_eq!(win(&d, 1).status, TabStatus::Writing);
}

/// The tab status of `chain()` with its last reply (node 4) streaming `text` and `tools`.
fn live_status(text: &str, tools: Vec<ToolCall>) -> TabStatus {
    let mut nodes = chain();
    nodes[3].status = NodeStatus::Streaming;
    nodes[3].content.text = text.into();
    nodes[3].content.tools = tools;
    win(&run(&model(nodes), &UiState::default()), 1)
        .status
        .clone()
}

#[test]
fn a_live_tab_says_what_the_turn_is_doing() {
    let out = |name: &str| tool(name, json!({}), None, false);
    let done = |name: &str| tool(name, json!({}), Some("ok"), false);
    assert_eq!(live_status("", vec![]), TabStatus::Thinking);
    assert_eq!(live_status("Let me look.", vec![]), TabStatus::Writing);
    for name in ["Read", "Grep", "Glob"] {
        assert_eq!(live_status("", vec![out(name)]), TabStatus::Reading);
    }
    for name in ["Edit", "Write", "MultiEdit", "NotebookEdit"] {
        assert_eq!(live_status("", vec![out(name)]), TabStatus::Editing);
        assert_eq!(TabStatus::Editing.word(), "editing");
    }
    assert_eq!(live_status("", vec![out("Bash")]), TabStatus::Running);
    assert_eq!(live_status("", vec![out("WebFetch")]), TabStatus::Running);
    // Only the last tool counts, and only while its result is out.
    assert_eq!(
        live_status("", vec![out("Read"), done("Bash")]),
        TabStatus::Writing
    );
    assert_eq!(
        live_status("text", vec![done("Bash"), out("Read")]),
        TabStatus::Reading
    );
}

#[test]
fn durations_read_like_a_shell_timer() {
    assert_eq!(format_duration(0), "0s");
    assert_eq!(format_duration(4_999), "4s");
    assert_eq!(format_duration(59_999), "59s");
    assert_eq!(format_duration(60_000), "1m 0s");
    assert_eq!(format_duration(72_300), "1m 12s");
    assert_eq!(format_duration(3_725_000), "62m 5s");
    assert_eq!(format_duration(-5), "0s", "a clock that ran backwards");
}

#[test]
fn a_running_turn_shows_its_time_so_far_and_a_finished_one_does_not() {
    let mut nodes = chain();
    assert_eq!(
        win(&run(&model(nodes.clone()), &UiState::default()), 1).turn_time,
        None
    );
    // The reply node was created 72 s ago and still streams.
    nodes[3].status = NodeStatus::Streaming;
    nodes[3].created_at = NOW - 72_300;
    let d = run(&model(nodes), &UiState::default());
    assert_eq!(win(&d, 1).turn_time.as_deref(), Some("1m 12s"));
}

#[test]
fn a_finished_tab_says_how_the_turn_ended() {
    let ended = |error: &str, reason| {
        let mut m = model(chain());
        m.apply(Event::Error {
            node_id: Some(4),
            message: error.into(),
            reason,
        });
        win(&run(&m, &UiState::default()), 1).status.clone()
    };
    // `turn.cancel` ends the turn as an error with the typed reason, whatever the text says.
    assert_eq!(
        ended("whatever", Some(clerse_protocol::EndReason::Cancelled)),
        TabStatus::Stopped
    );
    assert_eq!(ended("cancelled", None), TabStatus::Failed);
    assert_eq!(
        ended("claude exited 1", Some(clerse_protocol::EndReason::Crashed)),
        TabStatus::Failed
    );
}

#[test]
fn a_pending_request_outranks_a_live_turn_and_only_chats_have_a_status() {
    let mut nodes = chain();
    nodes[3].status = NodeStatus::Streaming;
    nodes[3].content.tools = vec![tool("Bash", json!({"command": "ls"}), None, false)];
    let mut m = model(nodes);
    with_view(&mut m, &[(4, 0)]);
    let ui = UiState::default();
    assert_eq!(win(&run(&m, &ui), 1).status, TabStatus::Running);
    m.apply(Event::ControlRequest(request(
        "r1",
        1,
        4,
        "Bash",
        json!({"command": "ls"}),
    )));
    let d = run(&m, &ui);
    assert_eq!(win(&d, 1).status, TabStatus::Waiting);
    assert_eq!(win(&d, view1()).status, TabStatus::None);
    // Answered: back to what the turn is doing.
    m.apply(Event::PermissionResolved {
        request_id: "r1".into(),
        allowed: true,
        reason: String::new(),
        outcome: None,
        resolved_at: None,
        message: None,
        tool_use_id: None,
    });
    assert_eq!(win(&run(&m, &ui), 1).status, TabStatus::Running);
}

/// The model button names the model in use as the page does, never "default": the setting, else the
/// thread's newest reply, else the newest reply anywhere; "Model" while none is known.
#[test]
fn the_model_button_names_the_model_in_use() {
    let label = |m: &Model| {
        let d = run(m, &UiState::default());
        let Body::Thread {
            composer: Composer::Full { model, .. },
            ..
        } = &win(&d, 5).body
        else {
            panic!("window 5 has the full composer")
        };
        model.clone()
    };
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let mut m = model(nodes.clone());
    m.selected = Some(5);
    assert_eq!(label(&m), "Model", "nothing says which model runs yet");
    // This thread's newest reply names it (ids and dates are shown the page's way).
    nodes[1].content.model = Some("claude-opus-4-1-20250805".into());
    nodes[5].content.model = Some("claude-sonnet-5-5".into());
    let mut m = model(nodes.clone());
    m.selected = Some(5);
    assert_eq!(label(&m), "Sonnet 5.5");
    // A reply of another thread names it while this one has none.
    nodes[5].content.model = None;
    let mut m = model(nodes);
    m.selected = Some(5);
    assert_eq!(label(&m), "Opus 4.1");
    // What the next turn is sent with beats any reply.
    m.model_name = Some("haiku".into());
    m.accounts = clerse_ui::fixtures::accounts();
    assert_eq!(label(&m), "Haiku 5.5");
    // The setting is Claude's: on the second Claude account it counts too, and the account is named.
    let on = |m: &mut Model, account| {
        let of_thread = m.nodes.iter_mut().filter(|n| n.id >= 5);
        of_thread.for_each(|n| n.account_id = account);
    };
    on(&mut m, 2);
    assert_eq!(label(&m), "Haiku 5.5 \u{b7} Claude 2");
    // A Codex chat takes neither it nor another account's replies.
    on(&mut m, 4);
    assert_eq!(label(&m), "Codex");
    m.nodes.last_mut().unwrap().content.model = Some("gpt-5.6-sol".into());
    assert_eq!(label(&m), "GPT-5.6 Sol");
}

#[test]
fn error_node_shows_a_stopped_tag_or_a_failed_row_not_a_bubble() {
    let mut nodes = chain();
    nodes[3].status = NodeStatus::Error;
    nodes[3].content.error = Some("cancelled".into());
    nodes[3].content.end = Some(clerse_protocol::EndReason::Cancelled);
    let d = run(&model(nodes.clone()), &UiState::default());
    assert_eq!(items(&d, 1).last(), Some(&Item::Stopped(None)));
    nodes[3].content.error = Some("boom".into());
    nodes[3].content.end = None;
    let d = run(&model(nodes.clone()), &UiState::default());
    assert_eq!(items(&d, 1).last(), Some(&failed("boom", None)));
    // The typed reason picks the wording; the CLI's text is the detail.
    nodes[3].content.end = Some(clerse_protocol::EndReason::Overloaded);
    nodes[3].content.error = Some("API Error: 529\nmore".into());
    let d = run(&model(nodes), &UiState::default());
    assert_eq!(
        items(&d, 1).last(),
        Some(&failed(
            "Overloaded \u{b7} API Error: 529",
            Some("API Error: 529\nmore")
        ))
    );
}

#[test]
fn relative_time_words() {
    let t = |ago_ms: i64| relative_time(NOW - ago_ms, NOW);
    assert_eq!(t(10_000), "just now");
    assert_eq!(t(4 * 60_000), "4 min ago");
    assert_eq!(t(65 * 60_000), "1 h ago");
    assert_eq!(t(30 * 3_600_000), "yesterday");
    assert_eq!(t(3 * 86_400_000), "Nov 23");
    assert_eq!(relative_time(0, NOW), "Jan 1");
}

#[test]
fn messages_are_parsed_as_markdown() {
    let mut nodes = chain();
    nodes[0].content.text = "Do **this** with `x`".into();
    nodes[1].content.text = "Plan:\n\n- one\n- **two**\n\n```rust\nfn a() {}\n```".into();
    // The last reply is still arriving: its open `**` is closed, no raw marker is left.
    nodes[3].content.text = "so far **bol".into();
    nodes[3].status = NodeStatus::Streaming;
    let d = run(&model(nodes), &UiState::default());
    let its = items(&d, 1);
    let Item::User { blocks: u, .. } = &its[0] else {
        panic!()
    };
    assert_eq!(
        u,
        &[Block::Paragraph(vec![
            Span::plain("Do "),
            Span::plain("this").bold(),
            Span::plain(" with "),
            Span::plain("x").code(),
        ])]
    );
    let Item::Assistant {
        blocks, streaming, ..
    } = &its[1]
    else {
        panic!()
    };
    assert!(!streaming);
    assert!(matches!(&blocks[0], Block::Paragraph(_)));
    let Block::List { items, .. } = &blocks[1] else {
        panic!("{blocks:?}")
    };
    assert_eq!(items.len(), 2);
    assert_eq!(
        items[1].blocks,
        [Block::Paragraph(vec![Span::plain("two").bold()])]
    );
    assert_eq!(
        blocks[2],
        Block::CodeBlock {
            lang: Some("rust".into()),
            text: "fn a() {}\n".into()
        }
    );
    let Item::Assistant {
        blocks, streaming, ..
    } = &its[3]
    else {
        panic!()
    };
    assert!(streaming);
    assert_eq!(
        blocks,
        &[Block::Paragraph(vec![
            Span::plain("so far "),
            Span::plain("bol").bold()
        ])]
    );
}

#[test]
fn a_stopped_turn_keeps_its_reply_and_a_failed_one_is_a_quiet_row() {
    let end = |id, parent, why: &str| {
        let mut n = a(id, parent);
        n.status = NodeStatus::Error;
        n.content.error = Some(why.into());
        n
    };
    let m = model(vec![
        u(1, None),
        end(2, 1, "cancelled"),
        u(3, Some(2)),
        end(4, 3, "boom"),
    ]);
    let mut m = m;
    m.nodes[1].content.end = Some(clerse_protocol::EndReason::Cancelled);
    m.nodes[1].content.finished_at = Some(m.nodes[1].created_at + 12_000);
    let ui = UiState::default();
    let d = run(&m, &ui);
    let it = items(&d, 1);
    assert!(
        matches!(&it[1], Item::Assistant { .. }),
        "partial reply stays"
    );
    assert_eq!(it[2], Item::Stopped(Some("12s".into())));
    assert_eq!(it[5], failed("boom", None));
    assert_eq!(it.len(), 6, "no \"failed: cancelled\" bubble");
}

#[test]
fn a_message_carries_what_was_attached_apart_from_its_text() {
    let mut nodes = chain();
    nodes[0].content.attachments = vec![clerse_protocol::AttachmentRef {
        id: 1,
        kind: clerse_protocol::AttachmentKind::Image,
        name: "shot.png".into(),
        media_type: Some("image/png".into()),
        size: 8,
        view_id: None,
    }];
    let sent = nodes[0].content.attachments.clone();
    // A card linked to the chat went along too: the card shows that, not the message.
    nodes[0]
        .content
        .attachments
        .push(clerse_protocol::AttachmentRef {
            id: 2,
            kind: clerse_protocol::AttachmentKind::Note,
            name: "idea".into(),
            media_type: None,
            size: 5,
            view_id: Some(9),
        });
    let bare = run(&model(chain()), &UiState::default());
    let Item::User { blocks: text, .. } = &items(&bare, 1)[0] else {
        panic!()
    };
    let d = run(&model(nodes), &UiState::default());
    let Item::User { blocks, files, .. } = &items(&d, 1)[0] else {
        panic!()
    };
    assert_eq!((files, blocks), (&sent, text));
}

#[test]
fn the_context_meter_and_panel_follow_the_daemons_snapshot() {
    use clerse_protocol::{ContextCategory, ContextKind, ContextUsage};
    let cat = |name: &str, tokens, kind| ContextCategory {
        id: None,
        name: name.into(),
        tokens,
        kind,
        items: vec![],
    };
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let mut m = model(nodes);
    m.selected = Some(5);
    // Header-only first: the old meter from the last `result`, and a line saying so.
    let ui = UiState {
        context_tokens: [(5, 11_800)].into(),
        ..Default::default()
    };
    let ctx = |d: &clerse_ui::derive::Derived| match &win(d, 5).body {
        Body::Thread {
            composer: Composer::Full { context, .. },
            ..
        } => context.clone(),
        other => panic!("{other:?}"),
    };
    let d = run(&m, &ui);
    let c = ctx(&d);
    assert_eq!(c.used, "11.8k");
    assert!(c.rows.is_empty());
    assert_eq!(c.note.as_deref(), Some("The breakdown is not available."));
    // With the daemon's snapshot of reply 6: exact total over the model's own window.
    m.context.insert(
        6,
        ContextUsage {
            node_id: 6,
            captured_at: 0,
            model: "m".into(),
            total_tokens: 42_263,
            max_tokens: 1_000_000,
            auto_compact_threshold: None,
            categories: Some(vec![
                cat("Free space", 900_000, ContextKind::Free),
                cat("Skills", 4_100, ContextKind::Used),
                cat("Messages", 21_363, ContextKind::Used),
                cat("Reserved", 50_000, ContextKind::Buffer),
            ]),
        },
    );
    let d = run(&m, &ui);
    let Body::Thread {
        composer:
            Composer::Full {
                context_tokens,
                context_fill,
                ..
            },
        ..
    } = &win(&d, 5).body
    else {
        panic!()
    };
    assert_eq!(context_tokens, "42.3k");
    assert!((context_fill - 0.042).abs() < 1e-3, "{context_fill}");
    let c = ctx(&d);
    let names: Vec<_> = c.rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Messages", "Skills"]);
    let dim: Vec<_> = c.dim.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(dim, ["Free", "Reserved for auto-compact"]);
    assert_eq!((c.used.as_str(), c.window.as_str()), ("42.3k", "1M"));
    assert_eq!(c.verdict, "4% used");
}
