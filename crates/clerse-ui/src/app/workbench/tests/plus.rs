use super::windows::{answer_updates, head_of, places as card_places};
use super::*;
use crate::canvas::paint::intersects;
use crate::canvas::scene::Rect;
use clerse_protocol::{CanvasChat, CanvasChats, CanvasLayout, SectionLayout};
use clerse_theme::tokens::SECTION_TAB;

mod letters;
mod map;
mod new_chat;
mod next_card;
mod numbers;
mod popup;
pub(super) mod swap;

const PLUS: [(NodeId, u8); 5] = [(1, 0), (20, 1), (30, 2), (40, 3), (50, 4)];
const LARGE: (f32, f32) = (1600., 1000.);
const SMALL: (f32, f32) = (896., 561.);

pub(super) fn list(places: &[(NodeId, u8)]) -> CanvasChats {
    let chat = |(&(chat_id, place), number)| CanvasChat {
        chat_id,
        folder_id: 1,
        pinned: false,
        used_at: 0,
        number: Some(number),
        place: Some(place),
    };
    CanvasChats {
        project_id: 1,
        chats: places.iter().zip(1..).map(chat).collect(),
    }
}

pub(super) fn stand(wb: &Entity<Workbench>, cx: &mut VisualTestContext, places: &[(NodeId, u8)]) {
    let canvas = list(places);
    let now = ServerMsg::event(Event::CanvasChatsUpdated { canvas });
    incoming(wb, cx, Incoming::msg(now));
    draw(cx);
}

fn comes(wb: &Entity<Workbench>, cx: &mut VisualTestContext, node: clerse_protocol::Node) {
    let made = ServerMsg::event(Event::NodeCreated { node });
    incoming(wb, cx, Incoming::msg(made));
    draw(cx);
}

fn picks(wb: &Entity<Workbench>, cx: &mut VisualTestContext, node: NodeId) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(node));
        l.dirty = true;
    });
    draw(cx);
}

fn resize(cx: &mut VisualTestContext, (w, h): (f32, f32)) {
    cx.simulate_resize(gpui::size(px(w), px(h)));
    draw(cx);
}

fn chats<'a>(
    cx: &'a mut TestAppContext,
    size: (f32, f32),
    places: &[(NodeId, u8)],
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    resize(cx, size);
    for &(id, _) in places.iter().filter(|(id, _)| *id != 1) {
        comes(&wb, cx, said(id, None, Role::User, "a chat"));
    }
    stand(&wb, cx, places);
    picks(&wb, cx, 2);
    camera_saved(&wb, cx);
    (wb, cx)
}

fn five(cx: &mut TestAppContext, size: (f32, f32)) -> (Entity<Workbench>, &mut VisualTestContext) {
    chats(cx, size, &PLUS)
}

fn section(wb: &Entity<Workbench>, cx: &mut VisualTestContext, chat: NodeId) -> Rect {
    wb.read_with(cx, |t, _| {
        let of = |s: &&crate::canvas::scene::Section| s.tiled.as_ref().unwrap().chat == chat;
        t.scene.sections.iter().find(of).expect("it stands").rect
    })
}

fn sections(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Rect> {
    PLUS.map(|(chat, _)| section(wb, cx, chat)).to_vec()
}

fn middle_of(r: Rect) -> (f32, f32) {
    (r.x + r.w / 2., r.y + r.h / 2.)
}

fn canvas(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Rect {
    wb.read_with(cx, |t, _| t.last_canvas.unwrap())
}

fn look_at(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId, zoom: f32) {
    let (x, y) = middle_of(rect_of(wb, cx, win));
    let (cx_mid, cy_mid) = middle_of(canvas(wb, cx));
    wb.update(cx, |t, cx| {
        t.glide = None;
        t.camera_auto = false;
        t.camera = Camera {
            pan: point(cx_mid - x * zoom, cy_mid - y * zoom),
            zoom,
        };
        cx.notify();
    });
    draw(cx);
}

fn in_view(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<NodeId> {
    let view = wb.read_with(cx, |t, _| t.drawn_camera().visible(t.last_canvas.unwrap()));
    let drawn = |chat| {
        let s = section(wb, cx, chat);
        let with_title = Rect {
            y: s.y - SECTION_TAB,
            h: s.h + SECTION_TAB,
            ..s
        };
        intersects(with_title, view).then_some(chat)
    };
    PLUS.map(|(chat, _)| chat)
        .into_iter()
        .filter_map(drawn)
        .collect()
}

fn on_screen(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId) -> (f32, f32) {
    let r = rect_of(wb, cx, win);
    let c = wb.read_with(cx, |t, _| t.camera);
    (c.pan.x + r.x * c.zoom, c.pan.y + r.y * c.zoom)
}

fn near(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 0.6 && (a.1 - b.1).abs() < 0.6
}

fn drags(cx: &mut VisualTestContext, from: Point<Pixels>, by: Point<Pixels>) {
    let m = Modifiers::default();
    cx.simulate_mouse_move(from, None, m);
    cx.simulate_mouse_down(from, MouseButton::Left, m);
    cx.simulate_mouse_move(from + by, Some(MouseButton::Left), m);
    draw(cx);
}

fn lets_go(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    draw(cx);
}

fn stored_canvas(wb: &Entity<Workbench>, cx: &mut VisualTestContext, all: &[SectionLayout]) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.layout = Some(CanvasLayout {
            sections: all.to_vec(),
            ..CanvasLayout::default()
        });
        l.dirty = true;
    });
    draw(cx);
    camera_saved(wb, cx);
}

fn plain(root: NodeId, x: f64, y: f64) -> SectionLayout {
    crate::canvas::section::Home::new(crate::canvas::layout::NEW_CHAT, false).layout(root, (x, y))
}

fn loose_card(wb: &Entity<Workbench>, cx: &mut VisualTestContext, of: NodeId, x: f64, y: f64) {
    let mut view = a_view(
        1,
        clerse_protocol::ViewItem {
            kind: clerse_protocol::ViewKind::File,
            title: "a.txt".into(),
            node_id: None,
            tool_use_id: None,
            path: Some("/w/a.txt".into()),
            text: Some("one".into()),
            media_type: None,
            data: None,
            versions: vec![],
            data_bytes: None,
        },
    );
    view.node_id = Some(of);
    view.place = Some(clerse_protocol::ViewPlace {
        x,
        y,
        w: 460.,
        h: 460.,
    });
    view_answer(wb, cx, view);
}

#[gpui::test]
fn five_chats_stand_as_a_plus_and_are_out_of_sight_until_far_out(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    for size in [LARGE, SMALL] {
        resize(cx, size);
        let c = canvas(&wb, cx);
        assert_eq!(middle_of(rect_of(&wb, cx, 1)), (0., 0.), "{size:?}");
        let [_, top, right, bottom, left] = sections(&wb, cx).try_into().unwrap();
        let (beside, above) = (c.w / 0.66, (c.h + 24.) / 0.66);
        let near = |gap: f32, wanted: f32| (0. ..=2.).contains(&(gap - wanted));
        assert!(near(-top.y - top.h, above), "{size:?}: {top:?}");
        assert!(near(right.x, beside), "{size:?}: {right:?}");
        assert!(near(bottom.y - SECTION_TAB, above), "{size:?}: {bottom:?}");
        assert!(near(-left.x - left.w, beside), "{size:?}: {left:?}");
        for (win, across) in [(20, true), (40, true), (30, false), (50, false)] {
            let (x, y) = middle_of(rect_of(&wb, cx, win));
            assert_eq!(if across { x } else { y }, 0., "{size:?}: {win}");
        }

        for (zoom, seen) in [
            (0.9, vec![1]),
            (0.33, vec![1]),
            (0.23, vec![1, 20, 30, 40, 50]),
        ] {
            look_at(&wb, cx, 1, zoom);
            assert_eq!(in_view(&wb, cx), seen, "{size:?} at {zoom}");
        }
    }
}

#[gpui::test]
fn a_branch_moves_only_what_stands_right_of_the_middle(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, SMALL);
    let (before, chat) = (sections(&wb, cx), rect_of(&wb, cx, 1));
    comes(&wb, cx, heads_branch(node(3, Some(2), Role::User)));
    let now = sections(&wb, cx);
    assert_eq!(rect_of(&wb, cx, 1), chat, "the chat in the middle");
    assert_eq!((now[0].x, now[0].w), (before[0].x, before[0].w + 874.));
    assert_eq!(now[2].x, now[0].x + now[0].w + 80.);
    assert!(now[2].x > before[2].x, "the right one makes room");
    for i in [1, 3, 4] {
        assert_eq!(now[i], before[i], "{:?}", PLUS[i]);
    }

    comes(&wb, cx, node(51, Some(50), Role::Assistant));
    comes(&wb, cx, heads_branch(node(52, Some(51), Role::User)));
    let wide = sections(&wb, cx);
    assert_eq!(wide[4].w, now[4].w + 874.);
    let right_side = |r: Rect| r.x + r.w;
    assert_eq!(right_side(wide[4]), right_side(now[4]), "it grows left");
    assert_eq!(wide[..4], now[..4], "nobody else moves");
}

#[gpui::test]
fn a_loose_card_keeps_its_distance_to_its_chat_and_is_stored_without_the_way(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = five(cx, LARGE);
    stored_canvas(&wb, cx, &[plain(1, 368., 112.), plain(20, 368., 2000.)]);
    let card = crate::viewer::view_win(1);
    loose_card(&wb, cx, 20, 1300., 2100.);
    let distance = |cx: &mut VisualTestContext| {
        let (card, chat) = (rect_of(&wb, cx, card), section(&wb, cx, 20));
        (card.x - chat.x, card.y - chat.y)
    };
    assert_eq!(distance(cx), (1300. - 368., 100.));
    let at_first = section(&wb, cx, 20);
    stand(&wb, cx, &[(1, 1), (20, 0), (30, 2), (40, 3), (50, 4)]);
    assert_ne!(section(&wb, cx, 20), at_first);
    assert_eq!(distance(cx), (932., 100.), "after a swap");

    look_at(&wb, cx, card, 0.5);
    camera_saved(&wb, cx);
    let head = sel(format!("win-head-frame-{card}"));
    let grab = cx.debug_bounds(head).expect("the card's head");
    let from = grab.right_center() - point(px(40.), px(0.));
    let by = point(px(60.), px(30.));
    drags(cx, from, by);
    lets_go(cx, from + by);
    settle_carry(&wb, cx);
    let calls = sent(&wb, cx);
    let at: Vec<_> = card_places(&calls).into_iter().flatten().collect();
    let [at] = at[..] else {
        panic!("one place: {calls:?}")
    };
    let moved = (at.x as f32, at.y as f32);
    assert!(near(moved, (1300. + 120., 2100. + 60.)), "{at:?}");
    answer_updates(&wb, cx, &calls);
    assert!(near(distance(cx), (932. + 120., 100. + 60.)));
}

fn assert_no_card_over_a_chat(wb: &Entity<Workbench>, cx: &mut VisualTestContext, when: &str) {
    let card = rect_of(wb, cx, crate::viewer::view_win(1));
    for (chat, _) in PLUS {
        let s = section(wb, cx, chat);
        assert!(!intersects(card, s), "{when}: {card:?} on {chat}: {s:?}");
    }
}

#[gpui::test]
fn a_loose_card_below_its_chat_covers_no_other_chat_after_a_swap(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    stored_canvas(&wb, cx, &[plain(1, 368., 112.)]);
    loose_card(&wb, cx, 1, 600., 1100.);
    assert_no_card_over_a_chat(&wb, cx, "its chat is in the middle");
    let card = crate::viewer::view_win(1);
    let distance = |cx: &mut VisualTestContext| {
        let (card, chat) = (rect_of(&wb, cx, card), section(&wb, cx, 1));
        (card.x - chat.x, card.y - chat.y)
    };
    for (place, swapped) in [(1, 20), (2, 30), (3, 40), (4, 50)] {
        let now = PLUS.map(|(chat, p)| match chat {
            1 => (chat, place),
            _ if chat == swapped => (chat, 0),
            _ => (chat, p),
        });
        stand(&wb, cx, &now);
        for size in [SMALL, LARGE] {
            resize(cx, size);
            assert_no_card_over_a_chat(&wb, cx, &format!("place {place}, {size:?}"));
            assert_eq!(distance(cx), (232., 988.), "it went along with its chat");
            look_at(&wb, cx, swapped as WinId, 0.33);
            let (view, at) = wb.read_with(cx, |t, _| {
                let view = t.drawn_camera().visible(t.last_canvas.unwrap());
                (
                    view,
                    t.scene.windows.iter().find(|w| w.id == card).unwrap().rect,
                )
            });
            assert!(!intersects(at, view), "in sight at 33 %: {at:?} {view:?}");
        }
    }
}

#[gpui::test]
fn a_card_dropped_below_the_middle_chat_sends_the_lower_chat_further_down(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, SMALL);
    stored_canvas(&wb, cx, &[plain(1, 368., 112.)]);
    loose_card(&wb, cx, 1, 1400., 200.);
    let card = crate::viewer::view_win(1);
    look_at(&wb, cx, 1, 0.4);
    camera_saved(&wb, cx);
    let (before, at) = (sections(&wb, cx), rect_of(&wb, cx, card));
    let head = head_of(cx, card);
    let from = head.right_center() - point(px(16.), px(0.));
    let to = (before[0].x + 200., before[0].y + before[0].h + 40.);
    let by = point(px((to.0 - at.x) * 0.4), px((to.1 - at.y) * 0.4));
    drags(cx, from, by);
    assert_eq!(
        sections(&wb, cx),
        before,
        "nobody moves while it is in the hand"
    );
    lets_go(cx, from + by);
    settle_carry(&wb, cx);
    let calls = sent(&wb, cx);
    answer_updates(&wb, cx, &calls);
    settle_carry(&wb, cx);
    let (now, at) = (sections(&wb, cx), rect_of(&wb, cx, card));
    assert!(
        near((at.x, at.y), to),
        "it lies where it was dropped: {at:?}"
    );
    assert_no_card_over_a_chat(&wb, cx, "after the drop");
    assert!(now[3].y - SECTION_TAB >= at.y + at.h + 79., "{:?}", now[3]);
    let beside = canvas(&wb, cx).w / 0.66;
    assert!(
        (0. ..=2.).contains(&(now[2].x - beside)),
        "the card is no longer in the way of the right one: {:?}",
        now[2]
    );
    for i in [0, 1, 4] {
        assert_eq!(now[i], before[i], "{:?}", PLUS[i]);
    }
}

fn settle_carry(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    super::sections::settle(wb, cx);
}

#[gpui::test]
fn neither_a_change_of_places_nor_of_the_window_is_stored(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    let own = [plain(1, 368., 112.), plain(30, -900., 4000.)];
    stored_canvas(&wb, cx, &own);
    picks(&wb, cx, 30);
    look_at(&wb, cx, 30, 0.6);
    camera_saved(&wb, cx);
    let at_first = section(&wb, cx, 30);
    stand(&wb, cx, &[(1, 2), (20, 1), (30, 0), (40, 3), (50, 4)]);
    assert_ne!(section(&wb, cx, 30), at_first, "it went to the middle");
    advance_chats(cx, 3.);
    for size in [SMALL, (1200., 700.), LARGE] {
        resize(cx, size);
        advance_chats(cx, 3.);
    }
    assert_eq!(sent(&wb, cx), [], "all of it is this window's own");

    comes(&wb, cx, node(31, Some(30), Role::Assistant));
    comes(&wb, cx, heads_branch(node(32, Some(31), Role::User)));
    let saved = sections_saved(&sent(&wb, cx));
    let last = saved.last().expect("a new tile is stored");
    let stored = |root| last.iter().find(|s| s.root == root);
    let wide = stored(30).expect("the chat with the branch");
    assert!(wide.w > own[1].w);
    assert_eq!((wide.x, wide.y), (-900., 4000.), "and no spot with it");
    assert_eq!(stored(1), Some(&own[0]));
}

#[gpui::test]
fn the_chat_in_view_stays_there_when_the_places_or_the_window_change(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    picks(&wb, cx, 30);
    look_at(&wb, cx, 30, 0.9);
    let seen = on_screen(&wb, cx, 30);
    stand(&wb, cx, &[(1, 2), (20, 1), (30, 0), (40, 3), (50, 4)]);
    let now = on_screen(&wb, cx, 30);
    assert!(near(now, seen), "it took the middle: {seen:?} {now:?}");
    stand(&wb, cx, &PLUS);
    let now = on_screen(&wb, cx, 30);
    assert!(near(now, seen), "and went back: {seen:?} {now:?}");

    let from_centre = |cx: &mut VisualTestContext, win| {
        let (at, mid) = (on_screen(&wb, cx, win), middle_of(canvas(&wb, cx)));
        (at.0 - mid.0, at.1 - mid.1)
    };
    for (win, looks) in [(30, "the chat he is in"), (20, "one he only looks at")] {
        resize(cx, LARGE);
        look_at(&wb, cx, win, 0.9);
        let (seen, stood) = (from_centre(cx, win), rect_of(&wb, cx, win));
        resize(cx, (1300., 960.));
        assert_ne!(rect_of(&wb, cx, win), stood, "{looks}: it stands closer");
        let now = from_centre(cx, win);
        assert!(near(now, seen), "{looks}: {seen:?} {now:?}");
    }
}

#[gpui::test]
fn a_stored_chat_in_view_stays_there_when_the_first_places_come(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    resize(cx, LARGE);
    stored_canvas(&wb, cx, &[plain(1, 368., 112.)]);
    look_at(&wb, cx, 1, 0.8);
    camera_saved(&wb, cx);
    let (seen, stood) = (on_screen(&wb, cx, 1), rect_of(&wb, cx, 1));
    stand(&wb, cx, &[(1, 0)]);
    advance_chats(cx, 3.);
    assert_ne!(rect_of(&wb, cx, 1), stood, "it went to the middle");
    let now = on_screen(&wb, cx, 1);
    assert!(near(now, seen), "{seen:?} {now:?}");
    assert_eq!(sent(&wb, cx), [], "the user did not move the view");
}

#[gpui::test]
fn a_chat_dragged_by_its_title_comes_back_and_nothing_is_stored(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    look_at(&wb, cx, 1, 0.8);
    camera_saved(&wb, cx);
    let (before, camera) = (sections(&wb, cx), wb.read_with(cx, |t, _| t.camera));
    let title = head_of(cx, 1).center();
    let by = point(px(240.), px(80.));
    drags(cx, title, by);
    let held = sections(&wb, cx);
    let hand = (held[0].x - before[0].x, held[0].y - before[0].y);
    assert!(near(hand, (300., 100.)), "it follows the hand: {hand:?}");
    assert_eq!(held[1..], before[1..], "the others stay");
    lets_go(cx, title + by);
    assert_eq!(sections(&wb, cx), before);
    advance_chats(cx, 3.);
    assert_eq!(sent(&wb, cx), []);
    let now = wb.read_with(cx, |t, _| t.camera);
    assert_eq!((now.pan, now.zoom), (camera.pan, camera.zoom));
    cx.simulate_keystrokes("escape u");
    assert_eq!(sent(&wb, cx), [], "there is no step to take back");

    drags(cx, title, by);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(sections(&wb, cx), before, "and so does Escape");
    let now = wb.read_with(cx, |t, _| t.camera);
    assert_eq!((now.pan, now.zoom), (camera.pan, camera.zoom));
}

#[gpui::test]
fn a_loose_card_gets_another_size_and_its_stored_corner_stays(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    loose_card(&wb, cx, 20, 1300., 400.);
    let card = crate::viewer::view_win(1);
    let drawn = rect_of(&wb, cx, card);
    wb.update(cx, |t, cx| {
        let zone = clerse_theme::components::HitZone::Corner;
        t.start_resize(card, zone, point(px(0.), px(0.)));
        let Some(crate::canvas::drag::Hold::Resize(r)) = t.win_hold.take() else {
            panic!("it can be resized");
        };
        t.resize_window(r, point(px(90.), px(45.)), cx);
        t.end_resize(r);
    });
    draw(cx);
    let calls = sent(&wb, cx);
    let places = card_places(&calls);
    let [Some(at)] = places[..] else {
        panic!("one place: {calls:?}")
    };
    assert_eq!((at.x, at.y), (1300., 400.));
    assert!(at.w > 460. && at.h > 460., "{at:?}");
    answer_updates(&wb, cx, &calls);
    let now = rect_of(&wb, cx, card);
    assert_eq!((now.x, now.y), (drawn.x, drawn.y));
}

#[gpui::test]
fn a_chat_that_comes_takes_the_middle_and_stores_no_spot(cx: &mut TestAppContext) {
    let (wb, cx) = chats(cx, LARGE, &[(1, 0), (20, 1)]);
    let spots = [section(&wb, cx, 1), section(&wb, cx, 20)];
    comes(&wb, cx, said(60, None, Role::User, "a new chat"));
    let new = section(&wb, cx, 60);
    assert!(spots.iter().all(|s| !intersects(*s, new)), "{new:?}");
    assert_eq!([section(&wb, cx, 1), section(&wb, cx, 20)], spots);
    stand(&wb, cx, &[(1, 2), (20, 1), (60, 0)]);
    assert_eq!(middle_of(rect_of(&wb, cx, 60)), (0., 0.));
    assert!(section(&wb, cx, 1).x > 1500.);
    let stored = sections_saved(&sent(&wb, cx));
    let corners = stored.iter().flatten().map(|s| (s.x, s.y));
    assert!(
        corners.into_iter().all(|at| at == (368., 112.)),
        "{stored:?}"
    );
}

#[gpui::test]
fn the_empty_chat_box_stands_in_the_middle_and_is_never_moved(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    resize(cx, LARGE);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes.clear();
        l.model.select(None);
        l.dirty = true;
    });
    stand(&wb, cx, &[]);
    let empty = crate::derive::EMPTY_WIN;
    assert_eq!(middle_of(rect_of(&wb, cx, empty)), (0., 0.));
    camera_saved(&wb, cx);
    let title = head_of(cx, empty).center();
    let by = point(px(200.), px(60.));
    drags(cx, title, by);
    assert_ne!(middle_of(rect_of(&wb, cx, empty)), (0., 0.));
    lets_go(cx, title + by);
    assert_eq!(middle_of(rect_of(&wb, cx, empty)), (0., 0.));
}

#[gpui::test]
fn a_chat_made_wider_by_hand_stays_on_the_screen_and_stores_only_its_size(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    look_at(&wb, cx, 1, 0.6);
    camera_saved(&wb, cx);
    let (seen, before) = (on_screen(&wb, cx, 1), sections(&wb, cx));
    let edge = cx.debug_bounds("chat-section-1").unwrap().right_center();
    drag_by(cx, edge, point(px(120.), px(0.)));
    draw(cx);
    let now = sections(&wb, cx);
    assert_eq!(now[0].w, before[0].w + 200.);
    assert_eq!(now[1..], before[1..], "there is room, so nobody else moves");
    assert_eq!(middle_of(rect_of(&wb, cx, 1)), (0., 0.));
    let after = on_screen(&wb, cx, 1);
    assert!(near(after, seen), "{seen:?} {after:?}");
    let saved = sections_saved(&sent(&wb, cx));
    let [all] = &saved[..] else {
        panic!("one change: {saved:?}")
    };
    let own = all.iter().find(|s| s.root == 1).unwrap();
    assert_eq!((own.w, own.x, own.y), (1088., 368., 112.));
}
