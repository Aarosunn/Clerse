use super::swap::{at, mix, part};
use super::*;
use crate::app::workbench::GLIDES;

const SPARE: f32 = 20.;

fn with_map(
    cx: &mut TestAppContext,
    size: (f32, f32),
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = five(cx, size);
    look_at(&wb, cx, 1, 0.9);
    click_on(cx, "minimap-open");
    camera_saved(&wb, cx);
    (wb, cx)
}

fn mark(cx: &mut VisualTestContext, number: u8) -> Option<gpui::Bounds<Pixels>> {
    cx.debug_bounds(sel(format!("map-chat-{number}")))
}

fn here(cx: &mut VisualTestContext) -> Vec<u8> {
    let is = |n: &u8| (cx.debug_bounds(sel(format!("map-chat-{n}-here")))).is_some();
    (1..=5).filter(is).collect()
}

fn name(cx: &mut VisualTestContext, number: u8) -> Option<gpui::Bounds<Pixels>> {
    cx.debug_bounds(sel(format!("chat-name-{number}")))
}

fn names(cx: &mut VisualTestContext) -> Vec<u8> {
    (1..=5).filter(|n| name(cx, *n).is_some()).collect()
}

fn sees_all(cx: &mut VisualTestContext) {
    let b = cx.debug_bounds("see-all").expect("See all is over the map");
    click(cx, b.center());
    draw(cx);
}

fn is_on(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds("see-all-on").is_some()
}

fn drawn(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> ((f32, f32), f32) {
    let c = wb.read_with(cx, |t, _| t.drawn_camera());
    ((c.pan.x, c.pan.y), c.zoom)
}

fn same_view(a: ((f32, f32), f32), b: ((f32, f32), f32)) -> bool {
    near(a.0, b.0) && (a.1 - b.1).abs() < 1e-3
}

fn selected(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<WinId> {
    wb.read_with(cx, |t, _| t.scene.selected)
}

fn with_title_on_screen(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Rect> {
    let ((x, y), zoom) = drawn(wb, cx);
    let on_screen = |s: Rect| Rect {
        x: x + s.x * zoom,
        y: y + (s.y - SECTION_TAB) * zoom,
        w: s.w * zoom,
        h: (s.h + SECTION_TAB) * zoom,
    };
    sections(wb, cx).into_iter().map(on_screen).collect()
}

fn assert_all_in_view(wb: &Entity<Workbench>, cx: &mut VisualTestContext, when: &str) {
    let c = canvas(wb, cx);
    for s in with_title_on_screen(wb, cx) {
        let fits = s.x >= c.x + SPARE - 0.1
            && s.y >= c.y + SPARE - 0.1
            && s.x + s.w <= c.x + c.w - SPARE + 0.1
            && s.y + s.h <= c.y + c.h - SPARE + 0.1;
        assert!(fits, "{when}: {s:?} in {c:?}");
    }
}

#[gpui::test]
fn the_map_shows_the_plus_and_a_number_goes_to_its_chat(cx: &mut TestAppContext) {
    let (wb, cx) = with_map(cx, LARGE);
    let [one, two, three, four, five] = [1, 2, 3, 4, 5].map(|n| {
        let b = mark(cx, n).unwrap_or_else(|| panic!("{n} is on the map"));
        (f32::from(b.center().x), f32::from(b.center().y))
    });
    assert!(two.1 < one.1 && (two.0 - one.0).abs() < 1., "2 is above");
    assert!(
        three.0 > one.0 && (three.1 - one.1).abs() < 1.,
        "3 is right"
    );
    assert!(four.1 > one.1 && (four.0 - one.0).abs() < 1., "4 is below");
    assert!(five.0 < one.0 && (five.1 - one.1).abs() < 1., "5 is left");
    assert_eq!(here(cx), [1]);

    let (spots, zoom) = (sections(&wb, cx), drawn(&wb, cx).1);
    let at = mark(cx, 3).unwrap().center();
    click(cx, at);
    draw(cx);
    assert_eq!(selected(&wb, cx), Some(30));
    assert_eq!(
        (in_view(&wb, cx), drawn(&wb, cx).1),
        (vec![30], zoom),
        "the view is there"
    );
    assert_eq!(here(cx), [3]);
    assert_eq!(sections(&wb, cx), spots, "no chat moved");
}

#[gpui::test]
fn the_map_shows_only_the_numbers_that_are_there(cx: &mut TestAppContext) {
    let (wb, cx) = chats(cx, SMALL, &[(1, 0), (20, 1)]);
    click_on(cx, "minimap-open");
    assert_eq!(
        [1, 2, 3].map(|n| mark(cx, n).is_some()),
        [true, true, false]
    );
    assert!(cx.debug_bounds("see-all").is_some());
    stand(&wb, cx, &[]);
    assert!(mark(cx, 1).is_none());
    assert!(cx.debug_bounds("see-all").is_none(), "there is no name");
}

#[gpui::test]
fn see_all_shows_every_chat_by_name_and_a_second_click_goes_back(cx: &mut TestAppContext) {
    let (wb, cx) = with_map(cx, LARGE);
    for size in [LARGE, SMALL] {
        resize(cx, size);
        look_at(&wb, cx, 1, 0.9);
        wb.update(cx, |t, _| t.camera.pan.x += 37.);
        draw(cx);
        let before = drawn(&wb, cx);
        assert!(!is_on(cx) && names(cx).is_empty(), "{size:?}");
        sees_all(cx);
        assert!(is_on(cx), "{size:?}");
        assert_all_in_view(&wb, cx, &format!("{size:?}"));
        assert_eq!(names(cx), [1, 2, 3, 4, 5], "{size:?}");
        sees_all(cx);
        assert!(!is_on(cx), "{size:?}");
        let now = drawn(&wb, cx);
        assert!(same_view(now, before), "{size:?}: {now:?} {before:?}");
    }
}

fn names_and_map(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (Vec<Rect>, Rect) {
    let c = canvas(wb, cx);
    let pop = fit::popouts(c, wb.read_with(cx, |t, _| t.scene.map_ask()));
    let (w, h) = pop.minimap.size().expect("the map has a place");
    let map = Rect {
        x: c.x + c.w - w,
        y: c.y + c.h - h,
        w,
        h,
    };
    let chats = (1..=5).filter_map(|n| name(cx, n)).map(|b| Rect {
        x: b.origin.x.into(),
        y: b.origin.y.into(),
        w: b.size.width.into(),
        h: b.size.height.into(),
    });
    (chats.collect(), map)
}

#[gpui::test]
fn see_all_shows_no_chat_under_the_open_map(cx: &mut TestAppContext) {
    let (wb, cx) = chats(cx, SMALL, &[(1, 0), (20, 1), (30, 2)]);
    click_on(cx, "minimap-open");
    sees_all(cx);
    for places in [
        vec![(1, 0), (20, 1), (30, 2)],
        vec![(1, 1), (20, 0), (30, 2)],
        vec![(1, 0), (20, 2)],
        vec![(1, 0), (20, 2), (30, 4)],
        PLUS.to_vec(),
    ] {
        for &(id, _) in places.iter().filter(|(id, _)| *id > 30) {
            comes(&wb, cx, said(id, None, Role::User, "a chat"));
        }
        stand(&wb, cx, &places);
        let under = most_under_the_map(&wb, cx, places.len(), &format!("{places:?}"));
        assert!(under <= 0., "{places:?}: {under} px under the map");
    }
}

fn most_under_the_map(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    count: usize,
    when: &str,
) -> f32 {
    let (c, (chats, map)) = (canvas(wb, cx), names_and_map(wb, cx));
    assert!(is_on(cx) && chats.len() == count, "{when}");
    for s in &chats {
        let inside = s.x >= c.x + SPARE - 0.1
            && s.y >= c.y + SPARE - 0.1
            && s.x + s.w <= c.x + c.w - SPARE + 0.1
            && s.y + s.h <= c.y + c.h - SPARE + 0.1;
        assert!(inside, "{when}: {s:?} in {c:?}");
    }
    let under = |s: &Rect| (s.x + s.w - map.x).min(s.y + s.h - map.y);
    chats.iter().map(under).fold(f32::MIN, f32::max)
}

#[gpui::test]
fn see_all_narrows_the_gap_to_the_map_before_it_makes_names_smaller(cx: &mut TestAppContext) {
    let places = [(1, 0), (20, 1), (30, 2), (50, 4)];
    let (wb, cx) = chats(cx, SMALL, &places);
    click_on(cx, "minimap-open");
    sees_all(cx);
    let under = most_under_the_map(&wb, cx, 4, "plain chats");
    assert_eq!(drawn(&wb, cx).1, 0.16);
    assert!(under <= 0.5, "{under} px under the map");
}

fn with_a_tall_and_a_wide_chat(
    cx: &mut TestAppContext,
    (tall, wide): (f32, f32),
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let places = [(1, 0), (20, 1), (30, 2), (50, 4)];
    let (wb, cx) = chats(cx, SMALL, &places);
    click_on(cx, "minimap-open");
    sees_all(cx);
    let sized = |root, w, h| {
        let home = crate::canvas::section::Home::new((w, h), false);
        home.layout(root, (368., 112.))
    };
    let all = [sized(20, 860., tall - 26.), sized(30, wide - 28., 900.)];
    stored_canvas(&wb, cx, &all);
    assert_eq!(section(&wb, cx, 20).h, tall);
    assert_eq!(section(&wb, cx, 30).w, wide);
    (wb, cx)
}

#[gpui::test]
fn see_all_shows_a_tall_and_a_wide_chat_beside_the_map(cx: &mut TestAppContext) {
    let (wb, cx) = with_a_tall_and_a_wide_chat(cx, (2200., 2100.));
    let under = most_under_the_map(&wb, cx, 4, "a tall one and a wide one");
    assert!(under <= 0.5, "{under} px under the map");
}

#[gpui::test]
fn see_all_keeps_the_names_off_the_map_when_the_chats_are_too_large(cx: &mut TestAppContext) {
    let (wb, cx) = with_a_tall_and_a_wide_chat(cx, (2800., 2800.));
    let under = most_under_the_map(&wb, cx, 4, "both larger");
    assert!(under > 0., "one chat has to stand under the map");
    assert_eq!(drawn(&wb, cx).1, 0.11, "no smaller than it must be");
    let (chats, map) = names_and_map(&wb, cx);
    let (w, h) = (60., 68.);
    for s in chats {
        let (x, y) = middle_of(s);
        let clear = x + w / 2. <= map.x || y + h / 2. <= map.y;
        assert!(clear, "the words in {s:?} are under {map:?}");
    }
}

#[gpui::test]
fn the_words_of_a_far_chat_are_as_large_as_the_fit_takes_them(cx: &mut TestAppContext) {
    let (wb, cx) = with_map(cx, SMALL);
    let long = "Workspace Setup Review Checklist";
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let chat = l.model.nodes.iter_mut().find(|n| n.id == 30);
        chat.unwrap().content.title = Some(long.into());
        l.dirty = true;
    });
    sees_all(cx);
    for n in wb.read_with(cx, |t, _| t.scene.numbers.clone()) {
        let face = name(cx, n.number).unwrap();
        let size = (f32::from(face.size.width), f32::from(face.size.height));
        let taken = cx.update(|w, _| clerse_theme::components::far_words(&n, size, w));
        let [number, title, repo] = ["number", "title", "repo"].map(|part| {
            let of = sel(format!("far-{part}-{}", n.number));
            cx.debug_bounds(of).expect("it is drawn")
        });
        let drawn = f32::from(repo.bottom() - number.top());
        assert!((drawn - taken.1).abs() < 1.5, "{n:?}: {drawn} {taken:?}");
        let widest = f32::from(title.size.width.max(repo.size.width));
        assert!(widest <= taken.0 + 1., "{n:?}: {widest} {taken:?}");
        assert_eq!(n.name == long, taken.1 > 80., "two lines: {n:?}");
    }
}

#[gpui::test]
fn see_all_uses_the_room_of_the_map_while_it_is_folded(cx: &mut TestAppContext) {
    let (wb, cx) = chats(cx, SMALL, &[(1, 0), (20, 1), (30, 2)]);
    click_on(cx, "minimap-open");
    sees_all(cx);
    let beside_the_map = drawn(&wb, cx);
    click_on(cx, "minimap-hide");
    draw(cx);
    let (left, right) = {
        let (one, three) = (name(cx, 1).unwrap(), name(cx, 3).unwrap());
        (f32::from(one.left()), f32::from(three.right()))
    };
    let c = canvas(&wb, cx);
    assert!((left + right - 2. * c.x - c.w).abs() < 1.5, "in the middle");
    click_on(cx, "minimap-open");
    draw(cx);
    assert!(same_view(drawn(&wb, cx), beside_the_map));
}

#[gpui::test]
fn a_click_anywhere_on_a_far_chat_goes_to_it_and_picks_nothing_in_it(cx: &mut TestAppContext) {
    let (wb, cx) = with_map(cx, LARGE);
    comes(&wb, cx, said(31, Some(30), Role::Assistant, "first words"));
    comes(&wb, cx, said(32, Some(31), Role::User, "a question"));
    comes(&wb, cx, said(33, Some(32), Role::Assistant, "last words"));
    camera_saved(&wb, cx);
    for (x, y) in [
        (0.5, 0.5),
        (0.02, 0.01),
        (0.97, 0.98),
        (0.3, 0.2),
        (0.5, 0.9),
    ] {
        picks(&wb, cx, 2);
        look_at(&wb, cx, 1, 0.9);
        sees_all(cx);
        let chat = with_title_on_screen(&wb, cx)[2];
        let at = point(px(chat.x + chat.w * x), px(chat.y + chat.h * y));
        let m = Modifiers::default();
        cx.simulate_mouse_move(at, None, m);
        cx.simulate_mouse_down(at, MouseButton::Left, m);
        let held = wb.read_with(cx, |t, _| t.drag.is_some() || t.win_hold.is_some());
        assert!(!held, "{x} {y}: no drag begins");
        cx.simulate_mouse_up(at, MouseButton::Left, m);
        draw(cx);
        assert_eq!(selected(&wb, cx), Some(30), "{x} {y}");
        let node = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected);
        assert_eq!(node, Some(33), "{x} {y}: the end of the chat, no row in it");
        assert_eq!(
            (in_view(&wb, cx), drawn(&wb, cx).1),
            (vec![30], 0.9),
            "{x} {y}"
        );
        assert!(!is_on(cx) && names(cx).is_empty(), "{x} {y}");
    }
}

#[gpui::test]
fn zooming_out_by_hand_shows_the_names_too(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    for (zoom, shown) in [
        (1., vec![]),
        (0.4, vec![]),
        (0.35, vec![1]),
        (0.34, vec![1]),
        (0.3, vec![1, 2, 3, 4, 5]),
        (0.2, vec![1, 2, 3, 4, 5]),
    ] {
        look_at(&wb, cx, 1, zoom);
        assert_eq!(names(cx), shown, "at {zoom}");
    }
    let at = name(cx, 5).unwrap().center();
    click(cx, at);
    draw(cx);
    assert_eq!((selected(&wb, cx), in_view(&wb, cx)), (Some(50), vec![50]));
}

#[gpui::test]
fn a_drag_that_begins_on_a_number_moves_the_view_and_not_the_numbers(cx: &mut TestAppContext) {
    let (wb, cx) = with_map(cx, LARGE);
    let from = mark(cx, 3).expect("3 is on the map").center();
    let m = Modifiers::default();
    cx.simulate_mouse_move(from, None, m);
    cx.simulate_mouse_down(from, MouseButton::Left, m);
    draw(cx);
    let before = [1, 2, 3, 4, 5].map(|n| mark(cx, n));
    let held = wb.read_with(cx, |t, _| t.map_drag).expect("it is held");
    for by in [-30., -60., 20., 0.] {
        let to = from + point(px(by), px(by / 3.));
        cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
        draw(cx);
        let (c, zoom) = (canvas(&wb, cx), drawn(&wb, cx).1);
        let want = held.pan_to(c, zoom, (to.x.into(), to.y.into()));
        assert!(near(drawn(&wb, cx).0, want), "{by}");
        assert_eq!([1, 2, 3, 4, 5].map(|n| mark(cx, n)), before, "{by}");
    }
    cx.simulate_mouse_up(from, MouseButton::Left, m);
    draw(cx);
    assert_eq!(selected(&wb, cx), Some(1), "a drag is no click");
}

#[gpui::test]
fn see_all_and_the_way_back_go_by_the_clock_of_the_swap(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    clerse_theme::motion::desktop_asks(false);
    GLIDES.set(true);
    let (wb, cx) = with_map(cx, LARGE);
    advance_chats(cx, 3.);
    at(&wb, cx, 0.);
    let near_by = drawn(&wb, cx);
    sees_all(cx);
    let to = wb.read_with(cx, |t, _| t.target_camera());
    let zoom = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.camera.zoom);
    for ms in [60., 180., 300., 360.] {
        at(&wb, cx, ms);
        let want = mix(near_by.1, to.zoom, part(ms));
        assert!((zoom(cx) - want).abs() < 1e-3, "{ms}: {} {want}", zoom(cx));
    }
    assert_eq!(names(cx), [1, 2, 3, 4, 5]);
    assert_all_in_view(&wb, cx, "at its end");
    let at_3 = name(cx, 3).unwrap().center();
    click(cx, at_3);
    draw(cx);
    at(&wb, cx, 540.);
    let want = mix(to.zoom, near_by.1, part(180.));
    assert!((zoom(cx) - want).abs() < 1e-3, "{} {want}", zoom(cx));
    at(&wb, cx, 720.);
    assert_eq!((in_view(&wb, cx), zoom(cx)), (vec![30], near_by.1));
}

#[gpui::test]
fn a_click_on_a_sender_that_is_a_branch_of_the_chat_ends_see_all(cx: &mut TestAppContext) {
    use crate::app::workbench::tests::inbox::{inbox, message, now};
    const BRANCH: NodeId = 3;
    clerse_theme::motion::force_on();
    clerse_theme::motion::desktop_asks(false);
    GLIDES.set(true);
    let (wb, cx) = with_map(cx, LARGE);
    comes(
        &wb,
        cx,
        heads_branch(said(BRANCH, Some(2), Role::User, "Try it here")),
    );
    picks(&wb, cx, 2);
    now(&wb, cx, inbox(&[message(7, Some(BRANCH), "Done")]));
    look_at(&wb, cx, 1, 0.9);
    advance_chats(cx, 3.);
    at(&wb, cx, 0.);
    sees_all(cx);
    at(&wb, cx, 60.);
    assert!(is_on(cx));
    let sender = cx.debug_bounds("waits-from-7").expect("still readable");
    click(cx, sender.center());
    draw(cx);
    assert_eq!(selected(&wb, cx), Some(BRANCH as WinId));
    assert!(!is_on(cx));
    at(&wb, cx, 1000.);
    assert_eq!(drawn(&wb, cx).1, 0.9, "the branch is readable");
}

#[gpui::test]
fn see_all_keeps_every_chat_in_view_and_is_not_stored(cx: &mut TestAppContext) {
    let (wb, cx) = with_map(cx, LARGE);
    let before = drawn(&wb, cx).1;
    sees_all(cx);
    let none_stored = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, when: &str| {
        advance_chats(cx, 3.);
        let all = sent(wb, cx);
        let sets = all.iter().any(|c| matches!(c, Call::CanvasSet { .. }));
        assert!(!sets, "{when}: {all:?}");
    };
    none_stored(&wb, cx, "see all");
    resize(cx, SMALL);
    assert_all_in_view(&wb, cx, "a smaller window");
    resize(cx, LARGE);
    assert_all_in_view(&wb, cx, "a larger window");
    stand(&wb, cx, &[(1, 2), (20, 1), (30, 0), (40, 3), (50, 4)]);
    assert_all_in_view(&wb, cx, "a swap from another window");
    assert!(is_on(cx));
    stand(&wb, cx, &[(1, 2), (20, 1), (30, 0), (40, 3)]);
    assert!(is_on(cx));
    none_stored(&wb, cx, "after all of it");
    sees_all(cx);
    assert_eq!((in_view(&wb, cx), drawn(&wb, cx).1), (vec![1], before));
}

#[gpui::test]
fn a_move_by_hand_ends_see_all_and_a_name_still_goes_back_to_the_zoom_before(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = with_map(cx, LARGE);
    look_at(&wb, cx, 1, 0.55);
    sees_all(cx);
    let at = name(cx, 1).unwrap().center();
    let was = drawn(&wb, cx);
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(-30.), px(12.))),
        ..Default::default()
    });
    draw(cx);
    let now = drawn(&wb, cx);
    assert!(!is_on(cx));
    assert!(same_view(now, ((was.0.0 - 30., was.0.1 + 12.), was.1)));
    let at = name(cx, 4).unwrap().center();
    click(cx, at);
    draw(cx);
    assert_eq!(selected(&wb, cx), Some(40));
    assert!(in_view(&wb, cx).contains(&40));
    assert_eq!(drawn(&wb, cx).1, 0.55);

    sees_all(cx);
    wb.update_in(cx, |t, w, cx| t.zoom_step(-1., w, cx));
    draw(cx);
    assert!(drawn(&wb, cx).1 <= 0.2 && !is_on(cx), "it never zooms in");
}

#[gpui::test]
fn another_chat_chosen_in_any_way_ends_see_all_and_is_in_view(cx: &mut TestAppContext) {
    let (wb, cx) = with_map(cx, LARGE);
    sees_all(cx);
    picks(&wb, cx, 40);
    assert!(!is_on(cx));
    assert_eq!((in_view(&wb, cx), drawn(&wb, cx).1), (vec![40], 0.9));
    sees_all(cx);
    click_on(cx, "rail-chat-2");
    draw(cx);
    assert!(!is_on(cx));
    assert_eq!((in_view(&wb, cx), drawn(&wb, cx).1), (vec![20], 0.9));
}

fn back_at_chat_1(wb: &Entity<Workbench>, cx: &mut VisualTestContext, when: &str) {
    draw(cx);
    assert!(!is_on(cx) && names(cx).is_empty(), "{when}");
    assert!(in_view(wb, cx).contains(&1), "{when}");
    let zoom = drawn(wb, cx).1;
    assert!(zoom >= 0.4, "{when}: {zoom}");
}

fn picks_in_the_list(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    row: fn(&crate::app::switcher::Row) -> bool,
) {
    wb.update(cx, |t, cx| {
        let rows = crate::app::switcher::rows(&t.scene);
        t.switcher = rows.iter().position(row);
        assert!(t.switcher.is_some(), "{rows:?}");
        cx.notify();
    });
    cx.simulate_keystrokes("enter");
}

#[gpui::test]
fn a_pick_in_the_list_of_chats_leaves_see_all_by_the_clock_of_the_swap(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    clerse_theme::motion::desktop_asks(false);
    GLIDES.set(true);
    let (wb, cx) = with_map(cx, LARGE);
    advance_chats(cx, 3.);
    let zoom = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.camera.zoom);
    let picks: [fn(&crate::app::switcher::Row) -> bool; 2] = [|r| r.win == 30, |r| r.current];
    for (i, row) in picks.into_iter().enumerate() {
        let start = i as f64 * 2000.;
        at(&wb, cx, start);
        sees_all(cx);
        at(&wb, cx, start + 1000.);
        let far = zoom(cx);
        assert!(is_on(cx) && far < 0.4, "{i}: {far}");
        picks_in_the_list(&wb, cx, row);
        draw(cx);
        assert!(!is_on(cx), "{i}");
        for ms in [60., 180., 300., 360.] {
            at(&wb, cx, start + 1000. + ms);
            let want = mix(far, 0.9, part(ms));
            assert!(
                (zoom(cx) - want).abs() < 1e-3,
                "{i}, {ms}: {} {want}",
                zoom(cx)
            );
        }
        assert_eq!(in_view(&wb, cx), [30], "{i}");
    }
}

#[gpui::test]
fn the_current_chat_picked_in_the_list_of_chats_ends_see_all(cx: &mut TestAppContext) {
    let (wb, cx) = with_map(cx, LARGE);
    comes(&wb, cx, said(3, Some(2), Role::User, "one way"));
    comes(&wb, cx, said(4, Some(2), Role::User, "another way"));
    for selected_node in [2, 4] {
        picks(&wb, cx, selected_node);
        look_at(&wb, cx, 1, 0.9);
        sees_all(cx);
        picks_in_the_list(&wb, cx, |r| r.current);
        back_at_chat_1(&wb, cx, &format!("{selected_node} is selected"));
    }
}

#[gpui::test]
fn the_current_chat_opened_in_the_hub_ends_see_all(cx: &mut TestAppContext) {
    let (wb, cx) = with_map(cx, LARGE);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let chat = l.model.nodes.iter_mut().find(|n| n.id == 1);
        chat.unwrap().content.title = Some("Quokka".into());
        l.dirty = true;
    });
    sees_all(cx);
    cx.simulate_keystrokes("tab / q u o k k a enter enter");
    assert_eq!(view_of(&wb, cx), View::Canvas);
    back_at_chat_1(&wb, cx, "from its list");

    look_at(&wb, cx, 1, 0.9);
    sees_all(cx);
    incoming(&wb, cx, request("a", 1));
    draw(cx);
    assert!(is_on(cx), "a card that comes is no choice of the user");
    click_on(cx, "rail-Inbox");
    cx.simulate_keystrokes("enter");
    assert_eq!(view_of(&wb, cx), View::Canvas);
    back_at_chat_1(&wb, cx, "from Waiting");
}

#[gpui::test]
fn the_second_press_of_a_double_click_on_a_name_reaches_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = with_map(cx, LARGE);
    sees_all(cx);
    let at = name(cx, 3).unwrap().center();
    let m = Modifiers::default();
    cx.simulate_mouse_move(at, None, m);
    for click_count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            position: at,
            click_count,
            ..Default::default()
        });
        let held = wb.read_with(cx, |t, _| t.drag.is_some() || t.win_hold.is_some());
        assert!(!held, "press {click_count}");
        cx.simulate_event(gpui::MouseUpEvent {
            position: at,
            click_count,
            ..Default::default()
        });
        draw(cx);
    }
    assert_eq!(selected(&wb, cx), Some(30));
}

#[gpui::test]
fn what_is_typed_stays_in_the_box_through_see_all(cx: &mut TestAppContext) {
    let (wb, cx) = with_map(cx, LARGE);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("half a");
    sees_all(cx);
    sees_all(cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input(" message");
    draw(cx);
    assert_eq!(box_text(&wb, cx), "half a message");
}

#[gpui::test]
fn another_workspace_does_not_open_far_out(cx: &mut TestAppContext) {
    let (wb, cx) = with_map(cx, LARGE);
    sees_all(cx);
    let here = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.nodes.clone());
    for (project, nodes) in [(2, &[node(70, None, Role::User)][..]), (1, &here[..])] {
        open_workspace(&wb, cx, project, nodes);
        let (far, zoom) = (wb.read_with(cx, |t, _| t.sees_all()), drawn(&wb, cx).1);
        assert!(!far && zoom >= 0.4, "{project}: {zoom}");
    }
}

#[gpui::test]
fn a_far_chat_shows_that_it_works_or_waits_as_its_number_does(cx: &mut TestAppContext) {
    let (wb, cx) = with_map(cx, LARGE);
    comes(&wb, cx, said(31, Some(30), Role::Assistant, "first words"));
    comes(&wb, cx, said(32, Some(31), Role::User, "a question"));
    let mut reply = node(33, Some(32), Role::Assistant);
    reply.status = clerse_protocol::NodeStatus::Streaming;
    sees_all(cx);
    let dots = |cx: &mut VisualTestContext| {
        ["chat-name-3-works", "chat-name-3-waits"].map(|dot| cx.debug_bounds(dot).is_some())
    };
    assert_eq!(dots(cx), [false, false]);
    comes(&wb, cx, reply);
    assert_eq!(dots(cx), [true, false]);
    let asked = ServerMsg::event(Event::ControlRequest(clerse_protocol::PermissionRequest {
        node_id: 33,
        ..permission("a", 1)
    }));
    incoming(&wb, cx, Incoming::msg(asked));
    draw(cx);
    assert!(
        names(cx).is_empty() && here(cx) == [3],
        "it takes the view to its chat"
    );
    sees_all(cx);
    assert_eq!(dots(cx), [false, true]);
    assert_eq!(names(cx), [1, 2, 3, 4, 5]);
}
