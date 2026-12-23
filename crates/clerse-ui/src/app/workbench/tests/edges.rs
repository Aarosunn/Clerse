use super::side::agent;
use super::*;
use crate::canvas::drag::{Grip, Hold};
use crate::canvas::scene::Rect;
use crate::viewer::view_win;
use clerse_protocol::{ViewItem, ViewKind};
use clerse_theme::components::GRIP;
use gpui::CursorStyle;

const REACH: i32 = 42;
const STEP: usize = 2;
const BRANCH: WinId = 3;
const TILED_VIEW: i64 = 1;
const FREE_VIEW: i64 = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Left,
    Right,
    Bottom,
}

fn everything_open(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let long = "a line\n\n".repeat(60);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for (id, parent, role) in [
            (1, None, Role::User),
            (2, Some(1), Role::Assistant),
            (3, Some(1), Role::User),
            (4, Some(3), Role::Assistant),
        ] {
            let node = said(id, parent, role, &long);
            l.model.apply(Event::NodeCreated { node: node.clone() });
            l.model.apply(Event::NodeUpdated { node });
        }
        let call = Call::AgentList { node_id: 1 };
        l.model
            .on_response(&call, Ok(json!([agent(10, 2, "Reader")])));
        l.dirty = true;
    });
    for id in [TILED_VIEW, FREE_VIEW] {
        let item = ViewItem {
            kind: ViewKind::Note,
            title: "Note".into(),
            text: Some(long.clone()),
            node_id: None,
            tool_use_id: None,
            path: None,
            media_type: None,
            data: None,
        };
        view_answer(&wb, cx, a_view(id, item));
    }
    windows::stand_free(&wb, cx, view_win(FREE_VIEW), 100., 3000.);
    super::side::settle(&wb, cx);
    (wb, cx)
}

fn look_at(wb: &Entity<Workbench>, cx: &mut VisualTestContext, at: (f32, f32), zoom: f32) {
    let pan = point(800. - at.0 * zoom, 500. - at.1 * zoom);
    let moved = wb.update(cx, |t, cx| {
        let was = t.camera;
        (t.glide, t.section_fit, t.camera_auto) = (None, None, false);
        (t.camera.zoom, t.camera.pan) = (zoom, pan);
        cx.notify();
        t.camera != was
    });
    if moved {
        draw(cx);
    }
}

fn does(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: WinId, at: Point<Pixels>) -> char {
    let none = Modifiers::default();
    cx.simulate_mouse_move(at, None, none);
    let cursor = cx.cursor_style();
    let shows = matches!(
        cursor,
        CursorStyle::ResizeColumn
            | CursorStyle::ResizeRow
            | CursorStyle::ResizeLeftRight
            | CursorStyle::ResizeUpDown
            | CursorStyle::ResizeUpLeftDownRight
    );
    cx.simulate_mouse_down(at, MouseButton::Left, none);
    let (resizes, scrolls) = wb.read_with(cx, |t, cx| {
        let resizes = match &t.win_hold {
            Some(Hold::Resize(_)) => true,
            Some(Hold::Section(s)) => s.grip != Grip::Move,
            None => false,
        };
        (resizes, t.windows[&id].read(cx).holds_thumb())
    });
    cx.simulate_mouse_up(at, MouseButton::Left, none);
    match (resizes, shows, scrolls) {
        (true, true, _) => 'R',
        (true, false, _) => 'r',
        (false, true, _) => 'c',
        (false, false, true) => 'B',
        (false, false, false) => '.',
    }
}

fn sweep(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    id: WinId,
    side: Side,
    zoom: f32,
) -> String {
    let Rect { x, y, w, h } = rect_of(wb, cx, id);
    let edge = match side {
        Side::Left => (x, y + h / 2.),
        Side::Right => (x + w, y + h / 2.),
        Side::Bottom => (x + w / 2., y + h),
    };
    look_at(wb, cx, edge, zoom);
    wb.update(cx, |t, cx| {
        t.windows[&id].update(cx, |w, cx| {
            w.follow_tail = false;
            let half = w.scroll.max_offset().height / 2.;
            w.scroll.set_offset(point(px(0.), -half));
            cx.notify();
        });
    });
    draw(cx);
    let mut from = point(px(800.), px(500.));
    if side == Side::Right {
        let thumb = cx.debug_bounds(sel(format!("cwsb-v-{id}-thumb")));
        from.y = thumb.map_or(from.y, |t| t.center().y);
    }
    (-REACH..=REACH)
        .step_by(STEP)
        .map(|by| {
            let by = px(by as f32 + 0.5);
            let at = match side {
                Side::Bottom => from + point(px(0.), by),
                Side::Left | Side::Right => from + point(by, px(0.)),
            };
            look_at(wb, cx, edge, zoom);
            does(wb, cx, id, at)
        })
        .collect()
}

fn edges_and_bars_share_the_place(cx: &mut TestAppContext, zoom: f32) {
    let (wb, cx) = everything_open(cx);
    let free = view_win(FREE_VIEW);
    let mut wrong = vec![];
    for id in [1, BRANCH, view_win(TILED_VIEW), free] {
        for side in [Side::Left, Side::Right, Side::Bottom] {
            let seen = sweep(&wb, cx, id, side, zoom);
            let held = seen.matches('R').count();
            let whole = seen.trim_matches(|c| c != 'R').len() == held;
            let bar = side != Side::Right || seen.matches('B').count() >= 5;
            let grip = match side == Side::Left && [1, free].contains(&id) {
                true => 0,
                false => GRIP as usize / STEP,
            };
            if held < grip || !whole || !bar || seen.contains(['r', 'c']) {
                wrong.push(format!("window {id} {side:?}: {seen}"));
            }
        }
    }
    assert!(wrong.is_empty(), "at {zoom}\n{}", wrong.join("\n"));
}

#[gpui::test]
fn an_edge_is_held_where_the_cursor_says_so_zoomed_out(cx: &mut TestAppContext) {
    edges_and_bars_share_the_place(cx, 0.35);
}

#[gpui::test]
fn an_edge_is_held_where_the_cursor_says_so(cx: &mut TestAppContext) {
    edges_and_bars_share_the_place(cx, 1.);
}

#[gpui::test]
fn an_edge_is_held_where_the_cursor_says_so_zoomed_in(cx: &mut TestAppContext) {
    edges_and_bars_share_the_place(cx, 1.5);
}

#[gpui::test]
fn a_begun_resize_goes_on_over_other_things(cx: &mut TestAppContext) {
    let (wb, cx) = everything_open(cx);
    let Rect { x, y, w, h } = rect_of(&wb, cx, 1);
    look_at(&wb, cx, (x + w, y + h / 2.), 0.5);
    let (none, from) = (Modifiers::default(), bounds_of(cx, "gutter-0").center());
    cx.simulate_mouse_move(from, None, none);
    cx.simulate_mouse_down(from, MouseButton::Left, none);
    let thumb = bounds_of(cx, "cwsb-v-1-thumb").center();
    let head = bounds_of(cx, "win-head-frame-3").center();
    for over in [thumb, head, point(px(5.), px(5.)), thumb] {
        cx.simulate_mouse_move(over, Some(MouseButton::Left), none);
        draw(cx);
        assert!(wb.read_with(cx, |t, _| t.win_hold.is_some()), "{over:?}");
        assert_eq!(cx.cursor_style(), CursorStyle::ResizeColumn, "{over:?}");
    }
    assert!(rect_of(&wb, cx, 1).w < w);
    cx.simulate_mouse_up(thumb, MouseButton::Left, none);
    assert!(wb.read_with(cx, |t, _| t.win_hold.is_none()));
}

fn bounds_of(cx: &mut VisualTestContext, name: &'static str) -> gpui::Bounds<Pixels> {
    cx.debug_bounds(name).expect(name)
}

#[gpui::test]
fn a_title_on_the_edge_of_the_section_above_still_moves_its_own(cx: &mut TestAppContext) {
    let (wb, cx) = super::sections::open_small(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let node = node(4, None, Role::User);
        l.model.apply(Event::NodeCreated { node });
        l.dirty = true;
    });
    draw(cx);
    let zoom = 0.3;
    let (above, below) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 4));
    assert!(below.y > above.y + above.h, "one under the other");
    let middle = (above.x + above.w / 2., above.y + above.h);
    look_at(&wb, cx, middle, zoom);
    let title = bounds_of(cx, "section-title");
    let edges = cx.debug_bounds("section-Bottom").unwrap();
    assert!(
        title.top() < edges.top(),
        "the lower one's title: {title:?}"
    );
    let none = Modifiers::default();
    for y in [0.1, 0.5, 0.9] {
        look_at(&wb, cx, middle, zoom);
        let at = title.origin + point(title.size.width * 0.5, title.size.height * y);
        cx.simulate_mouse_move(at, None, none);
        assert_eq!(cx.cursor_style(), CursorStyle::OpenHand, "{y}");
        cx.simulate_mouse_down(at, MouseButton::Left, none);
        wb.read_with(cx, |t, _| match &t.win_hold {
            Some(Hold::Section(s)) => assert_eq!((s.grip, s.pressed.layout.root), (Grip::Move, 4)),
            other => panic!("{y}: {other:?}"),
        });
        cx.simulate_mouse_up(at, MouseButton::Left, none);
    }
}
