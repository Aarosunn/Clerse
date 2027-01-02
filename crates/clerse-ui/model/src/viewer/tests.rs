use super::note::{NOTE_NAME_MAX, note_text_call};
use super::*;
use crate::state::IdMap;
use clerse_protocol::{Event, NodeContent, NodeStatus, Role, ToolCall};
use serde_json::json;

fn fill_card(model: &mut Model, view: ViewId, path: &std::path::Path) -> Result<Vec<Call>, String> {
    card_takes_file(model, view)?;
    fill_card_with(model, view, file_item(path)?)
}

fn drop_on_card(
    model: &mut Model,
    view: ViewId,
    paths: &[std::path::PathBuf],
) -> Result<Vec<Call>, String> {
    card_takes_file(model, view)?;
    dropped_on_card(model, view, paths, file_item(&paths[0]))
}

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
        account_id: 1,
        claude_session_id: None,
        created_at: 0,
    };
    let call = |id: &str, name: &str, input| ToolCall {
        id: id.into(),
        name: name.into(),
        kind: crate::fixtures::kind_of(name),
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

fn view(id: ViewId, state: ViewState, item: ViewItem) -> View {
    View {
        id,
        project_id: 1,
        node_id: Some(2),
        linked_id: None,
        state,
        item,
        place: None,
        calls: vec![],
        plan: vec![],
        created_at: 0,
        updated_at: 0,
    }
}

fn read_here(look: docked::Look) -> Option<(ViewId, docked::Known)> {
    let no_line = crate::state::far_files::FarLine::default();
    futures::executor::block_on(look.read(&no_line))
}

#[test]
fn ids_round_trip_and_never_meet_node_ids() {
    assert_eq!(view_of_win(view_win(7)), Some(7));
    assert_eq!(view_of_win(7), None, "a node id");
    assert_eq!(view_of_win((1 << 62) | (2 << 16)), None);
}

#[test]
fn view_3_and_terminal_3_are_two_windows_on_the_canvas() {
    let [view, terminal] = [Card::View(3), Card::Terminal { terminal: 3 }].map(card_win);
    assert_eq!(view, view_win(3));
    assert_ne!(view, terminal);
    assert_eq!(view_of_win(terminal), None);
    assert_ne!(terminal, crate::canvas::views_window::window_id(0, 3));
}

#[test]
fn a_tool_click_makes_a_card_and_a_second_click_on_an_open_one_does_nothing() {
    let mut m = model();
    let calls = open_tool(&m, 2, 0);
    let [Call::ViewCreate { item, node_id, .. }] = &calls[..] else {
        panic!("{calls:?}")
    };
    assert_eq!(*node_id, Some(2));
    assert_eq!((item.kind, item.title.as_str()), (ViewKind::File, "a.rs"));
    assert_eq!(item.tool_use_id.as_deref(), Some("a"));
    assert!(open_tool(&m, 2, 2).is_empty(), "a Grep has no card");
    m.apply(Event::ViewUpdated {
        view: view(5, ViewState::Open, item.clone()),
    });
    assert!(open_tool(&m, 2, 0).is_empty(), "its card is already open");
    let calls = open_tool(&m, 2, 1);
    let [Call::ViewCreate { item: other, .. }] = &calls[..] else {
        panic!("{calls:?}")
    };
    assert_eq!(other.kind, ViewKind::Output);
    for gone in [ViewState::Minimised, ViewState::Closed] {
        m.apply(Event::ViewUpdated {
            view: view(5, gone, item.clone()),
        });
        assert_eq!(open_tool(&m, 2, 0), vec![state_call(5, ViewState::Open)]);
    }
}

#[test]
fn a_file_edited_twice_has_one_view_with_both_edits() {
    let mut m = model();
    let edit = |id: &str, old: &str, new: &str| ToolCall {
        id: id.into(),
        name: "Edit".into(),
        kind: clerse_protocol::ToolKind::Edit,
        input: json!({"file_path": "/w/a.rs", "old_string": old, "new_string": new}),
        result: Some("ok".into()),
        ..Default::default()
    };
    m.nodes[1].content.tools = vec![edit("a", "1", "2"), edit("b", "3", "4\n5")];
    let item = item_for_tool(&m.nodes[1], 1).unwrap();
    let Body::Unified { rows, .. } = item_window(&m, &item).2 else {
        panic!("a diff")
    };
    let text: Vec<_> = rows.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(text, ["1", "2", "3", "4", "5"]);
    m.apply(Event::ViewUpdated {
        view: view_of(5, item),
    });
    assert_eq!(
        (find_tool(&m, 2, 0), find_tool(&m, 2, 1)),
        (Some(5), Some(5))
    );
    assert!(open_tool(&m, 2, 0).is_empty(), "it is open");
}

fn with_a_card_of_its_own_text() -> Model {
    let mut m = model();
    let call = |id: &str, kind, path: &str| ToolCall {
        id: id.into(),
        kind,
        input: json!({ "file_path": path }),
        ..Default::default()
    };
    use clerse_protocol::ToolKind::{Edit, Read};
    m.nodes[1].content.tools = vec![
        call("a", Read, "/w/a.md"),
        call("b", Edit, "/w/a.md"),
        call("c", Read, "/w/b.md"),
        call("d", Read, "/w/a.md"),
    ];
    let mut item = item_for_tool(&m.nodes[1], 0).unwrap();
    (item.tool_use_id, item.text) = (None, Some("own".into()));
    m.apply(Event::ViewUpdated {
        view: view_of(5, item),
    });
    m
}

#[test]
fn a_card_that_holds_the_text_itself_is_found_from_every_read_of_its_file_in_that_reply() {
    let mut m = with_a_card_of_its_own_text();
    let found = |m: &Model| [0, 1, 2, 3].map(|t| find_tool(m, 2, t));
    assert_eq!(found(&m), [Some(5), None, None, Some(5)]);
    m.views[0].item.node_id = Some(4);
    assert_eq!(found(&m), [None; 4], "another reply made it");
}

#[test]
fn a_card_claude_made_is_no_pinned_file_when_it_holds_the_text_itself() {
    let mut m = with_a_card_of_its_own_text();
    let paths = ["/w/a.md".to_string()];
    assert!(matches!(plan_pin(&mut m, &paths, |_| true), Pin::Read(_)));
    m.views[0].item.node_id = None;
    let Pin::Done(calls) = plan_pin(&mut m, &paths, |_| true) else {
        panic!("a pinned one is closed")
    };
    assert_eq!(calls, [state_call(5, ViewState::Closed)]);
}

fn view_of(id: ViewId, item: ViewItem) -> View {
    view(id, ViewState::Open, item)
}

fn windows() -> IdMap<NodeId, WinId> {
    [(1, 1), (2, 1), (3, 3)].into_iter().collect()
}

#[test]
fn the_views_list_shows_the_views_made_in_the_window_in_any_state() {
    let mut m = model();
    let t = |n| item_for_tool(&m.nodes[1], n).unwrap();
    let (a, b) = (t(0), t(1));
    for (id, state, item) in [
        (5, ViewState::Open, a.clone()),
        (6, ViewState::Minimised, b),
        (7, ViewState::Hidden, a),
    ] {
        let mut v = view(id, state, item);
        v.node_id = Some(1);
        m.apply(Event::ViewUpdated { view: v });
    }
    let rows = collection(&m, &windows(), &[], 1);
    let got: Vec<_> = rows
        .iter()
        .map(|r| (r.view, r.name.as_str(), r.says()))
        .collect();
    assert_eq!(
        got,
        [
            (5, "a.rs", "open".into()),
            (6, "ls", "minimised".into()),
            (7, "a.rs", "hidden".into())
        ]
    );
    assert!(
        collection(&m, &windows(), &[], 99).is_empty(),
        "another window"
    );
}

#[test]
fn the_views_list_names_a_window_only_beside_another_of_views() {
    use crate::canvas::section::{Home, Open};
    let mut m = model();
    let item = item_for_tool(&m.nodes[1], 0).unwrap();
    m.apply(Event::ViewUpdated {
        view: view(5, ViewState::Open, item),
    });
    let home = Home::new((600., 500.), true);
    let place = |second: Card| {
        let mut layout = home.layout(1, (0., 0.));
        layout.windows = [(1, Card::View(5)), (2, second)]
            .map(|(id, card)| clerse_protocol::ViewsWindow {
                id,
                cards: vec![card],
                ..Default::default()
            })
            .to_vec();
        let section = Drawn {
            id: crate::canvas::layout::MAIN,
            layout,
            home,
            open: Open {
                views: vec![Card::View(5), second],
                ..Default::default()
            },
            views: vec![],
            flows: false,
            way: None,
        };
        collection(&m, &windows(), &[section], 1)[0].place.clone()
    };
    assert_eq!(place(Card::View(6)).as_deref(), Some("Views"));
    assert_eq!(place(Card::Terminal { terminal: 5 }), None);
}

#[test]
fn the_views_list_follows_where_a_view_was_made_not_its_link() {
    let mut m = model();
    let mut branch = m.nodes[0].clone();
    (branch.id, branch.parent_id) = (3, Some(2));
    m.apply(Event::NodeCreated { node: branch });
    let a = item_for_tool(&m.nodes[1], 0).unwrap();
    let mut put = |id, state, node, linked| {
        let mut v = view(id, state, a.clone());
        (v.node_id, v.linked_id) = (node, linked);
        m.apply(Event::ViewUpdated { view: v });
    };
    put(1, ViewState::Open, Some(2), Some(2));
    put(2, ViewState::Open, Some(2), None);
    put(3, ViewState::Closed, Some(2), None);
    put(4, ViewState::Open, Some(3), Some(3));
    put(5, ViewState::Closed, Some(3), None);
    put(6, ViewState::Open, None, None);
    let ids = |owner| -> Vec<_> {
        collection(&m, &windows(), &[], owner)
            .iter()
            .map(|r| r.view)
            .collect()
    };
    assert_eq!(ids(1), [1, 2, 3, 4, 5]);
    assert_eq!(ids(3), [4, 5]);
}

#[test]
fn progress_is_one_card_per_chat_with_own_items_in_its_text() {
    let mut m = model();
    let (calls, shown) = open_progress(&m, 2);
    assert_eq!(shown, None, "the card is known once the daemon made it");
    let Call::ViewCreate { item, .. } = &calls[0] else {
        panic!("{calls:?}")
    };
    m.apply(Event::ViewUpdated {
        view: view(7, ViewState::Minimised, item.clone()),
    });
    assert_eq!(
        open_progress(&m, 1),
        (vec![state_call(7, ViewState::Open)], Some(7)),
        "the chat's one progress card comes back"
    );
    let add = add_item(&mut m, 7, "write docs");
    let Call::ViewUpdate { item: Some(i), .. } = &add[0] else {
        panic!()
    };
    assert_eq!(i.text.as_deref(), Some("- [ ] write docs\n"));
    m.apply(Event::ViewUpdated {
        view: view(7, ViewState::Open, i.clone()),
    });
    let tick = toggle_item(&mut m, 7, 0);
    let Call::ViewUpdate { item: Some(i), .. } = &tick[0] else {
        panic!()
    };
    assert_eq!(
        own_items(i.text.as_deref().unwrap()),
        [("write docs".to_string(), true)]
    );
}

#[test]
fn a_picked_image_or_text_file_makes_an_image_or_file_item() {
    let dir = std::env::temp_dir().join(format!("clerse-viewer-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (png, txt) = (dir.join("shot.png"), dir.join("notes.md"));
    std::fs::write(&png, [0x89, b'P', b'N', b'G']).unwrap();
    std::fs::write(&txt, "# hi\n").unwrap();
    let i = file_item(&png).unwrap();
    assert_eq!((i.kind, i.title.as_str()), (ViewKind::Image, "shot.png"));
    assert_eq!(i.media_type.as_deref(), Some("image/png"));
    assert_eq!(i.data.as_deref(), Some("iVBORw=="));
    let f = file_item(&txt).unwrap();
    assert_eq!(
        (f.kind, f.text.as_deref()),
        (ViewKind::File, Some("# hi\n"))
    );
    assert_eq!(f.path, Some(txt.display().to_string()));
    assert!(file_item(&dir.join("missing")).is_err());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_file_fills_an_empty_card_and_an_image_card_only_takes_images() {
    let dir = std::env::temp_dir().join(format!("clerse-fill-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (png, txt) = (dir.join("a.png"), dir.join("b.rs"));
    std::fs::write(&png, [0x89, b'P', b'N', b'G']).unwrap();
    std::fs::write(&txt, "fn x() {}\n").unwrap();
    let mut m = model();
    let blank = |kind| ViewItem {
        title: "x".into(),
        ..item_of_kind(kind, None, None)
    };
    for (id, kind) in [
        (5, ViewKind::Image),
        (6, ViewKind::File),
        (7, ViewKind::Note),
    ] {
        m.apply(Event::ViewUpdated {
            view: view_of(id, blank(kind)),
        });
    }
    for path in [&png, &txt] {
        let calls = fill_card(&mut m, 6, path).unwrap();
        let [
            Call::ViewUpdate {
                view_id: 6,
                item: Some(i),
                ..
            },
        ] = &calls[..]
        else {
            panic!("{calls:?}")
        };
        assert_eq!(i.kind == ViewKind::Image, path == &png);
        assert_eq!(m.undo(), vec![item_call(6, blank(ViewKind::File))]);
    }
    m.status.clear();
    drop_on_card(&mut m, 6, std::slice::from_ref(&png)).unwrap();
    assert_eq!(m.status, "");
    let calls = drop_on_card(&mut m, 6, &[png.clone(), txt.clone()]).unwrap();
    let said = "a card holds one file: only a.png was taken";
    assert_eq!((calls.len(), m.status.as_str()), (1, said));
    m.on_response(&calls[0], Ok(serde_json::json!(null)));
    assert_eq!(m.status, said, "the answer leaves it there");
    m.undo();
    m.undo();
    assert_eq!(
        fill_card(&mut m, 5, &txt).unwrap_err(),
        "pick an image file"
    );
    assert!(fill_card(&mut m, 5, &png).is_ok());
    assert_eq!(
        fill_card(&mut m, 7, &png).unwrap_err(),
        "that card holds something else"
    );
    assert!(m.undo().len() == 1);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_file_card_is_numbered_code_in_its_languages_colours() {
    let mut item = item_of_kind(ViewKind::File, Some("fn a() {}\n\nlet b = 1;"), None);
    item.path = Some("/w/src/a.rs".into());
    let (kind, _, body) = item_window(&model(), &item);
    assert_eq!(kind, WinKind::File);
    assert_eq!(
        body,
        Body::Code {
            lines: ["fn a() {}", "", "let b = 1;"].map(String::from).into(),
            lang: CodeLang::Rust,
            first: 1,
            footer: None
        }
    );
    item.path = Some("/w/README.md".into());
    let Body::Code { lang, .. } = item_window(&model(), &item).2 else {
        panic!()
    };
    assert_eq!(lang, CodeLang::Markdown);
    item.path = None;
    item.title = "notes.txt".into();
    let Body::Code { lang, .. } = item_window(&model(), &item).2 else {
        panic!()
    };
    assert_eq!(lang, CodeLang::Plain);
}

#[test]
fn a_relative_path_is_live_only_in_a_workspace_whose_folder_is_known() {
    let mut m = model();
    let live = |m: &Model, path: &str| {
        let mut item = item_of_kind(ViewKind::File, None, None);
        item.path = Some(path.into());
        on_disk::live_file(m, &view(1, ViewState::Open, item))
    };
    m.projects.clear();
    assert_eq!(live(&m, "docs/a.md"), None);
    assert_eq!(live(&m, "/x/a.md"), Some("/x/a.md".into()));
    m.projects.push(clerse_protocol::Project {
        path: "/w".into(),
        id: 1,
        ..Default::default()
    });
    assert_eq!(live(&m, "docs/a.md"), Some("/w/docs/a.md".into()));
    assert_eq!(live(&m, "/x/a.md"), Some("/x/a.md".into()));
}

#[test]
fn a_docked_file_is_read_again_only_when_it_changed_and_no_other_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    std::fs::write(&path, "one").unwrap();
    let mut item = item_of_kind(ViewKind::File, Some("held"), None);
    item.path = Some(path.display().to_string());
    let mut m = model();
    let (mut docked, free) = (view_of(5, item.clone()), view_of(6, item));
    docked.linked_id = Some(1);
    m.views = vec![docked, free];
    let look = |m: &mut Model| {
        let looks = m.docked_files_to_read();
        let looked = looks.len();
        let reads: Vec<_> = looks.into_iter().filter_map(read_here).collect();
        (looked, reads.len(), m.docked_files_read(reads))
    };
    assert_eq!(look(&mut m), (1, 1, true));
    assert_eq!(look(&mut m), (1, 0, false), "it is as it was");
    std::fs::write(&path, "three").unwrap();
    assert_eq!(look(&mut m), (1, 1, true));
    m.views[0].linked_id = None;
    assert_eq!(look(&mut m), (0, 0, false));
    m.views[0].linked_id = Some(1);
    assert_eq!(look(&mut m), (1, 1, true), "docked again");
}

#[test]
fn closing_and_minimising_are_undoable() {
    let mut m = model();
    let a = item_for_tool(&m.nodes[1], 0).unwrap();
    m.apply(Event::ViewUpdated {
        view: view(5, ViewState::Open, a.clone()),
    });
    assert_eq!(
        set_state(&mut m, 5, ViewState::Minimised, "minimise view"),
        vec![state_call(5, ViewState::Minimised)]
    );
    assert_eq!(m.undo(), vec![state_call(5, ViewState::Open)]);
    assert_eq!(
        set_state(&mut m, 5, ViewState::Closed, "close view"),
        vec![state_call(5, ViewState::Closed)]
    );
    assert_eq!(m.undo(), vec![state_call(5, ViewState::Open)]);
    let mut v = view(5, ViewState::Open, a);
    v.linked_id = Some(2);
    m.apply(Event::ViewUpdated { view: v });
    let with = |state, linked_id, unlink| Call::ViewUpdate {
        view_id: 5,
        state: Some(state),
        item: None,
        linked_id,
        unlink,
        place: None,
        tile: false,
        seen: None,
    };
    assert_eq!(
        set_state(&mut m, 5, ViewState::Closed, "close view"),
        vec![with(ViewState::Closed, None, true)]
    );
    assert_eq!(m.undo(), vec![with(ViewState::Open, Some(2), false)]);
}

fn item_of_kind(kind: ViewKind, text: Option<&str>, data: Option<&str>) -> ViewItem {
    ViewItem {
        kind,
        title: "t".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: text.map(Into::into),
        media_type: data.map(|_| "image/png".into()),
        data: data.map(Into::into),
        versions: vec![],
        data_bytes: None,
    }
}

#[test]
fn an_image_card_draws_its_picture_from_the_bytes_it_holds() {
    use base64::Engine;
    let bytes = [0x89u8, b'P', b'N', b'G', 1, 2, 3];
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    let (_, _, body) = item_window(&model(), &item_of_kind(ViewKind::Image, None, Some(&data)));
    assert_eq!(
        body,
        Body::Image {
            name: "t".into(),
            media_type: "image/png".into(),
            bytes: bytes.to_vec().into()
        }
    );
    let (_, _, body) = item_window(&model(), &item_of_kind(ViewKind::Image, None, Some("%%%")));
    assert!(matches!(body, Body::Terminal { .. }), "{body:?}");
}

#[test]
fn image_bar_label_formats_dimensions_and_canvas_image_fixture_has_no_diff_badge() {
    let png = include_bytes!("../../../../../docs/artifact/preview/ref-t3code.png");
    let dims = image_dimensions(png).expect("PNG dimensions");
    assert!(dims.0 > 0 && dims.1 > 0);
    assert_eq!(
        image_bar_label("ref-t3code.png", Some(dims)),
        format!("ref-t3code.png · {}×{}", dims.0, dims.1)
    );
    assert_eq!(image_dimensions(b"not-an-image"), None);
    assert_eq!(image_bar_label("broken.png", None), "broken.png");

    use image::ImageFormat::{Gif, Jpeg, Png, WebP};
    for format in [Gif, Jpeg, Png, WebP] {
        let mut file = std::io::Cursor::new(vec![]);
        let picture = image::DynamicImage::new_rgb8(320, 240);
        picture.write_to(&mut file, format).unwrap();
        let mut bytes = file.into_inner();
        assert_eq!(image_dimensions(&bytes), Some((320, 240)), "{format:?}");
        bytes[0] = b'X';
        assert_eq!(image_dimensions(&bytes), None, "{format:?}");
    }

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
fn an_image_card_reuses_cached_decoded_bytes_across_derives() {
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
        home: None,
        rules_go: clerse_protocol::RulesGo::Repo,
    });
    m.apply(Event::ViewUpdated {
        view: view(
            7,
            ViewState::Open,
            item_of_kind(ViewKind::Image, None, Some(&d1)),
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
        "re-deriving an unchanged image card must reuse the same Arc<[u8]>"
    );

    m.views[0].item.data = Some(d2);
    let s3 = crate::derive::derive(&m, &ui, 2000).scene;
    let a3 = img_bytes(&s3);
    assert_eq!(ui.image_cache.decodes(), 2, "new content must decode once");
    assert!(
        !std::sync::Arc::ptr_eq(&a1, &a3),
        "changing image content must decode fresh bytes"
    );
    assert_eq!(&*a3, &b2);

    let moved = m.views[0].item.data.clone();
    m.views[0].item.data = moved;
    let a4 = img_bytes(&crate::derive::derive(&m, &ui, 3000).scene);
    assert_eq!(ui.image_cache.decodes(), 2, "moved content must not decode");
    assert!(std::sync::Arc::ptr_eq(&a3, &a4));

    let b3 = [0x89u8, b'P', b'N', b'G', 4, 5, 6];
    let d3 = base64::engine::general_purpose::STANDARD.encode(b3);
    let data = m.views[0].item.data.as_mut().unwrap();
    let at = data.as_ptr();
    data.clear();
    data.push_str(&d3);
    assert_eq!(m.views[0].item.data.as_ref().unwrap().as_ptr(), at);
    m.apply(Event::ViewUpdated {
        view: view(
            8,
            ViewState::Open,
            item_of_kind(ViewKind::Note, Some("x"), None),
        ),
    });
    let a5 = img_bytes(&crate::derive::derive(&m, &ui, 3500).scene);
    assert_eq!(&*a5, &b3, "the new content shows, not the cached bytes");
    m.apply(Event::ViewDeleted { view_id: 8 });

    assert_eq!(ui.image_cache.cached(), 1);
    m.views.clear();
    crate::derive::derive(&m, &ui, 4000);
    assert_eq!(ui.image_cache.cached(), 0, "an unshown image is evicted");
}

#[test]
fn a_card_keeps_its_lines_until_its_content_changes() {
    use std::sync::Arc;
    let mut m = model();
    m.projects.push(clerse_protocol::Project {
        id: 1,
        name: "p".into(),
        path: "/w".into(),
        state: clerse_protocol::ItemState::Active,
        collection_id: 0,
        created_at: 0,
        restored_at: None,
        home: None,
        rules_go: clerse_protocol::RulesGo::Repo,
    });
    let long = "a line of a file\n".repeat(5_000);
    m.nodes[1].content.tools[1].result = Some(long.clone());
    m.nodes[1].content.tools.push(ToolCall {
        id: "e".into(),
        name: "Edit".into(),
        kind: clerse_protocol::ToolKind::Edit,
        input: json!({"file_path": "/w/a.rs", "old_string": "1", "new_string": "2"}),
        result: Some("ok".into()),
        ..Default::default()
    });
    let output = item_for_tool(&m.nodes[1], 1).unwrap();
    let edit = item_for_tool(&m.nodes[1], 3).unwrap();
    let file = item_of_kind(ViewKind::File, Some(&long), None);
    for (id, item) in [(5, output), (6, edit), (7, file)] {
        m.apply(Event::ViewUpdated {
            view: view_of(id, item),
        });
    }
    let mut ui = crate::derive::UiState::default();
    let lines = |m: &Model, ui: &crate::derive::UiState, id: ViewId| -> (usize, String) {
        let scene = crate::derive::derive(m, ui, 0).scene;
        let w = scene.windows.iter().find(|w| w.id == view_win(id));
        match &w.expect("the card").body {
            Body::Terminal { lines, .. } | Body::Code { lines, .. } => {
                (Arc::as_ptr(lines).addr(), lines.last().unwrap().clone())
            }
            Body::Unified { rows, .. } => (rows.as_ptr().addr(), rows.last().unwrap().text.clone()),
            b => panic!("{b:?}"),
        }
    };
    let ids = [5, 6, 7];
    let before = ids.map(|id| lines(&m, &ui, id));
    ui.view_sel = Some(5);
    assert_eq!(ids.map(|id| lines(&m, &ui, id)), before, "the same lines");

    m.nodes[1].content.tools[1].result = Some("other".into());
    m.nodes[1].content.tools[3].input["new_string"] = json!("3");
    m.views.iter_mut().find(|v| v.id == 7).unwrap().item.text = Some("mine".into());
    let after = ids.map(|id| lines(&m, &ui, id).1);
    assert_eq!(after, ["other", "3", "mine"]);

    m.nodes[1].content.tools.clear();
    assert!(lines(&m, &ui, 5).1.starts_with("gone"));

    assert_eq!(ui.card_bodies.count(), 3);
    m.views.clear();
    crate::derive::derive(&m, &ui, 0);
    assert_eq!(ui.card_bodies.count(), 0, "a card that is gone is dropped");
}

#[test]
fn a_note_card_is_an_editor_holding_its_text() {
    for text in ["", "hi"] {
        let tab = item_of_kind(ViewKind::Note, Some(text), None);
        let (kind, _, body) = item_window(&model(), &tab);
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
    assert_eq!(note_name("a\tb\r"), "ab");
}

#[test]
fn editing_a_note_rewrites_its_text_and_name() {
    let mut m = model();
    let note = ViewItem {
        title: "note".into(),
        ..item_of_kind(ViewKind::Note, Some(""), None)
    };
    let file = item_of_kind(ViewKind::File, Some("f"), None);
    m.apply(Event::ViewUpdated {
        view: view_of(5, note),
    });
    m.apply(Event::ViewUpdated {
        view: view_of(6, file),
    });
    let Some(Call::ViewUpdate {
        view_id: 5,
        item: Some(item),
        ..
    }) = note_text_call(&m, 5, "retry idea\nmore")
    else {
        panic!("an item update")
    };
    assert_eq!(item.text.as_deref(), Some("retry idea\nmore"));
    assert_eq!(item.title, "retry idea");
    assert_eq!(note_text_call(&m, 6, "x"), None);
    assert_eq!(note_text_call(&m, 9, "x"), None);
}

#[test]
fn a_name_the_user_gave_a_note_stays_when_one_writes_in_it() {
    let long = "a first line that is longer than any name made from it may be";
    let after = |title: &str, was: &str, text: &str| {
        let item = ViewItem {
            title: title.into(),
            ..item_of_kind(ViewKind::Note, Some(was), None)
        };
        note_name_after(&item, text)
    };
    assert_eq!(after("Release", "", "buy milk"), "Release");
    assert_eq!(after("Release", "buy milk", "buy bread"), "Release");
    assert_eq!(after("Release", "buy milk", ""), "Release");
    for made in [
        note_name(long),
        note_title(long),
        crate::btw::words::pinned_name(long),
    ] {
        assert_eq!(after(&made, long, "buy bread"), "buy bread", "{made}");
    }
    assert_eq!(after("note", "", "buy bread"), "buy bread");
    assert_eq!(after("buy milk", "buy milk", ""), "note");
}

#[test]
fn note_saves_wait_for_a_quiet_moment_after_the_last_edit() {
    let mut s = NoteSaves::default();
    assert!(s.due(0).is_empty());
    s.edit(5, "a".into(), 1000);
    s.edit(5, "ab".into(), 1300);
    assert!(s.due(1700).is_empty(), "400 ms after the last edit");
    assert_eq!(s.due(1800), vec![5]);
    assert_eq!(s.take(5).as_deref(), Some("ab"));
    assert_eq!(s.take(5), None);
    assert!(s.due(9999).is_empty());
    assert_eq!(s.next_wait_ms(9999), None);
}

#[test]
fn a_save_that_is_tried_later_waits_and_gives_way_to_a_newer_edit() {
    let mut s = NoteSaves::default();
    s.try_later(5, "a".into(), 6000);
    assert_eq!(s.next_wait_ms(1000), Some(5000));
    assert_eq!(s.take_due(5999), vec![]);
    s.edit(5, "ab".into(), 5999);
    s.try_later(5, "a".into(), 11_000);
    assert_eq!(s.take_due(6499), vec![(5, "ab".into())]);
}

#[test]
fn note_saves_next_wait_and_applied_edits() {
    let mut s = NoteSaves::default();
    s.edit(5, "first".into(), 1000);
    s.edit(6, "second".into(), 1200);
    assert_eq!(s.next_wait_ms(1499), Some(1));
    assert_eq!(s.take_due(1500), vec![(5, "first".into())]);
    assert_eq!(s.next_wait_ms(1500), Some(200));

    let mut m = model();
    for id in [5, 6] {
        m.views.push(View {
            id,
            project_id: 1,
            node_id: Some(2),
            linked_id: Some(2),
            state: ViewState::Open,
            item: item_of_kind(ViewKind::Note, Some("old"), None),
            place: None,
            calls: vec![],
            plan: vec![],
            created_at: 0,
            updated_at: 0,
        });
    }
    let calls = apply_note_edits(&mut m, vec![(6, "new6".into()), (5, "new5".into())]);
    let ids: Vec<_> = calls
        .iter()
        .map(|c| match c {
            Call::ViewUpdate { view_id, .. } => *view_id,
            c => panic!("{c:?}"),
        })
        .collect();
    assert_eq!(ids, [5, 6], "one update per View, oldest first");
    assert_eq!(m.views[0].item.text.as_deref(), Some("new5"));
    assert_eq!(m.views[1].item.text.as_deref(), Some("new6"));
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
            item,
            ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?}")
    };
    assert_eq!(item.kind, ViewKind::Note);
    assert_eq!(item.text.as_deref(), Some(""));
    assert!(note_view(&m, None).is_err(), "a View belongs to a chat");
}

#[test]
fn the_plus_menus_note_is_an_empty_view_linked_to_its_chat() {
    let m = model();
    let calls = linked_note_view(&m, Some(2), Some(1)).unwrap();
    let [
        Call::ViewCreate {
            node_id: Some(2),
            linked_id: Some(1),
            item,
            ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?}")
    };
    assert_eq!(
        (item.kind, item.text.as_deref()),
        (ViewKind::Note, Some(""))
    );
    assert!(linked_note_view(&m, None, Some(1)).is_err());
}

fn progress_item() -> ViewItem {
    ViewItem {
        kind: ViewKind::Progress,
        title: "progress".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some(String::new()),
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    }
}

#[test]
fn a_progress_card_merges_plan_and_own_items_and_names_itself_done_of_total() {
    use clerse_protocol::{PlanTask, TaskStatus};
    let mut m = model();
    let tab = progress_item();
    let v = view(7, ViewState::Open, tab.clone());
    m.apply(Event::ViewUpdated { view: v.clone() });
    assert_eq!(progress_title(&m, &v), "progress");
    assert_eq!(
        progress_body(&m, &v),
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
        home: None,
        rules_go: clerse_protocol::RulesGo::Repo,
    });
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
    let v2 = view(7, ViewState::Open, tab2);
    m.apply(Event::ViewUpdated { view: v2.clone() });
    let Body::Progress { plan, mine } = progress_body(&m, &v2) else {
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
    assert_eq!(progress_title(&m, &v2), "progress 2/5");
    let d = crate::derive::derive(&m, &crate::derive::UiState::default(), 0);
    let win = d
        .scene
        .windows
        .iter()
        .find(|w| w.id == view_win(7))
        .expect("progress View window");
    assert_eq!(win.title, "progress 2/5");
}

#[test]
fn add_item_trims_drops_control_chars_and_ignores_blank() {
    let mut m = model();
    let tab = progress_item();
    m.apply(Event::ViewUpdated {
        view: view(7, ViewState::Open, tab),
    });
    assert!(add_item(&mut m, 7, "").is_empty(), "empty ignored");
    assert!(
        add_item(&mut m, 7, "   \t\n\r  ").is_empty(),
        "blank ignored"
    );
    let calls = add_item(&mut m, 7, "  ship\x07\nit\t  ");
    let [
        Call::ViewUpdate {
            item: Some(item), ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?}")
    };
    assert_eq!(item.text.as_deref(), Some("- [ ] shipit\n"));
}

#[test]
fn plan_card_hides_to_note_while_the_progress_card_is_pinned_and_returns_when_closed() {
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
        home: None,
        rules_go: clerse_protocol::RulesGo::Repo,
    });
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
            Body::Thread { items, .. } => items.iter().any(|i| i.plan_card().is_some()),
            _ => false,
        })
    };
    let has_note = |m: &Model| {
        let d = crate::derive::derive(m, &crate::derive::UiState::default(), 0);
        d.scene.windows.iter().any(|w| match &w.body {
            Body::Thread { items, .. } => items.iter().any(|i| i.plan_note() == Some((1, 2))),
            _ => false,
        })
    };
    assert!(!plan_pinned(&m, 2));
    assert!(has_card(&m));
    let tab = progress_item();
    m.apply(Event::ViewUpdated {
        view: view(7, ViewState::Open, tab.clone()),
    });
    assert!(plan_pinned(&m, 2));
    assert!(!has_card(&m));
    assert!(has_note(&m));
    m.apply(Event::ViewUpdated {
        view: view(7, ViewState::Minimised, tab.clone()),
    });
    assert!(plan_pinned(&m, 2));
    assert!(!has_card(&m));
    m.apply(Event::ViewUpdated {
        view: view(7, ViewState::Closed, tab),
    });
    assert!(!plan_pinned(&m, 2));
    assert!(has_card(&m));
}

#[test]
fn undoing_a_replace_with_the_same_file_puts_the_old_picture_back() {
    let dir = std::env::temp_dir().join(format!("clerse-same-image-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("mockup.png");
    std::fs::write(&file, [0x89u8, b'P', b'N', b'G', 9, 9]).unwrap();
    let mut m = model();
    let mut old = item_of_kind(ViewKind::Image, None, Some("b2xk"));
    old.title = "mockup.png".into();
    old.path = Some(file.display().to_string());
    m.apply(Event::ViewUpdated {
        view: view_of(7, old.clone()),
    });
    let Ok(calls) = fill_card(&mut m, 7, &file) else {
        panic!("an image card is replaced")
    };
    let Some(Call::ViewUpdate {
        item: Some(new), ..
    }) = calls.first().cloned()
    else {
        panic!("an item update")
    };
    assert_ne!(new.data, old.data);
    m.apply(Event::ViewUpdated {
        view: view_of(7, new.clone()),
    });
    assert_eq!(m.undo(), vec![item_call(7, old.clone())]);
    m.apply(Event::ViewUpdated {
        view: view_of(7, old),
    });
    assert_eq!(m.redo(), vec![item_call(7, new)]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn replacing_an_image_is_one_undo_step_and_only_an_image_card_takes_it() {
    use base64::Engine;
    let dir = std::env::temp_dir().join(format!("clerse-replace-image-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("new.png");
    std::fs::write(&file, [0x89u8, b'P', b'N', b'G', 9, 9]).unwrap();
    let new_data =
        base64::engine::general_purpose::STANDARD.encode([0x89u8, b'P', b'N', b'G', 9, 9]);

    let mut m = model();
    let mut old = item_of_kind(ViewKind::Image, None, Some("b2xk"));
    old.title = "old.png".into();
    let note = item_of_kind(ViewKind::Note, Some("n"), None);
    m.apply(Event::ViewUpdated {
        view: view_of(6, note),
    });
    m.apply(Event::ViewUpdated {
        view: view_of(7, old.clone()),
    });

    assert!(fill_card(&mut m, 6, &file).is_err());
    assert!(fill_card(&mut m, 5, &file).is_err());
    assert!(m.undo().is_empty(), "a refused replace is no step");

    let Ok(calls) = fill_card(&mut m, 7, &file) else {
        panic!("an image card is replaced")
    };
    let Some(Call::ViewUpdate {
        item: Some(new), ..
    }) = calls.first()
    else {
        panic!("an item update")
    };
    assert_eq!(new.data.as_deref(), Some(new_data.as_str()));
    m.apply(Event::ViewUpdated {
        view: view_of(7, new.clone()),
    });
    assert_eq!(m.undo(), vec![item_call(7, old.clone())]);
    m.apply(Event::ViewUpdated {
        view: view_of(7, old),
    });
    assert_eq!(m.redo(), vec![item_call(7, new.clone())]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_cards_place_and_link_move_together_in_one_undo_step() {
    let mut m = model();
    let mut v = view(
        4,
        ViewState::Open,
        item_of_kind(ViewKind::Note, Some(""), None),
    );
    v.linked_id = Some(1);
    m.apply(Event::ViewUpdated { view: v });
    let r = Rect {
        x: 50.,
        y: 60.,
        w: 200.,
        h: 100.,
    };
    let out = place::pulled_out(r);
    assert_eq!((out.x, out.y, out.w, out.h), (50., 60., 420., 300.));
    let calls = place::put(&mut m, 4, Some(out), 1, "pull View t out");
    let [
        Call::ViewUpdate {
            view_id: 4,
            place: Some(p),
            unlink: true,
            linked_id: None,
            tile: false,
            ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?}")
    };
    assert_eq!((p.x, p.y, p.w, p.h), (50., 60., 420., 300.));
    let surface = m.surface().unwrap();
    let e = m.undo.next(surface, true).unwrap();
    assert_eq!(e.label, "pull View t out");
    assert!(
        matches!(
            &e.undo[..],
            [Call::ViewUpdate {
                tile: true,
                linked_id: Some(1),
                ..
            }]
        ),
        "{:?}",
        e.undo
    );
    let mut v = m.views.iter().find(|v| v.id == 4).unwrap().clone();
    (v.place, v.linked_id) = (Some(*p), None);
    m.apply(Event::ViewUpdated { view: v });
    let calls = place::put(&mut m, 4, Some(Rect { x: 0., ..out }), 1, "move View t");
    assert!(
        matches!(
            &calls[..],
            [Call::ViewUpdate {
                place: Some(_),
                unlink: true,
                ..
            }]
        ),
        "{calls:?}"
    );
    assert_eq!(
        place::put(&mut m, 4, Some(out), 1, "move View t"),
        vec![],
        "already there"
    );
    let calls = place::put(&mut m, 4, None, 1, "tile View t");
    assert!(
        matches!(
            &calls[..],
            [Call::ViewUpdate {
                place: None,
                tile: true,
                linked_id: Some(1),
                ..
            }]
        ),
        "{calls:?}"
    );
    assert_eq!(place::put(&mut m, 99, None, 1, "x"), vec![], "no such View");
}

#[test]
fn a_free_view_is_460_wide_and_its_chats_height_kept_between_320_and_460() {
    assert_eq!(place::loose_size(200.), (460., 320.));
    assert_eq!(place::loose_size(400.), (460., 400.));
    assert_eq!(place::loose_size(900.), (460., 460.));
}

#[test]
fn linked_views_count_about_a_token_per_four_characters() {
    let mut m = model();
    let mut add = |id, text: &str, link| {
        let mut v = view(
            id,
            ViewState::Open,
            item_of_kind(ViewKind::Note, Some(text), None),
        );
        v.linked_id = link;
        m.apply(Event::ViewUpdated { view: v });
    };
    add(5, "abcdefgh", Some(1));
    add(6, "  ", Some(1));
    add(7, "abcd", Some(9));
    add(8, "abcd", None);
    assert_eq!(meter(&m, 1, 2), 2 + 12);
}

fn meter(m: &Model, head: NodeId, tip: NodeId) -> u64 {
    linked_tokens(m, |id| m.nodes.iter().find(|n| n.id == id), head, tip)
}

#[test]
fn a_linked_view_counts_until_the_chat_has_it_as_it_is() {
    let mut m = model();
    let mut v = view(
        5,
        ViewState::Open,
        item_of_kind(ViewKind::Note, Some("abcdefgh"), None),
    );
    v.linked_id = Some(1);
    m.apply(Event::ViewUpdated { view: v.clone() });
    assert_eq!(meter(&m, 1, 2), 14, "not sent yet");

    m.nodes[0].content.attachments = vec![AttachmentRef {
        id: 1,
        kind: clerse_protocol::AttachmentKind::Note,
        name: "t".into(),
        media_type: None,
        size: 8,
        view_id: Some(5),
    }];
    assert_eq!(meter(&m, 1, 2), 0, "sent");
    m.nodes[1].status = NodeStatus::Error;
    assert_eq!(meter(&m, 1, 2), 14, "its turn failed");
    m.nodes[1].status = NodeStatus::Done;

    let mut branch = m.nodes[0].clone();
    (branch.id, branch.parent_id) = (3, Some(2));
    branch.content.attachments.clear();
    branch.status = NodeStatus::Draft;
    m.apply(Event::NodeCreated { node: branch });
    assert_eq!(meter(&m, 3, 3), 0, "a branch from after it has it too");
    m.nodes[1].content.session_epoch = 1;
    m.nodes[0].content.session_epoch = 1;
    assert_eq!(meter(&m, 3, 3), 0, "also of a cleared chat");
    m.nodes[0].content.window_session_epoch = Some(2);
    assert_eq!(
        meter(&m, 1, 2),
        14,
        "cleared since: the new session has none"
    );
    m.nodes[0].content.window_session_epoch = Some(1);

    v.item.text = Some("abcdefghi".into());
    m.apply(Event::ViewUpdated { view: v.clone() });
    assert_eq!(meter(&m, 1, 2), 15, "edited");
    v.item.node_id = Some(2);
    m.apply(Event::ViewUpdated { view: v.clone() });
    assert_eq!(meter(&m, 1, 2), 0, "a reply of this session made it");
    v.item.node_id = None;
    v.linked_id = Some(3);
    m.apply(Event::ViewUpdated { view: v });
    assert_eq!(meter(&m, 1, 2), 0, "linked to the branch");
    assert_eq!(meter(&m, 3, 3), 15);

    let picture = [0u8; 100];
    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.encode(picture);
    let mut v = view(
        6,
        ViewState::Open,
        item_of_kind(ViewKind::Image, None, Some(&data)),
    );
    v.linked_id = Some(1);
    m.apply(Event::ViewUpdated { view: v });
    assert_eq!(meter(&m, 1, 2), 400);
    m.nodes[0].content.attachments[0].view_id = Some(6);
    m.nodes[0].content.attachments[0].size = 100;
    assert_eq!(meter(&m, 1, 2), 0, "a picture that was sent");
}

#[test]
fn a_linked_figure_counts_once_its_text_is_no_more_what_the_reply_says() {
    let mut m = model();
    m.nodes[1].content.text = "Here:\n```ui\nabcdefgh\n```".into();
    let figure = item_of_kind(ViewKind::Figure, Some("abcdefgh"), None);
    let mut v = view(5, ViewState::Open, figure);
    (v.linked_id, v.item.node_id) = (Some(1), Some(2));
    m.apply(Event::ViewUpdated { view: v.clone() });
    assert_eq!(meter(&m, 1, 2), 0, "the reply holds it");
    v.item.text = Some("abcdefghi".into());
    m.apply(Event::ViewUpdated { view: v });
    assert_eq!(meter(&m, 1, 2), 15);
    m.nodes[0].content.attachments = vec![AttachmentRef {
        id: 1,
        kind: clerse_protocol::AttachmentKind::Note,
        name: "The figure".into(),
        media_type: None,
        size: 9,
        view_id: Some(5),
    }];
    assert_eq!(meter(&m, 1, 2), 0, "a side question brought it");
}

#[test]
fn a_file_docked_in_the_chat_that_read_it_counts_once_its_text_was_changed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    let mut m = model();
    let read = &mut m.nodes[1].content.tools[0];
    read.input = json!({"file_path": path});
    (read.result, read.has_more) = (Some("1\tabcd".into()), true);
    let mut v = view_of(5, item_for_tool(&m.nodes[1], 0).unwrap());
    v.linked_id = Some(1);
    m.apply(Event::ViewUpdated { view: v.clone() });
    let shows = |m: &mut Model, text: &str| {
        std::fs::write(&path, text).unwrap();
        let looks = m.docked_files_to_read().into_iter();
        let reads = looks.filter_map(read_here).collect();
        m.docked_files_read(reads);
    };
    let ask = Call::ToolOutput {
        node_id: 2,
        tool_use_id: "a".into(),
    };
    assert_eq!(m.outputs_shown(&[]), std::slice::from_ref(&ask));
    m.on_response(&ask, Ok(json!({"text": "1\tabcd\n2\tefg"})));
    shows(&mut m, "abcd\nefg");
    assert_eq!(meter(&m, 1, 2), 0, "the reply read it");
    shows(&mut m, "abcd\nefgh");
    assert_eq!(meter(&m, 1, 2), 15, "changed behind the first part");

    (v.item.text, v.item.tool_use_id) = (Some("abcd\nefgh".into()), None);
    m.apply(Event::ViewUpdated { view: v });
    assert_eq!(meter(&m, 1, 2), 15, "stored, but not sent");
    let copy = |size| AttachmentRef {
        id: 1,
        kind: clerse_protocol::AttachmentKind::File,
        name: "a.md".into(),
        media_type: None,
        size,
        view_id: Some(5),
    };
    m.nodes[0].content.attachments = vec![copy(9)];
    assert_eq!(meter(&m, 1, 2), 15, "sent before the reply read it");

    let mut next = [m.nodes[0].clone(), m.nodes[1].clone()];
    (next[0].id, next[0].parent_id) = (3, Some(2));
    (next[1].id, next[1].parent_id) = (4, Some(3));
    for node in next {
        m.apply(Event::NodeCreated { node });
    }
    assert_eq!(meter(&m, 1, 4), 0, "sent");
    shows(&mut m, "abcd\nefg");
    assert_eq!(meter(&m, 1, 4), 14, "changed back");
}

#[test]
fn a_card_keeps_its_content_when_its_branch_is_deleted() {
    let mut m = model();
    let edit = |id: &str, old: &str, new: &str| ToolCall {
        id: id.into(),
        name: "Edit".into(),
        kind: clerse_protocol::ToolKind::Edit,
        input: json!({"file_path": "/w/a.rs", "old_string": old, "new_string": new}),
        result: Some(format!("the result of {id}")),
        ..Default::default()
    };
    m.nodes[1].content.tools = vec![edit("a", "1", "2"), edit("second", "3", "4")];
    let mut v = view_of(5, item_for_tool(&m.nodes[1], 1).unwrap());
    let cache = ImageCache::default();
    let (before, tokens) = (view_window(&m, &v, &cache), view_tokens(&m, &v));
    v.calls = m.nodes[1].content.tools.clone();
    m.apply(Event::NodeDeleted { node_id: 2 });
    assert!(tool_of(&m, &v.item).is_none());
    assert_eq!(view_window(&m, &v, &cache), before);
    assert_eq!(view_tokens(&m, &v), tokens);
}

fn step(id: &str, status: &str) -> serde_json::Value {
    json!({"id": id, "subject": format!("step {id}"), "status": status})
}

fn with_plan(v: &View, plan: &[serde_json::Value]) -> View {
    let mut v = json!(v);
    v["plan"] = json!(plan);
    serde_json::from_value(v).unwrap()
}

fn chat_with_a_plan(steps: &[serde_json::Value]) -> Model {
    let mut m = model();
    m.nodes[1].content.tools.push(ToolCall {
        name: "TaskCreate".into(),
        ..Default::default()
    });
    let tasks = json!({"event": "plan_updated", "node_id": 2, "tasks": steps});
    m.apply(serde_json::from_value(tasks).unwrap());
    m
}

fn card_shows(m: &Model) -> (Body, String) {
    (
        progress_body(m, &m.views[0]),
        progress_title(m, &m.views[0]),
    )
}

#[test]
fn a_progress_card_keeps_its_steps_when_its_chat_is_hidden() {
    let steps = [step("1", "completed"), step("2", "in_progress")];
    let mut m = chat_with_a_plan(&steps);
    let mut v = view(7, ViewState::Open, progress_item());
    v.item.text = Some("- [ ] mine\n".into());
    m.apply(Event::ViewUpdated { view: v.clone() });
    let before = card_shows(&m);
    assert_eq!(before.1, "progress 1/3");
    let told = with_plan(&v, &steps);
    m.apply(Event::ViewUpdated { view: told });
    assert_eq!(card_shows(&m), before, "told before its chat goes");
    m.apply(Event::NodeDeleted { node_id: 1 });
    assert_eq!(card_shows(&m), before);
    let tick = toggle_item(&mut m, 7, 0);
    v.item.text = Some("- [x] mine\n".into());
    assert_eq!(tick, [item_call(7, v.item)]);
    assert_eq!(card_shows(&m).1, "progress 2/3");
}

#[test]
fn a_new_branch_without_a_reply_leaves_the_progress_card_as_it_is() {
    let steps = [step("1", "completed"), step("2", "in_progress")];
    let mut m = chat_with_a_plan(&steps);
    let view = view(7, ViewState::Open, progress_item());
    m.apply(Event::ViewUpdated { view });
    let before = card_shows(&m);
    assert_eq!(before.1, "progress 1/2");
    for (id, parent) in [(8, 1), (9, 2)] {
        let mut node = m.nodes[0].clone();
        (node.id, node.parent_id) = (id, Some(parent));
        node.status = clerse_protocol::NodeStatus::Draft;
        m.apply(Event::NodeCreated { node });
        assert_eq!(card_shows(&m), before, "a branch at {parent}");
    }
    let list = Call::NodeList { project_id: 1 };
    let nodes = json!(m.nodes);
    m.plans.clear();
    let calls = m.on_response(&list, Ok(nodes));
    assert!(calls.contains(&Call::PlanGet { node_id: 2 }), "{calls:?}");
    m.on_response(&Call::PlanGet { node_id: 2 }, Ok(json!(steps)));
    assert_eq!(card_shows(&m), before, "after a restart");
}

#[test]
fn a_progress_card_handed_to_another_chat_is_not_the_card_of_that_chat() {
    let mut m = chat_with_a_plan(&[step("1", "completed")]);
    let mut handed = view(7, ViewState::Open, progress_item());
    handed.item.node_id = Some(90);
    let old = [step("1", "pending"), step("2", "pending")];
    for (plan, title) in [(&old[..], "progress 0/2"), (&[], "progress")] {
        let view = with_plan(&handed, plan);
        m.apply(Event::ViewUpdated { view });
        assert_eq!(card_shows(&m).1, title);
    }
    assert!(!plan_pinned(&m, 2));
    let (calls, shown) = open_progress(&m, 2);
    assert_eq!(calls, [create_call(1, 2, None, progress_item())]);
    assert_eq!(shown, None);

    let own = view(8, ViewState::Open, progress_item());
    m.apply(Event::ViewUpdated { view: own });
    assert!(plan_pinned(&m, 2));
    assert_eq!(open_progress(&m, 2), (vec![], Some(8)));
}

#[test]
fn a_branch_that_comes_back_brings_its_steps_to_the_card_of_its_parent() {
    let steps = [step("1", "completed"), step("2", "pending")];
    let mut m = chat_with_a_plan(&steps);
    let mut on_the_parent = view(7, ViewState::Open, progress_item());
    on_the_parent.node_id = Some(1);
    let view = on_the_parent;
    m.apply(Event::ViewUpdated { view });
    let before = card_shows(&m);
    assert_eq!(before.1, "progress 1/2");
    let reply = m.nodes[1].clone();
    m.apply(Event::NodeDeleted { node_id: 2 });
    assert_eq!(card_shows(&m).1, "progress");
    m.apply(Event::NodeCreated { node: reply });
    let told = json!({"event": "plan_updated", "node_id": 2, "tasks": steps});
    m.apply(serde_json::from_value(told).unwrap());
    assert_eq!(card_shows(&m), before);
}

#[test]
fn a_card_that_crosses_is_linked_to_the_chat_it_stands_in() {
    let mut m = model();
    let mut v = view(
        4,
        ViewState::Open,
        item_of_kind(ViewKind::Note, Some(""), None),
    );
    let place = place::place_of(Rect {
        x: 5.,
        y: 6.,
        w: 420.,
        h: 300.,
    });
    for (link, loose) in [(Some(1), None), (None, None), (None, Some(place))] {
        (v.linked_id, v.place) = (link, loose);
        m.apply(Event::ViewUpdated { view: v.clone() });
        let (undo, redo) = place::cross(&m, 4, 10).unwrap();
        let said = |c: &[Call]| match c {
            [
                Call::ViewUpdate {
                    linked_id,
                    unlink,
                    place,
                    tile,
                    ..
                },
            ] => (*linked_id, *unlink, *place, *tile),
            c => panic!("{c:?}"),
        };
        assert_eq!(said(&redo), (Some(10), false, None, true));
        assert_eq!(said(&undo), (link, link.is_none(), loose, loose.is_none()));
    }
}

#[gpui::test]
fn a_cards_tab_ends_before_its_buttons_and_keeps_a_short_name(cx: &mut gpui::TestAppContext) {
    use gpui::{IntoElement, ParentElement, Styled, div, px};
    struct Card(f32);
    impl gpui::Render for Card {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            let card = clerse_theme::components::window_frame(false, "input.rs")
                .viewer()
                .id("card")
                .on_head_down(|_, _, _| {})
                .on_tab_down(|_, _, _| {});
            div().w(px(self.0)).h(px(200.)).child(card)
        }
    }
    for (card, tab) in [(400., 315.), (167., 109.)] {
        let (_, cx) = cx.add_window_view(|_, _| Card(card));
        cx.run_until_parked();
        let at = cx.debug_bounds("win-tab-card").expect("the tab");
        assert_eq!(f32::from(at.size.width), tab, "in a card {card} wide");
    }
}
