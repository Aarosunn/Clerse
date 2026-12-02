use super::lines::sel_points;
use super::*;
use crate::reader_fixtures;
use gpui::{Modifiers, ScrollDelta, TestAppContext, TouchPhase, VisualTestContext, size};

fn open<'a>(
    name: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<ReaderView>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        crate::views::bind_keys(cx);
        bind_keys(cx);
    });
    let scene = reader_fixtures::load(name).unwrap();
    let (v, cx) = cx.add_window_view(|w, cx| ReaderView::new(scene, w, cx));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    (v, cx)
}

#[gpui::test]
fn wheel_over_the_right_column_scrolls_only_it(cx: &mut TestAppContext) {
    let (v, cx) = open("reading-1", cx);
    // Over the column between two items: an item's own window body scrolls itself.
    let (_, r) = first_item(&v, cx, Side::Right);
    cx.simulate_event(gpui::ScrollWheelEvent {
        position: point(px(r.x + 60.), px(r.y + r.h + 4.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-80.))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
    });
    cx.run_until_parked();
    let (right, left, thread) = v.read_with(cx, |t, _| {
        (
            t.right_scroll.offset().y,
            t.left_scroll.offset().y,
            t.thread_scroll.offset().y,
        )
    });
    assert!(right < px(0.), "right column scrolled: {right:?}");
    assert_eq!(left, px(0.));
    assert_eq!(thread, px(0.));
}

#[gpui::test]
fn typing_in_the_composer_does_not_move_the_cursor(cx: &mut TestAppContext) {
    let (v, cx) = open("reading-2", cx);
    cx.simulate_keystrokes("j");
    assert_eq!(v.read_with(cx, |t, _| t.cursor), Some(0));
    cx.simulate_keystrokes("i");
    cx.simulate_input("jk");
    let (cursor, text) = v.read_with(cx, |t, cx| (t.cursor, t.input.read(cx).content.clone()));
    assert_eq!(cursor, Some(0), "j/k went to the input");
    assert_eq!(text.as_ref(), "jk");
    cx.simulate_keystrokes("escape k");
    assert_eq!(
        v.read_with(cx, |t, _| t.cursor),
        Some(0),
        "k at the top stays"
    );
    cx.simulate_keystrokes("j j");
    assert_eq!(v.read_with(cx, |t, _| t.cursor), Some(2));
}

#[gpui::test]
fn one_accent_tab_and_e_switches_widths(cx: &mut TestAppContext) {
    let (v, cx) = open("reading-1", cx);
    let b = cx.debug_bounds("reader-accent-tab").expect("the title tab");
    assert_eq!((b.origin.x, b.origin.y), (px(446.), px(74.)));
    assert!(!v.read_with(cx, |t, _| t.wide));
    cx.simulate_keystrokes("e");
    cx.run_until_parked();
    let b = cx.debug_bounds("reader-accent-tab").unwrap();
    assert_eq!(
        b.origin.x,
        px(386.),
        "wide right column moves the thread left"
    );
}

#[gpui::test]
fn columns_flex_and_hide_with_the_window(cx: &mut TestAppContext) {
    let (v, cx) = open("reading-1", cx);
    for (w, h) in [
        (2240., 1300.),
        (1600., 1000.),
        (1280., 800.),
        (1000., 640.),
        (760., 520.),
    ] {
        cx.simulate_resize(size(px(w), px(h)));
        cx.run_until_parked();
        let f = reader::fit(false, chrome::canvas_rect(w, h));
        let b = cx.debug_bounds("reader-accent-tab").expect("the title tab");
        let x = f32::from(b.origin.x);
        assert!(
            (x - f.thread_x).abs() < 0.5,
            "{w}: the tab sits on the fitted thread"
        );
        // Every message still records a top (nothing panicked, the probes ran).
        assert!(v.read_with(cx, |t, _| t.tops.borrow().iter().all(Option::is_some)));
    }
    assert!(
        reader::fit(false, chrome::canvas_rect(1000., 640.))
            .left
            .is_none()
    );
}

/// The top-most item of a column that sits beside a message: its key and screen rect.
fn first_item(v: &Entity<ReaderView>, cx: &mut VisualTestContext, side: Side) -> (ItemKey, Rect) {
    v.read_with(cx, |t, _| {
        t.placed
            .borrow()
            .iter()
            .filter(|(k, p)| k.0 == side && p.anchor.is_some())
            .map(|(k, p)| (k.clone(), p.rect))
            .min_by(|a, b| a.1.y.total_cmp(&b.1.y))
            .expect("an item")
    })
}

/// Verify B r2: an open btw's short title stays whole beside a long meta in a narrow card
/// (the meta is clipped first).
#[gpui::test]
fn a_btw_title_is_not_clipped_by_its_meta(cx: &mut TestAppContext) {
    let title_w = |meta: Option<&str>, cx: &mut TestAppContext| {
        cx.update(|cx| {
            crate::views::bind_keys(cx);
            bind_keys(cx);
        });
        let mut scene = reader_fixtures::load("reading-1").unwrap();
        for g in scene.left.groups.iter_mut().chain(&mut scene.right.groups) {
            for it in &mut g.items {
                it.title = format!("other {}", it.title);
            }
        }
        let it = &mut scene.left.groups[0].items[0];
        it.kind = SideKind::Btw;
        it.title = "btw".into();
        it.meta = meta.map(str::to_string);
        it.open = true;
        it.body = SideBody::Chat { bubbles: vec![] };
        let (_, cx) = cx.add_window_view(|w, cx| ReaderView::new(scene, w, cx));
        cx.simulate_resize(size(px(1600.), px(1000.)));
        cx.run_until_parked();
        cx.debug_bounds("tab-title-btw")
            .expect("the btw tab")
            .size
            .width
    };
    let whole = title_w(None, cx);
    assert_eq!(title_w(Some("not in context · branch"), cx), whole);
}

#[gpui::test]
fn pressing_an_item_selects_it_and_draws_its_line(cx: &mut TestAppContext) {
    let (v, cx) = open("reading-1", cx);
    assert!(v.read_with(cx, |t, _| t.sel.is_none()));
    let (key, r) = first_item(&v, cx, Side::Left);
    cx.simulate_click(point(px(r.x + 60.), px(r.y + 10.)), Modifiers::default());
    let g = reader::fit(false, chrome::canvas_rect(1600., 1000.));
    let (sel, line) = v.read_with(cx, |t, _| (t.sel.clone(), t.selection_line(g).is_some()));
    assert_eq!(sel, Some(key));
    assert!(line, "a line from the item to its reply");
}

#[gpui::test]
fn an_item_dragged_by_its_tab_stays_where_it_was_dropped(cx: &mut TestAppContext) {
    let (v, cx) = open("reading-1", cx);
    let (key, r) = first_item(&v, cx, Side::Left);
    let at = |y: f32| point(px(r.x + 60.), px(y));
    cx.simulate_mouse_down(at(r.y + 10.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(at(r.y + 70.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(at(r.y + 130.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at(r.y + 130.), MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let (dropped, y) = v.read_with(cx, |t, _| {
        (
            t.man_y.borrow().contains_key(&key),
            t.placed.borrow().get(&key).map(|p| p.rect.y),
        )
    });
    assert!(dropped, "the drop is remembered");
    // At the drop point, or the next free space below it when that was taken.
    assert!(y.is_some_and(|y| y >= r.y + 119.5), "{y:?} vs {}", r.y);
    // A press that does not move is a click: nothing else is dragged.
    assert!(v.read_with(cx, |t, _| t.drag.is_none()));
}

#[test]
fn the_selection_line_ends_at_the_column_and_thread_edges() {
    let col = Rect {
        x: 96.,
        y: 132.,
        w: 320.,
        h: 800.,
    };
    let p = Placed {
        // Scrolled up out of its column.
        rect: Rect {
            x: 110.,
            y: 20.,
            w: 282.,
            h: 100.,
        },
        col,
        side: Side::Left,
        anchor: Some(0),
        kind: SideKind::Btw,
        linked: false,
    };
    // The reply is below the visible list.
    let pts = sel_points(p, (446., 620.), 2000., (200., 900.));
    assert_eq!(pts[0], (392., 138.), "item edge, clamped into the column");
    assert_eq!(pts[3], (446., 894.), "thread edge, clamped into the list");
    // Orthogonal: across, down, across.
    assert_eq!((pts[1].1, pts[2].0), (pts[0].1, pts[1].0));
    assert_eq!(pts[2].1, pts[3].1);
    // A right-column item leaves from its left edge to the thread's right edge.
    let q = Placed {
        side: Side::Right,
        rect: Rect { x: 1110., ..p.rect },
        col: Rect { x: 1096., ..col },
        ..p
    };
    let pts = sel_points(q, (446., 620.), 400., (200., 900.));
    assert_eq!((pts[0].0, pts[3]), (1110., (1066., 411.)));
}

#[gpui::test]
fn o_folds_the_cursor_message_side_item(cx: &mut TestAppContext) {
    let (v, cx) = open("reading-1", cx);
    // Message 1 (the first reply) has a btw on the left.
    cx.simulate_keystrokes("j j o");
    let open = v.read_with(cx, |t, _| {
        let it = t.scene.left.groups[0]
            .items
            .iter()
            .find(|i| i.anchor == Some(1));
        t.is_open(Side::Left, it.expect("the btw at message 1"))
    });
    assert!(!open);
}
#[gpui::test]
fn a_fold_follows_its_message_when_indices_shift(cx: &mut TestAppContext) {
    let (v, cx) = open("reading-1", cx);
    let mut scene = reader_fixtures::load("reading-1").unwrap();
    for (i, it) in scene.thread.items.iter_mut().enumerate() {
        it.node = Some(100 + i as i64);
    }
    let item = scene.left.groups[0].items[2].clone();
    let anchor = item.anchor.unwrap();
    v.update(cx, |t, cx| {
        t.set_live(scene.clone(), 1, Some(anchor), None, false);
        t.toggle_side(cx);
    });
    assert!(!v.read_with(cx, |t, _| {
        t.is_open(Side::Left, &t.scene.left.groups[0].items[2])
    }));
    // A message appears above (as Restore adds tool lines): every anchor moves down one.
    let mut moved = scene.clone();
    let mut extra = moved.thread.items[0].clone();
    extra.node = Some(99);
    moved.thread.items.insert(0, extra);
    for col in [&mut moved.left, &mut moved.right] {
        for g in &mut col.groups {
            for it in &mut g.items {
                it.anchor = it.anchor.map(|a| a + 1);
            }
        }
    }
    v.update(cx, |t, _| t.set_live(moved, 1, None, None, false));
    assert!(
        !v.read_with(cx, |t, _| t
            .is_open(Side::Left, &t.scene.left.groups[0].items[2])),
        "the fold stayed with its message"
    );
}
