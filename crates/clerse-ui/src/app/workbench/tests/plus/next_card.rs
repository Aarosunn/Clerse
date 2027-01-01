use super::super::cards::pause;
use super::numbers::{asks, event, goes_to, streaming};
use super::*;

fn five_at_work(
    cx: &mut TestAppContext,
    size: (f32, f32),
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = five(cx, size);
    comes(&wb, cx, streaming(3, 2));
    for &(chat, _) in &PLUS[1..] {
        comes(&wb, cx, streaming(chat + 1, chat));
    }
    goes_to(cx, 1);
    wb.update_in(cx, Workbench::leave_box);
    draw(cx);
    (wb, cx)
}

fn seen(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (Option<WinId>, (f32, f32), f32) {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let cam = t.target_camera();
        (t.scene.selected, (cam.pan.x, cam.pan.y), cam.zoom)
    })
}

fn answers(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: &str) {
    pause(wb, cx);
    sent_all(wb, cx);
    cx.simulate_keystrokes("y");
    let answered = sent_all(wb, cx)
        .into_iter()
        .any(|c| matches!(c, Call::PermissionRespond { request_id, .. } if request_id == id));
    assert!(answered, "{id} is answered");
    resolved(wb, cx, id, true);
    draw(cx);
}

#[gpui::test]
fn the_next_cards_chat_stands_where_its_number_brings_it(cx: &mut TestAppContext) {
    for (size, chat, number, waits_already) in [
        (LARGE, 20, 2, false),
        (LARGE, 50, 5, true),
        (SMALL, 30, 3, true),
        (SMALL, 40, 4, false),
    ] {
        let (wb, cx) = five_at_work(cx, size);
        let next = asks("next", chat + 1);
        event(&wb, cx, asks("first", 3));
        if waits_already {
            event(&wb, cx, next);
            answers(&wb, cx, "first");
            cx.simulate_keystrokes("y");
        } else {
            answers(&wb, cx, "first");
            event(&wb, cx, next);
        }
        let by_card = seen(&wb, cx);
        assert_eq!(by_card.0, Some(chat as WinId));
        goes_to(cx, number);
        assert_eq!(by_card, seen(&wb, cx), "{size:?}, chat {chat}");
    }
}

fn just_in_sight(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    chat: WinId,
) -> (Option<WinId>, (f32, f32), f32) {
    let r = rect_of(wb, cx, chat);
    let c = canvas(wb, cx);
    let (_, pan, zoom) = seen(wb, cx);
    let map = wb.read_with(cx, |t, _| t.scene.minimap);
    let by = crate::canvas::camera::reveal(r, pan, zoom, c, map);
    assert_ne!(by, (0., 0.), "{chat} is not whole in sight");
    (Some(chat), (pan.0 + by.0, pan.1 + by.1), zoom)
}

#[gpui::test]
fn a_card_in_a_chat_that_is_whole_in_sight_does_not_move_the_view(cx: &mut TestAppContext) {
    let (wb, cx) = five_at_work(cx, LARGE);
    look_at(&wb, cx, 1, 0.23);
    let (_, pan, zoom) = seen(&wb, cx);
    event(&wb, cx, asks("next", 31));
    assert_eq!(seen(&wb, cx), (Some(30), pan, zoom));
}

#[gpui::test]
fn a_card_in_the_chat_he_is_in_moves_the_view_no_further_than_needed(cx: &mut TestAppContext) {
    let (wb, cx) = five_at_work(cx, LARGE);
    look_at(&wb, cx, 50, 0.9);
    let wanted = just_in_sight(&wb, cx, 1);
    event(&wb, cx, asks("here", 3));
    assert_eq!(seen(&wb, cx), wanted);
}

#[gpui::test]
fn a_chat_he_selects_himself_comes_no_further_than_needed(cx: &mut TestAppContext) {
    let (wb, cx) = five_at_work(cx, LARGE);
    look_at(&wb, cx, 1, 0.9);
    let wanted = just_in_sight(&wb, cx, 20);
    picks(&wb, cx, 21);
    assert_eq!(seen(&wb, cx), wanted);
}

#[gpui::test]
fn a_card_that_comes_during_a_drag_leaves_the_view_where_it_is(cx: &mut TestAppContext) {
    let (wb, cx) = five_at_work(cx, LARGE);
    let (_, pan, zoom) = seen(&wb, cx);
    let title = head_of(cx, 1).center();
    let by = point(px(60.), px(40.));
    drags(cx, title, by);
    assert!(
        wb.read_with(cx, |t, _| t.win_hold.is_some()),
        "it is in his hand"
    );
    event(&wb, cx, asks("next", 41));
    assert_eq!(seen(&wb, cx), (Some(40), pan, zoom));
    lets_go(cx, title + by);
    assert_eq!(seen(&wb, cx), (Some(40), pan, zoom));
}
