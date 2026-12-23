//! Tool lines and their groups, the plan, and the order a reply reads in.

use super::*;

#[test]
fn tools_become_tool_lines_and_attachments_and_open_as_windows() {
    let mut nodes = chain();
    nodes[3].content.tools = vec![
        tool(
            "Edit",
            json!({"file_path": "src/a.rs", "old_string": "x\ny", "new_string": "x\nz\nw"}),
            Some("ok"),
            false,
        ),
        tool("Grep", json!({"pattern": "foo"}), None, false),
        tool("Bash", json!({"command": "cargo test"}), Some("boom"), true),
    ];
    let mut m = model(nodes);
    let d = run(&m, &UiState::default());
    let it = items(&d, 1);
    assert_eq!(it.len(), 4 + 3);
    let Item::Assistant { attachments, .. } = &it[3] else {
        panic!()
    };
    let kinds: Vec<_> = attachments.iter().map(|a| a.kind).collect();
    assert_eq!(kinds, [WinKind::Diff, WinKind::Terminal]);
    let Item::Tool(edit) = &it[4] else { panic!() };
    assert_eq!(
        (
            edit.verb.as_str(),
            edit.target.as_str(),
            edit.stat.as_deref()
        ),
        ("Edit", "src/a.rs", Some("+3 \u{2212}2"))
    );
    assert_eq!(
        (edit.state, edit.index, edit.opens),
        (ToolState::Done, 0, true)
    );
    // A lone search stays a plain line; it has no result and its reply is done: stopped.
    let Item::Tool(grep) = &it[5] else { panic!() };
    assert_eq!(
        (grep.verb.as_str(), grep.target.as_str()),
        ("Search", "foo")
    );
    assert_eq!((grep.state, grep.opens), (ToolState::Stopped, false));
    let Item::Tool(bash) = &it[6] else { panic!() };
    assert_eq!(
        (bash.verb.as_str(), bash.state, bash.index),
        ("$", ToolState::Failed, 2)
    );

    // Open the Bash terminal (tool 2 = second attachment) in a View.
    let ui = UiState::default();
    with_view(&mut m, &[(4, 2)]);
    let d = run(&m, &ui);
    let id = view1();
    let w = win(&d, id);
    assert_eq!(
        (w.kind, w.title.as_str(), w.meta.as_deref()),
        (WinKind::Terminal, "cargo test", None)
    );
    assert_eq!(
        w.body,
        Body::Terminal {
            lines: ["$ cargo test", "boom"].map(String::from).into(),
            footer: Some("failed".into())
        }
    );
    let Item::Assistant { attachments, .. } = &items(&d, 1)[3] else {
        panic!()
    };
    assert_eq!(
        (attachments[1].opens, attachments[1].active),
        (Some(id), true)
    );
    assert_eq!(attachments[0].opens, None);
    let l = &d.scene.links[0];
    assert_eq!(
        (l.kind, l.from_win, l.from_item, l.from_attachment, l.to_win),
        (LinkKind::Attachment, 1, 3, Some(1), id)
    );

    // The diff numbers from 1.
    with_view(&mut m, &[(4, 0)]);
    let d = run(&m, &ui);
    let Body::Unified { rows, path, .. } = &win(&d, view1()).body else {
        panic!()
    };
    assert!(path.ends_with(".rs") || !path.is_empty());
    let removed: Vec<_> = rows
        .iter()
        .filter(|l| l.kind == DiffKind::Removed)
        .collect();
    let added: Vec<_> = rows.iter().filter(|l| l.kind == DiffKind::Added).collect();
    assert_eq!(removed.len(), 2);
    assert_eq!((added[2].number, added[2].kind), (3, DiffKind::Added));
    assert_eq!(removed[1].number, 2);
    assert!(
        rows[..2].iter().all(|l| l.kind == DiffKind::Removed),
        "removed first"
    );
}

#[test]
fn reads_in_a_row_fold_into_one_line_and_keep_item_indices_right() {
    let mut nodes = chain();
    nodes[3].content.tools = vec![
        tool("Read", json!({"file_path": "src/a.rs"}), Some("x"), false),
        tool("Grep", json!({"pattern": "foo"}), Some("y"), false),
        tool("Read", json!({"file_path": "src/b.rs"}), Some("x"), false),
        tool("Bash", json!({"command": "ls"}), Some("z"), false),
        tool("Read", json!({"file_path": "src/c.rs"}), Some("x"), false),
    ];
    let m = model(nodes);
    let d = run(&m, &UiState::default());
    let it = items(&d, 1);
    // user, reply, user, reply, then: group(3), Bash, lone Read.
    assert_eq!(it.len(), 4 + 3);
    let Item::ToolGroup(g) = &it[4] else { panic!() };
    assert_eq!(
        (g.lead.as_str(), g.rest.as_str()),
        ("Read 2 files", "\u{b7} 1 search")
    );
    assert_eq!(g.state, ToolState::Done);
    assert_eq!(
        g.rows.iter().map(|r| r.index).collect::<Vec<_>>(),
        [0, 1, 2]
    );
    assert!(!g.open);
    assert!(matches!(&it[5], Item::Tool(r) if r.verb == "$" && r.index == 3));
    assert!(matches!(&it[6], Item::Tool(r) if r.verb == "Read" && r.index == 4));
    // Every item still maps to its node, and the reply keeps its margin icons.
    for i in 0..it.len() {
        assert!(d.node_of_item.contains_key(&(1, i)), "item {i}");
    }
    assert_eq!(d.node_of_item[&(1, 6)], 4);

    // A finished group draws no rows under its line (its click opens a panel); a row's time is
    // the daemon's (finished_at - started_at).
    let ui = UiState::default();
    let mut m = m;
    let read = m
        .nodes
        .iter_mut()
        .flat_map(|n| n.content.tools.iter_mut())
        .find(|t| t.id == "t-Read")
        .unwrap();
    read.started_at = Some(10_000);
    read.finished_at = Some(11_200);
    let d = run(&m, &ui);
    let Item::ToolGroup(g) = &items(&d, 1)[4] else {
        panic!()
    };
    assert!(!g.open);
    assert_eq!(
        g.rows[0].time.as_deref(),
        Some("1.2s"),
        "a row keeps its own time"
    );
    assert_eq!(g.rows[1].time, None, "the group itself has none");
}

#[test]
fn minimised_tools_become_wrenches_after_their_sentence_and_running_ones_stay() {
    // UX page `setMin`: a finished tool line folds into a wrench after the sentence before it;
    // a run of reads is one line, so one wrench.
    let mut nodes = chain();
    nodes[3].content.tools = vec![
        tool("Read", json!({"file_path": "a.rs"}), Some("x"), false),
        tool("Read", json!({"file_path": "b.rs"}), Some("x"), false),
        tool("Bash", json!({"command": "ls"}), Some("z"), true),
    ];
    let m = model(nodes);
    let ui = UiState {
        tools_min: true,
        ..Default::default()
    };
    let d = run(&m, &ui);
    let it = items(&d, 1);
    assert_eq!(it.len(), 4, "no line of their own: the reply carries them");
    let wrenches: Vec<String> = it[3].minimised().iter().map(said).collect();
    assert_eq!(
        wrenches,
        ["[Read 2 files]", "[$]"],
        "two reads and a failed command"
    );
    assert_eq!(d.node_of_item[&(1, 3)], 4);

    // A tool still running stays a line; a finished one after it has no sentence before it,
    // so it starts a line of wrenches of its own (`.tmin-bare`).
    let mut nodes = chain();
    nodes[3].status = NodeStatus::Streaming;
    nodes[3].content.tools = vec![
        tool("Bash", json!({"command": "ls"}), Some("z"), false),
        tool("Bash", json!({"command": "sleep 9"}), None, false),
    ];
    let d = run(&model(nodes.clone()), &ui);
    let it = items(&d, 1);
    assert_eq!(it[3].minimised().len(), 1, "ls: after the reply's words");
    assert!(matches!(&it[4], Item::Tool(r) if r.state == ToolState::Running));
    assert_eq!(it.len(), 5);
    nodes[3].content.tools.swap(0, 1);
    let d = run(&model(nodes), &ui);
    let it = items(&d, 1);
    assert!(it[3].minimised().is_empty());
    assert!(matches!(&it[4], Item::Tool(r) if r.state == ToolState::Running));
    assert!(matches!(&it[5], Item::ToolsFolded(v) if v.len() == 1));
    assert_eq!(d.node_of_item[&(1, 5)], 4);
}

#[test]
fn a_running_read_names_its_file() {
    let mut nodes = chain();
    nodes[3].status = NodeStatus::Streaming;
    nodes[3].content.tools = vec![
        tool("Read", json!({"file_path": "src/a.rs"}), Some("x"), false),
        tool("Read", json!({"file_path": "/w/src/store.rs"}), None, false),
    ];
    let d = run(&model(nodes), &UiState::default());
    let Item::ToolGroup(g) = &items(&d, 1)[4] else {
        panic!()
    };
    assert_eq!((g.lead.as_str(), g.rest.as_str()), ("Reading", "store.rs"));
    assert_eq!(g.state, ToolState::Running);
}

#[test]
fn consecutive_file_edits_fold_into_one_line_with_summed_counts() {
    let edit = |f: &str, old: &str, new: &str| {
        tool(
            "Edit",
            json!({"file_path": f, "old_string": old, "new_string": new}),
            Some("ok"),
            false,
        )
    };
    let mut nodes = chain();
    nodes[3].content.tools = vec![
        edit("a.rs", "x", "x\ny"),
        edit("a.rs", "p\nq", "r"),
        tool(
            "Write",
            json!({"file_path": "b.rs", "content": "1\n2\n3"}),
            Some("ok"),
            false,
        ),
        tool("Read", json!({"file_path": "c.rs"}), Some("ok"), false),
    ];
    let d = run(&model(nodes), &UiState::default());
    let it = items(&d, 1);
    let Item::ToolGroup(g) = &it[4] else {
        panic!("{it:?}")
    };
    assert_eq!(g.lead, "Edited 2 files", "two edits of a.rs are one file");
    assert_eq!(g.stat.as_deref(), Some("+6 \u{2212}3"));
    assert_eq!(g.rows.len(), 3);
    assert!(
        matches!(&it[5], Item::Tool(r) if r.verb == "Read"),
        "a read does not join the edits"
    );
}

#[test]
fn a_tool_row_shows_its_run_time_and_a_live_running_time() {
    let row = |tools: Vec<ToolCall>, status: NodeStatus, now: i64| {
        let mut nodes = chain();
        nodes[3].status = status;
        nodes[3].content.tools = tools;
        let d = run_at(&model(nodes), &UiState::default(), now);
        match items(&d, 1)[4].clone() {
            Item::Tool(r) => r,
            other => panic!("{other:?}"),
        }
    };
    let mut t = tool("Bash", json!({"command": "ls"}), None, false);
    t.started_at = Some(10_000);
    // Running: "running Ns" from the daemon's started_at, ticking with `now`.
    let r = row(vec![t.clone()], NodeStatus::Streaming, 22_300);
    assert_eq!(
        (r.state, r.time.as_deref()),
        (ToolState::Running, Some("running 12s"))
    );
    // Finished: its time is finished_at - started_at.
    t.result = Some("ok".into());
    t.finished_at = Some(11_250);
    let r = row(vec![t.clone()], NodeStatus::Streaming, 99_000);
    assert_eq!(
        (r.state, r.time.as_deref()),
        (ToolState::Done, Some("1.2s"))
    );
    // A tool that waited for approval is timed from the owner's answer, not from tool_use.
    t.permission = Some(ToolPermission {
        outcome: PermissionOutcome::Allowed,
        requested_at: 10_100,
        resolved_at: Some(10_750),
        message: None,
    });
    let r = row(vec![t.clone()], NodeStatus::Streaming, 99_000);
    assert_eq!(r.time.as_deref(), Some("0.5s"));
    // Still pending: no run time at all, and the row says that it waits.
    let mut w = tool("Bash", json!({"command": "ls"}), None, false);
    w.started_at = Some(10_000);
    w.permission = Some(ToolPermission {
        outcome: PermissionOutcome::Pending,
        requested_at: 10_100,
        resolved_at: None,
        message: None,
    });
    let r = row(vec![w], NodeStatus::Streaming, 30_000);
    assert_eq!(
        (r.state, r.time.as_deref()),
        (ToolState::Waiting, Some("waiting"))
    );
    // A row from before the daemon recorded times shows none.
    let r = row(
        vec![tool("Bash", json!({"command": "ls"}), Some("ok"), false)],
        NodeStatus::Done,
        30_000,
    );
    assert_eq!(r.time, None);
}

#[test]
fn the_daemon_plan_is_a_card_where_the_thread_last_used_a_task_tool() {
    use clerse_protocol::{PlanTask, TaskStatus};
    let task = |id: &str, status| PlanTask {
        id: id.into(),
        subject: format!("step {id}"),
        description: String::new(),
        active_form: None,
        status,
    };
    let mut nodes = chain();
    nodes[1].content.tools = vec![tool(
        "TaskCreate",
        json!({"subject": "old"}),
        Some("ok"),
        false,
    )];
    nodes[3].content.tools = vec![
        tool("TaskUpdate", json!({"taskId": "1"}), Some("ok"), false),
        tool("Bash", json!({"command": "ls"}), Some("ok"), false),
        tool("TaskList", json!({}), Some("ok"), false),
    ];
    let mut m = model(nodes);
    // No plan from the daemon yet: Task tool lines still draw nothing.
    let d = run(&m, &UiState::default());
    assert!(!items(&d, 1).iter().any(|i| i.plan_card().is_some()));
    assert!(
        !items(&d, 1)
            .iter()
            .any(|i| matches!(i, Item::Tool(r) if r.verb.starts_with("Task")))
    );
    // Stored at reply 2; the tip (4) reads it as its nearest ancestor's.
    m.apply(Event::PlanUpdated {
        node_id: 2,
        tasks: vec![
            task("1", TaskStatus::Completed),
            task("2", TaskStatus::InProgress),
            task("3", TaskStatus::Pending),
        ],
    });
    let d = run(&m, &UiState::default());
    let its = items(&d, 1);
    let plans: Vec<_> = its.iter().filter_map(|i| i.plan_card()).collect();
    assert_eq!(plans.len(), 1, "one card per thread");
    let states: Vec<_> = plans[0].iter().map(|s| s.state).collect();
    assert_eq!(states, [PlanState::Done, PlanState::Doing, PlanState::Todo]);
    assert_eq!(plans[0][0].text, "step 1");
    // The card is the last item: it took reply 4's last Task line, after the Bash line.
    assert!(matches!(its.last(), Some(Item::Plan(_))), "{its:?}");
    assert!(matches!(&its[its.len() - 2], Item::Tool(r) if r.verb == "$" && r.target == "ls"));
}

#[test]
fn a_failed_edit_says_so_on_its_row_and_in_its_window_and_nothing_opens_by_itself() {
    let mut nodes = chain();
    nodes[3].content.tools = vec![tool(
        "Edit",
        json!({"file_path": "src/a.rs", "old_string": "a", "new_string": "b"}),
        Some("String to replace not found in file.\nmore"),
        true,
    )];
    let mut m = model(nodes);
    let d = run(&m, &UiState::default());
    assert!(
        d.scene.windows.iter().all(|w| w.kind != WinKind::Diff),
        "no attachment window opens on its own"
    );
    let Item::Tool(r) = &items(&d, 1)[4] else {
        panic!()
    };
    assert_eq!(
        r.stat.as_deref(),
        Some("did not apply \u{b7} String to replace not found in file.")
    );
    with_view(&mut m, &[(4, 0)]);
    let d = run(&m, &UiState::default());
    let Body::Unified { banner, .. } = &win(&d, view1()).body else {
        panic!()
    };
    assert_eq!(
        banner.clone(),
        Some(DiffBanner {
            text: "Edit did not apply: String to replace not found in file. Nothing changed."
                .into(),
            failed: true,
        })
    );
}

/// What `it` is, for order checks: a reply's words, or a tool line's verb.
fn said(it: &Item) -> String {
    match it {
        Item::Assistant { blocks, after, .. } => {
            let words = format!("{blocks:?}");
            let words = words.split('"').nth(1).unwrap_or("");
            // Its minimised tools: a wrench each after its last word.
            let wrenches: String = after
                .tools
                .iter()
                .map(|t| format!(" +{}", said(t)))
                .collect();
            format!("{words}{wrenches}")
        }
        Item::Tool(r) => format!("[{}]", r.verb),
        Item::ToolGroup(g) => format!("[{}]", g.lead),
        Item::ToolsFolded(v) => {
            let wrenches: Vec<String> = v.iter().map(said).collect();
            format!("[wrenches {}]", wrenches.join(" "))
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_reply_reads_in_the_order_it_happened() {
    let at = |mut t: ToolCall, offset: usize| {
        t.text_offset = Some(offset as u32);
        t
    };
    let read = |p: &str| tool("Read", json!({"file_path": p}), Some("x"), false);
    let write = || {
        tool(
            "Write",
            json!({"file_path": "n.txt", "content": "x"}),
            Some("ok"),
            false,
        )
    };
    let order = |nodes: Vec<Node>, ui: &UiState| -> Vec<String> {
        items(&run(&model(nodes), ui), 1)[3..]
            .iter()
            .map(said)
            .collect()
    };
    let ui = UiState::default();

    // "Run the Write tool, then say Done."
    let mut nodes = chain();
    nodes[3].content.text = "Done.".into();
    nodes[3].content.tools = vec![at(write(), 0)];
    assert_eq!(order(nodes.clone(), &ui), ["[Write]", "Done."]);
    // Its margin icon, and the line of the View it opens, stay at its words.
    let mut m = model(nodes.clone());
    with_view(&mut m, &[(4, 0)]);
    let d = run(&m, &ui);
    let link = &d.scene.links[0];
    assert_eq!((link.from_item, link.from_attachment), (4, Some(0)));
    // A row from before the offsets: the words first, as it always drew.
    nodes[3].content.tools[0].text_offset = None;
    assert_eq!(order(nodes, &ui), ["Done.", "[Write]"]);

    // Words between reads keep them from folding into one line.
    let mut nodes = chain();
    nodes[3].content.text = "First.\n\nThen.\n\nDone.".into();
    nodes[3].content.tools = vec![
        at(read("a"), 6),
        at(read("b"), 6),
        at(read("c"), 13),
        at(write(), 13),
    ];
    assert_eq!(
        order(nodes.clone(), &ui),
        [
            "First.",
            "[Read 2 files]",
            "Then.",
            "[Read]",
            "[Write]",
            "Done."
        ]
    );
    let min = UiState {
        tools_min: true,
        ..Default::default()
    };
    assert_eq!(
        order(nodes.clone(), &min),
        ["First. +[Read 2 files]", "Then. +[Read] +[Write]", "Done."]
    );
    // Hidden, edited, or under its editor, the reply is one piece, where its last words are.
    // Nothing stands between the reads then, so they fold into one line.
    let tools = ["[Read 3 files]", "[Write]"];
    let editing = UiState {
        reply_editing: Some(4),
        ..Default::default()
    };
    let whole = |nodes: Vec<Node>, ui: &UiState| {
        let got = order(nodes, ui);
        assert_eq!(got[..2], tools, "{got:?}");
        assert_eq!(got.len(), 3, "{got:?}");
        got[2].clone()
    };
    whole(nodes.clone(), &editing);
    let mut hidden = nodes.clone();
    hidden[3].content.hidden = true;
    whole(hidden, &ui);
    nodes[3].content.display_text = Some("Mine.".into());
    assert_eq!(whole(nodes.clone(), &ui), "Mine.");
    let original = UiState {
        reply_show_orig: [4].into(),
        ..Default::default()
    };
    assert_eq!(order(nodes, &original).len(), 6);
}

#[test]
fn live_events_place_a_tool_call_among_the_words() {
    let mut m = model(chain());
    m.nodes[3].content.text.clear();
    m.nodes[3].status = NodeStatus::Streaming;
    let delta = |text: &str| Event::AssistantDelta {
        node_id: 4,
        text: text.into(),
        offset: None,
    };
    m.apply(delta("First."));
    m.apply(Event::ToolUse {
        node_id: 4,
        id: "t".into(),
        name: "Bash".into(),
        kind: clerse_ui::fixtures::kind_of("Bash"),
        input: json!({"command": "ls"}),
        started_at: None,
        text_offset: Some(6),
    });
    m.apply(delta("\n\n"));
    m.apply(delta("Done."));
    let d = run(&m, &UiState::default());
    let got: Vec<_> = items(&d, 1)[3..].iter().map(said).collect();
    assert_eq!(got, ["First.", "[$]", "Done."]);
}

#[test]
fn a_call_that_is_still_written_runs_until_the_whole_one_takes_its_place() {
    let mut m = model(chain());
    m.nodes[3].content.text = "First.".into();
    m.nodes[3].status = NodeStatus::Streaming;
    let coming = |input| Event::ToolComing {
        node_id: 4,
        call: Some(Box::new(ToolCall {
            id: "t".into(),
            name: "Write".into(),
            kind: clerse_protocol::ToolKind::Edit,
            input,
            started_at: Some(1),
            text_offset: Some(6),
            ..Default::default()
        })),
    };
    let rows = |m: &Model| -> Vec<(String, String, ToolState, bool)> {
        (items(&run(m, &UiState::default()), 1)[3..].iter())
            .filter_map(|i| match i {
                Item::Tool(r) => Some((r.verb.clone(), r.target.clone(), r.state, r.opens)),
                _ => None,
            })
            .collect()
    };
    let row = |target: &str, opens| {
        let state = ToolState::Running;
        vec![("Write".to_string(), target.to_string(), state, opens)]
    };
    m.apply(coming(json!({})));
    assert_eq!(rows(&m), row("", false));
    m.apply(coming(json!({"file_path": "/x/a.md"})));
    assert_eq!(rows(&m), row("/x/a.md", false));
    m.apply(Event::ToolUse {
        node_id: 4,
        id: "t".into(),
        name: "Write".into(),
        kind: clerse_protocol::ToolKind::Edit,
        input: json!({"file_path": "/x/a.md", "content": "a"}),
        started_at: Some(2),
        text_offset: Some(6),
    });
    assert_eq!(rows(&m), row("/x/a.md", true));
    m.apply(coming(json!({"file_path": "/x/b.md"})));
    m.apply(Event::Error {
        node_id: Some(4),
        message: "cancelled".into(),
        reason: Some(clerse_protocol::EndReason::Cancelled),
    });
    let stopped: Vec<_> = rows(&m).into_iter().map(|r| (r.1, r.2)).collect();
    assert_eq!(stopped, [("/x/a.md".into(), ToolState::Stopped)]);
}

fn one_task(node_id: NodeId) -> Event {
    Event::PlanUpdated {
        node_id,
        tasks: vec![clerse_protocol::PlanTask {
            id: "1".into(),
            subject: "step".into(),
            description: String::new(),
            active_form: None,
            status: clerse_protocol::TaskStatus::Pending,
        }],
    }
}

#[test]
fn a_plan_without_task_lines_is_shown() {
    let mut m = codex_model(chain());
    m.apply(one_task(2));
    let d = run(&m, &UiState::default());
    // With the words of the reply whose turn made it.
    let at = items(&d, 1).iter().position(|i| i.plan_card().is_some());
    assert_eq!(at.map(|i| d.node_of_item[&(1, i)]), Some(2));
    assert_eq!(at, Some(1));
}

#[test]
fn claudes_plan_card_stays_where_it_was() {
    // A plan in a window without Task lines is one from before a `/clear` or a fork.
    let mut m = model(chain());
    m.apply(one_task(4));
    let d = run(&m, &UiState::default());
    assert!(!items(&d, 1).iter().any(|i| i.plan_card().is_some()));
}
