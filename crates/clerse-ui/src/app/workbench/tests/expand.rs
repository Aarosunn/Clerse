use super::*;
use crate::canvas::expand::{SAY_NO_FOLD, ZOOM};
use clerse_theme::components::HitZone;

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
    draw(cx);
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

#[gpui::test]
fn a_zoom_key_ends_the_wait_for_the_opening_glide(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Expand(1), w, cx));
    wb.update_in(cx, |t, w, cx| {
        t.expanded.as_mut().unwrap().arriving = true;
        t.zoom_step(1., w, cx);
        assert!(!t.expanded.unwrap().arriving);
    });
}

#[gpui::test]
fn a_new_views_window_puts_the_expanded_chat_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Expand(1), w, cx));
    assert_eq!(expanded(&wb, cx), Some(1));
    wb.update(cx, super::super::Workbench::add_views_window);
    assert_eq!(expanded(&wb, cx), None);
    fits_section(&wb, cx, 1);
    wb.read_with(cx, |t, _| {
        let tiled = t.scene.sections[0].tiled.as_ref().unwrap();
        assert_eq!((tiled.views.len(), t.scene.views_lit), (1, true));
    });
}

#[gpui::test]
fn a_branch_titled_main_does_not_expand(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes.push(node(3, Some(2), Role::User));
        l.model.nodes.push(node(4, Some(3), Role::Assistant));
        let mut b = node(5, Some(2), Role::User);
        b.content.text = "Main".into();
        l.model.nodes.push(b);
        l.model.nodes.push(node(6, Some(5), Role::Assistant));
        l.dirty = true;
    });
    draw(cx);
    let branch = wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 5).unwrap();
        (w.branch.clone(), w.is_chat())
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
    draw(cx);
    let zoom0 = camera(&wb, cx).zoom;
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Expand(1), w, cx));
    assert_eq!(expanded(&wb, cx), Some(1));
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Select(3), w, cx));
    draw(cx);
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
        t.win_event(WinEvent::Hold(1, HitZone::Head, at), w, cx);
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
        assert!(l.ui.folded_chats.is_empty(), "not folded");
        assert_eq!(l.model.status, SAY_NO_FOLD);
    });
    assert!(sent(&wb, cx).is_empty(), "no reset saved");
    assert_eq!(expanded(&wb, cx), Some(1), "still expanded");
}

#[gpui::test]
fn a_corner_hold_on_a_full_screen_chat_starts_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Expand(1), w, cx));
    let full = wb.read_with(cx, |t, _| t.scene.expanded.unwrap().rect);
    let cam = camera(&wb, cx);
    sent(&wb, cx);
    let at = point(px(1500.), px(900.));
    wb.update_in(cx, |t, w, cx| {
        t.win_event(WinEvent::Hold(1, HitZone::Corner, at), w, cx);
        t.hold_moved(point(px(1420.), px(860.)), w, cx);
    });
    assert!(wb.read_with(cx, |t, _| t.win_hold.is_none()), "no hold");
    wb.update(cx, |t, _| t.end_hold());
    draw(cx);
    assert_eq!(expanded(&wb, cx), Some(1), "still full screen");
    assert_eq!(camera(&wb, cx), cam, "the camera stays");
    let now = wb.read_with(cx, |t, _| t.scene.expanded.unwrap().rect);
    assert_eq!(now, full, "its size stays");
    assert!(sent(&wb, cx).is_empty(), "nothing saved");
}

fn on_screen(cx: &mut VisualTestContext) -> gpui::Bounds<Pixels> {
    draw(cx);
    cx.debug_bounds("win-1").expect("the chat is drawn")
}

fn same_place(a: gpui::Bounds<Pixels>, b: gpui::Bounds<Pixels>) {
    let sides = [
        (a.left(), b.left()),
        (a.top(), b.top()),
        (a.right(), b.right()),
        (a.bottom(), b.bottom()),
    ];
    assert!(
        sides.iter().all(|(a, b)| (*a - *b).abs() < px(1.)),
        "{a:?} {b:?}"
    );
}

#[gpui::test]
fn full_screen_stays_in_its_place_at_any_zoom_and_pan(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    let cam0 = camera(&wb, cx);
    click_on(cx, "win-max-frame-1");
    let full = on_screen(cx);
    let c = chrome::canvas_rect(1600., 1000.);
    assert!((f32::from(full.left()) - c.x - 8.).abs() < 1., "{full:?}");
    assert!(
        (f32::from(full.right()) - c.x - c.w + 8.).abs() < 1.,
        "{full:?}"
    );
    assert!(
        wb.read_with(cx, |t, _| t.world_scene().sections.is_empty()),
        "no section round it"
    );
    for zoom in [0.38, 1.46] {
        wb.update(cx, |t, cx| t.set_zoom(zoom, point(300., 200.), cx));
        same_place(on_screen(cx), full);
        let w = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).rect().w);
        assert!(
            (w * zoom - f32::from(full.size.width)).abs() < 20.,
            "refilled: {w}"
        );
    }
    let at = camera(&wb, cx);
    wb.update(cx, |t, cx| t.pan_by(200., -90., cx));
    wb.update(cx, |t, cx| t.pan_key(80., 0., cx));
    cx.simulate_keystrokes("shift-l");
    same_place(on_screen(cx), full);
    assert_eq!(camera(&wb, cx), at, "a pan does nothing");
    click_on(cx, "bar-ZoomReset");
    assert_eq!(camera(&wb, cx).zoom, 1.);
    assert_eq!(expanded(&wb, cx), Some(1), "100% is a text size too");
    same_place(on_screen(cx), full);
    click_on(cx, "win-max-frame-1");
    assert_eq!(camera(&wb, cx), cam0, "back, place and zoom");
    assert!(sent(&wb, cx).is_empty(), "nothing for the daemon");
}

#[gpui::test]
fn the_line_of_a_full_screen_chat_is_true_at_any_zoom(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    click_on(cx, "win-max-frame-1");
    let zoom_and_line = |cx: &mut VisualTestContext| {
        draw(cx);
        wb.read_with(cx, |t, cx| {
            let (line, _) = t.windows[&1].read(cx).status.clone().expect("a line");
            (chrome::zoom_label(&t.scene, t.camera), line)
        })
    };
    let mut seen = vec![zoom_and_line(cx)];
    for _ in 0..3 {
        click_on(cx, "bar-ZoomIn");
        seen.push(zoom_and_line(cx));
    }
    let line = "full screen: zoom changes the text size; the arrows put it back";
    assert_eq!(seen, [80, 90, 100, 110].map(|zoom| (zoom, line.to_owned())));
}

#[gpui::test]
fn a_resize_refits_full_screen_and_keeps_its_zoom(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    click_on(cx, "win-max-frame-1");
    wb.update(cx, |t, cx| t.set_zoom(1.2, point(300., 200.), cx));
    cx.simulate_resize(gpui::size(px(1200.), px(800.)));
    let full = on_screen(cx);
    let c = chrome::canvas_rect(1200., 800.);
    assert!(
        (f32::from(full.right()) - c.x - c.w + 8.).abs() < 1.,
        "{full:?}"
    );
    assert!(
        (f32::from(full.bottom()) - c.y - c.h + 62.).abs() < 1.,
        "{full:?}"
    );
    assert_eq!(camera(&wb, cx).zoom, 1.2);
}

pub(super) fn full_screen(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Expand(1), w, cx));
    land_rows(wb, cx);
    assert_eq!(expanded(wb, cx), Some(1));
}

fn tool_row(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> &'static str {
    let item = wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        let Body::Thread { items, .. } = &w.body else {
            panic!("a chat")
        };
        items.iter().position(|i| matches!(i, Item::Tool(_)))
    });
    sel(format!("tool-1-{}-0", item.expect("a tool row")))
}

#[gpui::test]
fn a_file_row_in_full_screen_puts_the_chat_back_to_show_its_card(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    tool_ran(&wb, cx, "r", "Read", json!({"file_path": "/w/PLAN.md"}));
    full_screen(&wb, cx);
    sent(&wb, cx);
    let row = tool_row(&wb, cx);
    click_on(cx, row);
    assert_eq!(expanded(&wb, cx), None, "the new card is on the canvas");
    let calls = sent(&wb, cx);
    let item = (calls.iter())
        .find_map(|c| match c {
            Call::ViewCreate { item, .. } => Some(item.clone()),
            _ => None,
        })
        .expect("the card is asked for");

    view_answer(&wb, cx, a_view(1, item));
    full_screen(&wb, cx);
    let row = tool_row(&wb, cx);
    click_on(cx, row);
    assert_eq!(
        expanded(&wb, cx),
        None,
        "the card that stands there already"
    );

    tool_ran(&wb, cx, "g", "Grep", json!({"pattern": "x"}));
    full_screen(&wb, cx);
    wb.update(cx, |t, cx| t.open_tool(2, 1, cx));
    assert_eq!(expanded(&wb, cx), Some(1), "a Grep has no card to show");
}

#[gpui::test]
fn a_file_row_offline_leaves_full_screen_and_says_not_connected(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    tool_ran(&wb, cx, "r", "Read", json!({"file_path": "/w/PLAN.md"}));
    full_screen(&wb, cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.connected = false);

    let row = tool_row(&wb, cx);
    click_on(cx, row);

    assert_eq!(expanded(&wb, cx), None);
    wb.read_with(cx, |t, _| {
        assert_eq!(t.live_ref().unwrap().model.status, "not connected");
    });
}

#[gpui::test]
fn the_plan_cards_pin_and_its_note_leave_full_screen(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    super::items::add_plan(&wb, cx);
    full_screen(&wb, cx);
    sent(&wb, cx);
    click_on(cx, "plan-pill");
    click_on(cx, "plan-pin");
    assert_eq!(expanded(&wb, cx), None, "the pinned card is on the canvas");
    let calls = sent(&wb, cx);
    let item = (calls.iter())
        .find_map(|c| match c {
            Call::ViewCreate { item, .. } => Some(item.clone()),
            _ => None,
        })
        .expect("the card is asked for");

    view_answer(&wb, cx, a_view(1, item));
    full_screen(&wb, cx);
    click_on(cx, "plan-note");
    assert_eq!(expanded(&wb, cx), None, "the note shows the pinned card");
}

#[gpui::test]
fn a_plan_pin_offline_leaves_full_screen_and_says_not_connected(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    super::items::add_plan(&wb, cx);
    full_screen(&wb, cx);
    click_on(cx, "plan-pill");
    wb.update(cx, |t, _| t.live_mut().unwrap().model.connected = false);

    click_on(cx, "plan-pin");

    assert_eq!(expanded(&wb, cx), None);
    wb.read_with(cx, |t, _| {
        assert_eq!(t.live_ref().unwrap().model.status, "not connected");
    });
}
