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

/// V16: a minimised card leaves the canvas; the Views list brings it back.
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
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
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
}

/// V1: every View is one card with its own chat link; there are no tabs to switch.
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

/// C28: a card's x closes it (kept in the Views list); `u` opens it again.
#[gpui::test]
fn a_cards_x_closes_it_and_u_puts_it_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_views(cx);
    sent(&wb, cx);
    let win = crate::viewer::view_win(2);
    // The card sits right of the chat: pan it into view first.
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

#[gpui::test]
fn unpinning_a_file_drops_its_title(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_view(cx);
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

/// V28: the chain is drawn (lit for a linked View) and a click on it changes nothing: linking
/// from the canvas is off, the link data stays the daemon's.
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
    let (wb, cx) = open_with_view(cx);
    let mut closed = a_view(1, tool_item(&wb, cx, 0));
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
    let (wb, cx) = open_with_view(cx);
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
    let (wb, cx) = open_with_view(cx);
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
    let (wb, cx) = open_with_view(cx);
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
