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
    m.apply(Event::PermissionResolved {
        request_id: "r1".into(),
        node_id: None,
        agent_id: None,
        allowed: true,
        reason: String::new(),
        outcome: None,
        resolved_at: None,
        message: None,
        tool_use_id: None,
    });
    assert_eq!(win(&run(&m, &ui), 1).status, TabStatus::Running);
}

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
    nodes[1].content.model = Some("claude-opus-4-1-20250805".into());
    nodes[5].content.model = Some("claude-sonnet-5-5".into());
    let mut m = model(nodes.clone());
    m.selected = Some(5);
    assert_eq!(label(&m), "Sonnet 5.5");
    nodes[5].content.model = None;
    let mut m = model(nodes);
    m.selected = Some(5);
    assert_eq!(label(&m), "Opus 4.1");
    m.model_name = Some("haiku".into());
    m.accounts = clerse_ui::fixtures::accounts();
    assert_eq!(label(&m), "Haiku 5.5");
    let on = |m: &mut Model, account| {
        let of_thread = m.nodes.iter_mut().filter(|n| n.id >= 5);
        of_thread.for_each(|n| n.account_id = account);
    };
    on(&mut m, 2);
    assert_eq!(label(&m), "Haiku 5.5 \u{b7} Claude 2");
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
fn replies_are_parsed_as_markdown_and_your_messages_stand_as_written() {
    let mut nodes = chain();
    nodes[0].content.text = "Do **this**:\n- with `x`".into();
    nodes[1].content.text = "Plan:\n\n- one\n- **two**\n\n```rust\nfn a() {}\n```".into();
    nodes[3].content.text = "so far **bol".into();
    nodes[3].status = NodeStatus::Streaming;
    let d = run(&model(nodes), &UiState::default());
    let its = items(&d, 1);
    let Item::User { blocks: u, .. } = &its[0] else {
        panic!()
    };
    assert_eq!(
        u,
        &[Block::Paragraph(vec![Span::plain(
            "Do **this**:\n- with `x`"
        )])]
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
fn a_note_of_clerse_is_no_file_of_the_message() {
    use clerse_protocol::{AttachmentKind, AttachmentRef};
    let attached = |id, kind, name: &str| AttachmentRef {
        id,
        kind,
        name: name.into(),
        media_type: None,
        size: 5,
        view_id: None,
    };
    let of_clerse = attached(5, AttachmentKind::Note, "A note from Clerse");
    let others = vec![
        attached(1, AttachmentKind::Image, "shot.png"),
        attached(2, AttachmentKind::Note, "Sales by month"),
        attached(3, AttachmentKind::File, "A note from Clerse"),
        attached(4, AttachmentKind::Note, "Who wrote this message"),
    ];
    let mut nodes = chain();
    nodes[0].content.attachments = others.clone();
    nodes[0].content.attachments.push(of_clerse.clone());
    nodes[2].content.attachments = vec![AttachmentRef { id: 6, ..of_clerse }];
    let d = run(&model(nodes), &UiState::default());
    let files: Vec<_> = (items(&d, 1).iter())
        .filter_map(|it| match it {
            Item::User { files, .. } => Some(files.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(files, [others, vec![]]);
}

#[test]
fn a_message_of_another_chat_has_its_name_and_no_chip_that_says_it_again() {
    use clerse_protocol::{AttachmentKind, AttachmentRef, Writer, WrittenBy};
    let attached = |id, kind, name: &str| AttachmentRef {
        id,
        kind,
        name: name.into(),
        media_type: None,
        size: 5,
        view_id: None,
    };
    let file = attached(1, AttachmentKind::File, "notes.md");
    let who = attached(2, AttachmentKind::Note, "Who wrote this message");
    let mut nodes = chain();
    nodes[0].content.attachments = vec![who, file.clone()];
    nodes[0].content.written_by = Some(WrittenBy {
        writer: Writer::Chat,
        chat: Some(70),
        reply: None,
    });
    let d = run(&model(nodes), &UiState::default());
    let Item::User { files, from, .. } = &items(&d, 1)[0] else {
        panic!()
    };
    assert_eq!(from.map(|by| by.chat), Some(Some(70)));
    assert_eq!(files, &[file]);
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

fn limit_after(turn_2: impl Fn(&mut Node)) -> (Option<f32>, bool) {
    limit_from(Some("opus"), turn_2)
}

fn limit_from(asked: Option<&str>, turn_2: impl Fn(&mut Node)) -> (Option<f32>, bool) {
    let ran = "claude-opus-5-5";
    limit_told(ran, [asked, Some(ran)], turn_2)
}

fn says(asked: Option<&str>, answers: Option<&str>) -> impl Fn(&mut Node) {
    let [asked, answers] = [asked, answers].map(|m| m.map(String::from));
    move |n| {
        let is = if n.role == Role::User {
            &asked
        } else {
            &answers
        };
        n.content.model.clone_from(is);
    }
}

fn limit_told(
    report: &str,
    [asked, answered]: [Option<&str>; 2],
    turn_2: impl Fn(&mut Node),
) -> (Option<f32>, bool) {
    let mut m = codex_model(chain());
    for n in &mut m.nodes {
        n.account_id = 1;
        says(asked, answered)(n);
    }
    m.nodes[2..].iter_mut().for_each(turn_2);
    told(m, report, 1).limit
}

struct Told {
    heading: String,
    button: String,
    limit: (Option<f32>, bool),
}

fn shown(m: &Model, id: WinId) -> Told {
    match &win(&run(m, &UiState::default()), id).body {
        Body::Thread {
            composer: Composer::Full { context, model, .. },
            ..
        } => Told {
            heading: context.model.clone(),
            button: model.clone(),
            limit: (context.limit, context.warn),
        },
        other => panic!("{other:?}"),
    }
}

fn told(m: Model, report: &str, id: WinId) -> Told {
    told_on(2, m, report, id)
}

fn told_on(node_id: NodeId, mut m: Model, report: &str, id: WinId) -> Told {
    let usage = clerse_protocol::ContextUsage {
        node_id,
        captured_at: 0,
        model: report.into(),
        total_tokens: 300_000,
        max_tokens: 1_000_000,
        auto_compact_threshold: Some(367_000),
        categories: None,
    };
    m.context.insert(node_id, usage);
    shown(&m, id)
}

fn chat_of(answered: &str, then: Vec<Node>, default: Option<&str>) -> Model {
    let mut nodes = vec![u(1, None), a(2, 1)];
    nodes[1].content.model = Some(answered.into());
    nodes.extend(then);
    let mut m = model(nodes);
    let accounts = clerse_ui::fixtures::accounts();
    m.on_response(&Call::AccountList {}, Ok(json!(accounts)));
    m.model_name = default.map(Into::into);
    m
}

#[test]
fn the_limit_of_one_account_is_not_shown_for_the_next() {
    assert_eq!(limit_after(|_| ()), (Some(0.367), true), "all by Claude");
    let on_codex = limit_after(|n| n.account_id = 2);
    assert_eq!(on_codex, (None, false), "Codex has not told yet");
}

#[test]
fn the_limit_of_one_model_is_not_shown_for_the_next() {
    let asked = limit_after(|n| {
        n.content.model = (n.role == Role::User).then(|| "haiku".into());
    });
    assert_eq!(asked, (None, false), "another model was asked");
    let answers = limit_after(|n| {
        n.content.model = (n.role != Role::User).then(|| "claude-haiku-5-5".into());
    });
    assert_eq!(answers, (None, false), "another model answers");
    let not_yet = limit_after(|n| n.content.model = None);
    assert_eq!(not_yet, (Some(0.367), true), "nothing says it changed");
}

const KEPT: (Option<f32>, bool) = (Some(0.367), true);
const GONE: (Option<f32>, bool) = (None, false);

#[test]
fn picking_the_model_that_already_runs_keeps_its_limit() {
    let ran = Some("claude-opus-5-5");
    for id in ["opus", "claude-opus-5-5"] {
        let not_yet = limit_from(None, says(Some(id), None));
        assert_eq!(not_yet, KEPT, "{id}: the reply has not said its model");
        assert_eq!(limit_from(None, says(Some(id), ran)), KEPT, "{id}: it has");
    }
    let other = limit_from(None, says(Some("haiku"), None));
    assert_eq!(other, GONE, "another model was picked");
}

#[test]
fn a_model_with_another_size_does_not_keep_the_limit() {
    let [plain, sized] = ["claude-opus-5-5", "claude-opus-5-5[1m]"];
    for (report, asked, pick, is) in [
        (plain, None, sized, GONE),
        (plain, None, "opus[1m]", GONE),
        (sized, Some("opus[1m]"), "opus", GONE),
        (plain, Some("opus[1m]"), "opus", GONE),
        (sized, None, "opus", GONE),
        (sized, None, "opus[1m]", KEPT),
        (plain, Some("opus[1m]"), "opus[1m]", KEPT),
    ] {
        for answers in [None, Some(plain)] {
            let limit = limit_told(report, [asked, Some(plain)], says(Some(pick), answers));
            assert_eq!(limit, is, "{report}, {asked:?} to {pick}: {answers:?}");
        }
    }
}

#[test]
fn a_limit_is_of_the_model_its_report_names() {
    let [opus, haiku] = ["claude-opus-5-5", "claude-haiku-5-5"];
    let next = |asked, answers| limit_told(opus, [None, Some(haiku)], says(asked, answers));
    assert_eq!(next(None, None), KEPT, "nothing came after the report");
    assert_eq!(next(Some("haiku"), None), GONE, "haiku was picked");
    assert_eq!(next(Some("haiku"), Some(haiku)), GONE, "and answers");
    assert_eq!(next(None, Some(haiku)), GONE, "haiku answers");
    let dated = Some("claude-opus-5-5-20261101");
    assert_eq!(next(None, dated), KEPT, "another id of the same model");
}

#[test]
fn the_context_window_is_headed_by_the_model_that_told_its_numbers() {
    let haiku = "claude-haiku-5-5";
    let new_default = told(chat_of(haiku, vec![], Some("opus")), haiku, 1);
    assert_eq!(new_default.heading, "Haiku 5.5", "its report");
    assert_eq!(new_default.button, "Opus 5.5");
    assert_eq!(new_default.limit, KEPT);
    let mut no_report = chat_of(haiku, vec![], Some("opus"));
    no_report.nodes[1].content.context_tokens = Some(42_000);
    assert_eq!(shown(&no_report, 1).heading, "Haiku 5.5", "its reply");
    let nothing = shown(&chat_of(haiku, vec![], Some("opus")), 1);
    assert_eq!(nothing.heading, "Opus 5.5", "no numbers yet");
}

#[test]
fn a_turn_without_a_pick_runs_on_the_default_model() {
    let opus = "claude-opus-5-5";
    let limit = |default, then| told(chat_of(opus, then, default), opus, 1).limit;
    for (default, is) in [
        (Some("opus[1m]"), GONE),
        (Some("haiku"), GONE),
        (Some("opus"), KEPT),
        (None, KEPT),
    ] {
        assert_eq!(limit(default, vec![]), KEPT, "{default:?}: nothing sent");
        let mut turn = vec![u(3, Some(2)), a(4, 3)];
        assert_eq!(limit(default, turn.clone()), is, "{default:?}: sent");
        turn[1].content.model = Some(opus.into());
        assert_eq!(limit(default, turn), is, "{default:?}: it answers");
    }
}

#[test]
fn what_is_picked_on_a_draft_is_not_sent_yet() {
    let [haiku, sonnet] = ["claude-haiku-5-5", "claude-sonnet-5-5"];
    let mut draft = b(5, Some(2));
    draft.status = NodeStatus::Draft;
    draft.content.model = Some("sonnet".into());
    let branch = |node: &Node| told(chat_of(haiku, vec![node.clone()], None), haiku, 5);
    let picked = branch(&draft);
    assert_eq!((picked.heading.as_str(), picked.limit), ("Haiku 5.5", KEPT));
    assert_eq!(picked.button, "Sonnet 5.5");
    let mut on_codex = draft.clone();
    on_codex.account_id = 2;
    assert_eq!(branch(&on_codex).limit, KEPT, "another account");
    draft.status = NodeStatus::Done;
    assert_eq!(branch(&draft).limit, GONE, "it is sent");

    let mut turn = vec![u(3, Some(2)), a(4, 3), b(5, Some(4))];
    turn[0].content.model = Some("sonnet".into());
    turn[1].content.model = Some(sonnet.into());
    turn[2].content.model = Some("haiku".into());
    turn[2].status = NodeStatus::Draft;
    let later = told(chat_of(haiku, turn, None), haiku, 5);
    assert_eq!(later.limit, GONE, "Sonnet ran before the branch");
}

#[test]
fn a_shell_report_is_a_turn_on_the_default_model() {
    let opus = "claude-opus-5-5";
    let limit = |default, change: fn(&mut Node), answers: Option<&str>| {
        let mut turn = vec![u(3, Some(2)), a(4, 3)];
        change(&mut turn[0]);
        turn[1].content.model = answers.map(Into::into);
        told(chat_of(opus, turn, Some(default)), opus, 1).limit
    };
    for answers in [None, Some(opus)] {
        for default in ["opus[1m]", "haiku"] {
            let shell = limit(default, |n| n.content.shell_id = Some(1), answers);
            assert_eq!(shell, GONE, "{default}, {answers:?}: a new turn");
            let woken = limit(default, |n| n.content.woken = true, answers);
            assert_eq!(woken, KEPT, "{default}, {answers:?}: the same process");
        }
        let shell = limit("opus", |n| n.content.shell_id = Some(1), answers);
        assert_eq!(shell, KEPT, "the default is what ran");
    }
}

#[test]
fn a_turn_without_a_pick_does_not_run_on_an_earlier_pick() {
    let opus = "claude-opus-5-5";
    for (default, is) in [("opus[1m]", GONE), ("haiku", GONE), ("opus", KEPT)] {
        let mut m = chat_of(opus, vec![u(3, Some(2)), a(4, 3)], Some(default));
        m.nodes[0].content.model = Some("opus".into());
        assert_eq!(told(m, opus, 1).limit, is, "opus was asked, then {default}");
    }
    let turns = vec![u(3, Some(2)), a(4, 3), u(5, Some(4)), a(6, 5)];
    let mut m = chat_of(opus, turns, Some("opus"));
    m.nodes[0].content.model = Some("opus[1m]".into());
    m.nodes[3].content.model = Some(opus.into());
    m.nodes[4].content.model = Some("opus".into());
    let limit = told_on(4, m, opus, 1).limit;
    assert_eq!(limit, KEPT, "the turn of the report ran on plain opus");
}
