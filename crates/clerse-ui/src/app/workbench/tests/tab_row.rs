//! The shared row of tabs (`clerse_theme::components::tab_row`) as the head of a window.

use super::*;
use clerse_theme::components::{RowTab, SideMark, TabRowHit, TabTone, tab_row, window_frame};
use gpui::{Bounds, Context, Pixels, Point, Render, Window};

/// A window 400 px wide whose head is a row of `count` tabs, on a canvas that counts the wheel
/// events that reach it.
struct Row {
    count: i64,
    shown: i64,
    hits: Vec<TabRowHit>,
    /// The tabs can be dragged: the presses on them.
    drags: bool,
    held: Vec<(i64, Point<Pixels>, Bounds<Pixels>)>,
    wheels: usize,
}

impl Render for Row {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = (1..=self.count).map(|id| RowTab {
            id,
            label: format!("Agent {id}").into(),
            shown: id == self.shown,
            own: false,
            mark: Some(SideMark::Done),
            tip: None,
        });
        let me = cx.entity().downgrade();
        let holder = me.clone();
        let mut row = tab_row(
            "agent-tab",
            TabTone::Rest,
            tabs.collect(),
            "Close this tab",
            move |hit, _, cx| {
                me.update(cx, |t, cx| {
                    t.hits.push(hit);
                    cx.notify();
                })
                .ok();
            },
        );
        if self.drags {
            row = row.on_hold_tab(move |id, at, tab, _, cx| {
                holder.update(cx, |t, _| t.held.push((id, at, tab))).ok();
            });
        }
        div()
            .size_full()
            .on_scroll_wheel(cx.listener(|t, _, _, _| t.wheels += 1))
            .child(
                div().w(px(400.)).h(px(200.)).child(
                    window_frame(false, "Not drawn")
                        .id("win")
                        .tile(true)
                        .on_minimize(|_, _, _| {})
                        .tab_row(row)
                        .child(div()),
                ),
            )
    }
}

fn row(count: i64, cx: &mut TestAppContext) -> (Entity<Row>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, _| Row {
        count,
        shown: 1,
        hits: vec![],
        drags: false,
        held: vec![],
        wheels: 0,
    });
    cx.simulate_resize(gpui::size(px(800.), px(600.)));
    cx.run_until_parked();
    (view, cx)
}

fn bounds(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is not drawn"))
}

fn wheel(cx: &mut VisualTestContext, dy: f32) {
    let at = bounds(cx, "agent-tab-row").center();
    cx.simulate_event(ScrollWheelEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
    });
    cx.run_until_parked();
}

/// One tab is a row too; it stands where the folder tab would and says what was pressed.
#[gpui::test]
fn a_window_head_can_be_a_row_of_tabs(cx: &mut TestAppContext) {
    let (view, cx) = row(1, cx);
    let tab = bounds(cx, "agent-tab-1");
    assert_eq!((tab.origin.x, tab.bottom()), (px(0.), px(26.)));
    assert!(cx.debug_bounds("tab-title-Not drawn").is_none());
    let min = bounds(cx, "win-min-win");
    let end = bounds(cx, "agent-tab-row");
    assert!(end.right() <= min.left(), "it stops before the buttons");

    cx.simulate_click(tab.center(), Modifiers::default());
    let x = bounds(cx, "agent-tab-x-1").center();
    cx.simulate_click(x, Modifiers::default());
    let free = point(end.right() - px(6.), end.center().y);
    cx.simulate_click(free, Modifiers::default());
    view.read_with(cx, |t, _| {
        assert_eq!(
            t.hits,
            [
                TabRowHit::Show(1),
                TabRowHit::Close(1),
                TabRowHit::Hold(free)
            ]
        );
    });
}

/// A press on a tab starts its drag with the tab's own box; one on its x does not, and a release
/// in place is still a click.
#[gpui::test]
fn a_press_on_a_tab_can_start_a_drag(cx: &mut TestAppContext) {
    let (view, cx) = row(3, cx);
    view.update(cx, |t, cx| {
        t.drags = true;
        cx.notify();
    });
    cx.run_until_parked();
    let tab = bounds(cx, "agent-tab-2");
    let x = bounds(cx, "agent-tab-x-1").center();
    cx.simulate_click(tab.center(), Modifiers::default());
    cx.simulate_click(x, Modifiers::default());
    view.read_with(cx, |t, _| {
        assert_eq!(t.held, [(2, tab.center(), tab)]);
        assert_eq!(t.hits, [TabRowHit::Show(2), TabRowHit::Close(1)]);
    });
}

/// Rule 10: the wheel scrolls a row that is too long, and only that; over a row that fits it is
/// the canvas's. The shown tab comes into view when it changes.
#[gpui::test]
fn the_wheel_scrolls_a_long_row_and_not_the_canvas(cx: &mut TestAppContext) {
    let (view, cx) = row(9, cx);
    let first = bounds(cx, "agent-tab-1").left();
    wheel(cx, -60.);
    assert_eq!(bounds(cx, "agent-tab-1").left(), first - px(60.));
    assert_eq!(view.read_with(cx, |t, _| t.wheels), 0);

    view.update(cx, |t, cx| {
        t.shown = 9;
        cx.notify();
    });
    cx.run_until_parked();
    // The new place is taken on the next frame.
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let (last, end) = (bounds(cx, "agent-tab-9"), bounds(cx, "agent-tab-row"));
    assert!(last.right() <= end.right(), "{last:?} in {end:?}");

    let (view, cx) = row(2, cx);
    wheel(cx, -60.);
    assert_eq!(view.read_with(cx, |t, _| t.wheels), 1);
}
