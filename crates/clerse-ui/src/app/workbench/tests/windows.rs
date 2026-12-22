use super::*;

#[gpui::test]
fn dragging_a_pinned_file_moves_it_and_the_zoom_reset_puts_it_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_viewer(cx);
    let id = crate::derive::pinned_win(0);
    let before = rect_of(&wb, cx, id);
    // The pointer moves things by its px over the zoom the canvas is drawn at (whole percents).
    let zoom = wb.read_with(cx, |t, _| t.drawn_camera().zoom);
    let grab = cx
        .debug_bounds(Box::leak(format!("win-{id}").into_boxed_str()))
        .unwrap()
        .origin
        + point(px(20.), px(8.));
    let m = Modifiers::default();
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(grab + point(px(60.), px(-40.)), Some(MouseButton::Left), m);
    cx.simulate_mouse_up(grab + point(px(60.), px(-40.)), MouseButton::Left, m);
    cx.run_until_parked();
    let after = rect_of(&wb, cx, id);
    assert!(
        (after.x - (before.x + 60. / zoom)).abs() < 0.01,
        "{before:?} {after:?}"
    );
    assert!((after.y - (before.y - 40. / zoom)).abs() < 0.01);
    assert_eq!((after.w, after.h), (before.w, before.h));
    // A pinned file is not saved: the zoom reset puts it back in its column.
    click_on(cx, "bar-ZoomReset");
    assert_eq!(
        rect_of(&wb, cx, id),
        before,
        "the reset clears the override"
    );
    wb.read_with(cx, |t, _| {
        assert!(t.live_ref().unwrap().ui.win_pos.is_empty())
    });
}

/// The crumb's chat title opens the chat list; arrows + Enter pick a chat, Esc
/// closes it, a double click renames instead.
#[gpui::test]
fn the_crumb_title_opens_the_chat_switcher(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for n in [node(3, None, Role::User), node(4, Some(3), Role::Assistant)] {
            l.model.apply(Event::NodeCreated { node: n });
        }
        l.model.select(Some(2));
        l.dirty = true;
    });
    cx.run_until_parked();
    // The title and its caret take their own width: the branch stands after them.
    let group = cx.debug_bounds("crumb-thread").unwrap().size.width;
    assert!(group > px(40.), "the chat title is laid out {group:?} wide");
    click_on(cx, "crumb-thread");
    assert_eq!(
        wb.read_with(cx, |t, _| t.switcher),
        Some(0),
        "on the current chat"
    );
    // The list hangs centred over the canvas.
    let list = cx.debug_bounds("chat-switcher").unwrap();
    let view = cx.update(|w, _| w.viewport_size());
    let c = crate::canvas::fit::canvas_rect(view.width.into(), view.height.into());
    let mid = px(c.x + c.w / 2.);
    assert!(
        (list.center().x - mid).abs() < px(2.),
        "the list is centred on {:?}, the canvas on {mid:?}",
        list.center().x
    );
    let rows = wb.read_with(cx, |t, _| crate::app::switcher::rows(&t.scene));
    assert_eq!(rows.len(), 2, "{rows:?}");
    // `.chsw`: 6 px round the head's 22 and two rows of 34, 1 px between them.
    assert_eq!(list.size.height, px(12. + 22. + 2. * (1. + 34.)));
    let on = |cx: &mut VisualTestContext| {
        ["switcher-row-0-on", "switcher-row-1-on"].map(|r| cx.debug_bounds(r).is_some())
    };
    assert_eq!(on(cx), [false, false], "a click fills no row");
    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(on(cx), [false, true], "the keys' row is filled");
    assert_eq!(wb.read_with(cx, |t, _| t.switcher), Some(1));
    cx.simulate_keystrokes("enter");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert_eq!(t.switcher, None);
        // Its newest reply, where a prompt continues it (not turn 1, which forks).
        assert_eq!(t.scene.selected, Some(3), "the second chat's window");
        assert_eq!(
            t.live_ref().unwrap().model.selected,
            Some(4),
            "the second chat's tip is selected"
        );
    });
    click_on(cx, "crumb-thread");
    cx.simulate_keystrokes("escape");
    assert_eq!(wb.read_with(cx, |t, _| t.switcher), None);
    // The second click tells itself from a new click by the workbench clock: pin it, so a
    // slow run does not stretch the double click past DOUBLE_CLICK_MS.
    wb.update(cx, |t, _| t.frozen_ms = Some(0.));
    let at = cx.debug_bounds("crumb-thread").unwrap().center();
    double_click(cx, at);
    wb.read_with(cx, |t, _| {
        assert_eq!(t.switcher, None);
        assert!(t.renaming.is_some(), "a double click renames the chat");
    });
}

/// Verify A item 3: with another chat's window drawn under the crumb, a click on the title
/// opens the list on the current chat; the window under it never sees the press.
#[gpui::test]
fn the_crumb_owns_its_clicks_over_a_window_under_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for n in [node(3, None, Role::User), node(4, Some(3), Role::Assistant)] {
            l.model.apply(Event::NodeCreated { node: n });
        }
        l.model.select(Some(4));
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    // Put chat 1's window right under the crumb title.
    let at = cx.debug_bounds("crumb-thread").unwrap().center();
    let r = rect_of(&wb, cx, 1);
    wb.update(cx, |t, _| {
        t.glide = None;
        let z = t.camera.zoom;
        t.camera.pan = point(
            f32::from(at.x) - (r.x + r.w / 2.) * z,
            f32::from(at.y) - (r.y + r.h / 2.) * z,
        );
    });
    click_on(cx, "crumb-thread");
    wb.read_with(cx, |t, _| {
        assert_eq!(
            t.live_ref().unwrap().model.selected,
            Some(4),
            "chat 2 stays"
        );
        assert_eq!(t.switcher, Some(1), "the list ticks chat 2");
    });
}

/// Verify C: words about one chat ("a new branch: …") show only in its own window,
/// not in the composer of the chat it forks from.
#[gpui::test]
fn words_about_one_chat_show_only_in_its_own_window(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let status_of = |cx: &mut VisualTestContext, id: WinId| {
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        wb.read_with(cx, |t, cx| {
            t.windows[&id].read(cx).status.clone().map(|(s, _)| s)
        })
    };
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let made = Call::BranchCreate {
            project_id: 1,
            parent_id: None,
            message_id: Some(1),
            options: Default::default(),
        };
        l.model
            .on_response(&made, Ok(json!(heads_branch(node(3, Some(2), Role::User)))));
        l.dirty = true;
    });
    assert_eq!(
        status_of(cx, 3).as_deref(),
        Some("a new branch: change the message and send it (u undoes)")
    );
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(2));
        l.dirty = true;
    });
    assert_eq!(status_of(cx, 1), None, "the main chat's composer");
    // A status not pinned to a node shows in whichever window has the composer.
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.status = "message copied".into();
        l.dirty = true;
    });
    assert_eq!(status_of(cx, 1).as_deref(), Some("message copied"));
}

/// A chat's x closes it (off the canvas, no confirm); `u` takes it back.
#[gpui::test]
fn the_x_closes_a_chat_and_u_takes_it_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    // M7: closing a chat requires 2+ open chats on the canvas.
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        l.model.apply(Event::NodeCreated {
            node: node(20, None, Role::User),
        });
        l.dirty = true;
        // Drawn before the close, as an event from the daemon is.
        cx.notify();
    });
    cx.run_until_parked();
    let chat = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
    sent(&wb, cx);
    let close = |cx: &mut VisualTestContext, id: WinId| {
        wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Close(id), w, cx));
        cx.run_until_parked();
    };
    close(cx, chat);
    let node = chat as NodeId;
    assert_eq!(
        sent(&wb, cx),
        [Call::ChatCanvas {
            node_id: node,
            off_canvas: true
        }]
    );
    cx.simulate_keystrokes("escape u");
    assert_eq!(
        sent(&wb, cx),
        [Call::ChatCanvas {
            node_id: node,
            off_canvas: false
        }]
    );
    // A branch has none (it is minimised), so nothing of it can be deleted by a click.
    let branch = wb.read_with(cx, |t, _| {
        let nodes = &t.live_ref().unwrap().model.nodes;
        nodes.iter().find(|n| n.parent_id.is_some()).unwrap().id
    });
    close(cx, branch as WinId);
    assert_eq!(sent(&wb, cx), []);
}

/// R-C6: undo of making a branch whose first message was retried since takes every attempt of that
/// message, also while one answers (the daemon stops it). Its window is the first attempt 3; the
/// retry 5 shows. The daemon deletes both for one call and says so with an event each; redo
/// restores both.
#[gpui::test]
fn undo_of_a_branch_takes_every_attempt_of_its_first_message(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    let nodes = vec![node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    let made = Call::BranchCreate {
        project_id: 1,
        parent_id: Some(2),
        message_id: None,
        options: Default::default(),
    };
    m.on_response(&made, Ok(json!(heads_branch(node(3, Some(2), Role::User)))));
    let mut retry = node(5, Some(2), Role::User);
    retry.content.resend_of = Some(3);
    let mut running = node(6, Some(5), Role::Assistant);
    running.status = clerse_protocol::NodeStatus::Streaming;
    for node in [node(4, Some(3), Role::Assistant), retry, running] {
        m.apply(Event::NodeCreated { node });
    }
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.run_until_parked();
    assert!(
        wb.read_with(cx, |t, _| t.scene.windows.iter().any(|w| w.id == 3)),
        "the branch draws as window 3"
    );
    sent(&wb, cx);
    cx.simulate_keystrokes("escape u");
    assert_eq!(sent(&wb, cx), [Call::NodeDelete { node_id: 3 }]);
    for node_id in [3, 5] {
        let ev = ServerMsg::event(Event::NodeDeleted { node_id });
        incoming(&wb, cx, Incoming::msg(ev));
    }
    cx.run_until_parked();
    let left = wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        m.nodes.iter().map(|n| n.id).collect::<Vec<_>>()
    });
    assert_eq!(left, [1, 2]);
    cx.simulate_keystrokes("ctrl-r");
    assert_eq!(sent(&wb, cx), [Call::NodeRestore { node_id: 3 }]);
}

/// V9: a loose card's drag is stored as its place (`view.update`), and `u` /
/// `ctrl-r` take the move back and do it again.
#[gpui::test]
fn a_window_move_is_saved_and_undone_with_u(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_view(cx);
    let id = crate::viewer::view_win(1);
    stand_free(&wb, cx, id, 1100., 124.);
    let before = rect_of(&wb, cx, id);
    sent(&wb, cx);
    let grab = head_of(cx, id).origin + point(px(20.), px(8.));
    let m = Modifiers::default();
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(grab + point(px(60.), px(-40.)), Some(MouseButton::Left), m);
    cx.simulate_mouse_up(grab + point(px(60.), px(-40.)), MouseButton::Left, m);
    cx.run_until_parked();
    let calls = sent(&wb, cx);
    let p = places(&calls);
    assert_eq!(p.len(), 1, "{calls:?}");
    let p = p[0].expect("it stays loose");
    assert_ne!((p.x as f32, p.y as f32), (before.x, before.y));
    assert_eq!(
        (p.w as f32, p.h as f32),
        (before.w, before.h),
        "its size stays"
    );
    wb.read_with(cx, |t, _| {
        assert!(
            t.live_ref().unwrap().ui.win_pos.is_empty(),
            "the View holds its place now"
        )
    });
    answer_updates(&wb, cx, &calls);
    let moved = rect_of(&wb, cx, id);
    assert_eq!((moved.x, moved.y), (p.x as f32, p.y as f32));
    cx.simulate_keystrokes("escape u");
    cx.run_until_parked();
    let calls = sent(&wb, cx);
    let back = places(&calls);
    assert_eq!(back.len(), 1, "{calls:?}");
    assert_eq!(
        back[0].map(|p| (p.x as f32, p.y as f32)),
        Some((before.x, before.y))
    );
    answer_updates(&wb, cx, &calls);
    assert_eq!(rect_of(&wb, cx, id), before, "u put it back");
    cx.simulate_keystrokes("ctrl-r");
    cx.run_until_parked();
    let calls = sent(&wb, cx);
    answer_updates(&wb, cx, &calls);
    assert_eq!(rect_of(&wb, cx, id), moved, "ctrl-r moves it again");
}

/// Stand View `id` free at canvas (`x`, `y`), out of its chat's Views window: loose there, a
/// new loose card's size (`View::place`, as a drag off the section stores it).
pub(super) fn stand_free(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    id: WinId,
    x: f32,
    y: f32,
) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let v = crate::viewer::view_of_win(id).unwrap();
        let mut view = l.model.views.iter().find(|x| x.id == v).unwrap().clone();
        view.place = Some(clerse_protocol::ViewPlace {
            x: f64::from(x),
            y: f64::from(y),
            w: 460.,
            h: 460.,
        });
        l.model.apply(Event::ViewUpdated { view });
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

/// The daemon's answer to each `view.update` in `calls`: the View as the update leaves it.
pub(super) fn answer_updates(wb: &Entity<Workbench>, cx: &mut VisualTestContext, calls: &[Call]) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for c in calls {
            let Call::ViewUpdate {
                view_id,
                state,
                linked_id,
                unlink,
                place,
                tile,
                ..
            } = c
            else {
                continue;
            };
            let mut v = l
                .model
                .views
                .iter()
                .find(|v| v.id == *view_id)
                .unwrap()
                .clone();
            v.state = state.unwrap_or(v.state);
            if place.is_some() || *tile {
                v.place = *place;
            }
            if linked_id.is_some() || *unlink {
                v.linked_id = *linked_id;
            }
            l.model.apply(Event::ViewUpdated { view: v });
        }
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

/// The places each `view.update` in `calls` gives (`None`: tile it).
pub(super) fn places(calls: &[Call]) -> Vec<Option<clerse_protocol::ViewPlace>> {
    (calls.iter())
        .filter_map(|c| match c {
            Call::ViewUpdate { place, .. } => Some(*place),
            _ => None,
        })
        .collect()
}

/// The sections every `canvas.set` in `calls` stored, in order.
fn sections(calls: &[Call]) -> Vec<Vec<clerse_protocol::SectionLayout>> {
    (calls.iter())
        .filter_map(|c| match c {
            Call::CanvasSet { layout, .. } => Some(layout.sections.clone()),
            _ => None,
        })
        .collect()
}

/// The `canvas.set` placements in `calls`, in order.
pub(super) fn placements(calls: &[Call]) -> Vec<clerse_protocol::WindowPlacement> {
    calls
        .iter()
        .filter_map(|c| match c {
            Call::CanvasSet { layout, .. } => Some(layout.windows.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

/// A double-click at `at`: two presses, the second counted as the second click.
fn double_click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    let m = Modifiers::default();
    cx.simulate_mouse_move(at, None, m);
    for click_count in [1, 2] {
        cx.simulate_event(gpui::MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: m,
            click_count,
            first_mouse: false,
        });
        cx.simulate_mouse_up(at, MouseButton::Left, m);
    }
    cx.run_until_parked();
}

/// C7, V14: a View that stands free has handles (`HandleSpec::VIEW`, over the whole View): its
/// corner resizes it down to 300 x 220 and stores its place once on the release; a double-click
/// gives it a new loose card's size (460 x its chat's height, kept between 320 and 460).
#[gpui::test]
fn a_views_corner_resizes_it_and_a_double_click_resets_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_view(cx);
    let id = crate::viewer::view_win(1);
    stand_free(&wb, cx, id, 1100., 124.);
    sent(&wb, cx);
    let before = rect_of(&wb, cx, id);
    // The View sits right of the chat, its corner past the window's edge: pan it into view.
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.pan.x = 400. - before.x * t.camera.zoom;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    sent(&wb, cx);
    let corner = cx
        .debug_bounds(Box::leak(format!("resize-{id}-Corner").into_boxed_str()))
        .expect("the View has a corner handle")
        .center();
    let m = Modifiers::default();
    cx.simulate_mouse_move(corner, None, m);
    cx.simulate_mouse_down(corner, MouseButton::Left, m);
    // Far up-left, still inside the window: past the View's minimum at any zoom.
    let to = corner - point(px(450.), px(450.));
    cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
    cx.simulate_mouse_up(to, MouseButton::Left, m);
    cx.run_until_parked();
    let calls = sent(&wb, cx);
    let p = places(&calls);
    assert_eq!(p.len(), 1);
    let p = p[0].unwrap();
    assert_eq!((p.w as f32, p.h as f32), (300., 220.), "its minimum");
    answer_updates(&wb, cx, &calls);
    let small = rect_of(&wb, cx, id);
    assert_eq!(
        (small.x, small.y, small.w, small.h),
        (before.x, before.y, 300., 220.)
    );
    let corner = cx
        .debug_bounds(Box::leak(format!("resize-{id}-Corner").into_boxed_str()))
        .unwrap()
        .center();
    double_click(cx, corner);
    let calls = sent(&wb, cx);
    let p = places(&calls);
    assert_eq!(p.len(), 1);
    let p = p[0].unwrap();
    let chat_h = rect_of(&wb, cx, 1).h;
    assert_eq!(
        (p.w as f32, p.h as f32),
        (460., chat_h.clamp(320., 460.)),
        "a new loose card's size"
    );
    wb.read_with(cx, |t, _| {
        assert_eq!(
            t.live_ref().unwrap().model.status,
            "View back to a new View's size"
        )
    });
}

/// A left-button drag from `at` by `by` screen px: press, one held move, release.
fn drag_by(cx: &mut VisualTestContext, at: Point<Pixels>, by: Point<Pixels>) {
    let m = Modifiers::default();
    cx.simulate_mouse_move(at, None, m);
    cx.simulate_mouse_down(at, MouseButton::Left, m);
    cx.simulate_mouse_move(at + by, Some(MouseButton::Left), m);
    cx.simulate_mouse_up(at + by, MouseButton::Left, m);
    cx.run_until_parked();
}

/// The bounds of window `id`'s head drag zone (`WindowFrame::on_head_down`).
pub(super) fn head_of(cx: &mut VisualTestContext, id: WinId) -> gpui::Bounds<Pixels> {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let sel = Box::leak(format!("win-head-frame-{id}").into_boxed_str());
    cx.debug_bounds(sel)
        .unwrap_or_else(|| panic!("window {id} has a head drag zone"))
}

/// C8: the whole free head row drags a View, not only its tab: a press just left of the
/// controls moves it like a press on the tab (artifact `.cwin-head`, a row the window's width).
#[gpui::test]
fn a_view_drags_from_the_free_end_of_its_head(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_view(cx);
    let id = crate::viewer::view_win(1);
    stand_free(&wb, cx, id, 1100., 124.);
    let before = rect_of(&wb, cx, id);
    let zoom = wb.read_with(cx, |t, _| t.drawn_camera().zoom);
    let head = head_of(cx, id);
    let win = cx
        .debug_bounds(Box::leak(format!("win-{id}").into_boxed_str()))
        .unwrap();
    // The zone reaches past the tab, to the controls: its right end is near the window's.
    assert!(
        head.right() > win.origin.x + win.size.width * 0.7,
        "{head:?} in {win:?}"
    );
    drag_by(
        cx,
        point(head.right() - px(4.), head.center().y),
        point(px(60.), px(30.)),
    );
    let calls = sent(&wb, cx);
    answer_updates(&wb, cx, &calls);
    let after = rect_of(&wb, cx, id);
    assert!(
        (after.x - (before.x + 60. / zoom)).abs() < 0.01,
        "{before:?} {after:?}"
    );
    assert!(
        (after.y - (before.y + 30. / zoom)).abs() < 0.01,
        "{before:?} {after:?}"
    );
}

/// C8, C30: a press on a chat's head selects it, a held move drags its section (the pointer's
/// move over the zoom; nothing saved yet) and the release stores the section once (`canvas.set`)
/// in the undo step "move section". The arithmetic and the undo step are `canvas::drag`'s.
#[gpui::test]
fn a_head_drag_moves_the_chats_section_and_saves_once(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let id: WinId = 1;
    let before = rect_of(&wb, cx, id);
    // The pointer moves things by its px over the zoom the canvas is drawn at (whole percents).
    let zoom = wb.read_with(cx, |t, _| t.drawn_camera().zoom);
    sent(&wb, cx);
    let grab = head_of(cx, id).center();
    let m = Modifiers::default();
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(grab + point(px(60.), px(40.)), Some(MouseButton::Left), m);
    cx.run_until_parked();
    let held = rect_of(&wb, cx, id);
    assert!(
        (held.x - (before.x + 60. / zoom)).abs() < 0.01,
        "{before:?} {held:?}"
    );
    assert!(
        (held.y - (before.y + 40. / zoom)).abs() < 0.01,
        "{before:?} {held:?}"
    );
    assert_eq!((held.w, held.h), (before.w, before.h));
    assert!(
        sections(&sent(&wb, cx)).is_empty(),
        "nothing is saved while held"
    );
    wb.read_with(cx, |t, _| {
        assert_eq!(t.scene.selected, Some(id), "the press selects")
    });
    cx.simulate_mouse_up(grab + point(px(60.), px(40.)), MouseButton::Left, m);
    cx.run_until_parked();
    let calls = sent(&wb, cx);
    let saved = sections(&calls);
    assert_eq!(saved.len(), 1, "saved once: {calls:?}");
    let s = &saved[0][0];
    let pad = (crate::canvas::section::PAD, crate::canvas::section::HEAD);
    assert_eq!(
        ((s.x + pad.0) as f32, (s.y + pad.1) as f32),
        (held.x, held.y)
    );
    assert_eq!(rect_of(&wb, cx, id), held, "the saved spot stays");
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        assert!(l.ui.section_hold.is_none(), "now a stored section");
        assert!(t.win_hold.is_none());
    });
    cx.simulate_keystrokes("escape u");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert_eq!(rect_of(&wb, cx, id), before, "u puts it back");
    wb.read_with(cx, |t, _| {
        assert_eq!(t.live_ref().unwrap().model.status, "undid move section")
    });
}

/// C9 wiring: a section's title drag moves the whole section: its View tile rides along by the
/// same delta as the chat while held, and the release stores the section once, with no placement
/// of the View's.
#[gpui::test]
fn a_title_drag_carries_the_chats_view_tile(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_view(cx);
    let (chat, view) = (1, crate::viewer::view_win(1));
    let (c0, v0) = (rect_of(&wb, cx, chat), rect_of(&wb, cx, view));
    sent(&wb, cx);
    // Its title: with a tile beside it the chat's head is its stretched tab, which moves the
    // chat within its section instead (C35).
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let grab = cx
        .debug_bounds("section-title")
        .expect("the section's title")
        .center();
    let to = grab + point(px(60.), px(40.));
    let m = Modifiers::default();
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
    cx.run_until_parked();
    let (c1, v1) = (rect_of(&wb, cx, chat), rect_of(&wb, cx, view));
    assert!(c1.x != c0.x && c1.y != c0.y, "{c0:?} {c1:?}");
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    assert!(
        near(v1.x - v0.x, c1.x - c0.x) && near(v1.y - v0.y, c1.y - c0.y),
        "the View moves by the chat's delta: {c0:?} {c1:?} {v0:?} {v1:?}"
    );
    cx.simulate_mouse_up(to, MouseButton::Left, m);
    cx.run_until_parked();
    let calls = sent(&wb, cx);
    assert_eq!(sections(&calls).len(), 1, "saved once: {calls:?}");
    assert!(
        placements(&calls).is_empty(),
        "the View has no place of its own"
    );
    assert_eq!(rect_of(&wb, cx, view), v1);
}

/// C8: a press on a control in the head (here the chat's x) does not start a drag: the held
/// move leaves the chat where it is and the release saves nothing.
#[gpui::test]
fn a_press_on_a_head_button_does_not_drag(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    // M7: chat 1 shows its close x only with 2+ open chats.
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.apply(Event::NodeCreated {
            node: node(20, None, Role::User),
        });
        l.dirty = true;
    });
    cx.run_until_parked();
    let id: WinId = 1;
    let before = rect_of(&wb, cx, id);
    sent(&wb, cx);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let x = cx
        .debug_bounds("win-close-frame-1")
        .expect("the chat has its x")
        .center();
    let m = Modifiers::default();
    cx.simulate_mouse_move(x, None, m);
    cx.simulate_mouse_down(x, MouseButton::Left, m);
    wb.read_with(cx, |t, _| assert!(t.win_hold.is_none(), "no drag starts"));
    cx.simulate_mouse_move(x + point(px(80.), px(60.)), Some(MouseButton::Left), m);
    cx.simulate_mouse_up(x + point(px(80.), px(60.)), MouseButton::Left, m);
    cx.run_until_parked();
    assert_eq!(rect_of(&wb, cx, id), before);
    assert!(placements(&sent(&wb, cx)).is_empty());
}

/// C10, C31 wiring: dropping a chat's section onto another pushes the other section clear on
/// release (never mid-drag), stores both in one `canvas.set`, and one `u` puts both back.
#[gpui::test]
fn a_chat_dropped_onto_another_pushes_it_and_one_undo_puts_both_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    // Add a second chat (root node 3 + reply 4) and zoom out so both chats sit comfortably on
    // screen for a head drag from chat 1 onto chat 2.
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.ui.new_chat_size = Some((400., 300.));
        for n in [node(3, None, Role::User), node(4, Some(3), Role::Assistant)] {
            l.model.apply(Event::NodeCreated { node: n });
        }
        l.model.select(Some(2));
        l.dirty = true;
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 0.5;
        t.camera.pan = point(0., 0.);
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();

    let (c1_0, c2_0) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 3));
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    // Drag chat 1 down by (c2_0.y - c1_0.y - 100) canvas px so it overlaps chat 2's top 100 px
    // (chat 1's bottom lands at c2_0.y + 200 -> chat 2 must push down by 200 + GAP 80 = 280 px).
    let dy_canvas = c2_0.y - c1_0.y - 100.;
    let dy_screen = dy_canvas * zoom;
    sent(&wb, cx);

    let grab = head_of(cx, 1).center();
    let to = grab + point(px(0.), px(dy_screen));
    let m = Modifiers::default();
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
    cx.run_until_parked();
    assert_eq!(
        rect_of(&wb, cx, 3),
        c2_0,
        "the other chat never moves mid-drag"
    );

    cx.simulate_mouse_up(to, MouseButton::Left, m);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();

    let calls = sent(&wb, cx);
    let sets = calls
        .iter()
        .filter(|c| matches!(c, Call::CanvasSet { .. }))
        .count();
    assert_eq!(sets, 1, "drop and push saved once: {calls:?}");
    let (c1_1, c2_1) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 3));
    assert!(
        (c1_1.y - (c1_0.y + dy_canvas)).abs() < 1.,
        "{c1_0:?} {c1_1:?}"
    );
    // Two chats alone in their sections stand 80 apart, chat to chat (UX page `C.rects`); their
    // boxes then nearly touch.
    let expected_c2_y = c1_1.y + c1_1.h + crate::canvas::relax::GAP;
    assert!(
        (c2_1.y - expected_c2_y).abs() < 1. && (c2_1.x - c2_0.x).abs() < 1.,
        "chat 2 pushed down clear of chat 1: {c2_0:?} -> {c2_1:?} (expected y {expected_c2_y})"
    );

    cx.simulate_keystrokes("escape u");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert_eq!(rect_of(&wb, cx, 1), c1_0, "u puts chat 1 back");
    assert_eq!(rect_of(&wb, cx, 3), c2_0, "u puts pushed chat 2 back too");
}

/// R-A2 #1: `Workbench::with_model` measures the viewport before its first refresh so a loaded
/// chat gets the viewport's default size (not the 860x900 fallback), and a transient 0x0
/// viewport does not crush `new_chat_size` to the 390x250 minimum.
#[gpui::test]
fn first_refresh_measures_viewport_and_ignores_zero_viewport(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let (w, h) = cx.update(|w, _| size_f(w.viewport_size()));
    assert!(w > 0. && h > 0., "test window has a non-zero viewport");
    let expected = crate::canvas::camera::home_size(chrome::canvas_rect(w, h));
    let r = rect_of(&wb, cx, 1);
    assert_eq!(
        (r.w, r.h),
        expected,
        "first refresh sizes the loaded chat to the viewport, not the fallback"
    );
    // A transient 0x0 viewport leaves `new_chat_size` untouched.
    cx.simulate_resize(gpui::size(px(0.), px(0.)));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert_eq!(
            t.live_ref().unwrap().ui.new_chat_size,
            Some(expected),
            "0x0 viewport must not overwrite new_chat_size"
        );
    });
}

/// A drag let go outside the window: the compositor sends the release at a point outside it, where
/// no element is hovered. It still ends as a saved move that `u` takes back.
#[gpui::test]
fn a_drag_released_outside_the_window_is_saved_and_undone(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let m = Modifiers::default();
    sent(&wb, cx);
    let head = head_of(cx, 1).center();
    cx.simulate_mouse_move(head, None, m);
    cx.simulate_mouse_down(head, MouseButton::Left, m);
    cx.simulate_mouse_move(head + point(px(40.), px(30.)), Some(MouseButton::Left), m);
    let (w, h) = cx.update(|w, _| size_f(w.viewport_size()));
    let out = point(px(w + 200.), px(h / 2.));
    cx.simulate_mouse_up(out, MouseButton::Left, m);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert!(t.win_hold.is_none(), "the release ended the hold");
        assert!(t.live_ref().unwrap().ui.section_hold.is_none());
    });
    assert_eq!(sections(&sent(&wb, cx)).len(), 1, "the move is saved");
    cx.simulate_keystrokes("u");
    assert_eq!(sections(&sent(&wb, cx)).len(), 1, "u puts it back");
}

/// R-A2 #2: a release the app never got (a compositor grab took the pointer): the next pointer
/// move with no left button pressed must end an active `Hold::Resize` or
/// `Hold::Move` so it does not stay stuck.
#[gpui::test]
fn pointer_move_without_left_button_ends_stuck_resize_and_move_holds(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let id: WinId = 1;
    let m = Modifiers::default();
    sent(&wb, cx);

    // 1. A stuck section resize: press its corner, move while held, then move with no button pressed.
    let corner = cx.debug_bounds("section-Corner").unwrap().center();
    cx.simulate_mouse_move(corner, None, m);
    cx.simulate_mouse_down(corner, MouseButton::Left, m);
    cx.simulate_mouse_move(corner + point(px(40.), px(30.)), Some(MouseButton::Left), m);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| assert!(t.win_hold.is_some()));
    // No mouse_up: simulate re-entering with no button pressed.
    cx.simulate_mouse_move(corner + point(px(10.), px(10.)), None, m);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert!(
            t.win_hold.is_none(),
            "resize hold ended on move without Left"
        );
        assert!(t.live_ref().unwrap().ui.section_hold.is_none());
    });
    assert_eq!(sections(&sent(&wb, cx)).len(), 1, "resize committed once");

    // 2. A stuck section move: press the chat's head, move while held, then move with no button pressed.
    let head = head_of(cx, id).center();
    cx.simulate_mouse_move(head, None, m);
    cx.simulate_mouse_down(head, MouseButton::Left, m);
    cx.simulate_mouse_move(head + point(px(40.), px(30.)), Some(MouseButton::Left), m);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| assert!(t.win_hold.is_some()));
    cx.simulate_mouse_move(head + point(px(10.), px(10.)), None, m);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert!(t.win_hold.is_none(), "move hold ended on move without Left");
        assert!(t.live_ref().unwrap().ui.section_hold.is_none());
    });
    assert_eq!(sections(&sent(&wb, cx)).len(), 1, "move committed once");
}

/// R-A2 #3 (already guarded by `sync.rs:94-97`): camera `follow` must not pan or glide while
/// a window hold (`Hold::Resize` / `Hold::Section`) is active, even when resizing past the
/// viewport edge.
#[gpui::test]
fn camera_does_not_follow_while_a_window_hold_is_active(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    wb.update(cx, |t, _| t.glide = None);
    let cam_before = wb.read_with(cx, |t, _| t.camera);
    let corner = cx.debug_bounds("section-Corner").unwrap().center();
    let m = Modifiers::default();
    cx.simulate_mouse_move(corner, None, m);
    cx.simulate_mouse_down(corner, MouseButton::Left, m);
    // Drag far past the bottom-right viewport edge so `Follow::step` would pan if unguarded.
    let far = corner + point(px(500.), px(500.));
    cx.simulate_mouse_move(far, Some(MouseButton::Left), m);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert!(t.win_hold.is_some(), "hold is active");
        assert!(t.glide.is_none(), "follow must not start a glide mid-hold");
        assert_eq!(
            t.camera, cam_before,
            "camera must not pan while a hold is active"
        );
    });
    cx.simulate_mouse_up(far, MouseButton::Left, m);
    cx.run_until_parked();
}

/// R-A2 #6: `0` (`zoom_step(0.)` / `clear_positions`) while holding a section's edge or a chat's
/// head cancels the hold and drops what it changed on screen, so a later held move does not
/// put it back and the release saves nothing.
#[gpui::test]
fn the_zoom_reset_clears_an_active_hold(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let m = Modifiers::default();
    sent(&wb, cx);
    for corner in [true, false] {
        // Where the grip is now: each `0` moves the camera.
        let at = match corner {
            true => cx.debug_bounds("section-Corner").unwrap().center(),
            false => head_of(cx, 1).center(),
        };
        cx.simulate_mouse_move(at, None, m);
        cx.simulate_mouse_down(at, MouseButton::Left, m);
        cx.simulate_mouse_move(at + point(px(30.), px(20.)), Some(MouseButton::Left), m);
        cx.run_until_parked();
        wb.read_with(cx, |t, _| assert!(t.win_hold.is_some()));
        wb.update_in(cx, |t, w, cx| t.zoom_step(0., w, cx));
        cx.simulate_mouse_move(at + point(px(60.), px(40.)), Some(MouseButton::Left), m);
        cx.run_until_parked();
        wb.read_with(cx, |t, _| {
            assert!(t.win_hold.is_none(), "0 clears the hold");
            assert!(
                t.live_ref().unwrap().ui.section_hold.is_none(),
                "a held move after 0 puts nothing back"
            );
        });
        cx.simulate_mouse_up(at + point(px(60.), px(40.)), MouseButton::Left, m);
        cx.run_until_parked();
    }
    assert!(sections(&sent(&wb, cx)).is_empty(), "nothing saved");
}

/// R-A3 #3: Esc, starting a rename, and leaving the canvas (Tab to Hub) must cancel an active
/// hold without saving, and moving over the Hub must not drag hidden canvas windows.
#[gpui::test]
fn esc_rename_and_leaving_canvas_cancel_active_hold_without_saving(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let m = Modifiers::default();
    sent(&wb, cx);

    // 1. Esc mid-drag cancels the hold without saving.
    let head = head_of(cx, 1).center();
    cx.simulate_mouse_move(head, None, m);
    cx.simulate_mouse_down(head, MouseButton::Left, m);
    cx.simulate_mouse_move(head + point(px(40.), px(30.)), Some(MouseButton::Left), m);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert!(t.win_hold.is_some());
        assert!(t.live_ref().unwrap().ui.section_hold.is_some());
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert!(t.win_hold.is_none(), "Esc must cancel an active hold");
        assert!(
            t.live_ref().unwrap().ui.section_hold.is_none(),
            "Esc must drop the held section"
        );
    });
    cx.simulate_mouse_up(head + point(px(40.), px(30.)), MouseButton::Left, m);
    cx.run_until_parked();
    assert!(
        sections(&sent(&wb, cx)).is_empty(),
        "Esc-cancelled drag must not save"
    );

    // 2. start_rename mid-drag cancels the hold without saving.
    let head = head_of(cx, 1).center();
    cx.simulate_mouse_move(head, None, m);
    cx.simulate_mouse_down(head, MouseButton::Left, m);
    cx.simulate_mouse_move(head + point(px(40.), px(30.)), Some(MouseButton::Left), m);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| assert!(t.win_hold.is_some()));
    wb.update_in(cx, |t, w, cx| t.start_rename(1, w, cx));
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert!(t.win_hold.is_none(), "start_rename must cancel active hold");
        assert!(
            t.live_ref().unwrap().ui.section_hold.is_none(),
            "start_rename must drop the held section"
        );
    });
    wb.update_in(cx, |t, w, cx| t.finish_rename(None, w, cx));
    cx.simulate_mouse_up(head + point(px(40.), px(30.)), MouseButton::Left, m);
    cx.run_until_parked();
    assert!(
        sections(&sent(&wb, cx)).is_empty(),
        "rename-cancelled drag must not save"
    );

    // 3. Leaving the canvas (Tab to Hub) cancels the hold without saving, before any frame is
    // drawn (R-A5): a release right after Tab saves nothing.
    let head = head_of(cx, 1).center();
    cx.simulate_mouse_move(head, None, m);
    cx.simulate_mouse_down(head, MouseButton::Left, m);
    cx.simulate_mouse_move(head + point(px(40.), px(30.)), Some(MouseButton::Left), m);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| assert!(t.win_hold.is_some()));
    // Tab lets the held window go at once, before any frame is drawn: a release then saves
    // nothing.
    cx.update(|w, cx| {
        w.dispatch_keystroke(gpui::Keystroke::parse("tab").unwrap(), cx);
        assert!(wb.read(cx).win_hold.is_none(), "Tab let the held window go");
    });
    cx.simulate_mouse_up(head + point(px(40.), px(30.)), MouseButton::Left, m);
    cx.run_until_parked();
    assert!(
        sections(&sent(&wb, cx)).is_empty(),
        "a release after Tab must not save"
    );
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    // Dragging on the Hub does not move windows.
    let head = head_of(cx, 1).center();
    cx.simulate_mouse_move(head, None, m);
    cx.simulate_mouse_down(head, MouseButton::Left, m);
    cx.simulate_mouse_move(head + point(px(40.), px(30.)), Some(MouseButton::Left), m);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| assert!(t.win_hold.is_some()));
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    cx.simulate_mouse_move(head + point(px(90.), px(70.)), Some(MouseButton::Left), m);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert!(!t.on_canvas(), "Tab left the canvas for the Hub");
        assert!(
            t.win_hold.is_none(),
            "leaving canvas must cancel active hold"
        );
        assert!(
            t.live_ref().unwrap().ui.section_hold.is_none(),
            "dragging over Hub must not move hidden canvas windows"
        );
    });
    cx.simulate_mouse_up(head + point(px(90.), px(70.)), MouseButton::Left, m);
    cx.run_until_parked();
    assert!(
        sections(&sent(&wb, cx)).is_empty(),
        "canvas-leave-cancelled drag must not save"
    );
}

/// R-A3 #1 (capture_any_mouse_down guard): a missed left release followed directly by a new
/// left mouse-down (with no intervening move) must end the stale hold before the new press.
#[gpui::test]
fn missed_release_followed_by_new_left_press_ends_stale_hold(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let m = Modifiers::default();
    sent(&wb, cx);

    let head = head_of(cx, 1).center();
    cx.simulate_mouse_move(head, None, m);
    cx.simulate_mouse_down(head, MouseButton::Left, m);
    cx.simulate_mouse_move(head + point(px(40.), px(30.)), Some(MouseButton::Left), m);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| assert!(t.win_hold.is_some()));

    // No mouse_up and no mouse_move without Left: a fresh left press on bare canvas arrives.
    let bare = point(px(10.), px(10.));
    cx.simulate_mouse_down(bare, MouseButton::Left, m);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert!(
            t.win_hold.is_none(),
            "a new left press must end any stale hold"
        );
        assert!(t.live_ref().unwrap().ui.section_hold.is_none());
    });
    assert_eq!(sections(&sent(&wb, cx)).len(), 1, "stale hold saved once");
}

/// R-A3 #2: clicking then immediately dragging by the title or tab (within the double-click
/// window) must save the move without also opening rename or toggling Focus; double-clicking
/// the title with 1-2 px hand jitter must open rename without saving a spurious move.
#[gpui::test]
fn drag_by_title_or_tab_does_not_fire_double_click_and_jitter_is_not_a_move(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_live(cx);
    let m = Modifiers::default();
    sent(&wb, cx);
    let down = |cx: &mut VisualTestContext, at: Point<Pixels>, click_count: usize| {
        cx.simulate_event(gpui::MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: m,
            click_count,
            first_mouse: false,
        });
    };
    let up = |cx: &mut VisualTestContext, at: Point<Pixels>, click_count: usize| {
        cx.simulate_event(gpui::MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: m,
            click_count,
        });
    };

    // (a1) Click then immediately drag on win-title: saves move, does not open rename.
    let title = cx.debug_bounds("win-title").unwrap().center();
    cx.simulate_mouse_move(title, None, m);
    down(cx, title, 1);
    up(cx, title, 1);
    down(cx, title, 2);
    let dropped = title + point(px(120.), px(60.));
    cx.simulate_mouse_move(dropped, Some(MouseButton::Left), m);
    cx.run_until_parked();
    up(cx, dropped, 2);
    cx.run_until_parked();
    assert_eq!(sections(&sent(&wb, cx)).len(), 1, "title drag saved move");
    wb.read_with(cx, |t, _| {
        assert!(t.renaming.is_none(), "title drag must not open rename");
        assert!(
            !t.suppress_head_click,
            "the release's click took the suppression"
        );
        assert!(
            !t.live_ref().unwrap().ui.focus,
            "title drag must not toggle Focus"
        );
    });

    // (a2) Click then immediately drag on win-tab (outside win-title): saves move, no Focus.
    let tb = cx.debug_bounds("win-title").unwrap();
    let tab = point(tb.right() + px(12.), tb.center().y);
    cx.simulate_mouse_move(tab, None, m);
    down(cx, tab, 1);
    up(cx, tab, 1);
    down(cx, tab, 2);
    let dropped = tab + point(px(80.), px(40.));
    cx.simulate_mouse_move(dropped, Some(MouseButton::Left), m);
    cx.run_until_parked();
    up(cx, dropped, 2);
    cx.run_until_parked();
    assert_eq!(sections(&sent(&wb, cx)).len(), 1, "tab drag saved move");
    wb.read_with(cx, |t, _| {
        assert!(
            !t.live_ref().unwrap().ui.focus,
            "tab drag must not toggle Focus"
        );
        assert!(t.renaming.is_none(), "tab drag must not open rename");
    });

    // (b) Double-click on win-title with 2x1 px hand jitter: opens rename, saves NO move.
    let title = cx.debug_bounds("win-title").unwrap().center();
    cx.simulate_mouse_move(title, None, m);
    down(cx, title, 1);
    up(cx, title, 1);
    down(cx, title, 2);
    let jitter = title + point(px(2.), px(1.));
    cx.simulate_mouse_move(jitter, Some(MouseButton::Left), m);
    cx.run_until_parked();
    up(cx, jitter, 2);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert!(
            t.renaming.is_some(),
            "double-click with 2x1 px jitter must open rename"
        );
    });
    assert!(
        sections(&sent(&wb, cx)).is_empty(),
        "double-click with 2x1 px jitter must not save a spurious move"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    // (b2) Double-click on win-tab with 2x1 px jitter: opens rename too (a tile's whole tab is
    // its name, artifact `3064c138`), saves NO move.
    let tb = cx.debug_bounds("win-title").unwrap();
    let tab = point(tb.right() + px(12.), tb.center().y);
    cx.simulate_mouse_move(tab, None, m);
    down(cx, tab, 1);
    up(cx, tab, 1);
    down(cx, tab, 2);
    let jitter = tab + point(px(2.), px(1.));
    cx.simulate_mouse_move(jitter, Some(MouseButton::Left), m);
    cx.run_until_parked();
    up(cx, jitter, 2);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert!(t.renaming.is_some(), "tab double-click opens rename");
    });
    assert!(sections(&sent(&wb, cx)).is_empty());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    // (c) R-A5: click, press again and drag 10 px on win-title, Esc (the window snaps back),
    // release still on the title: the cancelled drag's release opens no rename.
    let title = cx.debug_bounds("win-title").unwrap().center();
    cx.simulate_mouse_move(title, None, m);
    down(cx, title, 1);
    up(cx, title, 1);
    down(cx, title, 2);
    let moved = title + point(px(10.), px(0.));
    cx.simulate_mouse_move(moved, Some(MouseButton::Left), m);
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    up(cx, moved, 2);
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        assert!(t.win_hold.is_none());
        assert!(
            t.renaming.is_none(),
            "a cancelled drag's release must not rename"
        );
    });
    assert!(sections(&sent(&wb, cx)).is_empty());
}

/// R-A3 #5: grabbing a head mid-glide stops the glide (like a pan or a minimap drag), so the
/// camera does not slide on under the held window and pull it off the pointer.
#[gpui::test]
fn grabbing_a_head_stops_a_camera_glide(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let at = head_of(cx, 1).center();
    wb.update(cx, |t, cx| {
        let shown = ((t.camera.pan.x, t.camera.pan.y), t.camera.zoom);
        let to = ((shown.0.0 + 300., shown.0.1), shown.1 * 0.8);
        t.glide = Some(Glide::retarget(None, shown, to, t.now_ms(), 180.));
        t.camera_auto = true;
        t.start_hold(1, clerse_theme::components::HitZone::Head, at, cx);
        assert!(matches!(
            t.win_hold,
            Some(crate::canvas::drag::Hold::Section(_))
        ));
        assert!(t.glide.is_none(), "the grab stops the glide");
        assert!(!t.camera_auto, "the camera is the user's again");
    });
}

/// Where the selected window's text box is, from 0 at the window's top to 1 at its foot.
fn box_at(cx: &mut VisualTestContext, win: &'static str) -> f32 {
    draw(cx);
    let field = cx.debug_bounds("note-editor").expect("the text box");
    let win = cx.debug_bounds(win).expect("the window");
    (field.center().y - win.top()) / win.size.height
}

/// A new branch has its text box at the foot from the start, its answers come above it; only a new
/// chat asks what to work on. Send has its colour in the selected window only.
#[gpui::test]
fn a_new_branch_starts_with_its_text_box_at_the_foot(cx: &mut TestAppContext) {
    let (wb, cx) = super::sections::open_small(cx);
    super::sections::with_branches(&wb, cx, &[3]);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(3));
        l.dirty = true;
    });
    super::sections::settle(&wb, cx);
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 3).unwrap();
        assert_eq!(w.pane, Some(crate::chat::pane::WindowKind::Branch));
        assert!(matches!(&w.body, Body::Thread { items, .. } if items.is_empty()));
    });
    // Fading in, its colours are not yet the ones looked for.
    wb.update(cx, |t, cx| {
        for w in t.windows.values() {
            w.update(cx, |w, _| w.stand());
        }
    });
    let at = box_at(cx, "win-3");
    assert!(at > 0.75, "{at}");
    let grey = clerse_theme::tokens::color(clerse_theme::tokens::SEND_QUIET);
    let grey = format!("Solid({grey:?})");
    let drawn = cx.scene().iter().filter(|l| l.contains(&grey)).count();
    assert_eq!(drawn, 1, "the chat's Send is grey, the branch's is not");

    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes.clear();
        l.dirty = true;
    });
    super::sections::settle(&wb, cx);
    let new = wb.read_with(cx, |t, _| t.scene.selected).unwrap();
    let at = box_at(cx, Box::leak(format!("win-{new}").into_boxed_str()));
    assert!((0.4..0.7).contains(&at), "a new chat: {at}");
}
