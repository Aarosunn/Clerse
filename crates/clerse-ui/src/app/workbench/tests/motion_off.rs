//! The app for someone who turned motion off, by the desktop's setting: it can come at any moment
//! after the start (`motion::desktop_asks`). What plays has its end state at once, and what was
//! under way ends.
use super::*;
use clerse_theme::motion::desktop_asks;

/// The launch splash is gone with the first frame, and keys reach what is under it.
#[gpui::test]
fn no_splash_stands_in_the_way(cx: &mut TestAppContext) {
    desktop_asks(true);
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, cx| t.show_splash(cx));
    draw(cx);
    assert!(wb.read_with(cx, |t, _| t.splash.is_none()));
    let map = wb.read_with(cx, |t, _| t.scene.minimap);
    cx.simulate_keystrokes("m");
    draw(cx);
    assert_ne!(wb.read_with(cx, |t, _| t.scene.minimap), map);
}

/// The desktop answers while the splash plays: nothing asks for frames any more, so the frame of
/// the answer has to end it, or it stands there. It still waits for the first project list.
#[gpui::test]
fn a_splash_under_way_ends_when_motion_goes_off(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let shows = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.splash.is_some());
    for loaded in [true, false] {
        desktop_asks(false);
        wb.update(cx, |t, cx| {
            t.live_mut().unwrap().model.loaded = loaded;
            t.show_splash(cx);
        });
        draw(cx);
        cx.next_frame();
        assert_eq!(shows(cx), !clerse_theme::motion::disabled() || !loaded);
        desktop_asks(true);
        draw(cx);
        assert_eq!(shows(cx), !loaded);
    }
    // A key skips one that waits.
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(60));
    cx.simulate_keystrokes("m");
    cx.run_until_parked();
    assert!(!shows(cx));
}

/// The dots at the pointer stop when motion goes off, whatever the setting was at the start.
#[gpui::test]
fn the_grid_dots_stop(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    draw(cx);
    let bare = point(px(100.), px(800.));
    let plays = |cx: &mut VisualTestContext| {
        cx.update(|w, cx| wb.read(cx).stream_point(bare, w))
            .is_some()
    };
    assert_eq!(plays(cx), !clerse_theme::motion::disabled());
    desktop_asks(true);
    assert!(!plays(cx));
    cx.simulate_mouse_move(bare, None, Modifiers::default());
    cx.simulate_mouse_move(bare + point(px(60.), px(-200.)), None, Modifiers::default());
    cx.next_frame();
    assert_eq!(
        wb.read_with(cx, |t, _| t.stream.lit(t.now_ms() / 1e3).len()),
        0
    );
}

/// Shift+H/J/K/L is there with the next frame.
#[gpui::test]
fn a_key_pan_is_there_at_once(cx: &mut TestAppContext) {
    desktop_asks(true);
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let quarter = crate::app::chrome::canvas_rect(1600., 1000.).w * 0.25;
    let pan = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.camera.pan.x);
    let from = pan(cx);
    cx.simulate_keystrokes("shift-l");
    draw(cx);
    assert!((pan(cx) - (from - quarter)).abs() < 1e-2);
    assert!(!wb.read_with(cx, |t, _| t.key_pan.active()));
}

/// A left popup that closes is gone, not wiped away.
#[gpui::test]
fn a_closed_list_is_gone_at_once(cx: &mut TestAppContext) {
    desktop_asks(true);
    let (wb, cx) = open_live(cx);
    let drawn = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.views.is_drawn());
    cx.simulate_keystrokes("a");
    draw(cx);
    assert!(drawn(cx));
    let win = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
    wb.update_in(cx, |t, window, cx| t.toggle_btw_history(win, window, cx));
    draw(cx);
    assert!(!drawn(cx));
}

/// The working mark rests, and a chat that waits for its answer asks for no frame.
#[gpui::test]
fn a_waiting_chat_draws_nothing(cx: &mut TestAppContext) {
    desktop_asks(true);
    let (wb, cx) = open_live(cx);
    super::stream::start_turn(&wb, cx);
    cx.next_frame();
    cx.next_frame();
    let draws = |cx: &mut VisualTestContext| cx.update(|w, _| w.draw_counters().draws);
    let before = draws(cx);
    for _ in 0..5 {
        cx.next_frame();
    }
    assert_eq!(draws(cx), before);
}

/// A card asked for by its line shows its content at once; its light still goes out by itself.
#[gpui::test]
fn a_lit_card_shows_its_content_and_its_light_goes_out(cx: &mut TestAppContext) {
    desktop_asks(true);
    let (wb, cx) = open_with_viewer(cx);
    let card = wb.read_with(cx, |t, _| t.windows[&crate::derive::pinned_win(0)].clone());
    let now = clerse_theme::components::now_ms;
    let lit = |cx: &mut VisualTestContext| card.read_with(cx, |c, _| c.lit_strength(now()) > 0.);
    card.update(cx, |c, cx| {
        c.light(clerse_theme::motion::FLASH_TOOL_MS);
        assert_eq!(c.body_in(now()), 1.);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(lit(cx));
    let scene = cx.scene();
    while lit(cx) {
        cx.next_frame();
    }
    cx.next_frame();
    assert_ne!(cx.scene(), scene, "the frame without the light was drawn");
}

/// The pill beside a chat shows for its hold after a scroll and is then gone, without a fade.
#[test]
fn a_pill_shows_for_its_hold_and_goes() {
    use clerse_theme::motion::SCROLL_FADE_MS;
    desktop_asks(true);
    let mut pill = clerse_theme::components::ScrollbarState::default();
    pill.wake(0.);
    let hold = SCROLL_FADE_MS as f64;
    assert_eq!((pill.opacity(0.), pill.opacity(hold - 1.)), (1., 1.));
    assert_eq!((pill.opacity(hold), pill.next_draw(hold)), (0., None));
}

/// `/clear`: the empty chat and the cut branch's label are there with the event.
#[gpui::test]
fn a_clear_is_there_at_once(cx: &mut TestAppContext) {
    desktop_asks(true);
    super::clear::plays_out(
        cx,
        [super::clear::cut(3, false, 1), super::clear::cleared(1)],
    );
}
