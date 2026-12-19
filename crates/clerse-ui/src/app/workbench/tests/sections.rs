//! A chat's section, wired (C23-C31): a new branch joins it as a tile and the camera fits it; its
//! title, edges and gutters arrange it in one `canvas.set` and one undo step each.
use super::*;
use crate::canvas::section::{self, GAP};
use clerse_protocol::{CanvasLayout, SectionLayout};

/// Live, small chats, the saved canvas loaded (empty), the camera at 40% so all shows.
fn open_small(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.ui.new_chat_size = Some((400., 300.));
        l.model.layout = Some(CanvasLayout::default());
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 0.4;
        t.camera.pan = point(0., 0.);
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    sent(&wb, cx);
    (wb, cx)
}

/// The sections every `canvas.set` in `calls` stored, in order.
fn stored(calls: &[Call]) -> Vec<Vec<SectionLayout>> {
    (calls.iter())
        .filter_map(|c| match c {
            Call::CanvasSet { layout, .. } => Some(layout.sections.clone()),
            _ => None,
        })
        .collect()
}

fn frame(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> crate::canvas::scene::Rect {
    wb.read_with(cx, |t, _| {
        (t.scene.sections.iter())
            .find(|s| s.tiled.is_some())
            .expect("a chat section")
            .rect
    })
}

/// Press at `at`, move by `by` with the button held, release (screen px).
fn drag(cx: &mut VisualTestContext, at: Point<Pixels>, by: Point<Pixels>) {
    let m = Modifiers::default();
    cx.simulate_mouse_move(at, None, m);
    cx.simulate_mouse_down(at, MouseButton::Left, m);
    cx.simulate_mouse_move(at + by, Some(MouseButton::Left), m);
    cx.simulate_mouse_up(at + by, MouseButton::Left, m);
    cx.run_until_parked();
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> gpui::Bounds<Pixels> {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
}

/// C23, C24: a branch made now is a tile beside the chat, as tall as the chat; the section grows
/// by its width. Nothing is saved for it (the stored layout changes only when the owner arranges
/// the section) and it is no undo step. The camera fits the grown section.
#[gpui::test]
fn a_new_branch_joins_the_section_and_the_camera_fits_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let before = frame(&wb, cx);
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
    assert_eq!(
        (branch.x, branch.y, branch.w, branch.h),
        (chat.x + chat.w + GAP as f32, chat.y, chat.w, chat.h)
    );
    let now = frame(&wb, cx);
    assert_eq!(
        (now.x, now.y, now.w, now.h),
        (before.x, before.y, before.w + GAP as f32 + chat.w, before.h)
    );
    assert_eq!(stored(&sent(&wb, cx)), Vec::<Vec<SectionLayout>>::new());
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    assert_eq!(undo, vec![], "a tile joining is no undo step");
    let (got, want) = wb.read_with(cx, |t, _| {
        use crate::canvas::camera;
        let vp = t.last_canvas.unwrap();
        (
            t.target_camera(),
            camera::cam_fit(camera::chat_fit_box(now), vp),
        )
    });
    let ((x, y), zoom) = want;
    assert!(
        (got.pan.x - x).abs() < 0.01
            && (got.pan.y - y).abs() < 0.01
            && (got.zoom - zoom).abs() < 1e-4,
        "the camera fits the section: {got:?} vs {want:?}"
    );
}

/// C30: the title drags the whole section, saved once, one undo step; `u` puts it back.
#[gpui::test]
fn a_title_drag_moves_the_section_in_one_save_and_undo_step(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let before = frame(&wb, cx);
    let chat = rect_of(&wb, cx, 1);
    let title = bounds(cx, "section-title").center();
    // 40 x 30 screen px at 40%: 100 x 75 canvas px.
    drag(cx, title, point(px(40.), px(30.)));
    let calls = sent(&wb, cx);
    let saved = stored(&calls);
    assert_eq!(saved.len(), 1, "one save: {calls:?}");
    let s = &saved[0][0];
    assert_eq!(
        (s.root, s.x, s.y),
        (1, f64::from(before.x) + 100., f64::from(before.y) + 75.)
    );
    let moved = rect_of(&wb, cx, 1);
    assert_eq!((moved.x - chat.x, moved.y - chat.y), (100., 75.));
    let undo = wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.dirty = true;
        l.model.undo()
    });
    let back = &stored(&undo)[0][0];
    assert_eq!(
        (back.x, back.y),
        (f64::from(before.x), f64::from(before.y)),
        "back where it was drawn"
    );
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert_eq!(frame(&wb, cx), before);
}

/// C28: the right edge widens the section and keeps its height; the chat keeps its share.
#[gpui::test]
fn the_right_edge_widens_the_section(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let before = frame(&wb, cx);
    let edge = bounds(cx, "section-Right").center();
    drag(cx, edge, point(px(20.), px(0.)));
    let saved = stored(&sent(&wb, cx));
    let s = &saved[0][0];
    assert_eq!((s.w, s.h), (f64::from(before.w) + 50., f64::from(before.h)));
    assert_eq!(
        s.chat_w,
        s.w - 2. * section::PAD,
        "alone, the chat fills it"
    );
}

/// C27, C29: the gutter between the chat and a branch shares the room between them; a
/// double-click on it puts the section's first layout back.
#[gpui::test]
fn a_gutter_drag_shares_the_room_and_a_double_click_resets(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.apply(Event::NodeCreated {
            node: node(3, Some(1), Role::User),
        });
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    // The new tile refit the camera: back to 40%.
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.zoom = 0.4;
        t.camera.pan = point(0., 0.);
    });
    let (chat, branch) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 3));
    let gutter = bounds(cx, "gutter-0").center();
    // 8 screen px at 40%: 20 canvas px (past the drag slop).
    drag(cx, gutter, point(px(-8.), px(0.)));
    let (c2, b2) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 3));
    assert_eq!((c2.w, b2.w), (chat.w - 20., branch.w + 20.));
    assert_eq!(
        b2.x + b2.w,
        branch.x + branch.w,
        "the section keeps its width"
    );
    assert_eq!(stored(&sent(&wb, cx)).len(), 1);
    let at = bounds(cx, "gutter-0").center();
    double_click(cx, at);
    cx.run_until_parked();
    assert_eq!((rect_of(&wb, cx, 1), rect_of(&wb, cx, 3)), (chat, branch));
}

/// M5: a double click on the section's tab renames the chat (one shared name), and the field
/// sends it as the chat's title.
#[gpui::test]
fn the_section_tab_renames_the_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open_small(cx);
    let title = bounds(cx, "section-title").center();
    double_click(cx, title);
    assert!(
        wb.read_with(cx, |t, _| t.renaming.is_some()),
        "the field opens"
    );
    cx.simulate_input("Shared name");
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    assert!(
        calls.iter().any(|c| matches!(c, Call::ChatUpdate { node_id: 1, title: Some(t), .. } if t == "Shared name")),
        "{calls:?}"
    );
}
