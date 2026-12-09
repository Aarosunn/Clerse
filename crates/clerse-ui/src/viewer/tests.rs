use super::*;
use clerse_protocol::{Event, NodeContent, NodeStatus, Role, ToolCall};
use serde_json::json;

fn model() -> Model {
    let mut m = Model::new("/w");
    m.project = Some(1);
    m.connected = true;
    let node = |id, parent, role, tools| clerse_protocol::Node {
        id,
        project_id: 1,
        parent_id: parent,
        role,
        status: NodeStatus::Done,
        content: NodeContent {
            tools,
            ..Default::default()
        },
        claude_session_id: None,
        x: 0.,
        y: 0.,
        created_at: 0,
    };
    let call = |id: &str, name: &str, input| ToolCall {
        id: id.into(),
        name: name.into(),
        input,
        result: Some("out".into()),
        ..Default::default()
    };
    m.apply(Event::NodeCreated {
        node: node(1, None, Role::User, vec![]),
    });
    m.apply(Event::NodeCreated {
        node: node(
            2,
            Some(1),
            Role::Assistant,
            vec![
                call("a", "Read", json!({"file_path": "/w/a.rs"})),
                call("b", "Bash", json!({"command": "ls"})),
                call("c", "Grep", json!({"pattern": "x"})),
            ],
        ),
    });
    m
}

fn view(id: ViewId, state: ViewState, tabs: Vec<ViewTab>) -> View {
    View {
        id,
        project_id: 1,
        node_id: Some(2),
        linked_id: None,
        state,
        tabs,
        created_at: 0,
        updated_at: 0,
    }
}

#[test]
fn long_chip_titles_end_in_an_ellipsis_within_their_chip() {
    use crate::canvas::fit::est_text;
    use clerse_theme::tokens::{TYPE_LABEL, VIEW_CHIP_MAX_W};
    assert_eq!(chip_title("plan", 2, 460.), "plan");
    let long = "a long note title that will be cut with an ellipsis";
    let cut = chip_title(long, 2, 460.);
    assert!(cut.ends_with('…') && long.starts_with(cut.trim_end_matches('…')));
    assert!(est_text(&cut, TYPE_LABEL) <= VIEW_CHIP_MAX_W - 20.);
    // Many tabs share the strip: each title fits its chip's share.
    let cut = chip_title(long, 8, 460.);
    let share = (460. - 16. - 7. * 4.) / 8.;
    assert!(est_text(&cut, TYPE_LABEL) <= share - 20., "{cut}");
}

#[test]
fn ids_round_trip_and_never_meet_node_or_pinned_ids() {
    assert_eq!(view_of_win(view_win(7)), Some(7));
    assert_eq!(tab_of(tab_id(7, 3)), Some((7, 3)));
    assert_eq!(view_of_win(tab_id(7, 3)), None, "a tab id is not a window");
    assert_eq!(tab_of(view_win(7)), None);
    assert_eq!(view_of_win(7), None, "a node id");
    assert_eq!(view_of_win(crate::derive::pinned_win(0)), None);
    // Run 6's Viewer ids (bit 62) in an old saved layout match nothing.
    assert_eq!(view_of_win((1 << 62) | (2 << 16)), None);
}

#[test]
fn a_tool_click_creates_a_view_then_joins_it_then_shows_it() {
    let mut m = model();
    let (calls, show) = open_tool(&m, 2, 0);
    assert_eq!(show, None);
    let Call::ViewCreate { tabs, node_id, .. } = &calls[0] else {
        panic!("{calls:?}")
    };
    assert_eq!(*node_id, Some(2));
    assert_eq!(
        (tabs[0].kind, tabs[0].title.as_str()),
        (ViewKind::File, "a.rs")
    );
    assert_eq!(tabs[0].tool_use_id.as_deref(), Some("a"));
    assert!(open_tool(&m, 2, 2).0.is_empty(), "a Grep has no tab");
    m.apply(Event::ViewUpdated {
        view: view(5, ViewState::Open, tabs.clone()),
    });
    // A second tool of the chat joins its open View.
    let (calls, show) = open_tool(&m, 2, 1);
    assert_eq!(show, Some((5, 1)));
    let Call::ViewUpdate {
        view_id: 5,
        tabs: Some(t),
        ..
    } = &calls[0]
    else {
        panic!("{calls:?}")
    };
    assert_eq!(t[1].kind, ViewKind::Output);
    // A tool already in a closed View opens that View on its tab.
    m.apply(Event::ViewUpdated {
        view: view(5, ViewState::Closed, tabs.clone()),
    });
    let (calls, show) = open_tool(&m, 2, 0);
    assert_eq!(show, Some((5, 0)));
    assert_eq!(calls, vec![state_call(5, ViewState::Open)]);
}

#[test]
fn moving_a_last_tab_deletes_its_view_and_undo_restores_it() {
    let mut m = model();
    let t = |n| tab_for_tool(&m.nodes[1], n).unwrap();
    let (a, b) = (t(0), t(1));
    m.apply(Event::ViewUpdated {
        view: view(5, ViewState::Open, vec![a.clone()]),
    });
    m.apply(Event::ViewUpdated {
        view: view(6, ViewState::Open, vec![b.clone()]),
    });
    let calls = move_tab(&mut m, 5, 0, 6);
    assert_eq!(
        calls,
        vec![
            tabs_call(6, vec![b.clone(), a.clone()]),
            Call::ViewDelete { view_id: 5 }
        ]
    );
    // The restored View gets its tab back as it is now (`rebase_tabs`), not as stored.
    assert_eq!(
        m.undo(),
        vec![
            tabs_call(6, vec![b]),
            Call::ViewRestore { view_id: 5 },
            tabs_call(5, vec![a])
        ]
    );
    assert!(tear_off(&m, 5, 0).is_empty(), "a lone tab is not torn off");
}

/// C28 (artifact `vwCloseTab`): a tab's x takes it out of its View, one undo step that puts it
/// back where it was; the last tab's x closes the View instead (`vwClose`).
#[test]
fn closing_a_tab_is_one_step_and_the_last_tab_closes_its_view() {
    let mut m = model();
    let t = |n| tab_for_tool(&m.nodes[1], n).unwrap();
    let (a, b) = (t(0), t(1));
    let mut c = a.clone();
    c.title = "other".into();
    m.apply(Event::ViewUpdated {
        view: view(5, ViewState::Open, vec![a.clone(), b.clone(), c.clone()]),
    });
    assert_eq!(
        close_tab(&mut m, 5, 1),
        vec![tabs_call(5, vec![a.clone(), c.clone()])]
    );
    m.apply(Event::ViewUpdated {
        view: view(5, ViewState::Open, vec![a.clone(), c.clone()]),
    });
    assert_eq!(
        m.undo(),
        vec![tabs_call(5, vec![a.clone(), b.clone(), c.clone()])]
    );
    assert_eq!(m.status, "undid close tab");
    // A View's only tab: its x closes the View (one step, undone by reopening it).
    m.apply(Event::ViewUpdated {
        view: view(6, ViewState::Open, vec![b.clone()]),
    });
    let closed = Call::ViewUpdate {
        view_id: 6,
        state: Some(ViewState::Closed),
        tabs: None,
        linked_id: None,
        unlink: false,
    };
    assert_eq!(close_tab(&mut m, 6, 0), vec![closed]);
    assert_eq!(m.undo(), vec![state_call(6, ViewState::Open)]);
    assert!(close_tab(&mut m, 6, 3).is_empty(), "no such tab");
}

#[test]
fn undoing_a_tab_move_keeps_what_changed_since() {
    let mut m = model();
    let t = |n| tab_for_tool(&m.nodes[1], n).unwrap();
    let (x, b) = (t(0), t(1));
    let progress = |text: &str| ViewTab {
        kind: ViewKind::Progress,
        title: "Progress".into(),
        node_id: Some(2),
        tool_use_id: None,
        path: None,
        text: Some(text.into()),
        media_type: None,
        data: None,
    };
    let mut tool = x.clone();
    tool.tool_use_id = Some("later".into());
    let up = |m: &mut Model, id, tabs| {
        m.apply(Event::ViewUpdated {
            view: view(id, ViewState::Open, tabs),
        })
    };
    // review-p4: another View with a tab of the same key (another chat's progress tab, a
    // note with the same title) must not lend its content to the undo.
    up(&mut m, 4, vec![progress("- [ ] another chat's\n")]);
    up(&mut m, 5, vec![x.clone(), progress("")]);
    up(&mut m, 6, vec![b.clone()]);
    move_tab(&mut m, 5, 1, 6);
    up(&mut m, 5, vec![x.clone()]);
    // Own items typed into the moved tab, and a tool tab that joined View 6, after the move.
    up(
        &mut m,
        6,
        vec![b.clone(), progress("- [ ] mine\n"), tool.clone()],
    );
    assert_eq!(
        m.undo(),
        vec![
            tabs_call(6, vec![b, tool]),
            tabs_call(5, vec![x, progress("- [ ] mine\n")])
        ]
    );
}

#[test]
fn the_chain_links_to_the_closest_chat_and_unlinks() {
    use crate::canvas::scene::{TabStatus, Win};
    let win = |id, x: f32| Win {
        about: None,
        agents: None,
        id,
        section: None,
        kind: WinKind::Thread,
        title: String::new(),
        meta: None,
        status: TabStatus::None,
        turn_time: None,
        mode: None,
        folded: false,
        stack: None,
        dimmed: false,
        scroll_end: false,
        picked: false,
        linked: false,
        scale: 1.,
        branch: None,
        chat: false,
        rect: Rect {
            x,
            y: 0.,
            w: 100.,
            h: 100.,
        },
        body: Body::Empty,
        tabs: vec![],
    };
    let view = Rect {
        x: 260.,
        y: 0.,
        w: 100.,
        h: 400.,
    };
    assert_eq!(closest(view, &[win(1, 0.), win(5, 140.)]), Some(5));
    let mut m = model();
    let a = tab_for_tool(&m.nodes[1], 0).unwrap();
    m.apply(Event::ViewUpdated {
        view: view_of(5, vec![a]),
    });
    let link = toggle_link(&m, 5, Some(1));
    assert!(matches!(
        &link[..],
        [Call::ViewUpdate {
            linked_id: Some(1),
            unlink: false,
            ..
        }]
    ));
    let mut v = m.views[0].clone();
    v.linked_id = Some(1);
    m.apply(Event::ViewUpdated { view: v });
    let un = toggle_link(&m, 5, Some(1));
    assert!(matches!(
        &un[..],
        [Call::ViewUpdate {
            linked_id: None,
            unlink: true,
            ..
        }]
    ));
}

fn view_of(id: ViewId, tabs: Vec<ViewTab>) -> View {
    view(id, ViewState::Open, tabs)
}

/// Node 1 and 2 are the chat's window 1; node 3 is a branch window 3.
fn windows() -> std::collections::HashMap<NodeId, WinId> {
    [(1, 1), (2, 1), (3, 3)].into()
}

#[test]
fn the_views_list_shows_the_views_made_in_the_window_in_any_state() {
    let mut m = model();
    let t = |n| tab_for_tool(&m.nodes[1], n).unwrap();
    let (a, b) = (t(0), t(1));
    for (id, state, tabs) in [
        (5, ViewState::Open, vec![a.clone(), b]),
        (6, ViewState::Minimised, vec![a.clone()]),
        (7, ViewState::Hidden, vec![a]),
    ] {
        let mut v = view(id, state, tabs);
        v.node_id = Some(1);
        m.apply(Event::ViewUpdated { view: v });
    }
    let rows = collection(&m, &windows(), 1);
    let got: Vec<_> = rows
        .iter()
        .map(|r| (r.view, r.name.as_str(), state_word(r.state)))
        .collect();
    assert_eq!(
        got,
        [
            (5, "a.rs +1", "open"),
            (6, "a.rs", "minimised"),
            (7, "a.rs", "hidden")
        ]
    );
    assert!(collection(&m, &windows(), 99).is_empty(), "another window");
}

#[test]
fn the_views_list_follows_where_a_view_was_made_not_its_link() {
    let mut m = model();
    let a = tab_for_tool(&m.nodes[1], 0).unwrap();
    let mut put = |id, state, node, linked| {
        let mut v = view(id, state, vec![a.clone()]);
        (v.node_id, v.linked_id) = (node, linked);
        m.apply(Event::ViewUpdated { view: v });
    };
    // Made at the chat, linked; made at the chat by a tool click (unlinked from the start).
    put(1, ViewState::Open, Some(2), Some(2));
    put(2, ViewState::Open, Some(2), None);
    // Closed: unlinked by closing, still the window of the node it was made at.
    put(3, ViewState::Closed, Some(2), None);
    // Made in the branch; made from the Add menu (no node: no window's).
    put(4, ViewState::Open, Some(3), Some(3));
    put(5, ViewState::Closed, Some(3), None);
    put(6, ViewState::Open, None, None);
    let ids = |owner| -> Vec<_> {
        collection(&m, &windows(), owner)
            .iter()
            .map(|r| r.view)
            .collect()
    };
    assert_eq!(ids(1), [1, 2, 3]);
    assert_eq!(ids(3), [4, 5]);
}

#[test]
fn progress_is_one_tab_per_chat_with_own_items_in_its_text() {
    let mut m = model();
    let (calls, _) = open_progress(&m, 2);
    let Call::ViewCreate { tabs, .. } = &calls[0] else {
        panic!("{calls:?}")
    };
    m.apply(Event::ViewUpdated {
        view: view(7, ViewState::Minimised, tabs.clone()),
    });
    assert_eq!(
        open_progress(&m, 1),
        (vec![state_call(7, ViewState::Open)], Some((7, 0))),
        "the chat's one progress tab comes back"
    );
    let add = add_item(&m, 7, "write docs");
    let Call::ViewUpdate { tabs: Some(t), .. } = &add[0] else {
        panic!()
    };
    assert_eq!(t[0].text.as_deref(), Some("- [ ] write docs\n"));
    m.apply(Event::ViewUpdated {
        view: view(7, ViewState::Open, t.clone()),
    });
    let tick = toggle_item(&m, 7, 0);
    let Call::ViewUpdate { tabs: Some(t), .. } = &tick[0] else {
        panic!()
    };
    assert_eq!(
        own_items(t[0].text.as_deref().unwrap()),
        [("write docs".to_string(), true)]
    );
}

#[test]
fn a_picked_image_or_text_file_becomes_a_view_of_its_own() {
    let m = model();
    let dir = std::env::temp_dir().join(format!("clerse-viewer-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (png, txt) = (dir.join("shot.png"), dir.join("notes.md"));
    std::fs::write(&png, [0x89, b'P', b'N', b'G']).unwrap();
    std::fs::write(&txt, "# hi\n").unwrap();
    let tab = |path| match user_file_view(&m, Some(2), path).unwrap().as_slice() {
        [
            Call::ViewCreate {
                project_id: 1,
                node_id: Some(2),
                linked_id: None,
                state: ViewState::Open,
                tabs,
            },
        ] => tabs[0].clone(),
        c => panic!("{c:?}"),
    };
    let i = tab(&png);
    assert_eq!((i.kind, i.title.as_str()), (ViewKind::Image, "shot.png"));
    assert_eq!(i.media_type.as_deref(), Some("image/png"));
    assert_eq!(i.data.as_deref(), Some("iVBORw=="));
    let f = tab(&txt);
    assert_eq!(
        (f.kind, f.text.as_deref()),
        (ViewKind::File, Some("# hi\n"))
    );
    assert_eq!(f.path, Some(txt.display().to_string()));
    assert!(user_file_view(&m, None, &dir.join("missing")).is_err());
    // review-p4: no chat on the canvas: a View with no chat is never drawn; say so instead.
    let e = user_file_view(&m, None, &txt).unwrap_err();
    assert!(e.contains("chat"), "{e}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn closing_is_undoable_and_minimise_toggles() {
    let mut m = model();
    let a = tab_for_tool(&m.nodes[1], 0).unwrap();
    m.apply(Event::ViewUpdated {
        view: view(5, ViewState::Open, vec![a]),
    });
    assert_eq!(toggle_min(&m, 5), vec![state_call(5, ViewState::Minimised)]);
    assert_eq!(
        set_state(&mut m, 5, ViewState::Closed, "close view"),
        vec![state_call(5, ViewState::Closed)]
    );
    assert_eq!(m.undo(), vec![state_call(5, ViewState::Open)]);
    // A linked View unlinks as it closes (its tabs stop going out as context); undo links it.
    let mut v = view(5, ViewState::Open, vec![]);
    v.linked_id = Some(2);
    m.apply(Event::ViewUpdated { view: v });
    let with = |state, linked_id, unlink| Call::ViewUpdate {
        view_id: 5,
        state: Some(state),
        tabs: None,
        linked_id,
        unlink,
    };
    assert_eq!(
        set_state(&mut m, 5, ViewState::Closed, "close view"),
        vec![with(ViewState::Closed, None, true)]
    );
    assert_eq!(m.undo(), vec![with(ViewState::Open, Some(2), false)]);
}

fn tab_of_kind(kind: ViewKind, text: Option<&str>, data: Option<&str>) -> ViewTab {
    ViewTab {
        kind,
        title: "t".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: text.map(Into::into),
        media_type: data.map(|_| "image/png".into()),
        data: data.map(Into::into),
    }
}

#[test]
fn an_image_tab_draws_its_picture_from_the_bytes_it_holds() {
    use base64::Engine;
    let bytes = [0x89u8, b'P', b'N', b'G', 1, 2, 3];
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    let (_, _, body) = tab_window(&model(), &tab_of_kind(ViewKind::Image, None, Some(&data)));
    assert_eq!(
        body,
        Body::Image {
            name: "t".into(),
            media_type: "image/png".into(),
            bytes: bytes.to_vec().into()
        }
    );
    // Bytes that are not base64 say so instead of drawing nothing.
    let (_, _, body) = tab_window(&model(), &tab_of_kind(ViewKind::Image, None, Some("%%%")));
    assert!(matches!(body, Body::Terminal { .. }), "{body:?}");
}

#[test]
fn image_bar_label_formats_dimensions_and_canvas_image_fixture_has_no_diff_badge() {
    let png = include_bytes!("../../../../artifact/ref-t3code.png");
    let dims = image_dimensions(png).expect("PNG dimensions");
    assert!(dims.0 > 0 && dims.1 > 0);
    assert_eq!(
        image_bar_label("ref-t3code.png", png),
        format!("ref-t3code.png · {}×{}", dims.0, dims.1)
    );
    assert_eq!(image_bar_label("broken.png", b"not-an-image"), "broken.png");

    // GIF header (320x240)
    let mut gif = *b"GIF89a\x40\x01\xF0\x00";
    assert_eq!(image_dimensions(&gif), Some((320, 240)));
    gif[0] = b'X';
    assert_eq!(image_dimensions(&gif), None);

    // canvas-image fixture must not inherit WinKind::Diff's status badge.
    let scene = crate::fixtures::load("canvas-image").expect("canvas-image fixture");
    let img_win = scene
        .windows
        .iter()
        .find(|w| matches!(w.body, Body::Image { .. }))
        .expect("image window");
    assert_eq!(img_win.kind, WinKind::File);
    assert_eq!(img_win.status, crate::canvas::scene::TabStatus::None);
}

#[test]
fn image_tab_reuses_cached_decoded_bytes_across_derives() {
    use base64::Engine;
    let b1 = [0x89u8, b'P', b'N', b'G', 1, 2, 3];
    let b2 = [0x89u8, b'P', b'N', b'G', 9, 8, 7];
    let d1 = base64::engine::general_purpose::STANDARD.encode(b1);
    let d2 = base64::engine::general_purpose::STANDARD.encode(b2);

    let mut m = model();
    m.projects.push(clerse_protocol::Project {
        id: 1,
        name: "p".into(),
        path: "/w".into(),
        state: clerse_protocol::ItemState::Active,
        collection_id: 0,
        created_at: 0,
        restored_at: None,
    });
    m.apply(Event::ViewUpdated {
        view: view(
            7,
            ViewState::Open,
            vec![tab_of_kind(ViewKind::Image, None, Some(&d1))],
        ),
    });
    let mut ui = crate::derive::UiState::default();
    let img_bytes = |s: &crate::canvas::scene::Scene| -> std::sync::Arc<[u8]> {
        let w = s
            .windows
            .iter()
            .find(|w| w.id == view_win(7))
            .unwrap_or_else(|| {
                let ids: Vec<_> = s.windows.iter().map(|w| (w.id, &w.title)).collect();
                panic!("image view window not found in {ids:?}")
            });
        let Body::Image { bytes, .. } = &w.body else {
            panic!("expected Body::Image, got {:?}", w.body);
        };
        bytes.0.clone()
    };

    let s1 = crate::derive::derive(&m, &ui, 0).scene;
    let a1 = img_bytes(&s1);
    assert_eq!(ui.image_cache.decodes(), 1);
    ui.view_sel = Some(7);
    let s2 = crate::derive::derive(&m, &ui, 1000).scene;
    let a2 = img_bytes(&s2);
    assert_eq!(ui.image_cache.decodes(), 1, "must not re-decode on derive");
    assert_eq!(
        ui.image_cache.hashes(),
        1,
        "a derive of an unchanged image reads none of its base64"
    );
    assert!(
        std::sync::Arc::ptr_eq(&a1, &a2),
        "re-deriving an unchanged image tab must reuse the same Arc<[u8]>"
    );

    m.views[0].tabs[0].data = Some(d2);
    let s3 = crate::derive::derive(&m, &ui, 2000).scene;
    let a3 = img_bytes(&s3);
    assert_eq!(ui.image_cache.decodes(), 2, "new content must decode once");
    assert!(
        !std::sync::Arc::ptr_eq(&a1, &a3),
        "changing image content must decode fresh bytes"
    );
    assert_eq!(&*a3, &b2);

    // The same content in a new `String` (a rebuilt model) is found by hash, not decoded again.
    let moved = m.views[0].tabs[0].data.clone();
    m.views[0].tabs[0].data = moved;
    let a4 = img_bytes(&crate::derive::derive(&m, &ui, 3000).scene);
    assert_eq!(ui.image_cache.decodes(), 2, "moved content must not decode");
    assert!(std::sync::Arc::ptr_eq(&a3, &a4));

    // R-C3: a View update can free the image's string and hand its address to the next one:
    // same place, same length, other content. (Here: changed in place, then any update.)
    let b3 = [0x89u8, b'P', b'N', b'G', 4, 5, 6];
    let d3 = base64::engine::general_purpose::STANDARD.encode(b3);
    let data = m.views[0].tabs[0].data.as_mut().unwrap();
    let at = data.as_ptr();
    data.clear();
    data.push_str(&d3);
    assert_eq!(m.views[0].tabs[0].data.as_ref().unwrap().as_ptr(), at);
    m.apply(Event::ViewUpdated {
        view: view(
            8,
            ViewState::Open,
            vec![tab_of_kind(ViewKind::Note, Some("x"), None)],
        ),
    });
    let a5 = img_bytes(&crate::derive::derive(&m, &ui, 3500).scene);
    assert_eq!(&*a5, &b3, "the new content shows, not the cached bytes");
    m.apply(Event::ViewDeleted { view_id: 8 });

    // A View that is gone leaves nothing behind.
    assert_eq!(ui.image_cache.cached(), 1);
    m.views.clear();
    crate::derive::derive(&m, &ui, 4000);
    assert_eq!(ui.image_cache.cached(), 0, "an unshown image is evicted");
}

#[test]
fn a_note_tab_is_an_editor_holding_its_text() {
    for text in ["", "hi"] {
        let tab = tab_of_kind(ViewKind::Note, Some(text), None);
        let (kind, _, body) = tab_window(&model(), &tab);
        assert_eq!(kind, WinKind::Note);
        assert_eq!(body, Body::Note { text: text.into() });
    }
}

#[test]
fn a_note_is_named_by_its_first_line() {
    assert_eq!(note_name(""), "note");
    assert_eq!(note_name("  \n\n"), "note");
    assert_eq!(note_name("retry idea\nmore"), "retry idea");
    assert_eq!(note_name("\n\n  later line\nx"), "later line");
    assert_eq!(note_name(&"é".repeat(40)), "é".repeat(NOTE_NAME_MAX));
    // The daemon refuses control characters in a title.
    assert_eq!(note_name("a\tb\r"), "ab");
}

#[test]
fn editing_a_note_rewrites_its_text_and_name_in_the_views_tab_list() {
    let mut m = model();
    let note = tab_of_kind(ViewKind::Note, Some(""), None);
    let other = tab_of_kind(ViewKind::File, Some("f"), None);
    m.apply(Event::ViewUpdated {
        view: view_of(5, vec![other.clone(), note]),
    });
    let Some(Call::ViewUpdate {
        view_id: 5,
        tabs: Some(tabs),
        ..
    }) = note_text_call(&m, 5, 1, "retry idea\nmore")
    else {
        panic!("a tab-list update")
    };
    assert_eq!(tabs[0], other, "the other tab is sent as it was");
    assert_eq!(tabs[1].text.as_deref(), Some("retry idea\nmore"));
    assert_eq!(tabs[1].title, "retry idea");
    // A tab that is gone, or not a note, is left alone.
    assert_eq!(note_text_call(&m, 5, 2, "x"), None);
    assert_eq!(note_text_call(&m, 5, 0, "x"), None);
    assert_eq!(note_text_call(&m, 9, 0, "x"), None);
}

#[test]
fn note_saves_wait_for_a_quiet_moment_after_the_last_edit() {
    let mut s = NoteSaves::default();
    assert!(s.due(0).is_empty());
    s.edit((5, 0), "a".into(), 1000);
    s.edit((5, 0), "ab".into(), 1300);
    assert!(s.due(1700).is_empty(), "400 ms after the last edit");
    assert_eq!(s.due(1800), vec![(5, 0)]);
    // Taking it (the editor lost focus) saves the latest text now, once.
    assert_eq!(s.take((5, 0)).as_deref(), Some("ab"));
    assert_eq!(s.take((5, 0)), None);
    assert!(s.due(9999).is_empty());
    assert_eq!(s.next_wait_ms(9999), None);
}

#[test]
fn note_saves_next_wait_and_merged_view_update() {
    let mut s = NoteSaves::default();
    s.edit((5, 0), "first".into(), 1000);
    s.edit((5, 1), "second".into(), 1200);
    assert_eq!(s.next_wait_ms(1499), Some(1));
    assert_eq!(s.take_due(1500), vec![((5, 0), "first".into())]);
    assert_eq!(s.next_wait_ms(1500), Some(200));

    let mut m = model();
    let tab = |t: &str| ViewTab {
        kind: ViewKind::Note,
        title: "note".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some(t.into()),
        media_type: None,
        data: None,
    };
    m.views.push(View {
        id: 5,
        project_id: 1,
        node_id: Some(2),
        linked_id: Some(2),
        state: ViewState::Open,
        tabs: vec![tab("old0"), tab("old1")],
        created_at: 0,
        updated_at: 0,
    });
    let calls = apply_note_edits(
        &mut m,
        vec![((5, 0), "new0".into()), ((5, 1), "new1".into())],
    );
    assert_eq!(calls.len(), 1, "merged into one ViewUpdate per View");
    let Call::ViewUpdate {
        view_id: 5,
        tabs: Some(tabs),
        ..
    } = &calls[0]
    else {
        panic!("{calls:?}")
    };
    assert_eq!(tabs[0].text.as_deref(), Some("new0"));
    assert_eq!(tabs[1].text.as_deref(), Some("new1"));
    assert_eq!(m.views[0].tabs[0].text.as_deref(), Some("new0"));
    assert_eq!(m.views[0].tabs[1].text.as_deref(), Some("new1"));
}

#[test]
fn the_add_menus_note_is_an_empty_unlinked_view_at_the_selected_chat() {
    let m = model();
    let calls = note_view(&m, Some(2)).unwrap();
    let [
        Call::ViewCreate {
            project_id: 1,
            node_id: Some(2),
            linked_id: None,
            tabs,
            ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?}")
    };
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].kind, ViewKind::Note);
    assert_eq!(tabs[0].text.as_deref(), Some(""));
    assert!(note_view(&m, None).is_err(), "a View belongs to a chat");
}

/// The composer `+` menu's New note: the same empty note, made at the selected message and
/// linked to the head of the window it was made in (R-B4: as `toggle_link` links).
#[test]
fn the_plus_menus_note_is_an_empty_view_linked_to_its_chat() {
    let m = model();
    let calls = linked_note_view(&m, Some(2), Some(1)).unwrap();
    let [
        Call::ViewCreate {
            node_id: Some(2),
            linked_id: Some(1),
            tabs,
            ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?}")
    };
    assert_eq!(
        (tabs[0].kind, tabs[0].text.as_deref()),
        (ViewKind::Note, Some(""))
    );
    assert!(linked_note_view(&m, None, Some(1)).is_err());
}

#[test]
fn progress_tab_merges_plan_and_own_items_and_names_itself_done_of_total() {
    use clerse_protocol::{PlanTask, TaskStatus};
    let mut m = model();
    let tab = ViewTab {
        kind: ViewKind::Progress,
        title: "progress".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some(String::new()),
        media_type: None,
        data: None,
    };
    let v = view(7, ViewState::Open, vec![tab.clone()]);
    m.apply(Event::ViewUpdated { view: v.clone() });
    // Empty: plain "progress" and empty lists.
    assert_eq!(progress_title(&m, &v, &tab), "progress");
    assert_eq!(
        progress_body(&m, &v, &tab),
        Body::Progress {
            plan: vec![],
            mine: vec![]
        }
    );
    m.projects.push(clerse_protocol::Project {
        id: 1,
        path: "/w".into(),
        name: "w".into(),
        created_at: 0,
        collection_id: 0,
        state: clerse_protocol::ItemState::Active,
        restored_at: None,
    });
    // Add Claude's plan (1 done, 1 doing, 1 todo) + 2 own items (1 done, 1 todo).
    m.apply(Event::PlanUpdated {
        node_id: 2,
        tasks: vec![
            PlanTask {
                id: "1".into(),
                subject: "Read spec".into(),
                description: String::new(),
                active_form: None,
                status: TaskStatus::Completed,
            },
            PlanTask {
                id: "2".into(),
                subject: "Wire UI".into(),
                description: String::new(),
                active_form: Some("Wiring UI".into()),
                status: TaskStatus::InProgress,
            },
            PlanTask {
                id: "3".into(),
                subject: "Run gate".into(),
                description: String::new(),
                active_form: None,
                status: TaskStatus::Pending,
            },
        ],
    });
    let mut tab2 = tab;
    tab2.text = Some("- [x] Check shots\n- [ ] Update map\n".into());
    let v2 = view(7, ViewState::Open, vec![tab2.clone()]);
    m.apply(Event::ViewUpdated { view: v2.clone() });
    let Body::Progress { plan, mine } = progress_body(&m, &v2, &tab2) else {
        panic!("expected Body::Progress")
    };
    assert_eq!(plan.len(), 3);
    assert_eq!(plan[0].text, "Read spec");
    assert_eq!(plan[1].text, "Wire UI");
    assert_eq!(plan[2].text, "Run gate");
    assert_eq!(
        mine,
        vec![("Check shots".into(), true), ("Update map".into(), false)]
    );
    assert_eq!(progress_title(&m, &v2, &tab2), "progress 2/5");
    // Derived View tab carries the live n/total title.
    let d = crate::derive::derive(&m, &crate::derive::UiState::default(), 0);
    let win = d
        .scene
        .windows
        .iter()
        .find(|w| w.id == view_win(7))
        .expect("progress View window");
    assert_eq!(win.tabs[0].title, "progress 2/5");
}

#[test]
fn add_item_trims_drops_control_chars_and_ignores_blank() {
    let mut m = model();
    let tab = ViewTab {
        kind: ViewKind::Progress,
        title: "progress".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some(String::new()),
        media_type: None,
        data: None,
    };
    m.apply(Event::ViewUpdated {
        view: view(7, ViewState::Open, vec![tab]),
    });
    assert!(add_item(&m, 7, "").is_empty(), "empty ignored");
    assert!(add_item(&m, 7, "   \t\n\r  ").is_empty(), "blank ignored");
    let calls = add_item(&m, 7, "  ship\x07\nit\t  ");
    let [
        Call::ViewUpdate {
            tabs: Some(tabs), ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?}")
    };
    assert_eq!(tabs[0].text.as_deref(), Some("- [ ] shipit\n"));
}

#[test]
fn plan_card_hides_to_note_while_progress_tab_is_pinned_and_returns_when_closed() {
    use clerse_protocol::{PlanTask, TaskStatus};
    let mut m = model();
    m.projects.push(clerse_protocol::Project {
        id: 1,
        path: "/w".into(),
        name: "w".into(),
        created_at: 0,
        collection_id: 0,
        state: clerse_protocol::ItemState::Active,
        restored_at: None,
    });
    // Give assistant node 2 a TaskCreate tool call + a plan.
    m.nodes[1].content.tools.push(ToolCall {
        id: "tk1".into(),
        name: "TaskCreate".into(),
        input: serde_json::json!({ "subject": "One" }),
        result: Some("ok".into()),
        ..Default::default()
    });
    m.apply(Event::PlanUpdated {
        node_id: 2,
        tasks: vec![
            PlanTask {
                id: "1".into(),
                subject: "One".into(),
                description: String::new(),
                active_form: None,
                status: TaskStatus::Completed,
            },
            PlanTask {
                id: "2".into(),
                subject: "Two".into(),
                description: String::new(),
                active_form: None,
                status: TaskStatus::Pending,
            },
        ],
    });
    let has_card = |m: &Model| {
        let d = crate::derive::derive(m, &crate::derive::UiState::default(), 0);
        d.scene.windows.iter().any(|w| match &w.body {
            Body::Thread { items, .. } => items
                .iter()
                .any(|i| matches!(i, crate::canvas::scene::Item::Plan(_))),
            _ => false,
        })
    };
    let has_note = |m: &Model| {
        let d = crate::derive::derive(m, &crate::derive::UiState::default(), 0);
        d.scene.windows.iter().any(|w| match &w.body {
            Body::Thread { items, .. } => items.iter().any(|i| {
                matches!(
                    i,
                    crate::canvas::scene::Item::PlanNote { done: 1, total: 2 }
                )
            }),
            _ => false,
        })
    };
    assert!(!plan_pinned(&m, 2));
    assert!(has_card(&m));
    let tab = ViewTab {
        kind: ViewKind::Progress,
        title: "progress".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some(String::new()),
        media_type: None,
        data: None,
    };
    // Pinning (Open or Minimised) hides the card and leaves the quiet note.
    m.apply(Event::ViewUpdated {
        view: view(7, ViewState::Open, vec![tab.clone()]),
    });
    assert!(plan_pinned(&m, 2));
    assert!(!has_card(&m));
    assert!(has_note(&m));
    m.apply(Event::ViewUpdated {
        view: view(7, ViewState::Minimised, vec![tab.clone()]),
    });
    assert!(plan_pinned(&m, 2));
    assert!(!has_card(&m));
    // Closing the View brings the plan card back.
    m.apply(Event::ViewUpdated {
        view: view(7, ViewState::Closed, vec![tab]),
    });
    assert!(!plan_pinned(&m, 2));
    assert!(has_card(&m));
}

/// R-C3: the same file picked again after it changed on disk: the new tab has the old one's
/// kind, path and title. Undo still puts the old bytes back, and redo the new ones.
#[test]
fn undoing_a_replace_with_the_same_file_puts_the_old_picture_back() {
    let dir = std::env::temp_dir().join(format!("clerse-same-image-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("mockup.png");
    std::fs::write(&file, [0x89u8, b'P', b'N', b'G', 9, 9]).unwrap();
    let mut m = model();
    let mut old = tab_of_kind(ViewKind::Image, None, Some("b2xk"));
    old.title = "mockup.png".into();
    old.path = Some(file.display().to_string());
    m.apply(Event::ViewUpdated {
        view: view_of(7, vec![old.clone()]),
    });
    let Ok(calls) = replace_image_tab(&mut m, 7, 0, &file) else {
        panic!("an image tab is replaced")
    };
    let Some(Call::ViewUpdate {
        tabs: Some(new), ..
    }) = calls.first().cloned()
    else {
        panic!("a tab-list update")
    };
    assert_ne!(new[0].data, old.data);
    m.apply(Event::ViewUpdated {
        view: view_of(7, new.clone()),
    });
    assert_eq!(m.undo(), vec![tabs_call(7, vec![old.clone()])]);
    m.apply(Event::ViewUpdated {
        view: view_of(7, vec![old]),
    });
    assert_eq!(m.redo(), vec![tabs_call(7, new)]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn replacing_an_image_is_one_undo_step_that_swaps_only_that_tab() {
    use base64::Engine;
    let dir = std::env::temp_dir().join(format!("clerse-replace-image-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("new.png");
    std::fs::write(&file, [0x89u8, b'P', b'N', b'G', 9, 9]).unwrap();
    let new_data =
        base64::engine::general_purpose::STANDARD.encode([0x89u8, b'P', b'N', b'G', 9, 9]);

    let mut m = model();
    let mut old = tab_of_kind(ViewKind::Image, None, Some("b2xk"));
    old.title = "old.png".into();
    let note = tab_of_kind(ViewKind::Note, Some("n"), None);
    m.apply(Event::ViewUpdated {
        view: view_of(7, vec![note.clone(), old.clone()]),
    });

    // The tab under the click moved: a note is not an image, and a missing tab is gone.
    assert!(replace_image_tab(&mut m, 7, 0, &file).is_err());
    assert!(replace_image_tab(&mut m, 7, 5, &file).is_err());
    assert!(m.undo().is_empty(), "a refused replace is no step");

    let Ok(calls) = replace_image_tab(&mut m, 7, 1, &file) else {
        panic!("an image tab is replaced")
    };
    let Some(Call::ViewUpdate {
        tabs: Some(tabs), ..
    }) = calls.first()
    else {
        panic!("a tab-list update")
    };
    assert_eq!(tabs[0], note);
    assert_eq!(tabs[1].data.as_deref(), Some(new_data.as_str()));
    // The daemon's event brings the new list in; undo and redo swap just that tab.
    m.apply(Event::ViewUpdated {
        view: view_of(7, tabs.clone()),
    });
    assert_eq!(
        m.undo(),
        vec![tabs_call(7, vec![note.clone(), old.clone()])]
    );
    let back = vec![note, tabs[1].clone()];
    m.apply(Event::ViewUpdated {
        view: view_of(7, vec![tabs[0].clone(), old]),
    });
    assert_eq!(m.redo(), vec![tabs_call(7, back)]);
    std::fs::remove_dir_all(&dir).ok();
}
