use super::side::agent;
use super::*;
use crate::canvas::drag::{Grip, Hold};
use crate::canvas::scene::Rect;
use crate::viewer::view_win;
use clerse_protocol::{ViewItem, ViewKind};
use gpui::CursorStyle;

const INSIDE: i32 = 10;
const OUTSIDE: i32 = 34;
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
    let wide = ("wide ".repeat(300) + "\n").repeat(200);
    for id in [TILED_VIEW, FREE_VIEW] {
        let item = ViewItem {
            kind: ViewKind::File,
            title: "wide.txt".into(),
            text: Some(wide.clone()),
            node_id: None,
            tool_use_id: None,
            path: Some("/w/wide.txt".into()),
            media_type: None,
            data: None,
            versions: vec![],
            data_bytes: None,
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
    (id, side): (WinId, Side),
    zoom: f32,
    bar_shows: bool,
) -> String {
    let Rect { x, y, w, h } = rect_of(wb, cx, id);
    let edge = match side {
        Side::Left => (x, y + h / 2.),
        Side::Right => (x + w, y + h / 2.),
        Side::Bottom => (x + w / 2., y + h),
    };
    look_at(wb, cx, edge, zoom);
    let scrolls = |cx: &mut VisualTestContext, by: f32| {
        wb.update(cx, |t, cx| {
            t.windows[&id].update(cx, |w, cx| {
                w.follow_tail = false;
                let half = w.scroll.max_offset() / 2.;
                let at = point(-half.x + px(by), -half.y + px(by));
                w.scroll.set_offset(at);
                cx.notify();
            });
        });
        draw(cx);
    };
    scrolls(cx, 0.);
    let mut from = point(px(800.), px(500.));
    match side {
        Side::Right => from.y = bounds_of(cx, sel(format!("cwsb-v-{id}-thumb"))).center().y,
        Side::Bottom if crate::viewer::view_of_win(id).is_some() => {
            from.x = bounds_of(cx, sel(format!("cwsb-h-{id}-thumb"))).center().x;
        }
        _ => {}
    }
    advance_chats(cx, 2.);
    (-INSIDE..OUTSIDE)
        .enumerate()
        .map(|(i, out)| {
            let out = px(out as f32 + 0.5);
            let at = match side {
                Side::Left => from - point(out, px(0.)),
                Side::Right => from + point(out, px(0.)),
                Side::Bottom => from + point(px(0.), out),
            };
            look_at(wb, cx, edge, zoom);
            match bar_shows {
                true => scrolls(cx, (i % 2) as f32),
                false => {
                    (cx.executor()).advance_clock(std::time::Duration::from_secs(2));
                    draw(cx);
                }
            }
            does(wb, cx, id, at)
        })
        .collect()
}

fn edges_go_before_bars(cx: &mut TestAppContext, zoom: f32) {
    let (wb, cx) = everything_open(cx);
    let (tiled, free) = (view_win(TILED_VIEW), view_win(FREE_VIEW));
    let mut wrong = vec![];
    for id in [1, BRANCH, tiled, free] {
        for side in [Side::Left, Side::Right, Side::Bottom] {
            if side == Side::Left && [1, free].contains(&id) {
                continue;
            }
            let has_bar =
                side == Side::Right || side == Side::Bottom && [tiled, free].contains(&id);
            for bar_shows in [false, true].into_iter().filter(|&b| !b || has_bar) {
                let seen = sweep(&wb, cx, (id, side), zoom, bar_shows);
                let edge = &seen[INSIDE as usize - 3..INSIDE as usize + 2];
                let held = seen.trim_matches('.');
                let bar = held.trim_matches('R');
                let least = if zoom >= 1. { 4 } else { 0 };
                let ok = match bar_shows {
                    true => bar.len() >= least && bar.bytes().all(|b| b == b'B'),
                    false => bar.is_empty(),
                };
                let grip = held.matches('R').count();
                println!("{zoom} window {id} {side:?} {bar_shows}: {seen}");
                if !ok || !(side == Side::Left || edge == "RRRRR") || grip < 7 {
                    wrong.push(format!("window {id} {side:?} {bar_shows}: {seen}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "at {zoom}\n{}", wrong.join("\n"));
}

#[gpui::test]
fn an_edge_is_held_where_the_cursor_says_so_zoomed_out(cx: &mut TestAppContext) {
    edges_go_before_bars(cx, 0.35);
}

#[gpui::test]
fn an_edge_is_held_where_the_cursor_says_so(cx: &mut TestAppContext) {
    edges_go_before_bars(cx, 1.);
}

#[gpui::test]
fn an_edge_is_held_where_the_cursor_says_so_zoomed_in(cx: &mut TestAppContext) {
    edges_go_before_bars(cx, 1.5);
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

fn two_chats_one_under_the_other(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
) -> ((f32, f32), f32) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let node = node(4, None, Role::User);
        l.model.apply(Event::NodeCreated { node });
        l.dirty = true;
    });
    draw(cx);
    let zoom = 0.3;
    let above = rect_of(wb, cx, 1);
    let (foot, tab, head) = (14., clerse_theme::tokens::SECTION_TAB, 12.);
    let closest = above.y + above.h + foot + tab + head;
    let too_far = rect_of(wb, cx, 4).y - closest;
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let below = l.sections.iter().find(|d| d.layout.root == 4).unwrap();
        let mut below = below.layout.clone();
        below.y -= f64::from(too_far);
        let all = l.model.layout.take().unwrap_or_default();
        l.model.layout = Some(crate::canvas::section::store(&all, &[below]));
        l.dirty = true;
    });
    draw(cx);
    assert_eq!(rect_of(wb, cx, 4).y, closest, "one under the other");
    let middle = (above.x + above.w / 2., above.y + above.h);
    look_at(wb, cx, middle, zoom);
    (middle, zoom)
}

#[gpui::test]
fn a_title_on_the_edge_of_the_section_above_still_moves_its_own(cx: &mut TestAppContext) {
    let (wb, cx) = super::sections::open_small(cx);
    let (middle, zoom) = two_chats_one_under_the_other(&wb, cx);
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

#[gpui::test]
fn a_pin_on_the_edge_of_the_section_above_is_pressed_and_not_the_edge(cx: &mut TestAppContext) {
    let (wb, cx) = super::sections::open_small(cx);
    let chat = |chat_id| clerse_protocol::CanvasChat {
        chat_id,
        folder_id: 1,
        pinned: false,
        used_at: 0,
        number: None,
        place: None,
    };
    let canvas = clerse_protocol::CanvasChats {
        project_id: 1,
        chats: vec![chat(1), chat(4)],
    };
    let read = ServerMsg::event(Event::CanvasChatsUpdated { canvas });
    incoming(&wb, cx, Incoming::msg(read));
    two_chats_one_under_the_other(&wb, cx);
    super::camera_saved(&wb, cx);
    let pin = bounds_of(cx, "section-pin");
    let at = pin.origin + point(pin.size.width * 0.5, pin.size.height * 0.05);
    let above = rect_of(&wb, cx, 1);
    let edge = bounds_of(cx, "chat-section-1").bottom() + px(4.);
    assert!(at.y < edge, "{at:?} is on the edge above, {edge:?}");
    cx.simulate_mouse_move(at, None, Modifiers::default());
    assert_eq!(cx.cursor_style(), CursorStyle::PointingHand);
    drag_by(cx, at, point(px(0.), px(30.)));
    let pinned = Call::CanvasPin {
        node_id: 4,
        pinned: true,
    };
    assert_eq!(sent(&wb, cx), [pinned]);
    assert_eq!(rect_of(&wb, cx, 1), above);
}
