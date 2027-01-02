use super::*;

#[test]
fn single_chain_is_one_window() {
    let m = model(chain());
    let d = run(&m, &UiState::default());
    assert_eq!(threads(&d), [1]);
    assert_eq!(items(&d, 1).len(), 4);
    assert_eq!(win(&d, 1).title, "prompt 1");
    assert_eq!(win(&d, 1).branch.as_deref(), Some("main"));
    assert_eq!(win(&d, 1).status, TabStatus::Idle("4 min ago".into()));
    assert_eq!(
        win(&d, 1).meta,
        None,
        "meta is for windows that are not chats"
    );
    assert_eq!(d.node_of_item[&(1, 2)], 3);
    let labels: Vec<_> = d.scene.sections.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(labels, ["prompt 1"]);
    assert!(d.scene.links.is_empty());
}

#[test]
fn a_chat_shows_the_root_nodes_title_and_description_and_is_renamable() {
    let mut nodes = chain();
    nodes[0].content.title = Some("Fix the parser".into());
    nodes[0].content.description = Some("Why the tape replay drops lines".into());
    nodes[0].content.described_by = Some(clerse_protocol::Author::Agent);
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let m = model(nodes);
    let d = run(&m, &UiState::default());
    assert_eq!(win(&d, 1).title, "Fix the parser");
    assert_eq!(d.title_key[&1], clerse_ui::derive::TitleKey::Chat(1));
    assert_eq!(
        win(&d, 1).about,
        Some(About {
            agent: "Claude".into(),
            text: "Why the tape replay drops lines".into(),
            describes: true,
            by_agent: true,
            rewriting: false,
        })
    );
    assert_eq!(items(&d, 1).len(), 4);
    assert_eq!(d.node_of_item[&(1, 0)], 1);
    assert_eq!(
        win(&d, 5).about,
        Some(About {
            agent: "Claude".into(),
            text: "Working on: prompt 5".into(),
            describes: true,
            by_agent: false,
            rewriting: false,
        })
    );
    assert_eq!(win(&d, 5).title, "Branch");
    assert!(matches!(
        d.title_key[&5],
        clerse_ui::derive::TitleKey::Branch(5)
    ));
    let d = run(&model(chain()), &UiState::default());
    assert_eq!(win(&d, 1).title, "prompt 1");
    assert_eq!(items(&d, 1).len(), 4);
    assert_eq!(
        win(&d, 1).about,
        Some(About {
            agent: "Claude".into(),
            describes: true,
            ..Default::default()
        })
    );
}

#[test]
fn fork_in_the_middle_is_a_second_window_with_a_branch_link() {
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let m = model(nodes);
    let d = run(&m, &UiState::default());
    assert_eq!(threads(&d), [1, 5]);
    assert_eq!(items(&d, 5).len(), 2);
    assert_eq!(win(&d, 5).branch.as_deref(), Some("prompt-5"));
    let l = &d.scene.links[0];
    assert_eq!(
        (l.kind, l.from_win, l.from_item, l.to_win),
        (LinkKind::Branch, 1, 1, 5)
    );
    assert_eq!(d.node_of_item[&(1, 1)], 2);
}

#[test]
fn a_branch_window_has_a_chats_size_and_a_long_slug_is_capped() {
    let mut nodes = chain();
    nodes.extend([
        node(
            5,
            Some(2),
            Role::User,
            "Internationalisation considerations everywhere please",
        ),
        a(6, 5),
    ]);
    let mut m = model(nodes);
    m.select(Some(4));
    let d = run(&m, &UiState::default());
    let branch = win(&d, 5).branch.clone().unwrap();
    assert!(branch.chars().count() <= 24, "{branch}");
    assert!(branch.starts_with("internationalisation-"), "{branch}");
    let size = |d: &Derived, id| (win(d, id).rect.w, win(d, id).rect.h);
    assert_eq!(size(&d, 5), (860., 900.));
    assert_eq!(size(&d, 1), (860., 900.));
    m.select(Some(6));
    let d = run(&m, &UiState::default());
    assert_eq!(size(&d, 5), (860., 900.));
    let mut ui = UiState {
        new_chat_size: Some((700., 600.)),
        ..Default::default()
    };
    ui.keep_homes(&run(&m, &ui));
    ui.new_chat_size = Some((500., 400.));
    assert_eq!(size(&run(&m, &ui), 5), (700., 600.));
}

#[test]
fn fork_at_a_leaf_then_continue_on_the_parent() {
    let mut nodes = chain();
    let mut draft = node(5, Some(4), Role::User, "");
    draft.status = NodeStatus::Draft;
    draft.content.branch_head = true;
    nodes.push(draft);
    let mut m = model(nodes);
    let ui = UiState::default();
    let d = run(&m, &ui);
    assert_eq!(threads(&d), [1, 5]);
    assert!(items(&d, 5).is_empty());
    assert_eq!(win(&d, 5).title, "Branch");
    assert_eq!(win(&d, 5).branch.as_deref(), Some("branch"));

    m.apply(Event::NodeCreated {
        node: u(6, Some(4)),
    });
    let d = run(&m, &ui);
    assert_eq!(threads(&d), [1, 5]);
    assert_eq!(d.win_of_node[&6], 1);
    assert_eq!(d.win_of_node[&5], 5);
    assert_eq!(items(&d, 1).len(), 5);
    let l = &d.scene.links[0];
    assert_eq!((l.from_win, l.from_item, l.to_win), (1, 3, 5));
}

#[test]
fn second_root_is_another_thread() {
    let mut nodes = chain();
    nodes.extend([u(7, None), a(8, 7)]);
    let d = run(&model(nodes), &UiState::default());
    assert_eq!(threads(&d), [1, 7]);
    assert_eq!(
        win(&d, 7).section,
        Some(clerse_ui::canvas::layout::chat_section(1))
    );
    assert_eq!(win(&d, 7).rect.x, win(&d, 1).rect.x);
    assert!(win(&d, 7).rect.y > win(&d, 1).rect.y + win(&d, 1).rect.h);
    assert!(d.scene.links.is_empty());
}

#[test]
fn a_closed_chat_is_not_drawn_and_its_row_goes() {
    let mut nodes = chain();
    nodes.extend([u(7, None), a(8, 7), u(9, Some(8))]);
    nodes[0].content.off_canvas = true;
    let mut m = model(nodes);
    m.select(Some(3));
    let d = run(&m, &UiState::default());
    assert_eq!(threads(&d), [7]);
    assert_eq!(win(&d, 7).section, Some(clerse_ui::canvas::layout::MAIN));
    assert!(!d.win_of_node.contains_key(&3));
    assert_eq!(
        d.scene.selected, None,
        "the selection was in the closed chat"
    );
}

#[test]
fn a_branch_tiles_beside_its_chat_in_its_section() {
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let d = run(&model(nodes), &UiState::default());
    let (c, b) = (win(&d, 1).rect, win(&d, 5).rect);
    assert_eq!(
        (b.x, b.y, b.w, b.h),
        (c.x + c.w + section::GAP as f32, c.y, c.w, c.h)
    );
    assert_eq!(win(&d, 5).section, win(&d, 1).section);
}

#[test]
fn every_branch_of_a_chat_tiles_in_its_section_and_a_stored_section_moves_them_all() {
    let mut nodes = chain();
    nodes.extend([
        b(5, Some(2)),
        a(6, 5),
        b(7, Some(6)),
        a(9, 7),
        b(8, Some(4)),
    ]);
    let mut m = model(nodes);
    let ui = UiState::default();
    let before = run(&m, &ui);
    assert_eq!(threads(&before), [1, 5, 7, 8]);
    let r = |d: &Derived, id| win(d, id).rect;
    let chat = r(&before, 1);
    for id in [5, 7, 8] {
        let b = r(&before, id);
        assert_eq!(win(&before, id).section, win(&before, 1).section, "{id}");
        assert_eq!(b.y, chat.y, "{id} at the chat's top");
        assert!(b.x >= chat.x + chat.w, "{id} right of the chat");
    }
    let mut xs: Vec<f32> = [5, 7, 8].iter().map(|&id| r(&before, id).x).collect();
    xs.sort_by(f32::total_cmp);
    for p in xs.windows(2) {
        assert!(p[1] - p[0] >= r(&before, 5).w, "side by side: {xs:?}");
    }
    let home = section::Home::new((chat.w, chat.h), false);
    m.layout = Some(clerse_protocol::CanvasLayout {
        sections: vec![home.layout(1, (40., 50.))],
        ..Default::default()
    });
    let d = run(&m, &ui);
    let (dx, dy) = (r(&d, 1).x - chat.x, r(&d, 1).y - chat.y);
    assert_eq!(
        (r(&d, 1).x, r(&d, 1).y),
        (40. + section::PAD as f32, 50. + section::HEAD as f32)
    );
    for id in [5, 7, 8] {
        let (a, b) = (r(&before, id), r(&d, id));
        assert_eq!(
            (b.x - a.x, b.y - a.y),
            (dx, dy),
            "{id} moves with the section"
        );
    }
}

#[test]
fn branch_tiles_follow_a_stored_chat_width() {
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let mut m = model(nodes);
    let d = run(&m, &UiState::default());
    let chat = win(&d, 1).rect;
    let home = section::Home::new((chat.w, chat.h), false);
    for chat_w in [1200., 500.] {
        let base = home.layout(1, (40., 50.));
        m.layout = Some(clerse_protocol::CanvasLayout {
            sections: vec![clerse_protocol::SectionLayout {
                w: chat_w + 2. * section::PAD,
                chat_w,
                widths: vec![clerse_protocol::TileWidth {
                    tile: clerse_protocol::SectionTile::Chat,
                    w: chat_w,
                }],
                ..base
            }],
            ..Default::default()
        });
        let d = run(&m, &UiState::default());
        let (c, b) = (win(&d, 1).rect, win(&d, 5).rect);
        assert_eq!(c.w, chat_w as f32);
        assert_eq!(
            (b.x, b.y, b.h),
            (c.x + c.w + section::GAP as f32, c.y, c.h),
            "the branch after a {chat_w} wide chat"
        );
    }
}

#[test]
fn selection_gives_exactly_one_full_composer_and_the_cursor() {
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let mut m = model(nodes);
    m.selected = Some(5);
    let ui = UiState {
        context_tokens: [(5, 11_800)].into(),
        ..Default::default()
    };
    let d = run(&m, &ui);
    assert_eq!(d.scene.selected, Some(5));
    assert_eq!(d.cursor, Some((5, 0)));
    let Body::Thread { composer, .. } = &win(&d, 5).body else {
        panic!()
    };
    let Composer::Full {
        branch,
        mode,
        context_tokens,
        context_fill,
        model,
        ..
    } = composer
    else {
        panic!("{composer:?}")
    };
    assert_eq!(
        (
            branch.as_str(),
            *mode,
            context_tokens.as_str(),
            model.as_str()
        ),
        ("prompt-5", "normal", "11.8k", "Model")
    );
    assert!((context_fill - 0.059).abs() < 1e-3);
    let Body::Thread { composer, .. } = &win(&d, 1).body else {
        panic!()
    };
    assert!(
        matches!(composer, Composer::Full { branch, .. } if branch == "main"),
        "unselected tiles keep full composers: {composer:?}"
    );
    let crumb: Vec<_> = d.scene.crumb.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(crumb, ["clerse", "prompt 1", "prompt-5"]);
}

#[test]
fn no_project_and_empty_project() {
    let m = Model::new("/tmp");
    let d = run(&m, &UiState::default());
    assert!(d.scene.windows.is_empty());
    assert_eq!(d.scene.crumb[0].text, "clerse");

    let d = run(&model(vec![]), &UiState::default());
    assert_eq!(threads(&d), [clerse_ui::derive::EMPTY_WIN]);
    assert_eq!(d.scene.selected, Some(clerse_ui::derive::EMPTY_WIN));
}

#[test]
fn the_empty_projects_new_chat_follows_the_canvas() {
    let m = model(vec![]);
    let size = |ui: &UiState| {
        let r = win(&run(&m, ui), clerse_ui::derive::EMPTY_WIN).rect;
        (r.w, r.h)
    };
    assert_eq!(size(&UiState::default()), (860., 900.));
    let mut ui = UiState {
        new_chat_size: Some((700., 600.)),
        ..Default::default()
    };
    assert_eq!(size(&ui), (700., 600.));
    ui.keep_homes(&run(&m, &ui));
    ui.new_chat_size = Some((650., 500.));
    assert_eq!(size(&ui), (650., 500.));
}

#[test]
fn a_chat_keeps_the_size_it_was_made_with_and_a_stored_section_wins() {
    let mut nodes = chain();
    let mut ui = UiState {
        new_chat_size: Some((700., 600.)),
        ..Default::default()
    };
    let d = run(&model(nodes.clone()), &ui);
    ui.keep_homes(&d);
    ui.new_chat_size = Some((500., 400.));
    nodes.extend([u(10, None), a(11, 10)]);
    let mut m = model(nodes);
    let d = run(&m, &ui);
    let size = |d: &Derived, id| (win(d, id).rect.w, win(d, id).rect.h);
    assert_eq!(size(&d, 1), (700., 600.));
    assert_eq!(size(&d, 10), (500., 400.));
    ui.keep_homes(&d);
    assert_eq!(ui.homes[&10].chat_w, 500.);
    let stored = clerse_protocol::SectionLayout {
        w: 610. + 2. * section::PAD,
        h: 480. + section::HEAD + section::PAD,
        chat_w: 610.,
        ..ui.homes[&1].layout(1, (40., 50.))
    };
    m.layout = Some(clerse_protocol::CanvasLayout {
        sections: vec![stored],
        ..Default::default()
    });
    let d = run(&m, &ui);
    assert_eq!(size(&d, 1), (610., 480.));
    assert_eq!(
        (win(&d, 1).rect.x, win(&d, 1).rect.y),
        (40. + section::PAD as f32, 50. + section::HEAD as f32)
    );
}

#[test]
fn a_held_section_moves_its_tiles_by_one_delta() {
    use clerse_ui::canvas::layout::{MAIN, chat_section};
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5), u(10, None), a(11, 10)]);
    let mut m = model(nodes);
    m.apply(Event::ViewUpdated {
        view: clerse_protocol::View {
            id: 1,
            project_id: 1,
            node_id: Some(4),
            linked_id: None,
            state: clerse_protocol::ViewState::Open,
            item: clerse_protocol::ViewItem {
                kind: clerse_protocol::ViewKind::Note,
                title: "note".into(),
                node_id: None,
                tool_use_id: None,
                path: None,
                text: Some("n".into()),
                media_type: None,
                data: None,
                versions: vec![],
                data_bytes: None,
            },
            place: None,
            calls: vec![],
            plan: vec![],
            created_at: 0,
            updated_at: 0,
        },
    });
    let frame = |d: &Derived, id| {
        d.scene
            .sections
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.rect)
            .unwrap()
    };
    let mut ui = UiState::default();
    let before = run(&m, &ui);
    let tiles: Vec<WinId> = before
        .scene
        .windows
        .iter()
        .filter(|w| w.section == Some(MAIN))
        .map(|w| w.id)
        .collect();
    assert_eq!(tiles, [1, 5, view1()], "the chat, its branch, its View");
    let f = frame(&before, MAIN);
    let (c, b, v) = (
        win(&before, 1).rect,
        win(&before, 5).rect,
        win(&before, view1()).rect,
    );
    assert_eq!(
        (c.x, c.y),
        (f.x + section::PAD as f32, f.y + section::HEAD as f32)
    );
    assert_eq!(b.x, c.x + c.w + section::GAP as f32);
    let inset = clerse_ui::viewer::panel::INSET;
    assert_eq!(v.x, b.x + b.w + section::GAP as f32 + inset);
    assert_eq!(v.x + v.w, f.x + f.w - section::PAD as f32 - inset);
    let held = &before.sections[0].layout;
    ui.section_hold = Some(clerse_protocol::SectionLayout {
        x: held.x + 200.,
        y: held.y - 60.,
        ..held.clone()
    });
    let after = run(&m, &ui);
    assert_eq!(
        frame(&after, MAIN),
        Rect {
            x: f.x + 200.,
            y: f.y - 60.,
            ..f
        }
    );
    for &id in &tiles {
        let (r0, r1) = (win(&before, id).rect, win(&after, id).rect);
        assert_eq!(
            (r1.x - r0.x, r1.y - r0.y, r1.w, r1.h),
            (200., -60., r0.w, r0.h)
        );
    }
    assert_eq!(
        frame(&after, chat_section(1)),
        frame(&before, chat_section(1)),
        "the next chat's section stays"
    );
}

#[test]
fn a_folded_chat_is_shorter_and_nothing_else_changes() {
    let mut nodes = chain();
    nodes.extend([b(5, Some(2)), a(6, 5)]);
    let m = model(nodes);
    let open = run(&m, &UiState::default());
    let ui = UiState {
        folded_chats: [1].into(),
        ..Default::default()
    };
    let mut d = run(&m, &ui);
    assert_eq!((win(&d, 1).folded, win(&d, 1).rect.h), (true, 58.));
    let chat = |d: &mut Derived| {
        let w = d.scene.windows.iter_mut().find(|w| w.id == 1).unwrap();
        (w.folded, w.rect.h) = (false, 0.);
    };
    let mut open = open;
    chat(&mut d);
    chat(&mut open);
    assert_eq!(d.scene, open.scene);
    assert_eq!(d.node_of_item, open.node_of_item);
}

#[test]
fn window_ids_are_stable_across_a_delta() {
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5)]);
    let mut m = model(nodes);
    let before = threads(&run(&m, &UiState::default()));
    m.apply(Event::NodeCreated {
        node: u(7, Some(6)),
    });
    m.apply(Event::NodeCreated { node: a(8, 7) });
    let d = run(&m, &UiState::default());
    assert_eq!(threads(&d), before);
    assert_eq!(d.win_of_node[&8], 5);
}

#[test]
fn two_hundred_nodes_twenty_forks_derive_fast() {
    let mut nodes = vec![u(1, None)];
    for id in 2..=180 {
        nodes.push(if id % 2 == 0 {
            a(id, id - 1)
        } else {
            u(id, Some(id - 1))
        });
    }
    for f in 0..20 {
        nodes.push(u(181 + f, Some(2 + f * 8)));
    }
    let m = model(nodes);
    let ui = UiState::default();
    let took = (0..5).map(|_| {
        let start = std::time::Instant::now();
        std::hint::black_box(derive(&m, &ui, NOW));
        start.elapsed()
    });
    let took = took.min().unwrap();
    let d = derive(&m, &ui, NOW);
    d.scene.validate().unwrap();
    assert_eq!(threads(&d).len(), 21);
    assert!(took.as_millis() < 50, "{took:?}");
    let targets: Vec<f32> = d
        .scene
        .links
        .iter()
        .map(|l| win(&d, l.to_win).rect.x)
        .collect();
    assert!(targets.windows(2).all(|p| p[0] < p[1]), "{targets:?}");
}

fn m_title(m: &mut Model, id: NodeId, title: &str, tab_named: bool) {
    let n = m.nodes.iter_mut().find(|n| n.id == id).unwrap();
    n.content.title = Some(title.into());
    n.content.tab_named = tab_named;
}

#[test]
fn a_renamed_branch_shows_everywhere_and_a_root_chat_renames_through_the_daemon() {
    use clerse_ui::derive::TitleKey;
    let mut nodes = chain();
    nodes.extend([u(5, Some(2)), a(6, 5), u(7, None), a(8, 7)]);
    let mut m = model(nodes);
    let ui = UiState::default();
    m_title(&mut m, 5, "Per tool", false);
    assert_eq!(win(&run(&m, &ui), 5).title, "Branch");
    m_title(&mut m, 5, "Per tool", true);
    let d = run(&m, &ui);
    let w = win(&d, 5);
    assert_eq!(w.title, "Per tool");
    assert_eq!(
        w.branch.as_deref(),
        Some("Per tool"),
        "the composer tab follows"
    );
    let mut keys: Vec<_> = d.title_key.keys().copied().collect();
    keys.sort();
    assert_eq!(keys, [1, 5, 7]);
    assert_eq!(d.title_key[&1], TitleKey::Chat(1));
    assert_eq!(d.title_key[&7], TitleKey::Chat(7));
    assert_eq!(d.title_key[&5], TitleKey::Branch(5));
}

#[test]
fn what_clerse_wrote_is_not_drawn_as_your_words() {
    let by_clerse = |id, parent| {
        let mut n = node(id, parent, Role::User, "Agent 3 (\"Count\") is done.");
        n.content.written_by = Some(WrittenBy {
            writer: Writer::Clerse,
            chat: None,
            reply: None,
        });
        n
    };
    let branch = [b(7, Some(2)), a(8, 7), by_clerse(9, Some(8)), a(10, 9)];
    let mut nodes = chain();
    nodes.extend([by_clerse(5, Some(4)), a(6, 5)]);
    nodes.extend(branch);
    let mut m = model(nodes);
    let d = run(&m, &UiState::default());
    let shown = |win| -> (Vec<NodeId>, Vec<NodeId>) {
        let of = |(row, it)| (d.node_of_item[&(win, row)], it);
        let rows = items(&d, win).iter().enumerate().map(of);
        let (words, said): (Vec<_>, Vec<_>) = rows.partition(|(_, it)| matches!(it, Item::Note(_)));
        let nodes = |rows: Vec<(NodeId, &Item)>| rows.into_iter().map(|(n, _)| n).collect();
        (nodes(said), nodes(words))
    };
    assert_eq!(shown(1), (vec![1, 2, 3, 4, 6], vec![5]));
    assert_eq!(shown(7), (vec![7, 8, 10], vec![9]));
    assert_eq!(win(&d, 1).title, "prompt 1");
    let about = win(&d, 7).about.as_ref().unwrap();
    assert_eq!(about.text, "Working on: prompt 7");

    m.select(Some(4));
    m.key("j");
    assert_eq!(
        m.selected,
        Some(6),
        "its reply can be picked, the note cannot"
    );
    m.key("k");
    assert_eq!(m.selected, Some(4));

    let first = [by_clerse(1, None), a(2, 1), u(3, Some(2)), a(4, 3)];
    let d = run(&model(first.into()), &UiState::default());
    assert_eq!(win(&d, 1).title, "prompt 3");
}

#[test]
fn a_terminal_window_is_stored_and_not_drawn() {
    let mut m = model(chain());
    let chat = win(&run(&m, &UiState::default()), 1).rect;
    let home = section::Home::new((chat.w, chat.h), false);
    let mut saved = home.layout(1, (40., 50.));
    let mut draw = |windows: serde_json::Value| {
        let windows = serde_json::from_value(windows);
        assert!(windows.is_ok(), "{windows:?}");
        saved.windows = windows.unwrap();
        m.layout = Some(clerse_protocol::CanvasLayout {
            sections: vec![saved.clone()],
            ..Default::default()
        });
        run(&m, &UiState::default())
    };
    let plain = draw(serde_json::json!([]));
    let d = draw(
        serde_json::json!([{"id": 1, "cards": [{"terminal": 1}, {"terminal": 3}]},
        {"id": 2, "minimised": true, "cards": [{"terminal": 4}]}]),
    );
    assert_eq!(d.scene, plain.scene);
    let cards = |d: &Derived| -> Vec<usize> {
        let windows = d.sections[0].layout.windows.iter();
        windows.map(|w| w.cards.len()).collect()
    };
    assert_eq!(cards(&d), [2, 1]);
}
