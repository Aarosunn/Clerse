//! The app opens on the canvas of the folder it is started in (ADR 0034).
use super::*;
use crate::state::NoDaemon;

const FOLDER: &str = "/tmp/a";

/// The app just started in [`FOLDER`], its splash over it.
fn start(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = Model::new(FOLDER);
    m.start_in_folder(FOLDER.into());
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    wb.update(cx, |t, cx| t.show_splash(cx));
    draw(cx);
    (wb, cx)
}

fn answer(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    call: Call,
    value: serde_json::Value,
) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(&call, Ok(value));
        })
    });
}

/// The launch has played and the splash had its time to fade.
fn play(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(10));
        draw(cx);
    }
}

#[gpui::test]
fn the_splash_uncovers_the_canvas_whole_and_typing_goes_into_its_box(cx: &mut TestAppContext) {
    let (wb, cx) = start(cx);
    let splash = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.splash.is_some());
    let add = Call::ProjectAdd {
        path: FOLDER.into(),
        collection_id: None,
    };
    let project = crate::state::tests::project(1, "a");
    let steps = [
        (Call::ProjectList {}, json!([])),
        (add, json!(project)),
        (Call::NodeList { project_id: 1 }, json!([])),
        (Call::CanvasGet { project_id: 1 }, json!(null)),
    ];
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_connected();
        })
    });
    for (call, value) in steps {
        play(cx);
        // With the motion off too: it waits for what is under it, not for its own time.
        assert!(splash(cx), "before {call:?} is answered");
        answer(&wb, cx, call, value);
    }
    play(cx);
    assert!(!splash(cx));
    wb.read_with(cx, |t, _| {
        assert_eq!(t.view(), View::Canvas);
        assert!(
            !t.menu_was_shown && t.menu_view.is_none(),
            "no Home on the way"
        );
        assert_eq!(t.composer_win, Some(EMPTY_WIN));
    });
    cx.simulate_input("hello");
    draw(cx);
    wb.read_with(cx, |t, cx| assert_eq!(t.input.read(cx).text(), "hello"));
}

/// What Home says without a daemon, on the canvas: with the button, until one answers.
#[gpui::test]
fn without_a_daemon_the_empty_canvas_says_why(cx: &mut TestAppContext) {
    let (wb, cx) = start(cx);
    assert!(cx.debug_bounds("canvas-no-daemon").is_none());
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_unreachable(NoDaemon::Down("no room".into()))
        })
    });
    play(cx);
    assert!(wb.read_with(cx, |t, _| t.splash.is_none() && t.view() == View::Canvas));
    assert!(cx.debug_bounds("canvas-no-daemon").is_some());
    let button = cx.debug_bounds("canvas-restart").unwrap();
    click(cx, button.center());
    draw(cx);
    let pressed = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.pressed);
    assert_eq!(pressed, Some(crate::state::Press::TryAgain));
    let says = |cx: &mut VisualTestContext| wb.update(cx, |t, cx| t.no_daemon_notice(cx).is_some());
    assert!(says(cx), "until one answers");
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_connected();
        })
    });
    assert!(!says(cx));
}

/// The app started in [`FOLDER`], which has three chats (1, 3 and 5) and the saved canvas `layout`.
fn start_with_chats(
    layout: serde_json::Value,
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = start(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let add = Call::ProjectAdd {
        path: FOLDER.into(),
        collection_id: None,
    };
    let mut nodes = vec![];
    for root in [1, 3, 5] {
        nodes.push(node(root, None, Role::User));
        nodes.push(node(root + 1, Some(root), Role::Assistant));
    }
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_connected();
        })
    });
    let steps = [
        (Call::ProjectList {}, json!([])),
        (add, json!(crate::state::tests::project(1, "a"))),
        (Call::NodeList { project_id: 1 }, json!(nodes)),
        (Call::CanvasGet { project_id: 1 }, layout),
    ];
    for (call, value) in steps {
        answer(&wb, cx, call, value);
        draw(cx);
    }
    play(cx);
    (wb, cx)
}

/// The camera, and the message that is selected.
fn stands(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (Point<Pixels>, f32, i64) {
    wb.read_with(cx, |t, _| {
        let selected = t.live_ref().unwrap().model.selected.unwrap();
        let pan = point(px(t.camera.pan.x), px(t.camera.pan.y));
        (pan, t.camera.zoom, selected)
    })
}

/// The layout saved last, as the daemon keeps it.
fn last_layout(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> serde_json::Value {
    let saved = sent(wb, cx).into_iter().rev().find_map(|c| match c {
        Call::CanvasSet { layout, .. } => Some(json!(layout)),
        _ => None,
    });
    saved.expect("the canvas was saved")
}

/// Chat `win` is drawn inside the window.
fn assert_on_screen(cx: &mut VisualTestContext, win: i64) {
    let at = cx.debug_bounds(sel(format!("win-{win}"))).expect("drawn");
    let c = at.center();
    let inside = c.x > px(0.) && c.x < px(1600.) && c.y > px(0.) && c.y < px(1000.);
    assert!(inside, "chat {win} is at {at:?}");
}

/// R24: the chat that was selected at the end is selected after the next start, with the camera
/// where it was left, and what is typed goes to it.
#[gpui::test]
fn a_start_selects_the_chat_that_was_selected_last(cx: &mut TestAppContext) {
    let (layout, left) = {
        let (wb, cx) = start_with_chats(json!(null), cx);
        assert_eq!(stands(&wb, cx).2, 6, "nothing is known: the newest");
        // All three show, and a click takes the first one.
        wb.update(cx, |t, cx| {
            t.glide = None;
            t.camera.zoom = 0.3;
            t.camera.pan = point(60., 120.);
            cx.notify();
        });
        play(cx);
        sent(&wb, cx);
        let at = cx.debug_bounds("win-1").expect("the first chat");
        click(cx, point(at.center().x, at.top() + px(3.)));
        play(cx);
        let left = stands(&wb, cx);
        assert_eq!(left.2, 2);
        (last_layout(&wb, cx), left)
    };
    let (wb, cx) = start_with_chats(layout, cx);
    let there = stands(&wb, cx);
    let off = there.0 - left.0;
    assert!(off.x.abs() < px(0.1) && off.y.abs() < px(0.1), "{there:?}");
    assert_eq!((there.1, there.2), (left.1, left.2));
    assert_on_screen(cx, 1);
    cx.simulate_keystrokes("i");
    cx.simulate_input("hello");
    draw(cx);
    wb.read_with(cx, |t, cx| {
        assert_eq!(t.composer_win, Some(1));
        assert_eq!(t.input.read(cx).text(), "hello");
    });
    assert_eq!(stands(&wb, cx), there, "the box was on the screen");
}

/// R24: where the chat selected last is not known (an older canvas) or gone, the selected one is
/// one that the camera shows, and the camera stays.
#[gpui::test]
fn a_start_without_the_last_chat_selects_one_on_the_screen(cx: &mut TestAppContext) {
    let mut layout = {
        let (wb, cx) = start_with_chats(json!(null), cx);
        let first = wb.read_with(cx, |t, _| {
            let of = |w: &&Win| w.id == 1;
            t.scene.windows.iter().find(of).unwrap().rect
        });
        wb.update(cx, |t, cx| {
            t.glide = None;
            t.camera.zoom = 1.;
            t.camera.pan = point(200. - first.x, 100. - first.y);
            cx.notify();
        });
        play(cx);
        last_layout(&wb, cx)
    };
    let camera: clerse_protocol::Camera = serde_json::from_value(layout["camera"].clone()).unwrap();
    for selected in [json!(null), json!(99)] {
        layout["selected"] = selected;
        let (wb, cx) = start_with_chats(layout.clone(), cx);
        let (pan, zoom, node) = stands(&wb, cx);
        assert_eq!(node, 2);
        assert_on_screen(cx, 1);
        assert_eq!(zoom, camera.zoom as f32);
        assert!((f32::from(pan.x) + camera.x as f32).abs() < 1., "{pan:?}");
        assert!((f32::from(pan.y) + camera.y as f32).abs() < 1., "{pan:?}");
    }
}
