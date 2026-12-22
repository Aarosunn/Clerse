//! The hover tooltips the UX page puts on its chrome (`title` attributes), read through gpui's real
//! hover and tooltip delay: the pointer rests on a button and its text is drawn.
use super::*;

fn redraw(cx: &mut VisualTestContext) {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

/// A live canvas at 1600x1000, drawn.
fn open_canvas(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    redraw(cx);
    (wb, cx)
}

/// Rest the pointer on the element `sel` (after a step off every tip, which hides the last one)
/// until its tooltip shows; true when the tooltip `tip` (`text_tip`'s selector: `text-tip: <text>`)
/// has been drawn. gpui never forgets a debug selector, so each `tip` is asked for once.
pub(super) fn hover_shows(
    cx: &mut VisualTestContext,
    sel: &'static str,
    tip: &'static str,
) -> bool {
    opened(cx);
    let b = cx
        .debug_bounds(sel)
        .unwrap_or_else(|| panic!("{sel} is drawn"));
    assert!(cx.debug_bounds(tip).is_none(), "{tip}: not drawn yet");
    cx.simulate_mouse_move(point(px(1590.), px(995.)), None, Modifiers::none());
    // A shown tooltip finds itself unhovered in a frame's prepaint and hides in the next.
    redraw(cx);
    redraw(cx);
    cx.simulate_mouse_move(b.center(), None, Modifiers::none());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    redraw(cx);
    cx.debug_bounds(tip).is_some()
}

/// The rail's five buttons and the logo: the page's `title` on each.
#[gpui::test]
fn the_rail_buttons_show_the_pages_titles(cx: &mut TestAppContext) {
    let (_, cx) = open_canvas(cx);
    for (sel, tip) in [
        ("rail-New", "text-tip: Add"),
        ("rail-Keys", "text-tip: Keys (?)"),
        ("rail-Inbox", "text-tip: Waiting on you"),
        ("rail-Settings", "text-tip: Settings"),
        ("rail-Clerse", "text-tip: Clerse"),
    ] {
        assert!(hover_shows(cx, sel, tip), "{sel}: {tip}");
    }
}

/// The bottom bar's controls and the minimap's hide button.
#[gpui::test]
fn the_bottom_bar_and_the_map_show_the_pages_titles(cx: &mut TestAppContext) {
    let (_, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    redraw(cx);
    for (sel, tip) in [
        ("bar-Focus", "text-tip: Focus: only this chat"),
        ("bar-ZoomOut", "text-tip: Zoom out"),
        ("bar-ZoomReset", "text-tip: Back to 100%"),
        ("bar-ZoomIn", "text-tip: Zoom in"),
        ("minimap-hide", "text-tip: Hide the map"),
    ] {
        assert!(hover_shows(cx, sel, tip), "{sel}: {tip}");
    }
}

/// The crumb's chat title, and a chat window's fold and expand buttons.
#[gpui::test]
fn the_crumb_and_the_window_head_show_the_pages_titles(cx: &mut TestAppContext) {
    let (_, cx) = open_canvas(cx);
    assert!(hover_shows(
        cx,
        "crumb-title",
        "text-tip: Click to switch chat, double-click to rename"
    ));
    assert!(hover_shows(cx, "win-min-frame-1", "text-tip: Fold"));
    assert!(hover_shows(cx, "win-max-frame-1", "text-tip: Expand"));
}

/// The composer's model button carries the effort once one is chosen, dim beside the name.
#[gpui::test]
fn the_model_button_shows_the_chosen_effort(cx: &mut TestAppContext) {
    let (wb, cx) = open_canvas(cx);
    assert!(
        cx.debug_bounds("composer-effort").is_none(),
        "none chosen yet"
    );
    // The model list's Effort row opens the levels; "Extra high" is the fourth.
    click_on(cx, "composer-model");
    click_on(cx, "picker-effort-0");
    click_on(cx, "picker-level-3");
    redraw(cx);
    wb.read_with(cx, |t, cx| {
        let shown = t.windows[&1].read(cx).composer_ui.clone().unwrap();
        assert_eq!(shown.effort.as_deref(), Some("Extra high"));
    });
    assert!(cx.debug_bounds("composer-effort").is_some());
}
