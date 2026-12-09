//! C13 wiring: a new branch is saved at its parent's corner when it shows; a branch dropped on
//! its sibling nudges it in the drop's one `canvas.set` and undo step (`canvas::branches`).
use super::windows::{head_of, placements};
use super::*;
use crate::canvas::scene::WinKind;
use clerse_protocol::{CanvasLayout, NodeId, WindowKind};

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

/// R-A6: a branch made before the saved canvas loaded is placed once it does, though the
/// camera already took its one-off `new_branch` on the frame it showed.
#[gpui::test]
fn a_branch_made_before_the_canvas_loaded_is_saved_once_it_does(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.layout = None;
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
    assert_eq!(spot(&sent(&wb, cx), 3), None, "no save before canvas.get");
    assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.new_branch.is_none()));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let get = Call::CanvasGet { project_id: 1 };
        l.model
            .on_response(&get, Ok(json!(CanvasLayout::default())));
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let (chat, branch) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 3));
    let corner = (chat.x + chat.w + 24., chat.y + chat.h + 24.);
    assert_eq!((branch.x, branch.y), corner);
    assert_eq!(spot(&sent(&wb, cx), 3), Some(corner), "saved once loaded");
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

/// R-A6: Tidy moves the selected (dragged) branch back to its chat's corner and fits the
/// section; the follow must not then chase the branch's new rect and undo that fit (a small
/// window, so the fit is at its least zoom and leaves part of the section out of view).
#[gpui::test]
fn tidy_with_a_dragged_branch_selected_keeps_its_section_fit(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(900.), px(560.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let nodes = vec![
            node(1, None, Role::User),
            node(2, Some(1), Role::Assistant),
            node(3, Some(2), Role::User),
            node(4, Some(2), Role::User),
        ];
        l.model
            .on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        l.ui.new_chat_size = Some((860., 871.));
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let branch = wb.read_with(cx, |t, _| {
        (t.scene.windows.iter())
            .find(|w| w.id != 1 && w.kind == WinKind::Thread)
            .map(|w| w.id)
            .expect("a branch window")
    });
    // The branch was dragged off its corner to where the fitted view still shows it, then
    // selected; its corner spot is partly out of that view.
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let mut layout = CanvasLayout::default();
        layout.windows.push(clerse_protocol::WindowPlacement {
            kind: WindowKind::Branch,
            id: branch as i64,
            x: 600.,
            y: 600.,
            w: 0.,
            h: 0.,
        });
        l.model.layout = Some(layout);
        l.model.select(Some(branch as NodeId));
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1000));
    cx.run_until_parked();
    wb.update_in(cx, |t, w, cx| t.tidy(w, cx));
    for _ in 0..4 {
        cx.update(|w, _| w.refresh());
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        cx.run_until_parked();
    }
    let (got, want) = wb.read_with(cx, |t, _| {
        use crate::canvas::{camera, tidy};
        let s = (t.scene.windows.iter().find(|w| w.id == 1))
            .and_then(|w| w.section)
            .unwrap();
        let b = tidy::section_box(&t.scene.windows, s, &[]).unwrap();
        let vp = t.last_canvas.unwrap();
        (
            t.target_camera(),
            camera::cam_fit(camera::chat_fit_box(b), vp),
        )
    });
    let ((x, y), zoom) = want;
    assert!(
        (got.pan.x - x).abs() < 0.01
            && (got.pan.y - y).abs() < 0.01
            && (got.zoom - zoom).abs() < 1e-4,
        "the camera keeps Tidy's fit: {got:?} vs {want:?}"
    );
}
