use super::*;

#[gpui::test]
fn a_viewers_minus_shrinks_it_to_its_tab_and_its_tab_or_plus_restores_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_viewer(cx);
    let id = crate::derive::pinned_win(0);
    let before = rect_of(&wb, cx, id);
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    let b = cx
        .debug_bounds(Box::leak(format!("win-{id}").into_boxed_str()))
        .unwrap();
    // The `-` sits 28.5 px in from the right edge, mid-tab (design px).
    click(
        cx,
        b.origin + point(b.size.width - px(28.5 * zoom), px(15.5 * zoom)),
    );
    let folded = rect_of(&wb, cx, id);
    let is_folded = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            t.scene.windows.iter().find(|w| w.id == id).unwrap().folded
        })
    };
    assert!(is_folded(cx));
    // Tour v3: just its tab (no full-width empty base).
    assert_eq!((folded.x, folded.y), (before.x, before.y));
    assert_eq!(
        (folded.w, folded.h),
        (
            clerse_theme::tokens::MIN_VIEW_W,
            clerse_theme::tokens::FOLD_TAB
        )
    );
    // Folded: a click on its tab restores the derived rect.
    click(cx, b.origin + point(px(20. * zoom), px(8. * zoom)));
    assert!(!is_folded(cx));
    assert_eq!(rect_of(&wb, cx, id), before);
    // Its + beside the tab restores it too (a pinned file has no close).
    click(
        cx,
        b.origin + point(b.size.width - px(28.5 * zoom), px(15.5 * zoom)),
    );
    assert!(is_folded(cx));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(cx.debug_bounds("min-close").is_none());
    let plus = cx
        .debug_bounds("min-restore")
        .expect("restore drawn")
        .center();
    click(cx, plus);
    assert!(!is_folded(cx));
}

/// Read mode: a View's chain links to the thread being read (the canvas scene is not
/// refreshed while reading, so "closest window" there is stale or missing).
#[gpui::test]
fn in_read_mode_a_views_chain_links_to_the_read_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_keystrokes("r");
    sent(&wb, cx);
    // Made after read mode began: not in the canvas scene.
    let tab = clerse_protocol::ViewTab {
        kind: clerse_protocol::ViewKind::Note,
        title: "n".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some("x".into()),
        media_type: None,
        data: None,
    };
    view_answer(&wb, cx, a_view(9, vec![tab]));
    wb.update(cx, |t, cx| t.toggle_link(crate::viewer::view_win(9), cx));
    let calls = sent(&wb, cx);
    assert!(
        matches!(
            &calls[..],
            [Call::ViewUpdate {
                view_id: 9,
                linked_id: Some(1),
                ..
            }]
        ),
        "{calls:?}"
    );
}

#[gpui::test]
fn a_minimised_view_is_its_tab_with_restore_and_close(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_tabs(cx);
    let tabs = vec![tool_tab(&wb, cx, 0), tool_tab(&wb, cx, 1)];
    let mut v = a_view(1, tabs);
    v.state = clerse_protocol::ViewState::Minimised;
    view_answer(&wb, cx, v);
    let r = rect_of(&wb, cx, crate::viewer::view_win(1));
    assert_eq!(
        (r.w, r.h),
        (
            clerse_theme::tokens::MIN_VIEW_W,
            clerse_theme::tokens::FOLD_TAB
        )
    );
    sent(&wb, cx);
    click_on(cx, "min-close");
    let calls = sent(&wb, cx);
    assert!(
        calls.iter().any(|c| matches!(
            c,
            Call::ViewUpdate {
                view_id: 1,
                state: Some(clerse_protocol::ViewState::Closed),
                ..
            }
        )),
        "{calls:?}"
    );
}

#[gpui::test]
fn a_view_draws_its_tabs_and_a_chip_shows_one(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_tabs(cx);
    let v = crate::viewer::view_win(1);
    let viewer = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let vs: Vec<_> = t
                .scene
                .windows
                .iter()
                .filter(|w| w.kind != crate::scene::WinKind::Thread)
                .collect();
            assert_eq!(vs.len(), 1, "one window, not two");
            let links: Vec<_> = t.scene.links.iter().filter(|l| l.to_win == v).collect();
            assert_eq!(links.len(), 2, "each tab keeps its chat link");
            (
                vs[0].kind,
                vs[0].tabs.iter().map(|t| t.active).collect::<Vec<_>>(),
            )
        })
    };
    use crate::scene::WinKind;
    assert_eq!(viewer(cx), (WinKind::File, vec![true, false]));
    let b = crate::viewer::tab_id(1, 1);
    click_on(cx, Box::leak(format!("viewer-tab-{b}").into_boxed_str()));
    assert_eq!(viewer(cx), (WinKind::Terminal, vec![false, true]));
}

/// V010 §4: a tab torn out onto bare canvas becomes a View of its own (placed where it was
/// dropped once the daemon made it); dropped onto another View it moves there, and a View
/// left empty is deleted. Rewritten from run 6's UI-only tab_home test: tabs are daemon data.
#[gpui::test]
fn a_tab_dragged_out_of_a_view_tears_off_and_dropped_on_one_moves_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_tabs(cx);
    sent(&wb, cx);
    let drag = |cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>| {
        let m = Modifiers::default();
        cx.simulate_mouse_move(from, None, m);
        cx.simulate_mouse_down(from, MouseButton::Left, m);
        cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
        cx.simulate_mouse_up(to, MouseButton::Left, m);
        cx.run_until_parked();
    };
    let b = crate::viewer::tab_id(1, 1);
    let from = cx
        .debug_bounds(Box::leak(format!("viewer-tab-{b}").into_boxed_str()))
        .unwrap()
        .center();
    let to = point(from.x - px(300.), from.y + px(250.));
    let (zoom, pan) = wb.read_with(cx, |t, _| (t.camera.zoom, t.camera.pan));
    drag(cx, from, to);
    let calls = sent(&wb, cx);
    let (ta, tb) = (tool_tab(&wb, cx, 0), tool_tab(&wb, cx, 1));
    assert!(
        matches!(&calls[..], [Call::ViewCreate { tabs, .. }, Call::ViewUpdate { view_id: 1, tabs: Some(rest), .. }]
            if *tabs == vec![tb.clone()] && *rest == vec![ta.clone()]),
        "{calls:?}"
    );
    // The daemon answers: View 2 holds b, View 1 keeps a; View 2 lands at the drop point.
    view_answer(&wb, cx, a_view(1, vec![ta.clone()]));
    view_answer(&wb, cx, a_view(2, vec![tb.clone()]));
    let r = rect_of(&wb, cx, crate::viewer::view_win(2));
    assert!(
        (r.x - ((f32::from(to.x) - pan.x) / zoom - 20.)).abs() < 0.01,
        "{r:?}"
    );
    assert!((r.y - ((f32::from(to.y) - pan.y) / zoom - 8.)).abs() < 0.01);
    let calls = sent(&wb, cx);
    assert!(matches!(&calls[..], [Call::CanvasSet { .. }]), "{calls:?}");
    // Drop View 2's tab onto View 1: it moves there and View 2 goes.
    let on_1 = cx
        .debug_bounds(Box::leak(
            format!("win-{}", crate::viewer::view_win(1)).into_boxed_str(),
        ))
        .unwrap()
        .center();
    wb.update(cx, |t, cx| {
        t.drop_tab(crate::viewer::tab_id(2, 0), on_1, cx)
    });
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ViewUpdate { view_id: 1, tabs: Some(t), .. }, Call::ViewDelete { view_id: 2 }]
            if *t == vec![ta, tb]),
        "{calls:?}"
    );
}

#[gpui::test]
fn unpinning_a_file_drops_its_title(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_tabs(cx);
    wb.update(cx, |t, cx| {
        let l = t.live_ref().unwrap();
        let (&at, _) = l.node_of_item.iter().find(|(_, n)| **n == 2).unwrap();
        t.cursor = Some(at);
        t.pin_file(cx);
        let l = t.live_mut().unwrap();
        assert_eq!(l.ui.pinned_files.len(), 1, "pinned");
        let path = l.ui.pinned_files[0].path.clone();
        l.ui.titles
            .insert(crate::derive::TitleKey::File(path), "Spec".into());
        t.pin_file(cx);
        let l = t.live_ref().unwrap();
        assert!(l.ui.pinned_files.is_empty(), "unpinned");
        assert!(l.ui.titles.is_empty(), "its name went with it");
    });
}

/// V010 §4 "Link": the chain is the only control. Hovering an unlinked View's chain draws a
/// dashed preview from the closest chat; a click links it there (one solid line), a second
/// click unlinks it.
#[gpui::test]
fn the_chain_previews_links_to_the_closest_chat_and_unlinks(cx: &mut TestAppContext) {
    use crate::scene::LinkKind;
    let (wb, cx) = open_with_tabs(cx);
    let v = crate::viewer::view_win(1);
    let chat = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
    let kinds = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let mut k: Vec<_> = t
                .scene
                .links
                .iter()
                .filter(|l| l.to_win == v)
                .map(|l| (l.kind, l.from_win))
                .collect();
            k.dedup();
            k
        })
    };
    assert_eq!(
        kinds(cx),
        [(LinkKind::Attachment, chat)],
        "unlinked: dotted to its message"
    );
    wb.update_in(cx, |t, w, cx| {
        t.win_event(WinEvent::LinkHover(v, true), w, cx)
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(
        kinds(cx).contains(&(LinkKind::Preview, chat)),
        "{:?}",
        kinds(cx)
    );
    sent(&wb, cx);
    click_on(cx, "win-link");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ViewUpdate { view_id: 1, linked_id: Some(n), .. }] if *n == chat as i64),
        "{calls:?}"
    );
    let mut linked = a_view(1, vec![tool_tab(&wb, cx, 0), tool_tab(&wb, cx, 1)]);
    linked.linked_id = Some(chat as i64);
    view_answer(&wb, cx, linked);
    assert_eq!(
        kinds(cx),
        [(LinkKind::ViewLinked, chat)],
        "one solid line, no preview"
    );
    wb.read_with(cx, |t, _| {
        assert!(t.scene.windows.iter().any(|w| w.id == v && w.linked))
    });
    click_on(cx, "win-link");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ViewUpdate { unlink: true, .. }]),
        "{calls:?}"
    );
}

/// Verify B v4: the Tile tooltip opens below the panel's head row, clear of its x.
#[gpui::test]
fn the_tile_tooltip_does_not_cover_the_views_panel_close(cx: &mut TestAppContext) {
    let (_wb, cx) = open_live(cx);
    cx.simulate_keystrokes("a");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let tile = cx.debug_bounds("views-tile").expect("the panel is drawn");
    let close = cx.debug_bounds("views-close").unwrap();
    // The pointer at the top of the button, the worst case.
    let at = point(tile.center().x, tile.origin.y + px(1.));
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1000));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let tip = cx.debug_bounds("text-tip").expect("the tooltip shows");
    assert!(
        tip.origin.y >= close.origin.y + close.size.height,
        "{tip:?} under {close:?}"
    );
}

/// F verify4 32: a chat near the canvas's left edge keeps its Views panel off the rail.
#[gpui::test]
fn the_views_panel_never_covers_the_rail(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let chat = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
    let r = rect_of(&wb, cx, chat);
    let rail = chrome::canvas_rect(0., 0.).x;
    wb.update(cx, |t, _| t.camera.pan.x = rail + 10. - r.x * t.camera.zoom);
    cx.simulate_keystrokes("a");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let p = cx.debug_bounds("views-panel").expect("the panel is drawn");
    assert!(f32::from(p.origin.x) >= rail, "{p:?}");
}

/// V010 §4: `a` opens the Views panel left of the chat; it lists closed Views too and a
/// row's click opens one again (undoable); its x closes the panel.
#[gpui::test]
fn the_views_panel_lists_a_closed_view_and_a_click_opens_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_tabs(cx);
    let mut closed = a_view(1, vec![tool_tab(&wb, cx, 0), tool_tab(&wb, cx, 1)]);
    closed.state = clerse_protocol::ViewState::Closed;
    view_answer(&wb, cx, closed);
    sent(&wb, cx);
    cx.simulate_keystrokes("a");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let panel = cx.debug_bounds("views-panel").expect("the panel is drawn");
    let chat = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
    let chat_x = cx
        .debug_bounds(Box::leak(format!("win-{chat}").into_boxed_str()))
        .unwrap()
        .origin
        .x;
    assert!(
        panel.origin.x + panel.size.width <= chat_x,
        "left of the chat"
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
        assert!(!t.live_ref().unwrap().model.collection_open)
    });
}

/// V010 §4: Tile puts the selected chat's open Views in the grid beside it (saved, one
/// undo step); Tidy leaves Views alone. Rewritten from run 6's "Tidy tiles the chat and its
/// linked Viewers": Tile is its own action now and Tidy is scoped (next test).
#[gpui::test]
fn g_in_the_views_panel_tiles_the_chats_views_beside_it_and_tidy_leaves_them(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_with_tabs(cx);
    let v = crate::viewer::view_win(1);
    let chat = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
    let c = rect_of(&wb, cx, chat);
    sent(&wb, cx);
    cx.simulate_keystrokes("a g");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let r = rect_of(&wb, cx, v);
    assert_eq!((r.x, r.y), (c.x + c.w + 32., c.y), "{c:?} {r:?}");
    assert_eq!(r.w, 760.);
    let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert_eq!(status, "tiled 1 View", "not a stale \"no open Views\"");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::CanvasSet { layout, .. }]
        if layout.windows.iter().any(|p| p.kind == clerse_protocol::WindowKind::View && p.id == 1)),
        "{calls:?}"
    );
    click_on(cx, "bar-Tidy");
    assert_eq!(rect_of(&wb, cx, v), r, "Tidy does not move Views");
    cx.simulate_keystrokes("escape");
    wb.read_with(cx, |t, _| {
        assert!(!t.live_ref().unwrap().model.collection_open)
    });
}

/// V010 §4: Tidy arranges only the selected chat or branch and everything below it.
#[gpui::test]
fn tidy_resets_only_the_selected_branch_and_what_hangs_off_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    // 1 -> 2 (main); 3 branches off 1, 4 off 3's reply; 6 branches off 1 again.
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for n in [
            node(3, Some(1), Role::Assistant),
            node(4, Some(3), Role::User),
            node(5, Some(3), Role::User),
            node(6, Some(1), Role::Assistant),
        ] {
            l.model.apply(Event::NodeCreated { node: n });
        }
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let scope = |cx: &mut VisualTestContext, sel: i64| {
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.select(Some(sel));
            l.dirty = true;
        });
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let mut s = wb.read_with(cx, |t, _| t.tidy_scope());
        s.sort();
        s
    };
    assert_eq!(scope(cx, 3), [3, 5], "the branch and the one under it");
    assert_eq!(
        scope(cx, 1),
        [3, 5, 6],
        "a chat: all its branches, not itself"
    );
}
