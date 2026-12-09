//! Full screen (C12): the arrows' wiring, and the guards that act on the workbench's state.
use super::*;
use crate::canvas::expand::{SAY_NO_FOLD, ZOOM};
use clerse_theme::components::HitZone;

/// The live chat (window 1) drawn on a 1600 x 1000 window, nothing sent yet.
fn open_chat(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    sent(&wb, cx);
    assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(1));
    (wb, cx)
}

fn camera(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Camera {
    wb.read_with(cx, |t, _| t.camera)
}

fn expanded(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<WinId> {
    wb.read_with(cx, |t, _| t.scene.expanded.map(|e| e.win))
}

#[gpui::test]
fn the_arrows_expand_a_chat_and_put_it_back_exactly_sending_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    cx.simulate_keystrokes("a");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.views_open()));
    sent(&wb, cx);
    let (cam0, own) = (camera(&wb, cx), rect_of(&wb, cx, 1));

    click_on(cx, "win-max-frame-1");
    assert_eq!(expanded(&wb, cx), Some(1), "the arrows expanded the chat");
    assert_eq!(camera(&wb, cx).zoom, ZOOM);
    assert!(
        !wb.read_with(cx, |t, _| t.live_ref().unwrap().model.views_open()),
        "the open left popup closed"
    );
    assert_eq!(rect_of(&wb, cx, 1), own, "its own rect is untouched");
    assert!(sent(&wb, cx).is_empty(), "nothing for the daemon");

    click_on(cx, "win-max-frame-1");
    assert_eq!(expanded(&wb, cx), None, "the arrows again put it back");
    assert_eq!(camera(&wb, cx), cam0, "the camera exactly where it was");
    assert_eq!(rect_of(&wb, cx, 1), own);
    assert!(sent(&wb, cx).is_empty(), "nothing for the daemon");
}

/// R-A6: only a chat goes full screen, even a branch whose title slugs to "main".
#[gpui::test]
fn a_branch_titled_main_does_not_expand(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        // 1 → 2 → 3 → 4 is the chat; 5 forks reply 2.
        l.model.nodes.push(node(3, Some(2), Role::User));
        l.model.nodes.push(node(4, Some(3), Role::Assistant));
        let mut b = node(5, Some(2), Role::User);
        b.content.text = "Main".into();
        l.model.nodes.push(b);
        l.model.nodes.push(node(6, Some(5), Role::Assistant));
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let branch = wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 5).unwrap();
        (w.branch.clone(), w.chat)
    });
    assert_eq!(branch, (Some("main".into()), false));
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Expand(5), w, cx));
    assert_eq!(expanded(&wb, cx), None, "a branch stays where it is");
}

#[gpui::test]
fn selecting_another_chat_puts_the_expanded_one_back_first(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes.push(node(3, None, Role::User));
        l.model.nodes.push(node(4, Some(3), Role::Assistant));
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let zoom0 = camera(&wb, cx).zoom;
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Expand(1), w, cx));
    assert_eq!(expanded(&wb, cx), Some(1));
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Select(3), w, cx));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(3));
    assert_eq!(
        expanded(&wb, cx),
        None,
        "put back before the other chat took over"
    );
    assert_eq!(camera(&wb, cx).zoom, zoom0, "the camera's zoom came back");
}

#[gpui::test]
fn an_expanded_chat_refuses_head_drag_reset_and_fold(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Expand(1), w, cx));
    let at = point(px(800.), px(80.));
    wb.update_in(cx, |t, w, cx| {
        t.win_event(WinEvent::Hold(1, HitZone::Head, at), w, cx)
    });
    assert!(
        wb.read_with(cx, |t, _| t.win_hold.is_none()),
        "no head drag"
    );
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::ResetSize(1), w, cx));
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Park(1), w, cx));
    cx.run_until_parked();
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        assert!(l.ui.parked.is_empty(), "not folded");
        assert_eq!(l.model.status, SAY_NO_FOLD);
    });
    assert!(sent(&wb, cx).is_empty(), "no reset saved");
    assert_eq!(expanded(&wb, cx), Some(1), "still expanded");
}

#[gpui::test]
fn a_resize_drag_ends_full_screen_keeping_the_dragged_size(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Expand(1), w, cx));
    let full = wb.read_with(cx, |t, _| t.scene.expanded.unwrap().rect);
    let cam = camera(&wb, cx);
    let at = point(px(1500.), px(900.));
    wb.update_in(cx, |t, w, cx| {
        t.win_event(WinEvent::Hold(1, HitZone::Corner, at), w, cx);
        t.hold_moved(point(px(1420.), px(860.)), w, cx);
    });
    assert_eq!(
        expanded(&wb, cx),
        Some(1),
        "full screen while the drag lasts"
    );
    wb.update(cx, |t, _| t.end_hold());
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert_eq!(expanded(&wb, cx), None, "the drag ended full screen");
    assert_eq!(camera(&wb, cx), cam, "the camera stays");
    let want = Rect {
        w: full.w - 80. / ZOOM,
        h: full.h - 40. / ZOOM,
        ..full
    };
    let r = rect_of(&wb, cx, 1);
    let close = |a: f32, b: f32| (a - b).abs() < 1e-2;
    assert!(
        close(r.x, want.x) && close(r.y, want.y) && close(r.w, want.w) && close(r.h, want.h),
        "{r:?} != {want:?}"
    );
    assert!(
        sent(&wb, cx)
            .iter()
            .any(|c| matches!(c, Call::CanvasSet { .. })),
        "the new size is saved like any resize"
    );
}
