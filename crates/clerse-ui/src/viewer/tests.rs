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
            media_type: "image/png".into(),
            bytes: bytes.to_vec().into()
        }
    );
    // Bytes that are not base64 say so instead of drawing nothing.
    let (_, _, body) = tab_window(&model(), &tab_of_kind(ViewKind::Image, None, Some("%%%")));
    assert!(matches!(body, Body::Terminal { .. }), "{body:?}");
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
