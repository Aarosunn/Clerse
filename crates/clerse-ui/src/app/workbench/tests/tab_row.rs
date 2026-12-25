use super::*;
use clerse_theme::components::{RowTab, SideMark, TabRowHit, TabTone, tab_row, window_frame};
use clerse_theme::tokens::{
    STACK_TAB_FILL, STACK_TAB_HOVER_FILL, STACK_TAB_TEXT, VIEW_CARD_OWN_TAB, VIEW_CARD_OWN_TEXT,
    VIEW_TAB, color,
};
use gpui::{Bounds, Context, Pixels, Point, Render, Window};

struct Row {
    count: i64,
    shown: i64,
    own: Option<i64>,
    width: f32,
    long: Option<&'static str>,
    hits: Vec<TabRowHit>,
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
            own: self.own == Some(id),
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
            .on_scroll(cx.listener(|t, _, _, _| t.wheels += 1))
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
        own: None,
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
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: Default::default(),
    });
    cx.run_until_parked();
}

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
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let (last, end) = (bounds(cx, "agent-tab-9"), bounds(cx, "agent-tab-row"));
    assert!(last.right() <= end.right(), "{last:?} in {end:?}");

    let (view, cx) = row(2, cx);
    wheel(cx, -60.);
    assert_eq!(view.read_with(cx, |t, _| t.wheels), 1);
}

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

fn whole(cx: &mut VisualTestContext, name: &'static str) {
    let (tab, row) = (bounds(cx, name), bounds(cx, "agent-tab-row"));
    assert!(
        tab.left() >= row.left() && tab.right() + px(30.) <= row.right() + px(0.5),
        "{name}: {tab:?} in {row:?}"
    );
}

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

fn drawn_at(line: &str) -> Option<([f32; 4], &str)> {
    let (place, look) = line.split_once(" seen ")?;
    let n: Vec<f32> = place.split([' ', 'x']).flat_map(str::parse).collect();
    Some((n.try_into().ok()?, look))
}

fn tab_shapes(cx: &mut VisualTestContext, tab: &'static str, kind: &str) -> Vec<(String, f32)> {
    let scale = cx.update(|w, _| w.scale_factor());
    let at = bounds(cx, tab).map(|v| f32::from(v) * scale);
    let shape = |line: &String| {
        let ([x, y, w, h], look) = drawn_at(line)?;
        let corner = (x - at.left()).abs() < 1.5 && (y - at.top()).abs() < 1.5;
        let here = corner && (-1.5..2.5 * scale).contains(&(y + h - at.bottom()));
        let look = look.split_once(kind)?.1;
        here.then(|| (look.to_string(), (x + w - at.right()) / h))
    };
    cx.scene().iter().filter_map(shape).collect()
}

pub(super) fn is_filled(cx: &mut VisualTestContext, tab: &'static str, hex: u32) {
    let fills = tab_shapes(cx, tab, " path ");
    let fill = format!("{:?}", gpui::Background::from(color(hex)));
    let [(look, slope)] = &fills[..] else {
        panic!("{tab} has one fill and nothing over it: {fills:?}");
    };
    assert!(look.contains(&fill), "{tab} is {hex:06X}: {look}");
    assert!(*slope > 0.7, "{tab}: the fill has its slope: {slope}");
    let boxes = tab_shapes(cx, tab, " quad ");
    assert!(boxes.is_empty(), "{tab} has no outline: {boxes:?}");
}

fn quads(cx: &mut VisualTestContext, hex: u32) -> usize {
    let fill = format!("{:?}", gpui::Background::from(color(hex)));
    let quad = |l: &&String| l.contains(" quad ") && l.contains(&fill);
    cx.scene().iter().filter(quad).count()
}

fn is_inked(cx: &mut VisualTestContext, tab: &'static str, hex: u32) {
    let scale = cx.update(|w, _| w.scale_factor());
    let at = bounds(cx, tab).map(|v| f32::from(v) * scale);
    let ink = format!("{:?}", color(hex));
    let scene = cx.scene();
    let signs: Vec<&str> = (scene.iter())
        .filter_map(|line| drawn_at(line))
        .filter(|([x, y, ..], look)| look.contains(" sprite ") && at.contains(&point(*x, *y)))
        .map(|(_, look)| look)
        .collect();
    assert!(!signs.is_empty(), "{tab} has a name");
    let all = signs.iter().all(|look| look.contains(&ink));
    assert!(all, "{tab} is written in {hex:06X}: {signs:?}");
}

#[gpui::test]
fn a_tab_with_own_cards_has_their_fill_in_its_whole_shape(cx: &mut TestAppContext) {
    super::zoom_places::with_fonts(cx);
    let (view, cx) = row(3, cx);
    rest(&view, cx);
    is_filled(cx, "agent-tab-2", STACK_TAB_FILL);
    is_inked(cx, "agent-tab-2", STACK_TAB_TEXT);

    view.update(cx, |t, _| t.own = Some(2));
    draw(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(60));
    draw(cx);
    let own = format!("{:?}", gpui::Background::from(color(VIEW_CARD_OWN_TAB)));
    let rest_fill = format!("{:?}", gpui::Background::from(color(STACK_TAB_FILL)));
    let half = tab_shapes(cx, "agent-tab-2", " path ");
    let ended = [&own, &rest_fill].map(|end| half[0].0.contains(end));
    assert_eq!(ended, [false, false], "it fades: {half:?}");
    rest(&view, cx);
    is_filled(cx, "agent-tab-2", VIEW_CARD_OWN_TAB);
    is_filled(cx, "agent-tab-3", STACK_TAB_FILL);
    is_inked(cx, "agent-tab-2", VIEW_CARD_OWN_TEXT);

    view.update(cx, |t, _| t.own = Some(1));
    rest(&view, cx);
    is_filled(cx, "agent-tab-2", STACK_TAB_FILL);
    is_inked(cx, "agent-tab-2", STACK_TAB_TEXT);
    is_filled(cx, "agent-tab-1", VIEW_TAB);
}

#[gpui::test]
fn the_pointer_on_a_tab_with_own_cards_leaves_its_fill(cx: &mut TestAppContext) {
    super::zoom_places::with_fonts(cx);
    let (view, cx) = row(3, cx);
    view.update(cx, |t, _| t.own = Some(2));
    rest(&view, cx);
    let on = |cx: &mut VisualTestContext, tab| {
        let at = bounds(cx, tab).center();
        cx.simulate_mouse_move(at, None, Modifiers::none());
        rest(&view, cx);
    };
    on(cx, "agent-tab-3");
    let fills = tab_shapes(cx, "agent-tab-3", " path ");
    assert_eq!(fills.len(), 2, "the grey of a hover: {fills:?}");
    assert_eq!(quads(cx, STACK_TAB_HOVER_FILL), 1, "under the x");

    on(cx, "agent-tab-2");
    is_filled(cx, "agent-tab-2", VIEW_CARD_OWN_TAB);
    is_inked(cx, "agent-tab-2", VIEW_CARD_OWN_TEXT);
    assert_eq!(quads(cx, STACK_TAB_HOVER_FILL), 0);
    assert_eq!(quads(cx, VIEW_CARD_OWN_TAB), 1, "under the x");
}
