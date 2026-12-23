use super::*;

#[gpui::test]
fn a_viewers_minus_shrinks_it_to_its_tab_and_its_tab_or_plus_restores_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_viewer(cx);
    let id = crate::derive::pinned_win(0);
    let before = rect_of(&wb, cx, id);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.pan.x = 400. - before.x * t.camera.zoom;
    });
    draw(cx);
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    let b = cx
        .debug_bounds(Box::leak(format!("win-{id}").into_boxed_str()))
        .unwrap();
    let min_btn = Box::leak(format!("win-min-frame-{id}").into_boxed_str());
    click_on(cx, min_btn);
    let folded = rect_of(&wb, cx, id);
    let is_folded = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            t.scene.windows.iter().find(|w| w.id == id).unwrap().folded
        })
    };
    assert!(is_folded(cx));
    assert_eq!((folded.x, folded.y), (before.x, before.y));
    assert_eq!(
        (folded.w, folded.h),
        (
            clerse_theme::tokens::MIN_VIEW_W,
            clerse_theme::tokens::FOLD_TAB
        )
    );
    click(cx, b.origin + point(px(20. * zoom), px(8. * zoom)));
    assert!(!is_folded(cx));
    assert_eq!(rect_of(&wb, cx, id), before);
    click_on(cx, min_btn);
    assert!(is_folded(cx));
    draw(cx);
    assert!(cx.debug_bounds("min-close").is_none());
    let plus = cx
        .debug_bounds("min-restore")
        .expect("restore drawn")
        .center();
    click(cx, plus);
    assert!(!is_folded(cx));
}

#[gpui::test]
fn a_lit_card_dips_its_content_and_comes_in_again(cx: &mut TestAppContext) {
    if clerse_theme::motion::disabled() {
        return;
    }
    use clerse_theme::motion::{Entry, FLASH_MS, FLASH_TOOL_MS};
    let (wb, cx) = open_with_viewer(cx);
    let card = wb.read_with(cx, |t, _| t.windows[&crate::derive::pinned_win(0)].clone());
    let now = clerse_theme::components::now_ms;
    card.update(cx, |c, cx| {
        c.stand();
        c.light(FLASH_MS);
        assert_eq!(c.body_in(now()), 1., "asked for in a list");
        let at = now();
        c.light(FLASH_TOOL_MS);
        assert!(c.body_in(at) < 0.1);
        assert_eq!(c.body_in(at + 1000.), 1.);
        cx.notify();
    });
    let lit = now();
    while card.read_with(cx, |c, _| c.lit_strength(now()) > 0.) {
        cx.next_frame();
    }
    cx.next_frame();
    let (_, entry, since) = card.read_with(cx, |c, _| c.entered).unwrap();
    assert_eq!(entry, Entry::Card);
    assert!(since > lit, "after the light, not before it");
}

#[gpui::test]
fn a_minimised_card_leaves_and_the_views_list_brings_it_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_views(cx);
    let has = |cx: &mut VisualTestContext, v| {
        wb.read_with(cx, |t, _| {
            let w = crate::viewer::view_win(v);
            t.scene.windows.iter().any(|x| x.id == w)
        })
    };
    assert!(has(cx, 1) && has(cx, 2));
    let mut v = a_view(1, tool_item(&wb, cx, 0));
    v.state = clerse_protocol::ViewState::Minimised;
    view_answer(&wb, cx, v);
    assert!(
        !has(cx, 1),
        "the minimised card is not drawn, folded or not"
    );
    assert!(has(cx, 2), "its neighbour stays");
    sent(&wb, cx);
    cx.simulate_keystrokes("a");
    draw(cx);
    click_on(cx, "views-row-0");
    let calls = sent(&wb, cx);
    assert!(
        matches!(
            &calls[..],
            [Call::ViewUpdate {
                view_id: 1,
                state: Some(clerse_protocol::ViewState::Open),
                ..
            }]
        ),
        "{calls:?}"
    );
    let window = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            (t.scene.sections.iter()).any(|s| s.tiled.as_ref().is_some_and(|t| !t.views.is_empty()))
        })
    };
    assert!(window(cx), "card 2 keeps the window");
    let mut v = a_view(2, tool_item(&wb, cx, 1));
    v.state = clerse_protocol::ViewState::Minimised;
    view_answer(&wb, cx, v);
    assert!(!window(cx), "no card left: no Views window");
}

#[gpui::test]
fn a_double_click_on_a_cards_head_fills_the_views_window_and_back(cx: &mut TestAppContext) {
    use super::windows::head_of;
    let (wb, cx) = open_with_views(cx);
    let (a, b) = (crate::viewer::view_win(1), crate::viewer::view_win(2));
    let (ra, rb) = (rect_of(&wb, cx, a), rect_of(&wb, cx, b));
    let room = wb.read_with(cx, |t, _| {
        let s = t
            .scene
            .sections
            .iter()
            .find_map(|s| s.tiled.as_ref()?.views.first().cloned());
        crate::viewer::panel::room(s.unwrap().frame)
    });
    let dbl = |cx: &mut VisualTestContext, at: Point<Pixels>| {
        double_click(cx, at);
        draw(cx);
    };
    let head = head_of(cx, a);
    dbl(cx, point(head.right() - px(6.), head.center().y));
    assert_eq!(rect_of(&wb, cx, a), room, "it fills the window");
    let drawn = |cx: &mut VisualTestContext, id| {
        wb.read_with(cx, |t, _| t.scene.windows.iter().any(|w| w.id == id))
    };
    assert!(!drawn(cx, b), "its sibling hides under it");
    let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert_eq!(status, crate::views::drag::SAY_MAX);
    let head = head_of(cx, a);
    dbl(cx, point(head.right() - px(6.), head.center().y));
    assert_eq!(
        (rect_of(&wb, cx, a), rect_of(&wb, cx, b)),
        (ra, rb),
        "back in its tile"
    );
    let title = cx.debug_bounds("win-title").expect("a View title").center();
    dbl(cx, title);
    assert_eq!(rect_of(&wb, cx, a), ra, "no card fills the window");
    assert!(drawn(cx, b));
    let renaming = wb.read_with(cx, |t, _| t.renaming.is_some());
    assert!(renaming, "the title opened its rename field");
    sent(&wb, cx);
    cx.simulate_input("Spec notes");
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ViewUpdate { view_id: 2, item: Some(i), .. }] if i.title == "Spec notes"),
        "{calls:?}"
    );
}

#[gpui::test]
fn each_view_is_its_own_card_with_its_own_chat_link(cx: &mut TestAppContext) {
    use crate::canvas::scene::WinKind;
    let (wb, cx) = open_with_views(cx);
    wb.read_with(cx, |t, _| {
        let cards: Vec<_> = t
            .scene
            .windows
            .iter()
            .filter(|w| w.kind != WinKind::Thread)
            .map(|w| (w.id, w.kind, w.title.clone()))
            .collect();
        let (v1, v2) = (crate::viewer::view_win(1), crate::viewer::view_win(2));
        assert_eq!(
            cards,
            [
                (v1, WinKind::File, "a.rs".to_string()),
                (v2, WinKind::Terminal, "ls".to_string())
            ]
        );
        for v in [v1, v2] {
            let links = t.scene.links.iter().filter(|l| l.to_win == v).count();
            assert_eq!(links, 1, "one link to the tool's message");
        }
    });
    assert!(cx.debug_bounds("viewer-tabs-1").is_none(), "no tab strip");
}

#[gpui::test]
fn a_cards_x_closes_it_and_u_puts_it_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_views(cx);
    sent(&wb, cx);
    let win = crate::viewer::view_win(2);
    super::windows::stand_free(&wb, cx, win, 900., 140.);
    sent(&wb, cx);
    let at = rect_of(&wb, cx, win);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.pan.x = 400. - at.x * t.camera.zoom;
    });
    click_on(
        cx,
        Box::leak(format!("win-close-frame-{win}").into_boxed_str()),
    );
    let calls = sent(&wb, cx);
    assert!(
        matches!(
            &calls[..],
            [Call::ViewUpdate {
                view_id: 2,
                state: Some(clerse_protocol::ViewState::Closed),
                ..
            }]
        ),
        "{calls:?}"
    );
    let mut closed = a_view(2, tool_item(&wb, cx, 1));
    closed.state = clerse_protocol::ViewState::Closed;
    view_answer(&wb, cx, closed);
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    assert!(
        matches!(
            &undo[..],
            [Call::ViewUpdate {
                view_id: 2,
                state: Some(clerse_protocol::ViewState::Open),
                ..
            }]
        ),
        "{undo:?}"
    );
}

/// `shift-p` on a reply: each file it used becomes a View, which the daemon keeps, one a press; when
/// all have one, it closes them. A closed one comes back with its name and what the file says by then.
#[gpui::test]
fn the_files_of_a_reply_are_pinned_as_views(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_view(cx);
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name).display().to_string();
    std::fs::write(path("a.rs"), "fn a() {}").unwrap();
    std::fs::write(path("b.rs"), "fn b() {}").unwrap();
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let n = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        let mut again = n.content.tools[0].clone();
        again.id = "c".into();
        n.content.tools.push(again);
        for (tool, name) in [(0, "a.rs"), (1, "b.rs"), (2, "a.rs")] {
            n.content.tools[tool].input = json!({ "file_path": path(name) });
        }
        let (&at, _) = l.node_of_item.iter().find(|(_, n)| **n == 2).unwrap();
        l.dirty = true;
        t.cursor = Some(at);
    });
    draw(cx);
    sent(&wb, cx);
    let mut press = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("shift-p");
        sent(wb, cx)
    };
    for (id, name, text) in [(5, "a.rs", "fn a() {}"), (6, "b.rs", "fn b() {}")] {
        let calls = press(&wb, cx);
        let [Call::ViewCreate { node_id, item, .. }] = &calls[..] else {
            panic!("{calls:?}")
        };
        assert_eq!(*node_id, Some(2));
        assert_eq!(item.path, Some(path(name)));
        assert_eq!(item.text.as_deref(), Some(text));
        let mut item = item.clone();
        if id == 5 {
            item.title = "Spec".into();
        }
        view_made(&wb, cx, &calls[0], a_view(id, item));
    }
    let calls = press(&wb, cx);
    let closed = |c: &Call| match c {
        Call::ViewUpdate { view_id, state, .. } => (*view_id, *state),
        _ => panic!("{c:?}"),
    };
    let shut = Some(clerse_protocol::ViewState::Closed);
    assert_eq!(
        calls.iter().map(closed).collect::<Vec<_>>(),
        [(5, shut), (6, shut)]
    );
    super::windows::answer_updates(&wb, cx, &calls);
    std::fs::write(path("a.rs"), "fn a2() {}").unwrap();
    let calls = press(&wb, cx);
    let [
        Call::ViewUpdate {
            view_id: 5,
            state: Some(clerse_protocol::ViewState::Open),
            item: Some(item),
            ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?}")
    };
    assert_eq!(
        (&*item.title, item.text.as_deref()),
        ("Spec", Some("fn a2() {}"))
    );
}

/// A file that cannot be read is said, and what is pinned stays.
#[gpui::test]
fn a_file_that_is_gone_is_not_pinned(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_view(cx);
    wb.update(cx, |t, _| {
        let l = t.live_ref().unwrap();
        let (&at, _) = l.node_of_item.iter().find(|(_, n)| **n == 2).unwrap();
        t.cursor = Some(at);
    });
    sent(&wb, cx);
    cx.simulate_keystrokes("shift-p");
    assert_eq!(sent(&wb, cx), []);
    let says = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert!(says.contains("a.rs"), "{says}");
}

#[gpui::test]
fn the_chain_is_shown_and_does_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_view(cx);
    let chat = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
    sent(&wb, cx);
    assert!(cx.debug_bounds("win-link").is_some(), "the chain is drawn");
    click_on(cx, "win-link");
    assert_eq!(
        sent(&wb, cx),
        vec![],
        "a click on an unlinked chain sends nothing"
    );
    let mut linked = a_view(1, tool_item(&wb, cx, 0));
    linked.linked_id = Some(chat as i64);
    view_answer(&wb, cx, linked);
    wb.read_with(cx, |t, _| {
        let v = crate::viewer::view_win(1);
        assert!(t.scene.windows.iter().any(|w| w.id == v && w.linked))
    });
    click_on(cx, "win-link");
    assert_eq!(sent(&wb, cx), vec![], "nor on a linked one");
}

#[gpui::test]
fn the_views_list_slides_a_cut_off_canvas_into_view(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let chat = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
    let r = rect_of(&wb, cx, chat);
    let rail = chrome::canvas_rect(0., 0.).x;
    wb.update(cx, |t, _| t.camera.pan.x = rail + 10. - r.x * t.camera.zoom);
    cx.simulate_keystrokes("a");
    draw(cx);
    let (pan, zoom) = wb.read_with(cx, |t, _| {
        let to = t.target_camera().snapped(t.last_canvas.unwrap());
        (to.pan.x, to.zoom)
    });
    let popup_left = pan + (r.x - 300. + 4.) * zoom;
    let gap = popup_left - rail;
    assert!((gap - 24. * zoom).abs() < 0.01, "{gap} at {zoom}");
}

#[gpui::test]
fn the_views_list_and_the_btw_history_take_turns_and_a_closed_list_fades_out(
    cx: &mut TestAppContext,
) {
    if clerse_theme::motion::disabled() {
        return;
    }
    let (wb, cx) = open_live(cx);
    let win = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
    wb.update_in(cx, |t, window, cx| t.toggle_btw_history(win, window, cx));
    assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.btw_mode().is_some()));
    cx.simulate_keystrokes("a");
    draw(cx);
    wb.read_with(cx, |t, _| {
        assert!(t.live_ref().unwrap().model.btw_mode().is_none());
        assert!(t.live_ref().unwrap().model.views_open());
    });
    wb.update_in(cx, |t, window, cx| t.toggle_btw_history(win, window, cx));
    draw(cx);
    assert!(!wb.read_with(cx, |t, _| t.live_ref().unwrap().model.views_open()));
    assert!(wb.read_with(cx, |t, _| t.views.is_drawn()), "closing");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    cx.run_until_parked();
    assert!(!wb.read_with(cx, |t, _| t.views.is_drawn()));
}

#[gpui::test]
fn a_left_popup_hangs_from_the_chat_under_its_tab(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_view(cx);
    cx.simulate_keystrokes("a");
    for _ in 0..60 {
        cx.next_frame();
    }
    let panel = cx.debug_bounds("views-panel").expect("the panel is drawn");
    let (r, at) = wb.read_with(cx, |t, _| {
        let of = |w: &&Win| Some(w.id) == t.scene.selected;
        let r = t.scene.windows.iter().find(of).unwrap().rect;
        (r, t.camera.world(panel.origin).1)
    });
    let tab = clerse_theme::tokens::TILE_TAB;
    let room = clerse_theme::components::LEFT_POPUP_ROOM.1;
    let top = r.y + tab + ((r.h - tab) * 0.1).round() - room;
    assert!((at - top).abs() < 1., "{at}, wanted {top}");
}

#[gpui::test]
fn the_views_panel_lists_a_closed_view_and_a_click_opens_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_view(cx);
    let mut closed = a_view(1, tool_item(&wb, cx, 0));
    closed.state = clerse_protocol::ViewState::Closed;
    view_answer(&wb, cx, closed);
    sent(&wb, cx);
    cx.simulate_keystrokes("a");
    draw(cx);
    let panel = cx.debug_bounds("views-panel").expect("the panel is drawn");
    assert!(
        cx.debug_bounds("views-tile").is_none(),
        "Tidy tiles, not the list"
    );
    let chat = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
    let chat_x = cx
        .debug_bounds(Box::leak(format!("win-{chat}").into_boxed_str()))
        .unwrap()
        .origin
        .x;
    assert!(
        panel.origin.x + panel.size.width <= chat_x + px(4.),
        "left of the chat, overlapping it by 4"
    );
    click_on(cx, "views-row-0");
    let calls = sent(&wb, cx);
    assert!(
        matches!(
            &calls[..],
            [Call::ViewUpdate {
                view_id: 1,
                state: Some(clerse_protocol::ViewState::Open),
                ..
            }]
        ),
        "{calls:?}"
    );
    click_on(cx, "views-close");
    wb.read_with(cx, |t, _| {
        assert!(!t.live_ref().unwrap().model.views_open())
    });
}

#[gpui::test]
fn g_in_the_views_panel_does_nothing_and_esc_closes_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_view(cx);
    let v = crate::viewer::view_win(1);
    let r = rect_of(&wb, cx, v);
    sent(&wb, cx);
    cx.simulate_keystrokes("a");
    draw(cx);
    assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.views_open()));
    cx.simulate_keystrokes("g");
    draw(cx);
    assert_eq!(rect_of(&wb, cx, v), r, "the View stays");
    let calls = sent(&wb, cx);
    assert!(
        !calls.iter().any(|c| matches!(c, Call::CanvasSet { .. })),
        "{calls:?}"
    );
    cx.simulate_keystrokes("escape");
    wb.read_with(cx, |t, _| {
        assert!(!t.live_ref().unwrap().model.views_open())
    });
}

#[gpui::test]
fn a_view_tiles_in_its_section_and_a_free_one_dropped_on_it_rejoins(cx: &mut TestAppContext) {
    use super::windows::{answer_updates, head_of};
    let (wb, cx) = open_with_view(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    draw(cx);
    let v = crate::viewer::view_win(1);
    let section = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let s = t.scene.sections.iter().find(|s| s.tiled.is_some()).unwrap();
            let w = t.scene.windows.iter().find(|w| w.id == v).unwrap();
            (s.rect, w.section == Some(s.id))
        })
    };
    let (f, tiled) = section(&wb, cx);
    let (c, r) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, v));
    assert!(tiled, "the View is a card in its chat's Views window");
    let inset = crate::viewer::panel::INSET;
    assert_eq!(r.x, c.x + c.w + crate::canvas::section::GAP as f32 + inset);
    assert_eq!(
        r.x + r.w,
        f.x + f.w - crate::canvas::section::PAD as f32 - inset
    );
    sent(&wb, cx);
    let m = Modifiers::default();
    let drag = |cx: &mut VisualTestContext, at: Point<Pixels>, by: Point<Pixels>| {
        cx.simulate_mouse_move(at, None, m);
        cx.simulate_mouse_down(at, MouseButton::Left, m);
        cx.simulate_mouse_move(at + by * 0.5, Some(MouseButton::Left), m);
        cx.simulate_mouse_move(at + by, Some(MouseButton::Left), m);
        cx.simulate_mouse_up(at + by, MouseButton::Left, m);
        cx.run_until_parked();
    };
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.zoom = 0.5;
        t.camera.pan.x = 40. - f.x * 0.5;
        t.camera.pan.y = 40. - f.y * 0.5;
    });
    draw(cx);
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    let down = f.y + f.h + 100. - r.y;
    let at = head_of(cx, v).center();
    drag(cx, at, point(px(0.), px(down * zoom)));
    let calls = sent(&wb, cx);
    let [
        Call::ViewUpdate {
            view_id: 1,
            place: Some(p),
            unlink: true,
            ..
        },
    ] = &calls[..]
    else {
        panic!("pulled out: {calls:?}")
    };
    assert!(p.w >= 420. && p.h >= 300., "{p:?}");
    let label = wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        m.undo
            .next(m.surface().unwrap(), true)
            .map(|e| e.label.clone())
    });
    assert_eq!(label.as_deref(), Some("pull View a.rs out"));
    answer_updates(&wb, cx, &calls);
    assert!(!section(&wb, cx).1, "it stands free");
    draw(cx);
    let loose = rect_of(&wb, cx, v);
    let head = head_of(cx, v);
    let at = point(head.right() - px(6.), head.center().y);
    double_click(cx, at);
    draw(cx);
    assert_eq!(rect_of(&wb, cx, v), loose);
    sent(&wb, cx);
    let (f, _) = section(&wb, cx);
    let zoom = 0.4;
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.zoom = zoom;
        t.camera.pan.x = 80. - f.x * zoom;
        t.camera.pan.y = 80. - f.y * zoom;
    });
    draw(cx);
    let free = rect_of(&wb, cx, v);
    let at = head_of(cx, v).center();
    let to = (f.x + 40. - free.x, f.y + 60. - free.y);
    drag(cx, at, point(px(to.0 * zoom), px(to.1 * zoom)));
    let calls = sent(&wb, cx);
    assert!(
        matches!(
            &calls[..],
            [
                Call::CanvasSet { .. },
                Call::ViewUpdate {
                    view_id: 1,
                    tile: true,
                    linked_id: Some(1),
                    ..
                }
            ]
        ),
        "{calls:?}"
    );
    let label = wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        m.undo
            .next(m.surface().unwrap(), true)
            .map(|e| e.label.clone())
    });
    assert_eq!(label.as_deref(), Some("tile View a.rs"));
    answer_updates(&wb, cx, &calls);
    assert!(section(&wb, cx).1, "it tiles again");
    assert_eq!(rect_of(&wb, cx, v), r);
}

fn drop_loose_card(
    cx: &mut TestAppContext,
    gone: bool,
) -> (Entity<Workbench>, &mut VisualTestContext, Vec<Call>) {
    let (wb, cx) = open_with_views(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let f = wb.read_with(cx, |t, _| {
        let tiled = t.scene.sections.iter().find(|s| s.tiled.is_some());
        tiled.unwrap().rect
    });
    let mut v = a_view(2, tool_item(&wb, cx, 1));
    v.place = Some(clerse_protocol::ViewPlace {
        x: f.x as f64,
        y: (f.y + f.h + 150.) as f64,
        w: 420.,
        h: 300.,
    });
    view_answer(&wb, cx, v.clone());
    if gone {
        v.node_id = Some(99);
        view_answer(&wb, cx, v);
    }
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 0.4;
        t.camera.pan = point(80. - f.x * 0.4, 80. - f.y * 0.4);
    });
    draw(cx);
    sent(&wb, cx);
    let at = super::windows::head_of(cx, crate::viewer::view_win(2)).center();
    let on = rect_of(&wb, cx, crate::viewer::view_win(1));
    let to = super::sections::screen(&wb, cx, (on.x + on.w / 2., on.y + on.h * 0.9));
    let m = Modifiers::default();
    cx.simulate_mouse_move(at, None, m);
    cx.simulate_mouse_down(at, MouseButton::Left, m);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
    cx.simulate_mouse_up(to, MouseButton::Left, m);
    super::sections::settle(&wb, cx);
    let calls = sent(&wb, cx);
    (wb, cx, calls)
}

fn tiles_view_2(calls: &[Call]) -> bool {
    (calls.iter()).any(|c| {
        matches!(
            c,
            Call::ViewUpdate {
                view_id: 2,
                tile: true,
                ..
            }
        )
    })
}

#[gpui::test]
fn a_loose_card_whose_message_is_gone_still_tiles(cx: &mut TestAppContext) {
    let (_wb, _cx, calls) = drop_loose_card(cx, true);
    assert!(tiles_view_2(&calls), "{calls:?}");
}

#[gpui::test]
fn a_loose_card_dropped_on_a_views_window_tiles_before_the_answer(cx: &mut TestAppContext) {
    let (wb, cx, calls) = drop_loose_card(cx, false);
    assert!(tiles_view_2(&calls), "{calls:?}");
    let (tiled, linked) = wb.read_with(cx, |t, _| {
        let w = (t.scene.windows.iter()).find(|w| w.id == crate::viewer::view_win(2));
        let v = (t.live_ref().unwrap().model.views.iter()).find(|v| v.id == 2);
        (w.unwrap().section.is_some(), v.unwrap().linked_id)
    });
    assert_eq!((tiled, linked), (true, Some(1)));
}

#[gpui::test]
fn the_views_window_minimises_with_undo_and_renames_from_its_tab(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_views(cx);
    let stored = |calls: &[Call]| -> Vec<(bool, String)> {
        (calls.iter())
            .filter_map(|c| match c {
                Call::CanvasSet { layout, .. } => layout.sections.iter().find(|s| s.root == 1),
                _ => None,
            })
            .map(|s| (s.windows[0].minimised, s.windows[0].name.clone()))
            .collect()
    };
    let win = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            t.scene
                .sections
                .iter()
                .find_map(|s| s.tiled.as_ref()?.views.first().cloned())
        })
    };
    sent(&wb, cx);
    let before = win(cx).unwrap();
    click_on(cx, "views-win-min");
    let calls = sent(&wb, cx);
    assert_eq!(stored(&calls), [(true, String::new())], "{calls:?}");
    let label = wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        m.undo
            .next(m.surface().unwrap(), true)
            .map(|e| e.label.clone())
    });
    assert_eq!(label.as_deref(), Some("minimise Views"));
    draw(cx);
    assert_eq!(win(cx), None, "gone at once");
    let card = crate::viewer::view_win(1);
    let drawn = wb.read_with(cx, |t, _| t.scene.windows.iter().any(|w| w.id == card));
    assert!(!drawn, "a minimised window draws no card");
    cx.simulate_keystrokes("escape u");
    cx.run_until_parked();
    assert_eq!(
        stored(&sent(&wb, cx)),
        [(false, String::new())],
        "u brings it back"
    );
    draw(cx);
    assert_eq!(win(cx).map(|w| w.frame), Some(before.frame));
    let tab = cx.debug_bounds("views-win-tab").expect("the tab").center();
    double_click(cx, tab);
    assert!(
        wb.read_with(cx, |t, _| t.renaming.is_some()),
        "the field opens"
    );
    sent(&wb, cx);
    cx.simulate_input("Refs");
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    assert_eq!(
        stored(&calls).last().map(|s| s.1.as_str()),
        Some("Refs"),
        "{calls:?}"
    );
}
