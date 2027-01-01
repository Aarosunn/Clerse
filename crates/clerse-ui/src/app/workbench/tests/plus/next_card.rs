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
