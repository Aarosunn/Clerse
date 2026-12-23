//! Views: files, edits and what an agent did, as cards.

use super::*;

#[test]
fn a_pinned_file_is_a_read_only_file_window_after_the_attachments() {
    let m = model(chain());
    let dir = std::env::temp_dir().join(format!("clerse-pin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("notes.txt");
    std::fs::write(&path, "one\ntwo\n").unwrap();
    let ui = UiState {
        pinned_files: vec![
            PinnedFile::read(path.to_str().unwrap()),
            PinnedFile::read("/no/such/file"),
        ],
        ..Default::default()
    };
    let d = run(&m, &ui);
    let w = win(&d, pinned_win(0));
    assert_eq!((w.kind, w.title.as_str()), (WinKind::File, "notes.txt"));
    let Body::Terminal { lines, .. } = &w.body else {
        panic!()
    };
    assert_eq!(lines[..], ["one", "two"]);
    assert!(w.rect.w > 0. && w.rect.h > 0.);
    assert_ne!(w.rect, win(&d, pinned_win(1)).rect);
    let Body::Terminal { lines, .. } = &win(&d, pinned_win(1)).body else {
        panic!()
    };
    assert!(lines[0].starts_with("cannot read"));
    // No chat link: a pin belongs to no message.
    assert!(d.scene.links.iter().all(|l| l.to_win != pinned_win(0)));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_pinned_files_title_follows_its_path_not_its_position() {
    use clerse_ui::derive::TitleKey;
    let pin = |p: &str| PinnedFile {
        path: p.into(),
        lines: vec![],
    };
    let m = model(chain());
    let mut ui = UiState {
        pinned_files: vec![pin("/w/a.txt"), pin("/w/b.txt")],
        ..Default::default()
    };
    ui.titles
        .insert(TitleKey::File("/w/a.txt".into()), "Spec".into());
    let d = run(&m, &ui);
    assert_eq!(win(&d, pinned_win(0)).title, "Spec");
    assert_eq!(win(&d, pinned_win(1)).title, "b.txt");
    // a.txt unpinned: b.txt is index 0 now and keeps its own name.
    ui.pinned_files.remove(0);
    let d = run(&m, &ui);
    assert_eq!(win(&d, pinned_win(0)).title, "b.txt");
}

/// V1 + V16: Views come from the daemon. Each is its own card named by its item; a minimised
/// or closed one is not drawn at all.
#[test]
fn a_view_is_one_card_named_by_its_item_and_leaves_when_minimised_or_closed() {
    use clerse_protocol::ViewState;
    let mut nodes = chain();
    nodes[3].content.tools = vec![
        tool(
            "Edit",
            json!({"file_path": "a.rs", "old_string": "x", "new_string": "y"}),
            Some("ok"),
            false,
        ),
        tool("Bash", json!({"command": "ls"}), Some("ok"), false),
    ];
    let mut m = model(nodes);
    with_view(&mut m, &[(4, 0), (4, 1)]);
    let ui = UiState::default();
    let d = run(&m, &ui);
    let (edit, ls) = (win(&d, view1()), win(&d, clerse_ui::viewer::view_win(2)));
    assert_eq!((edit.kind, edit.title.as_str()), (WinKind::Diff, "a.rs"));
    assert_eq!((ls.kind, ls.title.as_str()), (WinKind::Terminal, "ls"));
    // Each card keeps its tool's line from its margin icon.
    for v in [1, 2] {
        let to = clerse_ui::viewer::view_win(v);
        assert_eq!(d.scene.links.iter().filter(|l| l.to_win == to).count(), 1);
    }
    let set = |m: &mut Model, state| {
        let mut v = m.views[0].clone();
        v.state = state;
        m.apply(Event::ViewUpdated { view: v });
    };
    for gone in [ViewState::Minimised, ViewState::Closed, ViewState::Hidden] {
        set(&mut m, gone);
        let d = run(&m, &ui);
        assert!(d.scene.windows.iter().all(|w| w.id != view1()), "{gone:?}");
        assert!(
            d.scene
                .windows
                .iter()
                .any(|w| w.id == clerse_ui::viewer::view_win(2)),
            "its neighbour stays"
        );
    }
}

/// The added lines of a diff card.
fn rows_of(body: &Body) -> Vec<&str> {
    let Body::Unified { rows, .. } = body else {
        panic!("{body:?}")
    };
    (rows.iter())
        .filter(|l| l.kind == DiffKind::Added)
        .map(|l| l.text.as_str())
        .collect()
}

/// V1: two edits of one file are one View whose item is the newer edit: the daemon answers the
/// second `view.create` with the same View, and its event replaces the card's diff. Edits with
/// nothing between them are one line in the chat and one diff (artifact `editLines`).
#[test]
fn a_newer_edit_of_a_file_replaces_the_diff_in_its_one_card() {
    let mut nodes = chain();
    let edit = |new: &str| {
        tool(
            "Edit",
            json!({"file_path": "a.rs", "old_string": "x", "new_string": new}),
            Some("ok"),
            false,
        )
    };
    nodes[3].content.tools = vec![edit("first")];
    let mut m = model(nodes);
    with_view(&mut m, &[(4, 0)]);
    let before = run(&m, &UiState::default());
    assert_eq!(rows_of(&win(&before, view1()).body), ["first"]);
    let mut second = edit("second");
    second.id = "t-second".into();
    m.nodes[3].content.tools.push(second);
    let mut v = m.views[0].clone();
    v.item = clerse_ui::viewer::item_for_tool(&m.nodes[3], 1).unwrap();
    m.apply(Event::ViewUpdated { view: v });
    let d = run(&m, &UiState::default());
    let cards = d
        .scene
        .windows
        .iter()
        .filter(|w| w.kind == WinKind::Diff)
        .count();
    assert_eq!(cards, 1, "one card");
    assert_eq!(rows_of(&win(&d, view1()).body), ["first", "second"]);
    // With words between them each has its own line, and the newer one's diff is its own.
    m.nodes[3].content.text = "First. Then.".into();
    m.nodes[3].content.tools[0].text_offset = Some(6);
    m.nodes[3].content.tools[1].text_offset = Some(12);
    let d = run(&m, &UiState::default());
    assert_eq!(rows_of(&win(&d, view1()).body), ["second"]);
}

/// A chat's agents show as a chip in its head: neither the chat nor its section moves for them.
#[test]
fn a_chats_agents_take_no_room_until_their_window_opens() {
    use clerse_protocol::{Agent, AgentStatus};
    use clerse_ui::canvas::layout::MAIN;
    let mut m = model(chain());
    let before = run(&m, &UiState::default());
    let frame = |d: &Derived| d.scene.sections.iter().find(|s| s.id >= MAIN).unwrap().rect;
    assert!(win(&before, 1).side.chips.is_empty());

    m.apply(Event::AgentUpdated {
        agent: Agent {
            id: 1,
            project_id: 1,
            chat_id: 1,
            parent_node_id: 2,
            parent_agent_id: None,
            tool_call_id: "t".into(),
            child_node_id: None,
            description: "scan".into(),
            agent_type: None,
            model: None,
            account_id: None,
            effort: None,
            status: AgentStatus::Running,
            stuck: None,
            asks_folder: false,
            tool_call_count: 0,
            recent_tools: vec![],
            steps: vec![],
            answer: None,
            started_at: NOW,
            ended_at: None,
        },
    });
    let after = run(&m, &UiState::default());
    assert_eq!(win(&after, 1).side.chips.len(), 1);
    assert_eq!(frame(&after), frame(&before));
    assert_eq!(win(&after, 1).rect, win(&before, 1).rect);
}

/// V21: a diff card knows if its edit writes a whole new file, how many changes it holds, and
/// says why a refused edit changed nothing.
#[test]
fn a_diff_card_carries_its_new_file_flag_hunk_count_and_banner() {
    let mut nodes = chain();
    nodes[3].content.tools = vec![
        tool(
            "Write",
            json!({"file_path": "n.rs", "content": "a\nb"}),
            Some("ok"),
            false,
        ),
        tool(
            "MultiEdit",
            json!({"file_path": "m.rs", "edits": [
                {"old_string": "a", "new_string": "b"},
                {"old_string": "c", "new_string": "d"},
            ]}),
            Some("ok"),
            false,
        ),
        {
            let mut t = tool(
                "Edit",
                json!({"file_path": "r.rs", "old_string": "x", "new_string": "y"}),
                Some("denied"),
                true,
            );
            t.id = "t-rejected".into();
            t.permission = Some(clerse_protocol::ToolPermission {
                outcome: clerse_protocol::PermissionOutcome::Denied,
                requested_at: 0,
                resolved_at: Some(1),
                message: None,
            });
            t
        },
    ];
    let mut m = model(nodes);
    with_view(&mut m, &[(4, 0), (4, 1), (4, 2)]);
    let d = run(&m, &UiState::default());
    let facts = |id| {
        let Body::Unified {
            new_file,
            hunks,
            banner,
            ..
        } = &win(&d, id).body
        else {
            panic!()
        };
        (*new_file, *hunks, banner.clone())
    };
    assert_eq!(facts(clerse_ui::viewer::view_win(1)), (true, 1, None));
    assert_eq!(facts(clerse_ui::viewer::view_win(2)), (false, 2, None));
    assert_eq!(
        facts(clerse_ui::viewer::view_win(3)),
        (
            false,
            1,
            Some(DiffBanner {
                text: "You rejected this edit. Nothing changed.".into(),
                failed: false,
            })
        )
    );
}

/// V17: a Read's result is Claude's numbered listing; the card takes the numbers off and draws its
/// own gutter, starting at the first line's number.
#[test]
fn a_read_card_is_its_files_lines_from_the_first_number() {
    let mut nodes = chain();
    nodes[3].content.tools = vec![tool(
        "Read",
        json!({"file_path": "src/lib.rs"}),
        Some("    10\tfn a() {}\n    11\t\n    12\t}"),
        false,
    )];
    let mut m = model(nodes);
    with_view(&mut m, &[(4, 0)]);
    let d = run(&m, &UiState::default());
    let Body::Code {
        lines, lang, first, ..
    } = &win(&d, clerse_ui::viewer::view_win(1)).body
    else {
        panic!()
    };
    assert_eq!(
        (*first, &lines[..], *lang),
        (
            10,
            &["fn a() {}".to_string(), String::new(), "}".to_string()][..],
            clerse_ui::canvas::scene::CodeLang::Rust
        )
    );
}
