use super::*;

#[gpui::test]
fn a_viewers_minus_shrinks_it_to_its_tab_and_its_tab_or_plus_restores_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_viewer(cx);
    let id = crate::derive::pinned_win(0);
    let before = rect_of(&wb, cx, id);
    // The Pinned column sits right of the chat row: pan it fully into the window first.
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.pan.x = 400. - before.x * t.camera.zoom;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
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
                .filter(|w| w.kind != crate::canvas::scene::WinKind::Thread)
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
    use crate::canvas::scene::WinKind;
    assert_eq!(viewer(cx), (WinKind::File, vec![true, false]));
    let b = crate::viewer::tab_id(1, 1);
    click_on(cx, Box::leak(format!("viewer-tab-{b}").into_boxed_str()));
    assert_eq!(viewer(cx), (WinKind::Terminal, vec![false, true]));
}

/// C28 (artifact `vwCloseTab`): a chip's x takes that tab out of its View; `u` puts it back.
#[gpui::test]
fn a_chips_x_closes_its_tab_and_u_puts_it_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_tabs(cx);
    sent(&wb, cx);
    let (ta, tb) = (tool_tab(&wb, cx, 0), tool_tab(&wb, cx, 1));
    let b = crate::viewer::tab_id(1, 1);
    click_on(cx, Box::leak(format!("viewer-tab-x-{b}").into_boxed_str()));
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ViewUpdate { view_id: 1, tabs: Some(rest), state: None, .. }]
            if *rest == vec![ta.clone()]),
        "{calls:?}"
    );
    view_answer(&wb, cx, a_view(1, vec![ta.clone()]));
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    assert!(
        matches!(&undo[..], [Call::ViewUpdate { view_id: 1, tabs: Some(all), .. }]
            if *all == vec![ta.clone(), tb.clone()]),
        "{undo:?}"
    );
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
    use crate::canvas::scene::LinkKind;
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

/// `panSide`: a chat near the canvas's left edge slides the canvas right when its Views list
/// opens, so the list is not under the rail.
#[gpui::test]
fn the_views_list_slides_a_cut_off_canvas_into_view(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let chat = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
    let r = rect_of(&wb, cx, chat);
    let rail = chrome::canvas_rect(0., 0.).x;
    wb.update(cx, |t, _| t.camera.pan.x = rail + 10. - r.x * t.camera.zoom);
    cx.simulate_keystrokes("a");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let (pan, zoom) = wb.read_with(cx, |t, _| (t.target_camera().pan.x, t.target_camera().zoom));
    let popup_left = pan + r.x * zoom - 300. + 4.;
    assert!(popup_left >= rail + 24. - 0.01, "{popup_left}");
}

/// One left popup at a time: the Views list closes the btw history, and the history closes it.
/// A closed list stays drawn for the shell's close animation, then goes.
#[gpui::test]
fn the_views_list_and_the_btw_history_take_turns_and_a_closed_list_fades_out(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_live(cx);
    let win = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
    wb.update_in(cx, |t, window, cx| t.toggle_btw_history(win, window, cx));
    assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.btw_mode().is_some()));
    cx.simulate_keystrokes("a");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert!(t.live_ref().unwrap().model.btw_mode().is_none());
        assert!(t.live_ref().unwrap().model.views_open());
    });
    wb.update_in(cx, |t, window, cx| t.toggle_btw_history(win, window, cx));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(!wb.read_with(cx, |t, _| t.live_ref().unwrap().model.views_open()));
    assert!(wb.read_with(cx, |t, _| t.views.is_drawn()), "closing");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    cx.run_until_parked();
    assert!(!wb.read_with(cx, |t, _| t.views.is_drawn()));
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

/// C14: `g` is gone (Tidy tiles the Views now; the Tile action and its key went with the Tile
/// button): in the Views panel it neither moves a View nor saves anything; Esc closes the panel.
/// Replaces run 7's "g in the Views panel tiles the chat's Views beside it".
#[gpui::test]
fn g_in_the_views_panel_does_nothing_and_esc_closes_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_tabs(cx);
    let v = crate::viewer::view_win(1);
    let r = rect_of(&wb, cx, v);
    sent(&wb, cx);
    cx.simulate_keystrokes("a");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.views_open()));
    cx.simulate_keystrokes("g");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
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

/// C14 wiring: the bar's Tidy tiles the selected chat's View beside it (32 px right, a square
/// as tall as the chat) in one `canvas.set` and one undo step "tidy"; `u` puts it back.
/// Replaces run 7's scoped Tidy test ("Tidy resets only the selected branch and what hangs off
/// it"): Tidy works on the selected chat now, the artifact's.
#[gpui::test]
fn tidy_tiles_the_chats_view_in_one_step_and_u_puts_it_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_tabs(cx);
    // A second chat (3 → 4) in the next row: the section fit below is not the whole canvas's.
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes.push(node(3, None, Role::User));
        l.model.nodes.push(node(4, Some(3), Role::Assistant));
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let v = crate::viewer::view_win(1);
    let chat = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
    let c = rect_of(&wb, cx, chat);
    let before = rect_of(&wb, cx, v);
    sent(&wb, cx);
    click_on(cx, "bar-Tidy");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::CanvasSet { .. }]),
        "one save: {calls:?}"
    );
    let side = c.h.max(crate::canvas::tidy::V_MIN);
    let tile = crate::canvas::scene::Rect {
        x: c.x + c.w + 32.,
        y: c.y,
        w: side,
        h: side,
    };
    assert_eq!(rect_of(&wb, cx, v), tile, "tiled beside {c:?}");
    assert_eq!(rect_of(&wb, cx, chat), c, "the chat stays put");
    // The camera goes to fit the chat's section, chat and tile (artifact `camFit`).
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1000));
    cx.run_until_parked();
    let (got, want, whole) = wb.read_with(cx, |t, _| {
        use crate::canvas::{camera, layout, tidy};
        let s = (t.scene.windows.iter().find(|w| w.id == chat))
            .and_then(|w| w.section)
            .unwrap();
        let b = tidy::section_box(&t.scene.windows, s, &[]).unwrap();
        let all = layout::row_fill(t.scene.windows.iter().map(|w| w.footprint())).unwrap();
        let vp = t.last_canvas.unwrap();
        (
            t.target_camera(),
            camera::cam_fit(camera::chat_fit_box(b), vp),
            camera::cam_fit(camera::chat_fit_box(all), vp),
        )
    });
    assert_ne!(
        want, whole,
        "the test tells the section from the whole canvas"
    );
    let ((x, y), zoom) = want;
    assert!(
        (got.pan.x - x).abs() < 0.01
            && (got.pan.y - y).abs() < 0.01
            && (got.zoom - zoom).abs() < 1e-4,
        "the camera fits the section: {got:?} vs {want:?}"
    );
    sent(&wb, cx); // the camera's own save (no undo step)
    cx.simulate_keystrokes("u");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::CanvasSet { .. }]),
        "one undo: {calls:?}"
    );
    let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert_eq!(status, "undid tidy");
    assert_eq!(rect_of(&wb, cx, v), before, "u puts the View back");
}

/// R-A9: Tidy before the saved canvas loaded does nothing: no save, no window moved, no glide.
#[gpui::test]
fn tidy_waits_for_the_saved_canvas(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_tabs(cx);
    let v = crate::viewer::view_win(1);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.layout = None;
        l.ui.win_pos.insert(v, (-3000., -3000.));
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    sent(&wb, cx);
    let (before, cam) = (
        rect_of(&wb, cx, v),
        wb.read_with(cx, |t, _| t.target_camera()),
    );
    click_on(cx, "bar-Tidy");
    assert_eq!(sent(&wb, cx), vec![], "nothing saved");
    assert_eq!(
        rect_of(&wb, cx, v),
        before,
        "the View stays where it was dragged"
    );
    assert_eq!(wb.read_with(cx, |t, _| t.target_camera()), cam, "no glide");
}

/// R-A8: closing a tab keeps the View on the tab it showed (artifact `vwTabOut`): one before
/// it shifts the index down; closing the shown last tab shows the new last one.
#[gpui::test]
fn closing_a_tab_keeps_the_shown_one(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_tabs(cx);
    let shown = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            t.live_ref().unwrap().ui.view_tab.get(&1).copied()
        })
    };
    let close = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, cur: usize, i: usize| {
        wb.update(cx, |t, cx| {
            let l = t.live_mut().unwrap();
            let v = l.model.views.iter_mut().find(|v| v.id == 1).unwrap();
            let third = v.tabs[0].clone();
            v.tabs.truncate(2);
            v.tabs.push(third);
            l.ui.view_tab.insert(1, cur);
            t.close_tab(crate::viewer::tab_id(1, i), cx);
        });
    };
    close(&wb, cx, 1, 0);
    assert_eq!(shown(&wb, cx), Some(0), "the same tab, one place left");
    close(&wb, cx, 2, 2);
    assert_eq!(shown(&wb, cx), Some(1), "the new last tab");
    close(&wb, cx, 0, 2);
    assert_eq!(shown(&wb, cx), Some(0), "a later tab leaves it");
}
