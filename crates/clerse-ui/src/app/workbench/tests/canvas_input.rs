use super::*;
use gpui::ScrollHandle;

#[gpui::test]
fn the_rail_logo_opens_the_menu_like_tab(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let b = cx.debug_bounds("rail-Home").expect("the rail logo");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    assert_eq!(view_of(&wb, cx), View::Menu);
}

#[gpui::test]
fn the_fixture_fits_the_window_until_the_user_moves_the_camera(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    let cam = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.camera);
    let resize = |cx: &mut VisualTestContext, w: f32, h: f32| {
        cx.simulate_resize(gpui::size(px(w), px(h)));
        cx.run_until_parked();
    };
    for (w, h) in [(2240., 1300.), (1000., 640.), (1280., 800.), (1600., 1000.)] {
        resize(cx, w, h);
        let ((x, y), z) = fit::initial_camera(chrome::canvas_rect(w, h));
        assert_eq!(
            cam(cx),
            Camera {
                pan: point(x, y),
                zoom: z
            },
            "{w}"
        );
    }
    assert_eq!(
        cam(cx),
        Camera {
            pan: point(0., 0.),
            zoom: 1.
        },
        "design: the mockup"
    );
    // The user zooms in past the fit (the section no longer shows whole): from now on a resize
    // keeps the centre point and never zooms. (A camera still showing the selected chat's section
    // whole refits it instead: `camera::resized`, owner 2026-12-20.)
    let c = chrome::canvas_rect(1600., 1000.);
    wb.update(cx, |t, cx| {
        t.set_zoom(1.6, point(c.x + c.w / 2., c.y + c.h / 2.), cx)
    });
    let before = cam(cx);
    resize(cx, 1000., 640.);
    let after = cam(cx);
    assert_eq!(after.zoom, before.zoom);
    let (a, b) = (c, chrome::canvas_rect(1000., 640.));
    let centre = |c: Rect, cam: Camera| {
        (
            (c.x + c.w / 2. - cam.pan.x) / cam.zoom,
            (c.y + c.h / 2. - cam.pan.y) / cam.zoom,
        )
    };
    let (p, q) = (centre(a, before), centre(b, after));
    assert!(
        (p.0 - q.0).abs() < 1e-3 && (p.1 - q.1).abs() < 1e-3,
        "{p:?} {q:?}"
    );
}

#[gpui::test]
fn only_the_selected_window_has_the_full_composer(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    assert_eq!(full_windows(&wb, cx), vec![1]);
    // The cursor rests on window 1's last message; j moves into window 2, which takes over.
    cx.simulate_keystrokes("j");
    wb.read_with(cx, |t, _| {
        assert_eq!(t.scene.selected, Some(2));
        assert_eq!(t.scene.validate(), Ok(()));
        assert_eq!(t.scene.crumb[2].text, "restart");
    });
    assert_eq!(full_windows(&wb, cx), vec![2]);
    cx.simulate_keystrokes("k");
    assert_eq!(full_windows(&wb, cx), vec![1]);
}

#[gpui::test]
fn typing_in_the_composer_does_not_trigger_canvas_keys(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    let before = wb.read_with(cx, |t, _| {
        (t.cursor, t.camera, t.scene.minimap, t.hidden.len())
    });
    cx.simulate_keystrokes("enter");
    let input = wb.read_with(cx, |t, _| t.input.clone());
    assert!(
        cx.update(|w, cx| input.read(cx).focus.is_focused(w)),
        "enter focuses the input"
    );
    cx.simulate_input("jk-0mo hl");
    assert_eq!(
        input.read_with(cx, |i, _| i.text().to_string()),
        "jk-0mo hl"
    );
    let after = wb.read_with(cx, |t, _| {
        (t.cursor, t.camera, t.scene.minimap, t.hidden.len())
    });
    assert_eq!(before, after, "no canvas key fired while typing");
    // Enter in the input submits (fixture mode: clears); Esc returns to the canvas keys.
    cx.simulate_keystrokes("enter");
    assert_eq!(input.read_with(cx, |i, _| i.text().to_string()), "");
    cx.simulate_keystrokes("escape j");
    assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(2));
}

#[gpui::test]
fn wheel_over_a_window_scrolls_it_not_the_canvas(cx: &mut TestAppContext) {
    let mut scene = fixtures::load("canvas-1").unwrap();
    // Make window 1 overflow whatever the test text metrics are.
    if let Body::Thread { items, .. } =
        &mut scene.windows.iter_mut().find(|w| w.id == 1).unwrap().body
    {
        for _ in 0..30 {
            items.push(Item::user(crate::markdown::paragraph(vec![Span::plain(
                "more text to scroll",
            )])));
        }
    }
    let (wb, cx) = open(scene, cx);
    let wheel = |at, dy: f32| gpui::ScrollWheelEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
    };
    let body = wb.read_with(cx, |t, _| {
        t.anchors.borrow()[&crate::chat::window::Anchor::Body(1)]
    });
    let pan0 = wb.read_with(cx, |t, _| t.camera.pan);
    cx.simulate_event(wheel(body.center(), -60.));
    let off = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).scroll.offset());
    assert!(off.y < px(0.), "window body scrolled: {off:?}");
    assert_eq!(
        wb.read_with(cx, |t, _| t.camera.pan),
        pan0,
        "canvas did not pan"
    );
    // The same wheel over empty canvas (left of the main window) pans instead.
    cx.simulate_event(wheel(point(px(355.), px(700.)), -50.));
    assert_eq!(wb.read_with(cx, |t, _| t.camera.pan.y), pan0.y - 50.);
}

/// A file View whose lines are wider than its card scrolls sideways (the page's `white-space: pre`
/// in an `overflow: auto` body): by a sideways swipe, and by Shift + wheel; a plain wheel still
/// scrolls it down and leaves it where it is sideways.
#[gpui::test]
fn a_file_view_wider_than_its_card_scrolls_sideways(cx: &mut TestAppContext) {
    let mut scene = fixtures::load("canvas-cards").unwrap();
    let file = scene
        .windows
        .iter_mut()
        .find(|w| matches!(w.body, Body::Code { .. }))
        .unwrap();
    let id = file.id;
    if let Body::Code { lines, .. } = &mut file.body {
        let long = format!("// {}", "a very long line of prose ".repeat(30));
        let more = (0..60).map(|i| format!("// filler {i}"));
        *lines = (lines.iter().cloned().chain([long]).chain(more)).collect();
    }
    let (wb, cx) = open(scene, cx);
    let at = wb.read_with(cx, |t, cx| t.windows[&id].read(cx).scroll.bounds().center());
    let offset = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| t.windows[&id].read(cx).scroll.offset())
    };
    let max_w = wb.read_with(cx, |t, cx| {
        t.windows[&id].read(cx).scroll.max_offset().width
    });
    assert!(
        max_w > px(200.),
        "the long line makes it scrollable: {max_w:?}"
    );
    let wheel = |dx: f32, dy: f32, shift: bool| gpui::ScrollWheelEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
        modifiers: Modifiers {
            shift,
            ..Default::default()
        },
        touch_phase: TouchPhase::Moved,
    };
    cx.simulate_event(wheel(-80., 0., false));
    assert_eq!(offset(cx).x, px(-80.), "a sideways swipe");
    cx.simulate_event(wheel(0., -40., true));
    assert_eq!(offset(cx).x, px(-120.), "shift + wheel down goes right");
    assert_eq!(offset(cx).y, px(0.), "and not down");
    cx.simulate_event(wheel(0., -30., false));
    assert_eq!(
        offset(cx).x,
        px(-120.),
        "a plain wheel leaves the sideways place"
    );
    assert!(offset(cx).y < px(0.), "it scrolls down");
    draw(cx);
    assert_eq!(offset(cx).y, px(-30.), "and stays there in the next frame");
}

/// The head of a diff is as wide as its card, however long the change under it is.
#[gpui::test]
fn the_head_of_a_diff_is_as_wide_as_its_card(cx: &mut TestAppContext) {
    let scene = fixtures::load("canvas-diff").unwrap();
    let diff = |w: &&crate::canvas::scene::Win| matches!(w.body, Body::Unified { .. });
    let id = scene.windows.iter().find(diff).unwrap().id;
    let (wb, cx) = open(scene, cx);
    let width = wb.read_with(cx, |t, cx| {
        t.windows[&id].read(cx).scroll.bounds().size.width
    });
    let head = cx.debug_bounds("diff-head").expect("the head").size.width;
    assert_eq!(head, width);
}

/// R32: a file that is new or gone has one side, and that takes the card's whole width: lines that
/// fit there do not wrap. A change has two.
#[gpui::test]
fn a_diff_with_one_side_is_one_column(cx: &mut TestAppContext) {
    let text = format!("{}\n", "x".repeat(60)).repeat(100);
    let changed = text.replace('x', "y");
    let mut height = |old: &str, new: &str| {
        let mut scene = fixtures::load("canvas-diff").unwrap();
        let diff = |w: &&mut Win| matches!(w.body, Body::Unified { .. });
        let w = scene.windows.iter_mut().find(diff).unwrap();
        w.rect.w = 640.;
        let id = w.id;
        if let Body::Unified { rows, .. } = &mut w.body {
            *rows = crate::derive::unified(old, new).into();
        }
        let (wb, cx) = open(scene, cx);
        wb.read_with(cx, |t, cx| {
            let w = t.windows[&id].read(cx);
            w.scroll.max_offset().height / t.camera.zoom
        })
    };
    let (new, gone) = (height("", &text), height(&text, ""));
    let both = height(&text, &changed);
    assert!(new * 1.6 < both, "a new file: {new:?}, a change: {both:?}");
    assert!(
        (gone - new).abs() < px(2.),
        "a deleted one: {gone:?}, {new:?}"
    );
}

#[gpui::test]
fn zoom_keys(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    // What the bottom bar shows. canvas-1's mockup labels its natural size 72%.
    let label = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| chrome::zoom_label(&t.scene, t.camera))
    };
    cx.simulate_keystrokes("0");
    assert_eq!(wb.read_with(cx, |t, _| t.camera.zoom), 1.);
    assert_eq!(label(cx), 72);
    // From in between, a key lands on the next multiple of 10; from there, 10% steps.
    cx.simulate_keystrokes("-");
    assert_eq!(label(cx), 70);
    cx.simulate_keystrokes("-");
    assert_eq!(label(cx), 60);
    cx.simulate_keystrokes("+ +");
    assert_eq!(label(cx), 80);
    // Ctrl-wheel stays smooth (87%); the keys snap from wherever it left the zoom.
    let at = point(400., 300.);
    wb.update(cx, |t, cx| t.set_zoom(0.87 / 0.72, at, cx));
    assert_eq!(label(cx), 87);
    cx.simulate_keystrokes("-");
    assert_eq!(label(cx), 80);
    wb.update(cx, |t, cx| t.set_zoom(0.87 / 0.72, at, cx));
    cx.simulate_keystrokes("+");
    assert_eq!(label(cx), 90);
    cx.simulate_keystrokes("0");
    assert_eq!(wb.read_with(cx, |t, _| t.camera.zoom), 1.);
}

#[gpui::test]
fn each_window_keeps_its_own_draft(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    let input = wb.read_with(cx, |t, _| t.input.clone());
    let text = |cx: &mut VisualTestContext| input.read_with(cx, |i, _| i.text().to_string());
    // Type in window 1 (A), then select window 2 (B): B starts empty.
    cx.simulate_keystrokes("enter");
    cx.simulate_input("draft for A");
    cx.simulate_keystrokes("escape j");
    assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(2));
    assert_eq!(text(cx), "");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("for B");
    // Back to A: its text is restored; B's is kept for later.
    cx.simulate_keystrokes("escape k");
    assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(1));
    assert_eq!(text(cx), "draft for A");
    cx.simulate_keystrokes("j");
    assert_eq!(text(cx), "for B");
}

// ------------------------------------------------------------ mouse

#[gpui::test]
fn middle_drag_pans_from_anywhere_left_drag_only_from_bare_canvas(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    let pan = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.camera.pan);
    let none = Modifiers::default();
    let body = wb.read_with(cx, |t, _| t.anchors.borrow()[&Anchor::Body(1)].center());
    let to = body + point(px(40.), px(-25.));
    let pan0 = pan(cx);
    // Over a window: the middle button pans the canvas...
    cx.simulate_mouse_down(body, MouseButton::Middle, none);
    cx.simulate_mouse_move(to, MouseButton::Middle, none);
    assert_eq!(pan(cx), pan0 + point(40., -25.));
    // ...until it is released.
    cx.simulate_mouse_up(to, MouseButton::Middle, none);
    cx.simulate_mouse_move(body, MouseButton::Middle, none);
    assert_eq!(pan(cx), pan0 + point(40., -25.));
    // The left button over a window still belongs to the window.
    cx.simulate_mouse_down(body, MouseButton::Left, none);
    cx.simulate_mouse_move(to, MouseButton::Left, none);
    cx.simulate_mouse_up(to, MouseButton::Left, none);
    assert_eq!(pan(cx), pan0 + point(40., -25.));
    // On bare canvas (left of the main window) both buttons pan.
    let bare = point(px(355.), px(700.));
    for button in [MouseButton::Left, MouseButton::Middle] {
        let before = pan(cx);
        cx.simulate_mouse_down(bare, button, none);
        cx.simulate_mouse_move(bare + point(px(-10.), px(30.)), button, none);
        cx.simulate_mouse_up(bare + point(px(-10.), px(30.)), button, none);
        assert_eq!(pan(cx), before + point(-10., 30.), "{button:?}");
    }
}

#[gpui::test]
fn shift_left_drag_pans_from_anywhere_but_a_text_field(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    let pan = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.camera.pan);
    let none = Modifiers::default();
    let shift = Modifiers::shift();
    let by = point(px(40.), px(-25.));
    let drag = |cx: &mut VisualTestContext, from: Point<Pixels>, m: Modifiers| {
        cx.simulate_mouse_down(from, MouseButton::Left, m);
        cx.simulate_mouse_move(from + by, MouseButton::Left, m);
        cx.simulate_mouse_up(from + by, MouseButton::Left, m);
    };
    let body = wb.read_with(cx, |t, _| t.anchors.borrow()[&Anchor::Body(1)].center());
    let pan0 = pan(cx);
    // Plain left-drag over a window stays the window's.
    drag(cx, body, none);
    assert_eq!(pan(cx), pan0);
    // Shift pans over it, and the release is not left armed for a later plain drag.
    drag(cx, body, shift);
    assert_eq!(pan(cx), pan0 + point(40., -25.));
    drag(cx, body, none);
    assert_eq!(pan(cx), pan0 + point(40., -25.));
    // A press in the composer is a text press, not a pan.
    draw(cx);
    let field = wb.read_with(cx, |t, cx| t.input.read(cx).bounds);
    assert!(field.size.width > px(0.), "composer was painted");
    drag(cx, field.center(), shift);
    assert_eq!(pan(cx), pan0 + point(40., -25.));
}

/// Shift is only a pan key on the canvas itself: a shift+click on the bar or the rail is
/// still a click.
fn shift_click(cx: &mut VisualTestContext, sel: &'static str) {
    draw(cx);
    let at = cx
        .debug_bounds(sel)
        .unwrap_or_else(|| panic!("{sel}"))
        .center();
    cx.simulate_mouse_move(at, None, Modifiers::shift());
    cx.simulate_click(at, Modifiers::shift());
    cx.run_until_parked();
}

#[gpui::test]
fn shift_click_reaches_the_bar(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let z0 = wb.read_with(cx, |t, _| t.camera.zoom);
    shift_click(cx, "bar-ZoomIn");
    assert!(wb.read_with(cx, |t, _| t.camera.zoom) > z0);
}

#[gpui::test]
fn a_closed_path_field_leaves_no_dead_shift_pan_zone(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.simulate_keystrokes("ctrl-n");
    draw(cx);
    let at = wb.read_with(cx, |t, cx| t.path_input.read(cx).bounds);
    assert!(at.size.width > px(0.), "the path field was painted");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(
        wb.read_with(cx, |t, cx| t.path_input.read(cx).bounds.size.width),
        px(0.)
    );
}

/// The dot stream through real mouse events. What it looks like is not checked here (nor in
/// the headless shots, which have no pointer): only which dots are lit, and when.
#[gpui::test]
fn the_pointer_lights_grid_dots_on_bare_canvas_only(cx: &mut TestAppContext) {
    if clerse_theme::motion::disabled() {
        return; // This is about motion; without it: `motion_off::the_grid_dots_stop`.
    }
    use std::time::Duration;
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let none = Modifiers::default();
    let lit =
        |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.stream.lit(t.now_ms() / 1e3).len());
    // The stream reads the workbench clock. Pin it, so a slow test run cannot look like a
    // pointer that paused or dots that faded: it moves only where the test says.
    let hold_clock = |cx: &mut VisualTestContext| {
        wb.update(cx, |t, _| t.frozen_ms = Some(0.));
    };
    // A frame at `d` on the clock (and it stays at `d`): the window draws again.
    let frame_at = |cx: &mut VisualTestContext, d: Duration| {
        wb.update(cx, |t, _| t.frozen_ms = Some(d.as_secs_f64() * 1e3));
        draw(cx);
    };
    let seen = |cx: &mut VisualTestContext, at| cx.update(|w, cx| wb.read(cx).stream_point(at, w));
    hold_clock(cx);
    assert_eq!(lit(cx), 0, "nothing at rest");

    // A stroke down the bare canvas left of the main window lights dots behind the pointer.
    let a = point(px(355.), px(640.));
    cx.simulate_mouse_move(a, None, none);
    cx.simulate_mouse_move(a + point(px(0.), px(200.)), None, none);
    frame_at(cx, Duration::from_millis(30));
    assert!(lit(cx) > 0, "dots are lit");

    // Over a window, or on the bottom bar, the stream lets go...
    let body = wb.read_with(cx, |t, _| t.anchors.borrow()[&Anchor::Body(1)].center());
    cx.simulate_mouse_move(body, None, none);
    assert!(seen(cx, body).is_none(), "not over a window");
    assert!(
        seen(cx, point(px(930.), px(955.))).is_none(),
        "not on the bar"
    );
    assert!(seen(cx, a).is_some());
    // ...what was lit fades out, and then no more frames are asked for.
    frame_at(cx, Duration::from_secs(5));
    assert_eq!(lit(cx), 0);
    assert!(!wb.update(cx, |t, _| t.stream.step(t.now_ms() / 1e3)));

    // A click on bare canvas splashes at once; a click on a window does not.
    hold_clock(cx);
    cx.simulate_mouse_down(body, MouseButton::Left, none);
    cx.simulate_mouse_up(body, MouseButton::Left, none);
    assert_eq!(lit(cx), 0);
    cx.simulate_mouse_down(a, MouseButton::Left, none);
    cx.simulate_mouse_up(a, MouseButton::Left, none);
    assert!(lit(cx) > 12, "a splash");

    // World space: zooming about the pointer leaves it on the same grid dot.
    let before = seen(cx, a).unwrap();
    wb.update(cx, |t, cx| t.set_zoom(0.5, point(355., 640.), cx));
    let after = seen(cx, a).unwrap();
    assert!((before.0 - after.0).abs() < 0.01 && (before.1 - after.1).abs() < 0.01);
}

/// The same through a live workbench (a chat the daemon serves, its section drawn): a stroke on
/// the bare canvas beside the section lights dots.
#[gpui::test]
fn the_pointer_lights_grid_dots_in_a_live_canvas(cx: &mut TestAppContext) {
    if clerse_theme::motion::disabled() {
        return; // This is about motion; without it: `motion_off::the_grid_dots_stop`.
    }
    use std::time::Duration;
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    draw(cx);
    let none = Modifiers::default();
    wb.update(cx, |t, _| t.frozen_ms = Some(0.));
    let a = point(px(100.), px(800.));
    let seen = cx.update(|w, cx| wb.read(cx).stream_point(a, w));
    assert!(seen.is_some(), "bare canvas at {a:?} lets the stream play");
    cx.simulate_mouse_move(a, None, none);
    cx.simulate_mouse_move(a + point(px(60.), px(-200.)), None, none);
    wb.update(cx, |t, _| {
        t.frozen_ms = Some(Duration::from_millis(30).as_secs_f64() * 1e3)
    });
    draw(cx);
    let lit = wb.read_with(cx, |t, _| t.stream.lit(t.now_ms() / 1e3).len());
    assert!(lit > 0, "dots are lit");
    // ...and the frame hands them to the painter: its layer stands in the tree. (A clock in the
    // wrong unit once made every dot older than its life there, and nothing was ever drawn.)
    assert!(
        cx.debug_bounds("dot-stream").is_some(),
        "the lit dots are drawn"
    );
}

#[gpui::test]
fn bottom_bar_and_minimap_clicks(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    cx.simulate_keystrokes("- -");
    click_on(cx, "bar-ZoomReset");
    assert_eq!(wb.read_with(cx, |t, _| t.camera.zoom), 1., "the % resets");
    // A press on the map centres the canvas there, through the map as it was drawn; the dash
    // folds the map to its tab, and the tab opens it again.
    let c = chrome::canvas_rect(1600., 1000.);
    let at = point(px(c.x + c.w - 150.), px(c.y + c.h - 60.));
    let drawn = wb.read_with(cx, |t, _| {
        let rects = crate::canvas::select::drawn_rects(&t.scene, &t.hidden);
        let (w, (right, bottom)) = (crate::canvas::fit::MAP_W, (c.x + c.w, c.y + c.h));
        let body = crate::canvas::scene::Rect {
            x: right - w + 10.,
            y: bottom - crate::canvas::fit::MAP_H + 34.,
            w: w - 20.,
            h: crate::canvas::fit::MAP_H - 44.,
        };
        let view = t.camera.visible(c);
        chrome::MapProjection::fit(body, rects.iter().map(|&(_, r)| r), view)
    });
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    // At the zoom the reset left.
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    let want = drawn.pan_to(c, zoom, (c.x + c.w - 150., c.y + c.h - 60.));
    assert_eq!(
        wb.read_with(cx, |t, _| (t.camera.pan.x, t.camera.pan.y)),
        want
    );
    click_on(cx, "minimap-hide");
    assert!(!wb.read_with(cx, |t, _| t.scene.minimap));
    click_on(cx, "minimap-open");
    assert!(wb.read_with(cx, |t, _| t.scene.minimap), "the tab opens it");
    // R-A8: the whole 88 x 44 tab is the button (artifact `.pmap.mini` onclick), its corner too.
    click_on(cx, "minimap-hide");
    let c = wb.read_with(cx, |t, _| t.last_canvas.unwrap());
    let corner = point(px(c.x + c.w - 4.), px(c.y + c.h - 4.));
    cx.simulate_mouse_down(corner, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(corner, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert!(
        wb.read_with(cx, |t, _| t.scene.minimap),
        "the tab's corner opens it"
    );
}

/// C3: the bottom bar holds Focus and the zoom; Section and Tidy are gone.
#[gpui::test]
fn the_bottom_bar_is_focus_and_zoom(cx: &mut TestAppContext) {
    let (_, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    for gone in ["bar-Section", "bar-Tidy"] {
        assert!(cx.debug_bounds(gone).is_none(), "{gone}");
    }
    for here in ["bar-Focus", "bar-ZoomOut", "bar-ZoomReset", "bar-ZoomIn"] {
        assert!(cx.debug_bounds(here).is_some(), "{here}");
    }
}

#[gpui::test]
fn nothing_folds_while_a_window_is_expanded(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let folded = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| t.live_ref().unwrap().ui.folded_chats.len())
    };
    cx.simulate_keystrokes("z p");
    assert_eq!(folded(&wb, cx), 0, "expanded: p does nothing");
    cx.simulate_keystrokes("z p");
    assert_eq!(folded(&wb, cx), 1, "back on the canvas: p folds");
}

#[gpui::test]
fn a_chat_windows_focus_button_flips_focus_like_z_and_stays_on_the_canvas(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let focus = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| t.live_ref().unwrap().ui.focus)
    };
    let win = wb.read_with(cx, |t, _| {
        *t.live_ref().unwrap().win_of_node.values().next().unwrap()
    });
    assert!(!focus(&wb, cx));
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Focus(win), w, cx));
    assert!(focus(&wb, cx), "the button expanded the window");
    assert_eq!(view_of(&wb, cx), View::Canvas);
    cx.simulate_keystrokes("z");
    assert!(!focus(&wb, cx), "z flips it back");
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Focus(win), w, cx));
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Focus(win), w, cx));
    assert!(!focus(&wb, cx), "two clicks are back where they started");
}

/// C28 (artifact `wsplash`): a key or a press on the launch splash skips it (it starts leaving),
/// and the key goes no further.
#[gpui::test]
fn a_key_or_a_press_skips_the_splash(cx: &mut TestAppContext) {
    if clerse_theme::motion::disabled() {
        return; // This is about motion; without it: `motion_off::no_splash_stands_in_the_way`.
    }
    use crate::chat::splash::SplashPhase;
    let (wb, cx) = open_live(cx);
    let phase = |cx: &mut VisualTestContext| {
        wb.update(cx, |t, cx| {
            let now = cx.background_executor().now();
            (t.splash.as_mut()).map(|s| s.phase(now, false))
        })
    };
    let show = |cx: &mut VisualTestContext| {
        wb.update(cx, |t, cx| {
            t.show_splash(cx);
            cx.notify();
        });
        cx.run_until_parked();
        // Past the first 50 ms, when a press starts to count.
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(60));
    };
    show(cx);
    assert_eq!(phase(cx), Some(SplashPhase::Launch));
    let map = wb.read_with(cx, |t, _| t.scene.minimap);
    cx.simulate_keystrokes("m");
    assert_eq!(phase(cx), Some(SplashPhase::Leaving), "the key skipped it");
    assert_eq!(
        wb.read_with(cx, |t, _| t.scene.minimap),
        map,
        "and did nothing else"
    );
    show(cx);
    click(cx, point(px(800.), px(500.)));
    assert_eq!(
        phase(cx),
        Some(SplashPhase::Leaving),
        "the press skipped it"
    );
    // R-A8: while it is leaving, a key goes no further either.
    cx.simulate_keystrokes("m");
    assert_eq!(phase(cx), Some(SplashPhase::Leaving));
    assert_eq!(
        wb.read_with(cx, |t, _| t.scene.minimap),
        map,
        "a key while it leaves reaches nothing under it"
    );
    // Nor in its first moment, before a key counts as a skip.
    wb.update(cx, |t, cx| t.show_splash(cx));
    cx.simulate_keystrokes("m");
    assert_eq!(
        wb.read_with(cx, |t, _| t.scene.minimap),
        map,
        "a key in the first moment reaches nothing under it"
    );
}

/// Start-up: the splash covers all, and until it is on screen (the frame after a new window's first
/// drawing) nothing else is built. Then the rest is, without being asked. Without a splash the first
/// frame has everything.
#[gpui::test]
fn the_splashs_first_frame_is_it_alone(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    // Whether the chat was drawn, or shown again, since this was asked last.
    let mut chats = 0;
    let mut built = |cx: &mut VisualTestContext| {
        let c = cx.update(|w, _| w.draw_counters());
        c.views + c.reused_views > std::mem::replace(&mut chats, c.views + c.reused_views)
    };
    assert!(built(cx), "no splash: at once");
    wb.update(cx, |t, cx| {
        t.live_mut().unwrap().model.loaded = false;
        t.show_splash(cx);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(wb.read_with(cx, |t, _| t.splash.is_some()));
    assert!(!built(cx), "the splash alone");
    // `.wsplash { background: #141313 }`, not the canvas' ground.
    let ground = clerse_theme::tokens::color(clerse_theme::tokens::SPLASH_BG);
    let ground = format!("{ground:?}");
    let ground = ground.split(" a:").next().unwrap();
    assert!(cx.scene().iter().any(|l| l.contains(ground)));
    cx.next_frame();
    assert!(!built(cx), "still, in the frame that is shown first");
    cx.next_frame();
    assert!(built(cx), "then the rest");
    assert!(wb.read_with(cx, |t, _| t.splash.is_some()), "under it");
}

/// The splash waits for the project list, but not once there is no daemon to send one: it would
/// cover the reason.
#[gpui::test]
fn the_splash_leaves_when_there_is_no_daemon(cx: &mut TestAppContext) {
    use crate::chat::splash::SplashPhase;
    let (wb, cx) = open_live(cx);
    let phase = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        wb.update(cx, |t, cx| {
            let now = cx.background_executor().now();
            (t.splash.as_mut()).map(|s| s.phase(now, false))
        })
    };
    wb.update(cx, |t, cx| {
        t.live_mut().unwrap().model.loaded = false;
        t.show_splash(cx);
        cx.notify();
    });
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(10));
    assert_eq!(phase(cx), Some(SplashPhase::Waiting));
    wb.update(cx, |t, cx| {
        let why = crate::state::NoDaemon::Down("newer data".into());
        t.live_mut().unwrap().model.on_unreachable(why);
        cx.notify();
    });
    assert!(matches!(phase(cx), None | Some(SplashPhase::Leaving)));
}

/// C4: Space + left-drag pans the canvas even over a window, and releasing Space stops it.
#[gpui::test]
fn space_left_drag_pans_over_windows(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    let pan = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.camera.pan);
    let none = Modifiers::default();
    let by = point(px(40.), px(-25.));
    let body = wb.read_with(cx, |t, _| t.anchors.borrow()[&Anchor::Body(1)].center());
    let pan0 = pan(cx);
    // Hold Space on the canvas, then left-drag over the window body.
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse("space").unwrap(),
        is_held: false,
    });
    cx.simulate_mouse_down(body, MouseButton::Left, none);
    cx.simulate_mouse_move(body + by, MouseButton::Left, none);
    cx.simulate_mouse_up(body + by, MouseButton::Left, none);
    assert_eq!(pan(cx), pan0 + point(40., -25.));
    // Release Space: a plain left-drag over the window no longer pans.
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("space").unwrap(),
    });
    cx.simulate_mouse_down(body, MouseButton::Left, none);
    cx.simulate_mouse_move(body + by, MouseButton::Left, none);
    cx.simulate_mouse_up(body + by, MouseButton::Left, none);
    assert_eq!(pan(cx), pan0 + point(40., -25.));
}

/// C5: Shift+H/J/K/L pans a quarter of the canvas view, eased 0.22 per frame.
#[gpui::test]
fn shift_hjkl_pans_quarter_screen(cx: &mut TestAppContext) {
    if clerse_theme::motion::disabled() {
        return; // This is about motion; without it: `motion_off::a_key_pan_is_there_at_once`.
    }
    // One window: the pan takes some thirty frames each way, and each is drawn.
    let mut scene = fixtures::load("canvas-1").unwrap();
    scene.windows.truncate(1);
    let (wb, cx) = open(scene, cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let c = crate::app::chrome::canvas_rect(1600., 1000.);
    let pan0 = wb.read_with(cx, |t, _| t.camera.pan);
    cx.simulate_keystrokes("shift-l");
    let goal1 = wb.read_with(cx, |t, _| t.key_pan.goal()).expect("goal set");
    assert!(
        (goal1.0 - (pan0.x - c.w * 0.25)).abs() < 1e-2 && (goal1.1 - pan0.y).abs() < 1e-2,
        "expected quarter-screen goal left: {goal1:?} from {pan0:?} (w={})",
        c.w
    );
    // Stepping frames converges to the goal.
    for _ in 0..40 {
        draw(cx);
        if !wb.read_with(cx, |t, _| t.key_pan.active()) {
            break;
        }
    }
    let pan1 = wb.read_with(cx, |t, _| t.camera.pan);
    assert!(
        (pan1.x - (pan0.x - c.w * 0.25)).abs() < 1e-2,
        "expected quarter-screen pan left: {pan0:?} -> {pan1:?} (w={})",
        c.w
    );
    cx.simulate_keystrokes("shift-j");
    for _ in 0..40 {
        draw(cx);
        if !wb.read_with(cx, |t, _| t.key_pan.active()) {
            break;
        }
    }
    let pan2 = wb.read_with(cx, |t, _| t.camera.pan);
    assert!(
        (pan2.y - (pan1.y - c.h * 0.25)).abs() < 1e-2,
        "expected quarter-screen pan down: {pan1:?} -> {pan2:?} (h={})",
        c.h
    );
}

/// C1: Ctrl+wheel and Meta+wheel zoom about the pointer by exp(dy * 0.003).
#[gpui::test]
fn ctrl_and_meta_wheel_zoom_about_pointer(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    // Bare canvas (left of the main window).
    let at = point(px(355.), px(700.));
    // The canvas point drawn under the pointer, and the exact zoom.
    let seen = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| (t.drawn_camera().world(at), t.camera.zoom))
    };
    let (world_before, z0) = seen(cx);
    cx.simulate_event(gpui::ScrollWheelEvent {
        position: at,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(100.))),
        modifiers: Modifiers::control(),
        touch_phase: gpui::TouchPhase::Moved,
    });
    let (world_after, z1) = seen(cx);
    assert!(
        (z1 - z0 * (100.0_f32 * 0.003).exp()).abs() < 1e-4,
        "ctrl+wheel: {z0} -> {z1}"
    );
    assert!(
        (world_after.0 - world_before.0).abs() < 1e-2
            && (world_after.1 - world_before.1).abs() < 1e-2,
        "world point under pointer must stay fixed: {world_before:?} vs {world_after:?}"
    );
    cx.simulate_event(gpui::ScrollWheelEvent {
        position: at,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-100.))),
        modifiers: Modifiers::command(),
        touch_phase: gpui::TouchPhase::Moved,
    });
    let z2 = wb.read_with(cx, |t, _| t.camera.zoom);
    assert!((z2 - z0).abs() < 1e-4, "meta+wheel back: {z1} -> {z2}");
    // Over a chat window too (a touchpad pinch lands there most of the time): the canvas
    // zooms and the window's body does not scroll (UX page: the playground's wheel listener).
    let over = point(px(640.), px(500.));
    let hit = wb.read_with(cx, |t, _| {
        let (x, y) = t.drawn_camera().world(over);
        (t.scene.windows.iter()).any(|w| {
            let r = w.rect;
            r.x <= x && x < r.x + r.w && r.y <= y && y < r.y + r.h
        })
    });
    assert!(hit, "the pointer is over a window");
    let scrolled = |cx: &mut VisualTestContext| {
        wb.update(cx, |t, cx| {
            (t.windows.values())
                .map(|e| e.read(cx).scroll.offset())
                .collect::<Vec<_>>()
        })
    };
    let offsets = scrolled(cx);
    cx.simulate_event(gpui::ScrollWheelEvent {
        position: over,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-60.))),
        modifiers: Modifiers::control(),
        touch_phase: gpui::TouchPhase::Moved,
    });
    let z3 = wb.read_with(cx, |t, _| t.camera.zoom);
    assert!(
        (z3 - z2 * (-60.0_f32 * 0.003).exp()).abs() < 1e-4,
        "ctrl+wheel over a window zooms: {z2} -> {z3}"
    );
    // Zoomed out, offsets follow the drawn zoom (a window pinned to its end re-pins, a few px
    // off the plain ratio); none scrolled by the wheel's 60 px.
    let q = crate::canvas::paint::quantize_zoom;
    let ratio = q(z3) / q(z2);
    for (a, b) in offsets.iter().zip(scrolled(cx)) {
        assert!(
            (f32::from(a.y) * ratio - f32::from(b.y)).abs() < 20.,
            "{a:?} -> {b:?}"
        );
    }
}

/// Owner 2026-12-20: a two-finger touchpad pinch zooms with the fingers about the pointer, over a
/// chat window as over bare canvas (vendored gpui's `PinchEvent`).
#[gpui::test]
fn a_touchpad_pinch_zooms_about_the_pointer(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    for at in [point(px(355.), px(700.)), point(px(640.), px(500.))] {
        let seen = |cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, _| (t.drawn_camera().world(at), t.camera.zoom))
        };
        let (world_before, z0) = seen(cx);
        for (delta, phase) in [
            (0., gpui::TouchPhase::Started),
            (0.1, gpui::TouchPhase::Moved),
            (0.1, gpui::TouchPhase::Moved),
            (0., gpui::TouchPhase::Ended),
        ] {
            cx.simulate_event(gpui::PinchEvent {
                position: at,
                delta,
                modifiers: Modifiers::none(),
                phase,
            });
        }
        let (world_after, z1) = seen(cx);
        assert!(
            (z1 - z0 * 1.21).abs() < 1e-4,
            "pinch out 1.1 x 1.1: {z0} -> {z1}"
        );
        assert!(
            (world_after.0 - world_before.0).abs() < 0.5
                && (world_after.1 - world_before.1).abs() < 0.5,
            "the point under the fingers stays: {world_before:?} vs {world_after:?}"
        );
        // And back in again.
        cx.simulate_event(gpui::PinchEvent {
            position: at,
            delta: 1. / 1.21 - 1.,
            modifiers: Modifiers::none(),
            phase: gpui::TouchPhase::Moved,
        });
        let z2 = wb.read_with(cx, |t, _| t.camera.zoom);
        assert!((z2 - z0).abs() < 1e-4, "{z0} -> {z2}");
    }
}

/// A window's scroll offset is px of what is drawn: it follows the drawn zoom (87 %, then 90 %),
/// not the exact one, so the text at the window's top stays there.
#[gpui::test]
fn scroll_offsets_follow_the_drawn_zoom(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    let at = point(400., 300.);
    let zoomed = |zoom: f32, cx: &mut VisualTestContext| {
        wb.update(cx, |t, cx| {
            t.set_zoom(zoom, at, cx);
            t.windows[&1].read(cx).scroll.offset().y
        })
    };
    zoomed(0.87, cx);
    wb.update(cx, |t, cx| {
        let s = &t.windows[&1].read(cx).scroll;
        s.set_offset(point(px(0.), px(-870.)));
    });
    assert_eq!(zoomed(0.872, cx), px(-870.), "drawn at 87 % as before");
    let y = f32::from(zoomed(0.9, cx));
    assert!((y + 900.).abs() < 0.01, "87 % to 90 %: {y}");
}

/// C12: a fresh live workbench starts with the minimap folded to its 76x44 "Map" tab.
#[gpui::test]
fn fresh_live_workbench_starts_with_minimap_folded(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    assert!(!wb.read_with(cx, |t, _| t.scene.minimap));
    assert!(cx.debug_bounds("minimap-open").is_some());
    assert!(cx.debug_bounds("minimap-hide").is_none());
    click_on(cx, "minimap-open");
    assert!(wb.read_with(cx, |t, _| t.scene.minimap));
    assert!(cx.debug_bounds("minimap-hide").is_some());
}

/// C13: dragging on the minimap pans the camera and freezes the map projection until release.
#[gpui::test]
fn minimap_drag_pans_with_frozen_projection(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let c = chrome::canvas_rect(1600., 1000.);
    let p0 = point(px(c.x + c.w - 150.), px(c.y + c.h - 60.));
    let p1 = point(px(c.x + c.w - 90.), px(c.y + c.h - 40.));
    cx.simulate_mouse_down(p0, MouseButton::Left, Modifiers::default());
    let frozen = wb.read_with(cx, |t, _| t.map_drag).expect("drag captured");
    cx.simulate_mouse_move(p1, MouseButton::Left, Modifiers::default());
    // Scale/projection stayed frozen across the drag move and drove the pan.
    assert_eq!(wb.read_with(cx, |t, _| t.map_drag), Some(frozen));
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    let want = frozen.pan_to(c, zoom, (f32::from(p1.x), f32::from(p1.y)));
    assert_eq!(
        wb.read_with(cx, |t, _| (t.camera.pan.x, t.camera.pan.y)),
        want
    );
    cx.simulate_mouse_up(p1, MouseButton::Left, Modifiers::default());
    assert_eq!(wb.read_with(cx, |t, _| t.map_drag), None);
}

/// C38: floating pill scrollbars sit outside a window's right and bottom edges, show on scroll,
/// fade after 1.1 s, drag the scroll offset, and page on track click.
#[gpui::test]
fn floating_scrollbar_sits_outside_window_edges_and_interacts(cx: &mut TestAppContext) {
    use clerse_theme::components::{
        ScrollAxis, ScrollbarGeom, ScrollbarState, floating_scrollbar, window_frame,
    };
    use clerse_theme::motion::SCROLL_FADE_MS;
    use gpui::{Context, Render, Window};

    struct SbHarness {
        offset: f32,
        now_ms: f64,
        state: ScrollbarState,
        track_clicks: usize,
        thumb_downs: usize,
    }
    impl Render for SbHarness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let geom_v = ScrollbarGeom::compute(300., 300., 1200., self.offset).unwrap();
            let geom_h = ScrollbarGeom::compute(400., 400., 1200., 0.).unwrap();
            let op = self.state.opacity(self.now_ms);
            let me1 = cx.entity().downgrade();
            let me2 = cx.entity().downgrade();
            div().size_full().relative().child(
                div()
                    .id("sb-box")
                    .debug_selector(|| "sb-box".to_string())
                    .absolute()
                    .left(px(100.))
                    .top(px(100.))
                    .w(px(400.))
                    .h(px(300.))
                    .child(
                        window_frame(true, "Scrollable")
                            .id("sb-win")
                            .floating_scroll_v(
                                floating_scrollbar("sb-v", ScrollAxis::Vertical, geom_v)
                                    .opacity(op)
                                    .active(self.state.dragging || self.state.hovered)
                                    .on_thumb_down(move |_, _, cx| {
                                        me1.update(cx, |t, _| t.thumb_downs += 1).ok();
                                    })
                                    .on_track_down(move |_, _, cx| {
                                        me2.update(cx, |t, _| {
                                            t.track_clicks += 1;
                                            if let Some(next) = geom_v.page_offset(t.offset, 250.) {
                                                t.offset = next;
                                            }
                                        })
                                        .ok();
                                    }),
                            )
                            .floating_scroll_h(
                                floating_scrollbar("sb-h", ScrollAxis::Horizontal, geom_h)
                                    .opacity(op),
                            )
                            .child(div().size_full()),
                    ),
            )
        }
    }

    let (view, cx) = cx.add_window_view(|_, _| SbHarness {
        offset: 0.,
        now_ms: 0.,
        state: ScrollbarState::default(),
        track_clicks: 0,
        thumb_downs: 0,
    });
    cx.simulate_resize(gpui::size(px(800.), px(600.)));
    cx.run_until_parked();
    let box_b = cx.debug_bounds("sb-box").expect("box");
    let v_b = cx.debug_bounds("sb-v").expect("vertical floating bar");
    let h_b = cx.debug_bounds("sb-h").expect("horizontal floating bar");
    // Outside right edge (+2 px) and outside bottom edge (+2 px).
    assert!(
        v_b.origin.x >= box_b.origin.x + box_b.size.width + px(1.5),
        "vertical bar outside right edge: {v_b:?} vs {box_b:?}"
    );
    assert!(
        h_b.origin.y >= box_b.origin.y + box_b.size.height + px(1.5),
        "horizontal bar outside bottom edge: {h_b:?} vs {box_b:?}"
    );
    // Scroll wakes pill; fades after 1.1 s (1100 ms).
    view.update(cx, |t, cx| {
        t.state.wake(100.);
        t.now_ms = 100.;
        assert_eq!(t.state.opacity(t.now_ms), 1.);
        t.now_ms = 100. + SCROLL_FADE_MS as f64 + 400.;
        assert_eq!(t.state.opacity(t.now_ms), 0.);
        t.state.wake(2000.);
        t.now_ms = 2000.;
        cx.notify();
    });
    cx.run_until_parked();
    // Press on thumb fires thumb handler; press on track below thumb pages offset.
    let thumb_b = cx.debug_bounds("sb-v-thumb").expect("thumb");
    cx.simulate_mouse_down(thumb_b.center(), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(thumb_b.center(), MouseButton::Left, Modifiers::default());
    let track_below = point(v_b.center().x, v_b.origin.y + v_b.size.height - px(10.));
    cx.simulate_mouse_down(track_below, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(track_below, MouseButton::Left, Modifiers::default());
    view.read_with(cx, |t, _| {
        assert_eq!(t.thumb_downs, 1);
        assert_eq!(t.track_clicks, 1);
        assert!(
            (t.offset - 270.).abs() < 1e-3,
            "paged by 90% of 300: {}",
            t.offset
        );
    });
}

/// A pill stands where the list stands in the very frame that scrolls it, and while it is lit the
/// chat is not rendered: only at the end of the hold, and then as long as the pill fades.
#[gpui::test]
fn a_lit_pill_is_in_step_and_draws_only_while_it_fades(cx: &mut TestAppContext) {
    use clerse_theme::motion::{SCROLL_FADE_MS, SCROLLBAR_OUT};
    use std::time::Duration;
    let (wb, cx) = open(fixtures::load("perf-long-chat").unwrap(), cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    // Opening the chat lights the pill too. That light has to be over, however slow the machine:
    // a frame it still wants would be counted below.
    cx.executor()
        .advance_clock(Duration::from_millis(SCROLL_FADE_MS) + SCROLLBAR_OUT.dur());
    cx.next_frame();
    cx.next_frame();
    let views = |cx: &mut VisualTestContext| cx.update(|w, _| w.draw_counters().views);
    let thumb = |cx: &mut VisualTestContext| cx.debug_bounds("cwsb-v-1-thumb").expect("a pill");
    let before = thumb(cx);
    // A few messages up: the list only knows its new offset once it is laid out.
    wb.update(cx, |t, cx| {
        t.windows[&1].update(cx, |w, cx| {
            let Body::Thread { items, .. } = &w.win.body else {
                panic!("a chat")
            };
            let up = items.len() - 20;
            w.scroll_to_item(up);
            cx.notify();
        })
    });
    cx.run_until_parked();
    let after = thumb(cx);
    assert!(after.top() < before.top(), "{before:?} -> {after:?}");
    let lit = views(cx);
    for _ in 0..5 {
        cx.next_frame();
    }
    assert_eq!(views(cx), lit, "nothing changes while it holds");
    draw(cx);
    assert_eq!(thumb(cx), after, "no second frame had to put it right");
    let lit = views(cx);
    let hold = Duration::from_millis(SCROLL_FADE_MS);
    cx.executor().advance_clock(hold);
    cx.run_until_parked();
    assert!(views(cx) > lit, "the end of the hold starts the fade");
    cx.executor().advance_clock(SCROLLBAR_OUT.dur());
    cx.next_frame();
    cx.next_frame();
    let gone = views(cx);
    cx.next_frame();
    assert_eq!(views(cx), gone, "and then it rests");
}

/// C38: the pill beside a chat window: a scroll lights it, dragging its thumb scrolls the list
/// with it, and a press on the lit track above the thumb pages up.
#[gpui::test]
fn a_chat_windows_pill_drags_the_list_and_its_track_pages(cx: &mut TestAppContext) {
    let mut scene = fixtures::load("canvas-1").unwrap();
    if let Body::Thread { items, .. } =
        &mut scene.windows.iter_mut().find(|w| w.id == 1).unwrap().body
    {
        for _ in 0..60 {
            items.push(Item::user(crate::markdown::paragraph(vec![Span::plain(
                "more text to scroll",
            )])));
        }
    }
    let (wb, cx) = open(scene, cx);
    // The pill is placed from the list as last laid out: one more frame.
    draw(cx);
    let offset = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| t.windows[&1].read(cx).scroll.offset().y)
    };
    let thumb = cx
        .debug_bounds("cwsb-v-1-thumb")
        .expect("the list overflows");
    let (from, none) = (thumb.center(), Modifiers::default());
    let start = offset(&wb, cx);
    cx.simulate_mouse_down(from, MouseButton::Left, none);
    cx.run_until_parked();
    // The window opens at the end of its list, so the thumb has room upwards.
    let to = point(from.x, from.y - px(40.));
    cx.simulate_mouse_move(to, MouseButton::Left, none);
    cx.run_until_parked();
    cx.simulate_mouse_up(to, MouseButton::Left, none);
    cx.run_until_parked();
    let dragged = offset(&wb, cx);
    assert!(
        dragged > start + px(40.),
        "the list moves faster than the thumb: {start:?} -> {dragged:?}"
    );
    let thumb = cx.debug_bounds("cwsb-v-1-thumb").unwrap();
    let above = point(thumb.center().x, thumb.top() - px(10.));
    cx.simulate_mouse_down(above, MouseButton::Left, none);
    cx.simulate_mouse_up(above, MouseButton::Left, none);
    cx.run_until_parked();
    // It glides there.
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.next_frame();
    let paged = offset(&wb, cx);
    assert!(paged > dragged, "paged up: {dragged:?} -> {paged:?}");
}

/// Glyph pictures made so far.
fn glyphs(cx: &mut VisualTestContext) -> u64 {
    cx.update(|w, _| w.draw_counters().glyphs)
}

/// A glide of the zoom makes a chat's glyph pictures once, for the end that has none yet, and a
/// wheel once per 10%: not anew for every percent, which took most of such a frame.
#[gpui::test]
fn a_zoom_makes_glyph_pictures_once(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update(cx, |t, cx| {
        t.set_zoom(1., point(800., 500.), cx);
        // The section's title is in view all the way: coming into it would make its picture.
        t.camera.pan.y = 0.;
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    let at_100 = glyphs(cx);
    assert!(at_100 > 0, "the chat has text");

    // 100% to 200%.
    let glide = |t: &mut Workbench, ms: f64, cx: &mut gpui::Context<Workbench>| {
        t.frozen_ms = Some(ms);
        cx.notify();
    };
    wb.update(cx, |t, cx| {
        let pan = (t.camera.pan.x, t.camera.pan.y);
        t.glide = Some(crate::canvas::camera::Glide {
            from: (pan, 1.),
            to: (pan, 2.),
            start_ms: 0.,
            dur_ms: 200.,
            ease: Default::default(),
        });
        glide(t, 10., cx);
    });
    cx.run_until_parked();
    let made = glyphs(cx);
    assert!(made > at_100, "those of its end");
    let mut zooms = vec![];
    for ms in [20., 40., 70., 120.] {
        wb.update(cx, |t, cx| glide(t, ms, cx));
        cx.run_until_parked();
        zooms.push(wb.read_with(cx, |t, _| t.drawn_camera().zoom));
    }
    zooms.dedup();
    assert!(zooms.len() > 2, "it moved: {zooms:?}");
    let moving = glyphs(cx) - made;
    wb.update(cx, |t, cx| glide(t, 200., cx));
    cx.run_until_parked();
    assert_eq!(
        wb.read_with(cx, |t, _| (t.glide.is_some(), t.camera.zoom)),
        (false, 2.)
    );
    let ended = glyphs(cx) - made - moving;
    // Moving, a glyph has one picture; at its exact size up to four, by where in a pixel it
    // stands, and one of them is there.
    let each = made - at_100;
    assert_eq!(moving, 0, "{each} first");
    assert!(ended <= 3 * each, "{each} first, {ended} at the end");

    // By hand: one more size on the way from 1.5 to 1.58, its own once it rests.
    let to = |cx: &mut VisualTestContext, zoom: f32| {
        wb.update(cx, |t, cx| t.set_zoom(zoom, point(800., 500.), cx));
        cx.run_until_parked();
    };
    to(cx, 1.51);
    let first = glyphs(cx);
    for pct in 152..=158 {
        to(cx, pct as f32 / 100.);
    }
    let by_hand = glyphs(cx) - first;
    assert_eq!(by_hand, 0, "1.6 serves them all");
    let before = glyphs(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    assert!(glyphs(cx) > before, "sharp at rest");
}

/// Inside something drawn smaller on the canvas (a held tile) sizes go in whole percents of their
/// own: its glyph pictures too stay the same over a wheel's steps within 10%.
#[gpui::test]
fn a_scope_inside_the_zoom_keeps_its_glyph_pictures(cx: &mut TestAppContext) {
    struct Held(f32);
    impl gpui::Render for Held {
        fn render(
            &mut self,
            _: &mut Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use crate::canvas::paint::{ZoomScope, picture_zoom};
            let text = gpui::div().text_size(gpui::rems(0.875)).child("held");
            ZoomScope {
                scale: self.0,
                glyphs: Some(picture_zoom(self.0, None, true)),
                child: Some(gpui::IntoElement::into_any_element(ZoomScope {
                    scale: 0.55,
                    glyphs: None,
                    child: Some(gpui::IntoElement::into_any_element(text)),
                })),
            }
        }
    }
    let (held, cx) = cx.add_window_view(|_, _| Held(1.51));
    cx.run_until_parked();
    let first = glyphs(cx);
    assert!(first > 0);
    for pct in 152..160 {
        held.update(cx, |h, cx| {
            h.0 = pct as f32 / 100.;
            cx.notify();
        });
        cx.run_until_parked();
    }
    assert_eq!(glyphs(cx), first);
}

/// A chat with two long replies in a big window at 100%, the view in the middle of the second.
fn in_a_long_reply(
    cx: &mut TestAppContext,
) -> (
    Entity<Workbench>,
    Entity<ThreadWindow>,
    &mut VisualTestContext,
) {
    let text: String = (0..60)
        .map(|i| match i % 6 {
            2 => "| a | b |\n|---|---|\n".to_string() + &"| 1 | 2 |\n".repeat(10) + "\n",
            4 => "---\n\n".to_string(),
            _ => format!("Paragraph {i} of a long reply.\n\n"),
        })
        .collect();
    let (wb, cx) = cx.add_window_view(|w, cx| {
        let mut m = live_model();
        // A tile, whose branch is closed: where the list stands sets how its blocks round.
        let home = crate::canvas::section::Home::new((860., 900.), false);
        let mut s = home.layout(1, (368., 112.));
        s.away.push(clerse_protocol::AwayTile {
            tile: clerse_protocol::SectionTile::Branch(9),
            beside: vec![],
            side: clerse_protocol::TileSide::Right,
            share: 0.5,
            section: None,
        });
        m.layout = Some(clerse_protocol::CanvasLayout {
            sections: vec![s],
            ..Default::default()
        });
        Workbench::with_model(m, w, cx)
    });
    cx.run_until_parked();
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes.push(node(3, Some(2), Role::User));
        l.model.nodes.push(node(4, Some(3), Role::Assistant));
        for n in &mut l.model.nodes {
            if n.role == Role::Assistant {
                n.content.text = text.clone();
            }
        }
        l.dirty = true;
    });
    zoom_to(&wb, cx, 1.);
    zoom_rests(cx);
    let win = wb.read_with(cx, |t, _| t.windows[&1].clone());
    win.update(cx, |w, cx| {
        let tall = w.scroll.max_offset().height;
        assert!(tall > px(3000.), "{tall:?}");
        w.follow_tail = false;
        w.scroll.set_offset(point(px(0.), tall * -0.8));
        cx.notify();
    });
    cx.run_until_parked();
    (wb, win, cx)
}

fn zoom_to(wb: &Entity<Workbench>, cx: &mut VisualTestContext, zoom: f32) {
    wb.update(cx, |t, cx| t.set_zoom(zoom, point(800., 500.), cx));
    cx.run_until_parked();
}

fn zoom_rests(cx: &mut VisualTestContext) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
}

/// Where the boxes in the list begin (cells of its tables, rules), in device px (half a px);
/// without the scrollbar at its right edge.
fn boxes_in(scroll: &ScrollHandle, cx: &mut VisualTestContext) -> Vec<(f32, f32)> {
    let b = scroll.bounds();
    (cx.scene().iter())
        .filter(|p| p.contains(" quad "))
        .map(|p| {
            let mut n = p.split(' ').map(|n| n.parse::<f32>().unwrap());
            (n.next().unwrap(), n.next().unwrap())
        })
        .filter(|(x, y)| b.contains(&point(px(x / 2. + 40.), px(y / 2.))))
        .collect()
}

/// Heights taken at 20% are not a fifth of those at 100%: borders are 1 px at both. Once the zoom
/// is back and rests, scrolling up to where a long reply was out of view moves what shows by the
/// step and no more; and coming to rest does not lay the whole of it out.
#[gpui::test]
fn after_a_zoom_a_long_reply_scrolls_by_the_step(cx: &mut TestAppContext) {
    let (wb, win, cx) = in_a_long_reply(cx);
    let to = |cx: &mut VisualTestContext, zoom: f32| zoom_to(&wb, cx, zoom);
    let rest = zoom_rests;
    let scroll = win.read_with(cx, |w, _| w.scroll.clone());
    let tall = scroll.max_offset().height;

    // Few steps, as a glide on a slow machine: most of it is last laid out at 20%.
    for zoom in [0.6, 0.2, 0.6, 1.] {
        to(cx, zoom);
    }
    let layouts = |cx: &mut VisualTestContext| cx.update(|w, _| w.draw_counters().layouts);
    let moving = layouts(cx);
    rest(cx);
    let resting = layouts(cx) - moving;
    assert!(resting < 1800, "{resting} layouts to come to rest");

    let boxes = |cx: &mut VisualTestContext| boxes_in(&scroll, cx);
    let mut before = boxes(cx);
    for step in 0..24 {
        let at = scroll.offset();
        scroll.set_offset(at + point(px(0.), px(200.)));
        win.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let after = boxes(cx);
        let low = f32::from(scroll.bounds().bottom()) * 2. - 4.;
        let moved: Vec<_> = (before.iter())
            .filter(|b| !after.contains(b))
            .map(|(x, y)| (*x, y + 400.))
            .filter(|(_, y)| *y < low)
            .collect();
        assert!(moved.len() > 5, "step {step}: {moved:?}");
        for (x, y) in moved {
            let off = (after.iter().filter(|a| a.0 == x))
                .map(|a| a.1 - y)
                .min_by(|a, b| a.abs().total_cmp(&b.abs()));
            assert!(
                off.is_some_and(|o| o.abs() <= 2.),
                "step {step}: the box now at {x} {y} is {off:?} off"
            );
        }
        before = after;
    }

    // A hidden reply never lays its blocks out: nothing waits for them.
    let item = win.read_with(cx, |w, _| match &w.win.body {
        crate::canvas::scene::Body::Thread { items, .. } => items.len() - 1,
        _ => panic!("a chat"),
    });
    wb.update(cx, |t, cx| t.hide_reply(1, item, cx));
    cx.run_until_parked();
    to(cx, 0.5);
    rest(cx);
    assert!(scroll.max_offset().height < tall);
}

/// After a zoom, the scrollbar's thumb dragged far up lands among blocks that were last laid out at
/// 20%: they show at once, and stay where they are when the thumb is let go and all is at rest.
#[gpui::test]
fn after_a_zoom_the_scrollbar_jumps_far_up_and_stays(cx: &mut TestAppContext) {
    let (wb, win, cx) = in_a_long_reply(cx);
    let scroll = win.read_with(cx, |w, _| w.scroll.clone());
    for zoom in [0.6, 0.2, 0.6, 1.] {
        zoom_to(&wb, cx, zoom);
    }
    zoom_rests(cx);
    let from = scroll.offset().y;

    let none = Modifiers::default();
    let thumb = cx.debug_bounds("cwsb-v-1-thumb").expect("thumb").center();
    let up = thumb - point(px(0.), scroll.bounds().size.height * 0.5);
    cx.simulate_mouse_move(thumb, None, none);
    cx.simulate_mouse_down(thumb, MouseButton::Left, none);
    cx.simulate_mouse_move(up, MouseButton::Left, none);
    cx.run_until_parked();
    let jumped = scroll.offset().y - from;
    assert!(jumped > px(2000.), "{jumped:?}");
    let landed = boxes_in(&scroll, cx);
    assert!(landed.len() > 5, "something shows there: {landed:?}");

    cx.simulate_mouse_up(up, MouseButton::Left, none);
    zoom_rests(cx);
    draw(cx);
    let rested = boxes_in(&scroll, cx);
    for (x, y) in landed {
        assert!(
            (rested.iter()).any(|b| b.0 == x && (b.1 - y).abs() <= 2.),
            "the box at {x} {y} moved: {rested:?}"
        );
    }
}

/// A zoom under the fingers draws a chat larger or smaller and lays it out again only now and then.
/// When it rests, all that shows is within 4 px of where it was, also far down a table, whose
/// lines are 1 px at every zoom.
#[gpui::test]
fn a_zoom_ends_without_a_jump(cx: &mut TestAppContext) {
    let (wb, win, cx) = in_a_long_reply(cx);
    let scroll = win.read_with(cx, |w, _| w.scroll.clone());
    let views = |cx: &mut VisualTestContext| cx.update(|w, _| w.draw_counters().views);
    for (to, most) in [(91, 0), (83, 1), (71, 2), (112, 2), (131, 4)] {
        zoom_to(&wb, cx, 1.);
        zoom_rests(cx);
        let before = views(cx);
        let mut at = 100;
        while at != to {
            at += if to > at { 1 } else { -1 };
            zoom_to(&wb, cx, at as f32 / 100.);
        }
        let drawn = views(cx) - before;
        assert!(drawn <= most, "{drawn} times on the way to {to}%");
        let moving = boxes_in(&scroll, cx);
        zoom_rests(cx);
        let b = scroll.bounds();
        // Not those at the edges of the list, which may have come in or gone out.
        let inside = |y: f32| px(y / 2. - 8.) > b.top() && px(y / 2. + 8.) < b.bottom();
        let rest = boxes_in(&scroll, cx);
        let rest: Vec<_> = rest.iter().filter(|(_, y)| inside(*y)).collect();
        assert!(rest.len() > 40, "tables show");
        for (x, y) in rest {
            // In device px, two to a px.
            let stood =
                (moving.iter()).any(|(x0, y0)| (x0 - x).abs() <= 2. && (y0 - y).abs() <= 8.);
            assert!(stood, "at {to}%: nothing was near {x} {y}");
        }
    }
}

/// A press during a key pan is drawn once more before it is handled: that is no step of the pan, so
/// it hits what was under the pointer in the frame that showed.
#[gpui::test]
fn a_press_hits_what_showed_though_a_key_pans(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    zoom_to(&wb, cx, 1.);
    zoom_rests(cx);
    if clerse_theme::motion::disabled() {
        return; // This is about motion.
    }
    let selected = wb.read_with(cx, |t, _| {
        let selected = t.scene.selected.unwrap();
        let r = (t.scene.windows.iter().find(|w| w.id == selected))
            .unwrap()
            .rect;
        (r.x + r.w / 2., r.y + r.h / 2.)
    });
    let camera = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.drawn_camera());
    let views = |cx: &mut VisualTestContext| cx.update(|w, _| w.draw_counters().views);
    let start = camera(cx);
    wb.update(cx, |t, cx| t.pan_key(-200., 0., cx));
    for _ in 0..3 {
        cx.next_frame();
    }
    let (shown, before) = (camera(cx), views(cx));
    assert_ne!(shown.pan, start.pan, "it pans");
    let at = point(
        px(selected.0 * shown.zoom + shown.pan.x),
        px(selected.1 * shown.zoom + shown.pan.y),
    );
    cx.simulate_mouse_down(at, MouseButton::Middle, Modifiers::default());
    assert!(views(cx) > before, "the window was drawn where it is");
    // The press ended the pan.
    assert_eq!(camera(cx).pan, shown.pan);
}
