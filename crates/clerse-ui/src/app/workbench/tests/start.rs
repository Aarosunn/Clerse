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
