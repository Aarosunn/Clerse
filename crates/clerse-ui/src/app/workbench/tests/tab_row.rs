//! The shared row of tabs (`clerse_theme::components::tab_row`) as the head of a window.

use super::*;
use clerse_theme::components::{RowTab, SideMark, TabRowHit, TabTone, tab_row, window_frame};
use gpui::{Bounds, Context, Pixels, Point, Render, Window};

/// A window `width` px wide whose head is a row of `count` tabs, on a canvas that counts the wheel
/// events that reach it.
struct Row {
    count: i64,
    shown: i64,
    width: f32,
    /// What the hidden tabs are called; the shown one is "Agent n".
    long: Option<&'static str>,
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
            label: match self.long {
                Some(name) if id != self.shown => name.into(),
                _ => format!("Agent {id}").into(),
            },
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
                div().w(px(self.width)).h(px(200.)).child(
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
    row_at(count, 1, cx)
}

fn row_at(
    count: i64,
    shown: i64,
    cx: &mut TestAppContext,
) -> (Entity<Row>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, _| Row {
        count,
        shown,
        width: 400.,
        long: None,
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
    let room = min.left() - end.right();
    assert!(room >= px(8.), "it stops 8 px before the buttons: {room:?}");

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

/// The frames a row asks for, until its tabs are as wide as they get.
fn rest(view: &Entity<Row>, cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        for _ in 0..2 {
            view.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
        }
    }
}

/// Tab `name` with its tail (30 px) is in the row.
fn whole(cx: &mut VisualTestContext, name: &'static str) {
    let (tab, row) = (bounds(cx, name), bounds(cx, "agent-tab-row"));
    assert!(
        tab.left() >= row.left() && tab.right() + px(30.) <= row.right() + px(0.5),
        "{name}: {tab:?} in {row:?}"
    );
}

/// The shown tab is in view, tail and all: from the first draw, once it has grown, and after the
/// row got narrower.
#[gpui::test]
fn the_shown_tab_stays_in_view(cx: &mut TestAppContext) {
    let (view, cx) = row_at(9, 9, cx);
    rest(&view, cx);
    whole(cx, "agent-tab-9");
    for shown in [1, 4, 9] {
        view.update(cx, |t, _| t.shown = shown);
        rest(&view, cx);
        whole(
            cx,
            ["agent-tab-1", "agent-tab-4", "agent-tab-9"][shown as usize / 4],
        );
    }
    view.update(cx, |t, _| (t.shown, t.width) = (4, 500.));
    rest(&view, cx);
    view.update(cx, |t, _| t.width = 300.);
    rest(&view, cx);
    whole(cx, "agent-tab-4");
}

/// Hidden tabs give way first, down to 88 px; only then does the row scroll.
#[gpui::test]
fn hidden_tabs_shrink_before_the_row_scrolls(cx: &mut TestAppContext) {
    let (view, cx) = row(2, cx);
    view.update(cx, |t, _| t.long = Some("Checks every link in the docs"));
    rest(&view, cx);
    let tab = bounds(cx, "agent-tab-2");
    let end = bounds(cx, "agent-tab-row").right();
    assert!(tab.right() <= end, "{tab:?} ends before {end:?}");
    assert!(
        tab.size.width < px(190.) && tab.size.width >= px(88.),
        "{tab:?}"
    );
    view.update(cx, |t, _| t.count = 9);
    rest(&view, cx);
    assert_eq!(bounds(cx, "agent-tab-2").size.width, px(88.));
}

/// Tabs that need the room take the row to its end, up to the window's buttons: the room a row of
/// Views windows keeps free is not taken from an agents' window, whose tabs hold it themselves.
#[gpui::test]
fn the_tabs_of_an_agents_window_use_the_whole_row(cx: &mut TestAppContext) {
    let (view, cx) = row(3, cx);
    view.update(cx, |t, _| {
        (t.long, t.width) = (Some("Read the files and report first"), 440.);
    });
    rest(&view, cx);
    let (row, last) = (bounds(cx, "agent-tab-row"), bounds(cx, "agent-tab-3"));
    let end = last.right() + px(clerse_theme::tokens::STACK_TAB_ROOM);
    assert!((row.right() - end).abs() < px(1.), "{row:?} {last:?}");
}
