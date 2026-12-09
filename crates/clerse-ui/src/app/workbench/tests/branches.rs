//! C13 wiring: a new branch is saved at its parent's corner when it shows; a branch dropped on
//! its sibling nudges it in the drop's one `canvas.set` and undo step (`canvas::branches`).
use super::windows::{head_of, placements};
use super::*;
use clerse_protocol::{CanvasLayout, WindowKind};

fn spot(calls: &[Call], id: i64) -> Option<(f32, f32)> {
    placements(calls)
        .iter()
        .find(|p| p.kind == WindowKind::Branch && p.id == id)
        .map(|p| (p.x as f32, p.y as f32))
}

/// Live, small chats, the saved canvas loaded (empty), the whole tree on screen at 40%.
fn open_small(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.ui.new_chat_size = Some((400., 300.));
        l.model.layout = Some(CanvasLayout::default());
        l.dirty = true;
    });
    (wb, cx)
}

fn hold_camera(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 0.4;
        t.camera.pan = point(0., 0.);
    });
}

#[gpui::test]
fn a_new_branch_is_saved_at_its_parents_corner_without_an_undo_step(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    sent(&wb, cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let made = Call::BranchCreate {
            project_id: 1,
            parent_id: Some(2),
        };
        l.model
            .on_response(&made, Ok(json!(node(3, Some(2), Role::User))));
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let (chat, branch) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 3));
    let corner = (chat.x + chat.w + 24., chat.y + chat.h + 24.);
    assert_eq!((branch.x, branch.y), corner, "opens at the chat's corner");
    let calls = sent(&wb, cx);
    assert_eq!(spot(&calls, 3), Some(corner), "saved there: {calls:?}");
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    assert_eq!(undo, vec![], "placing a new branch is no undo step");
}

#[gpui::test]
fn a_branch_dropped_on_its_sibling_nudges_it_in_one_save_and_undo_step(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    // Chat 1 (nodes 1, 2); branches 3 and 5 fork node 1, siblings stacked at its corner.
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for n in [node(3, Some(1), Role::User), node(5, Some(1), Role::User)] {
            l.model.apply(Event::NodeCreated { node: n });
        }
        l.dirty = true;
    });
    hold_camera(&wb, cx);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let (chat, three, five) = (
        rect_of(&wb, cx, 1),
        rect_of(&wb, cx, 3),
        rect_of(&wb, cx, 5),
    );
    assert_eq!((five.x, five.y), (three.x, three.y + three.h + 24.));
    sent(&wb, cx);

    // Drop 5 onto 3's spot (screen px = canvas px x 0.4).
    let grab = head_of(cx, 5).center();
    let by = point(px(0.), px((three.y - five.y) * 0.4));
    let m = Modifiers::default();
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(grab + by, Some(MouseButton::Left), m);
    cx.simulate_mouse_up(grab + by, MouseButton::Left, m);
    cx.run_until_parked();
    let calls = sent(&wb, cx);
    let sets = calls
        .iter()
        .filter(|c| matches!(c, Call::CanvasSet { .. }))
        .count();
    assert_eq!(sets, 1, "one save: {calls:?}");
    let (s3, s5) = (spot(&calls, 3).unwrap(), spot(&calls, 5).unwrap());
    assert_eq!(
        s5,
        (three.x, three.y),
        "the dropped branch stays where dropped"
    );
    assert_ne!(s3, (three.x, three.y), "its sibling moved off");
    let r = |(x, y): (f32, f32)| Rect {
        x,
        y,
        w: three.w,
        h: three.h,
    };
    let hit =
        |a: Rect, b: Rect| a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
    assert!(!hit(r(s3), r(s5)) && !hit(r(s3), chat), "clear: {s3:?}");

    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    assert!(
        matches!(&undo[..], [Call::CanvasSet { .. }]),
        "one undo step: {undo:?}"
    );
    assert_eq!(
        (spot(&undo, 3), spot(&undo, 5)),
        (None, None),
        "both back to their derived spots"
    );
}
